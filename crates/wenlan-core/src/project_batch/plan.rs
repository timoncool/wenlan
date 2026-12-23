use super::*;
mod spans {
    use super::*;
    include!("exact.rs");
    pub(super) fn map(texts: &[String], entries: &mut [Entry]) -> Result<usize> {
        let mut dict = Dict::default();
        let mut seen = HashMap::new();
        let mut unique = 0;
        for (i, (t, e)) in texts.iter().zip(entries).enumerate() {
            if e.decision != "ready" {
                continue;
            }
            let mut offset = 0;
            let mut recipe = Vec::<Span>::new();
            for [d, a, b] in chunk(t, i, &mut seen, dict.index(texts, i), 512) {
                ensure!(d < i || (d == i && a <= offset), "forward reference");
                ensure!(
                    texts[d]
                        .get(a..b)
                        .is_some_and(|x| Some(x) == t.get(offset..offset + b - a)),
                    "span mismatch"
                );
                if d == i && a == offset {
                    unique += b - a
                }
                let mine = d == i && a == offset;
                if let Some(last) = recipe.last_mut() {
                    if last[0] == d && last[2] == a && (last[0] == i && last[2] == offset) == mine {
                        last[2] = b;
                        offset += b - a;
                        continue;
                    }
                }
                recipe.push([d, a, b]);
                offset += b - a;
            }
            ensure!(
                offset == t.len() && hash(t.as_bytes()) == e.clean,
                "span coverage mismatch"
            );
            e.recipe = recipe;
        }
        Ok(unique)
    }
}
fn wire(entry: &Entry, part: &Part, text: &str) -> V {
    let o = &entry.origins[0];
    let role = match o.actor.as_str() {
        _ if !o.target.is_empty() && o.kind.contains("draft") => "draft",
        "user" => "user",
        "assistant" => "assistant",
        _ if o.kind.contains("draft") => "draft",
        _ => "source",
    };
    let stamp = o
        .stamp
        .get(..10)
        .filter(|s| s.chars().all(|c| c.is_ascii_digit() || c == '-'));
    let mut v = json!({"id":&entry.hash[..16],"kind":o.kind,"role":role,"date":stamp,"start":part.start,"text":&text[part.start..part.end]});
    if o.scope == "current" {
        v["revision"] = json!("current");
    }
    if o.reason == "public-github" {
        let repo = o
            .path
            .strip_prefix("https://github.com/")
            .unwrap_or("")
            .split('/')
            .take(2)
            .collect::<Vec<_>>()
            .join("/");
        v["repository"] = json!(repo);
        v["subject"] = json!(o.pos);
        v["author_association"] = json!(o.actor);
        v["revision"] = json!(if o.kind.contains("draft") {
            "proposal"
        } else {
            "historical"
        });
        return v;
    }
    if matches!(o.kind.as_str(), "issue" | "pr" | "comment")
        && o.pos.chars().all(|c| c.is_ascii_digit())
        && !o.pos.is_empty()
    {
        v["number"] = json!(o.pos);
    }
    let path = if o.target.is_empty() {
        &o.path
    } else {
        &o.target
    };
    let name = path.rsplit(['\\', '/', '!']).next().unwrap_or_default();
    if name.len() < 128
        && name.is_ascii()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
        && !name.ends_with("jsonl")
        && !input::unsafe_text(name)
    {
        v["file"] = json!(name)
    }
    v
}
static BPE: LazyLock<tiktoken_rs::CoreBPE> =
    LazyLock::new(|| tiktoken_rs::o200k_base().expect("built-in tokenizer"));
pub(super) fn tokens(text: &str) -> usize {
    BPE.encode_ordinary(text).len()
}
fn split(
    t: &str,
    doc: usize,
    start: usize,
    end: usize,
    budget: usize,
    out: &mut Vec<(Part, usize)>,
) {
    let s = &t[start..end];
    let n = if s.len() > budget * 12 {
        usize::MAX
    } else {
        tokens(s)
    };
    if n <= budget {
        out.push((Part { doc, start, end }, n));
        return;
    }
    let mut pivot = (start + end) / 2;
    while !t.is_char_boundary(pivot) {
        pivot += 1
    }
    if let Some(i) = t[start..pivot].rfind('\n').filter(|i| *i > s.len() / 4) {
        pivot = start + i + 1
    }
    split(t, doc, start, pivot, budget, out);
    split(t, doc, pivot, end, budget, out)
}
pub(super) fn label_rules(p: &Project) -> Result<Vec<(&String, Regex)>> {
    p.labels
        .iter()
        .map(|(name, re)| -> Result<_> {
            ensure!(
                !name.trim().is_empty()
                    && !input::unsafe_text(name)
                    && !name.contains(['/', '\\', ':', '@', '\n', '\r']),
                "invalid component name"
            );
            let r = Regex::new(re)?;
            ensure!(!r.is_match(""), "empty component matcher");
            Ok((name, r))
        })
        .collect()
}

pub(super) fn annotate(rules: &[(&String, Regex)], path: &str, v: &mut V) {
    if !v["components"].is_null() {
        return;
    }
    let labels: Vec<_> = rules
        .iter()
        .filter(|(_, r)| r.is_match(path))
        .map(|(s, _)| s)
        .collect();
    if !labels.is_empty() {
        v["components"] = json!(labels);
    }
}
fn requests(
    p: &Project,
    entries: &[Entry],
    texts: &[String],
    unique: usize,
    paid: Option<&HashSet<(usize, usize, usize)>>,
) -> Result<Vec<(Request, Vec<u8>)>> {
    let pieces: Vec<_> = entries
        .par_iter()
        .enumerate()
        .map(|(i, e)| {
            let mut parts = vec![];
            let mut offset = 0;
            for &[d, a, b] in &e.recipe {
                if d == i && a == offset {
                    split(&texts[i], i, a, b, p.request_tokens, &mut parts)
                }
                offset += b - a;
            }
            parts
        })
        .collect();
    let mut groups = vec![];
    let mut group = vec![];
    let mut used = 0;
    let mut covered = 0;
    for (part, n) in pieces.into_iter().flatten() {
        if paid.is_some_and(|old| old.contains(&(part.doc, part.start, part.end))) {
            covered += part.end - part.start;
            continue;
        }
        if !group.is_empty() && used + n + 64 > p.request_tokens {
            groups.push(std::mem::take(&mut group));
            used = 0;
        }
        covered += part.end - part.start;
        used += n + 64;
        group.push(part);
    }
    if !group.is_empty() {
        groups.push(group)
    }
    ensure!(
        covered == unique && unique > 0,
        "no eligible input or byte coverage mismatch"
    );
    let overhead = tokens(
        &if paid.is_some() {
            contract::numbered(&p.name, &mut [])
        } else {
            contract::body(&p.name, &[])
        }
        .to_string(),
    );
    let label_rules = label_rules(p)?;
    let rows: Vec<_> = groups
        .into_par_iter()
        .map(|parts| -> Result<_> {
            let mut input = parts
                .iter()
                .map(|a| wire(&entries[a.doc], a, &texts[a.doc]))
                .collect::<Vec<_>>();
            let body = if paid.is_some() {
                for (part, v) in parts.iter().zip(&mut input) {
                    let o = &entries[part.doc].origins[0];
                    let path = if o.target.is_empty() {
                        &o.path
                    } else {
                        &o.target
                    }
                    .replace('\\', "/");
                    annotate(&label_rules, &path, v);
                    if o.kind == "memory" {
                        v["revision"] = json!("historical");
                        v["archived"] =
                            json!(path.split('/').any(|s| s.eq_ignore_ascii_case("trash")));
                    }
                    if o.kind == "pinned-source" {
                        if let Some((_, suffix)) = path.rsplit_once('@') {
                            if let Some((rev, _)) = suffix.split_once('!') {
                                if crate::code_basis_recheck::is_git_blob_id(rev) {
                                    v["revision"] = json!("historical");
                                    v["commit"] = json!(rev);
                                }
                            }
                        }
                    }
                    if matches!(
                        o.kind.as_str(),
                        "codex"
                            | "claude"
                            | "legacy-chat"
                            | "codex-projection"
                            | "rust-supplement"
                            | "claude-export"
                    ) {
                        v.as_object_mut().unwrap().remove("file");
                        v["thread"] = json!(&sha(&path)[..16]);
                    }
                    if o.reason.ends_with("research")
                        && (path.ends_with(".patch") || path.ends_with(".diff"))
                    {
                        v["role"] = json!("draft");
                        v["revision"] = json!("proposal");
                    }
                    if v["revision"].is_null() {
                        v["revision"] = json!(match o.scope.as_str() {
                            "history" if o.reason == "public-github" => "historical",
                            "reference" => "reference",
                            _ if o.kind.contains("draft") => "proposal",
                            _ if o.kind.contains("commit")
                                || o.kind.contains("git-")
                                || o.kind.contains("legacy-tag") =>
                                "historical",
                            _ => "unspecified",
                        });
                    }
                }
                contract::numbered(&p.name, &mut input)
            } else {
                contract::body(&p.name, &input)
            };
            let text = body["input"].as_str().context("missing input")?;
            let n = tokens(text) + overhead;
            let key = sha(body.to_string());
            let mut bytes = serde_json::to_vec(&contract::envelope(&key, body))?;
            bytes.push(b'\n');
            Ok((
                Request {
                    key,
                    tokens: n,
                    parts,
                },
                bytes,
            ))
        })
        .collect::<Result<_>>()?;
    let keys: HashSet<_> = rows.iter().map(|r| &r.0.key).collect();
    ensure!(keys.len() == rows.len(), "duplicate request");
    Ok(rows)
}
fn pack(
    root: &Path,
    rows: Vec<(Request, Vec<u8>)>,
    target: usize,
    verify: bool,
) -> Result<Vec<Packet>> {
    let total: usize = rows.iter().map(|r| r.0.tokens).sum();
    // Equalize by cumulative input tokens, preserving locality: do not
    // interleave all source families in every packet.
    let count = total.div_ceil(target).max(1).min(rows.len());
    let mut lanes: Vec<(usize, usize, Vec<_>)> = vec![(0, 0, vec![])];
    let mut assigned = 0usize;
    for (idx, (req, line)) in rows.into_iter().enumerate() {
        ensure!(line.len() < 200_000_000, "oversized request");
        let last = lanes.last().unwrap();
        if !last.2.is_empty()
            && ((assigned + req.tokens / 2) * count > total * lanes.len()
                || last.2.len() >= 50000
                || last.1 + line.len() >= 200_000_000)
        {
            lanes.push((0, 0, vec![]));
        }
        let lane = lanes.last_mut().unwrap();
        assigned += req.tokens;
        lane.0 += req.tokens;
        lane.1 += line.len();
        lane.2.push((idx, req, line))
    }
    lanes
        .into_par_iter()
        .map(|(tokens, bytes, mut lane)| -> Result<_> {
            lane.sort_by_key(|t| t.0);
            let mut payload = Vec::with_capacity(bytes);
            let mut requests = vec![];
            for (_, req, line) in lane {
                requests.push(req);
                payload.extend_from_slice(&line)
            }
            let digest = sha(&payload);
            let path = packet_path(root, &digest);
            if !verify && !path.exists() {
                let mut f = NamedTempFile::new_in(root)?;
                f.write_all(&payload)?;
                f.as_file().sync_all()?;
                f.persist_noclobber(&path)?;
            }
            ensure!(fs::read(path)? == payload, "packet does not match inputs");
            Ok(Packet {
                digest,
                tokens,
                bytes,
                requests,
            })
        })
        .collect()
}

// Run BEFORE chunking so a handle cannot be divided across two requests.
// Don't apply phone-number rules to source code; they also match constants.
pub(super) fn redact_transfer(text: &mut String) {
    static P: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)(?:[A-Z]:[/\\]+(?:Users|Documents and Settings)[/\\]+|/(?:Users|home)/)[^\\/"'<>|:\s]+|\b[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}\b|[A-Z]:[/\\]+Projects[/\\]+(?:TEMP[/\\]+)?"#).unwrap()
    });
    if P.is_match(text) {
        *text = P
            .replace_all(text, |c: &regex::Captures<'_>| {
                let m = c.get(0).unwrap().as_str();
                if m.contains('@') {
                    "[EMAIL]"
                } else if m.to_ascii_lowercase().contains("projects") {
                    "[PROJECTS]/"
                } else {
                    "[HOME]"
                }
            })
            .into_owned()
    }
    compact_embedded_data(text);
}

// Preserve the enclosing source, symbol and attachment identity. An embedded
// PNG / compiled Wasm blob isn't text for the LLM. Neither size nor entropy
// alone warrants removing a block. The unmodified bytes stay in the source.
pub(super) fn compact_embedded_data(text: &mut String) {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if text.len() < 600 {
        return;
    }
    static ENCODED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[a-zA-Z0-9+/]{600,}(?:\[REDACTED\][a-zA-Z0-9+/]*)*={0,2}").unwrap()
    });
    let mut compact = String::new();
    let mut at = 0;
    for mat in ENCODED.find_iter(text) {
        let s = mat.as_str();
        let bytes = s.as_bytes();
        let marker = if bytes.iter().all(|x| *x == bytes[0]) {
            format!("[repeated ASCII {} x {}]", bytes[0], bytes.len())
        } else {
            let decoded = STANDARD
                .decode(bytes)
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(bytes));
            // Some upstream snapshots applied credential masking *inside*
            // an encoded asset. Recognize its prefix but never describe the
            // hash of the remaining string as the hash of an intact asset.
            let (raw, damaged) = match decoded {
                Ok(raw) => (raw, false),
                Err(_) if s.contains("[REDACTED]") => {
                    let Ok(prefix) = STANDARD.decode(&bytes[..600]) else {
                        continue;
                    };
                    (prefix, true)
                }
                _ => continue,
            };
            let kind = if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
                "PNG"
            } else if raw.starts_with(b"\0asm") {
                "WASM"
            } else if raw.starts_with(b"\xff\xd8\xff") {
                "JPEG"
            } else if raw.starts_with(b"RIFF") {
                "RIFF"
            } else if raw.starts_with(b"\x1f\x8b") {
                "GZIP"
            } else if raw.contains(&0) && std::str::from_utf8(&raw).is_err() {
                "binary"
            } else {
                continue;
            };
            if damaged {
                format!(
                    "[embedded {kind}, already redacted, encoded_bytes={}, encoded_sha256={}]",
                    bytes.len(),
                    sha(bytes)
                )
            } else {
                format!(
                    "[embedded {kind}, bytes={}, sha256={}]",
                    raw.len(),
                    sha(&raw)
                )
            }
        };
        compact.push_str(&text[at..mat.start()]);
        compact.push_str(&marker);
        at = mat.end();
    }
    if at > 0 {
        compact.push_str(&text[at..]);
        *text = compact;
    }
}
#[test]
fn attachments_are_named_without_losing_text() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let png = include_bytes!("../../../../app/icons/32x32.png");
    let txt = STANDARD.encode(include_str!("exact.rs"));
    let mut payload = format!("icon='{}'; data='{txt}';", STANDARD.encode(png));
    compact_embedded_data(&mut payload);
    assert_eq!(
        payload,
        format!(
            "icon='[embedded PNG, bytes={}, sha256={}]'; data='{txt}';",
            png.len(),
            sha(png)
        )
    );
    let copy = payload.clone();
    compact_embedded_data(&mut payload);
    assert_eq!(copy, payload);
    let mut broken = STANDARD.encode(png);
    broken.replace_range(608..623, "[REDACTED]");
    compact_embedded_data(&mut broken);
    assert!(broken.starts_with("[embedded PNG, already redacted,"));
}
#[test]
fn masking_keeps_version_identifiers_and_technical_numbers() {
    let mut text = String::from(
        r"C:\Users\person\file.rs user@example.test D:/Projects/TEMP/repo/v1.2.3 9876543210",
    );
    redact_transfer(&mut text);
    assert_eq!(
        text,
        r"[HOME]\file.rs [EMAIL] [PROJECTS]/repo/v1.2.3 9876543210"
    );
}
fn schedule(
    root: &Path,
    base_hash: String,
    parent: V,
    p: &Project,
    config: Vec<u8>,
    mapping: HashMap<usize, usize>,
    mut entries: Vec<Entry>,
    mut docs: Vec<String>,
    inventory: V,
) -> Result<V> {
    let q: V = read(&root.join("queue.json"))?;
    ensure!(
        q["plan"] == base_hash && q["projection"] == parent,
        "live generation changed; stage again"
    );
    let known = q["jobs"].as_object().context("missing reservations")?;
    let mut packets = vec![];
    let mut keep = HashSet::new();
    let mut fixed = HashSet::new();
    for mut packet in active(root)?.0.packets {
        if !known.contains_key(&packet.digest) {
            continue;
        }
        for part in packet.requests.iter_mut().flat_map(|r| r.parts.iter_mut()) {
            part.doc = *mapping
                .get(&part.doc)
                .context("reserved document unavailable")?;
            ensure!(
                keep.insert((part.doc, part.start, part.end)),
                "duplicate paid range"
            );
            fixed.insert(part.doc);
        }
        packets.push(packet);
    }
    ensure!(known.len() == packets.len(), "orphan reservation");
    let corrected = docs
        .par_iter_mut()
        .zip(entries.par_iter_mut())
        .enumerate()
        .map(|(i, (text, e))| {
            if e.decision != "ready" || fixed.contains(&i) {
                return 0usize;
            }
            redact_transfer(text);
            let h = sha(&text);
            if h == e.clean {
                return 0;
            }
            e.clean = h;
            e.size = text.len();
            1
        })
        .sum::<usize>();
    let total = spans::map(&docs, &mut entries)?;
    let rows = requests(p, &entries, &docs, total, Some(&keep))?;
    let tokens: usize = rows.iter().map(|r| r.0.tokens).sum();
    let count = rows.len();
    rows.par_iter().try_for_each(|(_, line)| -> Result<()> {
        let v: V = serde_json::from_slice(line)?;
        let parts: Vec<V> = serde_json::from_str(v["body"]["input"].as_str().context("no input")?)?;
        for part in parts {
            let t = part["text"].as_str().context("no text")?;
            let mut test = t.to_owned();
            redact_transfer(&mut test);
            if test != t {
                let mut check = t.to_owned();
                compact_embedded_data(&mut check);
                let reason = if test == check {
                    "embedded payload"
                } else {
                    "personal data"
                };
                anyhow::bail!(
                    "unmasked {reason} in transfer part id={}, kind={}, start={}, length={}",
                    part["id"],
                    part["kind"],
                    part["start"],
                    t.len()
                );
            }
        }
        Ok(())
    })?;
    if !rows.is_empty() {
        packets.extend(pack(root, rows, p.packet_tokens, false)?)
    }
    let mut tmp = NamedTempFile::new_in(root)?;
    {
        let mut w = BufWriter::with_capacity(1024 * 1024, &mut tmp);
        for e in &entries {
            serde_json::to_writer(&mut w, e)?;
            w.write_all(b"\n")?;
        }
        w.flush()?;
    }
    tmp.as_file().sync_all()?;
    let ledger = sha(fs::read(tmp.path())?);
    let ledger_path = root.join(format!("{ledger}.ledger"));
    if !ledger_path.exists() {
        tmp.persist_noclobber(&ledger_path)?;
    }
    ensure!(
        sha(fs::read(&ledger_path)?) == ledger,
        "staged ledger changed"
    );
    let fingerprint = sha(&config);
    let frozen = root.join(format!("{fingerprint}.profile"));
    if !frozen.exists() {
        let mut f = NamedTempFile::new_in(root)?;
        f.write_all(&config)?;
        f.as_file().sync_all()?;
        f.persist_noclobber(&frozen)?;
    }
    ensure!(fs::read(frozen)? == config, "project profile changed");
    let stats = json!({"base":base_hash,"parent":parent,"workers":rayon::current_num_threads(),"existing_packets":known.len(),"pending_packets":packets.len()-known.len(),
        "new_requests":count,"new_tokens_estimate":tokens,"privacy_changes":corrected,"inventory":inventory,"unique_bytes":total});
    let m = Manifest {
        project: p.name.clone(),
        fingerprint,
        ledger,
        packets,
        stats,
    };
    coverage::check(root, &m, &entries)?;
    let raw = serde_json::to_vec(&m)?;
    let digest = sha(&raw);
    let plan = root.join(format!("{digest}.projection"));
    if !plan.exists() {
        save(&plan, &m)?;
    }
    ensure!(sha(fs::read(plan)?) == digest, "changed schedule");
    let previous = root.join("staged.json");
    let verified = previous.exists() && read::<V>(&previous)?["projection"] == digest;
    let report = json!({"projection":digest,"reproduced":verified,"stats":m.stats});
    save(&previous, &report)?;
    Ok(report)
}
pub async fn prepare(root: &Path, audit: bool) -> Result<V> {
    let _guard = lock(root)?;
    build(root, audit, false, None, false).await
}
pub async fn verify(root: &Path) -> Result<V> {
    let _guard = lock(root)?;
    build(root, false, true, None, false).await
}
/// Read the current sources and reconcile against the immutable base.
/// Do not take the transport lock during source discovery: wait must still
/// be able to collect results. Never create a second paid queue.
pub async fn delta(root: &Path) -> Result<V> {
    compare(root, false).await
}
pub async fn stage(root: &Path) -> Result<V> {
    compare(root, true).await
}
async fn compare(root: &Path, stage: bool) -> Result<V> {
    let _guard = lock(&root.join("delta"))?;
    let queue = root.join("queue.json");
    let (base, ledger, parent) = if queue.exists() {
        let q: V = read(&queue)?;
        let (m, path) = active(root)?;
        (m, path, q["projection"].clone())
    } else {
        (load(root)?, root.join("ledger.jsonl"), V::Null)
    };
    let hash = sha(fs::read(root.join("plan.json"))?);
    let entries = BufReader::new(fs::File::open(&ledger)?)
        .lines()
        .map(|line| Ok(serde_json::from_str::<Entry>(&line?)?))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        sha(fs::read(&ledger)?) == base.ledger,
        "source ledger changed"
    );
    build(root, false, false, Some((hash, parent, entries)), stage).await
}
async fn build(
    root: &Path,
    audit: bool,
    replay: bool,
    previous: Option<(String, V, Vec<Entry>)>,
    stage: bool,
) -> Result<V> {
    let extra = root.join("delta/project.json");
    let config = fs::read(if previous.is_some() && extra.exists() {
        extra
    } else {
        root.join("project.json")
    })?;
    let mut p: Project = serde_json::from_slice(&config)?;
    // Preserve reproducibility of the initial v1 plan. New projects use the
    // corrected wire format and redaction from their first request.
    let numbered = previous.is_none() && (!replay || load(root)?.stats["wire_version"] == 2);
    if previous.is_some() || numbered {
        p.edit_targets = true
    }
    ensure!(
        p.packet_tokens >= p.request_tokens && (256..=65536).contains(&p.request_tokens),
        "invalid packet or request capacity"
    );
    ensure!(
        !p.name.trim().is_empty() && !input::unsafe_text(&p.name),
        "invalid project"
    );
    let policy = input::Policy::new(&p)?;
    let mut docs = input::collect(&p, root).await?;
    let mut entries: Vec<_> = docs
        .par_iter_mut()
        .map(|d| {
            let bytes = d.text.len();
            let decision = policy.assess(d);
            Entry {
                hash: std::mem::take(&mut d.digest),
                bytes,
                origins: std::mem::take(&mut d.origins),
                decision,
                clean: sha(&d.text),
                size: d.text.len(),
                recipe: vec![],
                diagnostic_ranges: None,
            }
        })
        .collect();
    let mut texts: Vec<_> = docs.into_iter().map(|d| d.text).collect();
    policy.conversations(&mut entries, &texts);
    let conflicts = context_scope::check(p.context_identity.as_ref(), &mut entries, &texts)?;
    let logs = diagnostics::Filter::new(&p.engine_log_tags)?;
    entries
        .par_iter_mut()
        .zip(texts.par_iter_mut())
        .for_each(|(e, t)| logs.project(e, t));
    if numbered {
        entries
            .par_iter_mut()
            .zip(texts.par_iter_mut())
            .for_each(|(e, text)| {
                if e.decision == "ready" {
                    redact_transfer(text);
                    e.clean = sha(&text);
                    e.size = text.len();
                }
            });
    }
    let mut ordered: Vec<_> = entries.into_iter().zip(texts).collect();
    let rank = |o: &Origin| match o.scope.as_str() {
        "current" => 0,
        _ if matches!(
            o.kind.as_str(),
            "release" | "changelog" | "rules" | "memory" | "issue" | "comment" | "pr"
        ) =>
        {
            1
        }
        _ if matches!(
            o.kind.as_str(),
            "claude"
                | "codex"
                | "legacy-chat"
                | "claude-export"
                | "rust-supplement"
                | "codex-projection"
        ) =>
        {
            2
        }
        "reference" => 4,
        _ => 3,
    };
    ordered.par_sort_unstable_by(|(a, _), (b, _)| {
        let x = &a.origins[0];
        let y = &b.origins[0];
        (
            rank(x),
            &x.path,
            &x.stamp,
            x.pos.parse::<usize>().ok(),
            &a.hash,
        )
            .cmp(&(
                rank(y),
                &y.path,
                &y.stamp,
                y.pos.parse::<usize>().ok(),
                &b.hash,
            ))
    });
    (entries, texts) = ordered.into_iter().unzip();
    let mut counts = BTreeMap::<String, [usize; 3]>::new();
    let mut origins = 0;
    let mut bytes = 0;
    for e in &entries {
        origins += e.origins.len();
        bytes += e.bytes;
        let a = counts.entry(e.decision.clone()).or_default();
        a[0] += 1;
        a[1] += e.origins.len();
        a[2] += e.size;
    }
    let mut stats = json!({"project":p.name,"records":origins,"documents":entries.len(),"source_bytes":bytes,"by_status_documents_records_bytes":counts,"workers":rayon::current_num_threads()});
    stats["cleaned_texts"] = json!(entries.iter().filter(|e| e.hash != e.clean).count());
    if !conflicts.is_empty() {
        stats["conflicting_threads"] = json!(conflicts);
    }
    if numbered {
        stats["wire_version"] = json!(2);
    }
    eprintln!("{stats}");
    if let Some((base_hash, parent, old)) = previous {
        ensure!(
            load(root)?.project == p.name,
            "delta for a different project"
        );
        let mut lookup: HashMap<_, _> = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.hash.clone(), i))
            .collect();
        let mut priority = Vec::new();
        let mut risks = Vec::new();
        let mut unchanged = 0;
        let mut changes: BTreeMap<String, usize> = BTreeMap::new();
        let mut mapping = HashMap::new();
        for (orig, e) in old.into_iter().enumerate() {
            let Some(i) = lookup.remove(&e.hash) else {
                risks.push(json!({"hash":e.hash,"previous":e.decision,"now":"missing"}));
                continue;
            };
            let new = &mut entries[i];
            // A projection hashes the post-redaction view. Compare like
            // with like, without changing already-reserved legacy inputs.
            if new.decision == "ready" && e.clean != new.clean {
                redact_transfer(&mut texts[i]);
                new.clean = sha(&texts[i]);
                new.size = texts[i].len();
            }
            if e.decision != new.decision || e.clean != new.clean {
                *changes
                    .entry(format!("{} -> {}", e.decision, new.decision))
                    .or_default() += 1;
            }
            if e.decision == "ready" {
                let recorded_cleanup = new
                    .diagnostic_ranges
                    .as_ref()
                    .is_some_and(|r| r.matches(&e.clean));
                if new.decision == "ready" && e.clean == new.clean {
                    mapping.insert(orig, priority.len());
                    priority.push(i);
                    unchanged += 1;
                } else if new.decision == "hold:foreign-context"
                    && p.context_identity.is_some()
                    && (new.clean == e.clean || {
                        let mut masked = texts[i].clone();
                        redact_transfer(&mut masked);
                        sha(masked) == e.clean
                    })
                {
                    // Same material, conflicting project attribution. Keep it
                    // locally. Do not map it to a paid part: schedule must
                    // still fail if it was ever reserved.
                    continue;
                } else if recorded_cleanup
                    && matches!(new.decision.as_str(), "ready" | "local:diagnostic")
                {
                    // Replan as new. NEVER create a mapping for a changed
                    // source: schedule() must refuse if money was reserved.
                    continue;
                } else {
                    risks.push(json!({"hash":e.hash,"previous":e.decision,"now":new.decision}));
                }
            }
        }
        let prior: HashSet<_> = priority.iter().copied().collect();
        priority.extend((0..entries.len()).filter(|i| !prior.contains(i)));
        let mut sorted = Vec::with_capacity(entries.len());
        let mut docs = Vec::with_capacity(entries.len());
        let mut pool: Vec<_> = entries.into_iter().zip(texts).map(Some).collect();
        for i in priority {
            let (e, t) = pool[i].take().context("duplicate delta id")?;
            sorted.push(e);
            docs.push(t);
        }
        if stage {
            ensure!(
                risks.is_empty(),
                "previous material changed; inspect delta first"
            );
            return schedule(
                root, base_hash, parent, &p, config, mapping, sorted, docs, stats,
            );
        }
        let total = spans::map(&docs, &mut sorted)?;
        let mut extra_bytes = 0;
        let mut additional = 0;
        for (i, e) in sorted.iter().enumerate().skip(unchanged) {
            if e.decision != "ready" {
                continue;
            }
            additional += 1;
            let mut offset = 0;
            for &[d, a, b] in &e.recipe {
                if d == i && a == offset {
                    extra_bytes += b - a
                }
                offset += b - a;
            }
        }
        ensure!(
            sha(fs::read(root.join("plan.json"))?) == base_hash,
            "base changed"
        );
        let dir = root.join("delta");
        let mut tmp = NamedTempFile::new_in(&dir)?;
        {
            let mut w = BufWriter::with_capacity(1024 * 1024, &mut tmp);
            for e in &sorted {
                serde_json::to_writer(&mut w, e)?;
                w.write_all(b"\n")?;
            }
            w.flush()?;
        }
        tmp.as_file().sync_all()?;
        let ledger = sha(fs::read(tmp.path())?);
        tmp.persist(dir.join("ledger.jsonl"))?;
        let main = json!({"base":base_hash,"ledger":ledger,"profile":sha(config),"added_documents":lookup.len(),
            "unchanged_planned":unchanged,"additional_candidates":additional,"unique_extra_bytes":extra_bytes,
            "unique_total_bytes":total,"status_changes":changes,"review_prior":risks.len(),"inventory":stats});
        save(&dir.join("changes.json"), &risks)?;
        save(&dir.join("audit.json"), &main)?;
        return Ok(main);
    }
    if !audit {
        let unique = spans::map(&texts, &mut entries)?;
        stats["unique_ready_bytes"] = json!(unique);
    }
    let mut f = NamedTempFile::new_in(root)?;
    {
        let mut w = BufWriter::with_capacity(1024 * 1024, &mut f);
        for e in &entries {
            serde_json::to_writer(&mut w, e)?;
            w.write_all(b"\n")?
        }
        w.flush()?;
    }
    f.as_file().sync_all()?;
    if audit {
        f.persist(root.join("audit.jsonl"))?;
        save(&root.join("audit.json"), &stats)?;
        return Ok(stats);
    }
    let ledger = sha(fs::read(f.path())?);
    let rows = requests(
        &p,
        &entries,
        &texts,
        stats["unique_ready_bytes"].as_u64().unwrap() as usize,
        numbered.then_some(&HashSet::new()),
    )?;
    stats["requests"] = json!(rows.len());
    stats["estimated_input_tokens"] = json!(rows.iter().map(|r| r.0.tokens).sum::<usize>());
    let packets = pack(root, rows, p.packet_tokens, replay)?;
    stats["packets"] = json!(packets.len());
    stats["packet_tokens_min_max"] = json!([
        packets.iter().map(|x| x.tokens).min(),
        packets.iter().map(|x| x.tokens).max()
    ]);
    let mut m = Manifest {
        project: p.name,
        fingerprint: sha(config),
        ledger,
        packets,
        stats,
    };
    if replay {
        let old = load(root)?;
        super::coverage::check(root, &old, &entries)?;
        m.stats["workers"] = old.stats["workers"].clone();
        ensure!(
            serde_json::to_vec(&old)? == serde_json::to_vec(&m)?,
            "plan drift"
        );
        save(
            &root.join("verified.json"),
            &json!({"sha":sha(fs::read(root.join("plan.json"))?)}),
        )?;
    } else {
        ensure!(
            !root.join("queue.json").exists()
                || fs::read(root.join("plan.json"))? == serde_json::to_vec(&m)?,
            "cannot replace an active plan"
        );
        f.persist(root.join("ledger.jsonl"))?;
        save(&root.join("plan.json"), &m)?;
    }
    Ok(m.stats)
}
