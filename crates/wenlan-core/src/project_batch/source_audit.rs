//! Independently enumerate each physical chat and compare all message
//! variants, including Codex mirrors, with the local inventory. A matching
//! position isn't proof of a matching text; unknown is never auto-admitted.
use super::*;
type Counts = BTreeMap<String, usize>;
#[derive(Default)]
struct Thread {
    kind: &'static str,
    rows: HashMap<usize, HashSet<String>>,
    hashes: HashSet<String>,
}
fn increment(c: &mut Counts, k: &str) {
    *c.entry(k.into()).or_default() += 1;
}
fn display_path(s: &str) -> String {
    s.strip_prefix(r"\\?\").unwrap_or(s).replace('\\', "/")
}
// Compare only with the document at the original physical position. Do not
// equate semantic text, merge documents or expose the differing substrings.
fn compare_text(a: &str, b: &str) -> V {
    let nonspace = |c: &char| !c.is_whitespace();
    let kind = if a == b {
        "exact"
    } else if a.chars().filter(nonspace).eq(b.chars().filter(nonspace)) {
        "whitespace"
    } else if crate::privacy::redact_pii(a).trim() == b.trim() {
        "privacy"
    } else if a.contains(b) {
        "snapshot_substring"
    } else if b.contains(a) {
        "source_substring"
    } else {
        "different"
    };
    let overlap = |a: &str, b: &str| {
        a.chars()
            .zip(b.chars())
            .take_while(|(x, y)| x == y)
            .map(|(x, _)| x.len_utf8())
            .sum::<usize>()
    };
    let common = overlap(a, b);
    let suffix = a[common..]
        .chars()
        .rev()
        .zip(b[common..].chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum::<usize>();
    json!({"kind":kind,"prefix":common,"suffix":suffix,"source_changed_bytes":a.len()-common-suffix,"snapshot_changed_bytes":b.len()-common-suffix})
}
pub async fn audit_chats(
    root: &Path,
    id: Option<&str>,
    codex: &[PathBuf],
    claude: &[PathBuf],
) -> Result<V> {
    let _audit = lock(&root.join("chat-audit"))?;
    let (manifest, ledger) = if let Some(h) = id {
        projection(root, h)?
    } else if root.join("queue.json").exists() {
        active(root)?
    } else {
        (load(root)?, root.join("ledger.jsonl"))
    };
    let frozen = root.join(format!("{}.profile", manifest.fingerprint));
    let cfg = if frozen.exists() {
        frozen
    } else {
        root.join("project.json")
    };
    let bytes = fs::read(cfg)?;
    ensure!(sha(&bytes) == manifest.fingerprint, "profile drift");
    let profile: Project = serde_json::from_slice(&bytes)?;
    let anchors = Regex::new(&profile.anchors)?;
    let unrelated = Regex::new(&profile.other_topics)?;
    let mut threads = BTreeMap::<String, Thread>::new();
    let mut known = HashMap::new();
    let mut counts = Counts::new();
    for line in BufReader::new(fs::File::open(ledger)?).lines() {
        let e: Entry = serde_json::from_str(&line?)?;
        for o in e.origins {
            if !matches!(
                o.kind.as_str(),
                "claude" | "codex" | "legacy-chat" | "rust-supplement" | "codex-projection"
            ) {
                continue;
            }
            let path = display_path(&o.path);
            if !path.ends_with(".jsonl") && !path.ends_with(".jsonl.zst") {
                increment(&mut counts, "other_session_formats");
                continue;
            }
            let kind = match o.kind.as_str() {
                "claude" => "claude",
                "codex" | "codex-projection" => "codex",
                _ if path.contains("/.claude/") || o.reason.contains(":claude") => "claude",
                _ if path.contains("/.codex/") => "codex",
                _ => {
                    increment(&mut counts, "unclassified_session_formats");
                    continue;
                }
            };
            let t = threads.entry(path).or_default();
            ensure!(
                t.kind.is_empty() || t.kind == kind,
                "conflicting session kind"
            );
            t.kind = kind;
            if let Ok(pos) = o.pos.parse::<usize>() {
                t.rows.entry(pos).or_default().insert(e.hash.clone());
            } else {
                increment(&mut counts, "invalid_positions");
            }
            t.hashes.insert(e.hash.clone());
        }
        known.insert(e.hash, e.decision);
    }
    let mut reference = HashMap::new();
    if let Some(file) = &profile.snapshot {
        let documents = input::snapshot(file, profile.edit_targets).await?;
        reference = documents
            .into_iter()
            .filter(|d| {
                d.origins.iter().any(|o| {
                    matches!(
                        o.kind.as_str(),
                        "claude" | "codex" | "legacy-chat" | "rust-supplement" | "codex-projection"
                    )
                })
            })
            .map(|d| (d.digest, d.text))
            .collect::<HashMap<_, _>>();
    }
    let mut extra = Vec::new();
    for (kind, dirs) in [("codex", codex), ("claude", claude)] {
        for dir in dirs {
            for f in walkdir::WalkDir::new(dir.canonicalize()?).sort_by_file_name() {
                let f = f?;
                if !f.file_type().is_file() {
                    continue;
                }
                let path = display_path(&f.path().to_string_lossy());
                if !path.ends_with(".jsonl") && !path.ends_with(".jsonl.zst") {
                    continue;
                }
                if let Some(t) = threads.get(&path) {
                    ensure!(t.kind == kind, "conflicting kind for added source");
                } else {
                    extra.push((kind, path.clone()));
                    threads.insert(
                        path,
                        Thread {
                            kind,
                            ..Default::default()
                        },
                    );
                    increment(&mut counts, "new_sessions");
                }
            }
        }
    }
    let rows:Vec<_>=threads.par_iter().map(|(path,t)|{
        let mut stats=Counts::new();
        let mut unresolved=vec![];
        let mut content=HashSet::new();
        let mut observed=HashSet::new();
        let mut candidate=HashSet::new();
        increment(&mut stats,t.kind);
        let raw=Path::new(path);
        let before=fs::metadata(raw).and_then(|m|m.modified()).ok();
        let mut damaged=Vec::new();
        let result=input::chats::read_session(raw,t.kind,|pos,reason,bad|{
            if reason=="approval_session"{increment(&mut stats,"approval_sessions");}
            if let Some(bytes)=bad{
                increment(&mut stats,"damaged_records");
                damaged.push(json!({"pos":pos,"reason":reason,"bytes":bytes.len(),"sha256":sha(bytes)}));
            }
            if t.rows.contains_key(&pos){increment(&mut stats,&format!("prior_not_seen: {reason}"));}
            Ok(())
        });
        match &result{
            Ok(messages)=>{
                for (pos,s,actor,_) in messages{
                    increment(&mut stats,"messages");
                    let hash=sha(s);
                    observed.insert(*pos);
                    if t.rows.get(pos).is_some_and(|v|v.contains(&hash)){increment(&mut stats,"same_line_exact");}
                    if !content.insert(hash.clone()){increment(&mut stats,"copies_in_session");continue;}
                    let relevant=anchors.is_match(s);
                    let state=if t.hashes.contains(&hash){"same_session_exact"}
                        else if known.contains_key(&hash){"elsewhere_exact"}
                        else if t.rows.contains_key(pos){"same_position_changed"}
                        else {"no_match"};
                    increment(&mut stats,state);
                    if !relevant {continue;}
                    increment(&mut stats,"anchored_unique_in_session");
                    if let Some(d)=known.get(&hash) {
                        increment(&mut stats,&format!("anchor: {d}"));
                        continue;
                    }
                    // Classify display-only differences against the exact prior
                    // source, not a fuzzy match. Never use this to skip import.
                    let trimmed=s.trim();
                    let equivalent=|text:&str|{
                        let digest=sha(text);
                        t.hashes.contains(&digest).then_some(digest)
                    };
                    let normalized=equivalent(trimmed).map(|h|("trim",h))
                        .or_else(||equivalent(&trimmed.replace("\r\n","\n")).map(|h|("newlines",h)))
                        .or_else(||equivalent(&trimmed.replace("\n ","\n")).map(|h|("indent",h)))
                        .or_else(||equivalent(&trimmed.lines().map(str::trim_end).collect::<Vec<_>>().join("\n")).map(|h|("trailing_space",h)))
                        .or_else(||equivalent(&input::chats::legacy_normalized(s)).map(|h|("legacy_clean",h)));
                    let prior=normalized.map(|(why,digest)|{
                        increment(&mut stats,&format!("normalized: {why}"));
                        json!({"algorithm":why,"digest":digest,"decision":known.get(&digest)})
                    });
                    let class=if unrelated.is_match(s){"mixed"}
                        else if input::unsafe_text(s) || crate::quality_gate::check_credentials(s).is_some(){"guarded"}
                        else {"inspect"};
                    increment(&mut stats,&format!("anchor: {state}: {class}"));
                    if class=="inspect"{candidate.insert(hash.clone());}
                    let mut comparison=BTreeMap::new();
                    if prior.is_none(){
                        for h in t.rows.get(pos).into_iter().flatten() {
                            if let Some(base)=reference.get(h){
                                let delta=compare_text(s,base);
                                increment(&mut stats,&format!("compared: {class}: {}",delta["kind"].as_str().unwrap()));
                                comparison.insert(h.clone(),delta);
                            }
                        }
                    }
                    unresolved.push(json!({"pos":pos,"digest":hash,"actor":actor,"label":class,"match":state,"bytes":s.len(),"prior":prior,"comparison":comparison}));
                }
                if before!=fs::metadata(raw).and_then(|m|m.modified()).ok(){increment(&mut stats,"changed_during_read");}
                *stats.entry("prior_positions_not_seen".into()).or_default()+=t.rows.keys().filter(|k|!observed.contains(k)).count();
            }
            Err(_)=>increment(&mut stats,"unreadable"),
        }
        let error=result.err().map(|e|e.to_string());
        (path,stats,unresolved,candidate,error,damaged)
    }).collect();
    let mut pending = Vec::new();
    let mut possible = HashSet::new();
    for (path, stats, unresolved, unique, error, damaged) in rows {
        for (k, n) in &stats {
            *counts.entry(k.to_owned()).or_default() += n;
        }
        possible.extend(unique);
        pending.push(
            json!({"path":path,"counts":stats,"review":unresolved,"error":error,"damaged":damaged}),
        );
    }
    let stats = json!({"ledger":manifest.ledger,"workers":rayon::current_num_threads(),"sessions":threads.len(),
        "counts":counts,"inspect_distinct":possible.len(),"submitted":0});
    let name = if codex.is_empty() && claude.is_empty() {
        manifest.ledger.clone()
    } else {
        format!("{}.extended", manifest.ledger)
    };
    let file = root.join("chat-audit").join(format!("{name}.json"));
    save(&file, &json!({"stats":stats,"files":pending,"extra":extra}))?;
    Ok(stats)
}
#[tokio::test]
async fn finds_an_appended_turn_without_touching_the_queue() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("workspace");
    let sessions = tmp.path().join("sessions");
    fs::create_dir_all(&root)?;
    fs::create_dir_all(&sessions)?;
    let file = sessions.join("session.jsonl");
    let turn = |s: &str| {
        json!({"type":"event_msg","payload":{"type":"user_message","message":s}}).to_string() + "\n"
    };
    fs::write(&file, turn("Wenlan source audit"))?;
    save(
        &root.join("project.json"),
        &json!({"name":"Wenlan","sources":[{"path":sessions,"kind":"codex"}],
       "roots":"sessions","anchors":"Wenlan","other_topics":"unrelated","packet_tokens":1024,"request_tokens":512}),
    )?;
    prepare(&root, false).await?;
    let bytes = fs::read(root.join("plan.json"))?;
    assert_eq!(
        compare_text("тест\r\nправила", "тест\nправила")["kind"],
        "whitespace"
    );
    assert_eq!(compare_text("a+b", "a-b")["kind"], "different");
    assert_eq!(compare_text("aб", "a")["source_changed_bytes"], 2);
    let first = audit_chats(&root, None, &[], &[]).await?;
    assert_eq!(first["counts"]["same_line_exact"], 1);
    let mut f = fs::OpenOptions::new().append(true).open(&file)?;
    f.write_all(b"\0\0\n\xff\n{\"partial\":\n")?;
    f.write_all(turn("Wenlan next revision").as_bytes())?;
    f.write_all(turn("Wenlan unrelated").as_bytes())?;
    f.write_all(turn("Wenlan next revision").as_bytes())?;
    f.write_all(turn("  Wenlan source audit \n").as_bytes())?;
    let next = audit_chats(&root, None, &[], &[]).await?;
    assert_eq!(next["counts"]["normalized: trim"], 1);
    assert_eq!(next["counts"]["damaged_records"], 3);
    assert!(input::chats::extract(&file, "codex").is_err());
    assert_eq!(next["inspect_distinct"], 2);
    fs::write(sessions.join("added.jsonl"), turn("Wenlan extra turn"))?;
    let g = sessions.join("guardian.jsonl");
    let meta =
        json!({"type":"session_meta","payload":{"source":{"subagent":{"other":"guardian"}}}});
    fs::write(&g, format!("{meta}\n{}", turn("Wenlan mirrored approval")))?;
    assert!(input::chats::extract(&g, "codex")?.is_empty());
    let extended = audit_chats(&root, None, &[sessions], &[]).await?;
    assert_eq!(extended["counts"]["new_sessions"], 2);
    assert_eq!(extended["counts"]["approval_sessions"], 1);
    assert_eq!(extended["inspect_distinct"], 3);
    assert_eq!(next["counts"]["anchor: no_match: mixed"], 1);
    assert_eq!(next["counts"]["copies_in_session"], 1);
    assert_eq!(fs::read(root.join("plan.json"))?, bytes);
    assert!(!root.join("queue.json").exists());
    Ok(())
}
