//! Dated project memory, not permission to execute or a live product manifest.
//! Retain whole procedures and conditions. Never splice a foreign paragraph
//! out of the middle of a rule.
use super::*;

pub(in crate::project_batch::input) fn prepare(d: &mut Document) {
    let origin = &mut d.origins[0];
    origin.scope = "history".into();
    // The original bytes and file identity remain in the local inventory.
    // Only let the native Claude note reader remove recognized bookkeeping.
    // An unknown header can contain operative requirements.
    let t = d.text.trim_start_matches('\u{feff}');
    let Some((header, _)) = t.strip_prefix("---").and_then(|s| s.split_once("\n---")) else {
        return;
    };
    let mut description = false;
    for line in header.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let Some((key, _)) = line.split_once(':') else {
            return;
        };
        match key {
            "description" if !description => description = true,
            "name" | "type" | "metadata" | "node_type" | "originSessionId" | "modified"
            | "created" => {}
            _ => return,
        }
    }
    if description {
        let t = crate::ai_memory_import::one_file_memory(&d.text);
        if !t.trim().is_empty() {
            d.text = t;
        }
    }
}
pub(super) fn units(d: &Document, o: &Origin, p: &Policy, out: &mut Vec<Unit>) {
    let t = &d.text;
    if unsafe_text(t) || crate::quality_gate::check_credentials(t).is_some() {
        return;
    }
    let path = o.path.replace('\\', "/");
    let key = format!("{}:{}:{}:{}", o.kind, o.scope, o.reason, path);
    if p.local.as_ref().is_some_and(|r| r.is_match(&key)) {
        return;
    }
    let (titles, items) = release_sections::blocks(t);
    let mut add = |text: String, location: String| {
        let id = sha(&text);
        if p.other.is_match(&text) && !references::approved(&id, &text, p) {
            return;
        }
        if unsafe_text(&text) || crate::quality_gate::check_credentials(&text).is_some() {
            return;
        }
        let mut record = o.clone();
        let origin = if o.scope == "direct" && o.reason == "source" {
            "direct-memory"
        } else {
            "memory"
        };
        record.reason = format!("section:{}:{origin}:{location}", d.digest);
        record.scope = "history".into();
        out.push((id, text, record));
    };
    for (index, h) in titles.iter().enumerate() {
        let title = t[h.clone()].trim();
        if p.other.is_match(title) {
            continue;
        }
        let end = titles.get(index + 1).map_or(t.len(), |v| v.start);
        let s = &t[h.start..end];
        if t[h.end..end].trim().is_empty() {
            continue;
        }
        if !p.other.is_match(s) || references::approved(&sha(s), s, p) {
            add(s.to_string(), format!("{}:{end}", h.start));
            continue;
        }
        // In a mixed section admit only list items independently tied to
        // the project. Include the complete list item including nested
        // material and the original heading for temporal context.
        for x in items.iter().filter(|x| x.start >= h.end && x.end <= end) {
            let item = &t[x.clone()];
            if p.anchors.is_match(item) {
                add(
                    format!("{title}\n{item}"),
                    format!("{}:{}:{}:{}", h.start, h.end, x.start, x.end),
                );
            }
        }
    }
}

#[test]
fn dated_notes_do_not_authorize_foreign_sections_or_drop_conditions() -> Result<()> {
    let cfg = serde_json::from_value::<Project>(json!({
        "name":"Music","roots":"/src/","anchors":"Music","other_topics":"Other|SHARED_CLIENT",
        "structured_documents":true,"memory_paths":"/notes/music[.]md$","packet_tokens":8000,"request_tokens":400
    }))?;
    let text="## Music 2\n- Music uses SHARED_CLIENT.\n## Other\nForeign.\n## Timeline\n- Other topic\n- Music: before release\n  - unless offline\n- Unrelated\n";
    let first = text.split_once("## Other").unwrap().0;
    let mut cfg = cfg;
    cfg.reviewed_references
        .insert(sha(first), vec!["SHARED_CLIENT".into()]);
    let policy = Policy::new(&cfg)?;
    let o = Origin {
        kind: "memory".into(),
        path: "/notes/music.md".into(),
        reason: "search".into(),
        stamp: "2026".into(),
        scope: "review".into(),
        pos: "".into(),
        actor: "".into(),
        target: "".into(),
    };
    let mut d = Document {
        digest: sha(text),
        text: text.into(),
        origins: vec![o.clone()],
    };
    let rows = super::units(&d, &policy);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].1, first);
    assert!(rows[1].1.contains("unless offline"));
    assert!(!rows[1].1.contains("Unrelated"));
    assert_eq!(policy.assess(&mut d), "hold:mixed");
    let new = text.replace("Music 2", "Music 3");
    d.digest = sha(&new);
    d.text = new;
    assert!(!super::units(&d, &policy)
        .iter()
        .any(|r| r.1.contains("SHARED_CLIENT")));
    let note="---\nname: old\ndescription: Music release\nmetadata:\n  originSessionId: local-only\n---\nOnly when verified.";
    d.text = note.into();
    d.digest = sha(note);
    assert_eq!(policy.assess(&mut d), "ready");
    assert_eq!(d.text, "Music release\nOnly when verified.");
    assert_eq!(d.origins[0].scope, "history");
    Ok(())
}
