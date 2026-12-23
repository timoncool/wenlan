//! Keep mixed parents in the inventory. Recover independently scoped units
//! with exact byte provenance (Markdown) or explicit field provenance (JSON).
use super::*;
use pulldown_cmark::{Event, Parser, Tag};
type Unit = (String, String, Origin);
#[path = "note_sections.rs"]
pub(super) mod memory;
#[path = "references.rs"]
mod references;
#[path = "release_sections.rs"]
mod release_sections;
pub(super) use references::{approved, review_candidates, reviewed_document};

fn sections(t: &str, policy: &Policy) -> Vec<std::ops::Range<usize>> {
    let mut stack: Vec<(pulldown_cmark::HeadingLevel, (usize, usize, bool))> = vec![];
    let mut found = vec![];
    let mut depth = 0;
    let mut close = |piece: (usize, usize, bool), end: usize| {
        let (a, head, want) = piece;
        if want && !t[head..end].trim().is_empty() && !policy.other.is_match(&t[a..end]) {
            found.push(a..end);
        }
    };
    // Only root headings. Never interpret examples, quotes or nested
    // lists as scope boundaries. End at a sibling or higher heading, not
    // at the first nested exception.
    for (ev, span) in Parser::new(t).into_offset_iter() {
        match ev {
            Event::Start(tag) => {
                if let Tag::Heading { level, .. } = tag {
                    if depth == 0 {
                        while stack.last().is_some_and(|(n, _)| *n >= level) {
                            close(stack.pop().unwrap().1, span.start);
                        }
                        let want = policy.anchors.is_match(&t[span.clone()]);
                        stack.push((level, (span.start, span.end, want)));
                    }
                }
                depth += 1;
            }
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    while let Some((_, v)) = stack.pop() {
        close(v, t.len());
    }
    found.sort_unstable_by_key(|s| s.start);
    let mut emitted = 0;
    found.retain(|s| {
        if s.start < emitted {
            return false;
        }
        emitted = s.end;
        true
    });
    found
}

fn comparison(t: &str, p: &Policy) -> Option<(String, String)> {
    if !evidence::recognized(t) {
        return None;
    }
    let mut record: V = serde_json::from_str(t).ok()?;
    let changes = record["commits"].as_array_mut()?;
    let mut held = vec![];
    for (k, v) in changes.iter_mut().enumerate() {
        if p.other.is_match(v["subject"].as_str()?) {
            // Preserve SHA and position. Never invent a subject, or imply
            // that commit processing is complete for the original document.
            held.push(k.to_string());
            v["subject"] = json!("[title held locally: mixed scope]");
        }
    }
    if held.is_empty() || held.len() == changes.len() {
        return None;
    }
    let text = serde_json::to_string_pretty(&record).ok()?;
    if p.other.is_match(&text) || !evidence::recognized(&text) {
        return None;
    }
    Some((text, format!("local-subjects:{}", held.join(","))))
}
fn units(d: &Document, p: &Policy) -> Vec<Unit> {
    let mut out = vec![];
    if d.origins.iter().any(|o| {
        SENSITIVE.is_match(&o.path)
            || SENSITIVE.is_match(&o.target)
            || matches!(o.kind.as_str(), "credential-ref" | "library-row" | "binary")
    }) {
        return out;
    }
    for o in &d.origins {
        if p.project_note(o) && p.other.is_match(&d.text) {
            if !references::reviewed_document(d, p) {
                memory::units(d, o, p, &mut out);
            }
            // Also preserve previously generated section origins; an
            // approved parent cannot erase a sealed partial projection.
        }
        let md = matches!(
            o.kind.as_str(),
            "memory" | "rules" | "docs" | "research" | "files"
        ) && o.path.to_ascii_lowercase().ends_with(".md");
        let change = o.kind == "data" && o.reason == "research" && o.scope == "review";
        let changelog =
            o.kind == "changelog" && o.path.to_ascii_lowercase().ends_with("changelog.md");
        if !md && !change && !changelog {
            continue;
        }
        let path = o.path.replace('\\', "/");
        let key = format!("{}:{}:{}:{}", o.kind, o.scope, o.reason, path);
        if !p.roots.is_match(&path)
            || p.other.is_match(&path)
            || p.local.as_ref().is_some_and(|r| r.is_match(&key))
            || !o.target.is_empty()
            || !(p.other.is_match(&d.text) || (changelog && d.text.contains('\u{fffd}')))
        {
            continue;
        }
        if changelog {
            release_sections::split(d, o, p, &mut out);
            continue;
        }
        if unsafe_text(&d.text) || crate::quality_gate::check_credentials(&d.text).is_some() {
            continue;
        }
        let mut emit = |t: &str, kind: &str| {
            if unsafe_text(t)
                || p.other.is_match(t)
                || crate::quality_gate::check_credentials(t).is_some()
            {
                return;
            }
            let mut record = o.clone();
            record.scope = "reference".into();
            record.reason = format!("section:{}:{kind}", d.digest);
            out.push((sha(t), t.to_owned(), record));
        };
        if md {
            for span in sections(&d.text, p) {
                let why = format!("markdown:{}:{}", span.start, span.end);
                emit(&d.text[span], &why);
            }
        } else if p.research.as_ref().is_some_and(|r| r.is_match(&path)) {
            if let Some((t, why)) = comparison(&d.text, p) {
                emit(&t, &why)
            }
        }
    }
    out
}
pub(super) fn supplement(docs: &mut Vec<Document>, p: &Policy) {
    let extra = docs
        .par_iter()
        .map(|d| {
            let mut rows = units(d, p);
            if !rows.is_empty() && !p.reviewed.is_empty() {
                let add = references::from_sections(d, &rows, p);
                rows.extend(
                    add.into_iter()
                        .filter(|(id, body, _)| references::approved(id, body, p)),
                );
            }
            rows
        })
        .collect();
    merge_units(docs, extra)
}

#[test]
fn separate_complete_sections_without_crossing_topics_or_approving_parent() -> Result<()> {
    let cfg = serde_json::from_value::<Project>(
        json!({"name":"Music","roots":"/music/","anchors":"Music","other_topics":"Other",
        "research_evidence":"/comparisons/","packet_tokens":1000,"request_tokens":400}),
    )?;
    let p = Policy::new(&cfg)?;
    let body="# General\ncontext\n## Music\nRule.\n### Exceptions\nIf unavailable.\n## Other\nPrivate.\n\n```\n## Music\nDo not copy\n```\n\n> ## Music\n> Do not copy\n";
    let mut d = Document {
        digest: sha(body),
        text: body.into(),
        origins: vec![Origin {
            kind: "rules".into(),
            path: "/music/notes.md".into(),
            pos: "3".into(),
            stamp: "2026".into(),
            actor: "user".into(),
            scope: "review".into(),
            reason: "original".into(),
            target: String::new(),
        }],
    };
    let u = units(&d, &p);
    assert_eq!(u.len(), 1);
    assert_eq!(u[0].1, "## Music\nRule.\n### Exceptions\nIf unavailable.\n");
    assert!(u[0].2.reason.contains(&d.digest));
    assert_eq!(p.assess(&mut d), "hold:mixed");
    d.text = "# Music\nRule.\n## Exceptions\nOnly for Other".into();
    assert!(units(&d, &p).is_empty());
    let h = "1234567890abcdef1234567890abcdef12345678";
    d.origins[0].kind = "data".into();
    d.origins[0].reason = "research".into();
    d.origins[0].path = "/music/comparisons/history.json".into();
    d.text=json!({"ahead":2,"behind":1,"url":"https://github.com/team/project/compare/main...feature",
        "base":h,"commits":[{"sha":h,"subject":"Music"},{"sha":h,"subject":"Other work"}],"files":["src/main.rs"]}).to_string();
    d.digest = sha(&d.text);
    let v = units(&d, &p);
    assert_eq!(v.len(), 1);
    assert!(v[0].2.reason.ends_with("local-subjects:1"));
    assert!(!v[0].1.contains("Other") && v[0].1.contains("Music"));
    assert!(d.text.contains("Other"));
    Ok(())
}
