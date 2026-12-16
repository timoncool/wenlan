//! Run offline on a staged Giga root, with the server stopped. No text or memory vector is rewritten.
fn main() {
    let path = std::path::PathBuf::from(std::env::args_os().nth(1).expect("memorydb directory"));
    assert!(path.join("giga-480m-v1").is_file() && path.join("origin_memory.db").is_file());
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let db=libsql::Builder::new_local(path.join("origin_memory.db")).build().await.unwrap();
        let conn=db.connect().unwrap();
        let tx=conn.transaction_with_behavior(libsql::TransactionBehavior::Immediate).await.unwrap();
        let mut restore=Vec::new();
        {
            let mut rows=tx.query("SELECT type,name,sql FROM sqlite_master WHERE (type='trigger' AND tbl_name='pages' AND sql LIKE '%embedding%') OR (type='index' AND name IN ('idx_pages_embedding','child_vectors_vec_idx','idx_summary_nodes_embedding')) ORDER BY type,name",()).await.unwrap();
            while let Some(row)=rows.next().await.unwrap(){
                let name=row.get::<String>(1).unwrap();
                assert!(name.chars().all(|c|c.is_ascii_alphanumeric()||c=='_'));
                restore.push((row.get::<String>(0).unwrap(),name,row.get::<String>(2).unwrap()));
            }
        }
        let mut changes=Vec::new();
        for table in ["pages","child_vectors","summary_nodes","page_chunks"]{
            let mut info=tx.query(&format!("SELECT type FROM pragma_table_info('{table}') WHERE name='embedding'"),()).await.unwrap();
            let ty=info.next().await.unwrap().unwrap().get::<String>(0).unwrap();
            if ty=="F32_BLOB(1024)" {continue;}
            assert_eq!(ty,"F32_BLOB(768)");
            let mut rows=tx.query(&format!("SELECT 1 FROM {table} LIMIT 1"),()).await.unwrap();
            assert!(rows.next().await.unwrap().is_none(), "not empty: {table}");
            changes.push(table);
        }
        if !changes.is_empty() {
            assert_eq!(changes.len(),4);
            for (kind,name,_) in &restore {
                tx.execute(&format!("DROP {kind} {name}"),()).await.unwrap();
            }
            for table in changes{
                tx.execute(&format!("ALTER TABLE {table} DROP COLUMN embedding"),()).await.unwrap();
                tx.execute(&format!("ALTER TABLE {table} ADD COLUMN embedding F32_BLOB(1024)"),()).await.unwrap();
            }
            for (_,_,sql) in restore{
                tx.execute(&sql,()).await.unwrap();
            }
        }
        for name in ["idx_pages_embedding","child_vectors_vec_idx","idx_summary_nodes_embedding"]{
            let mut rows=tx.query(&format!("SELECT id FROM vector_top_k('{name}',vector32(?1),1)"),[format!("[1{}]",",0".repeat(1023))]).await.unwrap();
            assert!(rows.next().await.unwrap().is_none());
        }
        tx.commit().await.unwrap();
        println!("Auxiliary indexes verified at 1024 dimensions");
    });
}
