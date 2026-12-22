//! Adapt archived CLI reports to tokf sections. Keep original byte ranges for citations.
use anyhow::Result;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
include!("../../../wenlan-core/src/project_batch/terminal.rs");
pub(super) fn scan(root: &Path) -> Result<Exclusions> {
    let mut cuts = BTreeMap::new();
    let mut groups = BTreeMap::<String, Vec<String>>::new();
    for group in [
        "knowledge-v3/superpowers",
        "knowledge-v3/project-notes",
        "knowledge-v3/qa-evidence",
        "work",
    ] {
        let dir = root.join(group);
        if !dir.is_dir() {
            continue;
        }
        for item in fs::read_dir(dir)? {
            let item = item?;
            if !item.file_type()?.is_file() {
                continue;
            }
            let file = item.file_name().to_string_lossy().into_owned();
            if !file.ends_with(".md") {
                continue;
            }
            let stem = file
                .rsplit_once('-')
                .filter(|(_, s)| s.len() == 7 && s.as_bytes()[..4].iter().all(u8::is_ascii_digit))
                .map_or(file.as_str(), |(s, _)| s);
            groups
                .entry(format!("{group}/{stem}"))
                .or_default()
                .push(format!("{group}/{file}"));
        }
    }
    for mut names in groups.into_values() {
        names.sort_unstable();
        let first = fs::read_to_string(root.join(&names[0]))?;
        if !first.contains("OpenAI Codex v") && !names[0].contains("/tool-changes.txt-") {
            continue;
        }
        let mut parts = vec![(names[0].clone(), first)];
        for path in names.into_iter().skip(1) {
            let text = fs::read_to_string(root.join(&path))?;
            parts.push((path, text));
        }
        report(&parts, &mut cuts);
    }
    Ok(cuts)
}

fn normal(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
pub(super) fn captured(root: &Path, tasks: &BTreeMap<String, String>) -> Result<BTreeSet<String>> {
    let mut blocked = BTreeSet::new();
    if tasks.is_empty() {
        return Ok(blocked);
    }
    let patterns: Vec<_> = tasks
        .iter()
        .filter_map(|(key, text)| {
            let pattern = normal(text);
            (pattern.len() >= 64).then_some((key, pattern))
        })
        .collect();
    if patterns.is_empty() {
        return Ok(blocked);
    }
    let ac = aho_corasick::AhoCorasick::new(patterns.iter().map(|(_, s)| s.as_str()))?;
    for (path, ranges) in scan(root)? {
        let src = fs::read_to_string(root.join(path))?;
        for (lo, hi) in ranges {
            let data = normal(&src[lo..hi]);
            for m in ac.find_overlapping_iter(&data) {
                blocked.insert(patterns[m.pattern().as_usize()].0.to_owned());
            }
        }
    }
    Ok(blocked)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_findings_across_doc_boundary() {
        let parts = vec![
            (
                "a".into(),
                "OpenAI Codex v1\nworkdir: X\nsession id: Y\nuser\nquestion\nexec\npwsh\n".into(),
            ),
            ("b".into(), "stdout\ncodex\nfinding\n[EXIT 0]\n".into()),
        ];
        let mut cuts = BTreeMap::new();
        report(&parts, &mut cuts);
        let mut kept = String::new();
        for (id, mut s) in parts {
            for &(a, b) in cuts[&id].iter().rev() {
                s.replace_range(a..b, "")
            }
            kept.push_str(&s);
        }
        assert_eq!(kept, "question\nfinding\n");
    }
    #[test]
    fn keeps_command_in_manual() {
        let mut cuts = BTreeMap::new();
        report(
            &[(
                "guide.md".into(),
                "exec\npowershell.exe -Command build".into(),
            )],
            &mut cuts,
        );
        assert!(cuts.is_empty());
    }
}

#[test]
fn continuation_envelope_does_not_interrupt_review() {
    let header =
        "---\nkind: \"superpowers\"\n---\n# Example | review.txt\nИсточник: Рабочие материалы.\n";
    let parts=vec![("first".into(), format!("{header}OpenAI Codex v1\nworkdir: X\nsession id: Y\nuser\nq\nexec\nlog\ncodex\npart one\n")),
                   ("last".into(), format!("{header}part two\n# Real heading\n"))];
    let mut cuts = BTreeMap::new();
    report(&parts, &mut cuts);
    let mut kept = String::new();
    for (id, mut data) in parts {
        for &(lo, hi) in cuts[&id].iter().rev() {
            data.replace_range(lo..hi, "");
        }
        kept.push_str(&data);
    }
    assert_eq!(kept, "q\npart one\npart two\n# Real heading\n");
}
