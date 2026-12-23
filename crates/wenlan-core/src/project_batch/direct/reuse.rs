//! Reuse independently checked findings from an earlier attempt at exactly
//! the same immutable source interval. No provider call, free text or edits.
use super::*;
pub(super) type Selections = BTreeMap<String, Vec<usize>>;
pub(super) fn collect(root: &Path, specs: &[String]) -> Result<Selections> {
    let mut map = Selections::new();
    for r in accepted(root)? {
        if let Some(s) = r.get("supplements") {
            let selected: Selections = serde_json::from_value(s.clone())?;
            for (id, items) in selected {
                ensure!(
                    map.insert(id, items).is_none(),
                    "duplicate supplemental receipt"
                );
            }
        }
    }
    for spec in specs {
        let (id, nums) = spec.split_once(':').context("expected receipt:1,2,...")?;
        ensure!(
            id.len() == 64 && id.bytes().all(|x| x.is_ascii_hexdigit()),
            "invalid receipt"
        );
        let items = map.entry(id.to_owned()).or_default();
        for field in nums.split(',') {
            let num = field.parse::<usize>()?;
            ensure!(num > 0, "claim indices start at 1");
            if !items.contains(&num) {
                items.push(num);
            }
        }
    }
    Ok(map)
}
fn selected(old: &V, nums: &[usize], answer: &mut V, src: &[V]) -> Result<()> {
    let facts = old["report"]["facts"]
        .as_array()
        .context("reviewed claims")?;
    for &n in nums {
        let idx = n.checked_sub(1).context("zero index")?;
        let f = facts
            .iter()
            .find(|f| f["index"] == idx)
            .context("not a verified claim")?;
        ensure!(f["corrections"] == json!([]), "unreviewed attribution");
        let mut item = f["candidate"].clone();
        ensure!(
            item == old["knowledge"]["items"][idx],
            "unverified edges or changed item"
        );
        ensure!(
            item["claim"].as_str().is_some_and(russian),
            "wrong language"
        );
        if reviewed_bounds(&mut item)? {
            anyhow::bail!("supplement requires bound review");
        }
        contract::check_item(src, &item)?;
        let claims = answer["items"].as_array_mut().context("claims")?;
        if !claims.contains(&item) {
            claims.push(item);
        }
    }
    Ok(())
}
pub(super) fn apply(
    dir: &Path,
    record: &V,
    source: &[V],
    map: &mut Selections,
    answer: &mut V,
) -> Result<Selections> {
    let mut used = Selections::new();
    let mut earlier = record["metadata"]["replaces"].clone();
    while let Some(id) = earlier.as_str() {
        let old: V = read(&dir.join(format!("{id}.checked")))?;
        let m = &old["metadata"];
        ensure!(
            id == sha(m.to_string())
                && m["digest"] == record["metadata"]["digest"]
                && m["source_positions"] == record["metadata"]["source_positions"]
                && m["first"] == record["metadata"]["first"]
                && m["end"] == record["metadata"]["end"],
            "different source"
        );
        if let Some(items) = map.remove(id) {
            let req: V = read(&dir.join(format!("{id}.request")))?;
            ensure!(
                req["metadata"] == *m && m["body_sha"] == sha(req["body"].to_string()),
                "source changed"
            );
            preflight(source, &req["body"])?;
            let raw = fs::read(dir.join(format!("{id}.response")))?;
            ensure!(sha(&raw) == old["response_sha"], "changed earlier response");
            let review = evaluate(source, &serde_json::from_slice(&raw)?)?;
            ensure!(
                review["knowledge"] == old["knowledge"],
                "supplemental replay mismatch"
            );
            selected(&review, &items, answer, source)?;
            used.insert(id.to_owned(), items);
        }
        earlier = m["replaces"].clone();
    }
    Ok(used)
}
#[test]
fn only_validated_same_source_supplements_are_accepted() -> Result<()> {
    let src = [json!({"text":"play()"})];
    let fact = json!({"topic":"Проигрыватель","claim":"Вызывается play","state":"observed","edges":[],"evidence":[{"part":1,"quote":"play()"}]});
    let old = json!({"knowledge":{"items":[fact]},"report":{"facts":[{"index":0,"candidate":fact,"corrections":[]}]}});
    let mut new = json!({"items":[]});
    selected(&old, &[1, 1], &mut new, &src)?;
    assert_eq!(new["items"].as_array().unwrap().len(), 1);
    assert!(selected(&old, &[2], &mut new, &src).is_err());
    assert!(selected(&old, &[1], &mut new, &[json!({"text":"other()"})]).is_err());
    Ok(())
}
