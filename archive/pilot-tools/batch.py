from pathlib import Path
d=Path('F:/AI/Wenlan/fork/crates')
p=d/'wenlan-core/src/db.rs'
t=p.read_text('utf8')
k='pub const NULL_EMBEDDING_RECOVERY_BATCH: usize = 128;'
if 'fn recovery_batch_limit()' not in t:
 assert t.count(k)==1
 t=t.replace(k,k+'''

/// Bulk mode only changes the transaction size, not CUDA microbatches or durability.
pub fn recovery_batch_limit() -> usize {
    if std::env::var_os("WENLAN_GIGA").is_none() { return NULL_EMBEDDING_RECOVERY_BATCH; }
    std::env::var("WENLAN_COMMIT_ROWS").ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(NULL_EMBEDDING_RECOVERY_BATCH)
        .clamp(1, 4096)
}
''').replace('batch_size.clamp(1, NULL_EMBEDDING_RECOVERY_BATCH)','batch_size.clamp(1, recovery_batch_limit())')
 k='conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")'
 i=t.index(k)
 j=t.index(';',t.index('.await',i))+1
 t=t[:j]+'''
        // Only for a disposable staging database. Never change main-database durability.
        if db_path.join("disposable-benchmark").is_file() {
            conn.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA wal_autocheckpoint=8192;")
                .await.map_err(|e| WenlanError::VectorDb(format!("benchmark WAL: {e}")))?;
        }
'''+t[j:]
 p.write_text(t,'utf8')
p=d/'wenlan-server/src/main/runtime.rs'
t=p.read_text('utf8').replace('wenlan_core::db::NULL_EMBEDDING_RECOVERY_BATCH,','wenlan_core::db::recovery_batch_limit(),')
p.write_text(t,'utf8')
