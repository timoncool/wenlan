// Extra line numbers may support existing candidate relations or a literal
// in the very same cited test. The caller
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
fn same_test(text: &str, anchor: usize, last: usize, extra: usize) -> bool {
    let Some(start) = anchor.checked_sub(1) else {
        return false;
    };
    let mut lines = text.split('\n').skip(start);
    let Some(first) = lines.next() else {
        return false;
    };
    let name = first.trim_start();
    if !(name.starts_with("it(") || name.starts_with("test(")) || !name.trim_end().ends_with('{') {
        return false;
    }
    let pad = &first[..first.len() - name.len()];
    for (n, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let Some(t) = line.strip_prefix(pad) else {
            return false;
        };
        if t.starts_with(char::is_whitespace) {
            continue;
        }
        return t.trim_end() == "});"
            && last < anchor + n + 1
            && extra > anchor
            && extra < anchor + n + 1;
    }
    false
}
pub(super) fn apply(check: &mut V, src: &[V], edits: &Citations) -> Result<()> {
    for &(item, line) in edits {
        let idx = item.checked_sub(1).context("item")?;
        let old = check["report"]["issues"].as_array().context("issues")?;
        let count = old
            .iter()
            .filter(|v| v["item"] == idx && v["reason"] == "unsubstantiated graph edge")
            .count();
        let number = old
            .iter()
            .any(|v| v["item"] == idx && v["reason"] == "number missing from citation");
        ensure!(
            count > 0 || number,
            "no unsupported edge or test literal for claim {item}"
        );
        let observed = check["knowledge"]["items"][idx]["state"] == "observed";
        let anchors = check["lines"][idx]["lines"].clone();
        let fact = &mut check["knowledge"]["items"][idx];
        let proof = fact["evidence"].as_array_mut().context("evidence")?;
        let part = contract::index(proof.first().context("missing evidence")?, src.len())?;
        ensure!(proof.iter().all(|v| v["part"] == part + 1), "mixed source");
        let txt = src[part]["text"].as_str().context("source")?;
        if number {
            let lines = anchors.as_array().context("test anchors")?;
            ensure!(
                observed
                    && src[part]["kind"] == "test"
                    && same_test(
                        txt,
                        lines.first().and_then(V::as_u64).context("anchor")? as usize,
                        lines.last().and_then(V::as_u64).context("last")? as usize,
                        line
                    ),
                "not inside cited test"
            );
        }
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
            remaining < count + usize::from(number),
            "line {line} did not verify any edge on claim {item}"
        );
        check["report"] = new;
    }
    Ok(())
}
#[test]
fn anchored_test_must_not_borrow_a_literal_from_its_neighbor() {
    let t="  it('one', () => {\n    op();\n    wait(500);\n  });\n  it('two', () => {\n    wait(700);\n  });";
    assert!(same_test(t, 1, 2, 3));
    assert!(!same_test(t, 1, 2, 6));
    assert!(!same_test(t, 2, 2, 3));
    assert!(!same_test(t, 1, 5, 3));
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
