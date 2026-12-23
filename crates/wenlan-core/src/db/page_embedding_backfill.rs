//! Page-vector recovery shares the memory recovery scheduler, not its
//! representation. Never compute under the connection lock or replace
//! a newer page. Successful windows survive interruptions.
use super::*;

struct PendingPage {
    row: i64,
    id: String,
    title: String,
    summary: Option<String>,
    body: String,
}

fn failure(e: libsql::Error) -> WenlanError {
    WenlanError::VectorDb(format!("page vector recovery: {e}"))
}

impl MemoryDB {
    async fn verify_page_dimension(&self, dimension: usize) -> Result<(), WenlanError> {
        let conn = self.conn.lock().await;
        let mut columns = conn
            .query("PRAGMA table_info(pages)", ())
            .await
            .map_err(failure)?;
        while let Some(col) = columns.next().await.map_err(failure)? {
            if col.get::<String>(1).map_err(failure)? == "embedding" {
                let ty = col.get::<String>(2).map_err(failure)?;
                let expected = format!("F32_BLOB({dimension})");
                if ty.eq_ignore_ascii_case(&expected) {
                    return Ok(());
                }
                return Err(WenlanError::VectorDb(format!(
                    "pages.embedding is {ty}; encoder requires {expected}"
                )));
            }
        }
        Err(WenlanError::VectorDb("missing pages.embedding".into()))
    }

    async fn pending_pages(
        &self,
        start: i64,
        last: i64,
        limit: usize,
    ) -> Result<Vec<PendingPage>, WenlanError> {
        let conn = self.conn.lock().await;
        let mut cursor = conn
            .query(
                "SELECT rowid,id,title,summary,content FROM pages
             WHERE rowid BETWEEN ?1 AND ?2 AND embedding IS NULL AND status != 'draft'
             ORDER BY rowid LIMIT ?3",
                libsql::params![start, last, limit as i64],
            )
            .await
            .map_err(failure)?;
        let mut out = Vec::new();
        while let Some(row) = cursor.next().await.map_err(failure)? {
            out.push(PendingPage {
                row: row.get(0).map_err(failure)?,
                id: row.get(1).map_err(failure)?,
                title: row.get(2).map_err(failure)?,
                summary: row.get(3).map_err(failure)?,
                body: row.get(4).map_err(failure)?,
            });
        }
        Ok(out)
    }

    async fn commit_page_vectors(
        &self,
        pages: Vec<PendingPage>,
        vectors: Vec<Option<Vec<f32>>>,
        dimension: usize,
    ) -> Result<usize, WenlanError> {
        if pages.len() != vectors.len()
            || vectors.iter().any(|v| {
                v.as_ref()
                    .is_none_or(|v| v.len() != dimension || !v.iter().all(|x| x.is_finite()))
            })
        {
            return Err(WenlanError::Embedding(
                "missing or invalid page vectors".into(),
            ));
        }
        let binary = dimension == 1024 && std::env::var_os("WENLAN_BINARY_BACKFILL").is_some();
        let value = if binary { "?1" } else { "vector32(?1)" };
        // Prepare values outside the writer lock, including conversion.
        let encoded: Vec<_> = vectors
            .into_iter()
            .flatten()
            .map(|v| {
                if binary {
                    libsql::Value::Blob(v.iter().flat_map(|x| x.to_le_bytes()).collect())
                } else {
                    libsql::Value::Text(Self::vec_to_sql(&v))
                }
            })
            .collect();
        let conn = self.conn.lock().await;
        let statement = conn
            .prepare(&format!(
                "UPDATE pages SET embedding={value} WHERE rowid=?2 AND id=?3
             AND embedding IS NULL AND status!='draft'
             AND title IS ?4 AND summary IS ?5 AND content IS ?6"
            ))
            .await
            .map_err(failure)?;
        conn.execute("BEGIN", ()).await.map_err(failure)?;
        let mut written = 0;
        for (page, vector) in pages.into_iter().zip(encoded) {
            statement.reset();
            match statement
                .execute(libsql::params![
                    vector,
                    page.row,
                    page.id,
                    page.title,
                    page.summary,
                    page.body
                ])
                .await
            {
                Ok(n) => written += n as usize,
                Err(e) => {
                    let _ = conn.execute("ROLLBACK", ()).await;
                    return Err(failure(e));
                }
            }
        }
        commit_or_rollback(&conn).await.map_err(failure)?;
        Ok(written)
    }

    /// Walk a finite rowid interval, without OFFSET or retaining a snapshot
    /// during inference. A subsequent run discovers all still-null vectors.
    pub async fn backfill_page_embeddings(&self) -> Result<usize, WenlanError> {
        let last: i64 = {
            let conn = self.conn.lock().await;
            let mut cursor = conn
                .query("SELECT MAX(rowid) FROM pages", ())
                .await
                .map_err(failure)?;
            let Some(row) = cursor.next().await.map_err(failure)? else {
                return Ok(0);
            };
            let Some(value) = row.get::<Option<i64>>(0).map_err(failure)? else {
                return Ok(0);
            };
            value
        };
        let mut start = i64::MIN;
        let mut total = 0;
        let dimension = if std::env::var_os("WENLAN_GIGA").is_some() {
            1024
        } else {
            EMBEDDING_DIM
        };
        loop {
            let pages = self
                .pending_pages(start, last, recovery_batch_limit())
                .await?;
            let Some(end) = pages.last().map(|p| p.row) else {
                break;
            };
            if !self.embedder_ready() {
                return Err(embedding_model_unavailable());
            }
            if start == i64::MIN {
                self.verify_page_dimension(dimension).await?;
            }
            let inputs = pages
                .iter()
                .map(|p| {
                    crate::pages::page_embedding_text(
                        &p.title,
                        p.summary.as_deref().filter(|s| !s.is_empty()),
                        &p.body,
                    )
                })
                .collect();
            let vectors = self.generate_embeddings_by_length(inputs).await?;
            total += self.commit_page_vectors(pages, vectors, dimension).await?;
            if end == last {
                break;
            }
            start = end + 1;
        }
        Ok(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn conditional_windows_skip_changed_rows_and_rollback_errors() -> Result<(), WenlanError>
    {
        let tmp = tempfile::tempdir().unwrap();
        let db = MemoryDB::new_with_embedding_recovery(
            tmp.path(),
            std::sync::Arc::new(crate::NoopEmitter),
            MemoryEmbeddingRecovery::Deferred,
        )
        .await?;
        for id in ["a", "b", "c"] {
            db.insert_page(
                id,
                id,
                None,
                "body",
                None,
                None,
                &[],
                "2026-12-22T10:00:00Z",
            )
            .await?;
        }
        let query = || db.pending_pages(i64::MIN, i64::MAX, 2);
        db.verify_page_dimension(EMBEDDING_DIM).await?;
        assert!(db.verify_page_dimension(1024).await.is_err());
        let pages = query().await?;
        assert_eq!(pages.len(), 2);
        let first = pages[0].row;
        let last = pages[1].row;
        assert!(first < last);
        assert_eq!(db.pending_pages(last + 1, i64::MAX, 2).await?[0].id, "c");
        let database = &db;
        let run = |sql: &'static str| async move {
            database.conn.lock().await.execute_batch(sql).await.unwrap();
        };
        run("UPDATE pages SET content='edited' WHERE id='a'").await;
        let vector = || Some(vec![0.125; EMBEDDING_DIM]);
        assert_eq!(
            db.commit_page_vectors(pages, vec![vector(), vector()], EMBEDDING_DIM)
                .await?,
            1
        );
        let left = query().await?;
        assert_eq!((&*left[0].id, &*left[1].id), ("a", "c"));
        assert!(db
            .commit_page_vectors(left, vec![vector(), None], EMBEDDING_DIM)
            .await
            .is_err());
        run(
            "CREATE TRIGGER fail_page BEFORE UPDATE OF embedding ON pages WHEN NEW.id='c'
             BEGIN SELECT RAISE(ABORT,'rollback'); END;",
        )
        .await;
        assert!(db
            .commit_page_vectors(query().await?, vec![vector(), vector()], EMBEDDING_DIM)
            .await
            .is_err());
        assert_eq!(query().await?.len(), 2);
        run("DROP TRIGGER fail_page;").await;
        assert_eq!(
            db.commit_page_vectors(query().await?, vec![vector(), vector()], EMBEDDING_DIM)
                .await?,
            2
        );
        assert_eq!(db.backfill_page_embeddings().await?, 0);
        Ok(())
    }
}
