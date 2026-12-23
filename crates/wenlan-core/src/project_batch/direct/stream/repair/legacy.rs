//! Recover a completed, previously reviewed Batch locally. Never create a
//! second Batch or use a missing/filtered reply as permission to send.
use super::*;
// Map a legacy single-source quote to its original document. Cross-source
// claims cannot be silently reattributed to a single slot.
fn extract(src: &[V], answer: &V, which: usize) -> Result<V> {
    let mut items = vec![];
    for x in answer["items"].as_array().context("batch items")? {
        let evidence = x["evidence"].as_array().context("batch proof")?;
        if !evidence.iter().any(|q| q["part"] == which + 1) {
            continue;
        }
        ensure!(
            evidence.iter().all(|q| q["part"] == which + 1),
            "multiple sources"
        );
        let mut item = x.clone();
        for proof in item["evidence"].as_array_mut().context("evidence")? {
            proof["part"] = json!(1);
        }
        items.push(item);
    }
    ensure!(!items.is_empty(), "no claim");
    let unit = &src[which..=which];
    let answer = json!({"items":items,"skipped":[]});
    let report = review::inspect(unit, &answer, &mut BTreeMap::new())?;
    let check = json!({"knowledge":answer,"report":report,"invalid":[]});
    let req = json!({"body":{"input":json!({"p0001":unit[0]}).to_string()}});
    pipeline::screen(&check, &req)?;
    let clean = supported(&check, unit)?;
    contract::validate(unit, &clean)?;
    Ok(json!({"knowledge":clean,"held_edges":check["report"]["issues"]}))
}
fn explain(result: &str) -> &'static str {
    match result {
        "unsupported quote" => "В доказательстве не найдено дословное совпадение с текстом.",
        "number missing from citation" => {
            "Приведи строки со всеми числовыми значениями. Не преобразуй числа и единицы."
        }
        "unsubstantiated graph edge" => {
            "Связь не подтверждена. Укажи строки с обоими узлами или не создавай ребро."
        }
        _ => "Тезис не прошёл проверку фактов, полноты или происхождения.",
    }
}
// A renewed diagnostic review can change its report digest without changing
// the paid response. Only replay may use this compatibility path, after load
// verifies today's plan, report, checked answers and raw provider file. The
// request, source range, reason and work identity must still match exactly.
fn matches_input(mut saved: V, expected: &V, plan: bool) -> bool {
    if !plan && saved["metadata"]["review"].as_str().is_some_and(|s| {
        s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
    }) {
        saved["metadata"]["review"] = expected["metadata"]["review"].clone();
    }
    &saved == expected
}

#[test]
fn replay_only_tolerates_diagnostic_digest_rotation() {
    let saved = json!({"metadata":{"review":"a".repeat(64),"first":1},"body":"old"});
    let mut current = saved.clone();
    current["metadata"]["review"] = json!("b".repeat(64));
    assert!(matches_input(saved.clone(), &current, false));
    assert!(!matches_input(saved.clone(), &current, true));
    let mut changed = saved.clone();
    changed["metadata"]["first"] = json!(2);
    assert!(!matches_input(changed, &current, false));
    current["body"] = json!("different");
    assert!(!matches_input(saved, &current, false));
}

pub(super) fn load(
    dir: &Path,
    p: &Packet,
    ordinal: usize,
    job: &V,
    plan: bool,
) -> Result<(Vec<V>, Vec<Task>, usize)> {
    let root = dir.parent().context("workspace")?;
    ensure!(
        job["phase"] == "review"
            && job["provider_status"] == "completed"
            && !dir.join("waves").join(&p.digest).is_dir(),
        "not a separate reviewed Batch"
    );
    let report_bytes = fs::read(root.join(format!("{}.review.json", p.digest)))?;
    let manifest: V = read(&root.join("reviewed-wave.json"))?;
    let proof = &manifest["packets"][&p.digest];
    ensure!(
        manifest["plan"] == sha(fs::read(root.join("plan.json"))?)
            && proof["batch"] == job["batch"]
            && proof["checked"] == job["checked_hash"]
            && proof["report"] == sha(&report_bytes),
        "unverified legacy review"
    );
    let report: V = serde_json::from_slice(&report_bytes)?;
    let checked = fs::read(root.join(format!("{}.checked.json", p.digest)))?;
    ensure!(
        job["checked_hash"] == sha(&checked),
        "changed checked answers"
    );
    let checked: V = serde_json::from_slice(&checked)?;
    let key = job["response_file"]
        .as_str()
        .context("missing paid output")?;
    ensure!(
        key.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "invalid result name"
    );
    let bytes = fs::read(root.join(format!("{key}.result")))?;
    ensure!(
        report["files"]["response_file"] == sha(&bytes),
        "paid response changed"
    );
    let mut raw = HashMap::new();
    for line in bytes.split(|b| *b == b'\n').filter(|v| !v.is_empty()) {
        let v: V = serde_json::from_slice(line)?;
        ensure!(
            raw.insert(v["custom_id"].as_str().context("id")?.to_owned(), v)
                .is_none(),
            "duplicate response"
        );
    }
    let mut src = vec![];
    let mut requests = vec![];
    provider::visit_inputs(root, p, |r, parts| {
        requests.push((src.len(), r.key.clone(), parts.len()));
        src.extend(parts);
        Ok(())
    })?;
    let folder = dir.join("legacy").join(&p.digest);
    let mut rows = vec![];
    let mut todo = vec![];
    let mut exhausted = 0;
    for (i, (first, id, len)) in requests.into_iter().enumerate() {
        let original = raw.remove(&id).context("missing provider receipt")?;
        let (answer, _, _) = contract::decode(&original)?;
        let batch = &src[first..first + len];
        let rejected = checked["rejected"][&id].as_str();
        if rejected.is_none() {
            let row = checked["accepted"]
                .as_array()
                .context("accepted")?
                .iter()
                .find(|r| r["id"] == id)
                .context("missing acceptance")?;
            ensure!(row["knowledge"] == answer, "changed accepted legacy result");
        }
        for j in 0..len {
            let pos = first + j;
            let unit = &src[pos];
            if let Ok(mut value) = extract(batch, &answer, j) {
                value["digest"] = json!(p.digest);
                value["start"] = json!(pos);
                value["end"] = json!(pos + 1);
                value["id"] = json!(sha(json!([id, j, proof["report"]]).to_string()));
                rows.push(value);
                continue;
            }
            if pipeline::outbound(std::slice::from_ref(unit)).is_err() {
                continue;
            }
            let lane = folder.join((pos + 1).to_string());
            let body = request("Проверка источника", std::slice::from_ref(unit))?;
            let message = explain(rejected.unwrap_or(""));
            let m = json!({"first":pos+1,"end":pos+1,"packet":ordinal,"packet_parts":src.len(),"body_sha":sha(body.to_string()),"digest":p.digest,"legacy":id,"review":proof["report"],"reason":message,"source_positions":[[i+1,j+1]]});
            let input = json!({"metadata":m,"body":body,"work_id":work_id(&m)});
            if plan && !lane.join("input").is_file() {
                fs::create_dir_all(&lane)?;
                save(&lane.join("input"), &input)?;
            }
            ensure!(
                matches_input(read::<V>(&lane.join("input"))?, &input, plan),
                "legacy input changed: packet {ordinal}, position {}", pos + 1
            );
            let (mut accepted, mut tasks, n) = chain(&lane, &p.digest, pos, &src, vec![], plan)?;
            rows.append(&mut accepted);
            todo.append(&mut tasks);
            exhausted += n;
        }
    }
    ensure!(raw.is_empty(), "unmatched legacy response");
    if plan {
        save(
            &folder.join("ready"),
            &json!({"report":proof["report"],"digest":p.digest}),
        )?;
    }
    Ok((rows, todo, exhausted))
}
#[test]
fn legacy_valid_neighbor_is_free_but_cross_source_is_not_a_single_fact() -> Result<()> {
    let src = [
        json!({"text":"X = 32","kind":"code"}),
        json!({"text":"Y = 15","kind":"code"}),
    ];
    let mut a = json!({"items":[{"topic":"X","claim":"Значение X = 32","state":"implemented","edges":[],"evidence":[{"part":1,"quote":"X = 32"}]}]});
    assert!(extract(&src, &a, 0).is_ok());
    assert!(extract(&src, &a, 1).is_err());
    a["items"][0]["evidence"]
        .as_array_mut()
        .unwrap()
        .push(json!({"part":2,"quote":"Y = 15"}));
    assert!(extract(&src, &a, 0).is_err());
    Ok(())
}
