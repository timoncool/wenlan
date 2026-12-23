//! Regular, ordered, paid requests for exactly one packet, verification between POSTs.
//! The transport cursor is not the acceptance cursor. Never advance on a rejected reply.
use super::*;

pub(super) fn literal_import(src: &V, i: usize) -> Option<V> {
    static IMPORT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^import[ \t]+(?:type[ \t]+)?(?:[a-zA-Z_$][a-zA-Z_$0-9]*(?:[ \t]*,[ \t]*)?)?(?:\{[a-zA-Z_$0-9, \t]+\}|\*[ \t]+as[ \t]+[a-zA-Z_$][a-zA-Z_$0-9]*)?[ \t]+from[ \t]+(?:'[-@:~a-zA-Z0-9_./]+'|"[-@:~a-zA-Z0-9_./]+");?$"#).unwrap()
    });
    let text = src["text"].as_str()?.trim();
    if !matches!(src["kind"].as_str(), Some("code" | "test"))
        || src["role"] != "source"
        || text.is_empty()
        || !text.lines().all(|s| IMPORT.is_match(s.trim()))
    {
        return None;
    }
    let literal = text.lines().map(str::trim).collect::<Vec<_>>().join(" ");
    let context = if src["kind"] == "test" {
        "В тесте"
    } else {
        "В исходном коде"
    };
    Some(
        json!({"state":"observed","topic":"Импорт модуля","claim":format!("{context} указан импорт: {literal}"),"edges":[],"evidence":[{"part":i+1,"quote":text}]}),
    )
}

pub(super) fn outbound(src: &[V]) -> Result<()> {
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)<tool_result|[a-z]:\\users\\[^<>]+|[A-Z0-9_.%+-]+@[A-Z0-9.-]+\.[a-z]{2,}\b|\bsk-[a-z\d_-]{24,}|\bgh[pou]_\w{25,}|\bhf_\w{25,}|[0-9]{8,12}:[\w-]{32,}|github_pat_").unwrap()
    });
    for (i, s) in src.iter().enumerate() {
        let t = s["text"].as_str().context("source text")?;
        ensure!(
            !input::unsafe_text(t) && !PRIVATE.is_match(t),
            "outbound privacy gate: part {}",
            i + 1
        );
    }
    Ok(())
}

fn screened(dir: &Path, tip: &str) -> Result<()> {
    let check: V = read(&dir.join(format!("{tip}.checked")))?;
    let req: V = read(&dir.join(format!("{tip}.request")))?;
    screen(&check, &req)
}
pub(super) fn screen(check: &V, req: &V) -> Result<()> {
    let slots: V = serde_json::from_str(
        req["body"]["input"]
            .as_str()
            .context("missing bound request")?,
    )?;
    for fact in check["knowledge"]["items"]
        .as_array()
        .context("missing claims")?
    {
        let part = contract::index(
            &fact["evidence"][0],
            slots.as_object().context("bad slots")?.len(),
        )?;
        let slot = &slots[slot(part)];
        let file = slot["file"].as_str().unwrap_or("");
        if slot["kind"] == "test" || file.contains(".test.") || file.contains(".spec.") {
            ensure!(
                !matches!(fact["state"].as_str(), Some("implemented" | "release")),
                "test presented as product"
            );
        }
    }
    Ok(())
}

/// A single OS lease for all primary transports. Hold the same runner
/// lock across the whole range, not across unrelated local DB/repair work.
/// Legacy one-packet runners and interactive requests use this lock too.
pub struct PrimaryRunner {
    root: PathBuf,
    _runner: fs::File,
}
impl PrimaryRunner {
    pub fn acquire(root: &Path) -> Result<Self> {
        Ok(Self {
            root: root.to_owned(),
            _runner: lock(&root.join("direct").join("runner"))?,
        })
    }
}

#[test]
fn primary_lease_excludes_single_calls_and_releases_before_publication() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let _publisher = ProjectWriter::exclusive(root)?;
    let first = PrimaryRunner::acquire(root)?;
    assert!(PrimaryRunner::acquire(root).is_err());
    assert!(lock(&root.join("direct/runner")).is_err());
    drop(first);
    let _next = PrimaryRunner::acquire(root)?;
    Ok(())
}

pub async fn run_direct(
    root: &Path,
    ordinal: usize,
    key: &Path,
    through: &str,
    budget: usize,
    parallel: usize,
    stream: Option<StreamWindow>,
) -> Result<V> {
    let mut runner = PrimaryRunner::acquire(root)?;
    runner
        .run_packet(ordinal, key, through, budget, parallel, stream)
        .await
}

impl PrimaryRunner {
    pub async fn run_packet(
        &mut self,
        ordinal: usize,
        key: &Path,
        through: &str,
        budget: usize,
        parallel: usize,
        stream: Option<StreamWindow>,
    ) -> Result<V> {
        let root = self.root.as_path();
        let dir = root.join("direct");
        let mut tip = through.to_owned();
        ensure!(hash_id(&json!(tip))? == through, "invalid starting receipt");
        let mut calls = 0;
        if let Some(flow) = stream {
            // The pre-stream checkpoint remains immutable. It is not a completion
            // counter for any requests made by this window.
            screened(&dir, &tip)?;
            accept_direct(root, &tip, &[], &[])?;
            return respond_ordered(
                root,
                ordinal,
                Some(key),
                None,
                Some(&tip),
                false,
                None,
                budget,
                parallel,
                Some(flow),
            )
            .await;
        }
        loop {
            let started = std::time::Instant::now();
            screened(&dir, &tip)?;
            let summary = accept_direct(root, &tip, &[], &[])?;
            let inspect_ms = started.elapsed().as_millis();
            let preview =
                respond(root, ordinal, None, None, Some(&tip), false, None, budget).await?;
            if preview["finished_transport"] == true {
                return Ok(
                    json!({"packet":ordinal,"accepted":summary,"calls":calls,"complete":true}),
                );
            }
            let meta = &preview["metadata"];
            ensure!(
                meta["after"] == tip && meta["packet"] == ordinal && preview["sent"] == 0,
                "lost ownership"
            );
            let expected = hash_id(&preview["preflight"])?;
            let check_ms = started.elapsed().as_millis();
            eprintln!(
                "{}",
                json!({"packet":ordinal,"accepted":summary["parts"],"claims":summary["claims"],"held":summary["held_edges"],"verify_ms":inspect_ms,"prepare_ms":check_ms-inspect_ms,"first":meta["first"],"end":meta["end"]})
            );
            let response = respond_ordered(
                root,
                ordinal,
                Some(key),
                Some(expected),
                Some(&tip),
                false,
                None,
                budget,
                parallel,
                None,
            )
            .await?;
            ensure!(
                response["received"] == expected && response["processed"] == meta["end"],
                "check response before continuing"
            );
            calls += 1;
            tip = expected.to_owned();
            eprintln!(
                "{}",
                json!({"received_through":response["processed"],"cycle_ms":started.elapsed().as_millis(),"receipt":tip,"input":response["summary"]["input"],"output":response["summary"]["output"],"checks":response["summary"]["counts"]})
            );
        }
    }
}

#[test]
fn isolated_import_is_a_literal_not_a_skip_or_inferred_usage() {
    let mut s = json!({"role":"source","kind":"code","text":"import A, { B, C } from 'lib';\n"});
    let value = literal_import(&s, 0).unwrap();
    assert_eq!(value["state"], "observed");
    assert_eq!(value["edges"], json!([]));
    assert!(contract::check_item(&[s.clone()], &value).is_ok());
    s["text"] = json!("import A from 'lib';\nimport { B, type C } from './a';");
    let multi = literal_import(&s, 0).unwrap();
    assert_eq!(multi["evidence"][0]["quote"], s["text"]);
    let node = json!({"role":"source","kind":"test","text":"import { test } from 'node:test';"});
    assert!(literal_import(&node, 0).is_some());
    s["kind"] = json!("test");
    assert!(literal_import(&s, 0).unwrap()["claim"]
        .as_str()
        .unwrap()
        .starts_with("В тесте "));
    assert!(contract::check_item(&[s.clone()], &multi).is_ok());
    s["text"] = json!("import A from 'lib';\ncall();");
    assert!(literal_import(&s, 0).is_none());
    s["text"] = json!("import A from 'lib';");
    s["role"] = json!("assistant");
    assert!(literal_import(&s, 0).is_none());
}
#[test]
fn preflight_rejects_user_paths_and_emails() {
    for t in [r"C:\Users\private\a", "a@example.test", "<tool_result>"] {
        assert!(outbound(&[json!({"text":t})]).is_err());
    }
}
