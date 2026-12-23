//! Project-scale knowledge extraction. No provider access while preparing or verifying.
use anyhow::{ensure, Context, Result};
use rayon::prelude::*;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as V};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::LazyLock,
};
use tempfile::NamedTempFile;
mod acceptance;
mod contract;
pub use acceptance::probe;
mod coverage;
mod trace;
pub use trace::{recovery_plan, trace};
mod source_audit;
pub use source_audit::audit_chats;
mod context_scope;
mod diagnostics;
mod direct;
pub use direct::{accept_direct, respond, run_direct, PrimaryRunner, StreamWindow};
mod github;
mod graph;
#[cfg(any(test,feature="project-call-audit"))]
mod call_audit;
#[cfg(any(test,feature="project-call-audit"))]
pub use call_audit::audit_calls;
pub use github::sync_github;
mod input;
pub(crate) use graph::{
    check_receipt, compatible_access, import_project_page, is_rechecked_project_source,
};
pub use input::audit_holds;
pub(crate) const PAGE_AGENT: &str = "wenlan-batch";
mod issue_forms;
mod knowledge;
pub(crate) use knowledge::documented_relation;
pub use direct::stream::repair::{audit_repairs, correct, correct_limited};
pub use direct::stream::{Sliding, Verified};
pub use knowledge::{materialize, ProjectWriter};
mod pinned;
mod plan;
mod provider;
mod review;
pub use review::review;
#[cfg(test)]
mod tests;
pub use plan::{delta, prepare, stage, verify};
pub use provider::{adopt, advance, status, wait_for_wave};

fn sha(s: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(s.as_ref()))
}
fn read<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T> {
    Ok(serde_json::from_reader(BufReader::new(
        fs::File::open(p).with_context(|| format!("open {}", p.display()))?,
    ))?)
}
fn save(p: &Path, v: &impl Serialize) -> Result<()> {
    ensure!(!trace::read_only(), "trace cannot create a missing receipt");
    let mut f = NamedTempFile::new_in(p.parent().context("no parent")?)?;
    {
        let mut w = BufWriter::new(&mut f);
        serde_json::to_writer(&mut w, v)?;
        w.flush()?;
    }
    f.as_file().sync_all()?;
    f.persist(p)?;
    Ok(())
}
fn lock(root: &Path) -> Result<fs::File> {
    fs::create_dir_all(root)?;
    let f = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("project.lock"))?;
    fs2::FileExt::try_lock_exclusive(&f).context("another Wenlan batch operation is running")?;
    Ok(f)
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    name: String,
    /// Include provenance held in edit metadata. Older snapshots remain reproducible.
    #[serde(default)]
    edit_targets: bool,
    /// Recover independently scoped turns from annotated Codex envelopes.
    /// The original document remains in the ledger, including mixed records.
    #[serde(default)]
    structured_turns: bool,
    /// Distinguish public source identifiers from values. Legacy profiles keep their original ledger.
    #[serde(default)]
    source_symbols: bool,
    /// Explicit paths for structured measurements and comparison results, not raw logs.
    #[serde(default)]
    research_evidence: String,
    /// Preserve mixed parents and recover complete independently scoped sections.
    #[serde(default)]
    structured_documents: bool,
    /// Reviewed public cross-references in individual releases or fork
    /// subjects. Never approve the parent, a whole topic or another version.
    #[serde(default)]
    reviewed_references: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    snapshot: Option<PathBuf>,
    #[serde(default)]
    sources: Vec<Source>,
    #[serde(default)]
    git_trees: Vec<Pin>,
    /// Local, immutable, public repository snapshots. History is append-only.
    #[serde(default)]
    github: BTreeMap<String, Vec<String>>,
    /// Complete, project-specific logger tags, not a keyword denylist.
    #[serde(default)]
    engine_log_tags: Vec<String>,
    /// Disambiguate shared model names in otherwise foreign transcripts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context_identity: Option<context_scope::Identity>,
    /// Project-owned notes outside a dedicated source root (e.g. a shared memory directory).
    #[serde(default)]
    memory_paths: String,
    /// Positive attribution for local-only discovery. Never an implicit upload grant.
    roots: String,
    anchors: String,
    other_topics: String,
    #[serde(default)]
    trusted_records: String,
    #[serde(default)]
    local_only: String,
    /// Safe public component name -> matcher used only on local paths.
    #[serde(default)]
    labels: BTreeMap<String, String>,
    packet_tokens: usize,
    request_tokens: usize,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    path: PathBuf,
    revision: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    path: PathBuf,
    kind: String,
    #[serde(default)]
    mixed: bool,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Origin {
    kind: String,
    path: String,
    pos: String,
    stamp: String,
    actor: String,
    scope: String,
    reason: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    target: String,
}
struct Document {
    digest: String,
    text: String,
    origins: Vec<Origin>,
}
#[derive(Serialize, Deserialize)]
struct Entry {
    hash: String,
    bytes: usize,
    origins: Vec<Origin>,
    decision: String,
    clean: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    diagnostic_ranges: Option<diagnostics::Receipt>,
    size: usize,
    recipe: Vec<[usize; 3]>,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct Part {
    doc: usize,
    start: usize,
    end: usize,
}
#[derive(Serialize, Deserialize)]
struct Request {
    key: String,
    tokens: usize,
    parts: Vec<Part>,
}
#[derive(Serialize, Deserialize)]
struct Packet {
    digest: String,
    tokens: usize,
    bytes: usize,
    requests: Vec<Request>,
}
#[derive(Serialize, Deserialize)]
struct Manifest {
    project: String,
    fingerprint: String,
    ledger: String,
    packets: Vec<Packet>,
    stats: V,
}
fn packet_path(root: &Path, hash: &str) -> PathBuf {
    root.join(format!("{hash}.jsonl"))
}
/// Resolve only a declared project topic or a project checkout. This
/// runs per prompt. Do not read the corpus, ledger, or provider key here.
pub fn matches_prompt(root: &Path, cwd: &str, prompt: &str) -> Result<bool> {
    if prompt.trim().is_empty() || input::unsafe_text(prompt) {
        return Ok(false);
    }
    let path = root.join("queue.json");
    let queue: V = if path.exists() { read(&path)? } else { V::Null };
    let project: Project = if let Some(profile) = queue["recall_profile"].as_str() {
        ensure!(
            profile.len() == 64 && profile.bytes().all(|b| b.is_ascii_hexdigit()),
            "bad recall profile"
        );
        let cfg = fs::read(root.join(format!("{profile}.profile")))?;
        ensure!(sha(&cfg) == profile, "changed recall profile");
        serde_json::from_slice(&cfg)?
    } else {
        read(&root.join("project.json"))?
    };
    let anchors = Regex::new(&project.anchors)?;
    let roots = Regex::new(&project.roots)?;
    let other = Regex::new(&project.other_topics)?;
    ensure!(
        !anchors.is_match("") && !roots.is_match(""),
        "empty project matcher"
    );
    let cwd = format!("{}/", cwd.replace('\\', "/").trim_end_matches('/'));
    Ok(anchors.is_match(prompt) || (roots.is_match(&cwd) && !other.is_match(prompt)))
}
fn load(root: &Path) -> Result<Manifest> {
    let m: Manifest = read(&root.join("plan.json"))?;
    ensure!(
        m.fingerprint == sha(fs::read(root.join("project.json"))?),
        "project changed; prepare again"
    );
    ensure!(
        m.ledger == sha(fs::read(root.join("ledger.jsonl"))?),
        "ledger changed"
    );
    Ok(m)
}
fn projection(root: &Path, digest: &str) -> Result<(Manifest, PathBuf)> {
    ensure!(
        digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid projection id"
    );
    let raw = fs::read(root.join(format!("{digest}.projection")))?;
    ensure!(sha(&raw) == digest, "projection modified");
    let m: Manifest = serde_json::from_slice(&raw)?;
    ensure!(
        m.stats["base"] == sha(fs::read(root.join("plan.json"))?),
        "wrong base plan"
    );
    ensure!(
        m.ledger.len() == 64 && m.ledger.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid ledger id"
    );
    let ledger = root.join(format!("{}.ledger", m.ledger));
    ensure!(
        sha(fs::read(&ledger)?) == m.ledger,
        "projection ledger changed"
    );
    ensure!(
        m.fingerprint.len() == 64 && m.fingerprint.bytes().all(|b| b.is_ascii_hexdigit()),
        "bad profile digest"
    );
    let frozen = root.join(format!("{}.profile", m.fingerprint));
    let profile = root.join("delta/project.json");
    ensure!(
        m.fingerprint
            == sha(fs::read(if frozen.exists() {
                frozen
            } else if profile.exists() {
                profile
            } else {
                root.join("project.json")
            })?),
        "projection profile changed"
    );
    Ok((m, ledger))
}
fn frozen_profile(root: &Path, m: &Manifest) -> Result<Project> {
    ensure!(
        m.fingerprint.len() == 64 && m.fingerprint.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid project fingerprint"
    );
    for f in [
        root.join(format!("{}.profile", m.fingerprint)),
        root.join("delta/project.json"),
        root.join("project.json"),
    ] {
        if f.exists() {
            let bytes = fs::read(f)?;
            if sha(&bytes) == m.fingerprint {
                return Ok(serde_json::from_slice(&bytes)?);
            }
        }
    }
    anyhow::bail!("matching project settings not found")
}
fn active(root: &Path) -> Result<(Manifest, PathBuf)> {
    let q = queue_snapshot(root)?;
    if let Some(id) = q["projection"].as_str() {
        projection(root, id)
    } else {
        Ok((load(root)?, root.join("ledger.jsonl")))
    }
}

// A freshly verified project needs no Batch API job to use Responses.
fn queue_snapshot(root: &Path) -> Result<V> {
    let path = root.join("queue.json");
    if path.exists() {
        return read(&path);
    }
    let id = sha(fs::read(root.join("plan.json"))?);
    ensure!(
        read::<V>(&root.join("verified.json"))?["sha"] == id,
        "verify the prepared sources first"
    );
    Ok(json!({"plan":id,"jobs":{}}))
}
