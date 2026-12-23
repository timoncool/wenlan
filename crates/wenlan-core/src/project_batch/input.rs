use super::*;
use std::collections::BTreeSet;
#[path = "holds.rs"]
mod holds;
pub use holds::audit_holds;
#[path = "evidence.rs"]
mod evidence;
#[path = "sections.rs"]
mod sections;
#[path = "source_symbols.rs"]
mod source_symbols;
#[allow(dead_code)]
pub(super) mod chats {
    use super::*;
    include!("session.rs");
    pub(in crate::project_batch) fn legacy_normalized(s: &str) -> String {
        clean(s)
    }
    type Message = (usize, String, String, String);
    pub(in crate::project_batch) fn extract(path: &Path, k: &str) -> Result<Vec<Message>> {
        read_session(path, k, |pos, reason, bytes| {
            ensure!(
                bytes.is_none(),
                "invalid transcript {}:{} ({})",
                path.display(),
                pos,
                reason
            );
            Ok(())
        })
    }
    // A corrupt or filtered event must not hide subsequent turns from the
    // audit. Direct unreviewed imports still fail closed on damaged input.
    pub(in crate::project_batch) fn read_session(
        path: &Path,
        k: &str,
        mut omitted: impl FnMut(usize, &str, Option<&[u8]>) -> Result<()>,
    ) -> Result<Vec<Message>> {
        let mut session = Session::default();
        let mut out = vec![];
        let file = fs::File::open(path)?;
        let reader: Box<dyn std::io::Read> = if path.extension().is_some_and(|e| e == "zst") {
            Box::new(zstd::stream::read::Decoder::new(file)?)
        } else {
            Box::new(file)
        };
        for (i, line) in BufReader::with_capacity(256 * 1024, reader)
            .split(b'\n')
            .enumerate()
        {
            let s = line?;
            if s.iter().all(u8::is_ascii_whitespace) {
                omitted(i + 1, "blank", None)?;
                continue;
            }
            let v: V = match serde_json::from_slice(&s) {
                Ok(v) => v,
                Err(e) => {
                    let why = if s.iter().all(|b| *b == 0) {
                        "nul"
                    } else if e.is_eof() {
                        "truncated"
                    } else {
                        "malformed"
                    };
                    omitted(i + 1, why, Some(&s))?;
                    continue;
                }
            };
            if k == "codex"
                && v["type"] == "session_meta"
                && v["payload"]["source"]["subagent"]["other"] == "guardian"
            {
                // Approval transcripts can contain mirrors of unrelated sessions.
                // They're not an author, a source or a context bridge.
                omitted(i + 1, "approval_session", None)?;
                out.clear();
                break;
            }
            let start = out.len();
            let ignored = session.ignored;
            let seen = k == "claude"
                && v["uuid"]
                    .as_str()
                    .is_some_and(|id| session.seen.contains(id));
            session.parse(k, &v);
            for e in session.items.drain(..).chain(session.alt.drain(..)) {
                let mut body = st(&e["text"]);
                if body.is_empty() && e["via"] == "completed" {
                    body = st(&v["payload"]["item"]["text"])
                }
                if !body.is_empty() {
                    out.push((
                        i + 1,
                        body.to_owned(),
                        st(&e["role"]).into(),
                        st(&e["time"]).into(),
                    ))
                }
            }
            if start == out.len() {
                let category = if v["isMeta"] == true {
                    "metadata"
                } else if v["isCompactSummary"] == true {
                    "compact"
                } else if seen {
                    "duplicate_id"
                } else if ignored != session.ignored {
                    "service_text"
                } else if k == "claude"
                    && v["message"]["content"].as_array().is_some_and(|a| {
                        a.iter()
                            .any(|i| i["type"] == "tool_result" || i["type"] == "tool_use")
                    })
                {
                    "tool"
                } else {
                    "non_message"
                };
                omitted(i + 1, category, None)?;
            }
        }
        Ok(out)
    }
}
include!("terminal.rs");

type Blocks = Vec<[usize; 3]>;
fn decode(packed: Vec<u8>, stored: usize, recipe: Vec<u8>) -> Result<(Vec<u8>, Blocks)> {
    let data = zstd::bulk::decompress(&packed, stored)?;
    ensure!(data.len() == stored, "inconsistent zstd length");
    Ok((data, serde_json::from_slice(&recipe)?))
}
fn restore(docs: &[Document], size: usize, data: &[u8], recipe: Blocks) -> Result<String> {
    let mut dst = Vec::with_capacity(size);
    let mut offset: usize = 0;
    for [d, a, b] in recipe {
        ensure!(
            a < b && d <= docs.len() && b - a <= size - dst.len(),
            "invalid reference"
        );
        if d < docs.len() {
            dst.extend_from_slice(
                docs[d]
                    .text
                    .as_bytes()
                    .get(a..b)
                    .context("invalid parent span")?,
            )
        } else if a == dst.len() {
            let next = offset.checked_add(b - a).context("span overflow")?;
            dst.extend_from_slice(data.get(offset..next).context("truncated payload")?);
            offset = next;
        } else {
            ensure!(b <= dst.len(), "forward reference");
            dst.extend_from_within(a..b);
        }
    }
    ensure!(
        offset == data.len() && size == dst.len(),
        "unaccounted bytes"
    );
    Ok(String::from_utf8(dst)?)
}
pub(super) async fn snapshot(path: &Path, edit_targets: bool) -> Result<Vec<Document>> {
    let db = libsql::Builder::new_local(path)
        .flags(libsql::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .build()
        .await?;
    let con = db.connect()?;
    con.execute_batch("PRAGMA query_only=ON; BEGIN;").await?;
    let mut rows = con
        .query(
            "select id,digest,size,stored,recipe,payload from documents order by id",
            (),
        )
        .await?;
    let mut docs = Vec::new();
    let mut exhausted = false;
    while !exhausted {
        let mut batch = vec![];
        let mut raw = 0;
        while raw < 128 * 1024 * 1024 {
            // libSQL's local cursor can restart after SQLITE_DONE. Do not
            // call next again after flushing the final, partially filled block.
            let Some(r) = rows.next().await? else {
                exhausted = true;
                break;
            };
            ensure!(
                r.get::<i64>(0)? as usize == docs.len() + batch.len(),
                "document index gap"
            );
            let size = usize::try_from(r.get::<i64>(2)?)?;
            let stored = usize::try_from(r.get::<i64>(3)?)?;
            ensure!(stored <= size, "invalid document length");
            batch.push((
                r.get::<String>(1)?,
                size,
                stored,
                r.get::<Vec<u8>>(4)?,
                r.get::<Vec<u8>>(5)?,
            ));
            raw += size;
        }
        if batch.is_empty() {
            break;
        }
        let unpacked: Vec<_> = batch
            .into_par_iter()
            .map(|(h, n, z, r, p)| decode(p, z, r).map(|(v, b)| (h, n, v, b)))
            .collect::<Result<_>>()?;
        let begin = docs.len();
        for (digest, n, v, recipe) in unpacked {
            docs.push(Document {
                digest,
                text: restore(&docs, n, &v, recipe)?,
                origins: vec![],
            });
        }
        docs[begin..].par_iter().try_for_each(|doc| -> Result<()> {
            ensure!(sha(&doc.text) == doc.digest, "snapshot digest mismatch");
            Ok(())
        })?;
        eprintln!("Verified {} document hashes", docs.len());
    }
    drop(rows);
    let ids: HashMap<_, _> = docs
        .iter()
        .enumerate()
        .map(|(i, d)| (d.digest.clone(), i))
        .collect();
    ensure!(docs.len() == ids.len(), "duplicate document digest");
    let mut rs = con
        .query(
            if edit_targets {
                "select digest,kind,path,pos,stamp,actor,scope,reason,case when kind in ('draft','legacy-draft','edit-evidence','historical-edit') then coalesce(meta,'') else '' end from records order by id"
            } else {
                "select digest,kind,path,pos,stamp,actor,scope,reason,'' from records order by id"
            },
            (),
        )
        .await?;
    while let Some(r) = rs.next().await? {
        let id = *ids
            .get(&r.get::<String>(0)?)
            .context("unmatched source record")?;
        docs[id].origins.push(Origin {
            kind: r.get(1)?,
            path: r.get(2)?,
            pos: r.get(3)?,
            stamp: r.get(4)?,
            actor: r.get(5)?,
            scope: r.get(6)?,
            reason: r.get(7)?,
            target: r.get(8)?,
        });
    }
    ensure!(
        docs.iter().all(|d| !d.origins.is_empty()),
        "document without origin"
    );
    con.execute_batch("ROLLBACK;").await?;
    Ok(docs)
}
pub(super) async fn collect(p: &Project, root: &Path) -> Result<Vec<Document>> {
    let mut docs = if let Some(path) = &p.snapshot {
        snapshot(path, p.edit_targets).await?
    } else {
        vec![]
    };
    if !p.sources.is_empty() || !p.git_trees.is_empty() {
        let mut ids: HashMap<_, _> = docs
            .iter()
            .enumerate()
            .map(|(i, d)| (d.digest.clone(), i))
            .collect();
        let mut files = vec![];
        for src in &p.sources {
            ensure!(
                matches!(
                    src.kind.as_str(),
                    "claude" | "codex" | "posts" | "files" | "memory"
                ),
                "unknown source type"
            );
            for f in walkdir::WalkDir::new(src.path.canonicalize()?)
                .sort_by_file_name()
                .into_iter()
                .filter_entry(|e| e.file_name() != ".git")
            {
                let f = f?;
                if !f.file_type().is_file() {
                    continue;
                }
                ensure!(!f.path().starts_with(root), "output inside input");
                if src.kind == "memory"
                    && !f
                        .path()
                        .extension()
                        .is_some_and(|v| v.eq_ignore_ascii_case("md"))
                {
                    continue;
                }
                if !matches!(src.kind.as_str(), "files" | "memory")
                    && !f.file_name().to_str().is_some_and(|name| {
                        name.ends_with(".jsonl") || name.ends_with(".jsonl.zst")
                    })
                {
                    continue;
                }
                files.push((src, f.into_path()));
            }
        }
        let parsed: Vec<Vec<_>> = files
            .into_par_iter()
            .map(|(s, path)| -> Result<_> {
                let rows = if matches!(s.kind.as_str(), "files" | "memory") {
                    let bytes = fs::read(&path)?;
                    match String::from_utf8(bytes) {
                        Ok(text) if !text.contains('\0') => {
                            vec![(0, text, String::new(), String::new())]
                        }
                        _ => vec![(0, String::new(), String::new(), String::new())],
                    }
                } else {
                    chats::extract(&path, &s.kind)?
                };
                Ok(rows
                    .into_iter()
                    .map(|(line, text, actor, stamp)| {
                        let binary =
                            text.is_empty() && matches!(s.kind.as_str(), "files" | "memory");
                        (
                            sha(&text),
                            text,
                            Origin {
                                kind: if binary {
                                    "binary".into()
                                } else {
                                    s.kind.clone()
                                },
                                path: path.to_string_lossy().into_owned(),
                                pos: line.to_string(),
                                stamp,
                                actor,
                                scope: if s.mixed { "review" } else { "direct" }.into(),
                                reason: "source".into(),
                                target: String::new(),
                            },
                        )
                    })
                    .collect::<Vec<_>>())
            })
            .collect::<Result<_>>()?;
        let pinned = p
            .git_trees
            .par_iter()
            .map(pinned::tree)
            .collect::<Result<Vec<_>>>()?;
        for (digest, text, origin) in parsed.into_iter().chain(pinned).flatten() {
            let i = *ids.entry(digest.clone()).or_insert_with(|| {
                docs.push(Document {
                    digest,
                    text,
                    origins: vec![],
                });
                docs.len() - 1
            });
            docs[i].origins.push(origin);
        }
    }
    if !p.github.is_empty() {
        let imported = p
            .github
            .par_iter()
            .map(|(repo, pins)| github::load_pins(root, repo, pins))
            .collect::<Result<Vec<_>>>()?;
        merge_units(&mut docs, imported);
    }
    if p.structured_turns {
        let policy = Policy::new(p)?;
        supplement_turns(&mut docs, &policy);
    }
    if p.structured_documents {
        let policy = Policy::new(p)?;
        sections::supplement(&mut docs, &policy);
    }
    ensure!(!docs.is_empty(), "no input documents");
    Ok(docs)
}

pub(super) fn supplement_turns(docs: &mut Vec<Document>, policy: &Policy) {
    // Only extract a complete, independently attributable unit. No cutting
    // arbitrary prose at a keyword or moving context between user turns.
    let extra: Vec<_> = docs
        .par_iter()
        .map(|d| {
            let mut out = vec![];
            let body = d.text.trim();
            if !body.contains("<response-annotations>") && !body.contains("## My request:") {
                return out;
            }
            let mut keep = |unit: &str, part: &str| {
                let unit = unit.trim();
                if unit.is_empty()
                    || !policy.anchors.is_match(unit)
                    || policy.other.is_match(unit)
                    || NOISE.is_match(unit)
                    || unsafe_text(unit)
                    || crate::quality_gate::check_credentials(unit).is_some()
                {
                    return;
                }
                let digest = sha(unit);
                for origin in &d.origins {
                    if origin.actor != "user"
                        || !matches!(
                            origin.kind.as_str(),
                            "codex" | "rust-supplement" | "legacy-chat" | "codex-projection"
                        )
                        || origin.reason.contains("summary")
                        || SENSITIVE.is_match(&origin.path)
                        || policy.other.is_match(&origin.path.replace('\\', "/"))
                    {
                        continue;
                    }
                    let mut o = origin.clone();
                    o.reason = format!("envelope:{}:{part}", d.digest);
                    o.scope = "review".into();
                    out.push((digest.clone(), unit.to_owned(), o));
                }
            };
            if let Some((_, tail)) = body.split_once("<response-annotations>") {
                if let Some((json, _)) = tail.split_once("</response-annotations>") {
                    if let Ok(items) = serde_json::from_str::<Vec<V>>(json) {
                        for (i, v) in items.iter().enumerate() {
                            let (Some(text), Some(comment)) =
                                (v["text"].as_str(), v["annotation"].as_str())
                            else {
                                continue;
                            };
                            if text.trim().is_empty() || comment.trim().is_empty() {
                                continue;
                            }
                            keep(
                                &format!(
                                    "Цитата агента: {text}\nКомментарий пользователя: {comment}"
                                ),
                                &format!("annotation:{i}"),
                            );
                        }
                    }
                }
            }
            if let Some((intro, request)) = body.split_once("## My request:") {
                if !request.contains("## My request:")
                    && (intro.contains("</response-annotations>")
                        || intro.contains("# Files mentioned by the user:")
                        || intro.contains("# Files pasted by the user:"))
                {
                    keep(request, "request");
                }
            }
            out
        })
        .collect();
    merge_units(docs, extra);
}
fn merge_units(docs: &mut Vec<Document>, extra: Vec<Vec<(String, String, Origin)>>) {
    let mut ids: HashMap<_, _> = docs
        .iter()
        .enumerate()
        .map(|(i, d)| (d.digest.clone(), i))
        .collect();
    for (digest, text, o) in extra.into_iter().flatten() {
        let i = *ids.entry(digest.clone()).or_insert_with(|| {
            docs.push(Document {
                digest,
                text,
                origins: vec![],
            });
            docs.len() - 1
        });
        docs[i].origins.push(o);
    }
}
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i-u)-----BEGIN [A-Z0-9 -]*PRIVATE KEY|\b(?:sk[-_]|oc_sk_|github_pat_|gh[pousr]_|hf_|xox[baprs]-|AKIA|AIzaSy|glpat-|eyJhbGci)[\w-]{12,}|\b\d{7,12}:[\w-]{30,}|https?://[a-z0-9._%+-]+:[a-z0-9._%+!=~-]+@|(?:bearer\s+|(?:password|passwd|api[_-]?key|access[_-]?token|refresh[_-]?token|secret|bot_token|auth_token|private_key|cookie|authorization)\s*["']?\s*[:=]\s*["']?)[a-z0-9_./+~=-]{8,}|data:(?:image|audio|video)/[\w+.-]+;base64,"#).unwrap()
});
static SENSITIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[/\\!])(?:\.env(?:\..*)?|id_(?:rsa|ed25519)|\.npmrc|credentials[^/\\]*|[^/\\]*\.(?:pem|pfx|key|kdbx|p12|jks)|КОДЕКС\.txt)$").unwrap()
});
static NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^(?:PS [a-z]:\\| *Compiling \S+ v\d|OpenAI Codex v|>>> SENDER USER MESSAGES|(?:\[\d+\] )?tool exec result:|cargo:rerun-if-|<environment_context>|<guardian_|<tool_result|<tool_use|<local-command|<system-reminder>|<subagent_notification>|<permissions instructions>|# AGENTS\.md instructions|Chunk ID: \w+|Process exited with code \d)|\x00|\u{fffd}").unwrap()
});
pub(super) fn unsafe_text(t: &str) -> bool {
    source_symbols::suspect(t) || NOISE.is_match(t)
}
// Include held turns too. A rejected turn must remain a barrier, not
// disappear from the sequence when looking up surrounding context.
pub(super) fn timelines(entries: &[Entry]) -> HashMap<&str, Vec<(usize, usize, usize)>> {
    let mut threads = HashMap::<&str, Vec<(usize, usize, usize)>>::new();
    for (doc, e) in entries.iter().enumerate() {
        for (occ, o) in e.origins.iter().enumerate() {
            if matches!(
                o.kind.as_str(),
                "codex"
                    | "claude"
                    | "legacy-chat"
                    | "claude-export"
                    | "rust-supplement"
                    | "codex-projection"
            ) {
                if let Ok(pos) = o.pos.parse::<usize>() {
                    threads
                        .entry(o.path.as_str())
                        .or_default()
                        .push((pos, doc, occ));
                }
            }
        }
    }
    threads
}

pub(super) struct Policy {
    reviewed: BTreeMap<String, Vec<String>>,
    memory: Option<Regex>,
    structured_files: bool,
    research: Option<Regex>,
    symbols: bool,
    roots: Regex,
    anchors: Regex,
    other: Regex,
    allow: Option<Regex>,
    local: Option<Regex>,
}
impl Policy {
    pub fn new(p: &Project) -> Result<Self> {
        let optional = |pat: &str| {
            if pat.is_empty() {
                Ok(None)
            } else {
                Regex::new(pat).map(Some)
            }
        };
        let me = Self {
            reviewed: p.reviewed_references.clone(),
            memory: optional(&p.memory_paths)?,
            structured_files: p.structured_documents,
            research: optional(&p.research_evidence)?,
            symbols: p.source_symbols,
            roots: Regex::new(&p.roots)?,
            anchors: Regex::new(&p.anchors)?,
            other: Regex::new(&p.other_topics)?,
            allow: optional(&p.trusted_records)?,
            local: optional(&p.local_only)?,
        };
        ensure!(
            !me.roots.is_match("")
                && !me.anchors.is_match("")
                && !me.other.is_match("")
                && !me.memory.as_ref().is_some_and(|r| r.is_match(""))
                && !me.research.as_ref().is_some_and(|r| r.is_match(""))
                && !me.allow.as_ref().is_some_and(|r| r.is_match("")),
            "empty project matcher"
        );
        for (digest, names) in &me.reviewed {
            ensure!(
                p.structured_documents
                    && digest.len() == 64
                    && digest.bytes().all(|b| b.is_ascii_hexdigit())
                    && !names.is_empty()
                    && names.iter().all(|name| !name.is_empty()
                        && name
                            .chars()
                            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
                        && me.other.find(name).is_some_and(|m| m.as_str() == name)),
                "invalid reviewed reference"
            );
        }
        Ok(me)
    }
    fn project_note(&self, o: &Origin) -> bool {
        if o.kind != "memory" || !o.target.is_empty() || o.reason.contains("sensitive") {
            return false;
        }
        let path = o.path.replace('\\', "/");
        path.to_ascii_lowercase().ends_with(".md")
            && !self.other.is_match(&path)
            && ((o.scope == "direct" && o.reason == "source")
                || (o.scope == "history"
                    && o.reason.starts_with("section:")
                    && o.reason.contains(":direct-memory:"))
                || self.memory.as_ref().is_some_and(|r| r.is_match(&path)))
    }
    pub fn assess(&self, d: &mut Document) -> String {
        if d.origins
            .iter()
            .all(|o| o.kind == "gitlink" || (o.reason == "verified-tree" && o.kind == "binary"))
        {
            return "local:git-object".into();
        }
        let path = |o: &Origin| o.path.replace('\\', "/");
        if d.origins.iter().any(|o| {
            SENSITIVE.is_match(&o.path)
                || SENSITIVE.is_match(&o.target)
                || matches!(o.kind.as_str(), "credential-ref" | "library-row" | "binary")
        }) {
            return "local:private".into();
        }
        // Classify known local artefacts before scanning very large SQL dumps
        // or generated files. A second eligible origin still needs inspection.
        let local = |o: &Origin| {
            self.local.as_ref().is_some_and(|r| {
                r.is_match(&format!("{}:{}:{}:{}", o.kind, o.scope, o.reason, path(o)))
                    || (!o.target.is_empty() && r.is_match(&o.target.replace('\\', "/")))
            })
        };
        if d.origins.iter().all(local) {
            return "local:profile".into();
        }
        if d.text.contains("OpenAI Codex v") {
            let mut cuts = Exclusions::new();
            report(&[("report".into(), d.text.clone())], &mut cuts);
            if let Some(c) = cuts.get("report") {
                for &(a, b) in c.iter().rev() {
                    d.text.replace_range(a..b, "")
                }
            }
        }
        if d.text.trim().is_empty() {
            return "local:empty".into();
        }
        // Direct file intake uses String::from_utf8 (never lossy). U+FFFD
        // here is an actual character in the file, e.g. in a parser test.
        // Mark it explicitly, retaining the original SHA. This does not
        // permit unknown decodings, damaged transcripts or terminal noise.
        if self.structured_files
            && d.text.contains('\u{fffd}')
            && d.origins
                .iter()
                .all(|o| o.kind == "files" && o.reason == "source" && o.scope == "direct")
        {
            d.text = d.text.replace('\u{fffd}', "[U+FFFD in source]");
        }
        // A release may explicitly describe a literal replacement character
        // in inline code. Keep its meaning; a damaged word still fails NOISE.
        let mut reviewed_literal = false;
        if d.origins
            .iter()
            .all(|o| o.reason == "public-github" && o.kind == "release-note")
            && d.text.contains("`\u{fffd}`")
        {
            // Bind to the actual reviewed public record, not a rewritten
            // source. Recheck the transformed set of references as well.
            reviewed_literal = sections::reviewed_document(d, self);
            d.text = d.text.replace("`\u{fffd}`", "`U+FFFD`");
            reviewed_literal &= sections::approved(&d.digest, &d.text, self);
        }
        if NOISE.is_match(&d.text) {
            return "hold:noise".into();
        }
        let mut attributed = None;
        let mut related = false;
        let mut all_local = true;
        for (idx, o) in d.origins.iter().enumerate() {
            let path = path(o);
            let key = format!("{}:{}:{}:{}", o.kind, o.scope, o.reason, path);
            if local(o) {
                continue;
            }
            all_local = false;
            let target = o.target.replace('\\', "/");
            // A proposal is scoped by the file being edited, NOT by the
            // user's general chat folder. Keep both paths private.
            let owned_edit = !target.is_empty()
                && !target.contains("/../")
                && !target.contains(['\r', '\n', '\0'])
                && self.roots.is_match(&target)
                && !self.other.is_match(&target);
            let project = self.roots.is_match(&path);
            let structured = project
                && o.kind == "data"
                && o.reason == "research"
                && o.scope == "review"
                && self.research.as_ref().is_some_and(|r| r.is_match(&path))
                && evidence::recognized(&d.text);
            let trusted = owned_edit
                || self.project_note(o)
                || structured
                || (o.reason == "public-github"
                    && o.scope == "history"
                    && path.starts_with("https://github.com/"))
                || self.allow.as_ref().is_some_and(|r| r.is_match(&key));
            related |= project || trusted;
            if !self.other.is_match(&path)
                && (trusted || o.scope == "direct" || (project && o.scope != "review"))
            {
                if o.scope == "current" {
                    attributed = Some(idx);
                    break;
                }
                attributed.get_or_insert(idx);
            }
        }
        if all_local {
            return "local:profile".into();
        }
        if self.other.is_match(&d.text)
            && !reviewed_literal
            && !sections::reviewed_document(d, self)
        {
            return "hold:mixed".into();
        }
        // Keep original digest/provenance in the local ledger. Apply Wenlan's
        // personal-data redaction only to the transfer projection. Numeric
        // literals in code and checksums are not phone numbers.
        if attributed.is_none()
            && !related
            && !d.origins.iter().any(|o| {
                matches!(
                    o.kind.as_str(),
                    "claude"
                        | "codex"
                        | "legacy-chat"
                        | "claude-export"
                        | "rust-supplement"
                        | "codex-projection"
                )
            })
            && !self.anchors.is_match(&d.text)
        {
            return "hold:unresolved".into();
        }
        if d.origins.iter().any(|o| {
            {
                matches!(
                    o.kind.as_str(),
                    "claude"
                        | "codex"
                        | "legacy-chat"
                        | "claude-export"
                        | "rust-supplement"
                        | "codex-projection"
                        | "issue"
                        | "release-note"
                        | "pr-draft"
                        | "review-comment"
                        | "comment"
                        | "pr"
                        | "memory"
                        | "review-report"
                        | "qa-task"
                        | "qa-source"
                )
            }
        }) {
            d.text = crate::privacy::redact_pii(&d.text);
        }
        let public_source_example = d
            .origins
            .iter()
            .all(|o| o.reason == "public-github" && o.kind == "comment")
            && d.text.contains("```");
        let flagged = if self.symbols && public_source_example {
            // Still checked again on every outgoing part, including when a
            // code example coexists with a real assignment.
            source_symbols::suspect(&d.text)
        } else if self.symbols
            && SECRET.is_match(&d.text)
            && d.origins.iter().any(|o| {
                matches!(
                    o.kind.as_str(),
                    "code"
                        | "test"
                        | "pinned-source"
                        | "module-source"
                        | "files"
                        | "git-primary"
                        | "git-linked"
                        | "docs"
                        | "research"
                        | "archive-version"
                )
            })
        {
            if d.origins
                .iter()
                .all(|o| o.kind == "files" && o.scope == "direct")
            {
                source_symbols::mask_literal_pairs(&mut d.text);
            }
            source_symbols::project_source(&mut d.text);
            source_symbols::suspect(&d.text)
        } else {
            SECRET.is_match(&d.text)
        };
        if flagged
            || source_symbols::credential_gate(
                &d.text,
                self.symbols
                    && d.origins.iter().any(|o| {
                        matches!(
                            o.kind.as_str(),
                            "pinned-source"
                                | "module-source"
                                | "code"
                                | "files"
                                | "git-linked"
                                | "git-primary"
                        )
                    }),
            )
        {
            return "hold:secrets".into();
        }
        if attributed.is_none() && d.origins.iter().any(|o| self.other.is_match(&path(o))) {
            return "hold:mixed".into();
        }
        if let Some(idx) = attributed {
            d.origins.swap(0, idx);
            if self.project_note(&d.origins[0]) {
                sections::memory::prepare(d);
            }
            return "ready".into();
        }
        if self.anchors.is_match(&d.text) || related {
            return "hold:context".into();
        }
        "hold:unresolved".into()
    }

    /// Resolve complete conversational spans on the original timeline, not
    /// on digest order. Never propagate from a project to a mixed-topic turn.
    pub fn conversations(&self, entries: &mut [Entry], texts: &[String]) {
        let threads = timelines(entries);
        let accepted: Vec<Vec<_>> = threads
            .into_par_iter()
            .map(|(path, mut rows)| {
                rows.sort_unstable();
                let mut out = vec![];
                if self.other.is_match(&path.replace('\\', "/")) {
                    return out;
                }
                let mut pending = vec![];
                let mut active = false;
                for (_, idx, occ) in rows {
                    let e = &entries[idx];
                    let o = &e.origins[occ];
                    if o.reason.starts_with("envelope:") {
                        // A derived annotation is outside the timeline. Only the
                        // original turn may open or close a conversation window.
                        if matches!(e.decision.as_str(), "hold:context" | "ready")
                            && self.anchors.is_match(&texts[idx])
                        {
                            out.push((idx, occ));
                        }
                        continue;
                    }
                    if !matches!(
                        e.decision.as_str(),
                        "hold:context" | "hold:unresolved" | "ready"
                    ) || o.reason.contains("summary")
                        || o.reason.contains("projection-mirror")
                        || texts[idx].starts_with(['<'])
                    {
                        active = false;
                        pending.clear();
                        continue;
                    }
                    if self.anchors.is_match(&texts[idx]) {
                        if active {
                            out.append(&mut pending)
                        }
                        pending.clear();
                        out.push((idx, occ));
                        active = true;
                    } else if active {
                        // Only carry context through the matching project's turns.
                        // Parent-only and mixed material needs both bounding anchors.
                        if !matches!(o.scope.as_str(), "ums" | "linked" | "direct")
                            || o.reason.contains("parent-only")
                        {
                            pending.push((idx, occ));
                        } else if pending.is_empty() {
                            out.push((idx, occ));
                        } else {
                            pending.push((idx, occ));
                        }
                    }
                }
                out
            })
            .collect();
        let mut assignments = accepted.into_iter().flatten().collect::<Vec<_>>();
        assignments.par_sort_unstable();
        for (id, occ) in assignments {
            let e = &mut entries[id];
            if e.decision != "ready" {
                e.decision = "ready".into();
                e.origins.swap(0, occ);
            }
        }
    }
}
