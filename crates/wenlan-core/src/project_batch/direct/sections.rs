//! Give each line range of a long input a required answer while preserving
//! the original slot, line numbers and the full text for cross-references.
use super::*;
// Models sometimes put supported claims inside the next section. Assign
// coverage from the actual in-file citations, not the JSON field alone.
// Preserve original placement. No borrowing from other sources or punctuation.
pub(super) fn locate(src: &[V], answer: &V, sections: &mut [V]) -> Result<()> {
    for span in sections {
        let part = contract::index(span, src.len())?;
        let a = span["start"].as_u64().context("start")?;
        let b = span["end"].as_u64().context("end")?;
        let lines = src[part]["text"]
            .as_str()
            .context("text")?
            .split('\n')
            .collect::<Vec<_>>();
        let items = answer[slot(part)]["items"].as_array().context("claims")?;
        let actual = items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                item["lines"]
                    .as_array()?
                    .iter()
                    .filter_map(V::as_u64)
                    .any(|n| {
                        (a..=b).contains(&n)
                            && lines
                                .get(n as usize - 1)
                                .is_some_and(|s| s.chars().any(char::is_alphanumeric))
                    })
                    .then_some(i + 1)
            })
            .collect::<Vec<_>>();
        span["anchored_in_field"] = span["anchored"].clone();
        span["anchored"] = json!(!actual.is_empty());
        span["cited_by"] = json!(actual);
    }
    Ok(())
}
#[test]
fn misplaced_claim_must_cite_its_own_nonempty_text() -> Result<()> {
    let src = [json!({"text":"first\n}\nthird"}), json!({"text":"other"})];
    let mut spans = json!([{"part":1,"start":1,"end":1,"anchored":false},{"part":1,"start":2,"end":2,"anchored":false},{"part":2,"start":1,"end":1,"anchored":false}]);
    locate(
        &src,
        &json!({"p0001":{"items":[{"lines":[1,2]}]},"p0002":{"items":[]}}),
        spans.as_array_mut().unwrap(),
    )?;
    assert_eq!(spans[0]["cited_by"], json!([1]));
    assert_eq!(spans[1]["anchored"], false);
    assert_eq!(spans[2]["anchored"], false);
    Ok(())
}
pub(super) fn ranges(text: &str) -> Vec<(usize, usize)> {
    let lines: Vec<_> = text.split('\n').collect();
    let n = lines.len();
    if n <= 112 {
        return vec![(1, n)];
    }
    let mut start = 0;
    let mut out = Vec::new();
    while n - start > 112 {
        // Prefer a natural blank boundary, but never drop non-empty lines.
        let cut = (start + 54..=start + 88)
            .rev()
            .find(|&i| lines[i - 1].trim().is_empty())
            .unwrap_or(start + 72);
        out.push((start + 1, cut));
        start = cut;
    }
    out.push((start + 1, n));
    out
}
fn key((a, b): (usize, usize)) -> String {
    format!("lines_{a:06}_{b:06}")
}
pub(super) fn schema(txt: &str) -> V {
    schema_impl(txt, false, "#/$defs/result")
}
pub(super) fn context_schema(txt: &str) -> V {
    schema_impl(txt, false, "#/$defs/context_only")
}
pub(super) fn bind(txt: &str, numbered: &str) -> V {
    let spans = ranges(txt);
    if spans.len() == 1 {
        return json!(numbered);
    }
    let lines = numbered.split('\n').collect::<Vec<_>>();
    let mut fields = json!({});
    for (start, end) in spans {
        fields[key((start, end))] = json!(lines[start - 1..end].join("\n"));
    }
    fields
}
pub(super) fn restore(txt: &str, wire: &V) -> Result<String> {
    if let Some(t) = wire.as_str() {
        return Ok(t.to_owned());
    }
    let spans = ranges(txt);
    ensure!(
        spans.len() > 1 && wire.as_object().context("range inputs")?.len() == spans.len(),
        "source range count"
    );
    let mut out = Vec::new();
    for (start, end) in spans {
        let chunk = wire[key((start, end))]
            .as_str()
            .context("missing input range")?;
        ensure!(
            chunk.split('\n').count() == end - start + 1,
            "moved input boundary"
        );
        out.push(chunk);
    }
    Ok(out.join("\n"))
}
#[test]
fn source_ranges_are_bound_to_the_response_keys_and_round_trip() -> Result<()> {
    let text = "abc\n\n".repeat(350);
    let numbered = text
        .split('\n')
        .enumerate()
        .map(|(i, t)| format!("{}:{t}", i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    let mut wire = bind(&text, &numbered);
    assert_eq!(restore(&text, &wire)?, numbered);
    let s = schema(&text);
    for tag in s["required"].as_array().unwrap() {
        assert!(wire[tag.as_str().unwrap()].is_string());
    }
    let first = s["required"][0].as_str().unwrap();
    wire[first] = json!("1:abc");
    assert!(restore(&text, &wire).is_err());
    Ok(())
}
pub(super) fn matches_schema(s: &V, txt: &str) -> bool {
    *s == schema(txt) || *s == schema_impl(txt, true, "#/$defs/result")
}
fn schema_impl(txt: &str, legacy: bool, target: &str) -> V {
    let r = ranges(txt);
    let reference = json!({"$ref":target});
    if r.len() == 1 {
        return reference;
    }
    let mut fields = json!({});
    for bounds in r {
        let tag = if legacy {
            format!("lines_{}_{}", bounds.0, bounds.1)
        } else {
            key(bounds)
        };
        fields[tag] = reference.clone();
    }
    object(fields)
}
pub(super) fn unpack(src: &[V], raw: &mut V) -> Result<Vec<V>> {
    let mut verified = vec![];
    for (i, v) in src.iter().enumerate() {
        let a = &mut raw[slot(i)];
        if a["items"].is_array() {
            continue;
        } // earlier, unpartitioned receipts
        let txt = v["text"].as_str().context("source")?;
        let r = ranges(txt);
        ensure!(
            r.len() > 1 && a.as_object().context("sections")?.len() == r.len(),
            "wrong section count"
        );
        let mut items = Vec::new();
        for &(start, end) in &r {
            let old = format!("lines_{start}_{end}");
            let section = a.get(key((start, end))).unwrap_or(&a[old]);
            let group = section["items"].as_array().context("missing section")?;
            let reason = section["reason"].as_str().context("section reason")?.trim();
            ensure!(
                group.is_empty() != reason.is_empty(),
                "missing or contradictory section account"
            );
            let anchored = group.iter().any(|it| {
                it["lines"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(V::as_u64)
                    .any(|n| (start..=end).contains(&(n as usize)))
            });
            verified.push(json!({"part":i+1,"start":start,"end":end,"count":group.len(),"anchored":anchored,"reason":reason}));
            items.extend(group.iter().cloned());
        }
        *a = json!({"items":items,"reason":if items.is_empty() {"empty sections"}else{""}});
    }
    Ok(verified)
}
#[test]
fn all_lines_including_tail_and_blank_lines_accounted_once() -> Result<()> {
    for n in [1, 112, 113, 219, 300, 710, 1358] {
        let text = (0..n)
            .map(|i| if i % 13 == 0 { "" } else { "abc" })
            .collect::<Vec<_>>()
            .join("\n");
        let r = ranges(&text);
        assert_eq!(
            r.iter().flat_map(|&(a, b)| a..=b).collect::<Vec<_>>(),
            (1..=n).collect::<Vec<_>>()
        );
        if n <= 112 {
            continue;
        }
        let mut answer = json!({"p0001":{}});
        for &(a, b) in &r {
            answer["p0001"][key((a, b))] = json!({"items":[{"lines":[a]}],"reason":""});
        }
        let src = [json!({"text":text})];
        assert_eq!(unpack(&src, &mut answer)?.len(), r.len());
        assert_eq!(answer["p0001"]["items"].as_array().unwrap().len(), r.len());
        assert!(unpack(&src, &mut json!({"p0001":{}})).is_err());
    }
    Ok(())
}
