from pathlib import Path
d=Path('F:/AI/Wenlan/fork/crates')
p=d/'wenlan-core/src/db.rs'
t=p.read_text('utf8')
start=t.index('pub async fn recover_null_memory_embeddings_batch')
stop=t.index('self.note_backlog_rows_embedded(recovered);',start)
a=t[start:stop]
if 'WENLAN_BINARY_BACKFILL' not in a:
 a=a.replace('content.unwrap_or_default()','content.clone().unwrap_or_default()').replace('batch.push((id, text, space, input));','batch.push((id, text, space, input, content, cue, source));').replace('(id, _, _, _)','(id, ..)').replace('(_, _, _, input)','(_, _, _, input, ..)').replace('(id, text, space, _)','(id, text, space, _, content, cue, source)')
 k=a.index('        conn.execute("BEGIN"')
 a=a[:k]+'''        let binary = std::env::var_os("WENLAN_BINARY_BACKFILL").is_some()
            && std::env::var_os("WENLAN_GIGA").is_some();
        // libSQL F32_BLOB is a packed little-endian f32 array. Avoid decimal round trips.
        let value = if binary { "?1" } else { "vector32(?1)" };
        let stmt = conn.prepare(&format!(
            "UPDATE memories SET embedding = {value} WHERE id = ?2 AND embedding IS NULL
             AND COALESCE(source_text, content) IS ?3 AND space IS ?4
             AND content IS ?5 AND retrieval_cue IS ?6 AND source IS ?7"
        )).await.map_err(|e| WenlanError::VectorDb(format!("prepare backfill: {e}")))?;
'''+a[k:]
 k=a.index('            match conn\n                .execute(',a.index('let mut recovered'))
 z=a.index('                Ok(0)',k)
 a=a[:k]+'''            let value = if binary {
                if embedding.len() != 1024 || !embedding.iter().all(|x| x.is_finite()) {
                    skipped += 1;
                    log::warn!("[memory_db] invalid Giga vector for {id}");
                    continue;
                }
                libsql::Value::Blob(embedding.iter().flat_map(|x| x.to_le_bytes()).collect())
            } else {
                libsql::Value::Text(Self::vec_to_sql(embedding))
            };
            stmt.reset();
            match stmt.execute(libsql::params![
                value, id.clone(), text.clone(), space.clone(),
                content.clone(), cue.clone(), source.clone()
            ]).await {
'''+a[z:]
 p.write_text(t[:start]+a+t[stop:],'utf8')
p=d/'wenlan-server/src/source_routes/obsidian_sync.rs'
t=p.read_text('utf8').replace('let defer_embedding = stored_notes >= inline_embed_notes;', 'let defer_embedding = (overlap && md_files.len() > inline_embed_notes) || stored_notes >= inline_embed_notes;').replace('if queued_chunks >= 2048 {','if queued_chunks >= 512 {')
p.write_text(t,'utf8')
