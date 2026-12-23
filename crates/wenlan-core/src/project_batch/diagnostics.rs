//! Cut only individually identifiable diagnostic lines in prose sources.
//! Preserve the source digest, masked preimage, byte ranges and line hashes.
//! A code fence by itself is NOT evidence of terminal output.
use super::*;
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};

#[derive(Serialize, Deserialize)]
pub(super) struct Receipt {
    before: String,
    before_masked: String,
    ranges: Vec<(usize, usize, String)>,
}
impl Receipt {
    pub(super) fn matches(&self, h: &str) -> bool {
        !self.ranges.is_empty() && (h == self.before || h == self.before_masked)
    }
}
pub(super) struct Filter {
    tags: HashSet<String>,
}
impl Filter {
    pub(super) fn new(tags: &[String]) -> Result<Self> {
        ensure!(
            tags.iter().all(|t| !t.is_empty()
                && t.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))),
            "invalid logger tag"
        );
        Ok(Self {
            tags: tags.iter().cloned().collect(),
        })
    }
    fn tagged(&self, line: &str) -> bool {
        line.trim_start()
            .strip_prefix('[')
            .and_then(|s| s.split_once(']'))
            .is_some_and(|(name, rest)| {
                self.tags.contains(name) && rest.starts_with([' ', '\t']) && !rest.trim().is_empty()
            })
    }
    fn clean(&self, txt: &mut String) -> Option<Receipt> {
        if self.tags.is_empty() || !txt.contains('[') {
            return None;
        }
        let mut protected = Vec::new();
        if txt.contains('\x60') || txt.contains("~~~") {
            for (ev, span) in Parser::new(txt).into_offset_iter() {
                if let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang))) = ev {
                    if !matches!(
                        lang.trim(),
                        "text"
                            | "log"
                            | "console"
                            | "shell"
                            | "powershell"
                            | "bash"
                            | "sh"
                            | "shellsession"
                            | "terminal"
                            | ""
                    ) {
                        protected.push(span);
                    }
                }
            }
        }
        let mut cuts: Vec<(usize, usize)> = vec![];
        let mut at = 0;
        for line in txt.split_inclusive('\n') {
            let end = at + line.len();
            if self.tagged(line) && !protected.iter().any(|s| s.contains(&at)) {
                if let Some(t) = cuts.last_mut().filter(|r| r.1 == at) {
                    t.1 = end
                } else {
                    cuts.push((at, end))
                }
            }
            at = end;
        }
        if cuts.is_empty() {
            return None;
        }
        let mut masked = txt.clone();
        plan::redact_transfer(&mut masked);
        let mut out = String::with_capacity(txt.len());
        let mut ranges = Vec::new();
        let mut at = 0;
        for (start, end) in cuts {
            ranges.push((start, end, sha(&txt[start..end])));
            out.push_str(&txt[at..start]);
            out.push_str("[diagnostic output retained locally]\n");
            at = end;
        }
        out.push_str(&txt[at..]);
        let before = sha(&txt);
        *txt = out;
        Some(Receipt {
            before,
            before_masked: sha(masked),
            ranges,
        })
    }
    pub(super) fn project(&self, e: &mut Entry, t: &mut String) {
        if e.decision != "ready" {
            return;
        }
        let gh = e.origins.iter().any(|o| o.reason == "public-github");
        if !self.tags.is_empty()
            && e.origins.iter().all(|o| {
                matches!(
                    o.kind.as_str(),
                    "issue"
                        | "comment"
                        | "pr"
                        | "pr-draft"
                        | "review-comment"
                        | "review-report"
                        | "codex"
                        | "legacy-chat"
                        | "claude"
                        | "claude-export"
                        | "rust-supplement"
                        | "codex-projection"
                        | "research"
                        | "qa-source"
                )
            })
        {
            if let Some(receipt) = self.clean(t) {
                if t.trim() == "[diagnostic output retained locally]" {
                    e.decision = "local:diagnostic".into();
                }
                e.diagnostic_ranges = Some(receipt);
                e.clean = sha(&t);
                e.size = t.len();
            }
        }
        if gh && !e.origins.iter().all(|o| o.kind == "issue-history") && github::diagnostic(t) {
            e.decision = "hold:noise".into()
        }
    }
}
#[test]
fn individual_lines_do_not_swallow_explanations_or_program_examples() -> Result<()> {
    let p = Filter::new(&["AR".into(), "NAR".into()])?;
    let ticks = "\x60\x60\x60";
    let source=format!("Мелодия\n{ticks}text\n[AR] 0/7\r\n[NAR] 1/10\nПояснение\n{ticks}\n[P1] review\n{ticks}rust\n[AR] = 123\n{ticks}\nЕсли отключить, работает.");
    let mut text = source.clone();
    let receipt = p.clean(&mut text).unwrap();
    assert_eq!(receipt.ranges.len(), 1);
    let (a, b, h) = &receipt.ranges[0];
    assert_eq!(&source[*a..*b], "[AR] 0/7\r\n[NAR] 1/10\n");
    assert_eq!(h, &sha(&source[*a..*b]));
    assert_eq!(
        text.replace("[diagnostic output retained locally]\n", &source[*a..*b]),
        source
    );
    assert!(p.clean(&mut text).is_none());
    assert!(receipt.matches(&sha(source)));
    Ok(())
}
