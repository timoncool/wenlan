from pathlib import Path
import re
p=Path('F:/AI/Wenlan/fork/crates/wenlan-core/src/db.rs')
for f in (p,p.parent/'db/night_tidy.rs'):
 s=f.read_text(encoding='utf8')
 def sub(m):
  if 'memories_vec_idx' not in m[0]:return m[0]
  return 'crate::db::memory_knn_sql('+m[0]+')'
 s=re.sub(r'format!\(\s*"[^"]*?vector_top_k\(\x27memories_vec_idx\x27[^"]*?"[^;]*?\n\s*\)|"SELECT [^"]*?vector_top_k\(\x27memories_vec_idx\x27[^"]*?"\s*\.to_string\(\)',sub,s)
 print(f.name,s.count('crate::db::memory_knn_sql('))
 if f==p:
  s=s.replace('const EMBED_PASS: usize = 32;', '''const EMBED_PASS: usize = 32;

fn flat_enabled() -> bool {
    cfg!(windows) && std::env::var("WENLAN_FLAT").as_deref() == Ok("1")
}

fn memory_knn_sql(sql: String) -> String {
    if !flat_enabled() {return sql;}
    sql.replace("vector_top_k('memories_vec_idx', vector32(?1), ?2) AS vt",
                "(SELECT value AS id FROM json_each(wenlan_knn(vector32(?1), ?2))) AS vt")
       .replace("vector_top_k('memories_vec_idx', vector32(?1), 8) AS vt",
                "(SELECT value AS id FROM json_each(wenlan_knn(vector32(?1), 8))) AS vt")
}

#[cfg(windows)]
async fn enable_flat(conn: &libsql::Connection) -> Result<(), WenlanError> {
    if !flat_enabled() {return Ok(());}
    let err=|e:libsql::Error|WenlanError::VectorDb(format!("flat index: {e}"));
    let dll=std::env::current_exe().map_err(|e|WenlanError::VectorDb(e.to_string()))?
        .with_file_name("wenlan_flat.dll");
    conn.load_extension_enable().map_err(err)?;
    let loaded=conn.load_extension(dll,Some("sqlite3_extension_init"));
    conn.load_extension_disable().map_err(err)?;
    loaded.map_err(err)?;
    conn.execute_batch(include_str!("flat.sql")).await.map_err(err)?;
    log::warn!("[embed] exact flat search active");
    Ok(())
}''')
  s=s.replace('        let options = {\n        // Registration', '        let options = {\n        // Registration')
  s=s.replace('    let options = {\n        // Registration','    let options = if std::env::var("WENLAN_EMBED_CPU").as_deref() == Ok("1") {options} else {\n        // Registration')
  s=s.replace('        "[embed] CUDA EP registered; device=0, batch={}",','        "[embed] embedding session initialized; batch={}",')
  k='        // Do not create DiskANN vector indexes during startup.'
  assert k in s
  s=s.replace(k,'        #[cfg(windows)]\n        enable_flat(&conn).await?;\n'+k)
 f.write_bytes(s.encode())
