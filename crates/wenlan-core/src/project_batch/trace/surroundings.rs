//! Recovery context is not evidence. Only resolve neighbours from the
//! verified, redacted projection, never reopen changed source files.
use super::*;

pub(super) struct Nearby {
    turns: HashMap<usize, [Option<usize>; 2]>,
}

impl Nearby {
    pub(super) fn new(entries: &[Entry]) -> Self {
        let mut turns = HashMap::new();
        for (path, mut rows) in input::timelines(entries) {
            if path.is_empty() {
                continue;
            }
            rows.sort_unstable();
            let eligible = |i: usize| {
                let &(pos, doc, occ) = rows.get(i)?;
                let e = &entries[doc];
                let o = &e.origins[occ];
                // Only use the occurrence actually selected for the wire.
                // Mixed and ambiguous neighbours block, never skip over them.
                (occ == 0
                    && e.decision == "ready"
                    && e.size > 0
                    && matches!(o.actor.as_str(), "user" | "assistant")
                    && !o.reason.starts_with("envelope:")
                    && !o.reason.contains("summary")
                    && !o.reason.contains("projection-mirror")
                    && !o.reason.contains("parent-only")
                    && (i == 0 || rows[i - 1].0 != pos)
                    && rows.get(i + 1).is_none_or(|r| r.0 != pos))
                .then_some(doc)
            };
            for i in 0..rows.len() {
                if let Some(doc) = eligible(i) {
                    turns.insert(doc, [i.checked_sub(1).and_then(eligible), eligible(i + 1)]);
                }
            }
        }
        Self { turns }
    }

    // One complete neighbouring fragment per side. Do not truncate a line
    // to meet a token budget or project a duplicate's original context here.
    pub(super) fn resolve(
        &self,
        doc: usize,
        parts: &[Range],
        i: usize,
        entries: &[Entry],
        bytes: &[Vec<u8>],
    ) -> Result<(&'static str, V)> {
        let mut links = vec![];
        let mut add = |d: usize, a: usize, b: usize, side: &str| -> Result<()> {
            let text = std::str::from_utf8(bytes[d].get(a..b).context("bad context range")?)?;
            if text.trim().is_empty() || input::unsafe_text(text) {
                return Ok(());
            }
            let e = &entries[d];
            let origin = &e.origins[0];
            links.push(json!({"document":e.hash,"clean":e.clean,"range":[a,b],
                "side":side,"actor":origin.actor,"text_sha":sha(text)}));
            Ok(())
        };
        let mut route = "same_document";
        if parts.len() > 1 {
            if i > 0 {
                let p = parts[i - 1];
                add(doc, p.at, p.at + p.len, "before")?;
            }
            if let Some(p) = parts.get(i + 1) {
                add(doc, p.at, p.at + p.len, "after")?;
            }
        } else if let Some([prev, next]) = self.turns.get(&doc) {
            route = "same_thread";
            for (side, other) in [("before", prev), ("after", next)] {
                if let Some(d) = *other {
                    add(d, 0, entries[d].size, side)?;
                }
            }
        }
        if links.is_empty() {
            route = "isolated";
        }
        Ok((route, V::Array(links)))
    }
}

#[test]
fn session_order_respects_barriers_and_ambiguous_positions() -> Result<()> {
    let make = |path: &str, pos: usize, decision: &str| -> Entry {
        serde_json::from_value(json!({"hash":"id","bytes":4,"decision":decision,
            "clean":"sha","size":4,"recipe":[],"origins":[{"path":path,"pos":pos.to_string(),
                "kind":"codex","actor":"user","reason":"source","stamp":"","scope":"ums"}]}))
        .unwrap()
    };
    let entries = vec![
        make("t", 4, "ready"),
        make("t", 1, "ready"),
        make("u", 3, "ready"),
        make("t", 5, "hold:mixed"),
        make("t", 6, "ready"),
        make("t", 7, "ready"),
        make("t", 7, "ready"),
    ];
    let index = Nearby::new(&entries);
    assert_eq!(index.turns[&0], [Some(1), None]);
    assert_eq!(index.turns[&4], [None, None]);
    assert_eq!(index.turns[&2], [None, None]);
    let parts = [0, 2].map(|at| Range {
        at,
        len: 2,
        part: 0,
        offset: 0,
    });
    let (route, refs) = index.resolve(0, &parts, 1, &entries, &[b"abcd".to_vec()])?;
    assert_eq!(route, "same_document");
    assert_eq!(refs[0]["text_sha"], sha("ab"));
    assert_eq!(refs.as_array().unwrap().len(), 1);
    Ok(())
}
