//! One bad character in a legacy change does not invalidate subsequent
//! releases. This parser only handles recognized version sections in a
//! project changelog. The mixed/noisy original is never reclassified.
use super::*;
use pulldown_cmark::HeadingLevel;
use std::ops::Range;

pub(super) fn blocks(text: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let mut titles = vec![];
    let mut items = vec![];
    let mut depth = 0usize;
    for (ev, span) in Parser::new(text).into_offset_iter() {
        match ev {
            Event::Start(tag) => {
                match tag {
                    Tag::Heading {
                        level: HeadingLevel::H1 | HeadingLevel::H2,
                        ..
                    } if depth == 0 => titles.push(span),
                    // Never strip a dependent paragraph of a list item on
                    // its own. Keep or park the entire item with its children.
                    Tag::Item if depth == 1 => items.push(span),
                    _ => {}
                }
                depth += 1;
            }
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    (titles, items)
}
pub(super) fn split(d: &Document, o: &Origin, p: &Policy, out: &mut Vec<Unit>) {
    let text = &d.text;
    if text.contains('\0')
        || SECRET.is_match(text)
        || crate::quality_gate::check_credentials(text).is_some()
    {
        return;
    }
    let (titles, items) = blocks(text);
    static VERSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)^##[ \t]+(?:\[?v?\d+\.\d+\.\d+\b|earlier$|(?:\d{4}-\d{2}-\d{2}|\[?unreleased\]?)(?:$|\s*[-–—:]\s*v?\d+\.\d+\.\d+\b))").unwrap()
    });
    for (index, h) in titles.iter().enumerate() {
        let title = text[h.clone()].trim();
        if !VERSION.is_match(title) || p.other.is_match(title) {
            continue;
        }
        let end = titles.get(index + 1).map_or(text.len(), |v| v.start);
        let s = h.start..end;
        let mut local: Vec<Range<usize>> = vec![];
        for item in items.iter().filter(|x| x.start >= h.end && x.end <= end) {
            if p.other.is_match(&text[item.clone()]) {
                local.push(item.clone())
            }
        }
        let mut body = String::new();
        let mut at = h.start;
        let mut ranges = Vec::new();
        for x in &local {
            body.push_str(&text[at..x.start]);
            body.push_str("\n[entry retained locally: cross-project]\n");
            ranges.push(format!("{}-{}", x.start, x.end));
            at = x.end;
        }
        body.push_str(&text[at..end]);
        // Original source really contains U+FFFD (hash checked during
        // ingestion). Report its location; never guess the missing letter.
        let damaged = text[s.clone()]
            .match_indices('\u{fffd}')
            .map(|(i, _)| (s.start + i).to_string())
            .collect::<Vec<_>>();
        if !damaged.is_empty() {
            body = body.replace('\u{fffd}', "[U+FFFD in source]")
        }
        if unsafe_text(&body)
            || p.other.is_match(&body)
            || crate::quality_gate::check_credentials(&body).is_some()
            || body.trim() == title
        {
            continue;
        }
        let mut record = o.clone();
        record.scope = "reference".into();
        if title.to_ascii_lowercase().contains("unreleased") {
            record.kind = "changelog-draft".into();
            record.scope = "proposal".into();
        }
        record.reason = format!(
            "section:{}:release:{}:{}:local={}:damaged={}",
            d.digest,
            s.start,
            s.end,
            ranges.join(","),
            damaged.join(",")
        );
        out.push((sha(&body), body, record))
    }
}

#[test]
fn version_units_keep_sibling_bullets_and_localize_source_damage() -> Result<()> {
    let cfg = serde_json::from_value::<Project>(
        json!({"name":"Music","roots":"/music/","anchors":"Music","other_topics":"Other",
        "packet_tokens":1000,"request_tokens":400}),
    )?;
    let p = Policy::new(&cfg)?;
    let body="# Changelog\n## Unreleased — 2.0.0\n- pending\n## 2026-12-20 — 1.2.3\n- fixed \u{fffd} export\n- Other\n  - nested note\n- retained\n\n## v1.2.2\n- previous\n";
    let mut d = Document {
        digest: sha(body),
        text: body.into(),
        origins: vec![Origin {
            kind: "changelog".into(),
            path: "/music/CHANGELOG.md".into(),
            pos: "".into(),
            stamp: "2026".into(),
            actor: String::new(),
            scope: "review".into(),
            reason: "source".into(),
            target: String::new(),
        }],
    };
    let u = units(&d, &p);
    assert_eq!(u.len(), 3);
    assert_eq!(u[0].2.kind, "changelog-draft");
    assert!(u[1].1.contains("[U+FFFD in source]") && u[1].1.contains("- retained"));
    assert!(!u[1].1.contains("Other") && !u[1].1.contains("nested note"));
    assert!(u[1].2.reason.contains("local=") && !u[1].2.reason.ends_with("damaged="));
    assert_eq!(u[2].1, "## v1.2.2\n- previous\n");
    d.text
        .push_str("## 2026-05-05\nDate-only update\n## Earlier\nPre-version notes\n");
    d.digest = sha(&d.text);
    let all = units(&d, &p);
    assert_eq!(all.len(), 5);
    assert!(all[3].1.contains("Date-only update") && all[4].1.contains("Pre-version notes"));
    assert_eq!(p.assess(&mut d), "hold:noise");
    d.origins[0].path = "/misc/CHANGELOG.md".into();
    assert!(units(&d, &p).is_empty());
    Ok(())
}
