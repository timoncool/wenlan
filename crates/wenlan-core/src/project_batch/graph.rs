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
    let saved = db.get_entity_detail(&out.id).await?.entity;
    ensure!(
        saved.space.as_deref() == Some(space) && saved.name.to_lowercase() == name.to_lowercase(),
        "entity name or space conflict"
    );
    ids.insert(name.to_owned(), out.id.clone());
    Ok(out.id)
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
    static TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9_]*$").unwrap());
    let value = relation.trim().to_lowercase().replace(['-', ' '], "_");
    let rt = match db.resolve_relation_type(relation).await? {
        Some(rt) => rt,
        None if TYPE.is_match(&value) => value,
        None => anyhow::bail!("unmapped relationship type"),
    };
    let left = entity(db, space, a, ids).await?;
    let right = entity(db, space, b, ids).await?;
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
        if let Err(e) = insert(db, space, source, edge, line, &mut ids).await {
            if e.downcast_ref::<crate::error::WenlanError>()
                .is_some_and(|e| !matches!(e, crate::error::WenlanError::Validation(_)))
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
