//! Paid work is reserved by packet and offset, not by the previous response id.
//! A retry can therefore replace the head without paying twice for later slots.
use super::*;
use std::path::PathBuf;
use std::time::Instant;

// Check exact wire content, not names. A pre-paid fragment elsewhere in
// the project is not allowed to consume another benchmark slot.
pub(super) fn prior_inputs(
    root: &Path,
    m: &Manifest,
    q: &V,
    cursor: &V,
) -> Result<HashMap<String, (String, usize)>> {
    // Parallelize verification, not tie-breaking. The earliest occurrence
    // must be identical at every Rayon width and after a process restart.
    let histories = m
        .packets
        .par_iter()
        .map(|p| -> Result<Vec<String>> {
            let prior = if !q["jobs"][&p.digest].is_null() {
                usize::MAX
            } else {
                cursor["packets"][&p.digest].as_u64().unwrap_or(0) as usize
            };
            if prior == 0 {
                return Ok(Vec::new());
            }
            let mut hashes = Vec::new();
            provider::visit_inputs(root, p, |_, rows| {
                for r in rows {
                    if hashes.len() < prior {
                        hashes.push(sha(r["text"].as_str().context("previous input")?));
                    }
                }
                Ok(())
            })?;
            Ok(hashes)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut seen = HashMap::new();
    for (p, hashes) in m.packets.iter().zip(histories) {
        for (i, hash) in hashes.into_iter().enumerate() {
            seen.entry(hash)
                .or_insert_with(|| (p.digest.clone(), i + 1));
        }
    }
    Ok(seen)
}

pub(super) fn slot(dir: &Path, meta: &V) -> Result<PathBuf> {
    let first = meta["first"].as_u64().filter(|i| *i > 0).context("start")?;
    Ok(dir
        .join("waves")
        .join(hash_id(&meta["digest"])?)
        .join(first.to_string()))
}

fn same_input(a: &V, b: &V) -> bool {
    let mut old = a.clone();
    old["metadata"]["after"] = b["metadata"]["after"].clone();
    old == *b && b["metadata"].get("replaces").is_none()
}

pub(super) fn attach(lane: &Path, record: &V, dst: &Path) -> Result<()> {
    let old: V = read(&lane.join("input"))?;
    ensure!(
        same_input(&old, record),
        "held reply belongs to different input; refusing duplicate"
    );
    let proof: V = read(&lane.join("receipt"))
        .context("no verified transport receipt; never repeat a reserved request")?;
    let src = lane.join("response");
    ensure!(
        proof["request"] == sha(old.to_string())
            && proof["reply"] == sha(fs::read(&src)?)
            && proof["http"] == 200,
        "held response changed or failed"
    );
    fs::hard_link(&src, dst).context("attach paid response without replacement")?;
    Ok(())
}

pub(super) fn check_slots(rows: &[V]) -> Result<()> {
    ensure!(!rows.is_empty(), "empty wave");
    let first = &rows[0]["metadata"];
    let mut offset = first["first"]
        .as_u64()
        .filter(|v| *v > 0)
        .context("start")?;
    for r in rows {
        let m = &r["metadata"];
        let end = m["end"].as_u64().context("end")?;
        ensure!(
            m["first"] == offset
                && end >= offset
                && end <= first["packet_parts"].as_u64().context("parts")?
                && m["packet"] == first["packet"]
                && m["digest"] == first["digest"]
                && m["after"] == first["after"]
                && m["source_positions"]
                    .as_array()
                    .is_some_and(|p| p.len() as u64 == end - offset + 1)
                && m.get("replaces").is_none()
                && m["body_sha"] == sha(r["body"].to_string())
                && r["body"]["model"] == contract::MODEL
                && r["body"]["store"] == false,
            "unsafe or noncontiguous wave"
        );
        offset = end.checked_add(1).context("invalid end")?;
    }
    Ok(())
}

// A definite refusal is a terminal, locally accounted result. Never split,
// paraphrase or retry the rejected material, and never treat other 400s as one.
pub(super) fn refused(http: u64, raw: &V) -> bool {
    if http != 400 || raw["error"]["type"] != "invalid_request_error" {
        return false;
    }
    // An output refusal is distinct from a bad input. Only the explicit
    // blocked response is terminal. A malformed request is still an error.
    raw["error"]["code"] == "invalid_prompt"
        || (raw["error"]["code"] == "invalid_response"
            && raw["error"]["message"] == "Request blocked.")
}

// A gateway may have lost a successful provider reply. Never classify
// these as validation failures: they cannot authorize another payment.
pub(super) fn uncertain_http(status: u64) -> bool {
    (500..600).contains(&status) || status == 408
}

pub(super) fn quarantine(lane: &Path, req: &V, proof: &V) -> Result<bool> {
    if !uncertain_http(proof["http"].as_u64().context("HTTP status")?) {
        return Ok(false);
    }
    for name in [
        "review",
        "review.v2",
        "review.v3",
        "by-source.v1",
        "incomplete",
        "provider-hold",
        "format-hold",
        "local-hold",
        "repair",
    ] {
        ensure!(
            !lane.join(name).try_exists()?,
            "ambiguous transport contradicts reviewed output"
        );
    }
    let hold = json!({"status":"payment_unknown","http":proof["http"],"attempt":proof["attempt"],"reply":proof["reply"],"work_id":req["work_id"]});
    let file = lane.join("transport-hold");
    if file.try_exists()? {
        ensure!(read::<V>(&file)? == hold, "changed transport evidence");
    } else {
        save(&file, &hold)?;
        eprintln!("{hold}");
    }
    Ok(true)
}
pub(super) async fn fetch(client: &reqwest::Client, lane: &Path, r: &V) -> Result<()> {
    match fetch_once(client, lane, r).await {
        Err(e)
            if r.get("work_id").is_some()
                && e.downcast_ref::<reqwest::Error>().is_some()
                && lane.join("attempt").is_file()
                && !lane.join("receipt").try_exists()?
                && !lane.join("response").try_exists()? =>
        {
            // A lost connection and a lost response body are both ambiguous.
            // The durable attempt owns its position, never post it again.
            mark_lost(lane, r)
        }
        result => result,
    }
}
fn mark_lost(lane: &Path, r: &V) -> Result<()> {
    let attempt: V = read(&lane.join("attempt"))?;
    ensure!(read::<V>(&lane.join("input"))? == *r, "reservation changed");
    let m = &r["metadata"];
    let hold = json!({"status":"payment_unknown","work_id":hash_id(&r["work_id"])?,
        "attempt":hash_id(&attempt["id"])?,"first":m["first"],"end":m["end"],"packet":m["packet"]});
    let path = lane.join("transport-hold");
    if path.try_exists()? {
        ensure!(read::<V>(&path)? == hold, "conflicting transport status");
    } else {
        save(&path, &hold)?;
        eprintln!("{hold}");
    }
    Ok(())
}
#[test]
fn lost_attempt_keeps_its_identity_and_never_invents_a_receipt() -> Result<()> {
    let d = tempfile::tempdir()?;
    let lane = d.path();
    let req = json!({"work_id":sha("item"),"metadata":{"first":3,"end":9,"packet":14}});
    save(&lane.join("input"), &req)?;
    save(&lane.join("attempt"), &json!({"id":sha("attempt")}))?;
    mark_lost(lane, &req)?;
    mark_lost(lane, &req)?;
    assert_eq!(
        read::<V>(&lane.join("transport-hold"))?["attempt"],
        sha("attempt")
    );
    assert!(!lane.join("receipt").exists());
    save(&lane.join("attempt"), &json!({"id":sha("changed")}))?;
    assert!(mark_lost(lane, &req).is_err());
    Ok(())
}
async fn fetch_once(client: &reqwest::Client, lane: &Path, r: &V) -> Result<()> {
    let m = &r["metadata"];
    let attempt = sha(format!("{}:{:?}", m, std::time::SystemTime::now()));
    let request = client
        .post("https://api.openai.com/v1/responses")
        .header("X-Client-Request-Id", &attempt)
        .json(&r["body"])
        .build()?;
    save(&lane.join("attempt"), &json!({"id":attempt}))?;
    let start = Instant::now();
    let reply = client.execute(request).await?;
    let status = reply.status().as_u16();
    let mut limits = BTreeMap::new();
    for h in [
        "x-ratelimit-limit-requests",
        "x-ratelimit-limit-tokens",
        "x-ratelimit-limit-project-tokens",
        "x-ratelimit-remaining-tokens",
        "x-ratelimit-remaining-requests",
    ] {
        if let Some(n) = reply
            .headers()
            .get(h)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
        {
            limits.insert(h, n);
        }
    }
    let server = reply
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let raw = reply.bytes().await?;
    let ms = start.elapsed().as_millis();
    let mut f = NamedTempFile::new_in(lane)?;
    f.write_all(&raw)?;
    f.as_file().sync_all()?;
    f.persist_noclobber(lane.join("response"))?;
    save(
        &lane.join("receipt"),
        &json!({"request":sha(r.to_string()),"reply":sha(&raw),"attempt":attempt,"http":status,"server_id":server,"ms":ms,"limits":limits}),
    )?;
    if r.get("work_id").is_some() && uncertain_http(status.into()) {
        quarantine(lane, r, &read(&lane.join("receipt"))?)?;
        return Ok(());
    }
    if status == 400 && r.get("work_id").is_some() {
        let parsed = serde_json::from_slice(&raw)?;
        if refused(status.into(), &parsed) {
            eprintln!(
                "{}",
                json!({"provider_hold":parsed["error"]["code"],"work_id":r["work_id"],"end":m["end"],"round":m["round"]})
            );
            return Ok(());
        }
    }
    ensure!(status == 200, "HTTP {status}: stopped; reservation kept");
    let out: V = serde_json::from_slice(&raw)?;
    if r.get("work_id").is_none() {
        contract::decode(&json!({"error":null,"response":{"body":out,"status_code":status}}))?;
    } // live streams verify individual receipts in inspect(), including incomplete replies
    eprintln!(
        "{}",
        json!({"completed":m["end"],"api_ms":ms,"limits":limits})
    );
    Ok(())
}

pub(super) async fn submit(dir: &Path, rows: &[V], key: &Path) -> Result<usize> {
    ensure!(rows.len() <= 32, "too many concurrent requests");
    check_slots(rows)?;
    let client = provider::connect(key)?;
    let paths = rows
        .iter()
        .map(|r| slot(dir, &r["metadata"]))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        paths.iter().all(|p| !p.exists()),
        "one of the ranges is already reserved"
    );
    fs::create_dir_all(paths[0].parent().context("reservations")?)?;
    for (lane, r) in paths.iter().zip(rows) {
        fs::create_dir(lane)?;
        save(&lane.join("input"), r)?;
    }
    let started = Instant::now();
    // Never try_join_all: a failure must not cancel another already paid download.
    let results = futures::future::join_all(
        paths
            .iter()
            .zip(rows)
            .map(|(lane, r)| fetch(&client, lane, r)),
    )
    .await;
    eprintln!(
        "{}",
        json!({"wave":rows.len(),"elapsed_ms":started.elapsed().as_millis(),"saved":results.iter().filter(|r|r.is_ok()).count()})
    );
    for r in results {
        r?;
    }
    Ok(rows.len())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn record(first: usize) -> V {
        let body = json!({"model":contract::MODEL,"store":false});
        json!({"body":body,"metadata":{"packet":1,"digest":sha("packet"),"first":first,"end":first,"source_positions":[[1,first]],"packet_parts":4,"after":"a","body_sha":sha(body.to_string())}})
    }
    #[test]
    fn refuses_overlap_gap_and_extra_lane() {
        assert!(check_slots(&[record(1), record(2), record(3)]).is_ok());
        assert!(check_slots(&[record(1), record(1)]).is_err());
        assert!(check_slots(&[record(1), record(3)]).is_err());
        for n in [8, 16, 32, 33] {
            let inputs = (1..=n)
                .map(|i| {
                    let mut r = record(i);
                    r["metadata"]["packet_parts"] = json!(n);
                    r
                })
                .collect::<Vec<_>>();
            assert!(check_slots(&inputs).is_ok());
        }
    }
    #[test]
    fn bind_paid_reply_only_to_same_input_after_previous_repair() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let d = tmp.path();
        let mut r = record(2);
        save(&d.join("input"), &r)?;
        let dst = d.join("link");
        assert!(attach(d, &r, &dst).is_err());
        fs::write(d.join("response"), b"paid")?;
        save(
            &d.join("receipt"),
            &json!({"request":sha(r.to_string()),"reply":sha("paid"),"http":200}),
        )?;
        r["metadata"]["after"] = json!("b");
        attach(d, &r, &dst)?;
        assert_eq!(fs::read(dst)?, b"paid");
        assert!(attach(d, &record(3), &d.join("other")).is_err());
        fs::write(d.join("response"), b"changed")?;
        assert!(attach(d, &r, &d.join("bad")).is_err());
        Ok(())
    }
    #[tokio::test]
    async fn failed_neighbor_does_not_cancel_slow_success() {
        let completed = futures::future::join_all([2u64, 0, 1].into_iter().map(|n| async move {
            tokio::time::sleep(std::time::Duration::from_millis(n)).await;
            if n == 0 {
                Err(())
            } else {
                Ok(n)
            }
        }))
        .await;
        assert_eq!(completed, vec![Ok(2), Err(()), Ok(1)]);
    }
}
