use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, BufWriter, Write},
    path::PathBuf,
    time::Instant,
};
type Span = [usize; 3];
fn sha(t: &[u8]) -> String {
    format!("{:x}", Sha256::digest(t))
}
fn mark(
    owners: &[Vec<Span>],
    d: usize,
    a: usize,
    b: usize,
    known: &mut [Vec<(usize, usize)>],
) -> Result<()> {
    let mut todo = vec![(d, a, b)];
    while let Some((id, lo, hi)) = todo.pop() {
        let mut pos = 0;
        for &[src, start, end] in &owners[id] {
            let right = pos + end - start;
            if pos >= hi {
                break;
            }
            if right > lo {
                let left = pos.max(lo);
                let last = right.min(hi);
                if src == id && pos == start {
                    known[id].push((left, last))
                } else {
                    ensure!(src != id || start < pos, "cycle");
                    todo.push((src, start + left - pos, start + last - pos))
                }
            }
            pos = right;
        }
        ensure!(pos >= hi, "missing reference");
    }
    Ok(())
}
fn main() -> Result<()> {
    let t = Instant::now();
    let mut a = std::env::args_os().skip(1).map(PathBuf::from);
    let root = a.next().context("root")?.canonicalize()?;
    let file = a.next().context("map")?;
    let base = file.parent().context("parent")?;
    let out = a.next().context("output")?;
    let inv = fs::read(base.join("inventory.json"))?;
    let ix: Value = serde_json::from_slice(&inv)?;
    let docs = ix["docs"].as_array().context("docs")?;
    let mut lines = BufReader::new(fs::File::open(&file)?).lines();
    let hdr: Value = serde_json::from_str(&lines.next().context("hdr")??)?;
    ensure!(hdr["inventory_sha256"] == sha(&inv), "inventory changed");
    let texts = docs
        .par_iter()
        .map(|d| -> Result<String> {
            let p = root
                .join(d["path"].as_str().context("path")?)
                .canonicalize()?;
            ensure!(p.starts_with(&root), "outside");
            let s = fs::read_to_string(p)?;
            ensure!(sha(s.as_bytes()) == d["sha"], "changed");
            Ok(s)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut owners = vec![vec![]; docs.len()];
    let mut ids = vec![];
    let mut unique = 0;
    for row in lines {
        let (i, v): (usize, Vec<Span>) = serde_json::from_str(&row?)?;
        ensure!(owners[i].is_empty() && !v.is_empty(), "bad map");
        let mut pos = 0;
        for &[src, l, h] in &v {
            ensure!(
                h > l && (src == i && l <= pos || src != i && !owners[src].is_empty()),
                "forward reference"
            );
            ensure!(
                texts[i].get(pos..pos + h - l).context("target")?
                    == texts[src].get(l..h).context("span")?,
                "bad span"
            );
            if src == i && l == pos {
                unique += h - l
            }
            pos += h - l;
        }
        ensure!(texts[i].len() == pos, "gap");
        owners[i] = v;
        ids.push(i);
    }
    let mut known = vec![vec![]; docs.len()];
    let mut hits = 0;
    let mut want = HashSet::new();
    for p in ix["packs"].as_array().context("packs")? {
        let k = p["key"].as_str().context("key")?;
        ensure!(
            k.len() == 64 && k.bytes().all(|x| x.is_ascii_hexdigit()),
            "bad key"
        );
        let fp = base.join("evidence").join(format!("{k}.json"));
        let exists = fp.try_exists()?;
        if exists {
            let saved: Value = serde_json::from_slice(&fs::read(fp)?)?;
            ensure!(
                saved["key"] == k && saved["sha"] == sha(saved["result"].to_string().as_bytes()),
                "invalid receipt {k}"
            );
            hits += 1;
        }
        for part in p["parts"].as_array().context("parts")? {
            let i = part["doc"].as_u64().context("id")? as usize;
            want.insert(i);
            if exists {
                let u = &docs[i]["units"][part["unit"].as_u64().context("unit")? as usize];
                mark(
                    &owners,
                    i,
                    u["start"].as_u64().context("start")? as usize,
                    u["end"].as_u64().context("end")? as usize,
                    &mut known,
                )?;
            }
        }
    }
    ensure!(
        hdr["unique"] == unique && want == ids.iter().copied().collect(),
        "incomplete map"
    );
    let mut f = BufWriter::new(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&out)?,
    );
    let mut routed = 0;
    let mut groups = BTreeMap::new();
    let mut prev = HashMap::new();
    for i in ids {
        let mut pos = 0;
        let mut spans: Vec<(usize, usize)> = vec![];
        known[i].sort();
        for &[src, l, h] in &owners[i] {
            let stop = pos + h - l;
            if i == src && l == pos {
                let mut start = pos;
                for &(lo, hi) in &known[i] {
                    if lo >= stop {
                        break;
                    }
                    if hi <= start {
                        continue;
                    }
                    if start < lo {
                        spans.push((start, lo))
                    }
                    start = start.max(hi)
                }
                if start < stop {
                    spans.push((start, stop))
                }
            }
            pos = stop;
        }
        let mut rows: Vec<Span> = vec![];
        for (l, h) in spans {
            if let Some(last) = rows.last_mut() {
                if last[2] == l {
                    last[2] = h;
                    continue;
                }
            }
            rows.push([i, l, h]);
        }
        let mut sends = vec![];
        let mut alias = vec![];
        for &[_, l, h] in &rows {
            let s = &texts[i][l..h];
            if let Some(loc) = prev.get(s) {
                alias.push(json!([l, h, loc]));
                continue;
            }
            prev.insert(s, [i, l, h]);
            sends.push(json!([l, h, sha(s.as_bytes())]));
            routed += h - l;
            *groups
                .entry(docs[i]["group"].as_str().unwrap())
                .or_insert(0usize) += h - l;
        }
        writeln!(f, "{}", json!([i, sends, alias]))?;
    }
    f.flush()?;
    println!(
        "{}",
        json!({"ms":t.elapsed().as_millis(),"docs":want.len(),"receipts":hits,"unique":unique,"remaining":routed,"groups":groups})
    );
    Ok(())
}
#[test]
fn backreferences() {
    let owners = vec![vec![[0, 0, 100], [0, 0, 100]], vec![[0, 90, 110]]];
    let mut known = vec![vec![]; 2];
    mark(&owners, 1, 0, 20, &mut known).unwrap();
    known[0].sort();
    assert_eq!(known[0], vec![(0, 10), (90, 100)])
}
