from pathlib import Path
import re
p=Path('F:/AI/Wenlan/fork/crates/wenlan-core/src/db.rs')
s=p.read_text(encoding='utf8').replace('recovery_lane: tokio::sync::OnceCell<SharedEmbedder>', 'recovery_pool: tokio::sync::OnceCell<Vec<SharedEmbedder>>').replace('recovery_lane:','recovery_pool:')
for name in ['main_tests','export_reads','code_basis_test']:
 f=p.parent/'db'/(name+'.rs')
 u=f.read_text(encoding='utf8')
 u=re.sub(r'(?m)^( +)embedder: std::sync::OnceLock',r'\1recovery_pool: tokio::sync::OnceCell::new(),\n\1embedder: std::sync::OnceLock',u)
 f.write_bytes(u.encode())
i=s.index('        // Two independent ORT sessions')
j=s.index('        for pass in order.chunks(pass_size)',i)
s=s[:i]+'''        // Independent ORT sessions, not threads waiting on one model mutex.
        // Interleave similar lengths across lanes and undo the permutation
        // before a single transaction commits the batch.
        let lanes = std::env::var("WENLAN_CUDA_LANES")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1,10);
        if cfg!(windows) && lanes > 1 && texts.len() > pass_size
            && std::env::var_os("HF_HOME").is_some_and(|v| !v.is_empty()) {
            let pool = self.recovery_pool.get_or_try_init(|| async {
                let mut pool = Vec::with_capacity(lanes);
                pool.push(self.embedder.get().cloned().ok_or_else(embedding_model_unavailable)?);
                for _ in 1..lanes {
                    pool.push(Self::create_shared_embedder().await?);
                }
                log::warn!("[embed] CUDA backfill: {} lanes, batch {}", lanes, pass_size);
                Ok::<_, WenlanError>(pool)
            }).await?;
            let width = pool.len().min(texts.len().div_ceil(pass_size));
            let jobs = pool.iter().take(width).enumerate().map(|(offset, lane)| {
                let inputs = order.iter().skip(offset).step_by(width)
                    .map(|&i| texts[i].clone()).collect();
                Self::run_embed_lane(lane.clone(), inputs)
            });
            let results = futures::future::join_all(jobs).await;
            if results.iter().enumerate().all(|(offset, result)| {
                result.as_ref().is_ok_and(|batch| batch.len()==(order.len()-offset).div_ceil(width))
            }) {
                for (offset, batch) in results.into_iter().enumerate() {
                    for (&i, v) in order.iter().skip(offset).step_by(width).zip(batch?) {
                        vectors[i] = Some(v);
                    }
                }
                return Ok(vectors);
            }
            log::warn!("[embed] retrying incomplete CUDA batch on the primary lane");
        }
'''+s[j:]
p.write_bytes(s.encode())
