use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{BufWriter, Write},
    path::PathBuf,
    time::Instant,
};
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn norm(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}
// Map a quote to the original ordinal(s), not to the first chunk of the file.
fn locate(q: &str, doc: &str, ranges: &[(usize, usize, usize)]) -> Option<Vec<usize>> {
    if q.is_empty() {
        return None;
    }
    let mut hits = doc.match_indices(q);
    let mut result = None;
    for (lo, _) in hits.by_ref() {
        let hi = lo + q.len();
        let mut ids = vec![];
        for &(l, h, id) in ranges {
            if h > lo && l < hi && ids.last() != Some(&id) {
                ids.push(id)
            }
        }
        if ids.is_empty() || result.as_ref().is_some_and(|r| r != &ids) {
            return None;
        }
        result = Some(ids)
    }
    result
}
fn resolve(
    text: &str,
    l: usize,
    h: usize,
    doc: &str,
    ranges: &[(usize, usize, usize)],
) -> Option<Vec<usize>> {
    let q = norm(&text[l..h]);
    let first = q.chars().next()?;
    let mut candidates = vec![];
    for (start, _) in doc.match_indices(first) {
        let mut end = start;
        for &b in q.as_bytes() {
            if b != b' '
                && doc.as_bytes().get(end) == Some(&b' ')
                && ranges.binary_search_by_key(&end, |r| r.1).is_ok()
            {
                end += 1;
            }
            if doc.as_bytes().get(end) != Some(&b) {
                end = start;
                break;
            }
            end += 1;
        }
        if end > start {
            candidates.push((start, end))
        }
    }
    if candidates.len() > 1 {
        let mut left = text[..l]
            .split_whitespace()
            .rev()
            .take(10)
            .collect::<Vec<_>>();
        left.reverse();
        let left = left.join(" ");
        let right = text[h..]
            .split_whitespace()
            .take(10)
            .collect::<Vec<_>>()
            .join(" ");
        candidates.retain(|&(a, b)| {
            doc[..a].trim_end().ends_with(&left) && doc[b..].trim_start().starts_with(&right)
        });
    }
    let mut result = None;
    for (a, b) in candidates {
        let mut ids = vec![];
        for &(lo, hi, id) in ranges {
            if lo < b && hi > a && ids.last() != Some(&id) {
                ids.push(id)
            }
        }
        if ids.is_empty() || result.as_ref().is_some_and(|old| old != &ids) {
            return None;
        }
        result = Some(ids)
    }
    result
}
fn main() -> Result<()> {
    let begin = Instant::now();
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let base = args.next().context("Wenlan home")?;
    let plan = args.next().context("jobs")?;
    let target = args.next().context("output")?;
    let root = base.join("studios");
    let inv: Value =
        serde_json::from_slice(&fs::read(base.join("wiki-stage/corpus-v2/inventory.json"))?)?;
    let data = fs::read(plan)?;
    let jobs: Value = serde_json::from_slice(&data)?;
    let mut clips: BTreeMap<usize, Vec<&Value>> = BTreeMap::new();
    for job in jobs.as_array().context("jobs")? {
        for c in job[1]["clips"].as_array().context("clips")? {
            clips
                .entry(c["doc"].as_u64().context("doc")? as usize)
                .or_default()
                .push(c);
        }
    }
    let db = Connection::open_with_flags(
        base.join("studios-giga/memorydb/origin_memory.db"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let hidden=db.prepare("select supersedes from memories where source='memory' and pending_revision=0 and supersedes is not null")?.query_map([],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<HashSet<_>>>()?;
    let mut stmt=db.prepare("select source_id,chunk_index,content from memories where source_id>=?1 and source_id<?2 and held_reason is null and pending_revision=0 order by source_id,chunk_index")?;
    let mut f = BufWriter::new(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)?,
    );
    let mut stats = [0usize; 4];
    let mut unique = HashSet::new();
    for (&i, parts) in &clips {
        let d = &inv["docs"][i];
        let path = root.join(d["path"].as_str().context("path")?);
        ensure!(
            path.canonicalize()?.starts_with(root.canonicalize()?),
            "path escape"
        );
        let text = fs::read_to_string(&path)?;
        ensure!(hash(text.as_bytes()) == d["sha"], "hash mismatch {i}");
        let prefix = format!(
            "obsidian-studios::{}::",
            path.display().to_string().replace('/', "\\")
        );
        let mut rows = stmt.query([&prefix, &format!("{prefix}\u{ffff}")])?;
        let mut chunks = vec![];
        while let Some(row) = rows.next()? {
            let src: String = row.get(0)?;
            if hidden.contains(&src) {
                continue;
            }
            let n = src
                .strip_prefix(&prefix)
                .context("wrong source")?
                .parse::<usize>()?;
            chunks.push((n, row.get::<_, i64>(1)?, row.get::<_, String>(2)?))
        }
        chunks.sort_by_key(|x| (x.0, x.1));
        let mut joined = String::new();
        let mut ranges = vec![];
        for (n, _, raw) in chunks {
            if !joined.is_empty() {
                joined.push(' ')
            }
            let start = joined.len();
            joined.push_str(&norm(&raw));
            ranges.push((start, joined.len(), n));
        }
        let mut refs = vec![];
        for c in parts {
            let l = c["lo"].as_u64().context("lo")? as usize;
            let h = c["hi"].as_u64().context("hi")? as usize;
            let txt = text.get(l..h).context("invalid boundary")?;
            let fingerprint = hash(txt.as_bytes());
            ensure!(
                fingerprint == c["sha"] && unique.insert(fingerprint.clone()),
                "duplicate or stale"
            );
            let q = norm(txt);
            let ids =
                locate(&q, &joined, &ranges).or_else(|| resolve(&text, l, h, &joined, &ranges));
            stats[match &ids {
                Some(x) if x.len() == 1 => 0,
                Some(_) => 1,
                None if joined.contains(&q) => 2,
                None => 3,
            }] += 1;
            refs.push(json!([l, h, fingerprint, ids]));
        }
        writeln!(f, "{}", json!([i, prefix, d["sha"], refs]))?;
    }
    let summary = json!({"jobs_sha":hash(&data),"docs":clips.len(),"clips":unique.len(),"single":stats[0],"multi":stats[1],"ambiguous":stats[2],"unmatched":stats[3],"ms":begin.elapsed().as_millis()});
    writeln!(f, "{summary}")?;
    f.flush()?;
    println!("{summary}");
    Ok(())
}
#[test]
fn boundaries() {
    assert_eq!(
        resolve("abcde", 0, 5, "ab cde", &[(0, 2, 3), (3, 6, 4)]),
        Some(vec![3, 4])
    );
    assert_eq!(resolve("abcde", 0, 5, "ab cde", &[(0, 6, 3)]), None);
    assert_eq!(
        resolve(
            "a test b test c",
            9,
            13,
            "a test b test c",
            &[(0, 6, 0), (7, 15, 1)]
        ),
        Some(vec![1])
    );
    assert_eq!(
        resolve("test", 0, 4, "test test", &[(0, 4, 0), (5, 9, 1)]),
        None
    );
    let blocks = [(0, 4, 0), (5, 8, 0), (9, 13, 1)];
    assert_eq!(locate("test", "test now test", &blocks), None);
    assert_eq!(locate("test now", "test now test", &blocks), Some(vec![0]));
    assert_eq!(
        locate("now test", "test now test", &blocks),
        Some(vec![0, 1])
    );
    assert_eq!(locate("never", "test now test", &blocks), None);
}
