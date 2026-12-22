//! Import checked claims as a native OKF source. Materialize deterministically,
//! keeping evidence references and typed links; never ask a second LLM to rewrite them.
use super::*;
use crate::sources::okf;
use std::collections::BTreeSet;

fn plain(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['[', ']', '<', '>', '\x60', '\\', '!', '*'], " ")
}
fn page_id(kind: &str, name: &str) -> String {
    format!("{kind}-{}", &sha(name)[..32])
}
fn link(kind: &str, name: &str) -> String {
    format!("[{}]({}.md)", plain(name), page_id(kind, name))
}
#[derive(Default)]
struct Pages(BTreeMap<(String, String), BTreeSet<String>>);
impl Pages {
    fn add(&mut self, k: &str, name: &str, line: String) {
        self.0
            .entry((k.into(), name.into()))
            .or_default()
            .insert(line);
    }
    fn accept(&mut self, src: &[V], v: &V, refs: &[Part], entries: &[Entry]) -> Result<usize> {
        contract::validate(src, v)?;
        let items = v["items"].as_array().context("invalid claims")?;
        for item in items {
            let topic = item["topic"].as_str().context("missing title")?.trim();
            let state = item["state"].as_str().context("missing state")?;
            let fact = plain(item["claim"].as_str().context("missing claim")?);
            let mut notes = BTreeSet::new();
            for q in item["evidence"].as_array().context("no citations")? {
                let i = q["part"].as_u64().context("no part")? as usize - 1;
                let part = &refs[i];
                let e = &entries[part.doc];
                let o = &e.origins[0];
                let quote = plain(q["quote"].as_str().context("no quotation")?);
                notes.insert(format!(
                    "{} {} · {}:{}–{} «{}»",
                    plain(&o.kind),
                    plain(&o.stamp),
                    &e.hash[..16],
                    part.start,
                    part.end,
                    quote
                ));
            }
            let evidence = notes.into_iter().collect::<Vec<_>>().join("; ");
            let mut line = format!("**{}** · {} — {}", plain(state), fact, evidence);
            for edge in item["edges"].as_array().context("no relations")? {
                let a = edge["from"].as_str().context("no subject")?.trim();
                let b = edge["to"].as_str().context("no object")?.trim();
                let relation = plain(edge["relation"].as_str().context("no predicate")?);
                if !matches!(state, "observed" | "implemented" | "release" | "rule") {
                    line += &format!(" · {} → {relation} → {}", plain(a), plain(b));
                    continue;
                }
                let x = link("entity", a);
                let y = link("entity", b);
                line += &format!(" · {x} → {relation} → {y}");
                let via = link("topic", topic);
                self.add("entity", a, format!("→ {relation} → {y} · {state} · {via}"));
                self.add("entity", b, format!("← {relation} ← {x} · {state} · {via}"));
            }
            self.add("topic", topic, line);
        }
        Ok(items.len())
    }
    fn write(&self, root: &Path, project: &str) -> Result<usize> {
        let dir = root.join("knowledge");
        fs::create_dir_all(&dir)?;
        let mut manifest = BTreeMap::new();
        let receipt = root.join("knowledge-map.json");
        let previous: BTreeMap<String, String> = if receipt.exists() {
            read(&receipt)?
        } else {
            BTreeMap::new()
        };
        let mut work = Vec::new();
        for ((kind, name), lines) in &self.0 {
            let id = page_id(kind, name);
            let file = dir.join(format!("{id}.md"));
            let mut text = format!(
                "---\ntitle: {}\ntype: {kind}\ntags: [{}]\n---\n\n# {}\n",
                json!(plain(name)),
                json!(project),
                plain(name)
            );
            for line in lines {
                text += &format!("\n- {line}\n")
            }
            let (concept, _) =
                okf::parse_concept(&dir, &file, &text).map_err(anyhow::Error::msg)?;
            ensure!(
                concept.concept_id == id
                    && concept.title == plain(name).trim()
                    && !concept.is_deprecated(),
                "invalid OKF projection"
            );
            let hash = sha(&text);
            if file.exists() {
                let old = sha(fs::read(&file)?);
                ensure!(
                    old == hash || previous.get(&id) == Some(&old),
                    "edited knowledge page protected"
                );
            }
            manifest.insert(id, hash);
            work.push((file, text));
        }
        ensure!(
            previous.keys().all(|id| manifest.contains_key(id)),
            "refusing to orphan existing pages"
        );
        work.par_iter().try_for_each(|(path, text)| -> Result<()> {
            if path.exists() && fs::read(path)? == text.as_bytes() {
                return Ok(());
            }
            let mut f = NamedTempFile::new_in(&dir)?;
            f.write_all(text.as_bytes())?;
            f.as_file().sync_all()?;
            f.persist(path)?;
            Ok(())
        })?;
        ensure!(
            okf::scan_concepts(&dir).len() == manifest.len(),
            "OKF source inventory mismatch"
        );
        save(&receipt, &manifest)?;
        Ok(work.len())
    }
}

#[test]
fn verified_pages_have_native_links_provenance_and_stable_identity() -> Result<()> {
    let root = tempfile::tempdir()?;
    let text = include_str!("exact.rs");
    let source = json!([{"role":"source","text":text}]);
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
    fs::write(&p, format!("{body}\nAn independent local edit."))?;
    assert!(pages.write(root.path(), "Wenlan").is_err());
    Ok(())
}
pub fn materialize(root: &Path) -> Result<V> {
    let _guard = lock(root)?;
    let (m, ledger) = active(root)?;
    let queue: V = read(&root.join("queue.json"))?;
    ensure!(
        queue["plan"] == sha(fs::read(root.join("plan.json"))?),
        "wrong queue"
    );
    let entries: Vec<Entry> = BufReader::new(fs::File::open(ledger)?)
        .lines()
        .map(|s| Ok(serde_json::from_str(&s?)?))
        .collect::<Result<_>>()?;
    let mut pages = Pages::default();
    let mut n = 0;
    let mut packets = 0;
    for p in &m.packets {
        let job = &queue["jobs"][&p.digest];
        if job["phase"] != "verified" {
            continue;
        }
        let data = fs::read(root.join(format!("{}.checked.json", p.digest)))?;
        ensure!(job["checked_hash"] == sha(&data), "modified extraction");
        let checked: V = serde_json::from_slice(&data)?;
        let rows = checked["accepted"].as_array().context("no result list")?;
        ensure!(p.requests.len() == rows.len(), "unchecked requests");
        let input = provider::read_inputs(root, p)?;
        for ((r, res), line) in p
            .requests
            .iter()
            .zip(rows)
            .zip(input.split(|b| *b == b'\n'))
        {
            ensure!(res["id"] == r.key, "receipt mismatch");
            let v: V = serde_json::from_slice(line)?;
            let src: Vec<V> = serde_json::from_str(v["body"]["input"].as_str().context("input")?)?;
            n += pages.accept(&src, &res["knowledge"], &r.parts, &entries)?;
        }
        packets += 1;
    }
    ensure!(n > 0, "no validated knowledge");
    let count = pages.write(root, &m.project)?;
    Ok(
        json!({"claims":n,"okf_pages":count,"verified_packets":packets,"total_packets":m.packets.len()}),
    )
}
