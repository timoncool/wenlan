//! Restore the change in the owning project without accepting a mixed
//! changelog, a foreign worktree, or a second change with similar words.
use super::*;

pub(in crate::project_batch::input) fn reviewed_document(d: &Document, p: &Policy) -> bool {
    if reviewed_public_source(d, p) || d.origins.iter().any(|o| p.project_note(o)) {
        return approved(&d.digest, &d.text, p) && sha(&d.text) == d.digest;
    }
    d.origins.iter().any(|o| {
        o.reason.starts_with("review-unit:")
            && matches!(
                o.kind.as_str(),
                "changelog" | "changelog-draft" | "fork-commit"
            )
            && matches!(o.scope.as_str(), "reference" | "proposal")
            && o.target.is_empty()
            && p.roots.is_match(&o.path.replace('\\', "/"))
            && !p.other.is_match(&o.path.replace('\\', "/"))
    }) && approved(&d.digest, &d.text, p)
        && sha(&d.text) == d.digest
}
fn reviewed_public_source(d: &Document, p: &Policy) -> bool {
    !d.origins.is_empty()
        && d.origins.iter().all(|o| {
            o.reason == "public-github"
                && o.scope == "history"
                && o.target.is_empty()
                && o.path.starts_with("https://github.com/")
                && !p.other.is_match(&o.path)
        })
}
pub(in crate::project_batch::input) fn approved(id: &str, body: &str, p: &Policy) -> bool {
    p.reviewed.get(id).is_some_and(|names| {
        let hits: BTreeSet<_> = p.other.find_iter(body).map(|m| m.as_str()).collect();
        !hits.is_empty() && hits == names.iter().map(String::as_str).collect()
    })
}
// Hash, kind, parent and source offsets/JSON index only. No text in the report.
pub(in crate::project_batch::input) fn review_candidates(
    d: &Document,
    p: &Policy,
) -> Vec<(String, String)> {
    if reviewed_public_source(d, p)
        && p.other.is_match(&d.text)
        && !unsafe_text(&d.text)
        && crate::quality_gate::check_credentials(&d.text).is_none()
        && !approved(&d.digest, &d.text, p)
        && p.other.find_iter(&d.text).all(|m| {
            m.as_str()
                .chars()
                .all(|c| c.is_alphanumeric() || c == ' ' || c == '-')
        })
    {
        return vec![(d.digest.clone(), format!("github:{}", d.origins[0].kind))];
    }
    let rows = units(d, p);
    from_sections(d, &rows, p)
        .into_iter()
        .filter_map(|(id, body, o)| (!approved(&id, &body, p)).then_some((id, o.reason)))
        .collect()
}
pub(super) fn from_sections(d: &Document, rows: &[Unit], p: &Policy) -> Vec<Unit> {
    let mut out = Vec::new();
    for (_, _, o) in rows {
        let Some(tail) = o
            .reason
            .strip_prefix("section:")
            .and_then(|v| v.strip_prefix(&d.digest))
        else {
            continue;
        };
        let mut push = |body: String, kind: &str, location: String| {
            if unsafe_text(&body)
                || crate::quality_gate::check_credentials(&body).is_some()
                || !p.other.is_match(&body)
                || p.other.find_iter(&body).any(|m| {
                    !m.as_str()
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == ' ' || c == '-')
                })
            {
                return;
            }
            let mut record = o.clone();
            record.reason = format!("review-unit:{}:{location}", d.digest);
            record.kind = kind.to_owned();
            out.push((sha(&body), body, record));
        };
        if let Some(range) = tail.strip_prefix(":release:") {
            let mut fields = range.split(':');
            let Some(a) = fields.next().and_then(|s| s.parse::<usize>().ok()) else {
                continue;
            };
            let Some(b) = fields.next().and_then(|s| s.parse::<usize>().ok()) else {
                continue;
            };
            let Some(local) = fields.next().and_then(|s| s.strip_prefix("local=")) else {
                continue;
            };
            let Some(title) = d.text.get(a..b).and_then(|s| s.lines().next()) else {
                continue;
            };
            for item in local.split(',') {
                let Some((x, y)) = item.split_once('-') else {
                    continue;
                };
                let (Ok(x), Ok(y)) = (x.parse::<usize>(), y.parse::<usize>()) else {
                    continue;
                };
                if x < a + title.len() || y > b {
                    continue;
                }
                if let Some(line) = d.text.get(x..y) {
                    push(
                        format!("{title}\n{line}"),
                        &o.kind,
                        format!("release:{a}:{x}-{y}"),
                    );
                }
            }
        } else if let Some(list) = tail.strip_prefix(":local-subjects:") {
            let Ok(row) = serde_json::from_str::<V>(&d.text) else {
                continue;
            };
            for k in list.split(',').filter_map(|s| s.parse::<usize>().ok()) {
                let v = &row["commits"][k];
                if let (Some(id), Some(msg)) = (v["sha"].as_str(), v["subject"].as_str()) {
                    push(
                        format!("commit {id}\n{msg}"),
                        "fork-commit",
                        format!("subject:{k}"),
                    );
                }
            }
        }
    }
    out
}

#[test]
fn a_review_is_bound_to_one_complete_change_and_its_heading() -> Result<()> {
    let mut project = serde_json::from_value::<Project>(json!({"name":"Music","roots":"/music/",
        "anchors":"Music","other_topics":"Other Studio|Private","packet_tokens":1000,
        "request_tokens":400,"structured_documents":true}))?;
    let body = "## 1.2.3\n- own change\n- use drums as in Other Studio\n- Private note\n";
    let mut d = Document {
        digest: sha(body),
        text: body.into(),
        origins: vec![Origin {
            kind: "changelog".into(),
            path: "/music/CHANGELOG.md".into(),
            pos: "".into(),
            stamp: "".into(),
            actor: "".into(),
            scope: "review".into(),
            reason: "source".into(),
            target: "".into(),
        }],
    };
    let p = Policy::new(&project)?;
    let candidates = review_candidates(&d, &p);
    assert_eq!(candidates.len(), 2);
    let approved_text = "## 1.2.3\n- use drums as in Other Studio\n";
    assert_eq!(candidates[0].0, sha(approved_text));
    project
        .reviewed_references
        .insert(sha(approved_text), vec!["Other Studio".into()]);
    let p = Policy::new(&project)?;
    assert_eq!(review_candidates(&d, &p).len(), 1);
    let mut all = vec![d];
    supplement(&mut all, &p);
    assert_eq!(all.len(), 3);
    assert_eq!(p.assess(&mut all[0]), "hold:mixed");
    assert_eq!(p.assess(&mut all[2]), "ready");
    assert_eq!(all[2].text, approved_text);
    all[2].text.push_str("Private");
    assert_eq!(p.assess(&mut all[2]), "hold:mixed");
    d = all.remove(0);
    d.text = d.text.replace("1.2.3", "1.2.4");
    d.digest = sha(&d.text);
    assert_eq!(review_candidates(&d, &p).len(), 2);
    Ok(())
}
