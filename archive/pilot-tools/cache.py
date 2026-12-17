from pathlib import Path
p=Path('F:/AI/Wenlan/fork/crates/wenlan-core/src/db.rs')
s=p.read_text(encoding='utf8')
needle='        log::warn!("[memory_db] PRAGMA done, checking chunks cleanup...");'
assert s.count(needle)==1
s=s.replace(needle,'''        // DiskANN follows random neighbours during every insert. Keep hot
        // pages in a connection-local cache without weakening durability.
        if let Some(mib) = std::env::var("WENLAN_DB_CACHE_MIB")
            .ok().and_then(|v| v.parse::<u32>().ok()).filter(|v| (16..=32768).contains(v))
        {
            conn.execute_batch(&format!("PRAGMA cache_size=-{};", mib * 1024))
                .await.map_err(|e| WenlanError::VectorDb(format!("cache_size: {e}")))?;
            log::warn!("[memory_db] page cache budget: {mib} MiB");
        }
'''+needle)
i=s.index('    pub async fn recover_null_memory_embeddings_batch(')
j=s.index('        Ok(NullEmbeddingBatch {',i)
a=s[i:j].replace('        let limit = batch_size','        let started = std::time::Instant::now();\n        let limit = batch_size').replace('        let texts: Vec<String>','        let read_time = started.elapsed();\n        let texts: Vec<String>').replace('        let embedded = embeddings','        let inference_end = started.elapsed();\n        let embedded = embeddings')
s=s[:i]+a+'''        if std::env::var_os("WENLAN_PROFILE_BACKFILL").is_some() {
            log::warn!("[embed] rows={recovered} read_us={} inference_us={} commit_us={}",
                read_time.as_micros(), (inference_end-read_time).as_micros(),
                (started.elapsed()-inference_end).as_micros());
        }
'''+s[j:]
p.write_bytes(s.encode())
