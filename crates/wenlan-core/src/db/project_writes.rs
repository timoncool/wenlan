// SPDX-License-Identifier: Apache-2.0
//! Group commit only for the dedicated project import. A task-local scope
//! identifies a *specific* database. Ordinary writes, other databases, and
//! workers spawned by the writer never inherit this routing.
use super::{commit_or_rollback, MemoryDB, RawDocument, WenlanError};
use crate::synthesis::wikilinks::Wikilink;
use std::{
    future::Future,
    sync::{Arc, Weak},
};
use tokio::sync::{mpsc, oneshot};

type Done = Result<(), WenlanError>;
type Ack = oneshot::Sender<Done>;
type Conn = libsql::Connection;
pub(super) const LOOKUP_SQL: &str = "WITH keys(k) AS MATERIALIZED (
    SELECT ?2 UNION SELECT id FROM memories WHERE source=?1 AND source_id=?2
), hits(page_id) AS (
    SELECT e.src_id FROM edges e
    WHERE e.dst_id IN (SELECT k FROM keys) AND e.edge_type='cites'
      AND e.valid_until IS NULL AND e.dst_kind='memory'
    UNION
    SELECT page_id FROM project_page_sources_v1
    WHERE source_key IN (SELECT k FROM keys)
)
SELECT p.id FROM hits h CROSS JOIN pages p ON p.id=h.page_id
WHERE EXISTS (SELECT 1 FROM memories WHERE source=?1 AND source_id=?2)";

// Index the legacy JSON mirror as well as live edges. Keep it transactionally
// correct even when a later non-import connection edits the page.
pub(super) async fn indexed(conn: &Conn) -> Result<bool, WenlanError> {
    let mut rows=conn.query(
        "SELECT count(*) FROM sqlite_schema WHERE
            (type='trigger' AND name IN ('project_sources_insert_v1','project_sources_update_v1','project_sources_delete_v1'))
            OR (type='table' AND name='project_page_sources_v1')",()
    ).await.map_err(failed)?;
    Ok(rows
        .next()
        .await
        .map_err(failed)?
        .ok_or_else(|| failed("index status"))?
        .get::<i64>(0)
        .map_err(failed)?
        == 4)
}

// The page JSON is authoritative. A row represents membership, not an
// assertion that an alias is exact: origin, archived ownership and priority
// are checked against the live tables at lookup time, just as in the scan.
pub(super) async fn alias_indexed(conn: &Conn) -> Result<bool, WenlanError> {
    let mut rows = conn.query(
        "SELECT COUNT(*) FROM sqlite_schema WHERE
           (type='table' AND name='project_entity_aliases_v1')
           OR (type='trigger' AND name IN
             ('project_alias_insert_v1','project_alias_update_v1','project_alias_delete_v1'))", ()
    ).await.map_err(failed)?;
    Ok(rows.next().await.map_err(failed)?.ok_or_else(|| failed("alias index status"))?
        .get::<i64>(0).map_err(failed)? == 4)
}

pub(super) async fn install_alias_lookup(conn: &Conn) -> Done {
    if alias_indexed(conn).await? {
        return Ok(());
    }
    conn.execute("BEGIN IMMEDIATE", ()).await.map_err(failed)?;
    if let Err(e) = conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS project_entity_aliases_v1 (
            page_id TEXT NOT NULL, alias TEXT NOT NULL, PRIMARY KEY(page_id,alias)
         ) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS idx_project_by_alias_v1
            ON project_entity_aliases_v1(alias,page_id);
         CREATE INDEX IF NOT EXISTS idx_project_entity_title_v1
            ON pages(LOWER(title)) WHERE kind='entity' AND status='active';
         CREATE INDEX IF NOT EXISTS idx_project_auto_alias_v1
            ON entity_alias_sources(alias,entity_id) WHERE source='auto';
         CREATE TRIGGER IF NOT EXISTS project_alias_insert_v1 AFTER INSERT ON pages
         WHEN NEW.kind='entity'
         BEGIN
           DELETE FROM project_entity_aliases_v1 WHERE page_id=NEW.id;
           INSERT INTO project_entity_aliases_v1(page_id,alias)
             SELECT DISTINCT NEW.id,j.value FROM json_each(NEW.aliases) j WHERE j.type='text';
         END;
         CREATE TRIGGER IF NOT EXISTS project_alias_update_v1
         AFTER UPDATE OF id,kind,aliases ON pages
         WHEN (OLD.kind='entity' OR NEW.kind='entity') AND
             (OLD.id IS NOT NEW.id OR OLD.kind IS NOT NEW.kind OR OLD.aliases IS NOT NEW.aliases)
         BEGIN
           DELETE FROM project_entity_aliases_v1 WHERE page_id IN (OLD.id,NEW.id);
           INSERT INTO project_entity_aliases_v1(page_id,alias)
             SELECT DISTINCT NEW.id,j.value FROM json_each(NEW.aliases) j
             WHERE NEW.kind='entity' AND j.type='text';
         END;
         CREATE TRIGGER IF NOT EXISTS project_alias_delete_v1 AFTER DELETE ON pages
         WHEN OLD.kind='entity'
         BEGIN
           DELETE FROM project_entity_aliases_v1 WHERE page_id=OLD.id;
         END;
         DELETE FROM project_entity_aliases_v1;
         INSERT INTO project_entity_aliases_v1(page_id,alias)
           SELECT DISTINCT p.id,j.value FROM pages p,json_each(p.aliases) j
           WHERE p.kind='entity' AND j.type='text';"
    ).await {
        let _ = conn.execute("ROLLBACK", ()).await;
        return Err(failed(e));
    }
    commit_or_rollback(conn).await.map_err(failed)?;
    Ok(())
}

pub(super) async fn install_lookup(conn: &Conn) -> Done {
    if indexed(conn).await? {
        return Ok(());
    }
    conn.execute("BEGIN IMMEDIATE", ()).await.map_err(failed)?;
    if let Err(e) = conn
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS project_page_sources_v1 (
    page_id TEXT NOT NULL,
    source_key TEXT NOT NULL,
    PRIMARY KEY (page_id,source_key)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_project_lookup_by_key
    ON project_page_sources_v1(source_key,page_id);
CREATE INDEX IF NOT EXISTS idx_project_live_citations
    ON edges(dst_id,src_id)
    WHERE edge_type='cites' AND valid_until IS NULL AND dst_kind='memory';
CREATE TRIGGER IF NOT EXISTS project_sources_insert_v1 AFTER INSERT ON pages
BEGIN
    DELETE FROM project_page_sources_v1 WHERE page_id=NEW.id;
    INSERT INTO project_page_sources_v1(page_id,source_key)
        SELECT DISTINCT NEW.id,CAST(j.value AS TEXT)
        FROM json_each(COALESCE(NEW.source_memory_ids,'[]')) AS j
        WHERE j.value IS NOT NULL;
END;
CREATE TRIGGER IF NOT EXISTS project_sources_update_v1 AFTER UPDATE OF id,source_memory_ids ON pages
WHEN OLD.id IS NOT NEW.id OR OLD.source_memory_ids IS NOT NEW.source_memory_ids
BEGIN
    DELETE FROM project_page_sources_v1 WHERE page_id IN (OLD.id,NEW.id);
    INSERT INTO project_page_sources_v1(page_id,source_key)
        SELECT DISTINCT NEW.id,CAST(j.value AS TEXT)
        FROM json_each(COALESCE(NEW.source_memory_ids,'[]')) AS j
        WHERE j.value IS NOT NULL;
END;
CREATE TRIGGER IF NOT EXISTS project_sources_delete_v1 AFTER DELETE ON pages
BEGIN
    DELETE FROM project_page_sources_v1 WHERE page_id=OLD.id;
END;
INSERT OR IGNORE INTO project_page_sources_v1(page_id,source_key)
    SELECT p.id, CAST(j.value AS TEXT) FROM pages AS p,
        json_each(COALESCE(p.source_memory_ids,'[]')) AS j
    WHERE j.value IS NOT NULL;",
        )
        .await
    {
        let _ = conn.execute("ROLLBACK", ()).await;
        return Err(failed(e));
    }
    commit_or_rollback(conn).await.map_err(failed)?;
    Ok(())
}
// Match the shipped migration exactly (modulo whitespace). Never replace
// an unknown trigger, or execute SQL read from sqlite_schema.
const ORIGINAL_EDGE_INVALIDATION: &str = "CREATE TRIGGER m4_page_community_edge_update_invalidate
AFTER UPDATE OF src_id, src_kind, dst_id, dst_kind, edge_type,
grounded, valid_until, lineage, space ON edges
WHEN OLD.edge_type IN ('mentions','cites')
OR NEW.edge_type IN ('mentions','cites')
BEGIN
UPDATE page_community_route_inputs
SET generation=generation + 1
WHERE (
OLD.edge_type IN ('mentions','cites')
AND OLD.valid_until IS NULL
AND (
(OLD.src_kind='page' AND OLD.dst_kind='memory'
AND page_id=OLD.src_id)
OR (OLD.src_kind='memory' AND OLD.dst_kind='page'
AND page_id=OLD.dst_id)
)
)
OR (
NEW.edge_type IN ('mentions','cites')
AND NEW.valid_until IS NULL
AND (
(NEW.src_kind='page' AND NEW.dst_kind='memory'
AND page_id=NEW.src_id)
OR (NEW.src_kind='memory' AND NEW.dst_kind='page'
AND page_id=NEW.dst_id)
)
);
END";

fn bounded_edge_invalidation() -> String {
    // Every successful branch already requires one of these four IDs.
    // An IN lookup retains the original predicate and bumps an unchanged
    // endpoint only once, including a live -> live refresh.
    ORIGINAL_EDGE_INVALIDATION
        .replacen("WHERE (", "WHERE page_id IN (OLD.src_id, OLD.dst_id, NEW.src_id, NEW.dst_id) AND ((", 1)
        .replacen(");\nEND", "));\nEND", 1)
}

pub(super) async fn install_edge_generation_lookup(conn: &Conn) -> Done {
    let current = {
        let mut rows = conn.query(
            "SELECT sql FROM sqlite_schema WHERE type='trigger' AND tbl_name='edges'
             AND name='m4_page_community_edge_update_invalidate'", ()
        ).await.map_err(failed)?;
        let Some(row) = rows.next().await.map_err(failed)? else { return Ok(()) };
        row.get::<String>(0).map_err(failed)?
    };
    if !current.split_whitespace().eq(ORIGINAL_EDGE_INVALIDATION.split_whitespace()) {
        return Ok(());
    }
    let ddl = format!(
        "SAVEPOINT project_generation; DROP TRIGGER m4_page_community_edge_update_invalidate;
         {}; RELEASE project_generation;", bounded_edge_invalidation()
    );
    if let Err(e) = conn.execute_batch(&ddl).await {
        let _ = conn.execute_batch("ROLLBACK TO project_generation; RELEASE project_generation;").await;
        return Err(failed(e));
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct Dispatch {
    owner: Weak<tokio::sync::Mutex<Conn>>,
    sql: mpsc::Sender<(Mutation, Ack)>,
    docs: mpsc::Sender<(RawDocument, Ack)>,
}
tokio::task_local! { static WRITES: Dispatch; }

// Only the hook's pure SELECTs can opt into the snapshot. No mutation,
// spawned task, or other database can inherit the connection. Opening the
// snapshot here avoids queuing behind every stage of an active import.
struct ProjectReader {
    owner: Weak<tokio::sync::Mutex<Conn>>,
    reader: Arc<tokio::sync::Mutex<Conn>>,
}
tokio::task_local! { static PROJECT_READER: ProjectReader; }

impl MemoryDB {
    pub(crate) fn reading_project_snapshot(&self) -> bool {
        PROJECT_READER.try_with(|r| r.owner.as_ptr() == Arc::as_ptr(&self.conn)).unwrap_or(false)
    }

    pub async fn with_project_reader<F: Future>(&self, work: F) -> F::Output {
        if std::env::var("WENLAN_BATCH_ONLY").as_deref() != Ok("1") || self.embedder_ready() {
            return work.await;
        }
        self.with_import_snapshot(work).await
    }

    async fn with_import_snapshot<F: Future>(&self, work: F) -> F::Output {
        let Ok(reader) = self._db.connect() else {
            return work.await;
        };
        // Only WAL permits this without blocking the writer. In-memory
        // databases have no shared WAL. Never change the journal mode here.
        let wal = async {
            let mut rows = reader.query("PRAGMA journal_mode", ()).await.ok()?;
            rows.next().await.ok()??.get::<String>(0).ok()
        }.await;
        if wal.as_deref() != Some("wal")
            || reader.execute_batch("PRAGMA foreign_keys=ON; PRAGMA query_only=ON; BEGIN;")
                .await.is_err()
        {
            return work.await;
        }
        // The connection is not pooled: dropping the scoped future also
        // closes its transaction on cancellation/timeout.
        PROJECT_READER.scope(ProjectReader {
            owner: Arc::downgrade(&self.conn),
            reader: Arc::new(tokio::sync::Mutex::new(reader)),
        }, work).await
    }

    pub(super) async fn context_read(&self) -> tokio::sync::OwnedMutexGuard<Conn> {
        let reader = PROJECT_READER.try_with(|r| {
            (r.owner.as_ptr() == Arc::as_ptr(&self.conn)).then(|| Arc::clone(&r.reader))
        }).ok().flatten().unwrap_or_else(|| Arc::clone(&self.conn));
        reader.lock_owned().await
    }
}

// A statement belongs to exactly one connection and its single writer;
// never share a cursor across DBs, tasks or requests. Only static SQL with
// a complete parameter set is eligible. Reset after errors as well as DONE.
#[derive(Default)]
struct WriteStatements {
    owner: std::cell::OnceCell<usize>,
    entries: std::cell::RefCell<std::collections::HashMap<&'static str, Arc<libsql::Statement>>>,
}
tokio::task_local! { static PREPARED: WriteStatements; }

pub(super) async fn execute(
    conn: &Conn,
    sql: &'static str,
    params: impl libsql::params::IntoParams,
) -> Result<u64, libsql::Error> {
    let addr = std::ptr::from_ref(conn) as usize;
    if !PREPARED.try_with(|c| *c.owner.get_or_init(|| addr) == addr).unwrap_or(false) {
        return conn.execute(sql, params).await;
    }
    let stmt = match PREPARED.try_with(|cache| cache.entries.borrow().get(sql).cloned()) {
        Err(_) => return conn.execute(sql, params).await,
        Ok(Some(stmt)) => stmt,
        Ok(None) => {
            let stmt = Arc::new(conn.prepare(sql).await?);
            PREPARED.with(|cache| cache.entries.borrow_mut().insert(sql, stmt.clone()));
            stmt
        }
    };
    let outcome = stmt.execute(params).await;
    stmt.reset();
    outcome.map(|n| n as u64)
}

pub(super) enum DocumentWrite {
    Create { space: String },
    Replace { version: i64, reason: String },
}

pub(super) struct PageMutation {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) content: String,
    pub(super) summary: Option<String>,
    pub(super) action: DocumentWrite,
    pub(super) now: String,
    pub(super) ids: Vec<String>,
    pub(super) source: String,
    pub(super) file: String,
    pub(super) hash: Option<String>,
    pub(super) source_ids_json: String,
    pub(super) embedding_sql: Option<String>,
    pub(super) linked_at: i64,
    pub(super) written: Arc<std::sync::atomic::AtomicBool>,
}

pub(super) enum Mutation {
    Page(Box<PageMutation>),
    Concept {
        page: String,
        source: String,
        id: String,
        json: String,
        links: Vec<String>,
    },
    Links(String, Vec<Wikilink>),
    ConceptLinks {
        page: String,
        arrival: Option<(String, String)>,
        applied: Arc<std::sync::atomic::AtomicBool>,
    },
    Activity {
        agent: String,
        action: String,
        ids: Vec<String>,
        query: Option<String>,
        detail: String,
    },
    Receipt {
        source: String,
        file: String,
        mtime: i64,
        hash: String,
        status: String,
        error: Option<String>,
    },
}
fn failed(reason: impl std::fmt::Display) -> WenlanError {
    WenlanError::VectorDb(format!("project group commit: {reason}"))
}
impl Mutation {
    async fn apply(self, conn: &Conn) -> Done {
        match self {
            Self::Page(p) => {
                let ids = p.ids.iter().map(String::as_str).collect::<Vec<_>>();
                let written = match &p.action {
                DocumentWrite::Replace { version, reason } => MemoryDB::replace_source_page_on(
                    conn, &p.id, &p.title, p.summary.as_deref(), &p.content, &ids, reason,
                    Some((&p.source, &p.file, p.hash.as_deref(), *version)),
                    &p.source_ids_json, p.embedding_sql.as_deref(), &p.now, p.linked_at,
                ).await?,
                DocumentWrite::Create { space } => MemoryDB::insert_page_on(
                    conn,
                    &p.id,
                    &p.title,
                    p.summary.as_deref(),
                    &p.content,
                    None,
                    space,
                    &ids,
                    &p.now,
                    "source",
                    "unconfirmed",
                    space,
                    None,
                    false,
                    Some((&p.source, &p.file, p.hash.as_deref())),
                    &[],
                    "",
                    None,
                    &[],
                    None,
                    &p.source_ids_json,
                    p.embedding_sql,
                    p.linked_at,
                )
                .await?,
                };
                p.written
                    .store(written, std::sync::atomic::Ordering::Release);
                Ok(())
            }
            Self::Concept {
                page,
                source,
                id,
                json,
                links,
            } => MemoryDB::upsert_okf_concept_on(conn, &page, &source, &id, &json, &links).await,
            Self::ConceptLinks { page, arrival, applied } => {
                let handled = MemoryDB::project_concept_links_on(conn, &page, arrival).await?;
                applied.store(handled, std::sync::atomic::Ordering::Release);
                Ok(())
            }
            Self::Links(page, links) => {
                MemoryDB::reject_page_draft_on_conn(conn, &page).await?;
                MemoryDB::replace_page_links_on(conn, &page, &links, false)
                    .await
                    .map_err(failed)
            }
            Self::Activity {
                agent,
                action,
                ids,
                query,
                detail,
            } => MemoryDB::log_agent_activity_on_connection(
                conn,
                &agent,
                &action,
                &ids,
                query.as_deref(),
                &detail,
                chrono::Utc::now().timestamp(),
            )
            .await
            .map(|_| ())
            .map_err(failed),
            Self::Receipt {
                source,
                file,
                mtime,
                hash,
                status,
                error,
            } => {
                MemoryDB::finish_enrichment_on(
                    conn,
                    &source,
                    &file,
                    mtime,
                    &hash,
                    &status,
                    error.as_deref(),
                )
                .await
            }
        }
    }
}
impl MemoryDB {
    pub(super) fn project_dispatch(&self) -> Option<Dispatch> {
        WRITES
            .try_with(|d| (d.owner.as_ptr() == Arc::as_ptr(&self.conn)).then(|| d.clone()))
            .ok()
            .flatten()
    }

    /// Keep the transaction owner independent of the HTTP client's lifetime:
    /// disconnecting cannot cancel a writer between BEGIN and COMMIT.
    pub async fn with_project_writes<F: Future>(self: &Arc<Self>, width: usize, f: F) -> F::Output {
        let width = width.max(1);
        let (sql, mut writes) = mpsc::channel(width);
        let (docs, mut memories) = mpsc::channel(width);
        let db = self.clone();
        tokio::spawn(PREPARED.scope(WriteStatements::default(), async move {
            let mut ready = Vec::with_capacity(width);
            while writes.recv_many(&mut ready, width).await != 0 {
                let conn = db.conn.lock().await;
                // Include work prepared in parallel while the DB was busy.
                while ready.len() < width {
                    let Ok(item) = writes.try_recv() else { break };
                    ready.push(item);
                }
                commit_group(&conn, &mut ready).await;
            }
        }));
        let db = self.clone();
        tokio::spawn(PREPARED.scope(WriteStatements::default(), async move {
            let mut ready: Vec<(RawDocument, Ack)> = Vec::with_capacity(width);
            while memories.recv_many(&mut ready, width).await != 0 {
                tokio::task::yield_now().await;
                while ready.len() < width {
                    let Ok(item) = memories.try_recv() else { break };
                    ready.push(item);
                }
                let mut seen = std::collections::HashSet::new();
                let unique = ready.iter().all(|(d, _)| seen.insert(d.source_id.clone()));
                if unique && ready.len() > 1 {
                    let docs = ready.iter().map(|(d, _)| d.clone()).collect();
                    match db.upsert_documents(docs).await {
                        Ok(_) => {
                            for (_, ack) in ready.drain(..) {
                                let _ = ack.send(Ok(()));
                            }
                            continue;
                        }
                        Err(e) => log::warn!(
                            "[project] memory group failed; checking generations individually: {e}"
                        ),
                    }
                }
                for (doc, ack) in ready.drain(..) {
                    let saved = db
                        .prepared_document_generation(
                            &doc.source_id,
                            doc.content_hash.as_deref().unwrap_or(""),
                        )
                        .await;
                    let result = match saved {
                        Ok(Some(_)) => Ok(()),
                        Ok(None) => db.upsert_documents(vec![doc]).await.map(|_| ()),
                        Err(e) => Err(e),
                    };
                    let _ = ack.send(result);
                }
            }
        }));
        WRITES
            .scope(
                Dispatch {
                    owner: Arc::downgrade(&self.conn),
                    sql,
                    docs,
                },
                f,
            )
            .await
    }

    pub(crate) async fn save_project_memory(&self, doc: RawDocument) -> Done {
        if let Some(d) = self.project_dispatch() {
            let (tx, rx) = oneshot::channel();
            d.docs
                .send((doc, tx))
                .await
                .map_err(|_| failed("memory writer stopped"))?;
            rx.await.map_err(failed)?
        } else {
            self.upsert_documents(vec![doc]).await.map(|_| ())
        }
    }
}
impl Dispatch {
    pub(super) async fn write(&self, job: Mutation) -> Done {
        let (tx, rx) = oneshot::channel();
        self.sql
            .send((job, tx))
            .await
            .map_err(|_| failed("writer stopped"))?;
        rx.await.map_err(failed)?
    }
}
async fn commit_group(conn: &Conn, ready: &mut Vec<(Mutation, Ack)>) {
    let mut completed = Vec::with_capacity(ready.len());
    let count = ready.len();
    let start = std::time::Instant::now();
    let mut sql_us = 0;
    ready.reverse(); // pop in submission order
    let result: Done = async {
        conn.execute("BEGIN IMMEDIATE", ()).await.map_err(failed)?;
        while let Some((job, ack)) = ready.pop() {
            completed.push((ack, Ok(())));
            conn.execute("SAVEPOINT project_item", ())
                .await
                .map_err(failed)?;
            if let Err(error) = job.apply(conn).await {
                if conn.is_autocommit() {
                    // E.g. a trigger with RAISE(ROLLBACK) discarded *every*
                    // savepoint. No remaining job may run in autocommit.
                    return Err(error);
                }
                completed.last_mut().unwrap().1 = Err(error);
                conn.execute("ROLLBACK TO project_item", ())
                    .await
                    .map_err(failed)?;
            }
            conn.execute("RELEASE project_item", ())
                .await
                .map_err(failed)?;
        }
        sql_us = start.elapsed().as_micros();
        commit_or_rollback(conn).await.map_err(failed)?;
        Ok(())
    }
    .await;
    if let Err(error) = result {
        if !conn.is_autocommit() {
            let _ = conn.execute("ROLLBACK", ()).await;
        }
        for (ack, _) in completed {
            let _ = ack.send(Err(failed(&error)));
        }
        for (_, ack) in ready.drain(..) {
            let _ = ack.send(Err(failed(&error)));
        }
        return;
    }
    if std::env::var_os("WENLAN_INGEST_PROFILE").is_some() {
        log::warn!(
            "[group-us] ops={count} elapsed={} sql={sql_us}",
            start.elapsed().as_micros()
        );
    }
    for (ack, result) in completed {
        let _ = ack.send(result);
    }
}

#[cfg(test)]
pub(super) async fn test_db() -> (MemoryDB, tempfile::TempDir) {
    // Non-import runs still cover the shared embedding fixture. Dedicated
    // project tests use the actual server's model-free startup path.
    if std::env::var("WENLAN_BATCH_ONLY").as_deref() != Ok("1") {
        return super::tests::test_db().await;
    }
    local_db().await
}

#[cfg(test)]
async fn local_db() -> (MemoryDB, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = MemoryDB::new_with_embedding_recovery(
        dir.path(),
        Arc::new(crate::NoopEmitter),
        crate::db::MemoryEmbeddingRecovery::Deferred,
    )
    .await
    .unwrap();
    (db, dir)
}

pub(super) const CLEAR_ENTITY_SQL: &str = "UPDATE memories SET entity_id = NULL
    WHERE source = 'memory' AND source_id = ?1 AND entity_id IS NOT NULL";

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn clearing_entities_never_fires_update_on_already_empty_chunks() -> anyhow::Result<()> {
        let (db, _dir) = local_db().await;
        let conn = db.conn.lock().await;
        conn.execute_batch(
            "CREATE TEMP TABLE memories(source TEXT, source_id TEXT, entity_id TEXT);
             INSERT INTO memories VALUES ('memory','a',NULL),('memory','a',''),
               ('memory','a','x'),('memory','b','y'),('episode','a','z');
             CREATE TEMP TRIGGER no_redundant_update BEFORE UPDATE ON memories
               WHEN OLD.entity_id IS NULL OR OLD.source_id != 'a' OR OLD.source != 'memory'
               BEGIN SELECT RAISE(ABORT, 'unexpected invalidation'); END;"
        ).await?;
        assert_eq!(conn.execute(CLEAR_ENTITY_SQL, ["a"]).await?, 2);
        assert_eq!(conn.execute(CLEAR_ENTITY_SQL, ["a"]).await?, 0);
        Ok(())
    }

    // Local A/B harness. Never run migrations or embedding recovery on the
    // observed database. Expected answers are scored only AFTER fact_context.
    #[tokio::test]
    #[ignore = "requires a live read-only project and independent question sets"]
    async fn compare_project_channels() -> anyhow::Result<()> {
        use crate::{chat_check, read_scope::ReadScope};
        let (mut db, _dir) = local_db().await;
        db._db = libsql::Builder::new_local(std::env::var("WENLAN_QA_DB")?)
            .flags(libsql::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .build().await?;
        db.conn = Arc::new(tokio::sync::Mutex::new(db._db.connect()?));
        let scope = ReadScope::Space(std::env::var("WENLAN_QA_SPACE")?);
        let suites = std::env::var("WENLAN_QA_SUITES")?;
        let depth = std::env::var("WENLAN_QA_DEPTH").ok()
            .map(|value| value.parse::<usize>()).transpose()?
            .unwrap_or(chat_check::FACTS_PER_PROMPT);
        anyhow::ensure!(depth > 0 && depth <= crate::retrieval::fact_channel::fact_channel_limit());
        for path in std::env::split_paths(&suites) {
            let data = std::fs::read_to_string(path)?;
            let cases: Vec<serde_json::Value> = serde_json::from_str(data.trim_start_matches('\u{feff}'))?;
            for (i, case) in cases.iter().enumerate() {
                let prompt = case["prompt"].as_str().unwrap();
                for flag in if i%2 == 0 { ["0","1"] } else { ["1","0"] } {
                    let start = std::time::Instant::now();
                    let facts = temp_env::async_with_vars([
                        ("WENLAN_BATCH_ONLY",Some("1")), ("WENLAN_PROJECT_FUSION",Some("1")),
                        ("WENLAN_PROJECT_FOCUS",Some("1")),
                        ("WENLAN_PROJECT_EVIDENCE",Some(if std::env::var_os("WENLAN_QA_SPECIFICITY").is_some() { "1" } else { flag })),
                        ("WENLAN_PROJECT_SPECIFICITY",Some(if std::env::var_os("WENLAN_QA_INFLECTIONS").is_some() { "1" } else if std::env::var_os("WENLAN_QA_SPECIFICITY").is_some() { flag } else { "0" })),
                        ("WENLAN_PROJECT_TERMS",Some(if std::env::var_os("WENLAN_QA_TERMS").is_some() { flag } else { "0" })),
                        ("WENLAN_PROJECT_INFLECTIONS",Some(if std::env::var_os("WENLAN_QA_TERMS").is_some() { "1" } else if std::env::var_os("WENLAN_QA_INFLECTIONS").is_some() { flag } else { "0" })),
                    ], db.with_project_reader(async {
                        assert!(db.reading_project_snapshot());
                        chat_check::fact_context(&db, prompt, &scope, &Default::default(),
                            chat_check::FACT_FLOOR, depth).await
                    })).await?;
                    let ms = start.elapsed().as_millis();
                    if std::env::var_os("WENLAN_QA_TITLES").is_some() {
                        let titles: Vec<_> = facts.iter().filter_map(|f| f.source.page.as_ref()
                            .map(|p| p.title.as_str())).collect();
                        println!("titles {} {flag} {titles:?}", case["id"]);
                    }
                    let want = case["expect"].as_array().map_or(0, Vec::len);
                    let score = |key: &str, answer: &str| case[key].as_array().into_iter().flatten()
                        .filter(|s| regex::Regex::new(s.as_str().unwrap()).unwrap().is_match(answer)).count();
                    let first = if depth == chat_check::FACTS_PER_PROMPT { facts.len() }
                        else { facts.len().min(1) };
                    for k in first..=facts.len() {
                        let answer = facts[..k].iter().map(|f| f.fact.as_str()).collect::<Vec<_>>().join("\n");
                        println!("qa {} channel={flag} {ms}ms facts={k} hits={}/{want} forbidden={} chars={}",
                            case["id"], score("expect", &answer), score("forbidden", &answer), answer.chars().count());
                    }
                }
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn changed_edge_invalidates_both_live_pages_exactly_once_without_a_scan() {
        let dir = tempfile::tempdir().unwrap();
        let database = libsql::Builder::new_local(dir.path().join("triggers.db"))
            .build().await.unwrap();
        let conn = database.connect().unwrap();
        conn.execute_batch("CREATE TABLE page_community_route_inputs(page_id TEXT PRIMARY KEY, generation INTEGER);
            CREATE TABLE edges(src_id TEXT, src_kind TEXT, dst_id TEXT, dst_kind TEXT, edge_type TEXT, grounded, valid_until, lineage, space);
            INSERT INTO page_community_route_inputs VALUES ('a',0),('b',0),('memory',0);
            INSERT INTO edges VALUES ('a','page','memory','memory','cites',1,NULL,NULL,'s');")
            .await.unwrap();
        conn.execute_batch(ORIGINAL_EDGE_INVALIDATION).await.unwrap();
        install_edge_generation_lookup(&conn).await.unwrap();
        install_edge_generation_lookup(&conn).await.unwrap();
        let mut rows = conn.query("SELECT sql FROM sqlite_schema WHERE name='m4_page_community_edge_update_invalidate'", ()).await.unwrap();
        let sql = rows.next().await.unwrap().unwrap().get::<String>(0).unwrap();
        assert!(sql.contains("page_id IN (OLD.src_id, OLD.dst_id, NEW.src_id, NEW.dst_id)"));
        drop(rows);
        for (change, expected) in [
            ("grounded=0", "1,0,0"),
            ("src_id='b'", "2,1,0"),
            ("src_kind='memory',src_id='memory',dst_kind='page',dst_id='a',edge_type='mentions'", "3,2,0"),
            ("valid_until=1", "4,2,0"),
            ("dst_id='b'", "4,2,0"),
            ("valid_until=NULL", "4,3,0"),
            ("edge_type='relates'", "4,4,0"),
            ("dst_id='a'", "4,4,0"),
        ] {
            conn.execute(&format!("UPDATE edges SET {change}"), ()).await.unwrap();
            let mut rows = conn.query("SELECT group_concat(generation) FROM
                (SELECT generation FROM page_community_route_inputs ORDER BY page_id)", ()).await.unwrap();
            assert_eq!(rows.next().await.unwrap().unwrap().get::<String>(0).unwrap(), expected);
        }
    }

    #[tokio::test]
    async fn import_reader_is_query_only_does_not_wait_for_writer_and_keeps_its_snapshot() {
        let (db, _dir) = local_db().await;
        let (other, _other_dir) = local_db().await;
        let writer = db.conn.lock().await;
        writer.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE snapshot_probe(n); INSERT INTO snapshot_probe VALUES(1);").await.unwrap();
        let read = async {
            let reader = db.context_read().await;
            assert!(reader.execute("DELETE FROM snapshot_probe", ()).await.is_err());
            let count = |conn: Conn| async move {
                let mut rows = conn.query("SELECT COUNT(*) FROM snapshot_probe", ()).await.unwrap();
                rows.next().await.unwrap().unwrap().get::<i64>(0).unwrap()
            };
            assert_eq!(count(reader.clone()).await, 1);
            writer.execute("INSERT INTO snapshot_probe VALUES(2)", ()).await.unwrap();
            assert_eq!(count(reader.clone()).await, 1);
            assert_eq!(count(writer.clone()).await, 2);
            let second = other.context_read().await;
            assert!(other.conn.try_lock().is_err());
            drop(second);
        };
        tokio::time::timeout(std::time::Duration::from_secs(5), db.with_import_snapshot(read))
            .await.unwrap();
        assert!(db.conn.try_lock().is_err());
        drop(writer);
        let primary = db.context_read().await;
        assert!(db.conn.try_lock().is_err());
        drop(primary);
    }

    #[tokio::test]
    async fn alias_membership_matches_scan_after_archive_auto_alias_edit_and_rollback() {
        let (db, _dir) = local_db().await;
        let db = Arc::new(db);
        let a = db.create_entity("Audio v1", "concept", Some("project")).await.unwrap();
        let b = db.create_entity("Audio v2", "concept", Some("project")).await.unwrap();
        let a = a.as_str();
        let b = b.as_str();
        let old = db.get_entity_detail(a).await.unwrap().entity;
        assert_eq!(db.project_entity_identity(a).await.unwrap(), (old.name, old.space));
        {
            let conn = db.conn.lock().await;
            conn.execute("UPDATE pages SET aliases='[\"имя\",\"имя\",123,null]',status='archived'
                          WHERE id=(SELECT page_id FROM entity_page_map WHERE entity_id=?1)",
                         libsql::params![a]).await.unwrap();
            install_alias_lookup(&conn).await.unwrap();
        }
        async fn compare(db: &Arc<MemoryDB>, name: &str) -> Option<String> {
            let expected = db.resolve_entity_by_alias(name).await.unwrap();
            let got = db.with_project_writes(2, db.resolve_entity_by_alias(name)).await.unwrap();
            assert_eq!(expected, got);
            got
        }
        assert_eq!(compare(&db, " ИМЯ ").await.as_deref(), Some(a));
        assert_eq!(compare(&db, "123").await, None);
        {
            let conn = db.conn.lock().await;
            conn.execute("UPDATE pages SET aliases='[\"имя\"]'
                          WHERE id=(SELECT page_id FROM entity_page_map WHERE entity_id=?1)",
                         libsql::params![b]).await.unwrap();
        }
        assert!(compare(&db, "имя").await.is_some());
        {
            let conn = db.conn.lock().await;
            conn.execute("INSERT INTO entity_alias_sources(entity_id,alias,source,created_at)
                          VALUES(?1,'имя','auto',0)", libsql::params![a]).await.unwrap();
            conn.execute("SAVEPOINT alias_edit", ()).await.unwrap();
            conn.execute("UPDATE pages SET aliases='[]'
                          WHERE id=(SELECT page_id FROM entity_page_map WHERE entity_id=?1)",
                         libsql::params![b]).await.unwrap();
        }
        assert_eq!(compare(&db, "имя").await, None);
        db.conn.lock().await.execute_batch("ROLLBACK TO alias_edit; RELEASE alias_edit;")
            .await.unwrap();
        assert_eq!(compare(&db, "имя").await.as_deref(), Some(b));
    }

    #[tokio::test]
    async fn shared_source_locators_are_complete_and_transaction_local() -> anyhow::Result<()> {
        let (db, _dir) = local_db().await;
        let conn = db.conn.lock().await;
        conn.execute("CREATE TEMP TABLE memories(source TEXT, source_id TEXT, id TEXT)", ()).await?;
        conn.execute("INSERT INTO memories VALUES ('memory','b','x'),('memory','a','y'),('memory','a','z'),('episode','a','ignored')", ()).await?;
        let sources = ["b","a","a","missing"].map(|s| ("memory".to_owned(),s.to_owned()));
        let before = super::super::citation_provenance::source_locators_on(&conn,&sources).await?;
        assert_eq!(before, ["a","b","missing","x","y","z"]);
        conn.execute("UPDATE memories SET id='new' WHERE id='x'", ()).await?;
        let after = super::super::citation_provenance::source_locators_on(&conn,&sources).await?;
        assert_eq!(after, ["a","b","missing","new","y","z"]);
        Ok(())
    }

    #[tokio::test]
    async fn project_replacement_preserves_receipt_revision_and_evidence_guards() {
        let (db, _dir) = local_db().await;
        let db = Arc::new(db);
        db.enqueue_document("project", "p.md", Some("hash")).await.unwrap();
        db.claim_next_pending().await.unwrap().unwrap();
        db.with_project_writes(32, async {
            assert!(db.insert_document_source_page_at_hash(
                "p", "Title", None, "version one", &["before"], &chrono::Utc::now().to_rfc3339(),
                "project", "p.md", Some("hash"), Some("music"),
            ).await.unwrap());
            let initial = db.get_page("p").await.unwrap().unwrap().version;
            for (hash, version, expected) in [
                ("other", initial, false), ("hash", initial + 1, false),
                ("hash", initial, true), ("hash", initial, false),
            ] {
                assert_eq!(db.replace_source_page_at_document_hash(
                    "p", "Title", None, "version two", &["after"], "agent",
                    "project", "p.md", Some(hash), version,
                ).await.unwrap(), expected);
            }
            let page = db.get_page("p").await.unwrap().unwrap();
            assert_eq!(page.version, initial + 1);
            assert_eq!(page.content, "version two");
            let conn = db.conn.lock().await;
            let mut rows = conn.query(
                "SELECT dst_id,(SELECT count(*) FROM page_history WHERE page_id='p')
                 FROM edges WHERE src_id='p' AND edge_type='cites' AND valid_until IS NULL", ()
            ).await.unwrap();
            let row = rows.next().await.unwrap().unwrap();
            assert_eq!(row.get::<String>(0).unwrap(), "after");
            assert_eq!(row.get::<i64>(1).unwrap(), 2);
            assert!(rows.next().await.unwrap().is_none());
        }).await;
    }

    #[tokio::test]
    async fn writer_statement_rebinds_after_rollback_and_cannot_cross_connections() {
        let (db, _dir) = local_db().await;
        let (other, _other_dir) = local_db().await;
        let a = db.conn.lock().await;
        let b = other.conn.lock().await;
        for conn in [&*a, &*b] {
            conn.execute("CREATE TEMP TABLE test_bind (k INTEGER PRIMARY KEY, v TEXT)", ())
                .await.unwrap();
        }
        const SQL: &str = "INSERT INTO test_bind(k,v) VALUES (?1,?2)";
        PREPARED.scope(WriteStatements::default(), async {
            a.execute("SAVEPOINT first", ()).await.unwrap();
            execute(&a, SQL, libsql::params![1, "rolled back"]).await.unwrap();
            assert!(execute(&a, SQL, libsql::params![1, "duplicate"]).await.is_err());
            a.execute("ROLLBACK TO first", ()).await.unwrap();
            a.execute("RELEASE first", ()).await.unwrap();
            execute(&a, SQL, libsql::params![1, "first"]).await.unwrap();
            execute(&a, SQL, libsql::params![2, None::<String>]).await.unwrap();
            execute(&b, SQL, libsql::params![1, "other"]).await.unwrap();
            assert_eq!(PREPARED.with(|c| c.entries.borrow().len()), 1);
        }).await;
        for (conn, answer) in [(&*a, "first"), (&*b, "other")] {
            let mut rows = conn.query("SELECT v FROM test_bind WHERE k=1", ()).await.unwrap();
            assert_eq!(rows.next().await.unwrap().unwrap().get::<String>(0).unwrap(), answer);
        }
        let mut rows = a.query("SELECT v IS NULL FROM test_bind WHERE k=2", ()).await.unwrap();
        assert_eq!(rows.next().await.unwrap().unwrap().get::<i64>(0).unwrap(), 1);
    }

    #[tokio::test]
    async fn document_header_matches_fenced_read_before_and_after_edits() {
        let (db, _dir) = local_db().await;
        let id = "header";
        assert_eq!(db.document_page_header(id).await.unwrap(), None);
        db.insert_page(id, "Title", None, "Body", None, None, &[], "2026-12-22T10:00:00Z")
            .await.unwrap();
        for sql in ["UPDATE pages SET space=space WHERE id='header'",
                    "UPDATE pages SET version=version+1 WHERE id='header'",
                    "UPDATE pages SET kind='entity' WHERE id='header'"] {
            db.conn.lock().await.execute(sql, ()).await.unwrap();
            assert_eq!(db.document_page_header(id).await.unwrap(),
                db.get_page(id).await.unwrap().map(|p| (p.space,p.version)));
        }
        assert_eq!(db.document_page_header(id).await.unwrap(), None);
    }

    #[tokio::test]
    async fn source_index_tracks_backfill_update_rollback_and_removal() {
        let (db, _dir) = local_db().await;
        let id = "source-index";
        db.insert_page(
            id,
            "Source",
            None,
            "contents",
            None,
            None,
            &[],
            "2026-12-22T10:00:00Z",
        )
        .await
        .unwrap();
        let conn = db.conn.lock().await;
        install_lookup(&conn).await.unwrap();
        conn.execute(
            "UPDATE pages SET source_memory_ids='[1,\"1\",null,\"a\",\"a\"]' WHERE id=?1",
            libsql::params![id],
        )
        .await
        .unwrap();
        async fn read(conn: &Conn) -> String {
            let mut rows=conn.query("SELECT coalesce(group_concat(source_key,','),'') FROM (SELECT source_key FROM project_page_sources_v1 WHERE page_id='source-index' ORDER BY source_key)",()).await.unwrap();
            rows.next()
                .await
                .unwrap()
                .unwrap()
                .get::<String>(0)
                .unwrap()
        }
        assert_eq!(read(&conn).await, "1,a");
        conn.execute("BEGIN", ()).await.unwrap();
        conn.execute(
            "UPDATE pages SET source_memory_ids='[\"b\"]' WHERE id=?1",
            libsql::params![id],
        )
        .await
        .unwrap();
        assert_eq!(read(&conn).await, "b");
        conn.execute("ROLLBACK", ()).await.unwrap();
        assert_eq!(read(&conn).await, "1,a");
        conn.execute("DELETE FROM pages WHERE id=?1", libsql::params![id])
            .await
            .unwrap();
        assert_eq!(read(&conn).await, "");
    }

    #[tokio::test]
    async fn grouped_create_preserves_hash_fence_history_and_sources() {
        let (db, _dir) = local_db().await;
        let db = Arc::new(db);
        let paths = vec!["first".to_string(), "second".to_string()];
        for file in &paths {
            db.enqueue_document("project", file, Some("hash"))
                .await
                .unwrap();
        }
        assert_eq!(
            db.claim_project_documents("project", &paths)
                .await
                .unwrap()
                .len(),
            2
        );
        db.with_project_writes(32, async {
            let new = db.insert_document_source_page_at_hash(
                "matched",
                "Title",
                None,
                "Body",
                &["ref"],
                "2026-12-22T10:00:00Z",
                "project",
                "first",
                Some("hash"),
                None,
            );
            let stale = db.insert_document_source_page_at_hash(
                "stale",
                "Title",
                None,
                "Body",
                &["ref"],
                "2026-12-22T10:00:00Z",
                "project",
                "second",
                Some("wrong"),
                None,
            );
            let (current, stale) = tokio::join!(new, stale);
            assert!(current.unwrap());
            assert!(!stale.unwrap());
        })
        .await;
        assert!(db.get_page("matched").await.unwrap().is_some());
        assert!(db.get_page("stale").await.unwrap().is_none());
        let conn = db.conn.lock().await;
        let mut q = conn
            .query(
                "SELECT count(*) FROM page_history WHERE page_id='matched' AND version=1",
                (),
            )
            .await
            .unwrap();
        assert_eq!(q.next().await.unwrap().unwrap().get::<i64>(0).unwrap(), 1);
        assert!(conn.is_autocommit());
    }

    #[tokio::test]
    async fn fatal_rollback_does_not_ack_siblings_or_write_after_abort() {
        let (db, _dir) = local_db().await;
        let conn = db.conn.lock().await;
        conn.execute_batch(
            "CREATE TEMP TRIGGER rollback_group BEFORE INSERT ON okf_concepts
            WHEN new.concept_id='bad' BEGIN SELECT RAISE(ROLLBACK,'abort transaction'); END;",
        )
        .await
        .unwrap();
        let mut jobs = Vec::new();
        let mut replies = Vec::new();
        for id in ["first", "bad", "last"] {
            let (tx, rx) = oneshot::channel();
            jobs.push((
                Mutation::Concept {
                    page: id.into(),
                    source: "project".into(),
                    id: id.into(),
                    json: "{}".into(),
                    links: vec![],
                },
                tx,
            ));
            replies.push(rx);
        }
        commit_group(&conn, &mut jobs).await;
        assert!(conn.is_autocommit());
        for rx in replies {
            assert!(rx.await.unwrap().is_err());
        }
        let mut q = conn
            .query("SELECT count(*) FROM okf_concepts", ())
            .await
            .unwrap();
        assert_eq!(q.next().await.unwrap().unwrap().get::<i64>(0).unwrap(), 0);
    }

    #[tokio::test]
    async fn failed_receipt_rolls_back_just_its_own_queue_update() {
        let (db, _dir) = local_db().await;
        let paths: Vec<String> = ["first", "bad", "last"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        for file in &paths {
            db.enqueue_document("group", file, Some("hash"))
                .await
                .unwrap();
        }
        assert_eq!(
            db.claim_project_documents("group", &paths)
                .await
                .unwrap()
                .len(),
            3
        );
        let conn = db.conn.lock().await;
        conn.execute_batch(
            "CREATE TEMP TRIGGER reject_bad BEFORE INSERT ON source_sync_state
            WHEN new.file_path='bad' BEGIN SELECT RAISE(ABORT,'bad test receipt'); END;",
        )
        .await
        .unwrap();
        let mut work = Vec::new();
        let mut acks = Vec::new();
        for file in &paths {
            let (tx, rx) = oneshot::channel();
            work.push((
                Mutation::Receipt {
                    source: "group".into(),
                    file: file.clone(),
                    mtime: 1,
                    hash: "hash".into(),
                    status: "done".into(),
                    error: None,
                },
                tx,
            ));
            acks.push(rx);
        }
        commit_group(&conn, &mut work).await;
        assert!(conn.is_autocommit());
        assert!(work.is_empty());
        for (file, rx) in paths.iter().zip(acks) {
            assert_eq!(rx.await.unwrap().is_ok(), file != "bad");
            let mut rows=conn.query("SELECT status, EXISTS(SELECT 1 FROM source_sync_state WHERE file_path=?1) FROM document_enrichment_queue WHERE file_path=?1",libsql::params![file.as_str()]).await.unwrap();
            let row = rows.next().await.unwrap().unwrap();
            assert_eq!(
                row.get::<String>(0).unwrap(),
                if file == "bad" { "in_progress" } else { "done" }
            );
            assert_eq!(row.get::<i64>(1).unwrap(), i64::from(file != "bad"));
        }
    }

    #[tokio::test]
    async fn concurrent_concepts_and_memory_are_visible_after_ack() {
        let (db, _dir) = local_db().await;
        let db = Arc::new(db);
        db.with_project_writes(32, async {
            assert!(db.project_dispatch().is_some());
            futures::future::join_all((0..32).map(|i| {
                let db = db.clone();
                async move {
                    let id = format!("project-{i}");
                    db.upsert_okf_concept(
                        &id,
                        "project",
                        &id,
                        &serde_json::json!({"title":id}),
                        &["other".to_string()],
                    )
                    .await
                    .unwrap();
                    assert!(db.get_okf_concept(&id).await.unwrap().is_some());
                    db.save_project_memory(RawDocument {
                        source: "memory".into(),
                        source_id: id.clone(),
                        title: id.clone(),
                        content: format!("project body {i}"),
                        content_hash: Some(id.clone()),
                        source_agent: Some(crate::project_batch::PAGE_AGENT.into()),
                        ..Default::default()
                    })
                    .await
                    .unwrap();
                    assert!(!db
                        .get_memories_by_source_id("memory", &id)
                        .await
                        .unwrap()
                        .is_empty());
                }
            }))
            .await;
        })
        .await;
        assert!(db.project_dispatch().is_none());
    }
}
