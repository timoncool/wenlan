use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, BufWriter, Write},
    path::Path,
    sync::LazyLock,
    time::Instant,
};
fn st(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
fn hash(v: &str) -> String {
    format!("{:x}", Sha256::digest(v.as_bytes()))
}
static HIDE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)-----BEGIN [^\n]*PRIVATE KEY-----.*?-----END [^\n]*PRIVATE KEY-----|<(?:system-reminder|environment_context|permissions instructions|developer_instructions|ide_opened_file|ide_selection|INSTRUCTIONS|local-command-stdout)>.*?</(?:system-reminder|environment_context|permissions instructions|developer_instructions|ide_opened_file|ide_selection|INSTRUCTIONS|local-command-stdout)>"#).unwrap()
});
static MASK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:\b(?:sk[-_]|oc_sk_|github_pat_|gh[pousr]_|xox[baprs]-|AIza)[\w-]{12,}|\b\d{7,12}:[\w-]{32,}|(?:bearer\s+|[\w.-]*(?:password|passwd|api[_-]?key|access[_-]?token|secret|auth_token|private_key|cookie|authorization)\s*["']?\s*[:=]\s*["']?)[^\s\n,]{5,}|[a-z0-9_+/=-]{160,})"#).unwrap()
});
fn clean(t: &str) -> String {
    let v = HIDE.replace_all(t, "");
    MASK.replace_all(&v, "[redacted]")
        .replace('\0', "")
        .trim()
        .to_owned()
}
fn parts(x: &V) -> Vec<&str> {
    if let Some(t) = x.as_str() {
        return vec![t];
    }
    x.as_array()
        .into_iter()
        .flatten()
        .filter(|a| {
            matches!(
                st(&a["type"]),
                "text" | "Text" | "input_text" | "output_text"
            )
        })
        .filter_map(|a| a["text"].as_str())
        .collect()
}
#[derive(Default)]
struct Session {
    items: Vec<V>,
    alt: Vec<V>,
    db: Vec<V>,
    seen: HashSet<String>,
    bad: usize,
    ignored: usize,
}
fn msg(role: &str, t: &str, id: &V, time: &V, parent: &V, via: &str) -> V {
    json!({"role":role,"text":t,"id":id,"time":time,"parent":parent,"via":via})
}
impl Session {
    fn parse(&mut self, k: &str, x: &V) {
        let ty = st(&x["type"]);
        let time = &x["timestamp"];
        if k == "posts" {
            if x["id"].is_null() || !x["text"].is_string() {
                self.bad += 1;
                return;
            }
            self.items.push(json!({"role":"post","id":x["id"],"text":x["text"],"time":x["date"],"author":x["author"],"url":x["url"],"edited":x["edited"],"parent":x["reply_to"],"via":"posts"}));
            return;
        }
        if k == "claude" {
            if !matches!(ty, "user" | "assistant")
                || x["isMeta"] == true
                || x["isCompactSummary"] == true
            {
                return;
            }
            if let Some(u) = x["uuid"].as_str() {
                if !self.seen.insert(u.to_owned()) {
                    return;
                }
            }
            for t in parts(&x["message"]["content"]) {
                if [
                    "<task-notification>",
                    "<local-command",
                    "<command-name>",
                    "<system-reminder>",
                    "<subagent_notification>",
                ]
                .iter()
                .any(|a| t.starts_with(a))
                {
                    self.ignored += 1;
                    continue;
                }
                self.items
                    .push(msg(ty, t, &x["uuid"], time, &x["parentUuid"], "claude"))
            }
            return;
        }
        let y = &x["payload"];
        let kind = st(&y["type"]);
        match (ty, kind) {
            ("event_msg", "item_completed") => {
                let a = &y["item"];
                let role = match st(&a["type"]) {
                    "UserMessage" => "user",
                    "AgentMessage" => "assistant",
                    _ => return,
                };
                self.items.push(msg(
                    role,
                    &parts(&a["content"]).join("\n"),
                    &a["id"],
                    time,
                    &y["turn_id"],
                    "completed",
                ))
            }
            ("event_msg", "user_message" | "agent_message") => self.items.push(msg(
                if kind == "user_message" {
                    "user"
                } else {
                    "assistant"
                },
                st(&y["message"]),
                &y["id"],
                time,
                &y["turn_id"],
                "legacy",
            )),
            ("response_item", "message") if matches!(st(&y["role"]), "user" | "assistant") => {
                self.alt.push(msg(
                    st(&y["role"]),
                    &parts(&y["content"]).join("\n"),
                    &y["id"],
                    time,
                    &V::Null,
                    "response",
                ))
            }
            _ => (),
        }
    }
    fn finish(&mut self, k: &str) -> usize {
        let mut unmatched = 0;
        if k == "codex" {
            let mut ids = HashSet::new();
            let mut counts = HashMap::new();
            for v in &self.items {
                if let Some(id) = v["id"].as_str() {
                    ids.insert(id.to_string());
                }
                *counts
                    .entry((st(&v["role"]).to_string(), st(&v["text"]).trim().to_owned()))
                    .or_insert(0usize) += 1;
            }
            for v in self.db.drain(..) {
                let c = counts
                    .entry((st(&v["role"]).to_string(), st(&v["text"]).trim().to_owned()))
                    .or_default();
                if *c > 0 {
                    *c -= 1;
                    continue;
                }
                if !v["id"].is_null() && ids.contains(st(&v["id"])) {
                    unmatched += 1;
                    continue;
                }
                self.items.push(v)
            }
            if self.items.is_empty() {
                self.items = std::mem::take(&mut self.alt)
            } else {
                let mut known = HashSet::new();
                for v in &self.items {
                    known.insert((st(&v["role"]), st(&v["text"]).trim()));
                }
                unmatched += self
                    .alt
                    .iter()
                    .filter(|v| !known.contains(&(st(&v["role"]), st(&v["text"]).trim())))
                    .count();
            }
        }
        self.items.retain_mut(|v| {
            let mut t = st(&v["text"]);
            if k == "codex" && v["role"] == "user" {
                if let Some((_, z)) = t.rsplit_once("## My request:") {
                    t = z
                } else if [
                    "# AGENTS.md instructions",
                    "<environment_context>",
                    "<permissions instructions>",
                    "<app-context>",
                ]
                .iter()
                .any(|a| t.starts_with(a))
                {
                    return false;
                }
            }
            let s = clean(t);
            if s.is_empty() {
                return false;
            }
            v["text"] = V::String(s);
            true
        });
        unmatched
    }
}
fn run(src: &V, out: &Path, db: &str) -> Result<V> {
    let k = st(&src["kind"]);
    ensure!(matches!(k, "claude" | "codex" | "posts"), "unknown source");
    let id = st(&src["id"]);
    let p = st(&src["path"]);
    let key = hash(&format!("{k}:{id}:{p}"));
    let mut sess = Session::default();
    let mut bytes = 0;
    let mut repaired = 0usize;
    let mut pending = Vec::<u8>::new();
    if !p.is_empty() {
        for l in BufReader::with_capacity(262144, File::open(p)?).split(b'\n') {
            let line = l?;
            bytes += line.len() + 1;
            if line.is_empty() {
                continue;
            }
            if !pending.is_empty() {
                if line.starts_with(b"{") || pending.len() > 16777216 {
                    sess.bad += 1;
                    pending.clear()
                } else {
                    pending.extend_from_slice(b"\\n");
                    pending.extend_from_slice(&line);
                    if let Ok(v) = serde_json::from_slice::<V>(&pending) {
                        sess.parse(k, &v);
                        repaired += 1;
                        pending.clear()
                    }
                    continue;
                }
            }
            match serde_json::from_slice(&line) {
                Ok(v) => sess.parse(k, &v),
                Err(_) => {
                    let s = String::from_utf8_lossy(&line);
                    if k == "claude" && s.contains("\"tool_result\"") && s.starts_with('{') {
                        let rx = Regex::new(
                            r"\\u[dD][89abAB][a-fA-F0-9]{2}\\u[dD][c-fC-F][a-fA-F0-9]{2}|\\u[dD][8-9a-fA-F][a-fA-F0-9]{2}",
                        )?;
                        let t = rx.replace_all(&s, |c: &regex::Captures| {
                            if c[0].len() == 12 {
                                c[0].to_string()
                            } else {
                                "�".to_string()
                            }
                        });
                        if let Ok(v) = serde_json::from_str::<V>(&t) {
                            sess.parse(k, &v);
                            repaired += 1
                        } else {
                            pending = line
                        }
                    } else {
                        sess.bad += 1
                    }
                }
            }
        }
        if !pending.is_empty() {
            sess.bad += 1
        }
    }
    if k == "codex" && !db.is_empty() {
        let con = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut stmt=con.prepare("select item_type,item_json,created_at_ms,turn_id from thread_items where thread_id=?1 and item_type in ('userMessage','agentMessage') order by rollout_ordinal")?;
        let mut rows = stmt.query([id])?;
        while let Some(r) = rows.next()? {
            let a: V = serde_json::from_str(&r.get::<_, String>(1)?)?;
            let user = r.get::<_, String>(0)? == "userMessage";
            let t = if user {
                parts(&a["content"]).join("\n")
            } else {
                st(&a["text"]).to_owned()
            };
            sess.db.push(msg(
                if user { "user" } else { "assistant" },
                &t,
                &a["id"],
                &json!(r.get::<_, Option<i64>>(2)?),
                &json!(r.get::<_, Option<String>>(3)?),
                "sqlite",
            ));
        }
    }
    let review = sess.finish(k);
    let n = sess.items.len();
    let mut summary = json!({"key":key,"kind":k,"id":id,"expected":src["expected"],"messages":n,"bytes":bytes,"invalid":sess.bad,"review":review,"skipped":sess.ignored,"sqlite":sess.items.iter().filter(|v|v["via"]=="sqlite").count()});
    summary["repaired"] = json!(repaired);
    if n > 0 && std::env::var_os("INGEST_SCAN_ONLY").is_none() {
        let mut dest = BufWriter::new(File::create(
            out.join("records").join(format!("{key}.jsonl")),
        )?);
        let mut body = String::new();
        let mut seq = 0;
        let header = format!(
            "# {k} | {} | {id}\n",
            src["topics"]
                .as_array()
                .into_iter()
                .flatten()
                .map(st)
                .collect::<Vec<_>>()
                .join(", ")
        );
        let save = |num: usize, text: &str| {
            fs::write(
                out.join("documents").join(format!("{k}-{key}-{num:04}.md")),
                format!("{header}{text}"),
            )
        };
        for v in sess.items {
            serde_json::to_writer(&mut dest, &v)?;
            dest.write_all(b"\n")?;
            let meta = if k == "posts" {
                format!(
                    "{} {} {}",
                    v["id"],
                    clean(st(&v["author"])),
                    clean(st(&v["url"]))
                )
            } else {
                String::new()
            };
            let text = format!(
                "\n## {} {} {meta}\n{}\n",
                st(&v["role"]),
                v["time"],
                st(&v["text"])
            );
            if !body.is_empty() && body.len() + text.len() > 48000 {
                save(seq, &body)?;
                seq += 1;
                body.clear()
            }
            body.push_str(&text)
        }
        dest.flush()?;
        save(seq, &body)?;
        summary["pages"] = json!(seq + 1);
    }
    Ok(summary)
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    ensure!(
        args.len() == 3,
        "studio-ingest manifest.json new_output_dir"
    );
    let start = Instant::now();
    let config: V = serde_json::from_slice(&fs::read(&args[1])?)?;
    let out = Path::new(&args[2]);
    fs::create_dir(out)?;
    fs::create_dir(out.join("documents"))?;
    fs::create_dir(out.join("records"))?;
    let src = config["sources"].as_array().context("sources")?;
    let mut keys = HashSet::new();
    for x in src {
        ensure!(
            keys.insert((st(&x["kind"]), st(&x["id"]), st(&x["path"]))),
            "duplicate source"
        )
    }
    let reports: Vec<_> = src
        .par_iter()
        .map(|s| {
            run(s, out, st(&config["db"]))
                .unwrap_or_else(|e| json!({"error":e.to_string(),"id":s["id"],"kind":s["kind"]}))
        })
        .collect();
    let sum = |key: &str| reports.iter().filter_map(|r| r[key].as_u64()).sum::<u64>();
    fs::write(out.join("audit.json"), serde_json::to_vec(&reports)?)?;
    let errors = reports.iter().filter(|r| r.get("error").is_some()).count();
    println!(
        "sources={} errors={} messages={} invalid={} review={} bytes={} threads={} seconds={:.3}",
        src.len(),
        errors,
        sum("messages"),
        sum("invalid"),
        sum("review"),
        sum("bytes"),
        rayon::current_num_threads(),
        start.elapsed().as_secs_f64()
    );
    ensure!(errors == 0 && sum("invalid") == 0, "see audit.json");
    Ok(())
}
#[test]
fn smoke() {
    for (k, s) in [
        (
            "claude",
            json!({"type":"user","message":{"content":[{"type":"tool_result","content":"noise"},{"type":"text","text":"знание"}]}}),
        ),
        ("posts", json!({"id":42,"text":"знание","author":"test"})),
        (
            "codex",
            json!({"type":"event_msg","payload":{"type":"item_completed","item":{"id":"u","type":"UserMessage","content":[{"type":"text","text":"знание"}]}}}),
        ),
    ] {
        let mut a = Session::default();
        a.parse(k, &s);
        if k == "codex" {
            a.db = a.items.clone();
            a.alt = a.items.clone()
        }
        a.finish(k);
        assert_eq!(a.items.len(), 1);
        assert_eq!(a.items[0]["text"], "знание");
    }
    assert!(!clean("api_key=123456789").contains("123456789"));
}
