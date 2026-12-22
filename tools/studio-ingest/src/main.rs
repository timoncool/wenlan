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
include!("../../../crates/wenlan-core/src/project_batch/session.rs");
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
