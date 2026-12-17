//! Structured, source-bound issue history alongside the LLM digest.
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
fn sha(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))
}
fn s(v: &Value) -> Result<&str> {
    v.as_str().context("timeline string")
}
fn rows(v: &Value) -> Result<&Vec<Value>> {
    v.as_array().context("timeline array")
}
fn clean(t: &str) -> String {
    t.replace('[', "［")
        .replace(']', "］")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace(['\n', '\r'], " ")
        .replace('!', "！")
}
struct Sources<'a> {
    root: &'a Path,
    docs: BTreeMap<String, (String, Vec<String>)>,
}
impl Sources<'_> {
    // Show the release author's own description alongside a cross-project number.
    // Only use a complete, short heading from a hash-checked evidence line.
    fn release_headings(&mut self, ev: &Value, ids: &mut Vec<String>) -> Result<Vec<String>> {
        let mut seen = BTreeSet::new();
        let mut lines = vec![];
        for link in rows(ev)? {
            let path = s(&link["path"])?;
            if !path.starts_with("knowledge-v3/releases/") {
                continue;
            }
            let mark = self.marks(&json!([link]), ids)?;
            let row = &self.docs[path].1[link["line"].as_u64().context("line")? as usize - 1];
            let Some((name, _)) = row
                .trim()
                .strip_prefix("- **")
                .and_then(|r| r.split_once("**"))
            else {
                continue;
            };
            if !(12..=220).contains(&name.chars().count())
                || name.contains("://")
                || name.contains(['[', ']', '<', '>'])
                || !seen.insert(name.to_owned())
            {
                continue;
            }
            lines.push(format!("  - «{}» {mark}.", clean(name)));
        }
        Ok(lines)
    }
    fn marks(&mut self, ev: &Value, ids: &mut Vec<String>) -> Result<String> {
        let mut refs = BTreeSet::new();
        for link in rows(ev)? {
            let key = s(&link["path"])?;
            let path = self.root.join(key);
            if !self.docs.contains_key(key) {
                let file = path.canonicalize()?;
                ensure!(file.starts_with(self.root), "outside source");
                let raw = fs::read_to_string(file)?;
                self.docs.insert(
                    key.to_string(),
                    (sha(&raw), raw.lines().map(str::to_owned).collect()),
                );
            }
            let (hash, lines) = &self.docs[key];
            let i = link["line"]
                .as_u64()
                .and_then(|n| n.checked_sub(1))
                .context("line")? as usize;
            ensure!(
                link["source_sha"] == *hash
                    && link["line_sha"] == sha(lines.get(i).context("missing line")?),
                "stale timeline source"
            );
            let id = s(&link["memory"])?;
            let prefix = format!(
                "obsidian-studios::{}::",
                path.display()
                    .to_string()
                    .trim_start_matches(r"\\?\")
                    .replace('/', "\\")
            );
            ensure!(
                id.strip_prefix(&prefix)
                    .and_then(|n| n.parse::<usize>().ok())
                    .is_some(),
                "wrong memory"
            );
            let n = ids.iter().position(|x| x == id).unwrap_or_else(|| {
                ids.push(id.to_owned());
                ids.len() - 1
            });
            refs.insert(n + 1);
        }
        ensure!(!refs.is_empty(), "missing timeline reference");
        Ok(refs.into_iter().map(|n| format!("[{n}]")).collect())
    }
}
pub(super) fn build(root: &Path, file: &Path) -> Result<Vec<Value>> {
    let data: Value = serde_json::from_slice(&fs::read(file)?)?;
    let mut groups = BTreeMap::<String, Vec<&Value>>::new();
    let mut targets = BTreeMap::new();
    let mut sources = Sources {
        root,
        docs: BTreeMap::new(),
    };
    for item in rows(&data["issues"])? {
        let topic = match s(&item["topic"])? {
            "Антивирус и подпись" | "Установка и обновление" => {
                "Установка, обновления и подпись"
            }
            other => other,
        };
        let name = format!("Обращения · {}", clean(topic));
        let target = (s(&item["repo"])?, item["number"].as_u64().context("issue")?);
        ensure!(
            targets.insert(target, name.clone()).is_none(),
            "duplicate ticket"
        );
        groups.entry(name).or_default().push(item);
    }
    for item in rows(&data["cross"])? {
        let name = format!(
            "Ссылки из релизов других студий · {}",
            clean(s(&item["target"])?)
        );
        groups.entry(name).or_default().push(item);
    }
    let mut pages = vec![];
    for (title, mut group) in groups {
        let mut sections = vec![];
        let mut ids = vec![];
        let mut fingerprints = vec![];
        let mut related = BTreeSet::new();
        let mut previous = "";
        let key = |v: &Value| {
            if v["opened"].is_string() {
                "opened"
            } else {
                "date"
            }
        };
        group.sort_by(|a, b| {
            a["repo"]
                .as_str()
                .cmp(&b["repo"].as_str())
                .then_with(|| b[key(b)].as_str().cmp(&a[key(a)].as_str()))
                .then_with(|| a["number"].as_u64().cmp(&b["number"].as_u64()))
        });
        let issue = group[0]["opened"].is_string();
        if issue {
            let open = group.iter().filter(|v| v["state"] == "open").count();
            sections.push(format!("Обращений: {}. Открыто на дату выгрузки: {open}. Одна тема не означает одну причину. Ссылка в релизе сама по себе не подтверждает исправление.",group.len()));
        } else {
            sections.push("Связи по прямым упоминаниям. Номера относятся к указанному репозиторию, а не к проекту, выпустившему релиз.".to_owned())
        }
        for item in group {
            fingerprints.push(sha(&item.to_string()));
            let repo = s(&item["repo"])?;
            if repo != previous {
                sections.push(format!("## {}", clean(repo)));
                previous = repo;
            }
            let marks = sources.marks(&item["evidence"], &mut ids)?;
            let num = item["number"].as_u64().context("number")?;
            if !issue {
                let target = s(&item["target"])?;
                if let Some(t) = targets.get(&(target, num)) {
                    related.insert(t.clone());
                }
                let name = clean(s(&item["title"])?.trim_start_matches("# "));
                let mut entry = format!(
                    "- {} · {} → {name} {marks}.",
                    s(&item["date"])?,
                    clean(s(&item["tag"])?)
                );
                for heading in sources.release_headings(&item["evidence"], &mut ids)? {
                    entry.push('\n');
                    entry.push_str(&heading);
                }
                sections.push(entry);
                continue;
            }
            let state = match s(&item["state"])? {
                "open" => "открыто",
                "closed" => "закрыто",
                _ => anyhow::bail!("unknown state"),
            };
            let mut text = format!(
                "- {} · **{} #{num}** ({state}) — {} {marks}.",
                s(&item["opened"])?,
                clean(repo),
                clean(s(&item["title"])?)
            );
            if item["detail"].is_object() {
                let ev = &item["detail"];
                ensure!(
                    ev["path"] == item["evidence"][0]["path"],
                    "ticket detail belongs to another document"
                );
                let mark = sources.marks(&json!([ev]), &mut ids)?;
                let detail = &sources.docs[s(&ev["path"])?].1
                    [ev["line"].as_u64().context("detail line")? as usize - 1];
                if detail.trim().starts_with(s(&item["title"])?) {
                    let refs = if marks == mark {
                        marks.clone()
                    } else {
                        format!("{marks}{mark}")
                    };
                    text = format!(
                        "- {} · **{} #{num}** ({state}) — «{}» {refs}.",
                        s(&item["opened"])?,
                        clean(repo),
                        clean(detail.trim())
                    );
                } else {
                    text.push_str(&format!(
                        "\n  - Из обращения: «{}» {mark}.",
                        clean(detail.trim())
                    ));
                }
            }
            for event in rows(&item["events"])? {
                let marks = sources.marks(&event["evidence"], &mut ids)?;
                let message = match s(&event["kind"])? {
                    "reopened" => format!("{}: переоткрыто", s(&event["date"])?),
                    "mention" => format!(
                        "{}: упоминание {}#{} в релизе {}",
                        s(&event["date"])?,
                        if event["via"] == "pr" { "PR " } else { "" },
                        event["target"],
                        clean(s(&event["tag"])?)
                    ),
                    "fix_pr" => format!("PR #{} с явной ссылкой на исправление", s(&event["pr"])?),
                    "followup" => {
                        if let Some(t) =
                            targets.get(&(repo, event["other"].as_u64().context("ticket")?))
                        {
                            if t != &title {
                                related.insert(t.clone());
                            }
                        }
                        format!("Повторное обращение со ссылками на #{} и PR #{}; регрессия не установлена",event["other"],event["pr"])
                    }
                    _ => anyhow::bail!("unknown event"),
                };
                text.push_str(&format!("\n  - {message} {marks}."));
                if event["kind"] == "mention" {
                    for heading in sources.release_headings(&event["evidence"], &mut ids)? {
                        text.push_str("\n  ");
                        text.push_str(&heading);
                    }
                }
            }
            sections.push(text);
        }
        if !related.is_empty() {
            sections.push(
                related
                    .into_iter()
                    .map(|t| format!("[[{t}]]"))
                    .collect::<Vec<_>>()
                    .join(" · "),
            )
        }
        pages.push(json!({"title":title,"content":sections.join("\n\n"),"source_memory_ids":ids,"claims":fingerprints,"creation_kind":"distilled"}));
    }
    Ok(pages)
}
