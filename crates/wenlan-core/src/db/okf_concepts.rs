// SPDX-License-Identifier: Apache-2.0
//! OKF bundle provenance and concept links (migration 131).
//!
//! An `okf` source ingests each concept file as one source page. `pages` has
//! no metadata column and `RawDocument.metadata` is never stored, so the
//! concept's frontmatter and its outbound concept links live here, keyed by
//! the source page id. Links are stored as concept ids, not page ids, and
//! resolved on every `refresh_page_wikilinks`: a source page's stored content
//! is its digest, not the file body, and resolving at write time keeps every
//! write path (worker, lint repair, rename, drafts) producing one link set.

use super::{commit_or_rollback, MemoryDB, UNFILED_SPACE_ID};
use crate::error::WenlanError;
use crate::synthesis::wikilinks::Wikilink;

/// Stored provenance for one imported OKF concept.
#[derive(Debug, Clone, PartialEq)]
pub struct OkfConceptRecord {
    pub page_id: String,
    pub source_id: String,
    pub concept_id: String,
    /// The concept's frontmatter as parsed, unchanged. Display only.
    pub frontmatter: serde_json::Value,
    pub updated_at: i64,
}

fn concept_key(concept_id: &str) -> String {
    concept_id.to_lowercase()
}

fn db_err(label: &'static str) -> impl Fn(libsql::Error) -> WenlanError {
    move |e| WenlanError::VectorDb(format!("{label}: {e}"))
}

impl MemoryDB {
    /// Match get_page's mutation fence without reading the previous body,
    /// full citation history and aliases twice per enrichment.
    pub(crate) async fn document_page_header(
        &self,
        page_id: &str,
    ) -> Result<Option<(Option<String>, i64)>, WenlanError> {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT space, version FROM pages
                 WHERE id=?1 AND COALESCE(kind, 'concept') != 'entity'",
                libsql::params![page_id],
            )
            .await
            .map_err(db_err("document page header"))?;
        let Some(row) = rows.next().await.map_err(db_err("document page header row"))? else {
            return Ok(None);
        };
        Ok(Some((
            row.get::<Option<String>>(0).map_err(db_err("document page space"))?.filter(|s| s != super::UNFILED_SPACE_ID),
            row.get(1).map_err(db_err("document page version"))?,
        )))
    }

    /// Migration 131 (OKF import): `okf_concepts` holds each imported
    /// concept's frontmatter, `okf_concept_links` its outbound concept links.
    /// No foreign key to `pages`: the worker writes the row before the page
    /// so the page write's own link refresh sees the links.
    pub(super) async fn migrate_131_okf_concepts(
        &self,
        prior_version: i64,
    ) -> Result<(), WenlanError> {
        self.backup_before_migration(131, prior_version).await?;
        let conn = self.conn.lock().await;
        conn.execute("BEGIN", ())
            .await
            .map_err(db_err("m131 begin"))?;
        let result = conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS okf_concepts (
                     page_id          TEXT PRIMARY KEY,
                     source_id        TEXT NOT NULL,
                     concept_id       TEXT NOT NULL,
                     concept_key      TEXT NOT NULL,
                     frontmatter_json TEXT NOT NULL,
                     updated_at       INTEGER NOT NULL
                 );
                 CREATE UNIQUE INDEX IF NOT EXISTS idx_okf_concepts_source_concept
                     ON okf_concepts(source_id, concept_id);
                 CREATE INDEX IF NOT EXISTS idx_okf_concepts_source_key
                     ON okf_concepts(source_id, concept_key);
                 CREATE TABLE IF NOT EXISTS okf_concept_links (
                     page_id           TEXT NOT NULL,
                     target_concept_id TEXT NOT NULL,
                     target_key        TEXT NOT NULL,
                     PRIMARY KEY (page_id, target_concept_id)
                 );
                 CREATE INDEX IF NOT EXISTS idx_okf_concept_links_target
                     ON okf_concept_links(target_key);",
            )
            .await
            .map_err(db_err("m131 create"));
        match result {
            Ok(_) => {
                commit_or_rollback(&conn)
                    .await
                    .map_err(db_err("m131 commit"))?;
            }
            Err(e) => {
                let _ = conn.execute("ROLLBACK", ()).await;
                return Err(e);
            }
        }
        conn.execute("PRAGMA user_version = 131", ())
            .await
            .map_err(db_err("m131 bump"))?;
        log::info!("[migration] Migration 131 applied: okf_concepts and okf_concept_links");
        Ok(())
    }

    /// Insert or replace one concept's provenance and its outbound link set in
    /// one transaction. A row for the same concept under another page id (an
    /// id from an earlier path) is replaced.
    pub async fn upsert_okf_concept(
        &self,
        page_id: &str,
        source_id: &str,
        concept_id: &str,
        frontmatter: &serde_json::Value,
        links: &[String],
    ) -> Result<(), WenlanError> {
        let frontmatter_json = serde_json::to_string(frontmatter)
            .map_err(|e| WenlanError::VectorDb(format!("okf frontmatter encode: {e}")))?;
        if let Some(d) = self.project_dispatch() {
            return d.write(super::project_writes::Mutation::Concept {
                page: page_id.into(), source: source_id.into(), id: concept_id.into(),
                json: frontmatter_json, links: links.to_vec(),
            }).await;
        }
        let conn = self.conn.lock().await;
        conn.execute("BEGIN", ()).await.map_err(db_err("okf upsert begin"))?;
        let result = Self::upsert_okf_concept_on(
            &conn, page_id, source_id, concept_id, &frontmatter_json, links,
        ).await;
        match result {
            Ok(()) => {
                commit_or_rollback(&conn)
                    .await
                    .map_err(db_err("okf upsert commit"))?;
                Ok(())
            }
            Err(e) => {
                let _ = conn.execute("ROLLBACK", ()).await;
                Err(e)
            }
        }
    }

    pub(super) async fn upsert_okf_concept_on(
        conn: &libsql::Connection,
        page_id: &str,
        source_id: &str,
        concept_id: &str,
        frontmatter_json: &str,
        links: &[String],
    ) -> Result<(), WenlanError> {
        let now = chrono::Utc::now().timestamp();
        super::project_writes::execute(conn,
            "DELETE FROM okf_concept_links WHERE page_id IN
                 (SELECT page_id FROM okf_concepts
                  WHERE source_id = ?1 AND concept_id = ?2 AND page_id != ?3)",
            libsql::params![source_id, concept_id, page_id],
        )
        .await
        .map_err(db_err("okf upsert stale links"))?;
        super::project_writes::execute(conn,
            "DELETE FROM okf_concepts
             WHERE source_id = ?1 AND concept_id = ?2 AND page_id != ?3",
            libsql::params![source_id, concept_id, page_id],
        )
        .await
        .map_err(db_err("okf upsert stale row"))?;
        super::project_writes::execute(conn,
            "INSERT INTO okf_concepts
                 (page_id, source_id, concept_id, concept_key, frontmatter_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(page_id) DO UPDATE SET
                 source_id = excluded.source_id,
                 concept_id = excluded.concept_id,
                 concept_key = excluded.concept_key,
                 frontmatter_json = excluded.frontmatter_json,
                 updated_at = excluded.updated_at",
            libsql::params![
                page_id,
                source_id,
                concept_id,
                concept_key(concept_id),
                frontmatter_json,
                now
            ],
        )
        .await
        .map_err(db_err("okf upsert concept"))?;
        super::project_writes::execute(conn,
            "DELETE FROM okf_concept_links WHERE page_id = ?1",
            libsql::params![page_id],
        )
        .await
        .map_err(db_err("okf upsert clear links"))?;
        for target in links {
            super::project_writes::execute(conn,
                "INSERT OR IGNORE INTO okf_concept_links
                     (page_id, target_concept_id, target_key)
                 VALUES (?1, ?2, ?3)",
                libsql::params![page_id, target.as_str(), concept_key(target)],
            )
            .await
            .map_err(db_err("okf upsert link"))?;
        }
        Ok(())
    }

    /// The stored provenance for a source page, if it is an imported concept.
    pub async fn get_okf_concept(
        &self,
        page_id: &str,
    ) -> Result<Option<OkfConceptRecord>, WenlanError> {
        let conn = self.context_read().await;
        let mut rows = conn
            .query(
                "SELECT page_id, source_id, concept_id, frontmatter_json, updated_at
                 FROM okf_concepts WHERE page_id = ?1",
                libsql::params![page_id],
            )
            .await
            .map_err(db_err("get_okf_concept"))?;
        let Some(row) = rows.next().await.map_err(db_err("get_okf_concept row"))? else {
            return Ok(None);
        };
        let frontmatter_json: String = row.get(3).map_err(db_err("okf frontmatter col"))?;
        Ok(Some(OkfConceptRecord {
            page_id: row.get(0).map_err(db_err("okf page_id col"))?,
            source_id: row.get(1).map_err(db_err("okf source_id col"))?,
            concept_id: row.get(2).map_err(db_err("okf concept_id col"))?,
            frontmatter: serde_json::from_str(&frontmatter_json).unwrap_or(serde_json::Value::Null),
            updated_at: row.get(4).map_err(db_err("okf updated_at col"))?,
        }))
    }

    /// The target concept ids a concept page links to, sorted.
    pub async fn okf_concept_link_targets(
        &self,
        page_id: &str,
    ) -> Result<Vec<String>, WenlanError> {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT target_concept_id FROM okf_concept_links
                 WHERE page_id = ?1 ORDER BY target_concept_id",
                libsql::params![page_id],
            )
            .await
            .map_err(db_err("okf_concept_link_targets"))?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().await.map_err(db_err("okf link target row"))? {
            out.push(row.get(0).map_err(db_err("okf link target col"))?);
        }
        Ok(out)
    }

    /// Remove a concept's provenance and link rows. Returns whether a concept
    /// row existed.
    pub async fn delete_okf_concept(&self, page_id: &str) -> Result<bool, WenlanError> {
        let conn = self.conn.lock().await;
        conn.execute(
            "DELETE FROM okf_concept_links WHERE page_id = ?1",
            libsql::params![page_id],
        )
        .await
        .map_err(db_err("delete_okf_concept links"))?;
        let removed = conn
            .execute(
                "DELETE FROM okf_concepts WHERE page_id = ?1",
                libsql::params![page_id],
            )
            .await
            .map_err(db_err("delete_okf_concept"))?;
        Ok(removed > 0)
    }

    /// Remove every concept row of a source (source removal). Returns the
    /// number of concept rows removed.
    pub async fn delete_okf_concepts_for_source(
        &self,
        source_id: &str,
    ) -> Result<u64, WenlanError> {
        let conn = self.conn.lock().await;
        conn.execute(
            "DELETE FROM okf_concept_links WHERE page_id IN
                 (SELECT page_id FROM okf_concepts WHERE source_id = ?1)",
            libsql::params![source_id],
        )
        .await
        .map_err(db_err("delete_okf_concepts_for_source links"))?;
        conn.execute(
            "DELETE FROM okf_concepts WHERE source_id = ?1",
            libsql::params![source_id],
        )
        .await
        .map_err(db_err("delete_okf_concepts_for_source"))
    }

    /// Move a concept row to a new page id and concept id after a same-bytes
    /// rename rebinds its source page. Returns whether a row moved.
    pub async fn rekey_okf_concept(
        &self,
        old_page_id: &str,
        new_page_id: &str,
        new_concept_id: &str,
    ) -> Result<bool, WenlanError> {
        let conn = self.conn.lock().await;
        conn.execute("BEGIN", ())
            .await
            .map_err(db_err("okf rekey begin"))?;
        let result: Result<u64, WenlanError> = async {
            if old_page_id != new_page_id {
                conn.execute(
                    "DELETE FROM okf_concept_links WHERE page_id = ?1",
                    libsql::params![new_page_id],
                )
                .await
                .map_err(db_err("okf rekey clear new links"))?;
                conn.execute(
                    "DELETE FROM okf_concepts WHERE page_id = ?1",
                    libsql::params![new_page_id],
                )
                .await
                .map_err(db_err("okf rekey clear new row"))?;
            }
            let moved = conn
                .execute(
                    "UPDATE okf_concepts
                     SET page_id = ?2, concept_id = ?3, concept_key = ?4, updated_at = ?5
                     WHERE page_id = ?1",
                    libsql::params![
                        old_page_id,
                        new_page_id,
                        new_concept_id,
                        concept_key(new_concept_id),
                        chrono::Utc::now().timestamp()
                    ],
                )
                .await
                .map_err(db_err("okf rekey row"))?;
            conn.execute(
                "UPDATE okf_concept_links SET page_id = ?2 WHERE page_id = ?1",
                libsql::params![old_page_id, new_page_id],
            )
            .await
            .map_err(db_err("okf rekey links"))?;
            Ok(moved)
        }
        .await;
        match result {
            Ok(moved) => {
                commit_or_rollback(&conn)
                    .await
                    .map_err(db_err("okf rekey commit"))?;
                Ok(moved > 0)
            }
            Err(e) => {
                let _ = conn.execute("ROLLBACK", ()).await;
                Err(e)
            }
        }
    }

    /// Page ids of a source's concepts linking to any of `concept_ids`,
    /// matched case-insensitively like resolution's fallback. Sorted and
    /// deduplicated.
    pub async fn okf_pages_linking_to(
        &self,
        source_id: &str,
        concept_ids: &[String],
    ) -> Result<Vec<String>, WenlanError> {
        let conn = self.conn.lock().await;
        let mut out = std::collections::BTreeSet::new();
        for concept_id in concept_ids {
            let mut rows = conn
                .query(
                    "SELECT l.page_id FROM okf_concept_links l
                     JOIN okf_concepts c ON c.page_id = l.page_id
                     WHERE c.source_id = ?1 AND l.target_key = ?2",
                    libsql::params![source_id, concept_key(concept_id)],
                )
                .await
                .map_err(db_err("okf linking pages"))?;
            while let Some(row) = rows.next().await.map_err(db_err("okf linking row"))? {
                out.insert(row.get::<String>(0).map_err(db_err("okf linking col"))?);
            }
        }
        Ok(out.into_iter().collect())
    }

    /// Every imported concept as `(page id, source id, concept id)`.
    ///
    /// The OKF export uses this to resolve a link an imported concept body
    /// still carries in its ORIGINAL bundle's terms -- `/concepts/b.md` --
    /// to wherever the export puts that concept's page now. Without it the
    /// exported bundle keeps a link to a path it does not contain.
    pub async fn okf_concept_paths(&self) -> Result<Vec<(String, String, String)>, WenlanError> {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT page_id, source_id, concept_id FROM okf_concepts
                 ORDER BY source_id, concept_id",
                (),
            )
            .await
            .map_err(db_err("okf concept paths"))?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().await.map_err(db_err("okf concept path row"))? {
            out.push((
                row.get::<String>(0)
                    .map_err(db_err("okf concept path col"))?,
                row.get::<String>(1)
                    .map_err(db_err("okf concept path col"))?,
                row.get::<String>(2)
                    .map_err(db_err("okf concept path col"))?,
            ));
        }
        Ok(out)
    }

    /// Re-resolve the links of every concept page of `source_id` that links
    /// to one of `concept_ids`, plus `also_page_ids`, from their stored
    /// content. Call after a concept arrives, is removed, or moves, so a
    /// forward link resolves and a link to a removed page retires its edge.
    /// Returns how many pages were refreshed.
    pub async fn refresh_okf_concept_linkers(
        &self,
        source_id: &str,
        concept_ids: &[String],
        also_page_ids: &[String],
    ) -> Result<usize, WenlanError> {
        let mut page_ids: std::collections::BTreeSet<String> = self
            .okf_pages_linking_to(source_id, concept_ids)
            .await?
            .into_iter()
            .collect();
        page_ids.extend(also_page_ids.iter().cloned());
        let mut refreshed = 0;
        for page_id in page_ids {
            if let ([arrival], []) = (concept_ids, also_page_ids) {
                if self.try_project_concept_links(&page_id, Some((source_id, arrival))).await? {
                    refreshed += 1;
                    continue;
                }
            }
            let Some(page) = self.get_page(&page_id).await? else {
                continue;
            };
            self.refresh_page_wikilinks(&page_id, &page.content).await?;
            refreshed += 1;
        }
        Ok(refreshed)
    }

    // Only the dedicated project writer owns this route. A new target can
    // resolve one exact orphan without rebuilding every other link of a hub.
    // Full writes still materialize the complete set. Both operate under the
    // same writer transaction, so an old read cannot re-introduce an orphan
    // after the target has already arrived.
    pub(super) async fn try_project_concept_links(
        &self,
        page: &str,
        arrival: Option<(&str, &str)>,
    ) -> Result<bool, WenlanError> {
        use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
        let Some(dispatch) = self.project_dispatch() else {
            return Ok(false);
        };
        let applied = Arc::new(AtomicBool::new(false));
        dispatch.write(super::project_writes::Mutation::ConceptLinks {
            page: page.to_owned(),
            arrival: arrival.map(|(source, id)| (source.to_owned(), id.to_owned())),
            applied: applied.clone(),
        }).await?;
        Ok(applied.load(Ordering::Acquire))
    }

    pub(super) async fn project_concept_links_on(
        conn: &libsql::Connection,
        page: &str,
        arrival: Option<(String, String)>,
    ) -> Result<bool, WenlanError> {
        let mut rows = conn.query(
            "SELECT p.space, c.source_id FROM pages p
             JOIN okf_concepts c ON c.page_id=p.id
             WHERE p.id=?1 AND p.status='active' AND p.space IS NOT NULL
               AND p.space=COALESCE(p.workspace,p.space) AND instr(p.content,'[[')=0
               AND p.creation_kind='source' AND json_valid(c.frontmatter_json)
               AND json_extract(c.frontmatter_json,'$.wenlan_batch.version')=1",
            libsql::params![page],
        ).await.map_err(db_err("project link source"))?;
        let Some(row) = rows.next().await.map_err(db_err("project link source row"))? else {
            return Ok(false);
        };
        let space: String = row.get(0).map_err(db_err("project link space"))?;
        let source: String = row.get(1).map_err(db_err("project link registry"))?;
        drop(rows);
        let Some((owner, label)) = arrival else {
            let resolved = Self::okf_links_on(conn, page, Some(&space)).await?;
            let mut links = Vec::with_capacity(resolved.len());
            merge_okf_links(&mut links, resolved);
            Self::replace_page_links_on(conn, page, &links, false)
                .await.map_err(db_err("project outbound links"))?;
            return Ok(true);
        };
        let key = Self::page_title_key(&label);
        if owner != source || key != label || !label.is_ascii() {
            return Ok(false);
        }
        // A new version of a target often arrives with the exact same ID.
        // Check inside the writer savepoint. Never retire and then recreate
        // a whole hub just to assert an already live, unambiguous edge.
        // Mixed, obsolete, duplicated and cross-space links still fall back.
        // Probe the destination and folded label separately. The old OR
        // walked every outgoing edge for each new target of the same hub.
        // dst_id is NOT NULL; a label on any other target remains ambiguous.
        let mut current = conn.query(
            "SELECT 1 FROM okf_concept_links l
             JOIN okf_concepts t ON t.source_id=?3 AND t.concept_id=l.target_concept_id
             JOIN pages dst ON dst.id=t.page_id AND dst.status='active' AND dst.space=?4
             WHERE l.page_id=?1 AND l.target_key=?2 AND l.target_concept_id=?2 AND dst.id<>?1
               AND NOT EXISTS (SELECT 1 FROM okf_concept_links a
                    WHERE a.page_id=?1 AND a.target_key=?2 AND a.target_concept_id<>?2)
               AND NOT EXISTS (SELECT 1 FROM page_links o
                    WHERE o.source_page_id=?1 AND o.label_key=?2)
               AND (SELECT COUNT(*)=1 AND MIN(e.dst_id=dst.id AND e.src_kind='page'
                       AND e.dst_kind='page' AND e.space=?4 AND e.lineage='synthesis'
                       AND CASE WHEN json_valid(e.payload)
                           THEN json_extract(e.payload,'$.label') IS ?2 ELSE 0 END)
                    FROM edges e
                    WHERE e.src_id=?1 AND e.edge_type='links' AND e.valid_until IS NULL
                      AND e.dst_id=dst.id)
               AND NOT EXISTS (SELECT 1 FROM edges e
                    WHERE e.src_id=?1 AND e.edge_type='links' AND e.valid_until IS NULL
                      AND CASE WHEN json_valid(e.payload) THEN lower(json_extract(e.payload,'$.label')) END=?2
                      AND e.dst_id<>dst.id)",
            libsql::params![page, key.as_str(), source.as_str(), space.as_str()],
        ).await.map_err(db_err("project current backlink"))?;
        if current.next().await.map_err(db_err("project current link row"))?.is_some() {
            return Ok(true);
        }
        drop(current);
        let mut rows = conn.query(
            "SELECT dst.id FROM page_links o
             JOIN okf_concept_links l ON l.page_id=o.source_page_id
                  AND l.target_concept_id=o.label AND l.target_key=o.label_key
             JOIN okf_concepts t ON t.source_id=?3 AND t.concept_id=l.target_concept_id
             JOIN pages dst ON dst.id=t.page_id AND dst.status='active' AND dst.space=?4
             WHERE o.source_page_id=?1 AND o.label_key=?2 AND o.label=?2
               AND o.target_page_id IS NULL AND dst.id<>?1
               AND NOT EXISTS (SELECT 1 FROM okf_concept_links a
                   WHERE a.page_id=?1 AND a.target_key=?2 AND a.target_concept_id<>?2)
               AND NOT EXISTS (SELECT 1 FROM edges e
                   WHERE e.src_id=?1 AND e.edge_type='links' AND e.valid_until IS NULL
                     AND e.dst_id=dst.id)
               AND NOT EXISTS (SELECT 1 FROM edges e
                   WHERE e.src_id=?1 AND e.edge_type='links' AND e.valid_until IS NULL
                     AND CASE WHEN json_valid(e.payload) THEN lower(json_extract(e.payload,'$.label')) END=?2)",
            libsql::params![page, key.as_str(), source, space.as_str()],
        ).await.map_err(db_err("project incoming link"))?;
        let Some(row) = rows.next().await.map_err(db_err("project incoming row"))? else {
            return Ok(false);
        };
        let target: String = row.get(0).map_err(db_err("project incoming target"))?;
        drop(rows);
        let patch = serde_json::json!({ "label": label }).to_string();
        Self::dual_write_edge_with_payload(
            conn, "links", "page", page, "page", &target, &key, "synthesis", &space,
            false, None, None, None, Some(&patch),
        ).await.map_err(db_err("project resolve edge"))?;
        let removed = super::project_writes::execute(conn,
            "DELETE FROM page_links WHERE source_page_id=?1 AND label_key=?2 AND target_page_id IS NULL",
            libsql::params![page, key],
        ).await.map_err(db_err("project remove orphan"))?;
        if removed != 1 {
            return Err(WenlanError::Conflict("project link changed during resolution".into()));
        }
        Ok(true)
    }

    /// The concept links of `page_id` resolved to pages, for merging into the
    /// page's wikilink set. Empty when the page is not an imported concept.
    ///
    /// A target resolves within the linking concept's source and within
    /// `scope` (the Space rule wikilinks use): exact concept id first, else a
    /// case-insensitive match when exactly one concept has it. The target page
    /// must be active. Anything else is an unresolved link labeled with the
    /// target concept id. A link to the page itself is dropped.
    ///
    /// The `okf_concepts` row is the liveness authority, not `stale_reason`:
    /// the sync deletes the row when a concept is removed or deprecated, and
    /// a concept that later returns keeps its page's `source_removed` mark
    /// (the source replace path never clears it) while being live again.
    pub(crate) async fn okf_links_for_page(
        &self,
        page_id: &str,
        scope: Option<&str>,
    ) -> Result<Vec<Wikilink>, WenlanError> {
        let conn = self.conn.lock().await;
        Self::okf_links_on(&conn, page_id, scope).await
    }

    async fn okf_links_on(
        conn: &libsql::Connection,
        page_id: &str,
        scope: Option<&str>,
    ) -> Result<Vec<Wikilink>, WenlanError> {
        // Both keys use Rust's Unicode lowercase at registration. Resolve
        // the whole page in one indexed join. Inactive/out-of-Space matches
        // do not count toward ambiguity, and an exact live id wins a tie.
        const RESOLVE: &str = "SELECT l.target_concept_id,
                    COALESCE(MAX(CASE WHEN c.concept_id=l.target_concept_id THEN p.id END),
                             CASE WHEN COUNT(p.id)=1 THEN MIN(p.id) END)
             FROM okf_concept_links l
             JOIN okf_concepts src ON src.page_id=l.page_id
             LEFT JOIN okf_concepts c ON c.source_id=src.source_id AND c.concept_key=l.target_key
             LEFT JOIN pages p ON p.id=c.page_id AND p.status='active' AND p.space=COALESCE(?2, ?3)
             WHERE l.page_id=?1 GROUP BY l.target_concept_id ORDER BY l.target_concept_id";
        let mut rows = conn
            .query(RESOLVE, libsql::params![page_id, scope, UNFILED_SPACE_ID])
            .await
            .map_err(db_err("okf links resolve"))?;
        let mut links = Vec::new();
        while let Some(row) = rows.next().await.map_err(db_err("okf links row"))? {
            let target_page_id: Option<String> = row.get(1).map_err(db_err("okf links page"))?;
            if target_page_id.as_deref() != Some(page_id) {
                links.push(Wikilink {
                    label: row.get(0).map_err(db_err("okf links label"))?,
                    target_page_id,
                });
            }
        }
        Ok(links)
    }
}

/// Merge concept links into a wikilink set without breaking `page_links`'
/// `(source_page_id, label_key)` key or minting two edges to one page: a
/// concept link is dropped when its label (case-insensitive) or its resolved
/// target is already present.
pub(crate) fn merge_okf_links(links: &mut Vec<Wikilink>, okf_links: Vec<Wikilink>) {
    use std::collections::HashSet;
    let mut labels: HashSet<_> = links.iter().map(|l| l.label.to_lowercase()).collect();
    let mut targets: HashSet<_> = links.iter().filter_map(|l| l.target_page_id.clone()).collect();
    for link in okf_links {
        let key = link.label.to_lowercase();
        if labels.contains(&key) || link.target_page_id.as_ref().is_some_and(|id| targets.contains(id)) {
            continue;
        }
        // Do not reserve either key for a rejected candidate.
        labels.insert(key);
        if let Some(id) = &link.target_page_id {
            targets.insert(id.clone());
        }
        links.push(link);
    }
}

#[cfg(test)]
#[path = "okf_concepts_test.rs"]
mod tests;
