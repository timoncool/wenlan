from pathlib import Path
root=Path("F:/AI/Wenlan/fork/crates/wenlan-core/src")
def patch(path,old,new):
 f=root/path
 t=f.read_text("utf8")
 if new in t:return
 assert t.count(old)==1
 f.write_text(t.replace(old,new),"utf8")
patch("db/steep_new.rs","    /// Every memory row no page cites yet, newest first. Only the first",'''    /// Unordered prefix for a lower-bound test, never a substitute for the full list.
    pub(crate) async fn sample_unpaged_rows(&self) -> Result<Vec<UnpagedRow>, WenlanError> {
        let sql = format!(
            "SELECT {} FROM memories m WHERE {} LIMIT 512",
            unpaged_columns(1),
            unpaged_where("?1")
        );
        let conn = self.conn.lock().await;
        let legacy = legacy_questions(&conn).await?;
        let mut rows = conn.query(&sql, libsql::params![legacy]).await
            .map_err(|e| WenlanError::VectorDb(format!("sample_unpaged_rows: {e}")))?;
        let mut out = Vec::new();
        read_unpaged_rows(&mut rows, &mut out).await?;
        Ok(out)
    }

    /// Every memory row no page cites yet, newest first. Only the first''')
patch("steep_new.rs",'''    let waiting_after_claim = new_material_count(db, scope)
        .await?
        .saturating_sub(claimed_items.len());
    let thin_group =
        sources.len() < THIN_GROUP_SOURCES && waiting_after_claim >= PLENTY_WAITING_ITEMS;''','''    // This is a threshold warning, not a request to enumerate the whole library.
    // Apply the same scope and item folding; fall back if the sample cannot prove it.
    let thin_group = if sources.len() >= THIN_GROUP_SOURCES {
        false
    } else {
        let threshold = PLENTY_WAITING_ITEMS + claimed_items.len();
        let sample = db.sample_unpaged_rows().await?;
        let exhausted = sample.len() < 512;
        let lower = fold_material(db, scope, sample, false).await?.len();
        lower >= threshold || (!exhausted && new_material_count(db, scope).await? >= threshold)
    };''')
