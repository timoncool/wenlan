from pathlib import Path
root=Path('F:/AI/Wenlan/fork/crates')
p=root/'wenlan-core/src/db.rs'
t=p.read_text('utf8')
def rep(a,b):
 global t
 assert t.count(a)==1,(a[:90],t.count(a))
 t=t.replace(a,b)
if 'WENLAN_INGEST_PROFILE' not in t:
 i=t.index('    async fn upsert_documents_at_optional_page_fence(')
 a=t.index('        if docs.is_empty()',i)
 t=t[:a]+'''        let profiling = std::env::var_os("WENLAN_INGEST_PROFILE").is_some();
        let bulk = defer_embeddings && std::env::var_os("WENLAN_BULK_INSERT").is_some()
            && docs.iter().all(|d| d.source == "memory" && d.source_agent.as_deref() == Some("obsidian"));
        let timer = std::time::Instant::now();
        let mut stage = [0_u128; 6];
'''+t[a:]
 i=t.index('        let conn = self.conn.lock().await;\n        // Wrap deletes',i)
 t=t[:i]+'''        stage[0] = timer.elapsed().as_micros();
'''+t[i:]
 rep('        let total = memory_rows.len();\n        let transaction_result:', '''        stage[1] = timer.elapsed().as_micros();
        let total = memory_rows.len();
        let transaction_result:''')
 rep('            let mut changed_page_sources: HashSet<String> = HashSet::new();', '''            let mut changed_page_sources: HashSet<String> = HashSet::new();
            // Probe the whole import unit under the same transaction. Only bypass
            // replacement work if both parent rows and orphan children are absent.
            let fresh = if bulk && source_ids_to_delete.iter().all(|(kind,_)| kind == "memory") {
                let ids: Vec<_> = source_ids_to_delete.iter().map(|(_, id)| id.as_str()).collect();
                let keys = serde_json::to_string(&ids).map_err(|e| WenlanError::VectorDb(e.to_string()))?;
                let mut probe = conn.query(
                    "SELECT 1 FROM json_each(?1) AS j WHERE EXISTS (
                        SELECT 1 FROM memories m WHERE m.source='memory' AND m.source_id=j.value
                     ) OR EXISTS (
                        SELECT 1 FROM child_vectors c WHERE c.parent_kind='memory' AND c.parent_id=j.value
                     ) LIMIT 1", libsql::params![keys]).await
                    .map_err(|e| WenlanError::VectorDb(format!("fresh probe: {e}")))?;
                probe.next().await.map_err(|e| WenlanError::VectorDb(e.to_string()))?.is_none()
            } else { false };''')
 rep('            for (source, source_id) in &source_ids_to_delete {\n                let mut rows = conn','''            for (source, source_id) in &source_ids_to_delete {
                if fresh {
                    replacement_versions.insert((source.clone(), source_id.clone()), 1);
                    continue;
                }
                let mut rows = conn''')
 rep('            let replaced_sources: Vec<(String, String)> = source_ids_to_delete','''            stage[2] = timer.elapsed().as_micros();
            let replaced_sources: Vec<(String, String)> = source_ids_to_delete''')
 rep('            // Delete existing rows for these source_ids\n            for (source, source_id) in &source_ids_to_delete {','''            // Delete existing rows for these source_ids
            for (source, source_id) in &source_ids_to_delete {
                if fresh { break; }''')
 i=t.index('            // Insert new memory rows with proper NULL handling')
 k=t.index('                conn.execute(\n                    "INSERT INTO memories (id, content, source, source_id, title, summary',i)
 end=t.index('                    libsql::params![',k)
 sql=t[t.index('"INSERT INTO',k):end].strip().rstrip(',')
 t=t[:k]+'''                let params = '''+t[end:].lstrip()
 k=t.index('                    ],\n                )\n                .await\n                .map_err(|e| WenlanError::VectorDb(format!("insert memory:',k)
 t=t[:k]+'''                    ];
                match prepared.as_ref() {
                    Some(stmt) => { stmt.reset(); stmt.execute(params).await }
                    None => conn.execute(insert_sql, params).await,
                }
'''+t[t.index('                .map_err',k):]
 t=t[:i]+'''            stage[3] = timer.elapsed().as_micros();
            let insert_sql = '''+sql+''';
            let prepared = if bulk && total > 1 {
                Some(conn.prepare(insert_sql).await.map_err(|e| WenlanError::VectorDb(e.to_string()))?)
            } else { None };
'''+t[i:]
 k=t.index('            if let Some(origin) = enrichment_origin {',i)
 t=t[:k]+'''            stage[4] = timer.elapsed().as_micros();
'''+t[k:]
 k=t.index('        let __commit = conn.execute("COMMIT", ()).await;',k)
 t=t[:k]+'''        stage[5] = timer.elapsed().as_micros();
'''+t[k:]
 k=t.index('        log::info!("[memory_db] upserted {} memories", total);',k)
 t=t[:k]+'''        if profiling {
            log::warn!("[ingest-us] rows={} prep={} lock={} select={} delete={} insert={} other={} commit={}",
                total,stage[0],stage[1]-stage[0],stage[2]-stage[1],stage[3]-stage[2],
                stage[4]-stage[3],stage[5]-stage[4],timer.elapsed().as_micros()-stage[5]);
        }
'''+t[k:]
 p.write_text(t,'utf8')
p=root/'wenlan-server/src/source_routes/obsidian_sync.rs'
t=p.read_text('utf8')
if 'WENLAN_OVERLAP' not in t:
 rep('    let mut deferred_notes: usize = 0;','''    let mut deferred_notes: usize = 0;
    let overlap = std::env::var_os("WENLAN_OVERLAP").is_some();
    let mut queued_chunks = 0usize;
    let profiling = std::env::var_os("WENLAN_INGEST_PROFILE").is_some();''')
 rep('    for file_path in &md_files {','''    for file_path in &md_files {
        let start = std::time::Instant::now();''')
 rep('        let docs = note_documents(&source.source_type, &id, file_path, &content, mtime_secs);','''        let read_us = start.elapsed().as_micros();
        let docs = note_documents(&source.source_type, &id, file_path, &content, mtime_secs);
        let parsed_us = start.elapsed().as_micros();''')
 rep('        let defer_embedding = stored_notes >= inline_embed_notes;','''        let gate_us = start.elapsed().as_micros();
        let defer_embedding = stored_notes >= inline_embed_notes;''')
 rep('                deferred_notes += usize::from(defer_embedding);','''                let stored_us = start.elapsed().as_micros();
                deferred_notes += usize::from(defer_embedding);
                if overlap && defer_embedding {
                    queued_chunks += count;
                    if queued_chunks >= 2048 {
                        crate::embedding_backfill::request();
                        queued_chunks = 0;
                    }
                }''')
 rep('                let failures = delete_note_chunks_except(&db, &id, &file_key, &keep).await;','''                let failures = delete_note_chunks_except(&db, &id, &file_key, &keep).await;
                if profiling {
                    tracing::warn!("[note-us] read={} parse={} gate={} store={} tail={}",read_us,
                        parsed_us-read_us,gate_us-parsed_us,stored_us-gate_us,start.elapsed().as_micros()-stored_us);
                }''')
 p.write_text(t,'utf8')
