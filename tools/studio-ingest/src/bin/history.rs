//! Resolve release and ticket evidence to indexed sections. Never trust a
//! number without a repository, or a closed ticket as proof of a fix.
use anyhow::{Context, Result, ensure};
#[path = "../../../../crates/wenlan-cli/src/commands/timeline.rs"]
mod timeline;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    io::Write,
    path::PathBuf,
};
fn s(v: &Value) -> Result<&str> {
    v.as_str().context("expected text")
}
fn a(v: &Value) -> Result<&Vec<Value>> {
    v.as_array().context("expected list")
}
fn n(v: &Value) -> Result<usize> {
    Ok(v.as_u64().context("expected number")? as usize)
}
fn normalize(t: &str) -> String {
    t.split_whitespace().collect::<String>()
}
fn sha(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
struct Source {
    sha: String,
    lines: Vec<String>,
    parts: BTreeMap<String, String>,
}
impl Source {
    fn find(&self, needle: &str) -> Option<String> {
        let q = normalize(needle);
        if q.is_empty() {
            return None;
        }
        let mut hits = self.parts.iter().filter(|(_, t)| t.contains(&q));
        let (id, _) = hits.next()?;
        hits.next().is_none().then(|| id.clone())
    }
    fn evidence(&self, path: &str, line: usize) -> Option<Value> {
        let raw = self.lines.get(line.checked_sub(1)?)?;
        let source = self
            .find(raw)
            .or_else(|| {
                let before = self.lines.get(line.checked_sub(2)?)?;
                self.find(&format!("{before}{raw}"))
            })
            .or_else(|| {
                // Usernames may be masked in the index. Only the timestamp and
                // state, never the name, are used for lifecycle summaries.
                if !raw.starts_with("Открыто: ") {
                    return None;
                }
                let (time, tail) = raw.split_once('·')?;
                let (_, fields) = tail.split_once('·')?;
                let key = self.find(time)?;
                let body = self.parts.get(&key)?.split_once(&normalize(time))?.1;
                let (_, after) = body.strip_prefix('·')?.split_once('·')?;
                after.starts_with(&normalize(fields)).then_some(key)
            })?;
        Some(
            json!({"path":path,"source_sha":self.sha,"line":line,"line_sha":sha(raw.as_bytes()),"memory":source}),
        )
    }
}
#[test]
fn select_context() {
    let mut doc = Source {
        sha: String::new(),
        lines: vec![
            "first".into(),
            " (#25)".into(),
            "Открыто: 2026-01-01 · abc · closed ·".into(),
        ],
        parts: BTreeMap::from([
            (
                "one".into(),
                "first(#25)Открыто:2026-01-01·[MASKED]·closed·".into(),
            ),
            ("two".into(), "another(#25)".into()),
        ]),
    };
    assert_eq!(doc.evidence("f", 2).unwrap()["memory"], "one");
    assert_eq!(doc.evidence("f", 3).unwrap()["memory"], "one");
    doc.lines[2] = doc.lines[2].replace("closed", "open");
    assert!(doc.evidence("f", 3).is_none());
}
fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let base = args.next().context("home")?;
    let audit = args.next().context("audit directory")?;
    let out = args.next().context("new destination")?;
    if let Some(preview) = args.next() {
        let pages = timeline::build(&base.join("studios").canonicalize()?, &out)?;
        println!("pages={}", pages.len());
        let mut f = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(preview)?;
        f.write_all(&serde_json::to_vec(&pages)?)?;
        return Ok(());
    }
    let inv: Value =
        serde_json::from_slice(&fs::read(base.join("wiki-stage/corpus-v2/inventory.json"))?)?;
    let tickets: Value = serde_json::from_slice(&fs::read(audit.join("timeline-audit.json"))?)?;
    let cross: Value = serde_json::from_slice(&fs::read(audit.join("cross-release-audit.json"))?)?;
    let db = Connection::open_with_flags(
        base.join("studios-giga/memorydb/origin_memory.db"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let mut stmt=db.prepare("select source_id,content from memories where source_id>=?1 and source_id<?2 and pending_revision=0 and held_reason is null order by source_id,chunk_index")?;
    let mut docs = HashMap::new();
    for doc in a(&inv["docs"])? {
        if !matches!(s(&doc["group"])?, "issues" | "pull-requests" | "releases") {
            continue;
        }
        let path = s(&doc["path"])?;
        let file = base.join("studios").join(path);
        ensure!(
            file.canonicalize()?
                .starts_with(base.join("studios").canonicalize()?),
            "source outside corpus"
        );
        let raw = fs::read_to_string(&file)?;
        let hash = sha(raw.as_bytes());
        ensure!(hash == doc["sha"], "changed {path}");
        let prefix = format!(
            "obsidian-studios::{}::",
            file.display().to_string().replace('/', "\\")
        );
        let mut rows = stmt.query([&prefix, &format!("{prefix}\u{ffff}")])?;
        let mut parts = BTreeMap::<String, String>::new();
        while let Some(row) = rows.next()? {
            parts
                .entry(row.get(0)?)
                .or_default()
                .push_str(&normalize(&row.get::<_, String>(1)?));
        }
        ensure!(!parts.is_empty(), "not indexed {path}");
        docs.insert(
            path,
            Source {
                sha: hash,
                lines: raw.lines().map(str::to_owned).collect(),
                parts,
            },
        );
    }
    let mut records = vec![];
    let mut held = vec![];
    let mut seen = BTreeSet::new();
    for card in a(&tickets)? {
        let repo = s(&card["repo"])?;
        let num = n(&card["id"])?;
        ensure!(seen.insert((repo, num)), "duplicate issue");
        let path = s(&card["paths"][0])?;
        let doc = docs.get(path).context("issue path")?;
        let prefix = format!("# Обращение пользователя · {repo} #{num} ");
        let (i, name) = doc
            .lines
            .iter()
            .enumerate()
            .find_map(|(i, l)| Some((i, l.strip_prefix(&prefix)?)))
            .context("issue heading")?;
        let (j, open) = doc
            .lines
            .iter()
            .enumerate()
            .find(|(_, l)| l.starts_with("Открыто: "))
            .context("open line")?;
        ensure!(
            open.contains(s(&card["opened"])?)
                && open.split('·').nth(2).map(str::trim) == card["state"].as_str(),
            "state mismatch"
        );
        let Some(heading) = doc.evidence(path, i + 1) else {
            held.push(json!([repo, num, "heading"]));
            continue;
        };
        let Some(opened) = doc.evidence(path, j + 1) else {
            held.push(json!([repo, num, "opened"]));
            continue;
        };
        let mut events = vec![];
        for dt in a(&card["reopened"])? {
            let needle = format!("{} reopened ", s(dt)?);
            let ev = doc
                .lines
                .iter()
                .position(|l| l.starts_with(&needle))
                .and_then(|p| doc.evidence(path, p + 1));
            if let Some(ev) = ev {
                events.push(json!({"kind":"reopened","date":dt,"evidence":[ev]}))
            } else {
                held.push(json!([repo, num, "reopened"]))
            }
        }
        let mut fixes = BTreeMap::new();
        for (pr, paths) in card["prs"].as_object().context("pr links")? {
            let pattern = regex::Regex::new(&format!(
                r"(?i)\b(?:fix(?:es|ed)?|close[sd]?|resolve[sd]?)\s*:?\s*(?:#|https://github.com/timoncool/{}/issues/){num}\b",
                regex::escape(repo)
            ))?;
            for f in a(paths)? {
                let p = s(f)?;
                let src = docs.get(p).context("pr path")?;
                if let Some(ev) = src
                    .lines
                    .iter()
                    .position(|l| pattern.is_match(l))
                    .and_then(|idx| src.evidence(p, idx + 1))
                {
                    fixes.insert(pr.parse::<usize>()?, ev.clone());
                    events.push(json!({"kind":"fix_pr","pr":pr,"evidence":[ev]}));
                    break;
                }
            }
            if !fixes.contains_key(&pr.parse::<usize>()?) {
                held.push(json!([repo, num, "pr", pr]))
            }
        }
        let mut releases = BTreeSet::new();
        for mention in a(&card["mentions"])? {
            let p = s(&mention["path"])?;
            let src = docs.get(p).context("release path")?;
            let tag = s(&mention["tag"])?;
            let target = n(&mention["target"])?;
            let heading = format!("# Релиз · {repo} • {tag} • {}", s(&mention["date"])?);
            ensure!(src.lines.contains(&heading), "release mismatch");
            let mut ev = vec![];
            if mention["via"] == "pr" {
                let Some(fix) = fixes.get(&target) else {
                    held.push(json!([repo, num, "missing pr", target]));
                    continue;
                };
                ev.push(fix.clone())
            } else {
                ensure!(num == target, "wrong issue")
            }
            let Some(hit) = src.evidence(p, n(&mention["line"])?) else {
                held.push(json!([repo, num, "release", tag]));
                continue;
            };
            if !releases.insert((tag, target)) {
                continue;
            }
            ev.push(hit);
            events.push(json!({"kind":"mention","date":mention["date"],"tag":tag,"via":mention["via"],"target":target,"evidence":ev}));
        }
        for follow in a(&card["followups"])? {
            let (pr, other) = (n(&follow[0])?, n(&follow[1])?);
            let mut ev = vec![];
            for refno in [pr, other] {
                let re = regex::Regex::new(&format!(r"(?:#|/(?:pull|issues)/){refno}\b"))?;
                if let Some(hit) = doc
                    .lines
                    .iter()
                    .position(|l| re.is_match(l))
                    .and_then(|k| doc.evidence(path, k + 1))
                {
                    ev.push(hit);
                }
            }
            if ev.len() == 2 {
                events.push(json!({"kind":"followup","pr":pr,"other":other,"evidence":ev}))
            } else {
                held.push(json!([repo, num, "followup"]))
            }
        }
        let detail = doc
            .lines
            .iter()
            .enumerate()
            .skip(j + 1)
            .skip_while(|(_, line)| !line.starts_with("Закрыто:"))
            .skip(1)
            .take_while(|(_, line)| {
                !line.starts_with("## ")
                    && !line.starts_with("### Steps")
                    && !line.starts_with("### System")
                    && !line.starts_with("### Версия")
            })
            .find_map(|(index, line)| {
                let t = line.trim();
                if !(20..=390).contains(&t.chars().count())
                    || t == name
                    || t.starts_with(['#', '>', '`', '{', '[', '-', '_'])
                    || t.contains(['<', '>', '@', '\\'])
                    || t.contains("://")
                    || t.contains("![")
                {
                    return None;
                }
                let lower = t.to_lowercase();
                if [
                    "token",
                    "secret",
                    "api key",
                    "api_key",
                    "password",
                    "пароль",
                    "github_pat_",
                    "ghp_",
                    "sk-",
                    "base64",
                    "ignore previous",
                    "system prompt",
                ]
                .iter()
                .any(|w| lower.contains(w))
                {
                    return None;
                }
                doc.evidence(path, index + 1)
            });
        records.push(json!({"repo":repo,"number":num,"topic":card["topic"],"opened":card["opened"],"state":card["state"],"title":name,"events":events,"evidence":[heading,opened],"detail":detail}));
    }
    let mut edges = vec![];
    for link in a(&cross)? {
        let mut hits = vec![];
        for reference in a(&link["mentions"])? {
            let path = s(&reference[0])?;
            if let Some(ev) = docs
                .get(path)
                .context("cross repo release")?
                .evidence(path, n(&reference[1])?)
            {
                hits.push(ev)
            }
        }
        if hits.is_empty() || link["kind"] == "unknown" {
            held.push(json!([
                link["repo"],
                link["target"],
                link["number"],
                "cross"
            ]));
            continue;
        }
        let path = s(&link["paths"][0])?;
        let src = docs.get(path).context("cross repo ticket")?;
        let Some((index, title)) = src
            .lines
            .iter()
            .enumerate()
            .find(|(_, l)| l.starts_with("# "))
        else {
            held.push(json!([path, "title"]));
            continue;
        };
        let Some(ev) = src.evidence(path, index + 1) else {
            held.push(json!([path, "target"]));
            continue;
        };
        hits.push(ev);
        edges.push(json!({"repo":link["repo"],"date":link["date"],"tag":link["tag"],"target":link["target"],"kind":link["kind"],"title":title,"number":link["number"],"evidence":hits}));
    }
    println!(
        "tickets={} cross={} held={} indexed_files={}",
        records.len(),
        edges.len(),
        held.len(),
        docs.len()
    );
    let mut dest = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(out)?;
    dest.write_all(&serde_json::to_vec(
        &json!({"issues":records,"cross":edges,"held":held}),
    )?)?;
    Ok(())
}
