use super::{ensure, fs, hash, json, safe, save, Context, Path, Result};
use reqwest::Client;
use serde_json::Value;
const API: &str = "http://127.0.0.1:7878/api";

async fn call(c: &Client, path: &str, body: Option<Value>) -> Result<Value> {
    let url = format!("{API}/{path}");
    let req = match body {
        Some(v) => c.post(url).json(&v),
        None => c.get(url),
    };
    let response = req
        .header("x-agent-name", "wenlan-local-wiki")
        .send()
        .await?;
    let status = response.status();
    let data = response.text().await?;
    ensure!(
        status.is_success(),
        "{path} {status}: {}",
        data.chars().take(600).collect::<String>()
    );
    Ok(serde_json::from_str(&data)?)
}
fn clean_path(p: &Path) -> String {
    p.display()
        .to_string()
        .trim_start_matches(r"\\?\")
        .to_owned()
}
fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().with_context(|| format!("missing {k}"))
}
fn normalized(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn supported_body(data: &Value, claim: &Value) -> Result<String> {
    let mut body = Vec::new();
    let sources = claim["sources"].as_array().context("no sources")?;
    for fact in data["claims"].as_array().context("no evidence")? {
        let mut q = normalized(field(fact, "quote")?);
        // Front matter is not indexed. A release timestamp also occurs in the body.
        if let Some(ts) = q.strip_prefix("published_at: ") {
            let date = ts.trim_matches('"');
            ensure!(
                date.len() >= 10 && t_has_date(field(fact, "text")?, date),
                "unsupported timestamp"
            );
            q = format!("Опубликовано: {date}");
        }
        let t = field(fact, "text")?;
        ensure!(
            safe(t) && safe(&q) && !t.contains('\n') && q.chars().count() >= 6,
            "invalid claim"
        );
        let t = t
            .replace('[', "［")
            .replace(']', "］")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let hits: Vec<_> = sources
            .iter()
            .filter(|s| {
                s["text"]
                    .as_str()
                    .is_some_and(|v| normalized(v).contains(&q))
            })
            .collect();
        ensure!(
            hits.len() == 1,
            "evidence missing or ambiguous in Steep; no partial publish"
        );
        let n = hits[0]["n"].as_u64().context("bad source number")?;
        let text = t.trim_end_matches('.');
        // Present the verbatim terminology next to a translation for cross-language review.
        let foreign = q.chars().any(|ch| ch.is_ascii_alphabetic())
            && !q.chars().any(|ch| ('А'..='я').contains(&ch));
        if foreign && !text.contains(&q) {
            let source = field(hits[0], "text")?;
            let line = source
                .lines()
                .find(|l| normalized(l).contains(&q) && l.chars().count() <= 480)
                .map(str::trim)
                .unwrap_or(&q);
            ensure!(safe(line), "unsafe evidence");
            let quote = line
                .replace('[', "［")
                .replace(']', "］")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('`', "ˋ");
            body.push(format!("{text}.\n\n> «{quote}» [{n}]"));
        } else {
            body.push(format!("{text} [{n}]"));
        }
    }
    ensure!(!body.is_empty(), "no claims");
    Ok(body.join(".\n\n") + ".")
}
fn t_has_date(text: &str, ts: &str) -> bool {
    ts.get(..10).is_some_and(|date| text.contains(date))
}
pub(super) async fn publish(
    c: &Client,
    root: &Path,
    out: &Path,
    project: &str,
    files: &[std::path::PathBuf],
    title: &str,
    profile: &str,
    preset: &str,
    chars: usize,
) -> Result<()> {
    let title = title.trim();
    ensure!(
        !title.is_empty() && safe(title) && !title.contains(['\n', '[', ']', '<', '>']),
        "unsafe topic"
    );
    let health = call(c, "health", None).await?;
    let base = Path::new(field(&health, "data_root")?).canonicalize()?;
    ensure!(
        base.file_name().is_some_and(|f| f == "studios-giga")
            && base
                .parent()
                .context("root")?
                .join("studios")
                .canonicalize()?
                == root,
        "wrong active corpus"
    );
    let mut ids = vec![];
    let mut inputs = vec![];
    let mut all = vec![];
    let mut snapshots = vec![];
    for rel in files {
        let p = root.join(rel).canonicalize()?;
        ensure!(p.starts_with(root), "outside corpus");
        let name = p
            .strip_prefix(root)?
            .display()
            .to_string()
            .replace('\\', "/");
        let id = hash(&format!("{project}:{name}"));
        let data: Value = serde_json::from_str(&fs::read_to_string(
            out.join(format!("{}.json", &id[..20])),
        )?)?;
        let src = fs::read_to_string(&p)?.replace("\r\n", "\n");
        let key = hash(&format!("v2:{profile}:{chars}:{preset}:{src}"));
        ensure!(
            data["input_hash"] == key
                && data["page_hash"]
                    == hash(&fs::read_to_string(out.join(format!("{}.md", &id[..20])))?),
            "modified material"
        );
        let item = format!("obsidian-studios::{}", clean_path(&p));
        ensure!(!ids.contains(&item), "duplicate input");
        ids.push(item);
        inputs.push(hash(&data.to_string()));
        all.push(data);
        snapshots.push((p, src));
    }
    ensure!(
        (1..=12).contains(&ids.len()),
        "Steep requires 1–12 inputs per topic"
    );
    let receipt = out.join(format!("{}.published.json", hash(title)));
    let fingerprint = hash(&json!([ids, inputs, title]).to_string());
    if receipt.exists() {
        let prev: Value = serde_json::from_str(&fs::read_to_string(&receipt)?)?;
        let page = call(c, &format!("pages/{}", field(&prev, "page_id")?), None).await?;
        ensure!(
            prev["version"] == page["page"]["version"]
                && page["page"]["title"] == title
                && page["page"]["user_edited"] == false
                && page["page"]["status"] == "active"
                && prev["body_sha"] == hash(field(&page["body"], "human")?),
            "edited or stale page protected"
        );
        ensure!(
            prev["fingerprint"] == fingerprint,
            "source changed; requires revision"
        );
        println!("Steep unchanged {title}");
        return Ok(());
    }
    let start = std::time::Instant::now();
    // Recover a successful commit even if the client died before saving its receipt.
    let found = call(c, "pages/search", Some(json!({"query":title}))).await?;
    if let Some(hit) = found["pages"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["title"] == title))
    {
        let id = field(hit, "id")?;
        let page = call(c, &format!("pages/{id}"), None).await?;
        let p = &page["page"];
        let body = field(&page["body"], "human")?;
        ensure!(
            p["title"] == title
                && p["creation_kind"] == "distilled"
                && p["user_edited"] == false
                && p["status"] == "active"
                && p["version"] == 1,
            "existing page protected"
        );
        let sources = p["source_memory_ids"]
            .as_array()
            .context("missing provenance")?;
        ensure!(sources.len() == ids.len(), "provenance mismatch");
        let mut parts = vec![];
        for ((item, data), (_, src)) in ids.iter().zip(all.iter()).zip(snapshots.iter()) {
            let n = sources
                .iter()
                .position(|v| v == &format!("{item}::0"))
                .context("source mismatch")?
                + 1;
            let section = supported_body(data, &json!({"sources":[{"text":src,"n":n}]}))?;
            if ids.len() > 1 {
                let label = src
                    .lines()
                    .find_map(|l| l.strip_prefix("# "))
                    .context("missing source label")?;
                parts.push(format!("## {label}\n\n{section}"));
            } else {
                parts.push(section)
            }
        }
        ensure!(
            body.trim() == parts.join("\n\n").trim(),
            "existing content protected"
        );
        save(
            &receipt,
            &serde_json::to_string_pretty(
                &json!({"page_id":id,"version":p["version"],"body_sha":hash(body),"fingerprint":fingerprint,"sources":ids,"recovered":true}),
            )?,
        )?;
        println!("Steep recovered {id}");
        return Ok(());
    }
    let claim = call(
        c,
        "steep/new/claim",
        Some(json!({"item_ids":ids,"topic":title})),
    )
    .await?;
    let token = field(&claim, "token")?;
    eprintln!("claim {} ms", start.elapsed().as_millis());
    let done = async {
        ensure!(claim["existing_page"].is_null(), "existing topic protected");
        ensure!(
            claim["skipped"].as_array().is_none_or(|a| a.is_empty()),
            "incomplete claim"
        );
        let mut parts = vec![];
        for ((data, item), (p, src)) in all.iter().zip(ids.iter()).zip(snapshots.iter()) {
            ensure!(
                fs::read_to_string(p)?.replace("\r\n", "\n") == *src,
                "source changed during claim"
            );
            let prefix = format!("{item}::");
            let matching: Vec<_> = claim["sources"]
                .as_array()
                .context("no sources")?
                .iter()
                .filter(|s| {
                    s["memory_id"]
                        .as_str()
                        .is_some_and(|id| id.starts_with(&prefix))
                })
                .collect();
            let section = supported_body(data, &json!({"sources":matching}))?;
            if ids.len() > 1 {
                let label = src
                    .lines()
                    .find_map(|l| l.strip_prefix("# "))
                    .context("missing source label")?;
                ensure!(
                    safe(label) && !label.contains(['[', ']', '<', '>']),
                    "unsafe heading"
                );
                parts.push(format!("## {label}\n\n{section}"));
            } else {
                parts.push(section)
            }
        }
        let result = call(
            c,
            "steep/new/commit",
            Some(
                json!({"action":"write","token":token,"title":title,"content":parts.join("\n\n")}),
            ),
        )
        .await?;
        Ok::<_, anyhow::Error>(result)
    }
    .await;
    if done.is_err() {
        let _ = call(
            c,
            "steep/new/commit",
            Some(json!({"action":"release","token":token})),
        )
        .await;
    }
    let result = done?;
    ensure!(
        result["outcome"] == "created",
        "unexpected outcome {}",
        result["outcome"]
    );
    let id = field(&result, "page_id")?;
    let page = call(c, &format!("pages/{id}"), None).await?;
    let body = field(&page["body"], "human")?;
    ensure!(
        page["page"]["version"].is_number()
            && page["page"]["title"] == title
            && !body.trim().is_empty()
            && page["page"]["status"] == "active",
        "page readback failed {id}"
    );
    let state = json!({"page_id":id,"version":page["page"]["version"],"body_sha":hash(body),"fingerprint":fingerprint,"sources":ids,"result":result});
    save(&receipt, &serde_json::to_string_pretty(&state)?)?;
    println!(
        "Steep created {id} {} ms: {}",
        start.elapsed().as_millis(),
        result["citations"]
    );
    Ok(())
}
