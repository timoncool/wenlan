from pathlib import Path
p=Path("F:/AI/Wenlan/fork/crates/wenlan-core/src/db.rs")
t=p.read_text('utf8')
if 'async fn commit_recovery_window' in t:quit()
start=t.index('pub async fn recover_null_memory_embeddings_batch')
i=t.index('        let texts: Vec<String>',start)
j=t.index('        #[cfg(test)]',i)
z=t.index('        Ok(NullEmbeddingBatch {',j)
w=t.index('    }\n',z)+6
a=t[j:z].replace('        let inference_end = started.elapsed();','        let commit_start = std::time::Instant::now();').replace('(inference_end - read_time).as_micros()', 'inference_time.as_micros()').replace('(started.elapsed() - inference_end).as_micros()', 'commit_start.elapsed().as_micros()')
ty=t[t.index('let batch: Vec<',start)+len('let batch: Vec<'):t.index('> = {',t.index('let batch: Vec<',start))]
assert ty.endswith(')') and len(ty)<200
t=t[:i]+'''        let width = std::env::var("WENLAN_DOUBLE_BUFFER").ok()
            .and_then(|n| n.parse::<usize>().ok()).unwrap_or(batch.len()).clamp(1, batch.len());
        let mut chunks = batch.chunks(width);
        let mut active = chunks.next().expect("nonempty after next_cursor");
        let mut prepared = self.prepare_recovery_window(active).await?;
        let (mut recovered, mut skipped) = (0usize, 0usize);
        let mut read_time = read_time;
        for next in chunks {
            // Poll the producer first. run_embed_lane submits its work to the blocking
            // pool before libsql can block this task. No detached writes on shutdown.
            let (pending, committed) = futures::future::join(
                self.prepare_recovery_window(next),
                self.commit_recovery_window(active, prepared, read_time),
            ).await;
            let (ok, missed) = committed?;
            recovered += ok;
            skipped += missed;
            prepared = pending?;
            active = next;
            read_time = std::time::Duration::ZERO;
        }
        let (ok, missed) = self.commit_recovery_window(active, prepared, read_time).await?;
        Ok(NullEmbeddingBatch {
            recovered: recovered + ok,
            skipped: skipped + missed,
            next_cursor: Some(next_cursor),
        })
    }

    async fn prepare_recovery_window(&self, batch: &[RecoveryRow])
        -> Result<(Vec<Option<Vec<f32>>>, std::time::Duration), WenlanError> {
        let start = std::time::Instant::now();
        let vectors = self.generate_embeddings_by_length(batch.iter().map(|r| r.3.clone()).collect()).await?;
        Ok((vectors, start.elapsed()))
    }

    async fn commit_recovery_window(&self, batch: &[RecoveryRow],
        prepared: (Vec<Option<Vec<f32>>>, std::time::Duration),
        read_time: std::time::Duration) -> Result<(usize, usize), WenlanError> {
        #[allow(unused_mut)]
        let (mut embeddings, inference_time) = prepared;
'''+a+'''        Ok((recovered, skipped))
    }
'''+t[w:]
t=t.replace('let batch: Vec<'+ty+'>','let batch: Vec<RecoveryRow>').replace('pub const NULL_EMBEDDING_RECOVERY_BATCH: usize = 128;', 'pub const NULL_EMBEDDING_RECOVERY_BATCH: usize = 128;\ntype RecoveryRow = '+ty+';')
p.write_text(t,'utf8')
