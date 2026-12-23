//! Diagnose held corrections without mutating the immutable verdict, the
//! queue, or the knowledge map. A candidate is NOT a completed source.
use super::*;

type Stats = BTreeMap<&'static str, usize>;

fn count(stats: &mut Stats, name: &'static str) {
    *stats.entry(name).or_default() += 1;
}

// Keep the original numbering and the entire source even for a one-item
// check. A line from a neighbouring slot must never become evidence.
fn classify(src: &[V], req: &V, item: &V, accepted: &mut Vec<V>) -> Result<(&'static str, usize)> {
    let single = json!({"p0001":{"items":[item],"reason":""}});
    let checked = evaluate_slots(src, single, 0, 0)?;
    if !checked["invalid"]
        .as_array()
        .context("invalid list")?
        .is_empty()
    {
        return Ok(("invalid_text_or_lines", 0));
    }
    if pipeline::screen(&checked, req).is_err() {
        return Ok(("test_as_product", 0));
    }
    for issue in checked["report"]["issues"].as_array().context("issues")? {
        if !issue["edge"].is_u64() {
            return Ok((
                match issue["reason"].as_str() {
                    Some("number missing from citation") => "number_not_supported",
                    _ => "claim_not_supported",
                },
                0,
            ));
        }
    }
    let Ok(answer) = supported(&checked, src) else {
        return Ok(("unsupported", 0));
    };
    contract::validate(src, &answer)?;
    ensure!(
        answer["items"].as_array().is_some_and(|a| a.len() == 1),
        "candidate count"
    );
    accepted.push(answer["items"][0].clone());
    Ok((
        "individual_candidates",
        checked["report"]["issues"].as_array().unwrap().len(),
    ))
}

fn report(src: &[V], req: &V, result: V, stats: &mut Stats, accepted: &mut Vec<V>) -> Result<()> {
    let mut output = json!({"p0001":result});
    // A provider may emit both a skip reason and items for one section.
    // This is malformed content, NOT a failed receipt check. Account for
    // its entire slot separately, never silently drop the reason to pass it.
    let raw_count = |v: &V| v["items"].as_array().map_or(0, Vec::len);
    let malformed = result["items"].as_array().is_some_and(|items| {
        !result["reason"]
            .as_str()
            .is_some_and(|s| items.is_empty() != s.trim().is_empty())
    });
    let sections = sections::unpack(src, &mut output);
    if malformed || sections.is_err() {
        let n = if result["items"].is_array() {
            raw_count(&result)
        } else {
            result
                .as_object()
                .context("section object")?
                .values()
                .map(raw_count)
                .sum()
        };
        count(stats, "malformed_slots");
        *stats.entry("malformed_items").or_default() += n;
        return Ok(());
    }
    let mut sections = sections?;
    sections::locate(src, &output, &mut sections)?;
    let rows = output["p0001"]["items"].as_array().context("items")?;
    if rows.is_empty() {
        count(stats, "empty_slots");
        return Ok(());
    }
    let mut supported_n = 0;
    for (i, item) in rows.iter().enumerate() {
        let (class, held_edges) = classify(src, req, item, accepted)?;
        if class == "individual_candidates" {
            let last = accepted.last_mut().context("missing candidate")?;
            *last = json!({"checked":last,"ordinal":i+1,"withheld_edges":held_edges});
        }
        count(stats, class);
        count(stats, "claims");
        *stats.entry("withheld_edges").or_default() += held_edges;
        supported_n += usize::from(class == "individual_candidates");
    }
    let missing = sections.iter().filter(|r| r["anchored"] != true).count();
    *stats.entry("unanchored_nonempty_slot_ranges").or_default() += missing;
    count(
        stats,
        if supported_n == 0 {
            "no_individual_candidates"
        } else if supported_n == rows.len() {
            "all_individually_valid_but_held"
        } else {
            "partially_valid_but_held"
        },
    );
    Ok(())
}

fn check_dir(
    dir: &Path,
    digest: &str,
    pos: usize,
    pass: usize,
    src: &[V],
    stats: &mut Stats,
    candidates: &mut Vec<V>,
) -> Result<Option<(String, String, Option<V>)>> {
    let grouped = dir.join("group").try_exists()?;
    let verdict = dir.join(if grouped { "group-review" } else { "review.v3" });
    if !verdict.try_exists()? {
        return Ok(None);
    }
    let review: V = read(&verdict)?;
    if review["status"] != "held" {
        return Ok(None);
    }
    let req: V = read(&dir.join("input"))?;
    ensure!(
        bounds(&req, digest, pos, src.len())? == pos + 1 && req["metadata"]["round"] == pass,
        "unexpected repair bounds"
    );
    let unit = &src[pos..=pos];
    preflight(unit, &req["body"])?;
    pipeline::outbound(unit)?;
    let (path, envelope, index, len) = if grouped {
        let (path, g, index) = pack::bound_member(dir, &req)?;
        ensure!(review["group"] == g["work_id"], "group review mismatch");
        let len = g["metadata"]["members"]
            .as_array()
            .context("members")?
            .len();
        (path, g, index, len)
    } else {
        ensure!(
            review["work_id"] == req["work_id"],
            "single review mismatch"
        );
        (dir.to_owned(), req.clone(), 0, 1)
    };
    let (proof, bytes) = verified_reply(&path, &envelope)?;
    ensure!(
        proof["http"] == 200
            && proof["reply"] == review["reply"]
            && !path.join("transport-hold").try_exists()?,
        "unverified response"
    );
    count(stats, "held");
    let link = (
        req["work_id"].as_str().context("work id")?.to_owned(),
        req["metadata"]["parent"].as_str().context("parent id")?.to_owned(),
    );
    let raw: V = serde_json::from_slice(&bytes)?;
    let Ok((slots, _, _)) =
        contract::decode(&json!({"response":{"body":raw,"status_code":200},"error":null}))
    else {
        count(stats, "undecodable");
        return Ok(Some((link.0, link.1, None)));
    };
    ensure!(
        slots
            .as_object()
            .is_some_and(|o| o.len() == len && (0..len).all(|i| o.contains_key(&slot(i)))),
        "changed response slots"
    );
    let mut items = Vec::new();
    report(unit, &req, slots[slot(index)].clone(), stats, &mut items)?;
    for mut item in items {
        item["origin"] = json!({"digest":digest,"position":pos+1,"document":unit[0]["id"],
            "start":unit[0]["start"],"work":req["work_id"],"request":envelope["work_id"],
            "reply":proof["reply"],"slot":slot(index)});
        candidates.push(item);
    }
    let skipped = (review["reason"] == "unaccounted source part 1"
        && gap_kind(&slots[slot(index)]) == "explicit_skip").then(|| proof["reply"].clone());
    Ok(Some((link.0, link.1, skipped)))
}

// Compare only within one source position. Preserve the selected reply's
// original multiplicity and provenance, not extra votes from earlier tries.
fn merge_previous(rows: &mut Vec<V>, older: Vec<V>) {
    let seen: std::collections::HashSet<_> =
        rows.iter().map(|r| r["checked"].to_string()).collect();
    rows.extend(older.into_iter().filter(|r| !seen.contains(&r["checked"].to_string())));
}

#[test]
fn previous_evidence_is_not_a_second_vote() {
    let row = |line, pass| json!({"checked":{"line":line},"origin":{"pass":pass}});
    let mut rows = vec![row(1,4)];
    merge_previous(&mut rows, vec![row(1,3),row(2,3),row(2,3)]);
    merge_previous(&mut rows, vec![row(2,2),row(3,2)]);
    assert_eq!(rows, vec![row(1,4),row(2,3),row(2,3),row(3,2)]);
    let mut empty = vec![];
    merge_previous(&mut empty, vec![row(1,3)]);
    assert_eq!(empty, vec![row(1,3)]);
}

// inspect() persists these instead of review.v3. They can establish
// ancestry, but their payload is never a source of partial claims.
fn held_ancestor(dir: &Path, digest: &str, pos: usize, pass: usize, src: &[V]) -> Result<(String, String)> {
    ensure!(!dir.join("group").try_exists()? && !dir.join("review.v3").try_exists()?
        && !dir.join("transport-hold").try_exists()?, "unexpected repair verdict");
    let incomplete = dir.join("incomplete").try_exists()?;
    ensure!(incomplete != dir.join("format-hold").try_exists()?, "missing or ambiguous hold");
    let req: V = read(&dir.join("input"))?;
    ensure!(bounds(&req, digest, pos, src.len())? == pos + 1
        && req["metadata"]["round"] == pass, "wrong hold position");
    preflight(&src[pos..=pos], &req["body"])?;
    let (receipt, bytes) = verified_reply(dir, &req)?;
    let raw: V = serde_json::from_slice(&bytes)?;
    let (file, status) = if incomplete { ("incomplete", "incomplete") } else { ("format-hold", "held") };
    let hold: V = read(&dir.join(file))?;
    ensure!(receipt["http"] == 200 && receipt["reply"] == hold["reply"]
        && hold["work_id"] == req["work_id"] && hold["status"] == status
        && (raw["status"] == "incomplete") == incomplete, "changed hold");
    Ok((req["work_id"].as_str().context("work id")?.to_owned(),
        req["metadata"]["parent"].as_str().context("parent id")?.to_owned()))
}

// Use only the original direct slot belonging to this exact repair chain.
// In particular a neighbour's "test" tag must not migrate to another source.
fn primary_slot(src: &[V], body: &V, slots: &V, index: usize) -> Result<Vec<V>> {
    ensure!(index < src.len(), "slot outside original request");
    preflight(src, body)?;
    let Some(fields) = slots.as_object() else { return Ok(vec![]); };
    if fields.len() != src.len() || (0..src.len()).any(|i| !fields.contains_key(&slot(i))) {
        return Ok(vec![]);
    }
    let key = slot(index);
    let bound: V = serde_json::from_str(body["input"].as_str().context("input")?)?;
    let isolated = json!({"body":{"input":json!({"p0001":bound[&key]}).to_string()}});
    let mut rows = Vec::new();
    report(&src[index..=index], &isolated, slots[&key].clone(), &mut Stats::new(), &mut rows)?;
    Ok(rows)
}

fn primary(dir: &Path, digest: &str, pos: usize, parent: &str, src: &[V]) -> Result<Vec<V>> {
    let lane = dir.ancestors().nth(3).context("missing original request")?;
    let req: V = read(&lane.join("input"))?;
    ensure!(req["work_id"] == parent, "unrelated original request");
    if req["metadata"]["legacy"].is_string() || lane.join("local-hold").try_exists()? {
        return Ok(vec![]); // Legacy Batch uses a different, non-slot response.
    }
    let first = lane.file_name().and_then(|s| s.to_str()).context("lane")?
        .parse::<usize>()?.checked_sub(1).context("zero lane")?;
    let end = bounds(&req, digest, first, src.len())?;
    ensure!((first..end).contains(&pos), "wrong original position");
    if !lane.join("review.v3").try_exists()? { return Ok(vec![]); }
    let review: V = read(&lane.join("review.v3"))?;
    let (proof, bytes) = verified_reply(lane, &req)?;
    ensure!(proof["http"] == 200 && proof["reply"] == review["reply"]
        && review["status"] == "held" && review["work_id"] == parent
        && !lane.join("transport-hold").try_exists()?, "unexpected original verdict");
    let raw: V = serde_json::from_slice(&bytes)?;
    let (slots, _, _) = contract::decode(
        &json!({"response":{"body":raw,"status_code":200},"error":null}))?;
    let index = pos - first;
    let mut rows = primary_slot(&src[first..end], &req["body"], &slots, index)?;
    for item in &mut rows {
        item["origin"] = json!({"digest":digest,"position":pos+1,"document":src[pos]["id"],
            "start":src[pos]["start"],"work":parent,"request":parent,
            "reply":proof["reply"],"slot":slot(index)});
    }
    Ok(rows)
}

// Local observation, not a claim by the provider. Only on an exhausted,
// verified skip, never a replacement for a claim from an earlier response.
// An isolated directive may be commented out, conditional or in a sample:
// report the exact spelling only. Do not infer inclusion or a graph edge.
fn header_observation(unit: &V) -> Option<V> {
    static HEADER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^#[ \t]*include[ \t]*(?:<[-+a-zA-Z0-9_./]+>|"[-+a-zA-Z0-9_./]+")$"#).unwrap()
    });
    if unit["role"] != "source" || !matches!(unit["kind"].as_str(), Some("code" | "test")) {
        return None;
    }
    let text = unit["text"].as_str()?.trim();
    if text.is_empty() || !text.lines().all(|l| HEADER.is_match(l.trim())) {
        return None;
    }
    let scope = match (unit["revision"].as_str(), unit["kind"].as_str()) {
        (Some("reference"), _) => "В справочном фрагменте",
        (_, Some("test")) => "Во фрагменте теста",
        _ => "Во фрагменте кода",
    };
    let literal = text.lines().map(str::trim).collect::<Vec<_>>().join(" ");
    let fact = json!({"state":"observed","topic":"Директивы #include",
        "claim":format!("{scope} записано: {literal}"),"edges":[],
        "evidence":[{"part":1,"quote":text}]});
    let src = std::slice::from_ref(unit);
    pipeline::outbound(src).ok()?;
    contract::check_item(src, &fact).ok()?;
    Some(fact)
}

#[test]
fn literal_header_is_not_evidence_of_a_dependency() {
    let mut unit = json!({"kind":"code","revision":"reference","role":"source",
        "text":"#include <cmath>\n# include \"ggml.h\""});
    let fact = header_observation(&unit).unwrap();
    assert_eq!(fact["edges"], json!([]));
    assert_eq!(fact["state"], "observed");
    assert_eq!(fact["evidence"][0]["quote"], unit["text"]);
    assert!(fact["claim"].as_str().unwrap().contains("справочном"));
    unit["role"] = json!("assistant");
    assert!(header_observation(&unit).is_none());
    unit["role"] = json!("source");
    for invalid in ["", "#include HEADER", "#include <x>\nrun();", "#include </x\"",
                    "#include <x> // disabled", "#include \"sk-aaaaaaaaaaaaaaaaaaaaaaaaaaaa\""] {
        unit["text"] = json!(invalid);
        assert!(header_observation(&unit).is_none());
    }
}
fn packet(root: &Path, p: &Packet, pass: usize, history: bool) -> Result<(Stats, Vec<V>)> {
    let mut stats = Stats::new();
    let mut items = Vec::new();
    let mut held = BTreeMap::new();
    for mode in ["waves", "legacy"] {
        let path = root.join("direct").join(mode).join(&p.digest);
        if !path.try_exists()? {
            continue;
        }
        for lane in fs::read_dir(path)? {
            let lane = lane?;
            if mode == "legacy" && lane.file_name() == "ready" && lane.file_type()?.is_file() {
                continue;
            }
            let repairs = lane.path().join("repair");
            if !repairs.try_exists()? {
                continue;
            }
            for unit in fs::read_dir(repairs)? {
                let unit = unit?;
                let dir = unit.path().join(pass.to_string());
                if !dir.try_exists()? {
                    continue;
                }
                let pos = unit
                    .file_name()
                    .to_string_lossy()
                    .parse::<usize>()?
                    .checked_sub(1)
                    .context("zero part")?;
                ensure!(held.insert(pos, dir).is_none(), "repeated repair position");
            }
        }
    }
    if held.is_empty() {
        return Ok((stats, items));
    }
    let mut src = vec![];
    provider::visit_inputs(root, p, |_, items| {
        src.extend(items);
        Ok(())
    })?;
    for (pos, dir) in held {
        let mut rows = Vec::new();

        let link = check_dir(&dir, &p.digest, pos, pass, &src, &mut stats, &mut rows)
            .with_context(|| format!("position {}", pos + 1))?;
        if let (true, Some((_, mut parent, skipped))) = (history, link) {
            ensure!(pass == OPERATOR_PASS, "history requires terminal review");
            for prior in (2..pass).rev() {
                let path = dir.with_file_name(prior.to_string());
                let mut older = Vec::new();
                let link = check_dir(
                    &path, &p.digest, pos, prior, &src, &mut Stats::new(), &mut older,
                )?;
                let (work, next) = match link {
                    Some((work, next, _)) => (work, next),
                    None => held_ancestor(&path, &p.digest, pos, prior, &src)?,
                };
                ensure!(work == parent, "unrelated earlier repair");
                merge_previous(&mut rows, older);
                parent = next;
            }
            let old = rows.len();
            merge_previous(&mut rows, primary(&dir, &p.digest, pos, &parent, &src)?);
            if rows.is_empty() {
                if let Some(reply) = skipped {
                    if let Some(mut checked) = header_observation(&src[pos]) {
                        checked["derived"] = json!("literal-header");
                        rows.push(json!({"checked":checked,
                            "origin":{"digest":p.digest,"position":pos+1,"document":src[pos]["id"],
                            "start":src[pos]["start"],"reply":reply}}));
                        count(&mut stats, "local_header_observations");
                    }
                }
            } else if rows.len() > old {
                count(&mut stats, if old == 0 { "new_positions" } else { "enriched_positions" });
                *stats.entry("added_from_original").or_default() += rows.len() - old;
            }
        }
        items.extend(rows);
    }
    Ok((stats, items))
}

// Rebuild from the immutable inputs and verified response hashes, never
// from an editable held-review export. Keep position and attempt distinct
// from accepted intervals. No payment or queue mutation is possible here.
pub(in crate::project_batch) fn partial_rows(
    root: &Path,
    p: &Packet,
) -> Result<BTreeMap<usize, Vec<V>>> {
    let (_, items) = packet(root, p, OPERATOR_PASS, true)?;
    let mut by_position = BTreeMap::<usize, Vec<V>>::new();
    for item in items {
        let pos = item["origin"]["position"]
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .and_then(|i| i.checked_sub(1))
            .context("invalid held position")?;
        by_position.entry(pos).or_default().push(item);
    }
    Ok(by_position)
}

fn group(items: impl Iterator<Item = V>) -> Result<BTreeMap<String, Vec<V>>> {
    let mut groups = BTreeMap::<String, Vec<V>>::new();
    for item in items {
        let c = &item["checked"];
        let key = [
            c["topic"].as_str().context("topic")?,
            c["state"].as_str().context("state")?,
            c["claim"].as_str().context("claim")?,
        ];
        groups
            .entry(sha(serde_json::to_vec(&key)?))
            .or_default()
            .push(item);
    }
    Ok(groups)
}

pub fn audit_repairs(root: &Path, pass: usize, save_review: bool) -> Result<V> {
    ensure!((2..=OPERATOR_PASS).contains(&pass), "unknown repair pass");
    let before = queue_snapshot(root)?;
    let (manifest, _) = active(root)?;
    ensure!(
        before["plan"] == sha(fs::read(root.join("plan.json"))?)
            && read::<V>(&root.join("verified.json"))?["sha"] == before["plan"],
        "unverified plan"
    );
    let packets = manifest
        .packets
        .par_iter()
        .enumerate()
        .map(|(i, p)| packet(root, p, pass, false).with_context(|| format!("packet {}", i + 1)))
        .collect::<Result<Vec<_>>>()?;
    let (packets, items): (Vec<_>, Vec<_>) = packets.into_iter().unzip();
    ensure!(
        before["projection"] == queue_snapshot(root)?["projection"],
        "projection changed"
    );
    let mut total = Stats::new();
    for stats in &packets {
        for (&k, &v) in stats {
            *total.entry(k).or_default() += v;
        }
    }
    let groups = group(items.into_iter().flatten())?;
    let n = groups.values().map(Vec::len).sum::<usize>();
    ensure!(
        n == total
            .get("individual_candidates")
            .copied()
            .unwrap_or_default(),
        "lost occurrence"
    );
    let mut summary = json!({"pass":pass,"projection":before["projection"],"packets":packets,"total":total,"promoted":0,
        "distinct_topic_state_claim":groups.len(),"repeat_occurrences":n-groups.len()});
    if save_review {
        let dir = root.join("held-review");
        fs::create_dir_all(&dir)?;
        let mut tmp = NamedTempFile::new_in(&dir)?;
        serde_json::to_writer(
            tmp.as_file_mut(),
            &json!({"format":"held-v1","approved":false,"plan":before["plan"],
            "pass":pass,"projection":before["projection"],"groups":groups}),
        )?;
        tmp.as_file().sync_all()?;
        let id = sha(fs::read(tmp.path())?);
        let path = dir.join(format!("{id}.json"));
        if path.try_exists()? {
            ensure!(sha(fs::read(&path)?) == id, "modified review file");
        } else {
            tmp.persist_noclobber(&path)?;
        }
        summary["review_sha256"] = json!(id);
    }
    Ok(summary)
}

#[test]
fn a_contradictory_section_is_reported_without_approving_or_halting() -> Result<()> {
    let src = [json!({"text":"строка\n".repeat(240)})];
    let mut stats = Stats::new();
    report(
        &src,
        &V::Null,
        json!({"items":[{}],"reason":"ambiguous"}),
        &mut stats,
        &mut Vec::new(),
    )?;
    report(
        &src,
        &V::Null,
        json!({"lines_000001_000112":{"items":[{},{}],"reason":"ambiguous"}}),
        &mut stats,
        &mut Vec::new(),
    )?;
    report(
        &src,
        &V::Null,
        json!({"items":[],"reason":"empty"}),
        &mut stats,
        &mut Vec::new(),
    )?;
    assert_eq!(stats["malformed_slots"], 2);
    assert_eq!(stats["malformed_items"], 3);
    assert_eq!(stats["empty_slots"], 1);
    assert!(!stats.contains_key("individual_candidates"));
    Ok(())
}

#[test]
#[ignore = "requires local verified project and immutable direct receipts"]
fn reconcile_original_claims() -> Result<()> {
    let root = PathBuf::from(std::env::var_os("WENLAN_TRACE_ROOT").context("workspace")?);
    let (manifest, _) = active(&root)?;
    let counters = manifest.packets.par_iter().enumerate().map(|(i,p)| {
        let (stats, items) = packet(&root, p, OPERATOR_PASS, true)
            .with_context(|| format!("packet {}", i+1))?;
        let mut out = [items.len(), 0, 0, 0];
        for (j,k) in ["new_positions","enriched_positions","added_from_original"].iter().enumerate() {
            out[j+1] = stats.get(k).copied().unwrap_or(0);
        }
        Ok(out)
    }).collect::<Result<Vec<_>>>()?;
    let mut total = [0usize; 4];
    for row in counters { for i in 0..4 { total[i] += row[i]; } }
    eprintln!("partial occurrences, new positions, enriched positions, new occurrences: {total:?}");
    ensure!(total[0] >= total[3] && total[3] >= total[1]+total[2], "bad coverage");
    Ok(())
}

#[test]
fn original_requires_exact_slot_and_preserves_test_scope() -> Result<()> {
    let src = [
        json!({"id":"a","start":0,"kind":"code","revision":"current","text":"const N: usize = 43;"}),
        json!({"id":"b","start":0,"kind":"test","revision":"current","text":"const N: usize = 42;"})
    ];
    let body = request("project", &src)?;
    let item = json!({"topic":"Параметр","state":"observed","claim_ru":"Значение N равно 42","lines":[1],"edges":[]});
    let mut slots = json!({"p0001":{"items":[item],"reason":""},"p0002":{"items":[item],"reason":""}});
    assert!(primary_slot(&src, &body, &slots, 0)?.is_empty());
    assert_eq!(primary_slot(&src, &body, &slots, 1)?.len(), 1);
    slots["p0002"]["items"][0]["state"] = json!("implemented");
    assert!(primary_slot(&src, &body, &slots, 1)?.is_empty());
    slots.as_object_mut().unwrap().remove("p0001");
    assert!(primary_slot(&src, &body, &slots, 1)?.is_empty());
    assert!(primary_slot(&src, &body, &slots, 2).is_err());
    Ok(())
}

#[test]
fn separate_evidence_does_not_relax_a_held_source() -> Result<()> {
    let src = [
        json!({"id":"src","start":0,"kind":"code","revision":"current","text":"const N: usize = 42;"}),
    ];
    let req = json!({"body":request("project",&src)?});
    let ok = json!({"topic":"Параметр","state":"observed","claim_ru":"Значение N равно 42","lines":[1],"edges":[]});
    let mut wrong = ok.clone();
    wrong["claim_ru"] = json!("Значение N равно 43");
    let mut misplaced = ok.clone();
    misplaced["lines"] = json!([2]);
    let reply = json!({"items":[ok,wrong,misplaced],"reason":""});
    let mut stats = Stats::new();
    let mut accepted = Vec::new();
    report(&src, &req, reply.clone(), &mut stats, &mut accepted)?;
    assert_eq!(accepted.len(), 1);
    assert_eq!(accepted[0]["ordinal"], 1);
    let single = json!({"items":[accepted[0]["checked"]],"skipped":[]});
    contract::validate(&src, &single)?;
    let changed = [json!({"id":"src","start":0,"kind":"code","revision":"current","text":"const N: usize = 43;"})];
    assert!(contract::validate(&changed, &single).is_err());
    let mut other = accepted[0].clone();
    other["checked"]["state"] = json!("proposed");
    let groups = group(vec![accepted[0].clone(), other, accepted.pop().unwrap()].into_iter())?;
    assert_eq!(groups.len(), 2);
    assert_eq!(groups.values().map(Vec::len).sum::<usize>(), 3);
    assert_eq!(stats["individual_candidates"], 1);
    assert_eq!(stats["number_not_supported"], 1);
    assert_eq!(stats["invalid_text_or_lines"], 1);
    assert_eq!(stats["partially_valid_but_held"], 1);
    let check = evaluate_slots(&src, json!({"p0001":reply}), 0, 0)?;
    assert!(supported(&check, &src).is_err());
    Ok(())
}
