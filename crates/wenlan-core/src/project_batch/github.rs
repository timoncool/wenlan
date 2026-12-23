//! Offline ingest of pinned public GitHub evidence. Network reads belong to
//! sync-github only. Neither the Batch transport nor a model is used here.
use super::*;
use crate::repo_wiki::{find_gh, github_slug};
use std::collections::BTreeSet;
use std::process::Command;

const GRAPH: &str = r#"query($owner:String!,$name:String!,$endCursor:String){repository(owner:$owner,name:$name){nameWithOwner isPrivate defaultBranchRef{target{oid}} issues{totalCount} releases{totalCount} pullRequests(first:50,after:$endCursor){pageInfo{hasNextPage endCursor} totalCount nodes{number mergedAt mergeCommit{oid} reviews(first:100){totalCount nodes{id authorAssociation submittedAt state body commit{oid}}} closingIssuesReferences(first:100){totalCount nodes{number repository{nameWithOwner}}}}}}}"#;
fn slug(name: &str) -> Result<(&str, &str)> {
    ensure!(
        github_slug(&format!("https://github.com/{name}")).as_deref() == Some(name),
        "expected owner/repository"
    );
    let pair = name.split_once('/').context("expected owner/repository")?;
    for s in [pair.0, pair.1] {
        ensure!(
            !s.starts_with('-')
                && s != "."
                && s != ".."
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
            "invalid github slug"
        );
    }
    Ok(pair)
}

fn api(args: &[&str]) -> Result<V> {
    let raw = Command::new(find_gh().context("GitHub CLI is not installed")?)
        .args(["api", "--hostname", "github.com"])
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env_remove("GH_DEBUG")
        .env_remove("OPENAI_API_KEY")
        .output()?;
    ensure!(raw.status.success(), "GitHub read failed ({})", raw.status);
    Ok(serde_json::from_slice(&raw.stdout)?)
}
fn list(repo: &str, endpoint: &str) -> Result<Vec<V>> {
    let sep = if endpoint.contains('?') { '&' } else { '?' };
    let url = format!("repos/{repo}/{endpoint}{sep}per_page=100");
    let pages = api(&["-X", "GET", "--paginate", "--slurp", &url])
        .with_context(|| format!("fetch {repo}/{endpoint}"))?;
    let mut found = vec![];
    let mut ids = HashSet::new();
    for page in pages.as_array().context("GitHub pages")? {
        for row in page.as_array().context("GitHub page")? {
            let id = row["id"].as_u64().context("GitHub object identity")?;
            ensure!(
                ids.insert(id),
                "duplicate id during pagination of {repo}/{endpoint}; refresh"
            );
            found.push(row.clone())
        }
    }
    Ok(found)
}
#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u32,
    repo: String,
    head: String,
    records: BTreeMap<String, Record>,
}
#[derive(Serialize, Deserialize)]
struct Record {
    kind: String,
    subject: String,
    stamp: String,
    role: String,
    text: String,
}
impl Snapshot {
    fn add(
        &mut self,
        id: String,
        kind: &str,
        subject: &str,
        stamp: &str,
        role: &str,
        body: String,
    ) -> Result<()> {
        ensure!(
            !stamp.is_empty() && !subject.is_empty(),
            "missing GitHub date or subject"
        );
        let record = Record {
            kind: kind.into(),
            subject: subject.into(),
            stamp: stamp.into(),
            role: role.into(),
            text: body,
        };
        ensure!(
            self.records.insert(id, record).is_none(),
            "duplicate github evidence"
        );
        Ok(())
    }
}
fn s(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
fn num(v: &V) -> Result<u64> {
    v.as_u64().filter(|&n| n > 0).context("missing number")
}
fn pages<'a>(v: &'a V, field: &str) -> Result<&'a [V]> {
    let rows = v["nodes"].as_array().context("connection")?;
    ensure!(
        v["totalCount"] == rows.len(),
        "incomplete {field} connection"
    );
    Ok(rows)
}
fn public(v: &V, repo: &str) -> Result<()> {
    ensure!(
        s(&v["nameWithOwner"]).eq_ignore_ascii_case(repo) && v["isPrivate"] == false,
        "repo mismatch or not a public repository"
    );
    Ok(())
}
fn parent_id(repo: &str, url: &str, kind: &str) -> Result<u64> {
    let prefix = format!("https://api.github.com/repos/{repo}/{kind}/");
    let n = url
        .to_ascii_lowercase()
        .strip_prefix(&prefix.to_ascii_lowercase())
        .context("foreign github parent")?
        .parse::<u64>()?;
    ensure!(n != 0, "zero parent");
    Ok(n)
}
fn counts(snapshot: &Snapshot) -> BTreeMap<String, usize> {
    let mut c = BTreeMap::new();
    for r in snapshot.records.values() {
        *c.entry(r.kind.clone()).or_default() += 1;
    }
    c
}
const TIMELINE: &str = r#"query($owner:String!,$name:String!,$endCursor:String){repository(owner:$owner,name:$name){nameWithOwner isPrivate issues(first:50,after:$endCursor){totalCount pageInfo{hasNextPage endCursor} nodes{number timelineItems(first:100,itemTypes:[CLOSED_EVENT,REOPENED_EVENT,MARKED_AS_DUPLICATE_EVENT,UNMARKED_AS_DUPLICATE_EVENT]){totalCount nodes{__typename ... on ClosedEvent{createdAt closer{__typename ... on Commit{oid repository{nameWithOwner}} ... on PullRequest{number repository{nameWithOwner}}}} ... on ReopenedEvent{createdAt} ... on MarkedAsDuplicateEvent{createdAt canonical{... on Issue{number repository{nameWithOwner}} ... on PullRequest{number repository{nameWithOwner}}}} ... on UnmarkedAsDuplicateEvent{createdAt}}}}}}}"#;

fn lifecycle(repo: &str, n: u64, events: &[V]) -> Result<Option<(String, String)>> {
    if events.is_empty() {
        return Ok(None);
    }
    let mut body = format!("{repo} issue #{n}: status history (not proof of a fix or regression)");
    let mut last = String::new();
    for event in events {
        let stamp = s(&event["createdAt"]);
        ensure!(
            !stamp.is_empty() && stamp >= last.as_str(),
            "out-of-order or undated issue history"
        );
        last = stamp.to_owned();
        let action = s(&event["__typename"]);
        ensure!(
            matches!(
                action,
                "ClosedEvent"
                    | "ReopenedEvent"
                    | "MarkedAsDuplicateEvent"
                    | "UnmarkedAsDuplicateEvent"
            ),
            "unexpected issue event"
        );
        body.push_str(&format!("\n{stamp} {action}"));
        for (field, rel) in [("closer", "closed by"), ("canonical", "duplicate of")] {
            let target = &event[field];
            if !target.is_object() {
                continue;
            }
            if !s(&target["repository"]["nameWithOwner"]).eq_ignore_ascii_case(repo) {
                body.push_str(" (external reference withheld)");
                continue;
            }
            if let Some(sha) = target["oid"].as_str() {
                ensure!(
                    crate::code_basis_recheck::is_git_blob_id(sha),
                    "invalid closing commit"
                );
                body.push_str(&format!(" {rel} commit {sha}"));
            } else {
                body.push_str(&format!(" {rel} {repo} #{}", num(&target["number"])?));
            }
        }
    }
    Ok(Some((last, body)))
}
fn add_history(snapshot: &mut Snapshot, expected: &BTreeSet<u64>) -> Result<()> {
    if expected.is_empty() {
        return Ok(());
    }
    let repo = snapshot.repo.clone();
    let (owner, name) = slug(&repo)?;
    let graph = api(&[
        "graphql",
        "--paginate",
        "--slurp",
        "-f",
        &format!("owner={owner}"),
        "-f",
        &format!("name={name}"),
        "-f",
        &format!("query={TIMELINE}"),
    ])?;
    let mut seen = BTreeSet::new();
    for page in graph.as_array().context("timeline pages")? {
        ensure!(page["errors"].is_null(), "partial timeline");
        let v = &page["data"]["repository"];
        public(v, &repo)?;
        ensure!(
            v["issues"]["totalCount"] == expected.len(),
            "issue inventory changed"
        );
        for row in v["issues"]["nodes"].as_array().context("issues")? {
            let n = num(&row["number"])?;
            ensure!(seen.insert(n), "duplicate issue timeline");
            let events = pages(&row["timelineItems"], "issue timeline")?;
            if let Some((stamp, text)) = lifecycle(&repo, n, events)? {
                snapshot.add(
                    format!("timeline/{n}"),
                    "issue-history",
                    &n.to_string(),
                    &stamp,
                    "GITHUB",
                    text,
                )?;
            }
        }
    }
    ensure!(
        &seen == expected,
        "issue timeline identities differ from REST inventory"
    );
    Ok(())
}
fn capture(repo: &str) -> Result<Snapshot> {
    let (owner, name) = slug(repo)?;
    let graph = api(&[
        "graphql",
        "--paginate",
        "--slurp",
        "-f",
        &format!("owner={owner}"),
        "-f",
        &format!("name={name}"),
        "-f",
        &format!("query={GRAPH}"),
    ])?;
    let pageset = graph.as_array().context("graph pages")?;
    let first = &pageset.first().context("empty GH response")?["data"]["repository"];
    public(first, repo)?;
    let mut snapshot = Snapshot {
        version: 1,
        repo: repo.to_owned(),
        head: s(&first["defaultBranchRef"]["target"]["oid"]).into(),
        records: BTreeMap::new(),
    };
    let mut prs = BTreeMap::new();
    for page in pageset {
        ensure!(page["errors"].is_null(), "partial GitHub response");
        let v = &page["data"]["repository"];
        public(v, repo)?;
        ensure!(
            first["pullRequests"]["totalCount"] == v["pullRequests"]["totalCount"]
                && first["issues"]["totalCount"] == v["issues"]["totalCount"],
            "repo changed during sync"
        );
        for pr in v["pullRequests"]["nodes"]
            .as_array()
            .context("pull request nodes")?
        {
            let n = num(&pr["number"])?;
            ensure!(prs.insert(n, pr).is_none(), "duplicate PR");
        }
    }
    ensure!(
        first["pullRequests"]["totalCount"] == prs.len(),
        "missing PRs"
    );
    let mut parents = BTreeSet::new();
    let mut comments = BTreeMap::new();
    let mut issues = 0;
    for row in list(repo, "issues?state=all&sort=created&direction=asc")? {
        let n = num(&row["number"])?;
        let key = n.to_string();
        ensure!(parents.insert(n), "duplicate issue");
        comments.insert(
            n,
            row["comments"].as_u64().context("expected comment count")?,
        );
        let is_pr = row["pull_request"].is_object();
        ensure!(is_pr == prs.contains_key(&n), "issue/PR identity mismatch");
        let kind = if is_pr {
            "pr"
        } else {
            issues += 1;
            "issue"
        };
        let labels = row["labels"]
            .as_array()
            .context("labels")?
            .iter()
            .map(|l| s(&l["name"]))
            .collect::<Vec<_>>()
            .join(", ");
        let mut body = format!(
            "{repo} {kind} #{n}: {}\nstate={} {} created={} updated={} closed={} labels={}\n",
            s(&row["title"]),
            s(&row["state"]),
            s(&row["state_reason"]),
            s(&row["created_at"]),
            s(&row["updated_at"]),
            s(&row["closed_at"]),
            labels
        );
        if let Some(pr) = prs.get(&n) {
            if let Some(merged) = pr["mergedAt"].as_str() {
                body.push_str(&format!(
                    "merged={merged} commit={}\n",
                    s(&pr["mergeCommit"]["oid"])
                ))
            }
            if row["draft"] == true {
                body.push_str("draft pull request\n")
            }
            for linked in pages(&pr["closingIssuesReferences"], "closing issue links")? {
                if s(&linked["repository"]["nameWithOwner"]).eq_ignore_ascii_case(repo) {
                    body.push_str(&format!(
                        "closing reference to {repo} #{}\n",
                        num(&linked["number"])?
                    ));
                }
            }
            if let Ok(reviews) = pages(&pr["reviews"], "reviews") {
                for v in reviews {
                    if v["state"] == "PENDING" {
                        continue;
                    }
                    add_review(
                        &mut snapshot,
                        n,
                        s(&v["id"]),
                        s(&v["submittedAt"]),
                        s(&v["authorAssociation"]),
                        s(&v["state"]),
                        s(&v["commit"]["oid"]),
                        s(&v["body"]),
                    )?;
                }
            } else {
                let reviews = list(repo, &format!("pulls/{n}/reviews"))?;
                ensure!(
                    pr["reviews"]["totalCount"] == reviews.len(),
                    "review pagination mismatch"
                );
                for v in reviews {
                    if v["state"] == "PENDING" {
                        continue;
                    }
                    add_review(
                        &mut snapshot,
                        n,
                        s(&v["node_id"]),
                        s(&v["submitted_at"]),
                        s(&v["author_association"]),
                        s(&v["state"]),
                        s(&v["commit_id"]),
                        s(&v["body"]),
                    )?;
                }
            }
        }
        body.push_str(s(&row["body"]));
        snapshot.add(
            format!("thread/{n}"),
            if row["draft"] == true {
                "pr-draft"
            } else {
                kind
            },
            &key,
            s(&row["created_at"]),
            s(&row["author_association"]),
            body,
        )?;
    }
    ensure!(
        first["issues"]["totalCount"] == issues && parents.len() == issues + prs.len(),
        "issue count mismatch"
    );
    for (kind, endpoint, parent, url) in [
        ("comment", "issues/comments", "issues", "issue_url"),
        (
            "review-comment",
            "pulls/comments",
            "pulls",
            "pull_request_url",
        ),
    ] {
        for row in list(repo, endpoint)? {
            let id = num(&row["id"])?;
            let n = parent_id(repo, s(&row[url]), parent)?;
            ensure!(parents.contains(&n), "orphaned comment");
            let mut body = format!(
                "{repo} #{n} {kind} {} updated={}\n",
                s(&row["created_at"]),
                s(&row["updated_at"])
            );
            if kind == "comment" {
                let left = comments.get_mut(&n).context("comment count")?;
                *left = left
                    .checked_sub(1)
                    .context("source changed during comment pagination")?;
            } else {
                ensure!(prs.contains_key(&n), "review on non-PR");
                body.push_str(&format!(
                    "commit={} path={} line={} reply_to={}\n",
                    s(&row["commit_id"]),
                    s(&row["path"]),
                    row["line"],
                    row["in_reply_to_id"]
                ));
            }
            body.push_str(s(&row["body"]));
            snapshot.add(
                format!("{kind}/{id}"),
                kind,
                &n.to_string(),
                s(&row["created_at"]),
                s(&row["author_association"]),
                body,
            )?;
        }
    }
    ensure!(
        comments.values().all(|n| *n == 0),
        "incomplete comment history"
    );
    add_history(
        &mut snapshot,
        &parents
            .iter()
            .filter(|n| !prs.contains_key(n))
            .copied()
            .collect(),
    )?;
    let releases = list(repo, "releases")?;
    ensure!(
        first["releases"]["totalCount"] == releases.len(),
        "release count mismatch"
    );
    for row in releases {
        if row["draft"] == true {
            continue;
        }
        let tag = s(&row["tag_name"]);
        let stamp = s(&row["published_at"]);
        let body = format!(
            "{repo} release {tag}: {} published={stamp} prerelease={}\n{}",
            s(&row["name"]),
            row["prerelease"],
            s(&row["body"])
        );
        snapshot.add(
            format!("release/{}", num(&row["id"])?),
            "release-note",
            tag,
            stamp,
            "PUBLISHER",
            body,
        )?;
    }
    Ok(snapshot)
}
fn add_review(
    snapshot: &mut Snapshot,
    n: u64,
    id: &str,
    stamp: &str,
    role: &str,
    state: &str,
    commit: &str,
    msg: &str,
) -> Result<()> {
    ensure!(!id.is_empty(), "missing review id");
    let body = format!(
        "{} PR #{n} review {stamp} state={state} commit={commit}\n{msg}",
        snapshot.repo
    );
    snapshot.add(
        format!("review/{id}"),
        "review-report",
        &n.to_string(),
        stamp,
        role,
        body,
    )
}

fn store_capture(dir: &Path, snap: &Snapshot) -> Result<String> {
    let data = serde_json::to_vec(snap)?;
    let hash = sha(&data);
    let file = dir.join(format!("{hash}.json"));
    if !file.exists() {
        let mut tmp = NamedTempFile::new_in(dir)?;
        tmp.write_all(&data)?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(&file)?;
    }
    ensure!(sha(fs::read(file)?) == hash, "corrupt GitHub snapshot");
    Ok(hash)
}
pub fn sync_github(root: &Path, repos: &[String]) -> Result<V> {
    let dir = root.join("github");
    fs::create_dir_all(&dir)?;
    let _g = lock(&dir)?;
    let mut result = BTreeMap::new();
    // GitHub recommends serial pagination to avoid secondary limits. Parsing
    // and exact deduplication of these snapshots is parallel in the planner.
    for repo in repos {
        let snap = capture(repo).with_context(|| format!("read public repository {repo}"))?;
        let hash = store_capture(&dir, &snap)?;
        result.insert(
            repo,
            json!({"sha256":hash,"counts":counts(&snap),"head":snap.head}),
        );
    }
    Ok(json!({"repositories":result,"submitted":0}))
}

pub(super) fn diagnostic(s: &str) -> bool {
    static RAW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?im)^\s*(?:\d\d\d\d-\d\d-\d\d[ T]\d\d:\d\d:\d\d|(?:\[\s*)?(?:TRACE|DEBUG|INFO|WARN|ERROR)\s*\]|Traceback \(most recent call last\)|at [\w.]+\s+\(.*:\d+:\d+\)|File .+, line \d+, in |PS [a-z]:\\|(?:\[\d+/\d+\] )?(?:Building|Linking) (?:CXX|CUDA)|ggml_\w+:|(?:llama|gguf|cuda)_\w+:|`{3}(?:log|console|powershell|shellsession|terminal)\b)|(?i)https?://[^\s]+[?&](?:token|signature|access_token|x-amz-signature)="
    ).unwrap()
    });
    if !RAW.is_match(s) {
        return false;
    }
    // PowerShell repro steps in reports are useful instructions, not
    // necessarily command output. Exempt only a complete, recognisable
    // command-only fence. Recheck the full body for any other diagnostic.
    if !s.contains("```powershell") {
        return true;
    }
    static STEPS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?m)^```powershell\r?\n(?:(?:[ \t]*(?:# [^\r\n]*|\$env:[A-Za-z_]\w*\s*=[^\r\n]*|(?:\.\\|scripts\\)[\w.-]+\.(?:exe|ps1)(?:[ \t]+[^\r\n]*)?)?[ \t]*\r?\n)+)```[ \t]*\r?$"
    ).unwrap()
    });
    RAW.is_match(&STEPS.replace_all(s, ""))
}

type Row = (String, String, Origin);
pub(super) fn load_pins(root: &Path, repo: &str, pins: &[String]) -> Result<Vec<Row>> {
    slug(repo)?;
    ensure!(!pins.is_empty(), "missing GitHub snapshot for {repo}");
    let mut seen = HashSet::new();
    let mut out = vec![];
    for pin in pins {
        ensure!(
            pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid github snapshot"
        );
        let file = root.join("github").join(format!("{pin}.json"));
        let raw = fs::read(file)?;
        ensure!(sha(&raw) == *pin, "GitHub snapshot changed");
        let snap: Snapshot = serde_json::from_slice(&raw)?;
        ensure!(
            snap.version == 1 && snap.repo == repo,
            "wrong repository or schema"
        );
        for (id, r) in snap.records {
            let digest = sha(&r.text);
            if !seen.insert((id.clone(), digest.clone())) {
                continue;
            }
            let (k, key) = id.split_once('/').context("invalid public identity")?;
            let n = &r.subject;
            let link = match k {
                "thread" if r.kind.starts_with("pr") => format!("pull/{n}"),
                "thread" | "timeline" => format!("issues/{n}"),
                "comment" => format!("issues/{n}#issuecomment-{key}"),
                "review-comment" => format!("pull/{n}#discussion_r{key}"),
                "review" => format!("pull/{n}#reviews"),
                "release" => format!("releases/tag/{n}"),
                _ => anyhow::bail!("unexpected github entry"),
            };
            let o = Origin {
                kind: r.kind,
                path: format!("https://github.com/{repo}/{link}"),
                pos: r.subject,
                actor: r.role,
                scope: "history".into(),
                reason: "public-github".into(),
                stamp: r.stamp,
                target: String::new(),
            };
            out.push((digest, r.text, o));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closure_is_not_proof_of_resolution() -> Result<()> {
        let data = json!([
            {"createdAt":"2026-02-01","__typename":"ClosedEvent","closer":{"number":2,"repository":{"nameWithOwner":"demo/music"}}},
            {"createdAt":"2026-02-02","__typename":"ReopenedEvent"},
            {"createdAt":"2026-02-03","__typename":"MarkedAsDuplicateEvent","canonical":{"number":85,"repository":{"nameWithOwner":"demo/other"}}}
        ]);
        let (stamp, text) = lifecycle("demo/music", 1, data.as_array().unwrap())?.unwrap();
        assert_eq!(stamp, "2026-02-03");
        assert!(
            text.contains("closed by demo/music #2")
                && text.contains("ReopenedEvent")
                && !text.contains("#85")
                && !text.contains("demo/other")
        );
        Ok(())
    }
    #[test]
    fn public_scope_and_parent_match_are_exact() -> Result<()> {
        assert!(slug("team/code").is_ok());
        for bad in [
            "team/code/extra",
            "team/..",
            "team/repo?x",
            "-X/a",
            "https://host/p",
        ] {
            assert!(slug(bad).is_err())
        }
        assert!(public(
            &json!({"nameWithOwner":"team/code","isPrivate":true}),
            "team/code"
        )
        .is_err());
        assert_eq!(
            parent_id(
                "team/code",
                "https://api.github.com/repos/team/code/issues/13",
                "issues"
            )?,
            13
        );
        assert!(parent_id(
            "team/code",
            "https://api.github.com/repos/team/app/issues/13",
            "issues"
        )
        .is_err());
        assert!(pages(&json!({"totalCount":101,"nodes":[]}), "reviews").is_err());
        assert!(diagnostic("report\n2026-12-21 22:43:50 [debug] RAW"));
        assert!(!diagnostic(
            "steps\n```powershell\n$env:OPTION = 1\n.\\Music.exe\n```"
        ));
        assert!(diagnostic(
            "steps\n```powershell\n$env:OPTION = 1\nstdout\n```"
        ));
        assert!(diagnostic(
            "steps\n```powershell\n$env:OPTION = 1\n```\n[DEBUG] more"
        ));
        assert!(!diagnostic(
            "published=2026-12-21T22:43:50Z\nsee logs in Settings"
        ));
        Ok(())
    }
    #[tokio::test]
    async fn immutable_public_records_reuse_but_distinguish_repositories() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let dir = root.join("github");
        fs::create_dir(&dir)?;
        let mut snap = Snapshot {
            repo: "team/music".into(),
            version: 1,
            head: "".into(),
            records: BTreeMap::new(),
        };
        snap.add(
            "thread/12".into(),
            "issue",
            "12",
            "2026-12-20",
            "NONE",
            "team/music issue #12: MIDI import".into(),
        )?;
        let a = store_capture(&dir, &snap)?;
        snap.records
            .get_mut("thread/12")
            .unwrap()
            .text
            .push_str("\nstate=closed");
        let b = store_capture(&dir, &snap)?;
        let all = load_pins(root, "team/music", &[a.clone(), a.clone(), b.clone()])?;
        assert_eq!(all.len(), 2);
        assert!(load_pins(root, "team/code", std::slice::from_ref(&a)).is_err());
        save(
            &root.join("project.json"),
            &json!({"name":"Studio","github":{"team/music":[a,b.clone()]},
            "roots":"/team/music/","anchors":"Music","other_topics":"Other Studio","request_tokens":256,"packet_tokens":1000}),
        )?;
        let plan = prepare(root, false).await?;
        assert_eq!(plan["documents"], 2);
        assert_eq!(verify(root).await?, plan);
        fs::write(dir.join(format!("{b}.json")), b"changed")?;
        assert!(verify(root).await.is_err());
        Ok(())
    }
}
