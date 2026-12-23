// Extra line numbers may support existing candidate relations only. The caller
// cannot author facts, endpoint names, quotes or source IDs. The review is
// bound to a specific paid response and rechecked every time it is replayed.
use super::*;
pub(super) type Citations = Vec<(usize, usize)>;
pub(super) fn collect(root: &Path, edits: &[String]) -> Result<BTreeMap<String, Citations>> {
    let mut all = BTreeMap::<String, Citations>::new();
    for record in accepted(root)? {
        if let Some(extra) = record.get("reviewed_lines") {
            let entries: Citations = serde_json::from_value(extra.clone())?;
            if !entries.is_empty() {
                all.insert(hash_id(&record["id"])?.to_owned(), entries);
            }
        }
    }
    for edit in edits {
        let mut fields = edit.split(':');
        let id = fields.next().context("response")?;
        let item = fields.next().context("item")?.parse::<usize>()?;
        let line = fields.next().context("line")?.parse::<usize>()?;
        ensure!(
            fields.next().is_none() && item > 0 && line > 0,
            "expected receipt:item:line (one based)"
        );
        let group = all.entry(id.to_owned()).or_default();
        if !group.contains(&(item, line)) {
            group.push((item, line))
        }
    }
    Ok(all)
}
pub(super) fn apply(check: &mut V, src: &[V], edits: &Citations) -> Result<()> {
    for &(item, line) in edits {
        let idx = item.checked_sub(1).context("item")?;
        let old = check["report"]["issues"].as_array().context("issues")?;
        let count = old
            .iter()
            .filter(|v| v["item"] == idx && v["reason"] == "unsubstantiated graph edge")
            .count();
        ensure!(count > 0, "no unsupported edge for claim {item}");
        let fact = &mut check["knowledge"]["items"][idx];
        let proof = fact["evidence"].as_array_mut().context("evidence")?;
        let part = contract::index(proof.first().context("missing evidence")?, src.len())?;
        ensure!(proof.iter().all(|v| v["part"] == part + 1), "mixed source");
        let txt = src[part]["text"].as_str().context("source")?;
        let quote = txt
            .split('\n')
            .nth(line.checked_sub(1).context("line")?)
            .filter(|t| !t.trim().is_empty())
            .context("bad line")?;
        proof.push(json!({"part":part+1,"quote":quote}));
        let new = review::inspect(src, &check["knowledge"], &mut BTreeMap::new())?;
        let remaining = new["issues"]
            .as_array()
            .context("issues")?
            .iter()
            .filter(|v| v["item"] == idx)
            .count();
        ensure!(
            remaining < count,
            "line {line} did not verify any edge on claim {item}"
        );
        check["report"] = new;
    }
    Ok(())
}
#[test]
fn additions_are_bound_to_exact_source_and_rejected_edges() -> Result<()> {
    let src = [
        json!({"text":"fn render() {\n  play();\n}\nfn other() {}"}),
        json!({"text":"fn render() {}"}),
    ];
    let v = json!({"items":[{"topic":"Синтез","state":"implemented","claim":"Функция вызывает play","edges":[{"from":"render","to":"play","relation":"calls"}],"evidence":[{"part":1,"quote":"  play();"}]}],"skipped":[]});
    let report = review::inspect(&src, &v, &mut BTreeMap::new())?;
    let mut check = json!({"knowledge":v,"report":report});
    for bad in [(0, 1), (1, 0), (2, 1), (1, 4), (1, 5)] {
        assert!(apply(&mut check.clone(), &src, &vec![bad]).is_err());
    }
    apply(&mut check, &src, &vec![(1, 1)])?;
    assert_eq!(check["report"]["issues"], json!([]));
    assert_eq!(
        check["knowledge"]["items"][0]["evidence"][1]["quote"],
        "fn render() {"
    );
    assert!(apply(&mut check, &src, &vec![(1, 1)]).is_err());
    Ok(())
}
