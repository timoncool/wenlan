//! Render reviewed local knowledge, then optionally publish via the native page API.
use super::{ensure, fs, hash, json, review, safe, save, Context, LocalWiki, Path, Result};
use reqwest::Client;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader},
};
#[path = "timeline.rs"]
mod timeline;
const API: &str = "http://127.0.0.1:7878/api/pages";
const AUTHOR: &str = "wenlan-local-wiki";
async fn call(request: reqwest::RequestBuilder) -> Result<Value> {
    let r = request.header("x-agent-name", AUTHOR).send().await?;
    let status = r.status();
    let body = r.text().await?;
    ensure!(
        status.is_success(),
        "page API {status}: {}",
        body.chars().take(600).collect::<String>()
    );
    Ok(serde_json::from_str(&body)?)
}
fn protected(page: &Value) -> bool {
    page["status"] != "active"
        || page["user_edited"] != false
        || page["review_required"] == true
        || page["creation_kind"] != "distilled"
}
fn matches(page: &Value, target: &Value) -> bool {
    page["title"] == target["title"]
        && page["content"] == target["content"]
        && page["source_memory_ids"] == target["source_memory_ids"]
}
fn editable(page: &Value, receipt: &Value) -> bool {
    !protected(page)
        && page["id"] == receipt["id"]
        && page["version"] == receipt["version"]
        && page["title"] == receipt["title"]
        && page["content"]
            .as_str()
            .is_some_and(|s| hash(s) == receipt["sha"])
        && page["source_memory_ids"] == receipt["sources"]
}
fn verify_library(expected: &Path, health: &Value) -> Result<()> {
    let actual = Path::new(field(health, "data_root")?);
    ensure!(
        expected.is_absolute()
            && actual.is_absolute()
            && expected.is_dir()
            && expected.canonicalize()? == actual.canonicalize()?,
        "wrong Wenlan library"
    );
    Ok(())
}
async fn publish(client: &Client, pages: &[Value], out: &Path, limit: Option<usize>) -> Result<()> {
    ensure!(!super::busy(8181), "finish GPU synthesis before publishing");
    let expected =
        std::env::var_os("WENLAN_DATA_DIR").context("set WENLAN_DATA_DIR to the target library")?;
    let health = call(client.get("http://127.0.0.1:7878/api/health")).await?;
    verify_library(Path::new(&expected), &health)?;
    let n = limit.unwrap_or(pages.len()).min(pages.len());
    ensure!(n > 0, "empty publication");
    let dir = out.join("published");
    fs::create_dir_all(&dir)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(out.join("publish.lock"))?;
    fs2::FileExt::try_lock_exclusive(&lock)?;
    let mut inventory = BTreeMap::<String, Vec<String>>::new();
    let mut offset = 0;
    loop {
        let v = call(client.get(format!(
            "{API}?status=active&knowledge_only=true&limit=100&offset={offset}"
        )))
        .await?;
        let rows = v["pages"].as_array().context("no inventory")?;
        if rows.is_empty() {
            break;
        }
        for p in rows {
            inventory
                .entry(field(p, "title")?.to_string())
                .or_default()
                .push(field(p, "id")?.to_owned());
        }
        offset += rows.len();
    }
    let mut count = 0;
    let mut reused = 0;
    let mut failures = vec![];
    for target in &pages[..n] {
        let name = field(target, "title")?;
        let receipt = dir.join(format!("{}.json", hash(name)));
        let intent = dir.join(format!("{}.pending", hash(name)));
        let signature = hash(&target.to_string());
        let result:Result<bool>=async{
   let existing=inventory.get(name).map(Vec::as_slice).unwrap_or(&[]);
   let mut payload=json!({"content":target["content"],"source_memory_ids":target["source_memory_ids"]});
   let mut reused=false;
   let id=match existing{
    []=>{
      ensure!(!receipt.exists(),"previous page removed or renamed");
      // The imported memories are in Uncategorized. Omission would inherit
      // the daemon's separate default space and refuse every citation.
      payload["space"]=Value::Null;
      payload["creation_kind"]=json!("distilled");payload["title"]=json!(name);
      save(&intent,&signature)?;
      let response=call(client.post(API).json(&payload)).await?;
      ensure!(response["attached_to"].is_null(),"unexpected attachment");
      field(&response,"id")?.to_owned()
    },
    [id]=>{
      let current=call(client.get(format!("{API}/{id}"))).await?;
      let page=&current["page"];
      ensure!(!protected(page),"locked or human-edited page");
      if matches(page,target)&&fs::read_to_string(&intent).is_ok_and(|x|x==signature){
       reused=true;
      }else{
       let old:Value=serde_json::from_slice(&fs::read(&receipt).context("title belongs to another page")?)?;
       ensure!(editable(page,&old),"version, body or sources changed");
       if matches(page,target){reused=true}else{
        payload["expected_version"]=page["version"].clone();save(&intent,&signature)?;
        call(client.put(format!("{API}/{id}")).json(&payload)).await?;
       }
      }
      id.clone()
    },
    _=>anyhow::bail!("ambiguous title")
   };
   let data=call(client.get(format!("{API}/{id}"))).await?;
   let p=&data["page"];
   ensure!(!protected(p)&&matches(p,target)&&p["id"]==id&&p["version"].is_number(),"readback mismatch");
   save(&receipt,&json!({"id":id,"version":p["version"],"title":name,"sha":hash(field(p,"content")?),"sources":p["source_memory_ids"],"claims":target["claims"]}).to_string())?;
   if intent.exists(){fs::remove_file(&intent)?;}
   Ok(reused)
  }.await;
        match result {
            Ok(true) => reused += 1,
            Ok(false) => count += 1,
            Err(e) => {
                failures.push(json!({"title":name,"error":e.to_string()}));
                break;
            }
        }
    }
    let status = json!({"total":pages.len(),"written":count,"unchanged":reused,"remaining":pages.len()-count-reused,"errors":failures});
    save(&out.join("publication.json"), &status.to_string())?;
    println!(
        "written={count} unchanged={reused} errors={}",
        failures.len()
    );
    ensure!(failures.is_empty(), "pages pending; see publication.json");
    Ok(())
}
type Group = (String, String);
// A large multi-project collection can be uneven. Treat a supermajority in
// one rubric as a diagnostic, not as a reason to silently change any label.
fn distribution_alert(groups: &BTreeMap<Group, Vec<Value>>) -> Option<Value> {
    let mut counts = BTreeMap::new();
    let mut projects = BTreeSet::new();
    let mut total = 0usize;
    for ((project, topic), rows) in groups {
        projects.insert(project);
        *counts.entry(topic).or_insert(0usize) += rows.len();
        total += rows.len();
    }
    let (topic, count) = counts.into_iter().max_by_key(|(_, c)| *c)?;
    if total < 100 || projects.len() < 3 || count * 4 < total * 3 {
        return None;
    }
    let examples = groups
        .iter()
        .filter(|((_, t), _)| t == topic)
        .filter_map(|((p, _), rows)| {
            let r = rows.first()?;
            Some(json!({"project":p,"id":r["id"],"claim":r["claim"]["text"]}))
        })
        .take(10)
        .collect::<Vec<_>>();
    Some(json!({"topic":topic,"count":count,"total":total,"examples":examples}))
}
fn label(topic: &str) -> &str {
    match topic {
        "overview" => "Обзор подсистем",
        "models" => "Модели и движки",
        "gpu" => "Видеокарта и скорость",
        "audio" => "Звук и речь",
        "video" => "Видео",
        "images" => "Изображения",
        "editing" => "Редактирование",
        "storage" => "Данные и проекты",
        "integration" => "Интеграции",
        "install" => "Установка и обновления",
        "ui" => "Интерфейс",
        "testing" => "Тестирование",
        _ => "Другие материалы",
    }
}
fn title(key: &Group) -> String {
    format!("{} · {}", key.0, label(&key.1))
}
fn section(s: &str) -> Option<&'static str> {
    match s {
        "interface_copy" => Some("Текст интерфейса · не проверка поведения"),
        "design" => Some("Материалы проектирования · не подтверждение реализации"),
        "released" => Some("История релизов"),
        "code" => Some("В исходном коде"),
        "documented" => Some("По документации"),
        "test" => Some("Тесты и наблюдения"),
        "reported" => Some("Сообщения и обсуждения · не подтверждение реализации"),
        "proposal" => Some("Предложения · не подтверждение реализации"),
        _ => None,
    }
}
fn evidence_kind(row: &Value) -> &str {
    let status = row["verdict"]["status"].as_str().unwrap_or("");
    let src = row["claim"]["source"].as_str().unwrap_or("");
    let file = src.rsplit('/').next().unwrap_or("");
    if status == "code" && src.starts_with("extra/") && file.contains("history-backup") {
        return "reported";
    }
    let strings = row["quotes"].as_array().is_some_and(|q| {
        q.iter().any(|s| {
            s.as_str()
                .is_some_and(|v| v.contains(": '") && v.trim_end().ends_with("',"))
        })
    });
    if status == "code"
        && (strings
            || ["zh.", "ru.", "en.", "ko.", "ja.", "i18n.", "translations."]
                .iter()
                .any(|p| file.starts_with(p)))
    {
        "interface_copy"
    } else if status == "documented"
        && (row["kind"] == "memory" || file.contains("-design.") || file.contains("-spec."))
    {
        "design"
    } else {
        status
    }
}
fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().with_context(|| format!("missing {k}"))
}
fn escape(t: &str) -> String {
    t.replace('[', "［")
        .replace(']', "］")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('!', "！")
}
fn date(v: &Value) -> &str {
    v["release"][2]
        .as_str()
        .or_else(|| {
            v["observed_at"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .max()
        })
        .unwrap_or("")
}
fn render(g: &Group, rows: &mut [Value], related: &BTreeSet<Group>) -> Result<Value> {
    rows.sort_by(|a, b| {
        date(b)
            .cmp(date(a))
            .then_with(|| a["id"].as_str().cmp(&b["id"].as_str()))
    });
    let mut ids = Vec::<String>::new();
    let mut parts = vec![];
    let mut claims = vec![];
    for status in [
        "code",
        "documented",
        "released",
        "test",
        "interface_copy",
        "design",
        "reported",
        "proposal",
    ] {
        let mut lines = vec![];
        let mut seen = BTreeSet::new();
        for v in rows.iter().filter(|v| evidence_kind(v) == status) {
            let text = field(&v["claim"], "text")?.trim();
            ensure!(
                safe(text) && !text.contains(['\r', '\n']) && !text.contains("://"),
                "unsafe content"
            );
            let mut meta = vec![];
            if let Some(topic) = v["subsection"].as_str() {
                meta.push(topic)
            }
            if let Some(d) = date(v).get(..10) {
                meta.push(d)
            }
            if let Some(tag) = v["release"][1].as_str() {
                meta.push(tag)
            }
            if let Some(ticket) = v["ticket"].as_str() {
                meta.push(ticket)
            }
            if !seen.insert((meta.clone(), text)) {
                continue;
            }
            let mut marks = String::new();
            for source in v["source_memory_ids"]
                .as_array()
                .context("missing sources")?
            {
                let id = source.as_str().context("invalid id")?;
                let n = ids.iter().position(|s| s == id).unwrap_or_else(|| {
                    ids.push(id.to_owned());
                    ids.len() - 1
                });
                marks.push_str(&format!("[{}]", n + 1));
            }
            ensure!(!marks.is_empty(), "unlinked statement");
            let prefix = if meta.is_empty() {
                String::new()
            } else {
                format!("**{}** — ", escape(&meta.join(" · ")))
            };
            let mut line = format!("- {prefix}{}", escape(text.trim_end_matches('.')));
            if let Some(excerpt) = v["original"].as_str() {
                line.push_str(&format!("\n  Оригинал: «{}»", escape(excerpt)));
            }
            lines.push(format!("{line} {marks}."));
            claims.push(field(v, "id")?.to_owned());
        }
        if !lines.is_empty() {
            parts.push(format!(
                "## {}\n\n{}",
                section(status).unwrap(),
                lines.join("\n\n")
            ));
        }
    }
    ensure!(!parts.is_empty(), "no knowledge");
    if !related.is_empty() {
        parts.push(format!(
            "## По теме\n\n{}",
            related
                .iter()
                .map(|k| format!("[[{}]]", title(k)))
                .collect::<Vec<_>>()
                .join(" · ")
        ))
    }
    let body = parts.join("\n\n");
    let name = title(g);
    ensure!(
        safe(&body) && safe(&name) && !name.contains(['[', ']', '<', '>', '\n', '\r']),
        "unsafe page"
    );
    Ok(
        json!({"title":name,"content":body,"source_memory_ids":ids,"claims":claims,"creation_kind":"distilled"}),
    )
}
fn check_source(v: &Value, root: &Path, docs: &mut BTreeMap<String, String>) -> Result<()> {
    let claim = &v["claim"];
    let path = field(claim, "source")?;
    let full = root.join(path);
    if !docs.contains_key(path) {
        let file = full.canonicalize()?;
        ensure!(file.starts_with(root), "escaped source");
        let t = fs::read_to_string(file)?;
        ensure!(hash(&t) == claim["source_sha"], "changed document: {path}");
        docs.insert(path.to_string(), t);
    }
    ensure!(
        v["id"] == hash(&json!([claim["text"], claim["spans"], claim["source_sha"]]).to_string()),
        "claim mismatch"
    );
    let prefix = format!(
        "obsidian-studios::{}::",
        full.display()
            .to_string()
            .trim_start_matches(r"\\?\")
            .replace('/', "\\")
    );
    let ids = v["source_memory_ids"].as_array().context("source ids")?;
    ensure!(
        !ids.is_empty()
            && ids.iter().all(|s| s
                .as_str()
                .and_then(|s| s.strip_prefix(&prefix))
                .is_some_and(|x| x.parse::<usize>().is_ok())),
        "source id mismatch {prefix}"
    );
    let quotes = v["quotes"].as_array().context("quotes")?;
    let spans = claim["spans"].as_array().context("spans")?;
    ensure!(
        quotes.len() == spans.len() && !spans.is_empty(),
        "missing quotes"
    );
    for (span, quote) in spans.iter().zip(quotes) {
        let a = span[0].as_u64().context("start")? as usize;
        let b = span[1].as_u64().context("end")? as usize;
        let q = docs[path].get(a..b).context("invalid span")?;
        ensure!(quote == q && hash(q) == span[2], "stale quote")
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_sections_share_a_real_project() {
        let mut groups = BTreeMap::new();
        for (project, topic, ids) in [
            ("Art", "ui", vec!["1", "2"]),
            ("Art", "gpu", vec!["2", "3"]),
            ("Dub", "audio", vec!["a", "b", "c"]),
        ] {
            groups.insert(
                (project.to_owned(), topic.to_owned()),
                vec![json!({"source_memory_ids":ids})],
            );
        }
        consolidate(&mut groups);
        assert_eq!(groups.len(), 2);
        assert_eq!(
            sources_of(&groups[&("Art".into(), "overview".into())]).len(),
            3
        );
        assert!(groups.contains_key(&("Dub".into(), "audio".into())));
    }
    #[test]
    fn strings_are_not_implementation() {
        assert_eq!(
            evidence_kind(
                &json!({"verdict":{"status":"code"},"claim":{"source":"work/zh.ts-abc.md"}})
            ),
            "interface_copy"
        );
        assert_eq!(
            evidence_kind(&json!({"verdict":{"status":"documented"},"kind":"memory"})),
            "design"
        );
        assert_eq!(
            evidence_kind(
                &json!({"verdict":{"status":"code"},"claim":{"source":"work/engine.cpp-abc.md"}})
            ),
            "code"
        );
    }
    #[test]
    fn detects_collapsed_multi_project_run() {
        let mut groups = BTreeMap::new();
        for (name, n) in [("Art", 1300), ("Speech", 1800), ("Dub", 1773)] {
            groups.insert((name.into(), "audio".into()), vec![Value::Null; n]);
        }
        groups.insert(("Dub".into(), "ui".into()), vec![Value::Null; 743]);
        assert_eq!(distribution_alert(&groups).unwrap()["count"], 4873);
        groups.insert(("Art".into(), "images".into()), vec![Value::Null; 2000]);
        assert!(distribution_alert(&groups).is_none());
    }
    #[test]
    fn publication_requires_the_expected_library() {
        let root = std::env::current_dir().unwrap();
        assert!(verify_library(&root, &json!({"data_root":root})).is_ok());
        assert!(verify_library(&root, &json!({"data_root":root.join("..")})).is_err());
        assert!(verify_library(&root, &json!({"data_root":"."})).is_err());
        assert!(verify_library(&root, &json!({})).is_err());
    }
    #[test]
    fn protect_existing() {
        let page = json!({"title":"Test","user_edited":false,"status":"active","creation_kind":"distilled","content":"content","source_memory_ids":["source"],"id":"id","version":1});
        let receipt = json!({"title":"Test","id":"id","version":1,"sha":hash("content"),"sources":["source"]});
        assert!(editable(&page, &receipt));
        for (k, v) in [
            ("version", json!(2)),
            ("user_edited", json!(true)),
            ("review_required", json!(true)),
            ("creation_kind", json!("authored")),
            ("content", json!("new")),
            ("source_memory_ids", json!([])),
        ] {
            let mut p = page.clone();
            p[k] = v;
            assert!(!editable(&p, &receipt));
        }
    }
    #[test]
    fn keep_status_and_order() {
        let mut rows = vec![
            json!({"id":"a","verdict":{"status":"reported"},"claim":{"text":"Сообщили о баге."},"source_memory_ids":["id1"],"observed_at":["2026-10-01"]}),
            json!({"id":"b","verdict":{"status":"released"},"claim":{"text":"Исправление."},"source_memory_ids":["id2"],"release":["speech","v1","2026-10-02"]}),
        ];
        let v = render(
            &("Speech".into(), "audio".into()),
            &mut rows,
            &BTreeSet::new(),
        )
        .unwrap();
        let s = v["content"].as_str().unwrap();
        assert!(
            s.contains("Исправление [1]")
                && s.contains("Сообщили о баге [2]")
                && s.contains("не подтверждение")
                && s.contains("v1")
        );
        assert_eq!(v["source_memory_ids"], json!(["id2", "id1"]));
    }
}
fn sources_of(rows: &[Value]) -> BTreeSet<&str> {
    rows.iter()
        .flat_map(|r| {
            r["source_memory_ids"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
        })
        .collect()
}
// A native distilled page needs three distinct sources. Preserve every topic
// heading, combine small sections by project, never fabricate extra citations.
fn consolidate(groups: &mut BTreeMap<Group, Vec<Value>>) {
    let projects = groups.keys().map(|k| k.0.clone()).collect::<BTreeSet<_>>();
    let mut engines = vec![];
    for project in projects {
        let mut keys = groups
            .keys()
            .filter(|k| k.0 == project)
            .cloned()
            .collect::<Vec<_>>();
        keys.sort_by_key(|k| sources_of(&groups[k]).len());
        let mut overview = vec![];
        for key in keys {
            if sources_of(&groups[&key]).len() >= 3
                && (overview.is_empty() || sources_of(&overview).len() >= 3)
            {
                break;
            }
            for mut row in groups.remove(&key).unwrap() {
                row["subsection"] = json!(label(&key.1));
                overview.push(row);
            }
        }
        if overview.is_empty() {
            continue;
        }
        if sources_of(&overview).len() < 3
            && matches!(
                project.as_str(),
                "transcribe.cpp"
                    | "HiggsAudio-Studio"
                    | "yue2-main-land"
                    | "minimaxmusic.cpp"
                    | "acestep.cpp"
                    | "drama-rs"
            )
        {
            for mut row in overview {
                row["subsection"] = json!(format!(
                    "{} · {}",
                    project,
                    row["subsection"].as_str().unwrap()
                ));
                engines.push(row);
            }
        } else {
            groups.insert((project, "overview".into()), overview);
        }
    }
    if !engines.is_empty() {
        groups.insert(("Аудиодвижки".into(), "overview".into()), engines);
    }
}
fn original_excerpt(row: &Value) -> Option<String> {
    let mut parts = vec![];
    for v in row["quotes"].as_array()? {
        let text = v.as_str()?.trim();
        if text.contains(['\n', '\r'])
            || text.contains("://")
            || !safe(text)
            || text.contains(":\\")
            || text.contains("![")
        {
            return None;
        }
        parts.push(text);
    }
    let text = parts.join(" … ");
    if !(12..=420).contains(&text.chars().count()) {
        return None;
    }
    let foreign = text
        .chars()
        .filter(|c| c.is_alphabetic() && !('А'..='я').contains(c))
        .count();
    (foreign >= text.chars().filter(|c| c.is_alphabetic()).count() / 2 && foreign >= 8)
        .then_some(text)
}
pub(super) async fn run(
    args: &LocalWiki,
    input: &Path,
    root: &Path,
    out: &Path,
    client: &Client,
) -> Result<()> {
    let reviews = args.decisions.as_ref().context("review directory")?;
    let data = std::env::var_os("WENLAN_DATA_DIR").context("set WENLAN_DATA_DIR")?;
    let mut checker = wenlan_core::db::wiki_support::WikiSupport::open(
        &Path::new(&data).join("memorydb/origin_memory.db"),
    )
    .await?;
    let mut deferred = vec![];
    let mut translated = 0;
    let mut groups: BTreeMap<Group, Vec<Value>> = BTreeMap::new();
    let mut docs = BTreeMap::new();
    let mut links: BTreeMap<Group, BTreeSet<Group>> = BTreeMap::new();
    let mut total = 0;
    let mut footer = false;
    let mut held = 0;
    let mut pending = 0;
    for line in BufReader::new(fs::File::open(input)?).lines() {
        ensure!(!footer, "trailing ledger data");
        let mut row: Value = serde_json::from_str(&line?)?;
        if row["claims"].is_number() {
            ensure!(row["claims"] == total, "ledger size mismatch");
            footer = true;
            continue;
        }
        total += 1;
        if row["kind"] == "superseded_summary" {
            held += 1;
            continue;
        }
        let Some(verdict) = review::cached(reviews, &row)? else {
            pending += 1;
            continue;
        };
        if section(field(&verdict, "status")?).is_none() {
            held += 1;
            continue;
        }
        check_source(&row, root, &mut docs)?;
        let Some(topic) = review::subject(reviews, &row)? else {
            pending += 1;
            continue;
        };
        let Some(scope) = review::scope(reviews, &row)? else {
            pending += 1;
            continue;
        };
        if scope != "Полезно" {
            deferred.push(json!({"id":row["id"],"reason":scope}));
            continue;
        }
        let mut project = field(&row, "project")?.to_owned();
        if let Some(name) = review::owner(reviews, &row, &docs[field(&row["claim"], "source")?])? {
            if name == "Вне корпуса"
                || name == "Неясно"
                || (project != "Без привязки" && project != "Между студиями" && project != name)
            {
                deferred.push(json!({"id":row["id"],"reason":"project_review","suggested":name}));
                continue;
            }
            project = name.to_owned();
        }
        let group = (project, topic.to_owned());
        row["verdict"] = verdict;
        let ids: Vec<String> = serde_json::from_value(row["source_memory_ids"].clone())?;
        let one = render(&group, std::slice::from_mut(&mut row), &BTreeSet::new())?;
        if !checker.check(field(&one, "content")?, &ids).await?.0 {
            let mut supported = false;
            if let Some(original) = original_excerpt(&row) {
                row["original"] = json!(original);
                let with_source = render(&group, std::slice::from_mut(&mut row), &BTreeSet::new())?;
                supported = checker
                    .check(field(&with_source, "content")?, &ids)
                    .await?
                    .0;
            }
            if !supported {
                deferred.push(json!({"id":row["id"],"reason":"citation_review"}));
                continue;
            }
            translated += 1;
        }
        for name in row["mentions"]
            .as_array()
            .context("mentions")?
            .iter()
            .filter_map(Value::as_str)
        {
            if name == group.0 {
                continue;
            }
            let other = (name.to_owned(), group.1.clone());
            links
                .entry(group.clone())
                .or_default()
                .insert(other.clone());
            links.entry(other).or_default().insert(group.clone());
        }
        groups.entry(group).or_default().push(row);
    }
    ensure!(footer, "no ledger footer");
    let alert = distribution_alert(&groups);
    consolidate(&mut groups);
    let active = groups.keys().cloned().collect::<BTreeSet<_>>();
    let mut pages = vec![];
    for (g, rows) in &mut groups {
        let related = links.entry(g.clone()).or_default();
        related.retain(|k| active.contains(k));
        related.extend(active.iter().filter(|k| k.0 == g.0 && *k != g).cloned());
        pages.push(render(g, rows, related)?);
    }
    if let Some(path) = &args.timeline {
        let histories = timeline::build(root, path)?;
        for page in &histories {
            ensure!(
                safe(field(page, "title")?) && safe(field(page, "content")?),
                "unsafe history"
            );
        }
        pages.extend(histories);
    }
    let mut titles = BTreeSet::new();
    for p in &pages {
        ensure!(
            titles.insert(field(p, "title")?.to_lowercase()),
            "duplicate title"
        )
    }
    save(
        &out.join("deferred.json"),
        &serde_json::to_string(&deferred)?,
    )?;
    let mut issues = vec![];
    let mut counts = vec![];
    for page in &pages {
        let ids: Vec<String> = serde_json::from_value(page["source_memory_ids"].clone())?;
        let (ok, verified, unverified) = checker.check(field(page, "content")?, &ids).await?;
        let ok = ok && ids.iter().collect::<BTreeSet<_>>().len() >= 3;
        if !ok {
            issues.push(page["title"].clone());
        }
        counts.push(
            json!({"title":page["title"],"verified":verified,"unverified":unverified,"pass":ok}),
        );
    }
    save(
        &out.join("preflight.json"),
        &json!({"topics":alert,"rejected":issues,"checks":counts}).to_string(),
    )?;
    let report = json!({"claims":total,"pending":pending,"held":held,"deferred":deferred.len(),"with_original":translated,"pages":pages.len(),"documents":docs.len(),"rejected":issues.len(),"topic_alert":alert.is_some()});
    save(
        &out.join("preview.json"),
        &json!({"report":report,"pages":pages}).to_string(),
    )?;
    println!("{report}");
    if args.publish {
        ensure!(
            alert.is_none() && issues.is_empty(),
            "publication stopped before first write; see preflight.json"
        );
        ensure!(pending == 0 && !pages.is_empty(), "incomplete review");
        if let Some(title) = &args.publish_title {
            let one = pages
                .iter()
                .find(|p| p["title"] == title.as_str())
                .context("no such page")?;
            publish(client, std::slice::from_ref(one), out, None).await?;
        } else {
            publish(client, &pages, out, args.publish_limit).await?;
        }
    }
    Ok(())
}
