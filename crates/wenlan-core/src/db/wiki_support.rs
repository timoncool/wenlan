//! Native, read-only preflight. The normal page writer still owns authorization,
//! source snapshots and the final citation check inside the write fence.
use crate::citations::{self, MemoryChunks, NumberedSource};
use crate::read_scope::ReadScope;
use anyhow::{ensure, Context, Result};
use std::{collections::HashMap, path::Path};
pub struct WikiSupport {
    conn: libsql::Connection,
    cache: HashMap<String, super::CitationSource>,
}
impl WikiSupport {
    pub async fn open(path: &Path) -> Result<Self> {
        ensure!(path.is_file(), "missing library");
        let db = libsql::Builder::new_local(path)
            .flags(libsql::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .build()
            .await?;
        let conn = db.connect()?;
        conn.execute("PRAGMA query_only=ON", ()).await?;
        Ok(Self {
            conn,
            cache: HashMap::new(),
        })
    }
    pub async fn check(&mut self, body: &str, ids: &[String]) -> Result<(bool, usize, usize)> {
        let mut rows = Vec::new();
        let mut chunks = MemoryChunks::new();
        for (n, id) in ids.iter().enumerate() {
            if !self.cache.contains_key(id) {
                let data = super::citation_sources::read_on(&self.conn, id, &ReadScope::Uncategorized)
                    .await?
                    .with_context(|| format!("missing live source {id}"))?;
                ensure!(
                    data.snapshot.source == "memory",
                    "expected an indexed memory"
                );
                self.cache.insert(id.clone(), data);
            }
            let src = &self.cache[id];
            if !src.memory_chunks.is_empty() {
                chunks.insert(
                    id.clone(),
                    (src.snapshot.source_id.clone(), src.memory_chunks.clone()),
                );
            }
            rows.push(NumberedSource {
                index: (n + 1) as u32,
                locator: id.clone(),
                source_kind: src.source_kind.clone(),
                text: src.text.clone(),
            });
        }
        let (clean, _, stats) = citations::process_with_chunks(body, &rows, &chunks);
        Ok((
            clean == body && !stats.insufficient_support() && stats.stripped == 0,
            stats.verified,
            stats.unverified,
        ))
    }
}
