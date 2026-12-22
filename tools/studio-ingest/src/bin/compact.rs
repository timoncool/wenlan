use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{BufWriter, Write},
    path::PathBuf,
    time::Instant,
};

include!("../../../../crates/wenlan-core/src/project_batch/exact.rs");
fn main() -> Result<()> {
    let start = Instant::now();
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let root = args.next().context("root")?.canonicalize()?;
    let inventory = fs::read(args.next().context("inventory")?)?;
    let ix: Value = serde_json::from_slice(&inventory)?;
    let docs = ix["docs"].as_array().context("docs")?;
    let out = args.next().context("output")?;
    ensure!(!out.exists(), "output already exists");
    let mut ids = Vec::new();
    for p in ix["packs"].as_array().context("packs")? {
        for a in p["parts"].as_array().context("parts")? {
            ids.push(a["doc"].as_u64().context("id")? as usize)
        }
    }
    ids.sort_unstable();
    ids.dedup();
    let group = |i: usize| docs[i]["group"].as_str().unwrap();
    let priority = [
        "issues",
        "releases",
        "memory",
        "skills",
        "project-notes",
        "pull-requests",
        "changelogs",
        "dialogs",
        "codex",
        "projects",
        "pixoo",
        "work",
        "superpowers",
        "agents",
        "drafts",
    ];
    ids.sort_unstable_by_key(|&i| {
        (
            priority.iter().position(|&s| s == group(i)).unwrap_or(100),
            i,
        )
    });
    let data = docs
        .par_iter()
        .map(|d| -> Result<String> {
            let path = root.join(d["path"].as_str().context("path")?);
            ensure!(path.canonicalize()?.starts_with(&root), "outside");
            let t = fs::read_to_string(path)?;
            ensure!(
                hash(t.as_bytes()) == d["sha"],
                "snapshot changed: {}",
                d["path"]
            );
            Ok(t)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut groups: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
    let mut dict = Dict::default();
    let mut unique = 0;
    let mut total = 0;
    let mut refs = 0;
    let mut maps = vec![];
    let method = std::env::var("COMPACT_METHOD").unwrap_or_else(|_| "lines".into());
    let mut seen = HashMap::new();
    let clock = Instant::now();
    for &i in &ids {
        let spans = if method.starts_with("cdc") {
            vec![[i, 0, data[i].len()]]
        } else {
            dict.index(&data, i)
        };
        let spans = if method == "lines" {
            spans
        } else {
            chunk(
                &data[i],
                i,
                &mut seen,
                spans,
                if method.ends_with("512") { 512 } else { 256 },
            )
        };
        let row = groups.entry(group(i)).or_default();
        row[0] += 1;
        row[1] += data[i].len();
        let mut rebuilt = String::new();
        for &[d, a, b] in &spans {
            let t = &data[d][a..b];
            rebuilt.push_str(t);
            if d == i && a == rebuilt.len() - (b - a) {
                unique += b - a;
                row[2] += b - a
            } else {
                refs += 1
            }
        }
        ensure!(rebuilt == data[i], "reconstruction error {i}");
        total += rebuilt.len();
        maps.push((i, spans));
    }
    let summary = json!({"inventory_sha256":hash(&inventory),"minimum":MIN,"verified":ids.len(),"input":total,"unique":unique,"shared":total-unique,"references":refs,"groups":groups,"ms":start.elapsed().as_millis()});
    eprintln!(
        "method={method} dedup_ms={} shared={} refs={refs}",
        clock.elapsed().as_millis(),
        total - unique
    );
    let mut f = BufWriter::new(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&out)?,
    );
    writeln!(f, "{summary}")?;
    for row in maps {
        serde_json::to_writer(&mut f, &row)?;
        writeln!(f)?
    }
    f.flush()?;
    println!("{summary}");
    Ok(())
}
#[test]
fn changed_lines_survive() {
    let text = "Юникод".repeat(24);
    let docs = vec![
        format!("{text}\nверсия 1\n{text}\n"),
        format!("{text}\nверсия 2\n{text}\n"),
    ];
    let mut d = Dict::default();
    d.index(&docs, 0);
    let v = d.index(&docs, 1);
    assert_eq!(v.len(), 3);
    assert_eq!(v[0][0], 0);
    assert_eq!(v[2][0], 0);
    assert_eq!(&docs[1][v[1][1]..v[1][2]], "версия 2\n");
}
