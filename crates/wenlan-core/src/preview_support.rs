//! Offline diagnostic: exercise the production memory scorer on staged pages.
//! The API still checks source identity, permissions, freshness and write fences.
use super::*;
use std::io::{BufRead, BufReader};

#[test]
#[ignore = "requires a local page-and-memory JSONL fixture"]
fn wiki_local_preview_support() {
    let f = std::fs::File::open(std::env::var_os("WENLAN_PAGE_FIXTURE").unwrap()).unwrap();
    let mut failed = 0;
    let mut total = 0;
    for line in BufReader::new(f).lines() {
        let row: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
        let original = row["content"].as_str().unwrap();
        let mut numbered = vec![];
        let mut chunks = MemoryChunks::new();
        for (i, parts) in row["chunks"].as_array().unwrap().iter().enumerate() {
            let texts: Vec<String> = serde_json::from_value(parts.clone()).unwrap();
            let id = format!("source-{i}");
            numbered.push(NumberedSource {
                index: (i + 1) as u32,
                source_kind: "memory".into(),
                locator: id.clone(),
                text: texts[0].chars().take(SOURCE_TEXT_CAP).collect(),
            });
            if texts.len() > 1 || texts[0].chars().count() > SOURCE_TEXT_CAP {
                chunks.insert(id.clone(), (id, texts));
            }
        }
        let (body, _, stats) = process_with_chunks(original, &numbered, &chunks);
        let reject = stats.insufficient_support() || body != original;
        println!("{}", serde_json::json!({"title": row["title"], "verified": stats.verified,
           "unverified": stats.unverified, "stripped": stats.stripped, "changed":body!=original, "reject":reject}));
        failed += usize::from(reject);
        total += 1;
    }
    assert!(total > 0);
    assert_eq!(failed,0,"{failed}/{total} staged pages would fail the support or readback check");
}
