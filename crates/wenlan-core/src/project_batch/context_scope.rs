//! A common engine name appearing twice in an archive does not prove
//! everything in between belongs to the project. Hold conflicting contexts
//! locally and retain an exact witness. Never infer scope from turn count.
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Identity {
    pub project: String,
    pub competing: String,
}
fn dialogue(o: &Origin) -> bool {
    matches!(
        o.kind.as_str(),
        "claude"
            | "codex"
            | "legacy-chat"
            | "claude-export"
            | "rust-supplement"
            | "codex-projection"
    )
}
fn ambiguous(o: &Origin) -> bool {
    dialogue(o) && matches!(o.scope.as_str(), "review" | "linked") && o.target.is_empty()
}

pub(super) fn check(
    cfg: Option<&Identity>,
    rows: &mut [Entry],
    texts: &[String],
) -> Result<BTreeMap<String, String>> {
    let Some(cfg) = cfg else {
        return Ok(BTreeMap::new());
    };
    let project = Regex::new(&cfg.project)?;
    let competing = Regex::new(&cfg.competing)?;
    ensure!(
        !project.is_match("") && !competing.is_match(""),
        "empty identity matcher"
    );
    ensure!(rows.len() == texts.len(), "unpaired context rows");
    let evidence: Vec<_> = rows
        .par_iter()
        .zip(texts.par_iter())
        .filter_map(|(e, t)| {
            if e.decision != "ready" || !e.origins.iter().any(dialogue) {
                return None;
            }
            let owned = project.is_match(t);
            (owned || competing.is_match(t)).then_some((e, owned))
        })
        .collect();
    let mut owners = HashSet::new();
    let mut other = BTreeMap::new();
    for (e, owned) in evidence {
        for o in e.origins.iter().filter(|o| dialogue(o)) {
            if owned {
                owners.insert(o.path.clone());
            } else {
                other
                    .entry(o.path.clone())
                    .or_insert_with(|| e.hash.clone());
            }
        }
    }
    other.retain(|path, _| !owners.contains(path));
    rows.par_iter_mut().for_each(|e| {
        if e.decision == "ready"
            && !e.origins.is_empty()
            && e.origins
                .iter()
                .all(|o| ambiguous(o) && other.contains_key(&o.path))
        {
            e.decision = "hold:foreign-context".into();
        }
    });
    Ok(other.into_iter().map(|(p, d)| (sha(p), d)).collect())
}

#[test]
fn shared_engine_does_not_grant_a_foreign_thread_or_override_a_second_origin() -> Result<()> {
    let cfg = Identity {
        project: "Studio A".into(),
        competing: "Service B".into(),
    };
    let texts: Vec<String> = [
        "engine shared",
        "Service B video settings",
        "engine shared again",
        "shared evidence",
        "Studio A",
        "not ours",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let origin = |path: &str| Origin {
        path: path.into(),
        kind: "legacy-chat".into(),
        pos: "1".into(),
        stamp: String::new(),
        actor: "user".into(),
        scope: "review".into(),
        reason: "archive".into(),
        target: String::new(),
    };
    let mut rows: Vec<_> = texts
        .iter()
        .map(|s| Entry {
            hash: sha(s),
            clean: sha(s),
            size: s.len(),
            bytes: s.len(),
            decision: "ready".into(),
            origins: vec![origin("other")],
            recipe: vec![],
            diagnostic_ranges: None,
        })
        .collect();
    rows[3].origins.push(origin("owned"));
    rows[4].origins = vec![origin("owned")];
    rows[5].decision = "hold:secrets".into();
    let report = check(Some(&cfg), &mut rows, &texts)?;
    assert_eq!(report.get(&sha("other")), Some(&sha(&texts[1])));
    assert!(rows[..3]
        .iter()
        .all(|r| r.decision == "hold:foreign-context"));
    assert_eq!(rows[3].decision, "ready");
    assert_eq!(rows[4].decision, "ready");
    assert_eq!(rows[5].decision, "hold:secrets");
    Ok(())
}
