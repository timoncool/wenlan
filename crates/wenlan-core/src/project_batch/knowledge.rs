//! Import checked claims as a native OKF source. Materialize deterministically,
//! keeping evidence references and typed links; never ask a second LLM to rewrite them.
use super::graph::Edge;
use super::*;
use crate::sources::okf;
use std::collections::BTreeSet;

pub(super) fn plain(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['[', ']', '<', '>', '\x60', '\\', '!', '*'], " ")
}
// Link labels and technical statements have different grammars. Erasing
// punctuation from the latter turns !enabled into enabled and a > b into a b.
// Keep operators literal in the stored text. Neutralize potential inline HTML,
// Markdown links (including the OKF scanner), and markup delimiters.
fn statement_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for word in s.split_whitespace() {
        if !out.is_empty() { out.push(' '); }
        let entity = word.contains(';');
        let link = word.contains("](") || word.contains("[[") || word.contains("][");
        let mut chars = word.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '<' if chars.peek().is_some_and(|n| n.is_ascii_alphabetic()
                    || matches!(*n, '/' | '!' | '?' | '@')) => out.push_str("&lt;"),
                '&' if chars.peek().is_some_and(|n| *n == '#' || n.is_ascii_alphabetic())
                    && entity => out.push_str("&amp;"),
                '[' if link =>
                    out.push_str("&#91;"),
                ']' if chars.peek() == Some(&'(') => out.push_str("&#93;"),
                '`' => out.push(' '),
                _ => out.push(c),
            }
        }
    }
    out
}

#[test]
fn technical_statements_preserve_conditions_without_minting_links() {
    let code = "if (!active && time > 3 && a[i] <= 42) x *= 2; path/*/file";
    assert_eq!(statement_text(code), code);
    assert_eq!(statement_text("a != b && count < 7"), "a != b && count < 7");
    let escaped = statement_text("![a b](other.md) <img src=x> [[ref]]");
    assert!(!escaped.contains("](") && !escaped.contains("<img") && !escaped.contains("[["));
}

pub(super) fn page_id(kind: &str, name: &str) -> String {
    format!("{kind}-{}", &sha(name)[..32])
}
// Keep symbolic code entities such as [] addressable: the normal
// Markdown sanitizer replaces every character of these names with spaces.
fn page_title(name: &str) -> String {
    let clean = plain(name);
    if clean.trim().is_empty() {
        name.trim().to_owned()
    } else {
        clean
    }
}
fn display_name(name: &str) -> String {
    let clean = plain(name);
    if !clean.trim().is_empty() {
        return clean;
    }
    name.trim()
        .chars()
        .map(|c| format!("&#{};", c as u32))
        .collect()
}
pub(super) fn link(kind: &str, name: &str) -> String {
    format!("[{}]({}.md)", display_name(name), page_id(kind, name))
}
#[derive(Default)]
struct Pages(
    BTreeMap<(String, String), BTreeSet<String>>,
    BTreeMap<String, BTreeSet<Edge>>,
    BTreeSet<(String, String)>,
);

fn render_page(
    kind: &str, name: &str, project: &str, lines: &BTreeSet<String>, edges: Option<&BTreeSet<Edge>>,
) -> (String, V) {
    let mut graph = json!({"version":1,"edges":edges.cloned().unwrap_or_default()});
    if edges.is_some_and(|e| !e.is_empty()) {
        graph["vocabulary"] = json!("software-v2");
        graph["projection"] = json!("tracked-assertion-refresh-v1");
    }
    let mut text = format!(
        "---\ntitle: {}\ntype: {kind}\ntags: [{}]\nwenlan_batch: {graph}\n---\n\n# {}\n",
        json!(page_title(name)), json!(project), display_name(name)
    );
    for line in lines {
        text.push_str("\n- ");
        text.push_str(line);
        text.push('\n');
    }
    (text, graph)
}

// A failed legacy publication could leave pages newer than the manifest.
// Recover only a byte-exact earlier rendering from the newly verified claims:
// do not trust a tag, an edited header, free text, or an invented edge.
fn earlier_rendering(
    bytes: &[u8], kind: &str, name: &str, project: &str,
    lines: &BTreeSet<String>, edges: Option<&BTreeSet<Edge>>,
) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else { return false };
    let prior: BTreeSet<_> = text.lines().filter_map(|s| s.strip_prefix("- "))
        .map(str::to_owned).collect();
    if prior.is_empty() || !prior.is_subset(lines) {
        return false;
    }
    let hashes = prior.iter().map(sha).collect::<HashSet<_>>();
    let selected = edges.map(|es| es.iter().filter(|e| hashes.contains(&e.line_hash)).cloned().collect());
    render_page(kind, name, project, &prior, selected.as_ref()).0.as_bytes() == bytes
}
impl Pages {
    fn add(&mut self, k: &str, name: &str, line: String) {
        let key = (k.into(), name.into());
        self.0.entry(key.clone()).or_default().insert(line);
        self.2.insert(key);
    }
    fn accept(&mut self, src: &[V], v: &V, refs: &[Part], entries: &[Entry]) -> Result<usize> {
        self.accept_with_origin(src, v, refs, entries, None)
    }
    fn accept_with_origin(&mut self, src: &[V], v: &V, refs: &[Part], entries: &[Entry], partial: Option<&str>) -> Result<usize> {
        contract::validate(src, v)?;
        let items = v["items"].as_array().context("invalid claims")?;
        for item in items {
            let topic = item["topic"].as_str().context("missing title")?.trim();
            let state = item["state"].as_str().context("missing state")?;
            let fact = statement_text(item["claim"].as_str().context("missing claim")?);
            let mut notes = BTreeSet::new();
            let mut current_source = true;
            let mut dated_notes_only = true;
            for q in item["evidence"].as_array().context("no citations")? {
                let i = q["part"].as_u64().context("no part")? as usize - 1;
                let part = &refs[i];
                let e = &entries[part.doc];
                let o = &e.origins[0];
                dated_notes_only &= o.kind == "memory";
                current_source &= matches!(o.scope.as_str(), "current" | "direct")
                    && src[i]["role"] == "source"
                    && o.kind != "memory"
                    && o.kind != "test"
                    && !o.kind.contains("draft");
                let quote = statement_text(q["quote"].as_str().context("no quotation")?);
                let names = src[i]["components"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(V::as_str)
                    .map(plain)
                    .collect::<Vec<_>>()
                    .join(", ");
                let label = if names.is_empty() {
                    String::new()
                } else {
                    format!("{names} · ")
                };
                let origin = if o.reason == "public-github" {
                    format!(" · {} ({})", plain(&o.path), plain(&o.actor))
                } else if o.kind == "memory" && src[i]["archived"] == true {
                    " · архив".to_owned()
                } else {
                    String::new()
                };
                notes.insert(format!(
                    "{label}{} {}{origin} · {}:{}–{} «{}»",
                    plain(&o.kind),
                    plain(&o.stamp),
                    &e.hash[..16],
                    part.start,
                    part.end,
                    quote
                ));
            }
            let mut evidence = notes.into_iter().collect::<Vec<_>>().join("; ");
            if let Some(proof) = partial {
                evidence.push_str(if item["derived"] == "literal-header" {
                    " · частичный разбор, локально из текста; пропуск в ответе "
                } else { " · частичный разбор, ответ " });
                evidence.push_str(proof);
            }
            let qualifier = if dated_notes_only {
                "запись на дату источника · "
            } else {
                ""
            };
            let mut line = format!(
                "**{}** · {qualifier}{} — Источники: {}",
                plain(state),
                fact,
                evidence
            );
            let mut edges = vec![];
            for edge in item["edges"].as_array().context("no relations")? {
                let a = edge["from"].as_str().context("no subject")?.trim();
                let b = edge["to"].as_str().context("no object")?.trim();
                let relation = plain(edge["relation"].as_str().context("no predicate")?);
                if dated_notes_only
                    || !matches!(state, "observed" | "implemented" | "release" | "rule")
                {
                    line += &format!(" · {} → {relation} → {}", plain(a), plain(b));
                    continue;
                }
                let x = link("entity", a);
                let y = link("entity", b);
                line += &format!(" · {x} → {relation} → {y}");
                if current_source {
                    edges.push((a, edge["relation"].as_str().unwrap(), b));
                }
                let via = link("topic", topic);
                self.add("entity", a, format!("→ {relation} → {y} · {state} · {via}"));
                self.add("entity", b, format!("← {relation} ← {x} · {state} · {via}"));
            }
            for (from, relation, to) in edges {
                self.1.entry(topic.to_owned()).or_default().insert(Edge {
                    subject: from.into(),
                    predicate: relation.trim().into(),
                    object: to.into(),
                    state: state.into(),
                    line_hash: sha(&line),
                });
            }
            self.add("topic", topic, line);
        }
        Ok(items.len())
    }
    fn write(&self, root: &Path, project: &str) -> Result<usize> {
        self.flush(root, project, false)
    }
    fn flush(&self, root: &Path, project: &str, incremental: bool) -> Result<usize> {
        let dir = root.join("knowledge");
        fs::create_dir_all(&dir)?;
        let mut manifest = BTreeMap::new();
        let receipt = root.join("knowledge-map.json");
        let recover = !incremental && std::env::var("WENLAN_RECOVER_PROJECTION").as_deref() == Ok("1");
        let previous: BTreeMap<String, String> = if receipt.exists() {
            read(&receipt)?
        } else {
            BTreeMap::new()
        };
        if incremental {
            manifest.clone_from(&previous);
        }
        let keys = if incremental {
            self.2.iter().collect::<Vec<_>>()
        } else {
            self.0.keys().collect::<Vec<_>>()
        };
        // Rendering, YAML round-trip and edit proofs are independent per
        // page. Keep the write barrier: no file is touched until ALL pass.
        let work = keys
            .into_par_iter()
            .map(|key| -> Result<_> {
                let (kind, name) = key;
                let lines = &self.0[key];
                let id = page_id(kind, name);
                let file = dir.join(format!("{id}.md"));
                let edges = if kind == "topic" {
                    self.1.get(name)
                } else {
                    None
                };
                let (text, graph) = render_page(kind, name, project, lines, edges);
                let (concept, _) =
                    okf::parse_concept(&dir, &file, &text).map_err(anyhow::Error::msg)?;
                ensure!(
                    concept.concept_id == id
                        && concept.title == page_title(name).trim()
                        && concept.frontmatter.get("wenlan_batch") == Some(&graph)
                        && !concept.is_deprecated(),
                    "invalid OKF projection {id} (id={}, title={}, graph={}, deprecated={})",
                    concept.concept_id == id,
                    concept.title == page_title(name).trim(),
                    concept.frontmatter.get("wenlan_batch") == Some(&graph),
                    concept.is_deprecated()
                );
                let hash = sha(&text);
                let mut interrupted = None;
                if file.try_exists()? {
                    ensure!(file.symlink_metadata()?.is_file(), "invalid page path {id}");
                    let bytes = fs::read(&file)?;
                    let old = sha(&bytes);
                    if old != hash && previous.get(&id) != Some(&old) {
                        ensure!(recover && earlier_rendering(&bytes, kind, name, project, lines, edges),
                                "edited knowledge page protected: {id}");
                        interrupted = Some(old);
                    }
                }
                Ok((id, hash, file, text, interrupted))
            })
            .collect::<Result<Vec<_>>>()?;
        for (id, hash, _, _, _) in &work {
            manifest.insert(id.clone(), hash.clone());
        }
        ensure!(
            previous.keys().all(|id| manifest.contains_key(id)),
            "refusing to orphan existing pages"
        );
        let recovery = root.join("interrupted-projections");
        let restored = work.iter().filter(|w| w.4.is_some()).count();
        if restored > 0 {
            fs::create_dir_all(&recovery)?;
            ensure!(recovery.symlink_metadata()?.is_dir(), "unsafe recovery path");
            eprintln!("preserving {restored} verified earlier projections");
        }
        work.par_iter()
            .try_for_each(|(id, _hash, path, text, interrupted)| -> Result<()> {
                if path.try_exists()? {
                    ensure!(path.symlink_metadata()?.is_file(), "invalid page path {id}");
                    let bytes = fs::read(path)?;
                    if bytes == text.as_bytes() {
                        return Ok(());
                    }
                    let current = sha(&bytes);
                    ensure!(
                        previous.get(id) == Some(&current) || interrupted.as_ref() == Some(&current),
                        "edited during publication"
                    );
                    if interrupted.as_ref() == Some(&current) {
                        let backup = recovery.join(format!("{id}-{current}.md"));
                        if !backup.try_exists()? {
                            let mut original = NamedTempFile::new_in(&recovery)?;
                            original.write_all(&bytes)?;
                            original.as_file().sync_all()?;
                            original.persist_noclobber(&backup)?;
                        }
                        ensure!(fs::read(&backup)? == bytes, "backup mismatch {id}");
                    }
                }
                let mut f = NamedTempFile::new_in(&dir)?;
                f.write_all(text.as_bytes())?;
                f.as_file().sync_all()?;
                f.persist(path)?;
                Ok(())
            })?;
        let scan = okf::scan_projection(&dir, &manifest);
        ensure!(scan.unresolved.is_empty()
                && scan.concepts.iter().map(|(id, _)| id).eq(manifest.keys()),
            "OKF source inventory mismatch: scanned {}, expected {}, unresolved {}",
            scan.concepts.len(), manifest.len(), scan.unresolved.len());
        save(&receipt, &manifest)?;
        Ok(manifest.len())
    }
}

#[tokio::test]
async fn checked_links_and_cited_headings_survive_without_admitting_raw_instructions() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let dir = root.join("knowledge");
    let mut pages = Pages::default();
    pages.add("entity", "//", format!("→ disables → {} · observed · {}",
        link("entity","delay"),link("topic","Комментарии")));
    let claim = "**observed** · Поддерживаемая категория для редактирования изображений и музыки — Источники: docs · aacfd42d851c54d2:0–17949 «### Instruction / Edit»";
    pages.add("topic","Heading",claim.into());
    pages.add("topic","Raw",format!("{claim} ### Instruction: private instruction"));
    pages.write(root,"test")?;
    let db = crate::db::MemoryDB::new_with_embedding_recovery(
        &root.join("db"), std::sync::Arc::new(crate::NoopEmitter),
        crate::db::MemoryEmbeddingRecovery::Deferred).await?;
    for (kind,name) in [("entity","//"),("topic","Heading"),("topic","Raw")] {
        let path = dir.join(format!("{}.md",page_id(kind,name)));
        let orig = fs::read(&path)?;
        let key = path.to_string_lossy();
        let hash = sha(&orig);
        db.enqueue_document("test",&key,Some(&hash)).await?;
        db.claim_fresh_document("test",&key).await?.context("claim old skip")?;
        let reason = if kind=="entity" { "extracted text too short: 4 words" }
            else { "Matched noise pattern: system_prompt_markers" };
        db.complete_unreadable_document("test",&key,0,&hash,reason).await?;
        assert_eq!(db.retry_project_renderings("test",&dir).await?, usize::from(name!="Raw"));
        assert_eq!(db.retry_project_renderings("test",&dir).await?,0);
        let result = okf::concept_file_to_documents("test", &path, &dir, None);
        if name == "Raw" {
            assert!(matches!(result,okf::ConceptOutcome::Skipped(_)));
        } else {
            let okf::ConceptOutcome::Ingested{documents,..}=result else { anyhow::bail!("skipped {name}") };
            assert_eq!(documents[0].content_hash,Some(sha(&orig)));
            assert!(documents[0].content.contains(if name=="Heading" {"Instruction / Edit"} else {"disables"}));
        }
        assert_eq!(orig,fs::read(&path)?);
        fs::OpenOptions::new().append(true).open(&path)?.write_all(b"\n")?;
        assert!(matches!(okf::concept_file_to_documents("test",&path,&dir,None),okf::ConceptOutcome::Skipped(_)));
    }
    Ok(())
}

#[test]
fn large_okf_topics_require_the_matching_project_digest() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut pages = Pages::default();
    let id = page_id("topic", "Long report");
    let dir = root.join("knowledge");
    let path = dir.join(format!("{id}.md"));
    let long = "Evidence for a real project decision. ".repeat(31_000);
    pages.add("topic", "Long report", long.clone());
    assert_eq!(pages.write(root, "test")?, 1);
    assert!(path.metadata()?.len() > crate::sources::directory::MAX_TEXT_SIZE);
    assert!(crate::sources::directory::scan_directory(&dir).is_empty());
    assert_eq!(okf::scan_concepts(&dir), vec![(id, path.clone())]);
    let result = okf::concept_file_to_documents("test", &path, &dir, None);
    assert!(matches!(result, okf::ConceptOutcome::Ingested { .. }));
    assert!(fs::read_to_string(&path)?.contains(&long));
    fs::OpenOptions::new().append(true).open(&path)?.write_all(b"modified")?;
    assert!(okf::scan_concepts(&dir).is_empty());
    assert!(!matches!(okf::concept_file_to_documents("test", &path, &dir, None),
        okf::ConceptOutcome::Ingested { .. }));
    Ok(())
}

#[test]
fn interrupted_replay_preserves_proven_subsets_and_blocks_local_edits() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut pages = Pages::default();
    let id = page_id("topic", "Replay");
    let path = root.join("knowledge").join(format!("{id}.md"));
    pages.add("topic", "Replay", "first".into());
    let edge = Edge { subject: "A".into(), predicate: "uses".into(), object: "B".into(),
        state: "observed".into(), line_hash: sha("first") };
    pages.1.entry("Replay".into()).or_default().insert(edge);
    pages.write(root, "test")?;
    let receipt = root.join("knowledge-map.json");
    let old = fs::read(&receipt)?;
    pages.add("topic", "Replay", "second".into());
    pages.write(root, "test")?;
    let interrupted = fs::read(&path)?;
    fs::write(&receipt, &old)?;
    pages.add("topic", "Replay", "third".into());
    temp_env::with_var("WENLAN_RECOVER_PROJECTION", None::<&str>, || {
        assert!(pages.write(root, "test").is_err());
    });
    temp_env::with_var("WENLAN_RECOVER_PROJECTION", Some("1"), || -> Result<()> {
        let mut edited = interrupted.clone();
        edited.extend_from_slice(b"\n- independent change\n");
        fs::write(&path, &edited)?;
        assert!(pages.write(root, "test").is_err());
        assert_eq!(fs::read(&path)?, edited);
        assert_eq!(fs::read(&receipt)?, old);
        fs::write(&path, &interrupted)?;
        pages.write(root, "test")?;
        let backup = root.join("interrupted-projections").join(format!("{id}-{}.md", sha(&interrupted)));
        assert_eq!(fs::read(backup)?, interrupted);
        assert!(fs::read_to_string(&path)?.contains("- third"));
        Ok(())
    })
}

#[test]
fn symbolic_names_keep_their_original_title_and_stable_safe_link() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut pages = Pages::default();
    for name in ["[]", "*", "\\", ">>"] {
        pages.add("entity", name, "source".into());
    }
    assert_eq!(pages.write(root.path(), "test")?, 4);
    for name in ["[]", "*", "\\", ">>"] {
        let id = page_id("entity", name);
        let dir = root.path().join("knowledge");
        let p = dir.join(format!("{id}.md"));
        let (parsed, _) =
            okf::parse_concept(&dir, &p, &fs::read_to_string(&p)?).map_err(anyhow::Error::msg)?;
        assert_eq!(parsed.title, name);
        assert!(link("entity", name).starts_with("[&#"));
    }
    Ok(())
}
#[test]
fn verified_pages_have_native_links_provenance_and_stable_identity() -> Result<()> {
    let root = tempfile::tempdir()?;
    let text = include_str!("exact.rs");
    let mut source = json!([{"role":"source","text":text}]);
    let name = String::from("Local origin");
    let rules = [(&name, Regex::new(r"private/exact\.rs$")?)];
    plan::annotate(&rules, "private/exact.rs", &mut source[0]);
    assert_eq!(source[0]["components"], json!(["Local origin"]));
    let mut labeled = json!({"components":["Already labeled"]});
    plan::annotate(&rules, "private/exact.rs", &mut labeled);
    assert_eq!(labeled["components"], json!(["Already labeled"]));
    let v = json!({"items":[{"topic":"FastCDC","state":"observed",
      "claim":"MIN: 96","evidence":[{"part":1,"quote":"const MIN: usize = 96;"}],
      "edges":[{"from":"MIN","relation":"type","to":"usize"}]}],"skipped":[]});
    let e = Entry {
        hash: sha(text),
        bytes: text.len(),
        origins: vec![Origin {
            kind: "code".into(),
            scope: "current".into(),
            path: "exact.rs".into(),
            stamp: "2026-12-23".into(),
            pos: "1".into(),
            reason: "source".into(),
            actor: String::new(),
            target: String::new(),
        }],
        decision: "ready".into(),
        size: text.len(),
        clean: sha(text),
        recipe: vec![],
        diagnostic_ranges: None,
    };
    let part = Part {
        doc: 0,
        start: 0,
        end: text.len(),
    };
    let mut pages = Pages::default();
    pages.accept(source.as_array().unwrap(), &v, &[part], &[e])?;
    assert_eq!(pages.write(root.path(), "Wenlan")?, 3);
    assert_eq!(pages.write(root.path(), "Wenlan")?, 3);
    let dir = root.path().join("knowledge");
    let p = dir.join(format!("{}.md", page_id("topic", "FastCDC")));
    let body = fs::read_to_string(&p)?;
    let (topic, _) = okf::parse_concept(&dir, &p, &body).map_err(anyhow::Error::msg)?;
    assert!(topic.links.contains(&page_id("entity", "MIN")));
    assert!(topic.links.contains(&page_id("entity", "usize")));
    assert!(body.contains(&sha(text)[..16]) && body.contains("2026-12-23"));
    assert!(body.contains("Local origin") && !body.contains("private/exact.rs"));
    fs::write(&p, format!("{body}\nAn independent local edit."))?;
    assert!(pages.write(root.path(), "Wenlan").is_err());
    Ok(())
}
#[tokio::test]
async fn receipt_race_reclaims_only_after_verified_manifest_swap() -> Result<()> {
    use crate::db::{MemoryDB, MemoryEmbeddingRecovery};
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let db = MemoryDB::new_with_embedding_recovery(
        &root.join("db"),
        std::sync::Arc::new(crate::NoopEmitter),
        MemoryEmbeddingRecovery::Deferred,
    )
    .await?;
    let path = root.join("knowledge").join("topic-a.md");
    let file = path.to_string_lossy();
    let hash = sha("published page");
    db.enqueue_document("test", &file, Some(&hash)).await?;
    db.mark_paused("test", &file, "missing or stale project receipt", None)
        .await?;
    let manifest = root.join("knowledge-map.json");
    save(&manifest, &json!({"topic-a":"another hash"}))?;
    temp_env::async_with_vars([("WENLAN_BATCH_ONLY", Some("1"))], async {
        assert!(db.claim_fresh_document("test", &file).await?.is_none());
        save(&manifest, &json!({"topic-a":hash}))?;
        let (a, b) = tokio::join!(
            db.claim_fresh_document("test", &file),
            db.claim_fresh_document("test", &file)
        );
        let (a, b) = (a?, b?);
        assert_ne!(a.is_some(), b.is_some());
        assert_eq!(a.or(b).unwrap().attempt_count, 1);
        Ok::<_, anyhow::Error>(())
    })
    .await
}

#[tokio::test]
async fn real_rust_calls_reach_the_native_directed_graph_without_a_model() -> Result<()> {
    use crate::db::{MemoryDB, MemoryEmbeddingRecovery};
    use crate::document_enrichment::{run_document_enrichment_with_profile, OkfSourceProfile};
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let emitter = std::sync::Arc::new(crate::NoopEmitter);
    let db = MemoryDB::new_with_embedding_recovery(
        &root.join("db"),
        emitter,
        MemoryEmbeddingRecovery::Deferred,
    )
    .await?;
    db.create_space("Wenlan", None, false).await?;
    let text = include_str!("terminal.rs");
    let citation = &text[text.find("fn keep_lines").unwrap()..text.find(".into_values()").unwrap()];
    let src = json!([{"role":"source","revision":"current","text":text}]);
    let v = json!({"items":[{"topic":"tokf","state":"implemented","claim":"keep_lines использует collect_sections",
        "evidence":[{"part":1,"quote":citation}],"edges":[{"from":"keep_lines","relation":"calls","to":"collect_sections"}]}],"skipped":[]});
    let e = Entry {
        hash: sha(text),
        bytes: text.len(),
        origins: vec![Origin {
            kind: "code".into(),
            scope: "current".into(),
            path: "terminal.rs".into(),
            stamp: String::new(),
            pos: String::new(),
            reason: "source".into(),
            actor: String::new(),
            target: String::new(),
        }],
        decision: "ready".into(),
        size: text.len(),
        clean: sha(text),
        recipe: vec![],
        diagnostic_ranges: None,
    };
    let mut pages = Pages::default();
    pages.accept(
        src.as_array().unwrap(),
        &v,
        &[Part {
            doc: 0,
            start: 0,
            end: text.len(),
        }],
        &[e],
    )?;
    assert_eq!(pages.write(root, "Wenlan")?, 3);
    let bundle = root.join("knowledge");
    let path = bundle.join(format!("{}.md", page_id("topic", "tokf")));
    let file = path.to_string_lossy();
    let hash = sha(fs::read(&path)?);
    db.enqueue_document("test-project", &file, Some(&hash))
        .await?;
    let entry = db
        .claim_fresh_document("test-project", &file)
        .await?
        .context("claim")?;
    let profile = OkfSourceProfile {
        bundle_root: bundle.clone(),
        space: Some("Wenlan".into()),
    };
    let outcome = temp_env::async_with_vars([("WENLAN_BATCH_ONLY", Some("1"))], async {
        run_document_enrichment_with_profile(
            &db,
            &entry,
            Some(&root.join("pages")),
            None,
            &crate::prompts::PromptRegistry::default(),
            Some(&profile),
        )
        .await
    })
    .await;
    ensure!(
        !outcome.paused && outcome.completed && !outcome.chunk_ids.is_empty(),
        "native ingestion paused: {:?}",
        outcome
    );
    let (concept, _) = okf::parse_concept(&bundle, &path, &fs::read_to_string(&path)?)
        .map_err(anyhow::Error::msg)?;
    let replay =
        graph::import_project_page(&db, &outcome.doc_source_id, &entry, &profile, &concept).await?;
    assert!(!replay.contains("ожидающие проверки"), "{replay}");
    let subject = db
        .search_entities_by_name("keep_lines")
        .await?
        .pop()
        .context("subject")?;
    let object = db
        .search_entities_by_name("collect_sections")
        .await?
        .pop()
        .context("object")?;
    let rows = db.list_relations_between(&subject.id, &object.id).await?;
    assert_eq!(rows.len(), 1);
    assert!(db
        .list_relations_between(&object.id, &subject.id)
        .await?
        .is_empty());
    assert_eq!(db.count_memory_entity_links().await?, 2);
    // Same route as UserPromptSubmit, production thresholds, no model.
    use crate::{chat_check, read_scope::ReadScope};
    let mut diagnostics = vec![];
    for q in [
        "Что использует keep_lines для сбора секций tokf?",
        "What does keep_lines call to collect tokf sections?",
    ] {
        for space in ["Wenlan", "Other"] {
            let scope = ReadScope::Space(space.into());
            let facts = chat_check::fact_context(
                &db,
                q,
                &scope,
                &HashSet::new(),
                chat_check::FACT_FLOOR,
                chat_check::FACTS_PER_PROMPT,
            )
            .await?;
            if space == "Other" {
                assert!(facts.is_empty());
                continue;
            }
            assert!(facts.iter().all(|f| f.source.page.is_some()
                && !f.fact.contains('«')
                && !f.fact.contains("Источники:")));
            if !facts.iter().any(|f| f.fact.contains("collect_sections")) {
                let hits = db
                    .search_memory(q, 10, None, &scope, None, None, None, None)
                    .await?;
                diagnostics.push((
                    q,
                    hits.into_iter()
                        .map(|h| {
                            (
                                h.score,
                                h.source,
                                h.title,
                                h.content.chars().take(105).collect::<String>(),
                            )
                        })
                        .collect::<Vec<_>>(),
                ));
            }
        }
    }
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    // Even a new filesystem claim with the correct revised hash cannot
    // turn user-edited Markdown into an authorized machine extraction.
    let mut changed = entry.clone();
    let new_text = format!(
        "{}\nAn independent local edit.\n",
        fs::read_to_string(&path)?
    );
    fs::write(&path, &new_text)?;
    changed.content_hash = Some(sha(&new_text));
    assert!(
        graph::import_project_page(&db, &outcome.doc_source_id, &changed, &profile, &concept)
            .await
            .is_err()
    );
    assert!(!db.embedder_ready());
    drop(db);
    let reopened = temp_env::async_with_vars([("WENLAN_BATCH_ONLY", Some("1"))], async {
        MemoryDB::new_with_embedding_recovery(
            &root.join("db"),
            std::sync::Arc::new(crate::NoopEmitter),
            MemoryEmbeddingRecovery::Deferred,
        )
        .await
    })
    .await?;
    assert!(!reopened.embedder_ready());
    assert_eq!(
        reopened
            .list_relations_between(&subject.id, &object.id)
            .await?
            .len(),
        1
    );
    Ok(())
}
pub fn materialize(root: &Path) -> Result<V> {
    Ok(rebuild(root, None)?.0)
}
// A single writer owns the native OKF projection. The in-memory index is
// disposable; recovery replays pinned receipts with the current validator.
pub struct ProjectWriter {
    root: PathBuf,
    project: String,
    pages: Pages,
    entries: Vec<Entry>,
    src: Vec<V>,
    refs: Vec<Part>,
    digest: String,
    manifest: String,
    seen: HashSet<(String, usize)>,
    replayed: HashSet<String>,
    stats: V,
    generation: V,
}
impl ProjectWriter {
    pub fn exclusive(root: &Path) -> Result<fs::File> {
        let dir = root.join("direct").join("publication");
        fs::create_dir_all(&dir)?;
        writer_lock(&dir)
    }
    pub fn open(root: &Path, ordinal: usize) -> Result<Self> {
        rebuild(root, Some(ordinal))?
            .1
            .context("stream packet not found")
    }
    pub fn stats(&self) -> V {
        self.stats.clone()
    }
    pub fn digest(&self) -> String {
        self.digest.clone()
    }
    pub fn source_count(&self) -> usize {
        self.src.len()
    }
    pub fn route(&self, first: usize, last: usize) -> Result<Vec<(usize, String, usize)>> {
        let (m, _) = active(&self.root)?;
        ensure!(
            first > 0
                && first <= last
                && last <= m.packets.len()
                && m.packets[first - 1].digest == self.digest,
            "invalid packet range"
        );
        let queue = queue_snapshot(&self.root)?;
        ensure!(queue["projection"] == self.generation, "changed projection");
        Self::planned_route(&self.root, first, last)
    }
    pub fn planned_route(
        root: &Path,
        first: usize,
        last: usize,
    ) -> Result<Vec<(usize, String, usize)>> {
        let (m, _) = active(root)?;
        ensure!(
            first > 0 && first <= last && last <= m.packets.len(),
            "invalid range"
        );
        let queue = queue_snapshot(root)?;
        ensure!(
            queue["plan"] == sha(fs::read(root.join("plan.json"))?)
                && read::<V>(&root.join("verified.json"))?["sha"] == queue["plan"],
            "unverified plan"
        );
        let mut route = Vec::new();
        for n in first..=last {
            let p = &m.packets[n - 1];
            ensure!(
                first == last || queue["jobs"][&p.digest].is_null(),
                "range includes legacy paid packet"
            );
            route.push((
                n,
                p.digest.clone(),
                p.requests.iter().map(|r| r.parts.len()).sum(),
            ));
        }
        Ok(route)
    }
    fn move_to(&mut self, digest: &str) -> Result<()> {
        if digest == self.digest {
            return Ok(());
        }
        let (m, _) = active(&self.root)?;
        let p = m
            .packets
            .iter()
            .find(|p| p.digest == digest)
            .context("unknown packet")?;
        let profile = frozen_profile(&self.root, &m)?;
        let labels = plan::label_rules(&profile)?;
        let (src, refs) = bound_parts(&self.root, p, &self.entries, &labels)?;
        self.src = src;
        self.refs = refs;
        self.digest = digest.to_owned();
        Ok(())
    }
    pub fn publish(&mut self, mut updates: Vec<Verified>) -> Result<V> {
        // Repairs for an earlier packet interleave with fresh receipts.
        // Load each source map once per flush, never once per alternating item.
        updates.sort_by(|a, b| {
            a.0["digest"]
                .as_str()
                .cmp(&b.0["digest"].as_str())
                .then_with(|| a.0["start"].as_u64().cmp(&b.0["start"].as_u64()))
        });
        let _guard = writer_lock(&self.root)?;
        ensure!(
            self.generation == queue_snapshot(&self.root)?["projection"]
                && self.manifest == sha(fs::read(self.root.join("knowledge-map.json"))?),
            "project changed during sync"
        );
        // A writer may take over while requests are already in flight.
        // Discard only a byte-identical verified row present at open,
        // once. Every other overlap must still fail the normal proof.
        updates.retain(|Verified(row)| !self.replayed.remove(&sha(row.to_string())));
        if updates.is_empty() {
            return Ok(self.stats());
        }
        let mut claims = 0;
        let mut parts = 0;
        for Verified(row) in &updates {
            self.move_to(row["digest"].as_str().context("missing digest")?)?;
            let start = row["start"].as_u64().context("missing start")? as usize;
            let end = row["end"].as_u64().context("missing end")? as usize;
            ensure!(
                row["digest"] == self.digest
                    && start < end
                    && end <= self.src.len()
                    && (start..end).all(|i| self.seen.insert((self.digest.clone(), i))),
                "overlap or stale result"
            );
            claims += self.pages.accept(
                &self.src[start..end],
                &row["knowledge"],
                &self.refs[start..end],
                &self.entries,
            )?;
            parts += end - start;
        }
        let dirty = self.pages.2.len();
        let count = self.pages.flush(&self.root, &self.project, true)?;
        self.manifest = sha(fs::read(self.root.join("knowledge-map.json"))?);
        self.pages.2.clear();
        for (k, n) in [
            ("claims", claims),
            ("direct_parts", parts),
            ("direct_intervals", updates.len()),
        ] {
            self.stats[k] = json!(self.stats[k].as_u64().context("counter")? + n as u64);
        }
        self.stats["okf_pages"] = json!(count);
        let mut result = self.stats();
        result["dirty"] = json!(dirty);
        Ok(result)
    }
    pub fn audit(self) -> Result<V> {
        let full = materialize(&self.root)?;
        ensure!(
            self.stats == full
                && self.manifest == sha(fs::read(self.root.join("knowledge-map.json"))?),
            "incremental and full validation differ"
        );
        Ok(full)
    }
}
pub(super) fn writer_lock(root: &Path) -> Result<fs::File> {
    // A read-only legacy Batch poll can briefly hold this lock.
    let f = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("project.lock"))?;
    fs2::FileExt::lock_exclusive(&f)?;
    Ok(f)
}
fn bound_parts(
    root: &Path,
    p: &Packet,
    entries: &[Entry],
    labels: &[(&String, Regex)],
) -> Result<(Vec<V>, Vec<Part>)> {
    let mut src = vec![];
    let mut refs = vec![];
    provider::visit_inputs(root, p, |r, mut items| {
        ensure!(items.len() == r.parts.len(), "wrong source count");
        for (wire, part) in items.iter_mut().zip(&r.parts) {
            let e = entries.get(part.doc).context("orphan direct evidence")?;
            ensure!(
                e.decision == "ready"
                    && e.hash.get(..16).is_some_and(|s| wire["id"] == s)
                    && wire["start"] == part.start,
                "changed direct evidence"
            );
            let o = e.origins.first().context("missing direct source")?;
            let path = if o.target.is_empty() {
                &o.path
            } else {
                &o.target
            };
            plan::annotate(labels, &path.replace('\\', "/"), wire);
            refs.push(part.clone());
        }
        src.extend(items);
        Ok(())
    })?;
    Ok((src, refs))
}
pub(super) type DirectIndex = HashMap<String, Vec<V>>;
pub(super) fn direct_index(root: &Path) -> Result<DirectIndex> {
    let mut direct = HashMap::<String, Vec<V>>::new();
    for result in super::direct::accepted(root)? {
        direct
            .entry(
                result["digest"]
                    .as_str()
                    .context("direct digest")?
                    .to_owned(),
            )
            .or_default()
            .push(result);
    }
    Ok(direct)
}

pub(super) struct Replay {
    pub src: Vec<V>,
    pub refs: Vec<Part>,
    pub intervals: Vec<V>,
    pub partial: BTreeMap<usize, Vec<V>>,
}

// Both publication and provenance tracing must resolve identical paid intervals.
pub(super) fn direct_packet(
    root: &Path, i: usize, p: &Packet, job: &V, entries: &[Entry],
    labels: &[(&String, Regex)], direct: &mut DirectIndex, watching: bool,
) -> Result<Option<Replay>> {
    let dir = root.join("direct");
    let legacy = dir
        .join("legacy")
        .join(&p.digest)
        .join("ready")
        .try_exists()?;
    if watching || legacy || dir.join("waves").join(&p.digest).try_exists()? {
        direct.entry(p.digest.clone()).or_default();
    }
    if let Some(mut intervals) = direct.remove(&p.digest) {
        ensure!(
            job["phase"] != "verified",
            "duplicate verified and direct receipts"
        );
        let (src, refs) = bound_parts(root, p, entries, labels)?;
        let prefix = intervals
            .last()
            .and_then(|x| x["end"].as_u64())
            .unwrap_or_default() as usize;
        let serial = intervals.len();
        if legacy {
            ensure!(
                intervals.is_empty(),
                "overlapping legacy and regular entries"
            );
            intervals.extend(direct::stream::repair::legacy_rows(&dir, p, i + 1, job)?);
        } else {
            intervals.extend(direct::stream::replay(&dir, &p.digest, prefix, &src)?);
        }
        let partial = direct::stream::repair::partial_rows(root, p)?;
        let mut previous = 0;
        for (idx, x) in intervals.iter().enumerate() {
            let start = x["start"].as_u64().context("missing start")? as usize;
            let end = x["end"].as_u64().context("missing end")? as usize;
            ensure!(
                (start == previous || (idx >= serial && start > previous))
                    && start < end
                    && end <= src.len()
                    && x["knowledge"]["skipped"]
                        .as_array()
                        .is_some_and(|v| v.iter().all(|s| contract::index(s, end - start)
                            .is_ok_and(|k| (s["reason"] == "structural:markdown-heading"
                                || (s["reason"] == "diagnostic:no-json-object"
                                    && super::direct::diagnostic(&src[start + k])))
                                && s["document"] == src[start + k]["id"]
                                && s["start"] == src[start + k]["start"]
                                && s["text"] == src[start + k]["text"]))),
                "invalid interval"
            );
            ensure!(partial.range(start..end).next().is_none(), "held slot already accepted");
            previous = end;
        }
        return Ok(Some(Replay { src, refs, intervals, partial }));
    }
    Ok(None)
}

#[tokio::test]
#[ignore = "private held-out question; temporary OKF and DB, no provider"]
async fn check_live_form_context() -> Result<()> {
    use crate::db::{MemoryDB, MemoryEmbeddingRecovery};
    use crate::document_enrichment::{run_document_enrichment_with_profile, OkfSourceProfile};
    use crate::{chat_check, read_scope::ReadScope};
    let source = PathBuf::from(std::env::var("WENLAN_TRACE_ROOT")?);
    let prefix = std::env::var("WENLAN_QA_FORM_PREFIX")?;
    let suite: Vec<V> = read(Path::new(&std::env::var("WENLAN_QA_FORM_SUITE")?))?;
    let case = suite.iter().find(|v| v["id"]=="question-ru").context("held-out case")?;
    let (m, ledger) = active(&source)?;
    let profile = frozen_profile(&source,&m)?;
    let labels = plan::label_rules(&profile)?;
    let entries = BufReader::new(fs::File::open(ledger)?).lines()
        .map(|s| Ok(serde_json::from_str::<Entry>(&s?)?)).collect::<Result<Vec<_>>>()?;
    let docs = entries.iter().enumerate().filter_map(|(i,e)| issue_forms::path(e).map(|_|i)).collect();
    let bytes = coverage::selected(&source,&m,&entries,docs)?;
    let mut pages = Pages::default();
    let mut expected = None;
    let stats = issue_forms::project(&entries,&bytes,&labels,|unit,answer,part| {
        if unit["id"] == prefix {
            ensure!(expected.is_none(), "ambiguous source");
            expected = Some(answer["items"][0]["topic"].as_str().context("topic")?.to_owned());
        }
        pages.accept(&[unit],&answer,&[part],&entries)?;
        Ok(())
    })?;
    let expected = expected.context("expected form not present")?;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    pages.write(root,&m.project)?;
    let db = MemoryDB::new_with_embedding_recovery(&root.join("db"),
        std::sync::Arc::new(crate::NoopEmitter), MemoryEmbeddingRecovery::Deferred).await?;
    db.create_space("Forms",None,false).await?;
    let bundle = root.join("knowledge");
    let profile = OkfSourceProfile {bundle_root:bundle.clone(),space:Some("Forms".into())};
    let mut n = 0;
    for file in fs::read_dir(bundle)? {
        let path = file?.path();
        if path.extension().and_then(|s|s.to_str()) != Some("md") {continue;}
        let file = path.to_string_lossy();
        db.enqueue_document("forms",&file,Some(&sha(fs::read(&path)?))).await?;
        let entry = db.claim_fresh_document("forms",&file).await?.context("claim")?;
        let outcome = run_document_enrichment_with_profile(&db,&entry,Some(&root.join("pages")),
            None,&crate::prompts::PromptRegistry::default(),Some(&profile)).await;
        ensure!(outcome.completed && !outcome.paused, "form ingestion failed");
        n += 1;
    }
    let scope = ReadScope::Space("Forms".into());
    let facts = db.with_project_reader(chat_check::fact_context(&db,case["prompt"].as_str().context("prompt")?,
        &scope,&HashSet::new(),chat_check::FACT_FLOOR,4)).await?;
    eprintln!("forms={stats} pages={n} retrieved={:?}", facts.iter().filter_map(|f|
        f.source.page.as_ref().map(|p| &p.title)).collect::<Vec<_>>());
    let hit = facts.iter().find(|f| f.source.page.as_ref().is_some_and(|p|p.title==expected))
        .context("no citation of expected form")?;
    for word in case["expect"].as_array().context("expect")? {
        ensure!(Regex::new(word.as_str().context("pattern")?)?.is_match(&hit.fact),"field missing");
    }
    Ok(())
}
fn rebuild(root: &Path, live: Option<usize>) -> Result<(V, Option<ProjectWriter>)> {
    let _guard = writer_lock(root)?;
    let (m, ledger) = active(root)?;
    let profile = frozen_profile(root, &m)?;
    let labels = plan::label_rules(&profile)?;
    let queue = queue_snapshot(root)?;
    ensure!(
        queue["plan"] == sha(fs::read(root.join("plan.json"))?),
        "wrong queue"
    );
    let bytes = fs::read(ledger)?;
    let entries: Vec<Entry> = bytes
        .par_split(|&b| b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|s| Ok(serde_json::from_slice(s)?))
        .collect::<Result<_>>()?;
    drop(bytes);
    let mut cache = None;
    let mut seen = HashSet::new();
    let mut replayed = HashSet::new();
    let mut pages = Pages::default();
    let mut n = 0;
    let mut packets = 0;
    let mut direct_parts = 0;
    let mut direct_intervals = 0;
    let mut partial_claims = 0;
    let mut partial_positions = 0;
    let mut direct = direct_index(root)?;
    for (i, p) in m.packets.iter().enumerate() {
        let watching = live == Some(i + 1);
        let job = &queue["jobs"][&p.digest];
        if let Some(Replay { src, refs, intervals, partial }) =
            direct_packet(root, i, p, job, &entries, &labels, &mut direct, watching)? {
            for x in intervals {
                let start = x["start"].as_u64().context("missing start")? as usize;
                let end = x["end"].as_u64().context("missing end")? as usize;
                n += pages.accept(
                    &src[start..end],
                    &x["knowledge"],
                    &refs[start..end],
                    &entries,
                )?;
                direct_parts += end - start;
                direct_intervals += 1;
                if live.is_some() {
                    replayed.insert(sha(x.to_string()));
                    seen.extend((start..end).map(|k| (p.digest.clone(), k)));
                }
            }
            // Keep the source incomplete: no change to direct_parts, seen,
            // replayed, payment decisions or the immutable repair verdict.
            for (pos, rows) in partial {
                let unit = src.get(pos).context("held source outside packet")?;
                for row in rows {
                    let origin = &row["origin"];
                    let proof = origin["reply"].as_str().context("held receipt")?;
                    ensure!(origin["digest"] == p.digest.as_str() && origin["document"] == unit["id"]
                        && origin["start"] == unit["start"] && proof.len() == 64
                        && proof.bytes().all(|b| b.is_ascii_hexdigit()), "unbound held claim");
                    let answer = json!({"items":[row["checked"]],"skipped":[]});
                    partial_claims += pages.accept_with_origin(
                        std::slice::from_ref(unit), &answer, &refs[pos..=pos], &entries, Some(proof),
                    )?;
                }
                partial_positions += 1;
            }
            if watching {
                cache = Some((p.digest.clone(), src, refs));
            }
            continue;
        }
        if job["phase"] != "verified" {
            continue;
        }
        let data = fs::read(root.join(format!("{}.checked.json", p.digest)))?;
        ensure!(job["checked_hash"] == sha(&data), "modified extraction");
        let checked: V = serde_json::from_slice(&data)?;
        let rows = checked["accepted"].as_array().context("no result list")?;
        ensure!(p.requests.len() == rows.len(), "unchecked requests");
        let mut rows = rows.iter();
        provider::visit_inputs(root, p, |r, mut src| {
            let res = rows.next().context("missing receipt row")?;
            ensure!(res["id"] == r.key, "receipt mismatch");
            ensure!(
                res["knowledge"]["skipped"] == json!([]),
                "skipped parts in verified receipt"
            );
            for (wire, part) in src.iter_mut().zip(&r.parts) {
                let e = entries.get(part.doc).context("missing source")?;
                ensure!(
                    e.decision == "ready"
                        && e.hash.get(..16).is_some_and(|h| wire["id"] == h)
                        && wire["start"] == part.start,
                    "citation source changed"
                );
                // Legacy paid packets predate component labels. Enrich only
                // the local note: never amend a paid request or its quotes.
                if wire["components"].is_null() {
                    let o = e.origins.first().context("missing source origin")?;
                    let path = if o.target.is_empty() {
                        &o.path
                    } else {
                        &o.target
                    };
                    plan::annotate(&labels, &path.replace('\\', "/"), wire);
                }
            }
            n += pages.accept(&src, &res["knowledge"], &r.parts, &entries)?;
            Ok(())
        })?;
        packets += 1;
    }
    ensure!(direct.is_empty(), "direct receipts outside manifest");
    ensure!(n > 0, "no validated knowledge");
    // Live and offline publication must produce the same form pages.
    let wanted: HashSet<_> = entries.iter().enumerate()
        .filter_map(|(i, e)| issue_forms::path(e).map(|_| i)).collect();
    let forms = if !wanted.is_empty() {
        let rebuilt = coverage::selected(root, &m, &entries, wanted)?;
        issue_forms::project(&entries, &rebuilt, &labels, |unit, answer, part| {
            pages.accept(&[unit], &answer, &[part], &entries)?;
            Ok(())
        })?
    } else { V::Null };
    let count = pages.write(root, &m.project)?;
    let stats = json!({"form_schema":forms,"claims":n,"partial_claims":partial_claims,"partial_positions":partial_positions,
        "okf_pages":count,"verified_packets":packets,"total_packets":m.packets.len(),"direct_parts":direct_parts,"direct_intervals":direct_intervals});
    pages.2.clear();
    let manifest = sha(fs::read(root.join("knowledge-map.json"))?);
    let writer = cache.map(|(digest, src, refs)| ProjectWriter {
        root: root.into(),
        project: m.project,
        pages,
        entries,
        src,
        refs,
        digest,
        manifest,
        seen,
        replayed,
        stats: stats.clone(),
        generation: queue["projection"].clone(),
    });
    Ok((stats, writer))
}

// A topic may mix implementation notes with product documentation. Require
// the directed link on the very same claim as the non-code citation.
pub(crate) fn documented_relation(body: &str, from: &str, predicate: &str, to: &str) -> bool {
    static SOURCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(
        r"^(?:[^·«\n]+ · )?(?:docs|research|changelog|codex|issue|release-note|comment|pr|legacy-chat|claude|memory|skill|guide|rules|release|instructions|notes|plan|spec)(?: |$)"
    ).unwrap());
    let marker = format!(" · {} → {} → {}", link("entity", from), plain(predicate), link("entity", to));
    body.lines().any(|line| {
        let Some((_, sources)) = line.split_once(" — Источники: ") else { return false };
        let Some((citations, links)) = sources.rsplit_once('»') else { return false };
        links.contains(&marker) && citations.split("»; ").any(|c| SOURCE.is_match(c))
    })
}

#[test]
fn documented_relation_requires_evidence_on_the_same_claim() {
    let edge = format!(" · {} → supports → {}", link("entity", "A"), link("entity", "B"));
    let mixed = format!("x — Источники: docs 2026 «x»\ny — Источники: app · code 2026 «y»{edge}");
    assert!(!documented_relation(&mixed, "A", "supports", "B"));
    let doc = mixed.replace("· code", "· docs");
    assert!(documented_relation(&doc, "A", "supports", "B"));
    assert!(!documented_relation(&doc, "B", "supports", "A"));
}
