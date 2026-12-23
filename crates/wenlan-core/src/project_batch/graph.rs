//! Native projection of the links already cited in verified Batch pages.
//! Do not run Steep's extraction LLM a second time or resolve identifiers
//! by nearest neighbour. An unadmitted name is a pending edge, not a merge.
use super::knowledge::{link, plain};
use super::*;
use crate::{
    db::{DocEnrichmentQueueEntry, MemoryDB},
    document_enrichment::OkfSourceProfile,
    post_write,
    sources::okf,
};
use wenlan_types::{
    requests::{CreateEntityRequest, CreateRelationRequest},
    WriteSpaceTarget,
};
const EXACT: &str = "wenlan-catalog-exact";
pub(crate) fn compatible_access(a: &str, b: &str) -> bool {
    let access = |verb: &str| matches!(verb, "reads" | "writes" | "updates");
    a != b && access(a) && access(b)
}
#[test]
fn compatible_does_not_mean_interchangeable() {
    assert!(compatible_access("reads", "updates"));
    assert!(compatible_access("writes", "reads"));
    assert!(!compatible_access("writes", "writes"));
    assert!(!compatible_access("updates", "contradicts"));
}
tokio::task_local! { static RECHECKED_SOURCE: String; }
pub(crate) fn is_rechecked_project_source(source: Option<&str>) -> bool {
    RECHECKED_SOURCE
        .try_with(|valid| Some(valid.as_str()) == source)
        .unwrap_or(false)
}
// Controlled software vocabulary. Never promote arbitrary provider strings.
// This exact list also bounds future direct structured outputs.
pub(super) const SOFTWARE: &[&str] = &[
    "uses",
    "depends_on",
    "part_of",
    "created",
    "replaced_by",
    "blocked_by",
    "contradicts",
    "discussed_in",
    "calls",
    "integrates",
    "supports",
    "implements",
    "provides",
    "offers",
    "requires",
    "runs",
    "trains",
    "loads",
    "reads",
    "writes",
    "updates",
    "saves",
    "stores",
    "checks",
    "tests",
    "validates",
    "invalidates",
    "produces",
    "generates",
    "consumes",
    "accepts",
    "returns",
    "sends",
    "receives",
    "downloads",
    "uploads",
    "imports",
    "exports",
    "converts",
    "filters",
    "maps",
    "routes",
    "dispatches",
    "applies",
    "subscribes_to",
    "posts_to",
    "registers",
    "records",
    "notifies",
    "emits",
    "listens_to",
    "triggers",
    "handles",
    "opens",
    "displays",
    "renders",
    "plays",
    "moves",
    "starts",
    "stops",
    "refreshes",
    "enables",
    "disables",
    "configures",
    "is_finetuned_version_of",
    "determines",
    "emphasizes",
    "explores",
    "selects",
    "falls_back_to",
    "builds",
    "installs",
    "exposes",
    "wraps",
    "connects_to",
    "controls",
    "sets",
    "resets",
    "checks_for",
    "contains",
    "includes",
    "defines",
    "initializes",
    "creates",
    "modifies",
    "schedules",
    "cancels",
    "fixes",
    "affects",
    "removes",
    "adds",
    "changes",
    "reports",
    "documents",
    "recommends",
    "prohibits",
];

async fn predicate(db: &MemoryDB, name: &str) -> Result<String> {
    if let Some(existing) = db.resolve_relation_type(name).await? {
        return Ok(existing);
    }
    let value = name.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    ensure!(
        SOFTWARE.contains(&value.as_str()),
        "unreviewed project predicate"
    );
    // Existing aliases always win. Replay also tolerates another import
    // having registered the same reviewed term in the meantime.
    if let Some(existing) = db.resolve_relation_type(&value).await? {
        return Ok(existing);
    }
    if let Err(e) = db
        .promote_vocabulary_canonical("relation", &value, Some("software"))
        .await
    {
        if db.resolve_relation_type(&value).await?.is_none() {
            return Err(e.into());
        }
    }
    db.resolve_relation_type(&value)
        .await?
        .context("missing software vocabulary entry")
}

// Model project-relative scripts and HTTP routes as resources, not bare
// filesystem paths. Retain the path verbatim in the citation and page link.
// Do not admit traversal, local/absolute filesystem paths, URLs, or secrets.
fn resource<'a>(name: &'a str, relation: &str, is_target: bool) -> std::borrow::Cow<'a, str> {
    static SCRIPT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:\.github/)?scripts/(?:[A-Za-z0-9_-]+/)*[A-Za-z0-9_-][A-Za-z0-9_.-]*\.(?:py|sh|ps1|js|ts|mjs|cjs|cmd|bat)$").unwrap()
    });
    static ROUTE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^/(?:v[0-9]+|setup|api)(?:/[a-zA-Z0-9_-]+)+$").unwrap());
    if SCRIPT.is_match(name) {
        return format!("Project script {name}").into();
    }
    if is_target && relation == "posts_to" && ROUTE.is_match(name) {
        return format!("HTTP POST {name}").into();
    }
    name.into()
}
#[test]
fn resource_identity_is_lossless_and_restricted() {
    assert_eq!(
        resource("scripts/check.py", "checks", false),
        "Project script scripts/check.py"
    );
    assert_eq!(
        resource("/api/create", "posts_to", true),
        "HTTP POST /api/create"
    );
    for x in [
        "scripts/../credentials.py",
        "/home/me/.env",
        "/api/foo?q=secret",
        "C:/scripts/test.py",
        "/api/../file",
    ] {
        assert_eq!(resource(x, "posts_to", true), x);
    }
    assert_eq!(
        SOFTWARE.iter().collect::<HashSet<_>>().len(),
        SOFTWARE.len()
    );
}

// A tag alone in an arbitrary Markdown file is not a receipt. Pages::write
// atomically publishes the map after validating the entire OKF directory.
// Cache one generation, not one copy of the full manifest per document.
#[derive(Default)]
struct Receipts {
    generation: Option<(PathBuf, std::time::SystemTime, u64)>,
    hashes: BTreeMap<String, String>,
}
pub(crate) fn check_receipt(root: &Path, id: &str, hash: &str) -> Result<()> {
    static CACHE: LazyLock<std::sync::Mutex<Receipts>> = LazyLock::new(Default::default);
    let file = root
        .parent()
        .context("missing project root")?
        .join("knowledge-map.json");
    let mut cache = CACHE
        .lock()
        .map_err(|_| anyhow::anyhow!("receipt lock poisoned"))?;
    let meta = file.metadata()?;
    let key = (file.clone(), meta.modified()?, meta.len());
    if cache.generation.as_ref() != Some(&key) {
        cache.hashes = read(&file)?;
        cache.generation = Some(key);
    }
    ensure!(
        cache.hashes.get(id).map(String::as_str) == Some(hash),
        "page not in verified project receipt"
    );
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) struct Edge {
    pub subject: String,
    pub predicate: String,
    pub object: String,
    pub state: String,
    pub line_hash: String,
}

async fn entity(
    db: &MemoryDB,
    space: &str,
    name: &str,
    ids: &mut HashMap<String, String>,
) -> Result<String> {
    if let Some(id) = ids.get(name) {
        return Ok(id.to_owned());
    }
    let out = post_write::create_entity(
        db,
        CreateEntityRequest {
            name: name.into(),
            entity_type: "concept".into(),
            space: WriteSpaceTarget::Named(space.to_owned()),
            source_agent: Some(EXACT.into()),
            confidence: None,
        },
        EXACT,
    )
    .await?;
    let (canonical, owner) = db.project_entity_identity(&out.id).await?;
    ensure!(
        owner.as_deref() == Some(space) && canonical.to_lowercase() == name.to_lowercase(),
        "entity name or space conflict"
    );
    ids.insert(name.to_owned(), out.id.clone());
    Ok(out.id)
}

// Require a source-level use of the exact name, not just a substring
// or the fact that the evidence happened to come from a source file.
pub(super) fn implementation_symbol(text: &str, name: &str) -> bool {
    if name.is_empty() { return false; }
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(name).any(|(i, _)| {
        let left = &text[..i];
        let right = &text[i+name.len()..];
        if left.ends_with(ident) || right.starts_with(ident) { return false; }
        let tail = right.trim_start();
        left.ends_with('.') || left.ends_with("::")
            || ["fn ", "const ", "let ", "class ", "struct ", "function ", "var ", "enum "]
                .iter().any(|s| left.ends_with(s))
            || tail.starts_with('(') || tail.starts_with("::") || right.starts_with('.')
            || (name.contains('.') && (tail.starts_with('=') || tail.starts_with(',') || tail.starts_with(')')))
    })
}

async fn insert(
    db: &MemoryDB,
    space: &str,
    source: &str,
    edge: &Edge,
    line: &str,
    ids: &mut HashMap<String, String>,
) -> Result<()> {
    let a = &edge.subject;
    let b = &edge.object;
    let relation = &edge.predicate;
    ensure!(
        a.to_lowercase() != b.to_lowercase()
            && !a.trim().is_empty()
            && !b.trim().is_empty()
            && !relation.trim().is_empty(),
        "malformed edge"
    );
    ensure!(
        matches!(
            edge.state.as_str(),
            "observed" | "implemented" | "release" | "rule"
        ) && line.starts_with(&format!("**{}** · ", edge.state))
            && line.contains(&format!(
                " · {} → {} → {}",
                link("entity", a),
                plain(relation),
                link("entity", b)
            )),
        "edge not in cited line"
    );
    let rt = predicate(db, relation).await?;
    if rt == "calls" && db.product_space(space).await? {
        return Ok(());
    }
    let left = entity(db, space, &resource(a, &rt, false), ids).await?;
    let right = entity(db, space, &resource(b, &rt, true), ids).await?;
    ensure!(left != right, "alias collision");
    post_write::create_relation(
        db,
        CreateRelationRequest {
            from_entity: left.clone(),
            to_entity: right.clone(),
            relation_type: rt.clone(),
            source_agent: Some(EXACT.into()),
            confidence: None,
            explanation: Some(line.into()),
            source_memory_id: Some(source.into()),
            span: None,
            model_version: None,
            prompt_version: None,
            preserve_existing: true,
        },
        EXACT,
    )
    .await?;
    ensure!(
        db.list_relations_between(&left, &right)
            .await?
            .iter()
            .any(|(_, t)| t == &rt),
        "missing directed relation"
    );
    db.link_memory_entities(source, &[left.as_str(), right.as_str()])
        .await?;
    Ok(())
}

/// Use the source Markdown, not the capped digest of an ordinary file.
/// Imports are opt-in (dedicated Batch daemon and generated OKF metadata).
pub(crate) async fn import_project_page(
    db: &MemoryDB,
    source: &str,
    entry: &DocEnrichmentQueueEntry,
    profile: &OkfSourceProfile,
    concept: &okf::OkfConcept,
) -> Result<String> {
    let space = profile
        .space
        .as_deref()
        .context("expected a named project space")?;
    let path = Path::new(&entry.file_path);
    ensure!(
        path.parent() == Some(profile.bundle_root.as_path()),
        "not a flat project page"
    );
    let bytes = tokio::fs::read(path).await?;
    let hash = sha(&bytes);
    ensure!(
        entry.content_hash.as_deref() == Some(hash.as_str()),
        "page changed since queue claim"
    );
    let (check, mut content) =
        okf::parse_concept(&profile.bundle_root, path, std::str::from_utf8(&bytes)?)
            .map_err(anyhow::Error::msg)?;
    ensure!(check == *concept, "changed OKF generation");
    check_receipt(&profile.bundle_root, &concept.concept_id, &hash)?;
    let data = &concept.frontmatter["wenlan_batch"];
    ensure!(data["version"] == 1, "unsupported project format");
    let edges: Vec<Edge> = serde_json::from_value(data["edges"].clone())?;
    if edges.is_empty() {
        return Ok(content);
    }
    let _scope = db.lock_space_writes().await;
    ensure!(
        db.get_memory_space(source).await?.as_deref() == Some(space),
        "project space changed"
    );
    let lines: HashMap<_, _> = content
        .lines()
        .filter_map(|l| l.strip_prefix("- "))
        .map(|l| (sha(l), l))
        .collect();
    let mut ids = HashMap::new();
    let mut pending = vec![];
    for edge in &edges {
        let line = lines
            .get(&edge.line_hash)
            .context("citation not in stored page")?;
        if let Err(e) = RECHECKED_SOURCE
            .scope(
                source.to_owned(),
                insert(db, space, source, edge, line, &mut ids),
            )
            .await
        {
            if e.downcast_ref::<crate::error::WenlanError>()
                .is_some_and(|e| !matches!(e, crate::error::WenlanError::Validation(_))
                    && !matches!(e,crate::error::WenlanError::Conflict(s) if s.starts_with("relation_changed:")))
            {
                return Err(e);
            }
            pending.push(format!(
                "{} → {} → {} ({})",
                plain(&edge.subject),
                plain(&edge.predicate),
                plain(&edge.object),
                plain(&e.to_string())
            ));
        }
    }
    if !pending.is_empty() {
        log::warn!(
            "[project-batch] {} of {} graph edges need review for {}",
            pending.len(),
            edges.len(),
            concept.concept_id
        );
        content += &format!(
            "\n\n## Связи, ожидающие проверки\n\n- {}\n",
            pending.join("\n- ")
        );
    }
    Ok(content)
}
