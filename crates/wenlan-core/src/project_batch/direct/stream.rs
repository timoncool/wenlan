//! A reservation owns a source interval, not a place in a completion queue.
//! Never infer payment, acceptance or publication from the largest offset.
use super::*;
use futures::{stream::FuturesUnordered, StreamExt};
use std::time::Instant;
use tokio::sync::mpsc;
pub mod repair;

pub struct StreamWindow {
    pub(in crate::project_batch) digest: String,
    pub(super) requests: usize,
    pub(super) repair_reviewed: bool,
    pub(in crate::project_batch) ready: mpsc::Sender<Verified>,
}
pub struct Verified(pub(in crate::project_batch) V);
impl StreamWindow {
    pub fn new(
        digest: String,
        requests: usize,
        ready: mpsc::Sender<Verified>,
        repair_reviewed: bool,
    ) -> Self {
        Self {
            digest,
            requests,
            repair_reviewed,
            ready,
        }
    }
}
fn work_id(m: &V) -> String {
    sha(json!([m["digest"], m["first"], m["end"], m["body_sha"]]).to_string())
}
fn bounds(r: &V, digest: &str, first: usize, total: usize) -> Result<usize> {
    let m = &r["metadata"];
    let end = m["end"].as_u64().context("end")? as usize;
    ensure!(
        m["digest"] == digest
            && m["first"] == first + 1
            && m["packet_parts"] == total
            && end > first
            && end <= total
            && m["body_sha"] == sha(r["body"].to_string())
            && r["work_id"] == work_id(m),
        "changed stream reservation"
    );
    Ok(end)
}
fn lanes(dir: &Path, digest: &str, after: usize) -> Result<Vec<(usize, PathBuf)>> {
    let root = dir.join("waves").join(digest);
    let mut all = vec![];
    if root.try_exists()? {
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let start = entry
                .file_name()
                .to_string_lossy()
                .parse::<usize>()?
                .checked_sub(1)
                .context("zero reservation")?;
            if start >= after {
                all.push((start, entry.path()));
            }
        }
    }
    all.sort_unstable_by_key(|x| x.0);
    Ok(all)
}
// Allocation only. Includes held and unknown attempts. A missing receipt
// never reopens an interval. Only an actual verified receipt contributes data.
pub(super) fn reserved_end(
    dir: &Path,
    digest: &str,
    mut pos: usize,
    total: usize,
) -> Result<usize> {
    for (start, path) in lanes(dir, digest, pos)? {
        ensure!(
            pos == start,
            "noncontiguous reservations; reconcile offline"
        );
        let r: V = read(&path.join("input"))?;
        pos = bounds(&r, digest, start, total)?;
    }
    Ok(pos)
}

// Each pNNNN contains a completely independent source, including all of its
// sections. Never split claims within a source or trust model-selected ids.
fn by_source(
    lane: &Path,
    request: &V,
    body: &V,
    reply: &V,
    src: &[V],
    first: usize,
) -> Result<Vec<V>> {
    let path = lane.join("by-source.v1");
    let parent = &request["work_id"];
    let digest = &request["metadata"]["digest"];
    let mut rows = Vec::new();
    let mut decisions = Vec::new();
    let decoded =
        contract::decode(&json!({"response":{"body":body,"status_code":200},"error":null}));
    let exact = decoded.ok().map(|(v, _, _)| v).filter(|v| {
        v.as_object().is_some_and(|o| {
            o.len() == src.len() && (0..src.len()).all(|i| o.contains_key(&slot(i)))
        })
    });
    if let Some(slots) = exact.filter(|_| src.len() > 1) {
        let bound: V =
            serde_json::from_str(request["body"]["input"].as_str().context("bound sources")?)?;
        for (i, part) in src.iter().enumerate() {
            let name = slot(i);
            let unit = std::slice::from_ref(part);
            let start = first + i;
            let id = sha(json!([parent, name]).to_string());
            let verify = || -> Result<V> {
                let check = evaluate_slots(unit, json!({"p0001":slots[&name]}), 0, 0)?;
                let isolated = json!({"p0001":bound[&name]});
                pipeline::screen(&check, &json!({"body":{"input":isolated.to_string()}}))?;
                let answer = supported(&check, unit)?;
                contract::validate(unit, &answer)?;
                Ok(
                    json!({"id":id,"digest":digest,"start":start,"end":start+1,"knowledge":answer,"held_edges":check["report"]["issues"]}),
                )
            };
            match verify() {
                Ok(row)=>{
                    decisions.push(json!({"slot":name,"part":start+1,"id":id,"status":"accepted","result":sha(row.to_string()),"claims":row["knowledge"]["items"].as_array().context("claims")?.len(),"held_edges":row["held_edges"]}));
                    rows.push(row);
                }
                Err(e)=>decisions.push(json!({"slot":name,"part":start+1,"id":id,"status":"held","reason":e.to_string()}))
            }
        }
    }
    let audit = json!({"work_id":parent,"reply":reply,"parts":src.len(),"decisions":decisions});
    if path.try_exists()? {
        ensure!(read::<V>(&path)? == audit, "source verification changed");
    } else {
        save(&path, &audit)?;
    }
    Ok(rows)
}
fn inspect(lane: &Path, digest: &str, first: usize, src: &[V]) -> Result<Vec<V>> {
    let r: V = read(&lane.join("input"))?;
    let end = bounds(&r, digest, first, src.len())?;
    let m = &r["metadata"];
    let id = work_id(m);
    let receipt: V = read(&lane.join("receipt"))?;
    let attempt: V = read(&lane.join("attempt"))?;
    let raw = fs::read(lane.join("response"))?;
    ensure!(
        receipt["attempt"] == hash_id(&attempt["id"])?
            && receipt["request"] == sha(r.to_string())
            && receipt["reply"] == sha(&raw),
        "stream receipt mismatch"
    );
    let source = &src[first..end];
    preflight(source, &r["body"])?;
    let parsed: V = serde_json::from_slice(&raw)?;
    let path = lane.join("provider-hold");
    if wave::refused(
        receipt["http"].as_u64().context("missing HTTP status")?,
        &parsed,
    ) {
        ensure!(
            ![
                "review",
                "review.v2",
                "review.v3",
                "by-source.v1",
                "format-hold",
                "incomplete",
                "local-hold",
                "repair"
            ]
            .iter()
            .any(|f| lane.join(f).exists()),
            "provider refusal contradicts earlier verdict"
        );
        let hold = json!({"work_id":id,"status":"provider_refused","reply":receipt["reply"],"reason":"invalid_prompt","first":first+1,"end":end});
        if path.try_exists()? {
            ensure!(read::<V>(&path)? == hold, "changed provider refusal");
        } else {
            save(&path, &hold)?;
        }
        return Ok(vec![]);
    }
    ensure!(
        receipt["http"] == 200 && !path.try_exists()?,
        "stream HTTP status mismatch"
    );
    if parsed["status"] == "incomplete" {
        let path = lane.join("incomplete");
        let hold = json!({"work_id":id,"status":"incomplete","reply":receipt["reply"],"reason":parsed["incomplete_details"]["reason"],"usage":parsed["usage"]});
        if path.try_exists()? {
            ensure!(read::<V>(&path)? == hold, "incomplete receipt changed");
        } else {
            save(&path, &hold)?;
        }
        return Ok(vec![]);
    }
    let legacy = lane.join("review");
    let review = lane.join("review.v3");
    // A model-side formatting error is not a transport or disk failure.
    // Never downgrade a changed previously verified result to a hold.
    let bad = lane.join("format-hold");
    let checked = match evaluate(source, &parsed) {
        Ok(value) => {
            ensure!(!bad.try_exists()?, "previous format verdict changed");
            value
        }
        Err(e) => {
            ensure!(
                !legacy.try_exists()?
                    && !lane.join("review.v2").try_exists()?
                    && !review.try_exists()?,
                "previously reviewed stream record no longer decodes"
            );
            let hold = json!({"work_id":id,"status":"held","reply":receipt["reply"],"reason":e.to_string()});
            if bad.try_exists()? {
                ensure!(read::<V>(&bad)? == hold, "format hold changed");
            } else {
                save(&bad, &hold)?;
            }
            eprintln!(
                "{}",
                json!({"format_hold":true,"first":first+1,"end":end,"work_id":id})
            );
            return by_source(lane, &r, &parsed, &receipt["reply"], source, first);
        }
    };
    let valid = (|| -> Result<V> {
        pipeline::screen(&checked, &r)?;
        let answer = supported(&checked, source)?;
        contract::validate(source, &answer)?;
        Ok(
            json!({"id":id,"digest":digest,"start":first,"end":end,"knowledge":answer,"held_edges":checked["report"]["issues"]}),
        )
    })();
    let verdict = match &valid {
        Ok(row) => {
            json!({"work_id":id,"status":"accepted","result":sha(row.to_string()),"reply":receipt["reply"],"claims":row["knowledge"]["items"].as_array().unwrap().len(),"held_edges":row["held_edges"].as_array().unwrap().len()})
        }
        Err(e) => {
            json!({"work_id":id,"status":"held","reply":receipt["reply"],"reason":e.to_string(),"issues":checked["report"]["issues"],"gaps":checked["report"]["gaps"],"invalid":checked["invalid"]})
        }
    };
    for prev in [legacy, lane.join("review.v2")] {
        if !prev.try_exists()? {
            continue;
        }
        let prior: V = read(&prev)?;
        ensure!(
            prior["work_id"] == id
                && prior["reply"] == receipt["reply"]
                && (prior["status"] == "held" || prior == verdict),
            "previously accepted stream record changed"
        );
    }
    if review.try_exists()? {
        ensure!(
            read::<V>(&review)? == verdict,
            "stream verification changed; inspect before publishing"
        );
    } else {
        save(&review, &verdict)?
    }
    match valid {
        Ok(row) => Ok(vec![row]),
        Err(_) => by_source(lane, &r, &parsed, &receipt["reply"], source, first),
    }
}

pub(in crate::project_batch) fn replay(
    dir: &Path,
    digest: &str,
    start: usize,
    src: &[V],
) -> Result<Vec<V>> {
    let pending = lanes(dir, digest, start)?;
    let checked = pending
        .par_iter()
        .map(|(first, path)| -> Result<Vec<V>> {
            if !path.join("receipt").try_exists()? {
                ensure!(
                    !path.join("provider-hold").try_exists()?
                        && !path.join("incomplete").try_exists()?
                        && !path.join("by-source.v1").try_exists()?
                        && !path.join("format-hold").try_exists()?
                        && !path.join("review").try_exists()?
                        && !path.join("review.v2").try_exists()?
                        && !path.join("review.v3").try_exists()?,
                    "missing reviewed receipt"
                );
                if path.join("local-hold").is_file() && path.join("repair").is_dir() {
                    return repair::replay_children(path, digest, *first, src, vec![]);
                }
                return Ok(vec![]);
            }
            let r: V = read(&path.join("input"))?;
            if r.get("work_id").is_none() {
                return Ok(vec![]);
            } // ordered legacy receipt
            let rows = inspect(path, digest, *first, src)?;
            repair::replay_children(path, digest, *first, src, rows)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(checked.into_iter().flatten().collect())
}
async fn one(
    dir: &Path,
    r: &V,
    client: &reqwest::Client,
    src: std::sync::Arc<Vec<V>>,
    tx: &mpsc::Sender<Verified>,
) -> Result<bool> {
    ensure!(!tx.is_closed(), "local writer stopped");
    let m = &r["metadata"];
    let lane = wave::slot(dir, m)?;
    let first = m["first"].as_u64().context("first")? as usize - 1;
    let end = m["end"].as_u64().context("end")? as usize;
    if let Some(original) = r.get("duplicate_of") {
        ensure!(
            end == first + 1
                && original["text_sha"]
                    == sha(src[first]["text"].as_str().context("exact repeat")?),
            "duplicate interval mismatch"
        );
        fs::create_dir(&lane)?;
        save(&lane.join("input"), r)?;
        save(
            &lane.join("local-hold"),
            &json!({"work_id":r["work_id"],"status":"duplicate","first":first+1,"end":end,"duplicate_of":original}),
        )?;
        eprintln!(
            "{}",
            json!({"exact_duplicate":true,"first":first+1,"sent":false})
        );
        return Ok(false);
    }
    // A local privacy hold owns its exact interval but is NEVER posted.
    if pipeline::outbound(&src[first..end]).is_err() {
        fs::create_dir(&lane)?;
        save(&lane.join("input"), r)?;
        save(
            &lane.join("local-hold"),
            &json!({"work_id":r["work_id"],"status":"privacy","first":first+1,"end":end}),
        )?;
        eprintln!(
            "{}",
            json!({"privacy_hold":true,"first":first+1,"end":end,"sent":false})
        );
        return Ok(false);
    }
    fs::create_dir(&lane).context("interval reserved; never resend")?;
    save(&lane.join("input"), r)?;
    wave::fetch(client, &lane, r).await?;
    let now = Instant::now();
    let digest = hash_id(&m["digest"])?.to_owned();
    let result =
        tokio::task::spawn_blocking(move || inspect(&lane, &digest, first, &src)).await??;
    let accepted_parts: usize = result
        .iter()
        .map(|v| (v["end"].as_u64().unwrap() - v["start"].as_u64().unwrap()) as usize)
        .sum();
    let accepted = accepted_parts == end - first;
    let verify_ms = now.elapsed().as_millis();
    for row in result {
        tx.send(Verified(row))
            .await
            .context("ready result retained on disk; writer stopped")?
    }
    eprintln!(
        "{}",
        json!({"work_id":r["work_id"],"first":first+1,"end":m["end"],"accepted":accepted,"accepted_parts":accepted_parts,"verify_ms":verify_ms,"publish_wait_ms":now.elapsed().as_millis()-verify_ms})
    );
    Ok(accepted)
}
pub(super) async fn pump(
    dir: &Path,
    mut rows: Vec<V>,
    key: &Path,
    width: usize,
    window: StreamWindow,
    src: Vec<V>,
) -> Result<V> {
    ensure!((1..=128).contains(&width), "invalid stream width");
    wave::check_slots(&rows)?;
    for r in &mut rows {
        r["work_id"] = json!(work_id(&r["metadata"]));
        ensure!(
            !wave::slot(dir, &r["metadata"])?.try_exists()?,
            "overlapping stream input"
        );
    }
    fs::create_dir_all(dir.join("waves").join(&window.digest))?;
    let src = std::sync::Arc::new(src);
    let client = provider::connect(key)?;
    let started = Instant::now();
    let mut jobs = rows.iter();
    let mut running = FuturesUnordered::new();
    let mut held = 0;
    let mut accepted = 0;
    let mut failure = None;
    loop {
        while failure.is_none() && running.len() < width {
            let Some(r) = jobs.next() else { break };
            running.push(one(dir, r, &client, src.clone(), &window.ready));
        }
        let Some(done) = running.next().await else {
            break;
        };
        match done {
            Ok(true) => accepted += 1,
            Ok(false) => held += 1,
            Err(e) => {
                eprintln!("stream stopped; draining in-flight requests: {e}");
                failure.get_or_insert(e);
            }
        }
    }
    let stats = json!({"parallel":width,"planned":rows.len(),"elapsed_ms":started.elapsed().as_millis(),"accepted_requests":accepted,"held_requests":held,"failed":failure.is_some()});
    eprintln!("{stats}");
    if let Some(e) = failure {
        return Err(e);
    }
    Ok(stats)
}
#[test]
fn refused_prompt_is_traceable_not_a_retry_or_a_generic_error_bypass() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let lane = tmp.path();
    let src = [json!({"id":"a","start":0,"kind":"code","text":"const A = 12;"})];
    let digest = sha("packet");
    let body = request("Example", &src)?;
    let m = json!({"digest":digest,"first":1,"end":1,"packet_parts":1,"body_sha":sha(body.to_string())});
    let r = json!({"work_id":work_id(&m),"metadata":m,"body":body});
    save(&lane.join("input"), &r)?;
    save(&lane.join("attempt"), &json!({"id":sha("attempt")}))?;
    let raw = json!({"error":{"type":"invalid_request_error","code":"invalid_prompt"}});
    assert!(!wave::refused(429, &raw));
    assert!(!wave::refused(
        400,
        &json!({"error":{"type":"invalid_request_error","code":"invalid_schema"}})
    ));
    fs::write(lane.join("response"), raw.to_string())?;
    save(
        &lane.join("receipt"),
        &json!({"http":400,"request":sha(r.to_string()),"reply":sha(raw.to_string()),"attempt":sha("attempt")}),
    )?;
    for _ in 0..2 {
        assert!(inspect(lane, &digest, 0, &src)?.is_empty());
        assert!(lane.join("provider-hold").is_file());
    }
    fs::write(lane.join("response"), "{}")?;
    assert!(inspect(lane, &digest, 0, &src).is_err());
    Ok(())
}
#[test]
fn invalid_neighbor_does_not_hide_verified_source_or_change_its_binding() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let digest = sha("packet");
    let src = [
        json!({"id":"a","start":0,"kind":"test","text":"assert_eq!(X, 32);"}),
        json!({"id":"b","start":0,"kind":"code","text":"const X: u8 = 32;"}),
    ];
    let b = request("Example", &src)?;
    let meta =
        json!({"first":3,"end":4,"packet_parts":4,"digest":digest,"body_sha":sha(b.to_string())});
    let req = json!({"metadata":meta,"work_id":work_id(&meta),"body":b});
    let item = json!({"claim_ru":"Значение X = 32","state":"implemented","topic":"X","edges":[],"lines":[1]});
    let result = json!({"p0001":{"items":[item],"reason":""},"p0002":{"items":[item],"reason":""}});
    let body = json!({"status":"completed","output":[{"type":"message","status":"completed","content":[{"type":"output_text","text":result.to_string()}]}],"usage":{"input_tokens":1,"output_tokens":1}});
    let raw = body.to_string();
    let dir = tmp.path();
    save(&dir.join("input"), &req)?;
    save(&dir.join("attempt"), &json!({"id":sha("attempt")}))?;
    fs::write(dir.join("response"), &raw)?;
    save(
        &dir.join("receipt"),
        &json!({"http":200,"attempt":sha("attempt"),"request":sha(req.to_string()),"reply":sha(&raw)}),
    )?;
    let all = [V::Null, V::Null, src[0].clone(), src[1].clone()];
    let clean = inspect(dir, &digest, 2, &all)?;
    assert_eq!(clean.len(), 1);
    assert_eq!(clean[0]["start"], 3);
    assert_eq!(clean[0]["knowledge"]["items"][0]["evidence"][0]["part"], 1);
    assert_eq!(clean, inspect(dir, &digest, 2, &all)?);
    fs::write(dir.join("by-source.v1"), "{}")?;
    assert!(inspect(dir, &digest, 2, &all).is_err());
    Ok(())
}
#[test]
fn identity_tracks_work_not_queue_position() -> Result<()> {
    let d = tempfile::tempdir()?;
    let digest = sha("packet");
    let mut m = json!({"first":1,"end":2,"packet_parts":7,"digest":digest,"body_sha":sha("{}"),"after":"previous"});
    let key = work_id(&m);
    m["after"] = json!("corrected");
    assert_eq!(work_id(&m), key);
    let lane = wave::slot(d.path(), &m)?;
    fs::create_dir_all(&lane)?;
    save(
        &lane.join("input"),
        &json!({"metadata":m,"body":{},"work_id":key}),
    )?;
    assert_eq!(reserved_end(d.path(), &digest, 0, 7)?, 2);
    assert!(replay(d.path(), &digest, 0, &[])?.is_empty());
    m["first"] = json!(4);
    assert_ne!(key, work_id(&m));
    fs::create_dir_all(wave::slot(d.path(), &m)?)?;
    assert!(reserved_end(d.path(), &digest, 0, 7).is_err());
    Ok(())
}
