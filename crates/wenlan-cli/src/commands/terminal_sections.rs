//! Adapt archived CLI reports to tokf sections. Keep original byte ranges for citations.
use anyhow::Result;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
use tokf_common::config::types::Section;
use tokf_filter::filter::section::collect_sections;

pub(super) type Exclusions = BTreeMap<String, Vec<(usize, usize)>>;
fn sections() -> Vec<Section> {
    let mut rules = vec![];
    for role in ["user", "codex", "assistant"] {
        rules.push(Section {
            name: Some(role.into()),
            enter: Some(format!(r"^\d+:{role}$")),
            exit: Some(
                r"^\d+:(user|codex|assistant|thinking|exec|tokens used|\[EXIT .*\])$".into(),
            ),
            match_pattern: None,
            split_on: None,
            collect_as: Some(role.into()),
        });
    }
    rules
}

fn keep_lines(lines: &[String]) -> BTreeSet<usize> {
    let refs: Vec<_> = lines.iter().map(String::as_str).collect();
    collect_sections(&sections(), &refs)
        .into_values()
        .flat_map(|s| s.lines)
        .filter_map(|s| s.split_once(':')?.0.parse().ok())
        .collect()
}
fn report(parts: &[(String, String)], cuts: &mut Exclusions) {
    let first = &parts[0].1;
    let transcript = first.contains("OpenAI Codex v")
        && first.contains("workdir: ")
        && first.contains("session id: ");
    let commands = parts[0].0.contains("/tool-changes.txt-")
        && parts.iter().any(|p| p.1.contains("tools.exec_command("));
    if !transcript && !commands {
        return;
    }
    // Strip only a repeated importer envelope, not arbitrary Markdown.
    // Keep the role active across parts and retain original byte offsets.
    let envelope = first
        .split_once("Источник: Рабочие материалы.\n")
        .filter(|(prefix, _)| {
            prefix.starts_with("---\nkind: ")
                && prefix.lines().count() == 4
                && prefix.lines().nth(2) == Some("---")
                && prefix
                    .lines()
                    .nth(3)
                    .is_some_and(|h| h.starts_with("# ") && h.contains(" | "))
        })
        .map(|(prefix, _)| &first[.."Источник: Рабочие материалы.\n".len() + prefix.len()]);
    let mut numbered = Vec::new();
    let mut offsets = Vec::new();
    for (doc, (_, data)) in parts.iter().enumerate() {
        let mut start = 0;
        if doc > 0 {
            if let Some(prefix) = envelope.filter(|prefix| data.starts_with(*prefix)) {
                start = prefix.len();
                cuts.entry(parts[doc].0.clone())
                    .or_default()
                    .push((0, start));
            }
        }
        for line in data[start..].split_inclusive('\n') {
            numbered.push(format!("{}:{}", numbered.len(), line.trim_end()));
            offsets.push((doc, start, start + line.len()));
            start += line.len();
        }
    }
    let keep = if commands {
        BTreeSet::new()
    } else {
        keep_lines(&numbered)
    };
    for (i, (doc, a, b)) in offsets.into_iter().enumerate() {
        if keep.contains(&i) {
            continue;
        }
        let ranges = cuts.entry(parts[doc].0.clone()).or_default();
        match ranges.last_mut() {
            Some(last) if last.1 == a => last.1 = b,
            _ => ranges.push((a, b)),
        }
    }
}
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
