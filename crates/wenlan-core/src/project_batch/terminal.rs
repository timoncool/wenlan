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
    // These literals also occur together INSIDE the parser source or in
    // discussions of this format. Only a real line-oriented header counts.
    let has_header = |key: &str| {
        first.lines().any(|l| {
            l.trim_start()
                .trim_start_matches('\u{feff}')
                .starts_with(key)
        })
    };
    let transcript =
        has_header("OpenAI Codex v") && has_header("workdir: ") && has_header("session id: ");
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
    if !commands && keep.is_empty() {
        // Keep the original in the noise review lane: an unrecognized
        // transcript is not an empty document.
        return;
    }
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
