//! Local end-to-end retrieval probes. References stay on the evaluator side.
//! A match is evidence for inspection, not a verdict on answer correctness.
use super::*;
use std::time::Instant;

// Evidence locators identify the source, not the answer. In particular a
// digit in a generated page ID must not satisfy a numerical assertion.
fn without_locators(text: &str) -> std::borrow::Cow<'_, str> {
    static LINK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?m) \(wenlan://[^\s()]+\)\r?$").unwrap()
    });
    LINK.replace_all(text, "")
}

#[test]
fn locator_digits_are_not_facts() {
    let body = "- first (wenlan://page/src_333)\n- second (wenlan://memory/313)";
    assert_eq!(without_locators(body), "- first\n- second");
    assert_eq!(without_locators("3 seconds (wenlan://page/abc)"), "3 seconds");
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    prompt: String,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    expect: Vec<String>,
    #[serde(default)]
    forbidden: Vec<String>,
    #[serde(default)]
    unrelated: bool,
}

pub async fn probe<F, Fut>(root: &Path, suite: &Path, fetch: F) -> Result<V>
where
    F: Fn(String) -> Fut + Clone + Send + 'static,
    Fut: std::future::Future<Output = Result<String>> + Send + 'static,
{
    let cases: Vec<Case> = read(suite)?;
    ensure!(!cases.is_empty(), "no cases");
    let mut ids = HashSet::new();
    let mut work = vec![];
    for c in cases {
        ensure!(
            !c.id.is_empty()
                && c.id
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
                && ids.insert(c.id.clone()),
            "invalid or repeated probe identifier"
        );
        ensure!(
            c.unrelated == c.expect.is_empty()
                && !c.prompt.trim().is_empty()
                && !input::unsafe_text(&c.prompt),
            "invalid probe"
        );
        let checks = regex::RegexSet::new(&c.expect)?;
        let forbidden = regex::RegexSet::new(&c.forbidden)?;
        ensure!(
            !checks.is_match("") && !forbidden.is_match(""),
            "empty match in probe"
        );
        work.push((c, checks, forbidden));
    }
    let mut pending = tokio::task::JoinSet::new();
    let max = std::thread::available_parallelism().map_or(1, usize::from);
    let mut rows = BTreeMap::new();
    let mut work = work.into_iter();
    let start = Instant::now();
    let mut scored = 0;
    let mut routed = 0;
    let mut found = 0;
    let mut times = vec![];
    loop {
        while pending.len() < max {
            let Some((c, checks, forbidden)) = work.next() else {
                break;
            };
            let root = root.to_owned();
            let fetch = fetch.clone();
            pending.spawn(async move {
                let clock = Instant::now();
                let matched = matches_prompt(&root, &c.cwd, &c.prompt)?;
                let resp = if matched {
                    fetch(c.prompt).await
                } else {
                    Ok(String::new())
                };
                let ms = clock.elapsed().as_millis();
                let error = resp.is_err();
                let text = resp.unwrap_or_default();
                let has_context = !text.trim().is_empty();
                let hit = checks.matches(&without_locators(&text));
                let missing = (0..checks.len())
                    .filter(|&i| !hit.matched(i))
                    .collect::<Vec<_>>();
                let bad = forbidden.matches(&text).into_iter().collect::<Vec<_>>();
                let ok = !error
                    && if c.unrelated {
                        !matched && !has_context
                    } else {
                        matched && has_context && missing.is_empty() && bad.is_empty()
                    };
                let row = json!({"route":matched,"context":has_context,"ms":ms,"unavailable":error,
                    "missing":missing,"forbidden":bad,"matched_criteria":ok});
                Ok::<_, anyhow::Error>((c.id, row, ok, matched, has_context, ms))
            });
        }
        let Some(res) = pending.join_next().await else {
            break;
        };
        let (id, row, ok, matched, has_context, ms) = res??;
        if matched {
            times.push(ms);
        }
        scored += usize::from(ok);
        routed += usize::from(matched);
        found += usize::from(has_context);
        rows.insert(id, row);
    }
    times.sort_unstable();
    let pct = |p: usize| times.get((times.len() * p).div_ceil(100).saturating_sub(1));
    Ok(
        json!({"cases":rows.len(),"routed":routed,"context_returned":found,"matched_criteria":scored,
        "elapsed_ms":start.elapsed().as_millis(),"p50_ms":pct(50),"p95_ms":pct(95),"results":rows}),
    )
}

#[tokio::test]
async fn references_do_not_reach_retrieval_or_report() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    save(
        &root.join("project.json"),
        &json!({"name":"Wenlan","roots":"/repo","anchors":"Wenlan","other_topics":"elsewhere","packet_tokens":600,"request_tokens":300}),
    )?;
    let suite = root.join("probes.json");
    save(
        &suite,
        &json!([
            {"id":"expected","prompt":"Wenlan","expect":["KEEP_SECRET_REFERENCE"]},
            {"id":"negative","prompt":"elsewhere","unrelated":true},
            {"id":"miss","prompt":"Wenlan","expect":["absent"]}
        ]),
    )?;
    let report = probe(root, &suite, |p| async move {
        assert_eq!(p, "Wenlan");
        Ok("KEEP_SECRET_REFERENCE".into())
    })
    .await?;
    assert_eq!(report["matched_criteria"], 2);
    assert_eq!(report["routed"], 2);
    assert!(!report.to_string().contains("KEEP_SECRET_REFERENCE"));
    Ok(())
}
