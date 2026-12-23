//! Resumable Responses Batch transport. Files and credentials never pass through a shell.
use super::*;
use reqwest::{
    header,
    multipart::{Form, Part as Upload},
    Client, RequestBuilder,
};
use std::time::Duration;
const BASE: &str = "https://api.openai.com/v1";
const SLOTS: usize = 3;
#[derive(Default, Serialize, Deserialize)]
struct Queue {
    plan: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    projection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recall_profile: Option<String>,
    jobs: BTreeMap<String, Job>,
}
#[derive(Default, Serialize, Deserialize)]
struct Job {
    file: Option<String>,
    attempted: bool,
    batch: Option<String>,
    phase: String,
    input: u64,
    output: u64,
    verified: usize,
    #[serde(default)]
    checked_hash: String,
    failed: usize,
    skipped: usize,
    created: Option<i64>,
    ended: Option<i64>,
    #[serde(default)]
    provider_counts: V,
    #[serde(default)]
    provider_status: String,
    #[serde(default)]
    response_file: Option<String>,
    #[serde(default)]
    errors_file: Option<String>,
    #[serde(default)]
    error_codes: Vec<String>,
}
pub(super) fn connect(key: &Path) -> Result<Client> {
    let raw = fs::read_to_string(key)?;
    let s = raw.trim_start_matches('\u{feff}').trim();
    let re = Regex::new(r"\bsk-[a-zA-Z0-9_-]{16,}")?;
    let mut found = re.find_iter(s);
    let token = found.next().context("missing credential")?.as_str();
    ensure!(found.next().is_none(), "multiple credentials in file");
    let mut headers = header::HeaderMap::new();
    let mut value = header::HeaderValue::from_str(&format!("Bearer {token}"))?;
    value.set_sensitive(true);
    headers.insert(header::AUTHORIZATION, value);
    Ok(Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .default_headers(headers)
        .timeout(Duration::from_secs(600))
        .connect_timeout(Duration::from_secs(30))
        .build()?)
}
async fn json_reply(r: RequestBuilder) -> Result<V> {
    let response = r.send().await?.error_for_status()?;
    ensure!(response.status().is_success(), "unexpected redirect");
    Ok(response.json().await?)
}
fn id(v: &V, key: &str) -> Result<String> {
    let s = v[key].as_str().context("missing provider id")?;
    ensure!(
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
        "invalid provider id"
    );
    Ok(s.to_owned())
}
async fn reconcile(client: &Client, digest: &str, file: &str) -> Result<String> {
    let mut cursor = String::new();
    loop {
        let mut r = client.get(format!("{BASE}/batches?limit=100"));
        if !cursor.is_empty() {
            r = r.query(&[("after", &cursor)])
        }
        let page = json_reply(r).await?;
        for job in page["data"].as_array().context("batch page")? {
            if job["metadata"]["wenlan"] == digest && job["input_file_id"] == file {
                return id(job, "id");
            }
        }
        if page["has_more"] != true {
            anyhow::bail!(
                "unknown batch creation outcome for {digest}; no automatic retry or charge"
            )
        }
        let next = id(&page, "last_id")?;
        ensure!(next != cursor, "pagination stalled");
        cursor = next;
    }
}
pub(super) fn read_inputs(root: &Path, p: &Packet) -> Result<Vec<u8>> {
    visit_inputs(root, p, |_, _| Ok(()))
}
pub(super) fn visit_inputs(
    root: &Path,
    p: &Packet,
    mut visit: impl FnMut(&Request, Vec<V>) -> Result<()>,
) -> Result<Vec<u8>> {
    let bytes = fs::read(packet_path(root, &p.digest))?;
    ensure!(
        sha(&bytes) == p.digest && bytes.len() == p.bytes && bytes.len() < 200_000_000,
        "input file drift"
    );
    let lines = bytes
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>();
    ensure!(
        lines.len() == p.requests.len() && (1..=50000).contains(&lines.len()),
        "request count mismatch"
    );
    // Decode and verify inputs in parallel; the ordered visit must keep the
    // packet offsets stable even if one slow row finishes last.
    let checked = lines
        .par_iter()
        .zip(p.requests.par_iter())
        .map(|(line, req)| -> Result<Vec<V>> {
            let wire: V = serde_json::from_slice(line)?;
            let body = &wire["body"];
            ensure!(
                sha(body.to_string()) == req.key
                    && wire == contract::envelope(&req.key, body.clone()),
                "input changed"
            );
            let parts: Vec<V> = serde_json::from_str(body["input"].as_str().context("input")?)?;
            ensure!(
                req.parts.len() == parts.len()
                    && parts.iter().enumerate().all(|(i, v)| (!v
                        .as_object()
                        .is_some_and(|o| o.contains_key("part"))
                        || v["part"] == i + 1)
                        && v["text"].as_str().is_some_and(|s| !input::unsafe_text(s))),
                "unsafe packet"
            );
            Ok(parts)
        })
        .collect::<Result<Vec<_>>>()?;
    for (req, parts) in p.requests.iter().zip(checked) {
        visit(req, parts)?;
    }
    Ok(bytes)
}
async fn fetch(client: &Client, root: &Path, batch: &V, k: &str) -> Result<Vec<u8>> {
    if batch[k].is_null() {
        return Ok(vec![]);
    }
    let file = id(batch, k)?;
    let path = root.join(format!("{file}.result"));
    if path.exists() {
        return Ok(fs::read(path)?);
    }
    let mut response = client
        .get(format!("{BASE}/files/{file}/content"))
        .send()
        .await?
        .error_for_status()?;
    ensure!(response.status().is_success(), "unexpected redirect");
    let mut f = NamedTempFile::new_in(root)?;
    while let Some(b) = response.chunk().await? {
        f.write_all(&b)?
    }
    f.as_file().sync_all()?;
    f.persist_noclobber(&path)?;
    Ok(fs::read(path)?)
}
fn validate_packet(
    root: &Path,
    p: &Packet,
    job: &mut Job,
    answers: &[u8],
    errors: &[u8],
) -> Result<()> {
    let input = read_inputs(root, p)?;
    let mut seen = HashMap::new();
    for data in [answers, errors] {
        for line in data.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            let v: V = serde_json::from_slice(line)?;
            let key = id(&v, "custom_id")?;
            ensure!(seen.insert(key, v).is_none(), "duplicate answer");
        }
    }
    let mut rejected = BTreeMap::new();
    let mut accepted = vec![];
    job.input = 0;
    job.output = 0;
    job.skipped = 0;
    for line in input.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let req: V = serde_json::from_slice(line)?;
        let key = id(&req, "custom_id")?;
        let src: Vec<V> =
            serde_json::from_str(req["body"]["input"].as_str().context("missing input")?)?;
        let Some(result) = seen.remove(&key) else {
            rejected.insert(key, "missing answer".to_owned());
            continue;
        };
        let usage = &result["response"]["body"]["usage"];
        job.input += usage["input_tokens"].as_u64().unwrap_or(0);
        job.output += usage["output_tokens"].as_u64().unwrap_or(0);
        match contract::extract(&result, &src) {
            Ok((v, _, _)) => {
                job.skipped += v["skipped"].as_array().unwrap().len();
                accepted.push(json!({"id":key,"knowledge":v}));
            }
            Err(e) => {
                rejected.insert(key, e.to_string());
            }
        }
    }
    ensure!(seen.is_empty(), "extraneous response");
    job.verified = accepted.len();
    job.failed = rejected.len();
    save(
        &root.join(format!("{}.checked.json", p.digest)),
        &json!({"accepted":accepted,"rejected":rejected}),
    )?;
    job.checked_hash = sha(fs::read(root.join(format!("{}.checked.json", p.digest)))?);
    Ok(())
}
fn available(q: &Queue) -> Result<usize> {
    let active = q.jobs.values().filter(|j| j.phase != "verified").count();
    ensure!(active <= SLOTS, "too many active batches");
    Ok(SLOTS - active)
}

// Check ONCE before starting a wave, never between POSTs of that wave.
// A slot freed by the fastest job is not a licence to mix successive
// waves. File-only reservations from an interrupted upload still count
// against available(), but cannot produce a result to wait for.
fn returned_wave(q: &Queue) -> bool {
    q.jobs.values().all(|j| {
        if j.attempted || j.batch.is_some() {
            j.phase == "verified" && j.attempted && j.batch.is_some()
        } else {
            j.phase.is_empty() && j.file.is_some()
        }
    })
}

/// The collector only validates response structure. A separate offline review
/// reconciles the downloaded data, per-item evidence and reported token usage.
/// Bind that work to immutable receipts, not to the position in a staged plan.
fn not_reviewed(root: &Path, q: &Queue) -> Result<usize> {
    let path = root.join("reviewed-wave.json");
    let index: V = if path.is_file() {
        read(&path)?
    } else {
        V::Null
    };
    let ids = q
        .jobs
        .iter()
        .filter(|(_, j)| j.phase == "verified")
        .collect::<Vec<_>>();
    let missing = ids
        .par_iter()
        .map(|(digest, j)| -> Result<usize> {
            ensure!(
                digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()),
                "bad packet id"
            );
            let entry = &index["packets"][digest.as_str()];
            if index["plan"] != q.plan
                || entry["checked"] != j.checked_hash
                || entry["batch"].as_str() != j.batch.as_deref()
                || j.batch.is_none()
                || entry["input"] != j.input
                || entry["output"] != j.output
                || entry["requests"] != j.verified
            {
                return Ok(1);
            }
            let checked = root.join(format!("{digest}.checked.json"));
            let report = root.join(format!("{digest}.review.json"));
            if !report.is_file()
                || !checked.is_file()
                || sha(fs::read(checked)?) != j.checked_hash
                || entry["report"] != sha(fs::read(report)?)
            {
                return Ok(1);
            }
            Ok(0)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(missing.iter().sum())
}

/// Offline summary. A poll, download, accepted request, and usable piece
/// of knowledge are different milestones. Never infer one from another.
pub fn status(root: &Path) -> Result<V> {
    let (m, _) = active(root)?;
    let q: Queue = read(&root.join("queue.json"))?;
    ensure!(
        q.plan == sha(fs::read(root.join("plan.json"))?),
        "wrong queue"
    );
    let mut counts = BTreeMap::<String, usize>::new();
    let mut reserved = 0usize;
    let mut done = 0u64;
    let mut failed = 0u64;
    let mut accepted = 0usize;
    let mut skipped = 0usize;
    let mut input = 0u64;
    let mut output = 0u64;
    let mut requests = 0usize;
    let mut known = 0usize;
    let mut packets = Vec::with_capacity(q.jobs.len());
    for (index, p) in m.packets.iter().enumerate() {
        requests += p.requests.len();
        if let Some(j) = q.jobs.get(&p.digest) {
            packets.push(json!({
                "packet": index+1, "requests": p.requests.len(),
                "phase": if j.attempted { j.phase.as_str() } else { "reserved" },
                "provider_counts": j.provider_counts,
                "created_unix": j.created, "ended_unix": j.ended,
                "download_checked": !j.checked_hash.is_empty(),
                "structurally_valid": j.verified, "rejected": j.failed,
                "skipped_parts":j.skipped
            }));
            known += 1;
            reserved += p.requests.len();
            *counts
                .entry(if j.attempted {
                    j.phase.clone()
                } else {
                    "reserved".into()
                })
                .or_default() += 1;
            input += j.input;
            output += j.output;
            done += j.provider_counts["completed"].as_u64().unwrap_or_default();
            failed += j.provider_counts["failed"].as_u64().unwrap_or_default();
            accepted += j.verified;
            skipped += j.skipped;
        }
    }
    ensure!(known == q.jobs.len(), "untracked job");
    let draft = if root.join("staged.json").exists() {
        let draft: V = read(&root.join("staged.json"))?;
        let stats = &draft["stats"];
        Some(
            json!({"id":draft["projection"],"reproduced":draft["reproduced"],"adopted":q.projection.as_deref()==draft["projection"].as_str(),"unsent_at_staging":stats["pending_packets"],"requests_at_staging":stats["new_requests"],"input_tokens_estimate_at_staging":stats["new_tokens_estimate"]}),
        )
    } else {
        None
    };
    Ok(
        json!({"project":m.project,"active_projection":q.projection,"packet_states":counts,
        "reserved_packets_in_plan_order":packets,
        "all_returned_and_structurally_valid":!q.jobs.is_empty() && returned_wave(&q) && q.jobs.values().all(|j|j.attempted && !j.checked_hash.is_empty()),
        "verified_without_current_review":not_reviewed(root,&q)?,
        "live_plan":{"packets":m.packets.len(),"requests":requests,"unreserved":requests-reserved},
        "requests":{"reserved":reserved,"provider_completed":done,"provider_failed":failed,"structurally_valid":accepted,"skipped_parts_in_valid_responses":skipped},
        "usage_in_downloads":{"input":input,"output":output},"staged":draft}),
    )
}
/// Poll existing jobs only. Release the workspace lock between polls; a
/// restart consults the same durable reservations. No retry of a paid POST.
pub async fn wait_for_wave(root: &Path, key: &Path) -> Result<V> {
    loop {
        let result = advance(root, key, true).await?;
        let jobs = result["jobs"].as_object().context("missing jobs")?;
        let count = |key: &str| {
            jobs.values()
                .filter_map(|j| j["provider_counts"][key].as_u64())
                .sum::<u64>()
        };
        let pending = jobs
            .values()
            .filter(|j| {
                j["attempted"] == true && j["phase"] != "review" && j["phase"] != "verified"
            })
            .count();
        eprintln!(
            "pending={pending} completed={} failed={} total={}",
            count("completed"),
            count("failed"),
            count("total")
        );
        if pending == 0 {
            return Ok(result);
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}
#[test]
fn reservations_count_before_create_and_across_restarts() {
    let mut q = Queue::default();
    for n in 0..3 {
        assert_eq!(available(&q).unwrap(), 3 - n);
        q.jobs.insert(n.to_string(), Job::default());
    }
    let mut back: Queue = serde_json::from_slice(&serde_json::to_vec(&q).unwrap()).unwrap();
    assert_eq!(available(&back).unwrap(), 0);
    back.jobs.get_mut("1").unwrap().phase = "verified".into();
    assert_eq!(available(&back).unwrap(), 1);
}
/// Atomically attach a reproduced projection to the SAME durable queue.
/// Completed or review receipts remain attached to their original hashes.
fn retained(job: &Job) -> bool {
    matches!(job.phase.as_str(), "verified" | "review")
        || (job.attempted
            && job.phase == "in_progress"
            && job.provider_status == "in_progress"
            && job
                .batch
                .as_deref()
                .is_some_and(|s| s.starts_with("batch_")))
}
#[test]
fn waiting_requires_existing_provider_reservation() {
    let mut j = Job {
        attempted: true,
        phase: "in_progress".into(),
        provider_status: "in_progress".into(),
        ..Job::default()
    };
    assert!(!retained(&j));
    j.batch = Some("batch_retained".into());
    assert!(retained(&j));
    j.phase = "uncertain".into();
    assert!(!retained(&j));
}
pub fn adopt(root: &Path, digest: &str) -> Result<V> {
    let _guard = lock(root)?;
    let _staging = lock(&root.join("delta"))?;
    let _direct = lock(&root.join("direct"))?;
    let path = root.join("queue.json");
    let mut q: Queue = read(&path)?;
    let staged: V = read(&root.join("staged.json"))?;
    ensure!(
        staged["projection"] == digest && staged["reproduced"] == true,
        "replay staging from the source first"
    );
    ensure!(
        q.plan == sha(fs::read(root.join("plan.json"))?),
        "queue belongs to a different project"
    );
    ensure!(
        q.jobs.values().all(retained),
        "resolve uncertain or unbound legacy jobs first"
    );
    let (m, ledger) = projection(root, digest)?;
    ensure!(
        m.stats["parent"] == json!(q.projection),
        "stale projection generation"
    );
    let profile = root.join("delta/project.json");
    ensure!(
        m.fingerprint
            == sha(fs::read(if profile.exists() {
                profile
            } else {
                root.join("project.json")
            })?),
        "edited project profile: stage again"
    );
    ensure!(
        m.project == load(root)?.project && m.stats["existing_packets"] == q.jobs.len(),
        "reservation count changed"
    );
    let ids: HashSet<_> = m.packets.iter().map(|p| p.digest.as_str()).collect();
    // A GET-only poll can coexist with new disjoint direct inputs. Never
    // change the packet, ordinal or old wire bytes under the active job.
    let (prior, _) = active(root)?;
    for (id, job) in &q.jobs {
        if job.phase == "in_progress" {
            let idx = prior
                .packets
                .iter()
                .position(|p| p.digest == *id)
                .context("missing reserved packet")?;
            ensure!(
                m.packets.get(idx).is_some_and(|p| p.digest == *id),
                "moved active job"
            );
            visit_inputs(root, &m.packets[idx], |_, _| Ok(()))?;
        }
    }
    ensure!(
        ids.len() == m.packets.len() && q.jobs.keys().all(|k| ids.contains(k.as_str())),
        "reservation identities changed"
    );
    let direct = root.join("direct/cursor.json");
    if direct.exists() {
        ensure!(
            read::<V>(&direct)?["packets"]
                .as_object()
                .context("direct payments")?
                .keys()
                .all(|id| ids.contains(id.as_str())),
            "projection would orphan direct work"
        );
    }
    let waves = root.join("direct/waves");
    if waves.try_exists()? {
        for lane in fs::read_dir(waves)? {
            let lane = lane?;
            ensure!(
                ids.contains(
                    lane.file_name()
                        .to_str()
                        .context("invalid stream reservation")?
                ),
                "projection would orphan stream work"
            );
        }
    }
    let docs = BufReader::new(fs::File::open(ledger)?)
        .lines()
        .map(|s| Ok(serde_json::from_str::<Entry>(&s?)?))
        .collect::<Result<Vec<_>>>()?;
    coverage::check(root, &m, &docs)?;
    q.projection = Some(digest.to_owned());
    q.recall_profile = Some(m.fingerprint);
    save(&path, &q)?;
    Ok(
        json!({"adopted":digest,"reservations":q.jobs.len(),"packets":m.packets.len(),"submitted":0}),
    )
}
pub async fn advance(root: &Path, key: &Path, collect_only: bool) -> Result<V> {
    let _guard = if collect_only {
        knowledge::writer_lock(root)?
    } else {
        lock(root)?
    };
    let hash = sha(fs::read(root.join("plan.json"))?);
    let receipt: V = read(&root.join("verified.json"))?;
    ensure!(
        receipt["sha"] == hash,
        "verify the planned payloads against sources first"
    );
    let path = root.join("queue.json");
    let mut q = if path.exists() {
        read::<Queue>(&path)?
    } else {
        Queue {
            plan: hash.clone(),
            projection: None,
            ..Default::default()
        }
    };
    ensure!(hash == q.plan, "queue belongs to a different plan");
    let m = if let Some(id) = &q.projection {
        projection(root, id)?.0
    } else {
        load(root)?
    };
    let client = connect(key)?;
    let mut checked = 0;
    for packet in &m.packets {
        let digest = &packet.digest;
        let Some(job) = q.jobs.get_mut(digest) else {
            continue;
        };
        if job.phase == "verified" || job.phase == "review" || !job.attempted {
            continue;
        }
        if job.batch.is_none() {
            job.batch = Some(
                reconcile(
                    &client,
                    digest,
                    job.file.as_deref().context("missing file")?,
                )
                .await?,
            )
        }
        let batch =
            json_reply(client.get(format!("{BASE}/batches/{}", job.batch.as_ref().unwrap())))
                .await?;
        ensure!(
            batch["metadata"]["wenlan"] == *digest
                && batch["input_file_id"] == job.file.as_deref().unwrap_or_default(),
            "provider identity mismatch"
        );
        job.created = batch["created_at"].as_i64();
        let status = batch["status"].as_str().context("missing status")?;
        job.provider_counts = batch["request_counts"].clone();
        job.provider_status = status.to_owned();
        job.error_codes = batch["errors"]["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e["code"].as_str().map(str::to_owned))
            .collect();
        match status {
            "completed" | "failed" | "cancelled" | "expired" => {
                job.response_file = if batch["output_file_id"].is_null() {
                    None
                } else {
                    Some(id(&batch, "output_file_id")?)
                };
                job.errors_file = if batch["error_file_id"].is_null() {
                    None
                } else {
                    Some(id(&batch, "error_file_id")?)
                };
                let answers = fetch(&client, root, &batch, "output_file_id").await?;
                let errors = fetch(&client, root, &batch, "error_file_id").await?;
                validate_packet(root, packet, job, &answers, &errors)?;
                job.ended = batch["completed_at"]
                    .as_i64()
                    .or_else(|| batch["failed_at"].as_i64())
                    .or_else(|| batch["cancelled_at"].as_i64())
                    .or_else(|| batch["expired_at"].as_i64());
                job.phase = if status == "completed"
                    && job.failed == 0
                    && job.skipped == 0
                    && job.verified == packet.requests.len()
                {
                    "verified"
                } else {
                    "review"
                }
                .into();
                checked += 1;
            }
            "validating" | "in_progress" | "finalizing" | "cancelling" => job.phase = status.into(),
            _ => anyhow::bail!("unrecognized batch state"),
        }
        save(&path, &q)?;
    }
    let mut submitted = 0;
    if !collect_only && checked == 0 && returned_wave(&q) {
        ensure!(
            !root.join("direct").exists(),
            "direct processing active: Batch submissions disabled"
        );
        ensure!(
            not_reviewed(root, &q)? == 0,
            "run review and inspect the returned wave before another upload"
        );
        ensure!(
            !root.join("staged.json").exists()
                || (q.projection.is_some()
                    && read::<V>(&root.join("staged.json"))?["projection"] == json!(q.projection)),
            "review and adopt staged changes before further uploads"
        );
        for packet in &m.packets {
            let digest = &packet.digest;
            if let Some(j) = q.jobs.get(digest) {
                if j.attempted {
                    continue;
                }
            } else if available(&q)? == 0 {
                break;
            }
            let data = read_inputs(root, packet)?;
            if q.jobs.get(digest).and_then(|j| j.file.as_ref()).is_none() {
                let form = Form::new().text("purpose", "batch").part(
                    "file",
                    Upload::bytes(data)
                        .file_name(format!("{digest}.jsonl"))
                        .mime_str("application/jsonl")?,
                );
                let uploaded =
                    json_reply(client.post(format!("{BASE}/files")).multipart(form)).await?;
                ensure!(uploaded["bytes"] == packet.bytes, "upload length mismatch");
                q.jobs.entry(digest.clone()).or_default().file = Some(id(&uploaded, "id")?);
                save(&path, &q)?;
            }
            let j = q.jobs.get_mut(digest).context("missing reservation")?;
            let body = json!({"input_file_id":j.file,"endpoint":contract::ENDPOINT,"completion_window":"24h","metadata":{"wenlan":digest}});
            j.attempted = true;
            j.phase = "creating".into();
            save(&path, &q)?;
            let response = json_reply(client.post(format!("{BASE}/batches")).json(&body)).await?;
            let j = q.jobs.get_mut(digest).unwrap();
            j.batch = Some(id(&response, "id")?);
            j.phase = "submitted".into();
            save(&path, &q)?;
            submitted += 1;
        }
    }
    let input = q.jobs.values().map(|j| j.input).sum::<u64>();
    let output = q.jobs.values().map(|j| j.output).sum::<u64>();
    Ok(
        json!({"packets":m.packets.len(),"submitted_now":submitted,"collected_now":checked,"billed_usage_reported":{"input":input,"output":output},"jobs":q.jobs}),
    )
}

#[test]
fn empty_slots_do_not_mix_waves() -> Result<()> {
    let mut q = Queue::default();
    assert!(returned_wave(&q));
    for i in 0..SLOTS {
        q.jobs.insert(
            i.to_string(),
            Job {
                attempted: true,
                batch: Some(format!("b{i}")),
                phase: "in_progress".into(),
                ..Default::default()
            },
        );
    }
    for i in 0..SLOTS {
        assert_eq!(available(&q)?, i);
        assert!(!returned_wave(&q));
        q.jobs.get_mut(&i.to_string()).unwrap().phase = "verified".into();
    }
    assert!(returned_wave(&q));
    let mut q: Queue = serde_json::from_slice(&serde_json::to_vec(&q)?)?;
    q.jobs.get_mut("0").unwrap().phase = "review".into();
    assert!(!returned_wave(&q));
    q.jobs.get_mut("0").unwrap().phase = "verified".into();
    q.jobs.insert(
        "uploaded".into(),
        Job {
            file: Some("file".into()),
            ..Default::default()
        },
    );
    assert!(returned_wave(&q));
    assert_eq!(available(&q)?, 2);
    q.jobs.get_mut("uploaded").unwrap().attempted = true;
    assert!(!returned_wave(&q));
    Ok(())
}
#[test]
fn current_wave_requires_its_own_evidence_and_usage_review() -> Result<()> {
    let t = tempfile::tempdir()?;
    let root = t.path();
    let mut q = Queue::default();
    let digest = sha("batch-a");
    assert_eq!(not_reviewed(root, &q)?, 0);
    q.jobs.insert(
        digest.clone(),
        Job {
            phase: "verified".into(),
            batch: Some("a".into()),
            input: 100,
            output: 20,
            verified: 1,
            checked_hash: sha("ok"),
            ..Default::default()
        },
    );
    fs::write(root.join(format!("{digest}.checked.json")), "ok")?;
    let review = root.join(format!("{digest}.review.json"));
    fs::write(&review, "inspected")?;
    assert_eq!(not_reviewed(root, &q)?, 1);
    save(
        &root.join("reviewed-wave.json"),
        &json!({"plan":"","packets":{(digest.clone()):{"input":100,"output":20,
        "requests":1,"checked":sha("ok"),"report":sha("inspected"),"batch":"a"}}}),
    )?;
    assert_eq!(not_reviewed(root, &q)?, 0);
    q.projection = Some("new-delta".to_string());
    assert_eq!(not_reviewed(root, &q)?, 0);
    q.jobs.get_mut(&digest).unwrap().input += 1;
    assert_eq!(not_reviewed(root, &q)?, 1);
    q.jobs.get_mut(&digest).unwrap().input -= 1;
    fs::write(&review, "stale")?;
    assert_eq!(not_reviewed(root, &q)?, 1);
    Ok(())
}
