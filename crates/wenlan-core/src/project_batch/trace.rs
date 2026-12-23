//! Audit coverage after exact-span compression. A copy can be in multiple
//! paid requests or none of its own. Never count the whole document as a
//! returned fact because one of those requests completed.
use super::*;
mod surroundings;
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
fn locate(src: &[V], result: &V, out: &mut [Receipt<'_>]) -> Result<()> {
    contract::validate(src, result)?;
    ensure!(src.len() == out.len(), "wrong citation interval");
    for item in result["items"].as_array().context("claims")? {
        let topic = item["topic"].as_str().context("topic")?.trim();
        let article = knowledge::page_id("topic", topic);
        for ev in item["evidence"].as_array().context("citations")? {
            let k = contract::index(ev, src.len())?;
            let t = src[k]["text"].as_str().context("text")?;
            let q = ev["quote"].as_str().context("quote")?;
            let a = t.find(q).context("quote mismatch")?;
            if t.rfind(q) == Some(a) {
                out[k].refs.push((a, a + q.len(), article.clone()));
            }
        }
    }
    Ok(())
}

fn replay_receipts(data: &knowledge::Replay) -> Result<Vec<Receipt<'static>>> {
    let mut out: Vec<_> = data
        .src
        .iter()
        .map(|_| Receipt {
            state: "unresolved",
            refs: Vec::new(),
        })
        .collect();
    for row in &data.intervals {
        let a = row["start"].as_u64().context("start")? as usize;
        let b = row["end"].as_u64().context("end")? as usize;
        ensure!(a < b && b <= out.len(), "invalid receipt interval");
        for receipt in &mut out[a..b] {
            ensure!(receipt.state == "unresolved", "overlap");
            receipt.state = "checked";
        }
        let v = &row["knowledge"];
        locate(&data.src[a..b], v, &mut out[a..b])?;
        for skip in v["skipped"].as_array().context("skipped")? {
            out[a + contract::index(skip, b - a)?].state = "structural_or_diagnostic";
        }
    }
    for (&pos, rows) in &data.partial {
        ensure!(
            pos < out.len() && out[pos].state == "unresolved",
            "bad partial source"
        );
        out[pos].state = "partial";
        for row in rows {
            let v = json!({"items":[row["checked"]],"skipped":[]});
            locate(&data.src[pos..=pos], &v, &mut out[pos..=pos])?;
        }
    }
    Ok(out)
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
        ensure!(
            result["skipped"] == json!([]),
            "skipped material marked verified"
        );
        let base = out.len();
        out.extend((0..src.len()).map(|_| Receipt {
            state: "checked",
            refs: vec![],
        }));
        locate(&src, result, &mut out[base..])?;
        i += 1;
        Ok(())
    })?;
    Ok(out)
}
// Replay normally persists missing local reviews. A trace must fail closed
// instead, including for nested parallel replay and without affecting writers.
thread_local! {
    static AUDIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub(super) fn read_only() -> bool {
    AUDIT.with(|flag| flag.get())
}
fn audit_pool() -> Result<rayon::ThreadPool> {
    Ok(rayon::ThreadPoolBuilder::new()
        .start_handler(|_| AUDIT.with(|flag| flag.set(true)))
        .build()?)
}
#[test]
fn nested_trace_cannot_create_verdicts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("review.v3");
    audit_pool()?.install(|| {
        assert!(save(&path, &true).is_err());
        assert!((0..64).into_par_iter().all(|_| read_only()));
    });
    assert!(!path.exists() && !read_only());
    Ok(())
}
pub fn trace(root: &Path, id: Option<&str>, prefix: Option<&str>) -> Result<V> {
    audit_pool()?.install(|| inspect_trace(root, id, prefix, false))
}

#[test]
#[ignore = "requires a complete local direct project; reads receipts without sending"]
fn reconcile_live_direct_failures() -> Result<()> {
    let root = PathBuf::from(std::env::var_os("WENLAN_TRACE_ROOT").context("WENLAN_TRACE_ROOT")?);
    let summary = recovery_plan(&root, None)?;
    eprintln!("repair lanes: {}", summary["recovery_counts"]); let reasons = &summary["direct_unresolved_by_reason"];
    let mut total = 0;
    for n in reasons.as_object().context("missing reasons")?.values() {
        total += n.as_u64().context("invalid count")?;
    }
    eprintln!("direct failure diagnostics: {reasons}");
    eprintln!("copies by original: {}; gap routes: {}",summary["duplicates_by_original_state"],summary["unresolved_routes"]);
    eprintln!("context routes: {}; states: {}; elapsed ms: {}", summary["context_routes"], summary["parts_by_state"], summary["elapsed_ms"]);
    assert_eq!(total, summary["parts_by_state"]["unresolved"].as_u64().unwrap_or(0));
    assert!(reasons.get("accepted_missing_in_replay").is_none());
    Ok(())
}
/// Read-only, content-addressed repair inventory. Not a submission permit.
pub fn recovery_plan(root: &Path, id: Option<&str>) -> Result<V> {
    audit_pool()?.install(|| inspect_trace(root, id, None, true))
}

fn recovery_lane(state: &str, reason: &str, route: &str) -> &'static str {
    match (state, reason, route) {
        ("partial", _, _) => "retain_partial",
        (_, "payment_unknown" | "attempt_without_receipt", _) => "reconcile_charge",
        (_, "privacy_hold" | "provider_refused", _) => "protected",
        ("unresolved", "explicit_skip", "same_document" | "same_thread") => "context_review",
        ("unresolved", "explicit_skip", "isolated") => "isolated_review",
        _ => "review_receipt",
    }
}

#[test]
fn no_context_can_override_a_hold_or_partial_result() {
    for route in ["same_document", "same_thread", "isolated"] {
        for reason in ["payment_unknown", "attempt_without_receipt"] {
            assert_eq!(recovery_lane("unresolved", reason, route), "reconcile_charge");
        }
        for reason in ["privacy_hold", "provider_refused"] {
            assert_eq!(recovery_lane("unresolved", reason, route), "protected");
        }
        assert_eq!(recovery_lane("partial", "explicit_skip", route), "retain_partial");
    }
    assert_eq!(recovery_lane("unresolved","explicit_skip","isolated"), "isolated_review");
    assert_eq!(recovery_lane("unresolved","explicit_skip","same_thread"), "context_review");
    assert_eq!(recovery_lane("unresolved","unknown","same_thread"), "review_receipt");
}

fn inspect_trace(root: &Path, id: Option<&str>, prefix: Option<&str>, plan_gaps: bool) -> Result<V> {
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
    let rebuilt = coverage::rebuild(root, &plan, &entries)?;
    let nearby = surroundings::Nearby::new(&entries);
    let mut context_routes = Counts::new();
    let mut recovery = BTreeMap::new();
    let mut lanes = Counts::new();
    let jobs = queue["jobs"].as_object();
    let mut accounted = 0;
    let mut direct = vec![vec![]; entries.len()];
    let mut receipts = vec![];
    let mut pointers = vec![];
    let mut paid = Counts::new();
    let mut by_kind = BTreeMap::<String, Counts>::new();
    let profile = frozen_profile(root, &plan)?;
    let labels = plan::label_rules(&profile)?;
    let mut index = knowledge::direct_index(root)?;
    let mut hashes = HashMap::new();
    let mut duplicates = HashMap::new();
    let mut parts_by_state = Counts::new();
    let mut packet_offsets = HashMap::new();
    let mut gap_reasons = HashMap::new();
    let mut unresolved_routes = Counts::new();
    let mut unresolved_by_reason = Counts::new();
    // Split ownership before the parallel pass: a receipt belongs to one
    // packet only. Keep the ordered fold for global offsets and backrefs.
    let work = plan.packets.iter().map(|p| {
        let mut local = knowledge::DirectIndex::new();
        if let Some(rows) = index.remove(&p.digest) {
            local.insert(p.digest.clone(), rows);
        }
        local
    }).collect::<Vec<_>>();
    ensure!(index.is_empty(), "direct receipts outside manifest");
    let inspect = |(ordinal, (p, mut index)): (usize, (&Packet, knowledge::DirectIndex))| -> Result<_> {
        ensure!(read_only(), "trace worker cannot write");
        let mut hashes = HashMap::new();
        let mut duplicates = HashMap::new();
        let mut unresolved_by_reason = Vec::new();
        let job = &queue["jobs"][&p.digest];
        let state = if job.is_null() {
            "unsubmitted"
        } else {
            if job["attempted"] != true {
                "reserved"
            } else {
                job["phase"].as_str().context("missing job state")?
            }
        };
        let replay =
            knowledge::direct_packet(root, ordinal, p, job, &entries, &labels, &mut index, false)?;
        if replay.is_none() && state != "unsubmitted" {
            let mut n = 0;
            provider::visit_inputs(root, p, |_, units| {
                for unit in units {
                    n += 1;
                    hashes.insert(
                        (p.digest.clone(), n),
                        sha(unit["text"].as_str().context("batch text")?),
                    );
                }
                Ok(())
            })?;
        }
        let part_receipts = if let Some(data) = &replay {
            let mut rows = replay_receipts(data)?;
            for (pos, unit) in data.src.iter().enumerate() {
                hashes.insert(
                    (p.digest.clone(), pos + 1),
                    sha(unit["text"].as_str().context("part text")?),
                );
            }
            let dir = root.join("direct");
            let lanes = direct::stream::lanes(&dir, &p.digest, 0)?;
            for (pos, lane) in lanes.iter().map(|(pos, lane)| (*pos, lane)) {
                if !lane.join("local-hold").try_exists()? {
                    continue;
                }
                let hold: V = read(&lane.join("local-hold"))?;
                if hold["status"] != "duplicate" {
                    continue;
                }
                let req: V = read(&lane.join("input"))?;
                let target = &hold["duplicate_of"];
                ensure!(
                    pos < rows.len()
                        && rows[pos].state == "unresolved"
                        && direct::stream::bounds(&req, &p.digest, pos, rows.len())? == pos + 1
                        && hold["first"] == pos + 1
                        && hold["end"] == pos + 1
                        && req["work_id"] == hold["work_id"]
                        && req["duplicate_of"] == *target
                        && target["text_sha"] == hashes[&(p.digest.clone(), pos + 1)],
                    "bad duplicate"
                );
                rows[pos].state = "duplicate";
                duplicates.insert(pos, target.clone());
            }
            let legacy = dir.join("legacy").join(&p.digest);
            let is_legacy = legacy.join("ready").try_exists()?;
            let reasons = rows.par_iter().enumerate()
                .filter(|(_, row)| row.state == "unresolved")
                .map(|(pos, _)| {
                    let lane = if is_legacy {
                        legacy.join((pos + 1).to_string())
                    } else {
                        let n = lanes.partition_point(|(start, _)| *start <= pos);
                        if n == 0 { return Ok("no_lane"); }
                        let (start, path) = &lanes[n - 1];
                        if !path.join("input").try_exists()? { return Ok("no_input"); }
                        let req = read::<V>(&path.join("input"))?;
                        if req.get("work_id").is_none() { return Ok("ordered_prefix"); }
                        if pos >= direct::stream::bounds(&req, &p.digest, *start, rows.len())? {
                            return Ok("outside_reservation");
                        }
                        path.clone()
                    };
                    direct::stream::repair::unresolved_reason(&lane, pos, &data.src[pos])
                }).collect::<Result<Vec<_>>>()?;
            unresolved_by_reason.extend(rows.iter().enumerate()
                .filter(|(_, row)| row.state == "unresolved")
                .map(|(pos, _)| pos).zip(reasons));
            rows
        } else if state == "verified" {
            grounded(root, p, job)?
        } else {
            vec![]
        };
        ensure!(index.is_empty(), "unconsumed direct receipts");
        Ok((hashes, duplicates, unresolved_by_reason, part_receipts,
            replay.is_some() || state == "verified", state))
    };
    let results = plan.packets.par_iter().zip(work.into_par_iter()).enumerate()
        .map(inspect).collect::<Result<Vec<_>>>()?;
    for (p, (local, copies, reasons, rows, verified, state)) in plan.packets.iter().zip(results) {
        accounted += usize::from(!queue["jobs"][&p.digest].is_null());
        hashes.extend(local);
        duplicates.extend(copies.into_iter().map(|(pos, value)| (receipts.len() + pos, value)));
        ensure!(packet_offsets.insert(p.digest.as_str(), (receipts.len(),rows.len())).is_none(), "duplicate packet");
        for (pos, reason) in reasons {
            count(&mut unresolved_by_reason, reason, 1);
            gap_reasons.insert(receipts.len()+pos, reason);
        }
        let mut part_receipts = rows.into_iter();
        for r in &p.requests {
            for (k, part) in r.parts.iter().enumerate() {
                let rc = if verified {
                    part_receipts.next().context("missing verified part")?
                } else {
                    Receipt {
                        state,
                        refs: vec![],
                    }
                };
                let len = part.end - part.start;
                count(&mut parts_by_state, rc.state, 1);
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
    let mut duplicate_sources = HashMap::new();
    let mut copies_by_state = Counts::new();
    for (&copy,target) in &duplicates {
        let id = target["digest"]
            .as_str()
            .context("original digest")?
            .to_owned();
        let pos = target["part"].as_u64().context("original position")? as usize;
        let &(base,size) = packet_offsets.get(id.as_str()).context("original packet")?;
        ensure!((1..=size).contains(&pos), "original outside packet");
        duplicate_sources.insert(copy,base + pos - 1);
        ensure!(
            target["text_sha"] == *hashes.get(&(id, pos)).context("unknown original")?,
            "changed original"
        );
    }
    for &copy in duplicates.keys() {
        let original = resolve_copy(&duplicate_sources,copy)?;
        count(&mut copies_by_state,receipts[original].state,1);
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
        for (span, s) in here.iter().enumerate() {
            let rc = &receipts[s.part];
            let src = pointers[s.part].3;
            let mut context = V::Null;
            if matches!(rc.state, "unresolved" | "partial") &&
                (want || (src.doc == i && src.start == s.at)) {
                let (route, links) = nearby.resolve(i, &here, span, &entries, &rebuilt)?;
                // Reused ranges have their own neighbourhood, not another
                // paid gap. Count the original once, expose each on lookup.
                if src.doc == i && src.start == s.at {
                    let reason = gap_reasons.get(&s.part).copied().unwrap_or("unclassified");
                    let lane = recovery_lane(rc.state, reason, route);
                    count(&mut lanes, lane, 1);
                    if plan_gaps {
                        let (packet, request, part, _) = pointers[s.part];
                        let key = sha(serde_json::to_vec(&(&plan.ledger, packet, request, part))?);
                        let bytes = &rebuilt[i][s.at..s.at + s.len];
                        let row = json!({"packet":packet,"request":request,"part":part,
                            "state":rc.state,"lane":lane,"reason":reason,"document":e.hash,
                            "clean":e.clean,"range":[s.at,s.at+s.len],"text_sha":sha(bytes),
                            "route":route,"context_only":links});
                        ensure!(recovery.insert(key, row).is_none(), "duplicate recovery position");
                    }
                    count(&mut context_routes, &format!("{}:{route}",rc.state), 1);
                    if let Some(reason) = gap_reasons.get(&s.part) {
                        count(&mut unresolved_routes,&format!("{reason}:{route}"),1);
                    }
                }
                if want { context = json!({"route":route,"references":links}); }
            }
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
                let original = resolve_copy(&duplicate_sources,s.part)?;
                links.push(json!({"range":[s.at,s.at+s.len],"state":rc.state,"packet":p,"request":r,"part":n,
                    "original_state":receipts[original].state,"original_gap_reason":gap_reasons.get(&original),
                    "within_part":[s.offset,s.offset+s.len],"original_document":entries[src.doc].hash,
                    "duplicate_of":duplicates.get(&s.part),"checked_quote_topics":topics,
                    "context_only":context}));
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
    ensure!(context_routes.values().sum::<usize>() ==
        ["unresolved","partial"].iter().map(|k| parts_by_state.get(*k).copied().unwrap_or(0)).sum::<usize>(),
        "missing gap context route");
    ensure!(!plan_gaps || recovery.len() == lanes.values().sum::<usize>(), "incomplete recovery plan");
    ensure!(unresolved_routes.values().sum::<usize>() == gap_reasons.len(),"lost direct gap reason");
    Ok(
        json!({"ledger":plan.ledger,"jobs":accounted,"documents":inventory,"origins":occurrence,
        "duplicates_by_original_state":copies_by_state,"unresolved_routes":unresolved_routes,
        "context_routes":context_routes,"recovery_counts":lanes,"recovery":recovery,
        "parts_by_state":parts_by_state,"direct_unresolved_by_reason":unresolved_by_reason,
        "unique_bytes_by_state":paid,"reconstructed_bytes_by_state":states,"exact_reuse_bytes":reused,
        "unique_bytes_by_kind_and_state":by_kind,"documents_all_parts_checked":checked,
        "documents_containing_located_quote":attested,"document":selected,
        "workers":rayon::current_num_threads(),"elapsed_ms":now.elapsed().as_millis()}),
    )
}
// A copy of a failed request isn't a successful extraction. Follow provenance
// without promoting the copy or charging for it as a separate gap.
fn resolve_copy(links: &HashMap<usize,usize>, mut pos: usize) -> Result<usize> {
    let mut seen = std::collections::HashSet::new();
    while let Some(&parent) = links.get(&pos) {
        ensure!(seen.insert(pos), "cyclic duplicate reference");
        pos = parent;
    }
    Ok(pos)
}
#[test]
fn copy_provenance_reaches_original_or_fails_closed() {
    let mut links = HashMap::from([(4,2),(2,1)]);
    assert_eq!(resolve_copy(&links,4).unwrap(),1);
    assert_eq!(resolve_copy(&links,5).unwrap(),5);
    links.insert(1,4);
    assert!(resolve_copy(&links,4).is_err());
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

#[test]
fn replay_does_not_promote_partial_or_repeated_evidence() -> Result<()> {
    let quote = "const MIN: usize = 96;";
    let item = json!({"topic":"FastCDC","claim":"MIN: 96","state":"observed",
        "evidence":[{"part":1,"quote":quote}],"edges":[]});
    let src = json!({"text":quote,"role":"source","kind":"code"});
    let mut data = knowledge::Replay {
        src: vec![
            src.clone(),
            src.clone(),
            src,
            json!({"text":format!("{quote} {quote}")}),
        ],
        refs: vec![],
        intervals: vec![json!({"start":1,"end":2,"knowledge":{"items":[item],"skipped":[]}})],
        partial: BTreeMap::from([
            (2, vec![json!({"checked":item})]),
            (3, vec![json!({"checked":item})]),
        ]),
    };
    let rows = replay_receipts(&data)?;
    assert_eq!(
        rows.iter()
            .map(|r| (r.state, r.refs.len()))
            .collect::<Vec<_>>(),
        [
            ("unresolved", 0),
            ("checked", 1),
            ("partial", 1),
            ("partial", 0)
        ]
    );
    data.partial.insert(1, vec![json!({"checked":item})]);
    assert!(replay_receipts(&data).is_err());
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
