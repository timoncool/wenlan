from pathlib import Path
p=Path('F:/AI/Wenlan/fork/crates/wenlan-core/src/db.rs')
s=p.read_text(encoding='utf8')
s=s.replace('    embedder: std::sync::OnceLock<SharedEmbedder>,','    recovery_lane: tokio::sync::OnceCell<SharedEmbedder>,\n    embedder: std::sync::OnceLock<SharedEmbedder>,')
for t in ['std::sync::OnceLock::new(),','match embedder {','std::sync::OnceLock::from(embedder),']:
 key='            embedder: '+t
 assert s.count(key)==1
 s=s.replace(key,'            recovery_lane: tokio::sync::OnceCell::new(),\n'+key)
ix=s.index('    async fn generate_embeddings_blocking(')
j=s.index('        tokio::task::spawn_blocking(move ||',ix)
s=s[:j]+'''        Self::run_embed_lane(embedder, texts).await
    }

    async fn run_embed_lane(
        embedder: SharedEmbedder,
        texts: Vec<String>,
    ) -> Result<Vec<Vec<f32>>, WenlanError> {
'''+s[j:]
key='        for pass in order.chunks(pass_size) {'
assert s.count(key)==1
s=s.replace(key,'''        // Two independent ORT sessions, not two tasks waiting on the same mutex.
        // Interleave adjacent lengths so the work is balanced. Keep retry and
        // writeback in the original row order, including a short final pass.
        let parallel = cfg!(windows)
            && texts.len() > pass_size
            && std::env::var("WENLAN_CUDA_LANES").as_deref() == Ok("2")
            && std::env::var_os("HF_HOME").is_some_and(|v| !v.is_empty());
        if parallel {
            let lane = self.recovery_lane.get_or_try_init(Self::create_shared_embedder).await?;
            let left = order.iter().step_by(2).map(|&i| texts[i].clone()).collect();
            let right = order.iter().skip(1).step_by(2).map(|&i| texts[i].clone()).collect();
            let (a, b) = tokio::join!(
                self.generate_embeddings_blocking(left),
                Self::run_embed_lane(lane.clone(), right)
            );
            if let (Ok(a), Ok(b)) = (a, b) {
                if a.len() == order.len().div_ceil(2) && b.len() == order.len() / 2 {
                    for (offset, batch) in [a, b].into_iter().enumerate() {
                        for (&i, v) in order.iter().skip(offset).step_by(2).zip(batch) {
                            vectors[i] = Some(v);
                        }
                    }
                    return Ok(vectors);
                }
            }
            log::warn!("[embed] retrying incomplete CUDA batch on the primary lane");
        }
        for pass in order.chunks(pass_size) {''')
p.write_bytes(s.encode())
