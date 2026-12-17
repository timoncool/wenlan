use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    io::{BufRead, BufReader, BufWriter, Write},
    path::PathBuf,
};
fn sha(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn string(v: &Value) -> Result<&str> {
    v.as_str().context("missing string")
}
fn arr(v: &Value) -> Result<&Vec<Value>> {
    v.as_array().context("missing list")
}
fn num(v: &Value) -> Result<usize> {
    Ok(v.as_u64().context("missing integer")? as usize)
}
fn projects() -> Vec<(&'static str, Regex)> {
    [
        ("Speech", r"speech(?:[ _-]?studio)?"),
        ("Dub", r"dub(?:[ _-]?studio)?"),
        ("Art", r"art[ _-]?studio"),
        ("Studio Hub", r"studio[ _-]?hub"),
        ("ACE-Step", r"ace[ _-]?step"),
        ("YuE2", r"yue[ _-]?2"),
        ("VideoSOS", r"video[ _-]?sos"),
        ("Bulka", r"bulka"),
        ("Pixoo", r"pixoo"),
        ("MiniMax", r"minimax"),
        ("audio.cpp", r"audio\.cpp"),
        ("Dungeon", r"dungeon"),
        ("drama-rs", r"drama-rs"),
    ]
    .into_iter()
    .map(|(name, re)| (name, Regex::new(&format!(r"(?i)\b{re}\b")).unwrap()))
    .collect()
}
fn route<'a>(
    rules: &[(&'a str, Regex)],
    kind: &str,
    studio: &'a str,
    claim: &str,
    evidence: &str,
) -> (String, Vec<&'a str>) {
    let mentioned = rules
        .iter()
        .filter(|(_, r)| r.is_match(claim) && r.is_match(evidence))
        .map(|(n, _)| *n)
        .collect::<Vec<_>>();
    let group = if matches!(kind, "dialogs" | "agents" | "codex" | "drafts")
        || matches!(studio, "Studios" | "Общее" | "ACE")
    {
        match mentioned.as_slice() {
            [p] => *p,
            [] => "Без привязки",
            _ => "Между студиями",
        }
    } else {
        studio
    };
    (group.to_owned(), mentioned)
}
fn repo_project(repo: &str) -> &str {
    match repo.to_ascii_lowercase().as_str() {
        "speech-studio" => "Speech",
        "dub-studio" => "Dub",
        "art-studio" => "Art",
        "studio-hub" | "studio-hub-client" => "Studio Hub",
        "ace-step-studio" | "ace-step-cpp-studio" => "ACE-Step",
        "yue2-studio" | "yue2-5" => "YuE2",
        "videosos" => "VideoSOS",
        "bulka" => "Bulka",
        "pixoo-studio" => "Pixoo",
        "minimax-music3-studio" => "MiniMax",
        "dungeon-ultimate" => "Dungeon",
        _ => repo,
    }
}
fn origin(path: &str) -> (Option<&str>, bool) {
    let external = [
        "/raw/",
        "/competitors/",
        "/vendor/",
        "/third_party/",
        "/node_modules/",
        "/_refs/",
    ]
    .iter()
    .any(|marker| path.contains(marker));
    let repo = path
        .split_once("/music-studios/")
        .and_then(|(_, part)| part.split('/').next())
        .filter(|name| !name.starts_with('_') && !name.starts_with('.'));
    (repo.map(repo_project), external)
}
fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let base = args.next().context("home")?;
    let out = args.next().context("destination")?;
    let dir = base.join("wiki-stage/digest-v4");
    let root = base.join("studios").canonicalize()?;
    let metadata: Value =
        serde_json::from_slice(&fs::read(base.join("expanded/metadata/local-files.json"))?)?;
    let mut origins = HashMap::new();
    for item in arr(&metadata)? {
        if let Some(files) = item["files"].as_array() {
            for path in files {
                let key = format!("knowledge-v3/{}", string(path)?.replace('\\', "/"));
                let current = string(&item["path"])?.to_lowercase().replace('\\', "/");
                if let Some(old) = origins.insert(key.clone(), current.clone()) {
                    if old != current {
                        origins.insert(key, String::new());
                    }
                }
            }
        }
    }
    let inv: Value =
        serde_json::from_slice(&fs::read(base.join("wiki-stage/corpus-v2/inventory.json"))?)?;
    let raw = fs::read(dir.join("digest-jobs.json"))?;
    let jobs: Value = serde_json::from_slice(&raw)?;
    let mut refs = HashMap::new();
    let mut summary = None;
    for line in BufReader::new(fs::File::open(dir.join("sources-v2.jsonl"))?).lines() {
        let row: Value = serde_json::from_str(&line?)?;
        ensure!(summary.is_none(), "trailing data");
        if row.is_object() {
            summary = Some(row);
            continue;
        }
        let i = num(&row[0])?;
        ensure!(inv["docs"][i]["sha"] == row[2], "wrong document");
        let prefix = string(&row[1])?;
        for part in arr(&row[3])? {
            let mut ids = vec![];
            if !part[3].is_null() {
                for n in arr(&part[3])? {
                    ids.push(format!("{prefix}{}", num(n)?));
                }
            }
            ensure!(
                refs.insert(
                    string(&part[2])?.to_string(),
                    (i, num(&part[0])?, num(&part[1])?, ids)
                )
                .is_none(),
                "duplicate span"
            );
        }
    }
    let s = summary.context("truncated bridge")?;
    ensure!(
        s["jobs_sha"] == sha(&raw) && num(&s["clips"])? == refs.len(),
        "bridge mismatch"
    );
    let rules = projects();
    let stamp = Regex::new(r"^## (\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z?)\b")?;
    let ticket = Regex::new(r"(?i)([\w.-]+) #(\d+)\b")?;
    let mut ledger = BTreeMap::new();
    let mut totals = BTreeMap::<String, usize>::new();
    let mut completed = 0;
    let mut held = 0;
    let mut unresolved = 0;
    let mut docs = HashMap::new();
    for row in arr(&jobs)? {
        let job = &row[1];
        let key = string(&job["key"])?;
        let filename = format!("{key}.json");
        let receipt = dir.join("briefs").join(&filename);
        if !receipt.exists() {
            continue;
        }
        let original: Value = serde_json::from_slice(&fs::read(receipt)?)?;
        ensure!(
            original["key"] == key
                && original["sha"] == sha(&serde_json::to_vec(&original["result"])?),
            "receipt mismatch"
        );
        let report: Value = serde_json::from_slice(&fs::read(dir.join("checked").join(filename))?)?;
        ensure!(report["key"] == key, "bad report");
        completed += 1;
        held += arr(&report["held"])?.len();
        for f in arr(&report["linked"])? {
            let mut ids = BTreeSet::new();
            let mut excerpts = vec![];
            let mut missing = false;
            let mut indices = vec![];
            let mut dated = BTreeSet::new();
            let mut heading = "";
            let mut origin_header = String::new();
            for span in arr(&f["spans"])? {
                let (i, l, h, links) = refs.get(string(&span[2])?).context("unknown span")?;
                let index = arr(&job["clips"])?
                    .iter()
                    .position(|c| c["sha"] == span[2] && c["context"] == span[3])
                    .context("foreign span")?;
                indices.push(index + 1);
                let doc = &inv["docs"][*i];
                heading = string(&doc["heading"])?;
                if let Some(c) = stamp.captures(string(&span[3])?) {
                    dated.insert(c[1].to_string());
                }
                ensure!(
                    doc["path"] == f["source"]
                        && doc["sha"] == f["source_sha"]
                        && *l == num(&span[0])?
                        && *h == num(&span[1])?,
                    "citation mismatch"
                );
                if links.is_empty() {
                    missing = true;
                }
                ids.extend(links);
                if !docs.contains_key(i) {
                    let path = root.join(string(&doc["path"])?).canonicalize()?;
                    ensure!(path.starts_with(&root), "invalid path");
                    let content = fs::read_to_string(path)?;
                    ensure!(sha(content.as_bytes()) == doc["sha"], "stale source");
                    docs.insert(*i, content);
                }
                if matches!(
                    string(&f["source"])?.split('/').next(),
                    Some("work" | "extra")
                ) && origin_header.is_empty()
                {
                    for line in docs[i].lines().take(2) {
                        let candidate = line
                            .split_once(" | ")
                            .map_or(line, |(_, p)| p)
                            .trim()
                            .to_lowercase()
                            .replace('\\', "/");
                        if candidate.starts_with("d:/projects/temp/music-studios/")
                            && !candidate.contains("/../")
                        {
                            origin_header = candidate;
                            break;
                        }
                    }
                }
                let quote = docs[i].get(*l..*h).context("invalid quote")?;
                ensure!(sha(quote.as_bytes()) == span[2], "quote mismatch");
                excerpts.push(quote.to_owned());
            }
            ensure!(
                arr(&original["result"]["items"])?
                    .iter()
                    .any(|item| item[1] == f["text"]
                        && (item[0] == json!(indices) || json!([item[0]]) == json!(indices))),
                "claim mismatch"
            );
            if missing || ids.is_empty() {
                unresolved += 1;
                continue;
            }
            let (mut project, related) = route(
                &rules,
                string(&job["kind"])?,
                string(&job["studio"])?,
                string(&f["text"])?,
                &excerpts.join(" "),
            );
            let mut basis = if matches!(
                string(&job["kind"])?,
                "dialogs" | "agents" | "codex" | "drafts"
            ) {
                "explicit"
            } else {
                "document"
            };
            if project == "Без привязки" {
                basis = "unassigned";
                let candidates = rules
                    .iter()
                    .filter(|(_, re)| re.is_match(heading))
                    .map(|x| x.0)
                    .collect::<Vec<_>>();
                if let [unique] = candidates.as_slice() {
                    if *unique == string(&job["studio"])? && !heading.contains(',') {
                        project = unique.to_string();
                        basis = "single-project header";
                    }
                }
            }
            let issue = if matches!(string(&job["kind"])?, "issues" | "pull-requests") {
                ticket.captures(heading).map(|c| c[0].to_owned())
            } else {
                None
            };
            let release = if job["kind"] == "releases" {
                heading.strip_prefix("# Релиз · ").and_then(|s| {
                    let mut fields = s.split(" • ");
                    Some((fields.next()?, fields.next()?, fields.next()?))
                })
            } else {
                None
            };
            let repo = issue
                .as_deref()
                .and_then(|s| s.split_once(" #").map(|p| p.0))
                .or_else(|| release.map(|p| p.0));
            if let Some(name) = repo {
                project = repo_project(name).to_owned();
                basis = "repository";
            }
            let original = origins
                .get(string(&f["source"])?)
                .map(String::as_str)
                .unwrap_or(&origin_header);
            let (tree, third_party) = origin(original);
            if repo.is_none()
                && let Some(owner) = tree
            {
                project = owner.to_owned();
                basis = "repository path";
            }
            let mut claim = f.clone();
            let mut kind = string(&job["kind"])?;
            if third_party || kind == "references" {
                kind = "references";
                claim["role"] = json!(
                    "Сторонняя разработка или материал исследования. Никогда не свидетельствует об интеграции в студию."
                );
                project = "Внешние исследования".to_string();
                basis = "external";
            } else if original.contains("/.claude/worktrees/") && kind == "changelogs" {
                kind = "drafts";
                claim["role"] = json!("Рабочая ветка, не подтверждает выпуск.");
            } else if original.contains("/superpowers/")
                && matches!(kind, "manuals" | "code" | "data" | "changelogs")
            {
                kind = "research";
                claim["role"] =
                    json!("Рабочий материал исследования, не доказательство внедрения.");
            } else if matches!(kind, "issue-topics" | "issue-history") {
                kind = "superseded_summary";
            }
            *totals.entry(project.clone()).or_default() += 1;
            let id = sha(&serde_json::to_vec(&json!([
                f["text"],
                f["spans"],
                f["source_sha"]
            ]))?);
            ledger.insert(id.clone(),json!({"id":id,"project":project,"basis":basis,"mentions":related,"observed_at":dated,"ticket":issue,"repo":repo,"release":release,"kind":kind,"batch":key,"claim":claim,"quotes":excerpts,"source_memory_ids":ids,"status":"pending_review"}));
        }
    }
    let stats = json!({"completed":completed,"claims":ledger.len(),"held":held,"unresolved":unresolved,"sources":docs.len(),"projects":totals,"jobs_sha":s["jobs_sha"]});
    let mut writer = BufWriter::new(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(out)?,
    );
    for record in ledger.values() {
        writeln!(writer, "{record}")?;
    }
    writeln!(writer, "{stats}")?;
    writer.flush()?;
    println!("{stats}");
    Ok(())
}
#[test]
fn multi_project() {
    assert_eq!(
        origin("d:/music-studios/audio.cpp/tests/windows.cpp"),
        (Some("audio.cpp"), false)
    );
    assert_eq!(
        origin("d:/superpowers/example/raw/wiki/changelog.md"),
        (None, true)
    );
    assert_eq!(repo_project("game-dub"), "game-dub");
    assert_eq!(repo_project("dub-studio"), "Dub");
    let r = projects();
    assert_eq!(
        route(
            &r,
            "dialogs",
            "Studio Hub",
            "Speech Studio",
            "Speech Studio"
        )
        .0,
        "Speech"
    );
    assert_eq!(
        route(
            &r,
            "dialogs",
            "Studio Hub",
            "Speech and Dub",
            "Speech Studio and Dub Studio"
        )
        .0,
        "Между студиями"
    );
    assert_eq!(
        route(&r, "codex", "Dub", "нет названия", "Dub Studio").0,
        "Без привязки"
    );
    assert_eq!(route(&r, "code", "Art", "paint", "paint").0, "Art");
}
