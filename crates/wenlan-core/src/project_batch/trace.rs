//! Audit coverage after exact-span compression. A copy can be in multiple
//! paid requests or none of its own. Never count the whole document as a
//! returned fact because one of those requests completed.
use super::*;
#[derive(Clone, Copy)]
struct Range {
    at: usize,
    len: usize,
    part: usize,
    offset: usize,
}
#[derive(Default)]
struct Receipt<'a> {
    state: &'a str,
    refs: Vec<(usize, usize, String)>,
}
type Counts = BTreeMap<String, usize>;
fn count(t: &mut Counts, key: &str, n: usize) {
    *t.entry(key.into()).or_default() += n
}
fn reuse(source: &[Range], a: usize, b: usize, at: usize) -> Result<Vec<Range>> {
    let start = source.partition_point(|s| s.at + s.len <= a);
    let mut tail = a;
    let mut copy = vec![];
    for s in &source[start..] {
        if s.at >= b {
            break;
        }
        let lo = a.max(s.at);
        let hi = b.min(s.at + s.len);
        ensure!(tail == lo && hi > lo, "discontinuous source trace");
        copy.push(Range {
            at: at + lo - a,
            len: hi - lo,
            part: s.part,
            offset: s.offset + lo - s.at,
        });
        tail = hi;
    }
    ensure!(tail == b, "unresolved reuse trace");
    Ok(copy)
}
fn grounded(root: &Path, p: &Packet, job: &V) -> Result<Vec<Receipt<'static>>> {
    let bytes = fs::read(root.join(format!("{}.checked.json", p.digest)))?;
    ensure!(
        job["checked_hash"] == sha(&bytes),
        "changed provider receipt"
    );
    let checked: V = serde_json::from_slice(&bytes)?;
    let rows = checked["accepted"]
        .as_array()
        .context("missing checked answers")?;
    ensure!(
        p.requests.len() == rows.len(),
        "incomplete provider receipt"
    );
    let mut out = vec![];
    let mut i = 0;
    provider::visit_inputs(root, p, |r, src| {
        ensure!(rows[i]["id"] == r.key, "wrong request id in receipt");
        let result = &rows[i]["knowledge"];
        contract::validate(&src, result)?;
        ensure!(
            result["skipped"] == json!([]),
            "skipped material marked verified"
        );
        let base = out.len();
        out.extend((0..src.len()).map(|_| Receipt {
            state: "checked",
            refs: vec![],
        }));
        for item in result["items"].as_array().context("claims")? {
            let topic = item["topic"].as_str().context("topic")?.trim();
            let article = knowledge::page_id("topic", topic);
            for ev in item["evidence"].as_array().context("citations")? {
                let k = contract::index(ev, src.len())?;
                let t = src[k]["text"].as_str().context("text")?;
                let q = ev["quote"].as_str().context("quote")?;
                let a = t.find(q).context("quote mismatch")?;
                if t.rfind(q) == Some(a) {
                    out[base + k].refs.push((a, a + q.len(), article.clone()));
                }
            }
        }
        i += 1;
        Ok(())
    })?;
    Ok(out)
}
pub fn trace(root: &Path, id: Option<&str>, prefix: Option<&str>) -> Result<V> {
    let now = std::time::Instant::now();
    let qpath = root.join("queue.json");
    let queue = if qpath.exists() {
        read::<V>(&qpath)?
    } else {
        V::Null
    };
    ensure!(
        queue.is_null() || queue["plan"] == sha(fs::read(root.join("plan.json"))?),
        "wrong queue"
    );
    let (plan, ledger) = match id.or_else(|| queue["projection"].as_str()) {
        Some(key) => projection(root, key)?,
        None => (load(root)?, root.join("ledger.jsonl")),
    };
    let entries = BufReader::new(fs::File::open(ledger)?)
        .lines()
        .map(|l| Ok(serde_json::from_str::<Entry>(&l?)?))
        .collect::<Result<Vec<_>>>()?;
    if let Some(k) = prefix {
        ensure!(
            k.len() >= 16
                && k.bytes().all(|b| b.is_ascii_hexdigit())
                && entries.iter().filter(|e| e.hash.starts_with(k)).count() == 1,
            "missing or ambiguous document id"
        );
    }
    coverage::check(root, &plan, &entries)?;
    let jobs = queue["jobs"].as_object();
    let mut accounted = 0;
    let mut direct = vec![vec![]; entries.len()];
    let mut receipts = vec![];
    let mut pointers = vec![];
    let mut paid = Counts::new();
    let mut by_kind = BTreeMap::<String, Counts>::new();
    for p in &plan.packets {
        let job = &queue["jobs"][&p.digest];
        let state = if job.is_null() {
            "unsubmitted"
        } else {
            accounted += 1;
            if job["attempted"] != true {
                "reserved"
            } else {
                job["phase"].as_str().context("missing job state")?
            }
        };
        let mut part_receipts = if state == "verified" {
            grounded(root, p, job)?
        } else {
            vec![]
        }
        .into_iter();
        for r in &p.requests {
            for (k, part) in r.parts.iter().enumerate() {
                let rc = if state == "verified" {
                    part_receipts.next().context("missing verified part")?
                } else {
                    Receipt {
                        state,
                        refs: vec![],
                    }
                };
                let len = part.end - part.start;
                count(&mut paid, rc.state, len);
                count(
                    by_kind
                        .entry(
                            entries[part.doc]
                                .origins
                                .first()
                                .context("missing origin")?
                                .kind
                                .clone(),
                        )
                        .or_default(),
                    rc.state,
                    len,
                );
                direct[part.doc].push(Range {
                    at: part.start,
                    len,
                    part: receipts.len(),
                    offset: 0,
                });
                pointers.push((&p.digest, &r.key, k + 1, part));
                receipts.push(rc);
            }
        }
        ensure!(part_receipts.next().is_none(), "unexpected verified part");
    }
    ensure!(
        accounted == jobs.map_or(0, |j| j.len()),
        "projection does not cover all reserved packets"
    );
    let mut mapped: Vec<Vec<Range>> = Vec::with_capacity(entries.len());
    let mut states = Counts::new();
    let mut inventory = Counts::new();
    let mut occurrence = Counts::new();
    let mut attested = 0;
    let mut checked = 0;
    let mut reused = 0;
    let mut selected = V::Null;
    for (i, (e, mut inputs)) in entries.iter().zip(direct).enumerate() {
        count(&mut inventory, &e.decision, 1);
        count(&mut occurrence, &e.decision, e.origins.len());
        inputs.sort_unstable_by_key(|s| std::cmp::Reverse(s.at));
        let mut here = vec![];
        let mut next = 0;
        for &[d, a, b] in &e.recipe {
            if d == i && a == next {
                while next < b {
                    let v = inputs.pop().context("missing direct trace")?;
                    ensure!(v.at == next, "direct trace out of order");
                    next += v.len;
                    here.push(v);
                }
                ensure!(next == b, "overlapping trace");
            } else {
                let src = if d == i { &here } else { &mapped[d] };
                here.extend(reuse(src, a, b, next)?);
                reused += b - a;
                next += b - a;
            }
        }
        ensure!(
            inputs.is_empty() && (e.decision != "ready" || next == e.size),
            "incomplete trace"
        );
        let want = prefix.is_some_and(|k| e.hash.starts_with(k));
        let mut links = vec![];
        let mut cited = false;
        let mut complete = !here.is_empty();
        for s in &here {
            let rc = &receipts[s.part];
            count(&mut states, rc.state, s.len);
            complete &= rc.state == "checked";
            let mut topics = std::collections::BTreeSet::new();
            for (a, b, id) in &rc.refs {
                // Only a complete, unambiguous quotation wholly within
                // this span is proof of a citation in this copy.
                if *a >= s.offset && *b <= s.offset + s.len {
                    cited = true;
                    if want {
                        topics.insert(id);
                    }
                }
            }
            if want {
                let (p, r, n, src) = pointers[s.part];
                links.push(json!({"range":[s.at,s.at+s.len],"state":rc.state,"packet":p,"request":r,"part":n,
                    "within_part":[s.offset,s.offset+s.len],"original_document":entries[src.doc].hash,
                    "checked_quote_topics":topics}));
            }
        }
        checked += usize::from(complete);
        attested += usize::from(cited);
        if want {
            selected = json!({"hash":e.hash,"clean":e.clean,"decision":e.decision,"origins":e.origins.len(),
                "parts":links});
        }
        mapped.push(here);
    }
    ensure!(
        states.values().sum::<usize>() == paid.values().sum::<usize>() + reused,
        "unaccounted dedup bytes"
    );
    Ok(
        json!({"ledger":plan.ledger,"jobs":accounted,"documents":inventory,"origins":occurrence,
        "unique_bytes_by_state":paid,"reconstructed_bytes_by_state":states,"exact_reuse_bytes":reused,
        "unique_bytes_by_kind_and_state":by_kind,"documents_all_parts_checked":checked,
        "documents_containing_located_quote":attested,"document":selected,
        "workers":rayon::current_num_threads(),"elapsed_ms":now.elapsed().as_millis()}),
    )
}

#[test]
fn nested_copy_crosses_requests_but_preserves_offsets() -> Result<()> {
    let original = [
        Range {
            at: 0,
            len: 8,
            part: 0,
            offset: 0,
        },
        Range {
            at: 8,
            len: 4,
            part: 1,
            offset: 0,
        },
    ];
    let first = reuse(&original, 6, 12, 0)?;
    let second = reuse(&first, 1, 4, 0)?;
    assert_eq!(
        second
            .iter()
            .map(|r| (r.at, r.len, r.part, r.offset))
            .collect::<Vec<_>>(),
        vec![(0, 1, 0, 7), (1, 2, 1, 0)]
    );
    assert!(reuse(&original, 0, 13, 0).is_err());
    Ok(())
}

#[tokio::test]
async fn a_checked_citation_resolves_to_the_real_okf_page_and_cannot_drift() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("work");
    fs::create_dir_all(&root)?;
    let file = tmp.path().join("exact.rs");
    let text = include_str!("exact.rs");
    fs::write(&file, text)?;
    save(
        &root.join("project.json"),
        &json!({"name":"Wenlan","roots":"exact.rs","anchors":"Wenlan",
        "sources":[{"kind":"files","path":file}],"other_topics":"^never$","packet_tokens":64000,"request_tokens":32000}),
    )?;
    prepare(&root, false).await?;
    let m = load(&root)?;
    assert_eq!(m.packets.len(), 1);
    let p = &m.packets[0];
    assert_eq!(p.requests.len(), 1);
    let ticket = root.join(format!("{}.checked.json", p.digest));
    let citation = "const MIN: usize = 96;";
    assert!(text.contains(citation));
    let claim = json!({"topic":"FastCDC","claim":"MIN: 96","state":"observed","evidence":[{"part":1,"quote":citation}],"edges":[]});
    save(
        &ticket,
        &json!({"accepted":[{"id":p.requests[0].key,"knowledge":{"items":[claim],"skipped":[]}}],"rejected":{}}),
    )?;
    save(
        &root.join("queue.json"),
        &json!({"plan":sha(fs::read(root.join("plan.json"))?),
        "jobs":{(p.digest.clone()):{"attempted":true,"phase":"verified","checked_hash":sha(fs::read(&ticket)?)}}}),
    )?;
    let r = trace(&root, None, Some(&sha(text)[..16]))?;
    assert_eq!(r["documents_containing_located_quote"], 1);
    assert_eq!(r["documents_all_parts_checked"], 1);
    assert_eq!(r["unique_bytes_by_state"]["checked"], text.len());
    let topic = r["document"]["parts"][0]["checked_quote_topics"][0]
        .as_str()
        .unwrap();
    materialize(&root)?;
    assert!(root.join("knowledge").join(format!("{topic}.md")).is_file());
    fs::OpenOptions::new()
        .append(true)
        .open(ticket)?
        .write_all(b" ")?;
    assert!(trace(&root, None, None).is_err());
    Ok(())
}
