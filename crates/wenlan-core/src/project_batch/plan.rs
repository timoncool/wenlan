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
    if matches!(o.kind.as_str(), "issue" | "pr" | "comment")
        && o.pos.chars().all(|c| c.is_ascii_digit())
        && !o.pos.is_empty()
    {
        v["number"] = json!(o.pos);
    }
    let name = o.path.rsplit(['\\', '/', '!']).next().unwrap_or_default();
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
fn tokens(text: &str) -> usize {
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
fn requests(
    p: &Project,
    entries: &[Entry],
    texts: &[String],
    unique: usize,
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
    let overhead = tokens(&contract::body(&p.name, &[]).to_string());
    let rows: Vec<_> = groups
        .into_par_iter()
        .map(|parts| -> Result<_> {
            let input = parts
                .iter()
                .map(|a| wire(&entries[a.doc], a, &texts[a.doc]))
                .collect::<Vec<_>>();
            let body = contract::body(&p.name, &input);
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
pub async fn prepare(root: &Path, audit: bool) -> Result<V> {
    let _guard = lock(root)?;
    build(root, audit, false).await
}
pub async fn verify(root: &Path) -> Result<V> {
    let _guard = lock(root)?;
    build(root, false, true).await
}
pub(super) async fn build(root: &Path, audit: bool, replay: bool) -> Result<V> {
    let config = fs::read(root.join("project.json"))?;
    let p: Project = serde_json::from_slice(&config)?;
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
            }
        })
        .collect();
    let mut texts: Vec<_> = docs.into_iter().map(|d| d.text).collect();
    policy.conversations(&mut entries, &texts);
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
    eprintln!("{stats}");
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
