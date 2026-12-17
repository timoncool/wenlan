from pathlib import Path
root=Path('F:/AI/Wenlan/fork/crates/wenlan-core/src')
p=root/'db.rs'
s=p.read_text('utf8')
i=s.index('    async fn search_memory_with_cue(')
j=s.index('        let mut vector_results:',i)
s=s[:j]+'''        // Only opt-in global search reads the additional source-level index.
        let mut source_hits: Vec<SearchResult> = Vec::new();
'''+s[j:]
k=s.index('            match conn.query(&sql, params).await',j)
s=s[:k]+'''            if matches!(scope, ReadScope::Global) && flat_enabled()
                && std::env::var("WENLAN_SOURCE_CARDS").as_deref()==Ok("1") && limit>0 {
                let card_projection=projection.replace("c.content,", "sc.excerpt,")
                    .replace("c.embedding,", "sc.vector,");
                let cards=format!("{card_projection}
                    FROM json_each(wenlan_cards(vector32(?1),?2)) AS vt
                    JOIN studio_cards sc ON sc.rowid=vt.value
                    JOIN memories c ON c.rowid=sc.rowid AND c.id=sc.mid AND c.content=sc.original
                    WHERE c.source='memory' AND c.source_id=sc.sid {supersedes_exclusion} {vec_filter}
                    ORDER BY CAST(vt.key AS INTEGER)");
                match conn.query(&cards,params.clone()).await {
                    Ok(mut rows)=>while let Some(row)=rows.next().await.map_err(|e|WenlanError::VectorDb(e.to_string()))? {
                        let dist:f64=row.get(30).unwrap_or(1.0);
                        if let Ok(hit)=Self::row_to_search_result(&row,dist as f32){source_hits.push(hit);}
                    },
                    Err(e)=>log::warn!("source card search failed: {e}"),
                }
            }
'''+s[k:]
k=s.index('        final_results.truncate(limit);',k)
s=s[:k]+'''        if !source_hits.is_empty() && !final_results.is_empty() {
            // Maintain the hybrid channel for questions about past conversations;
            // interleave independent sources rather than duplicate sections.
            let mut keys=HashSet::new();
            let mut bodies=HashSet::new();
            let mut merged=Vec::with_capacity(final_results.len());
            let first=final_results[0].score;
            let mut a=final_results.into_iter();
            let mut b=source_hits.into_iter();
            for slot in 0..limit {
                let source_first=slot%2==1 && slot<10;
                loop {
                    let pick=if source_first {b.next().or_else(||a.next())} else {a.next().or_else(||b.next())};
                    let Some(mut hit)=pick else {break};
                    let doc=hit.source_id.rsplit_once("::").map(|x|x.0).unwrap_or(&hit.source_id).to_owned();
                    if !keys.insert(doc) || !bodies.insert(hit.content.trim().to_owned()){continue;}
                    hit.score=first/(1.0+merged.len() as f32/20.0);
                    merged.push(hit);
                    break;
                }
            }
            final_results=merged;
        }
'''+s[k:]
p.write_text(s,'utf8')
p=root/'wenlan_flat.cu'
s=p.read_text('utf8').replace('struct Flat {','struct Flat {\n    bool cards=false;')
s=s.replace('Stmt last(db,"SELECT coalesce','if(cards && cursor>=0)return;\\n        Stmt last(db,"SELECT coalesce'.replace('\\n','\n'))
s=s.replace('Stmt st(db,reset?', 'Stmt st(db,cards?"SELECT rowid,vector FROM studio_cards":reset?')
s=s.replace('    return sqlite3_create_function_v2(db,"wenlan_knn"', '''    auto cards=new Flat;
    cards->cards=true;
    int rc=sqlite3_create_function_v2(db,"wenlan_cards",2,SQLITE_UTF8|SQLITE_DIRECTONLY,cards,
        knn,nullptr,nullptr,[](void* ptr){delete static_cast<Flat*>(ptr);});
    if(rc!=SQLITE_OK)return rc;
    return sqlite3_create_function_v2(db,"wenlan_knn"''')
p.write_text(s,'utf8')
