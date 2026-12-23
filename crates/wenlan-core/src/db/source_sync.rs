// SPDX-License-Identifier: Apache-2.0

use super::{FileSyncState, MemoryDB};
use crate::error::WenlanError;

impl MemoryDB {
    /// Recover only old, terminal extraction skips which now pass the
    /// normal importer against the very same approved projection.
    pub async fn retry_project_renderings(&self, source: &str, root: &std::path::Path)
        -> Result<usize, WenlanError> {
        use crate::sources::okf;
        use rayon::prelude::*;
        let err = |e| WenlanError::VectorDb(format!("project rendering: {e}"));
        let mut held = Vec::new();
        {
            let conn = self.conn.lock().await;
            let mut rows = conn.query(
                "SELECT file_path,content_hash,error_detail FROM document_enrichment_queue
                 WHERE source_id=?1 AND status='done' AND last_completed_chunk=-1
                   AND content_hash IS NOT NULL AND (error_detail LIKE 'extracted text too short:%'
                   OR error_detail='Matched noise pattern: system_prompt_markers')",
                [source]).await.map_err(err)?;
            while let Some(row) = rows.next().await.map_err(err)? {
                held.push((row.get::<String>(0).map_err(err)?, row.get::<String>(1).map_err(err)?,
                    row.get::<String>(2).map_err(err)?));
            }
        }
        if held.is_empty() { return Ok(0); }
        let dir = root.to_owned();
        let id = source.to_owned();
        let approved = tokio::task::spawn_blocking(move || {
            held.into_par_iter().filter(|(file, hash, _)| {
                let path = std::path::Path::new(file);
                if path.parent() != Some(dir.as_path()) || !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
                    return false;
                }
                let okf::ConceptOutcome::Ingested { concept, documents } =
                    okf::concept_file_to_documents(&id, path, &dir, None) else { return false };
                concept.frontmatter["wenlan_batch"]["version"] == 1
                    && crate::project_batch::check_receipt(&dir, &concept.concept_id, hash).is_ok()
                    && !documents.is_empty()
                    && documents.iter().all(|d| d.content_hash.as_ref()==Some(hash))
            }).collect::<Vec<_>>()
        }).await.map_err(|e| WenlanError::VectorDb(e.to_string()))?;
        let conn = self.conn.lock().await;
        let mut count = 0;
        for (file, hash, reason) in approved {
            count += conn.execute(
                "UPDATE document_enrichment_queue SET status='pending',attempt_count=0,
                 next_retry_at=NULL,error_detail=NULL,updated_at=?5
                 WHERE source_id=?1 AND file_path=?2 AND content_hash=?3 AND error_detail=?4
                   AND status='done' AND last_completed_chunk=-1",
                libsql::params![source,file,hash,reason,chrono::Utc::now().timestamp()]
            ).await.map_err(err)? as usize;
        }
        Ok(count)
    }

    /// A paused document is not a paused source. Never report another
    /// project's pause. Keep receipt waits visible until their manifest
    /// arrives, but do not tell the transport to back off while work is ready.
    pub async fn project_sync_pause(&self, source: &str, backlog: bool) -> Result<Option<String>, WenlanError> {
        let err = |e| WenlanError::VectorDb(format!("project sync status: {e}"));
        let conn = self.conn.lock().await;
        let mut rows = conn.query(
            "SELECT COALESCE(error_detail,'document enrichment paused') FROM document_enrichment_queue
             WHERE source_id=?1 AND status!='done' AND status='paused'
               AND (attempt_count>=?2 OR error_detail IS NOT 'missing or stale project receipt'
                    OR (?3=0 AND NOT EXISTS (
                        SELECT 1 FROM document_enrichment_queue ready
                        WHERE ready.source_id=?1 AND ready.status!='done' AND ready.last_completed_chunk=-1
                          AND ready.status IN ('pending','in_progress')
                    )))
             ORDER BY (attempt_count>=?2) DESC,
                      (error_detail IS 'missing or stale project receipt'), next_retry_at, rowid
             LIMIT 1",
            libsql::params![source,Self::DOC_ENRICHMENT_MAX_ATTEMPTS,i64::from(backlog)],
        ).await.map_err(err)?;
        rows.next().await.map_err(err)?
            .map(|row| row.get::<String>(0).map_err(err)).transpose()
    }

    /// A receipt waiting for publication is not a runnable worker slot. It
    /// still counts toward outstanding work and must be retried after swap.
    pub async fn awaiting_project_manifest(&self, source: &str) -> Result<u64, WenlanError> {
        let err = |e| WenlanError::VectorDb(format!("manifest wait count: {e}"));
        let conn = self.conn.lock().await;
        let mut rows = conn.query(
            "SELECT count(*) FROM document_enrichment_queue
             WHERE source_id=?1 AND status!='done' AND last_completed_chunk<0 AND status='paused'
               AND error_detail='missing or stale project receipt' AND attempt_count<?2",
            libsql::params![source, Self::DOC_ENRICHMENT_MAX_ATTEMPTS],
        ).await.map_err(err)?;
        let row = rows.next().await.map_err(err)?.ok_or_else(||
            WenlanError::VectorDb("missing manifest count".into()))?;
        Ok(row.get::<i64>(0).map_err(err)?.max(0) as u64)
    }

    /// One SQLite statement and one durability boundary per admission group,
    /// not one transaction per file. Never reset an unchanged generation,
    /// or steal a claim that was taken between the scan and this statement.
    pub async fn enqueue_project_documents(
        &self,
        source: &str,
        documents: &[(String, String)],
    ) -> Result<usize, WenlanError> {
        if documents.is_empty() {
            return Ok(0);
        }
        let input = serde_json::to_string(documents)
            .map_err(|e| WenlanError::VectorDb(format!("project admission: {e}")))?;
        let conn = self.conn.lock().await;
        let n = conn.execute(
            "INSERT INTO document_enrichment_queue
               (source_id,file_path,status,content_hash,last_completed_chunk,
                attempt_count,next_retry_at,error_detail,enqueued_at,updated_at)
             SELECT ?1, json_extract(value,'$[0]'), 'pending', json_extract(value,'$[1]'),
                    -1, 0, NULL, NULL, ?3, ?3 FROM json_each(?2) WHERE true
             ON CONFLICT(source_id,file_path) DO UPDATE SET
               status='pending',content_hash=excluded.content_hash,
               last_completed_chunk=-1,attempt_count=0,next_retry_at=NULL,
               error_detail=NULL,updated_at=excluded.updated_at
             WHERE document_enrichment_queue.status!='in_progress'
               AND document_enrichment_queue.content_hash IS NOT excluded.content_hash",
            libsql::params![source, input, chrono::Utc::now().timestamp()],
        ).await.map_err(|e| WenlanError::VectorDb(format!("project admission: {e}")))?;
        Ok(n as usize)
    }

    /// Claim at most the caller's current work window. Paused paths go through
    /// claim_fresh_document's independent receipt/retry checks, not this SQL.
    pub async fn claim_project_documents(
        &self,
        source: &str,
        paths: &[String],
    ) -> Result<std::collections::HashMap<String, super::DocEnrichmentQueueEntry>, WenlanError> {
        let err = |e| WenlanError::VectorDb(format!("project claims: {e}"));
        let input = serde_json::to_string(paths)
            .map_err(|e| WenlanError::VectorDb(format!("project claim paths: {e}")))?;
        let conn = self.conn.lock().await;
        let now = chrono::Utc::now().timestamp();
        let mut result = std::collections::HashMap::new();
        let mut rows = conn.query(
            "UPDATE document_enrichment_queue SET status='in_progress', updated_at=?3
             WHERE source_id=?1 AND file_path IN (SELECT value FROM json_each(?2))
               AND status='pending' AND last_completed_chunk=-1
             RETURNING file_path,content_hash,attempt_count,next_retry_at,error_detail,enqueued_at",
            libsql::params![source, input, now],
        ).await.map_err(err)?;
        while let Some(row) = rows.next().await.map_err(err)? {
            let path = row.get::<String>(0).map_err(err)?;
            result.insert(path.clone(), super::DocEnrichmentQueueEntry {
                source_id: source.to_owned(),
                file_path: path,
                status: "in_progress".into(),
                content_hash: row.get(1).map_err(err)?,
                last_completed_chunk: -1,
                attempt_count: row.get(2).map_err(err)?,
                next_retry_at: row.get(3).map_err(err)?,
                error_detail: row.get(4).map_err(err)?,
                enqueued_at: row.get(5).map_err(err)?,
                updated_at: now,
            });
        }
        Ok(result)
    }

    /// One read per sync instead of one lookup per waiting file. Keep
    /// pending paths visible even when an older mtime receipt matches.
    pub async fn unfinished_project_paths(
        &self,
        source: &str,
    ) -> Result<std::collections::HashSet<String>, WenlanError> {
        let err = |e| WenlanError::VectorDb(format!("project pending: {e}"));
        let conn = self.conn.lock().await;
        let mut rows=conn.query("SELECT file_path FROM document_enrichment_queue WHERE source_id=?1 AND status!='done'",libsql::params![source.to_string()]).await.map_err(err)?;
        let mut paths = std::collections::HashSet::new();
        while let Some(row) = rows.next().await.map_err(err)? {
            paths.insert(row.get::<String>(0).map_err(err)?);
        }
        Ok(paths)
    }
    /// Same mtime fast path as directory sync, but without a DB round trip and
    /// a blocking task per file. Never treats a missing or unreadable file as
    /// unchanged. The caller still reconciles aliases and disappeared paths.
    pub async fn unchanged_project_paths(
        &self,
        source: &str,
    ) -> Result<std::collections::HashSet<String>, WenlanError> {
        use rayon::prelude::*;
        let err = |e| WenlanError::VectorDb(format!("project sync inventory: {e}"));
        let mut tracked = Vec::new();
        {
            let conn = self.conn.lock().await;
            let mut rows = conn
                .query(
                    "SELECT file_path,mtime_ns FROM source_sync_state WHERE source_id=?1",
                    libsql::params![source.to_owned()],
                )
                .await
                .map_err(err)?;
            while let Some(row) = rows.next().await.map_err(err)? {
                tracked.push((
                    row.get::<String>(0).map_err(err)?,
                    row.get::<i64>(1).map_err(err)?,
                ));
            }
        }
        tokio::task::spawn_blocking(move || {
            tracked
                .into_par_iter()
                .filter_map(|(file, mtime)| {
                    let ts = std::fs::metadata(&file)
                        .ok()?
                        .modified()
                        .ok()?
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()?;
                    (ts.as_nanos() as i64 == mtime).then_some(file)
                })
                .collect()
        })
        .await
        .map_err(|e| WenlanError::VectorDb(format!("project stat: {e}")))
    }
    /// Insert or update sync state for a file tracked by a knowledge source.
    pub async fn upsert_sync_state(
        &self,
        source_id: &str,
        file_path: &str,
        mtime_ns: i64,
        content_hash: &str,
    ) -> Result<(), WenlanError> {
        let conn = self.conn.lock().await;
        let now = chrono::Utc::now().timestamp();
        conn.execute(
            "INSERT INTO source_sync_state (source_id, file_path, mtime_ns, content_hash, last_synced_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(source_id, file_path) DO UPDATE SET
                mtime_ns = excluded.mtime_ns,
                content_hash = excluded.content_hash,
                last_synced_at = excluded.last_synced_at",
            libsql::params![
                source_id.to_string(),
                file_path.to_string(),
                mtime_ns,
                content_hash.to_string(),
                now
            ],
        )
        .await
        .map_err(|e| WenlanError::VectorDb(format!("upsert_sync_state: {}", e)))?;
        Ok(())
    }

    /// Get sync state for a specific file in a source.
    pub async fn get_sync_state(
        &self,
        source_id: &str,
        file_path: &str,
    ) -> Result<Option<FileSyncState>, WenlanError> {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT source_id, file_path, mtime_ns, content_hash, last_synced_at
                 FROM source_sync_state WHERE source_id = ?1 AND file_path = ?2",
                libsql::params![source_id.to_string(), file_path.to_string()],
            )
            .await
            .map_err(|e| WenlanError::VectorDb(format!("get_sync_state: {}", e)))?;
        if let Some(row) = rows
            .next()
            .await
            .map_err(|e| WenlanError::VectorDb(format!("get_sync_state row: {}", e)))?
        {
            Ok(Some(FileSyncState {
                source_id: row
                    .get::<String>(0)
                    .map_err(|e| WenlanError::VectorDb(format!("sync source_id: {e}")))?,
                file_path: row
                    .get::<String>(1)
                    .map_err(|e| WenlanError::VectorDb(format!("sync file_path: {e}")))?,
                mtime_ns: row
                    .get::<i64>(2)
                    .map_err(|e| WenlanError::VectorDb(format!("sync mtime_ns: {e}")))?,
                content_hash: row
                    .get::<String>(3)
                    .map_err(|e| WenlanError::VectorDb(format!("sync content_hash: {e}")))?,
                last_synced_at: row
                    .get::<i64>(4)
                    .map_err(|e| WenlanError::VectorDb(format!("sync last_synced_at: {e}")))?,
            }))
        } else {
            Ok(None)
        }
    }

    /// List all tracked file paths for a source.
    pub async fn list_sync_state_paths(&self, source_id: &str) -> Result<Vec<String>, WenlanError> {
        let conn = self.conn.lock().await;
        let mut rows = conn
            .query(
                "SELECT file_path FROM source_sync_state WHERE source_id = ?1",
                libsql::params![source_id.to_string()],
            )
            .await
            .map_err(|e| WenlanError::VectorDb(format!("list_sync_state_paths: {}", e)))?;
        let mut paths = Vec::new();
        while let Some(row) = rows
            .next()
            .await
            .map_err(|e| WenlanError::VectorDb(format!("list_sync_state_paths row: {}", e)))?
        {
            paths.push(
                row.get::<String>(0)
                    .map_err(|e| WenlanError::VectorDb(format!("sync path: {e}")))?,
            );
        }
        Ok(paths)
    }

    /// Delete sync state for a specific file in a source.
    pub async fn delete_sync_state(
        &self,
        source_id: &str,
        file_path: &str,
    ) -> Result<(), WenlanError> {
        let conn = self.conn.lock().await;
        conn.execute(
            "DELETE FROM source_sync_state WHERE source_id = ?1 AND file_path = ?2",
            libsql::params![source_id.to_string(), file_path.to_string()],
        )
        .await
        .map_err(|e| WenlanError::VectorDb(format!("delete_sync_state: {}", e)))?;
        Ok(())
    }

    /// Delete all sync state entries for a source.
    pub async fn delete_all_sync_state(&self, source_id: &str) -> Result<(), WenlanError> {
        let conn = self.conn.lock().await;
        conn.execute(
            "DELETE FROM source_sync_state WHERE source_id = ?1",
            libsql::params![source_id.to_string()],
        )
        .await
        .map_err(|e| WenlanError::VectorDb(format!("delete_all_sync_state: {}", e)))?;
        Ok(())
    }
}
