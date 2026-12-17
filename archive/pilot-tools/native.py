from pathlib import Path
p=Path('F:/AI/Wenlan/fork/crates/wenlan-core/src/db.rs')
s=p.read_text(encoding='utf8')
key='    let model = TextEmbedding::try_new(options)?;'
assert s.count(key)==1
s=s.replace(key,'''    #[cfg(windows)]
    if let Some(dir) = std::env::var_os("WENLAN_KASYA_DIR") {
        use fastembed::{InitOptionsUserDefined, Pooling, TokenizerFiles, UserDefinedEmbeddingModel};
        let root = Path::new(&dir);
        let read = |name: &str| std::fs::read(root.join(name));
        let tokenizer = TokenizerFiles {
            tokenizer_file: read("tokenizer.json")?,
            config_file: read("config.json")?,
            special_tokens_map_file: read("special_tokens_map.json")?,
            tokenizer_config_file: read("tokenizer_config.json")?,
        };
        // The graph emits a single already pooled, projected token per document.
        let model = UserDefinedEmbeddingModel::new(read("retrieval.onnx")?, tokenizer)
            .with_pooling(Pooling::Cls);
        let opts = InitOptionsUserDefined::new()
            .with_execution_providers(options.execution_providers)
            .with_max_length(2048);
        log::warn!("[embed] Kasya 150M, mean + Dense, 768d");
        return TextEmbedding::try_new_from_user_defined(model, opts);
    }
'''+key)
k='    fn get_or_compute_embedding(&self, text: &str)'
assert s.count(k)==1
s=s.replace('self.get_or_compute_embedding(query)?','self.encode_query(query)?')
s=s.replace(k,'''    fn encode_query(&self, query: &str) -> Result<Vec<f32>, WenlanError> {
        if cfg!(windows) && std::env::var_os("WENLAN_KASYA_DIR").is_some() {
            self.get_or_compute_embedding(&format!("Instruct: Given a query, retrieve relevant passages\\nQuery: {query}"))
        } else {
            self.get_or_compute_embedding(query)
        }
    }

'''+k)
k='        enable_flat(&conn).await?;'
assert s.count(k)==1
s=s.replace(k,'''        {
            let kasya=std::env::var_os("WENLAN_KASYA_DIR").is_some();
            let marker=db_path.join("kasya-150m-v1");
            if kasya != marker.is_file() || (kasya && !flat_enabled()) {
                return Err(WenlanError::VectorDb("encoder/profile mismatch; use a dedicated marked flat root".into()));
            }
            enable_flat(&conn).await?;
            if kasya && !db_path.join("kasya-initialized").exists() {
                // Only run on an explicitly staged snapshot. Refuse any other vector collections.
                for table in ["pages","page_chunks","summary_nodes","child_vectors"] {
                    let mut rows=conn.query(&format!("SELECT 1 FROM {table} WHERE embedding IS NOT NULL LIMIT 1"),()).await
                        .map_err(|e|WenlanError::VectorDb(e.to_string()))?;
                    if rows.next().await.map_err(|e|WenlanError::VectorDb(e.to_string()))?.is_some(){
                        return Err(WenlanError::VectorDb(format!("non-empty vector collection: {table}")));
                    }
                }
                conn.execute_batch("BEGIN IMMEDIATE;
                    CREATE TABLE IF NOT EXISTS wenlan_encoder_profile(name TEXT PRIMARY KEY);
                    UPDATE memories SET embedding=NULL WHERE embedding IS NOT NULL AND NOT EXISTS
                        (SELECT 1 FROM wenlan_encoder_profile WHERE name='kasya-150m-v1');
                    INSERT OR IGNORE INTO wenlan_encoder_profile VALUES ('kasya-150m-v1');
                    COMMIT;").await.map_err(|e|WenlanError::VectorDb(e.to_string()))?;
                std::fs::write(db_path.join("kasya-initialized"),b"1").map_err(|e|WenlanError::VectorDb(e.to_string()))?;
            }
        }''')
p.write_bytes(s.encode())
