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

const MIN: usize = 96;
type Span = [usize; 3]; // absolute byte offsets within the original Markdown
#[derive(Default)]
struct Dict<'a> {
    by_prefix: HashMap<&'a [u8], (usize, usize, usize)>,
}
fn lines(t: &str) -> Vec<usize> {
    let mut v = vec![0];
    v.extend(
        t.match_indices('\n')
            .map(|(i, _)| i + 1)
            .filter(|i| *i < t.len()),
    );
    v.push(t.len());
    v
}
impl<'a> Dict<'a> {
    fn index(&mut self, docs: &'a [String], id: usize) -> Vec<Span> {
        let t = &docs[id];
        let b = t.as_bytes();
        let pos = lines(t);
        let mut v = Vec::new();
        let mut start = 0;
        let mut i = 0;
        while i + 1 < pos.len() {
            let a = pos[i];
            if b.len() - a < MIN {
                break;
            }
            let mut found = None;
            if let Some(&(d, l, h)) = self.by_prefix.get(&b[a..a + MIN]) {
                let limit = h - l;
                let mut k = i;
                while k + 1 < pos.len() && pos[k + 1] - a <= limit {
                    let lo = pos[k] - a;
                    let hi = pos[k + 1] - a;
                    if b[a + lo..a + hi] != docs[d].as_bytes()[l + lo..l + hi] {
                        break;
                    }
                    k += 1
                }
                if pos[k] - a >= MIN && (l + pos[k] - a == docs[d].len() || b[pos[k] - 1] == b'\n')
                {
                    found = Some((k, d, l))
                }
            }
            if let Some((k, d, l)) = found {
                self.keep(&mut v, id, b, &pos, start, i);
                v.push([d, l, l + pos[k] - a]);
                start = k;
                i = k;
            } else {
                i += 1
            }
        }
        self.keep(&mut v, id, b, &pos, start, pos.len() - 1);
        v
    }
    fn keep(
        &mut self,
        v: &mut Vec<Span>,
        id: usize,
        b: &'a [u8],
        pos: &[usize],
        start: usize,
        end: usize,
    ) {
        if start == end {
            return;
        }
        let h = pos[end];
        v.push([id, pos[start], h]);
        for &l in &pos[start..end] {
            if h - l < MIN {
                break;
            }
            let rec = self.by_prefix.entry(&b[l..l + MIN]).or_insert((id, l, h));
            if h - l > rec.2 - rec.1 {
                *rec = (id, l, h)
            }
        }
    }
}
fn hash(s: &[u8]) -> String {
    format!("{:x}", Sha256::digest(s))
}
fn chunk<'a>(
    t: &'a str,
    id: usize,
    seen: &mut HashMap<&'a str, Span>,
    spans: Vec<Span>,
    avg: usize,
) -> Vec<Span> {
    let mut ret = vec![];
    for [d, l, h] in spans {
        if d != id {
            ret.push([d, l, h]);
            continue;
        }
        let mut a = l;
        for c in fastcdc::v2020::FastCDC::new(&t.as_bytes()[l..h], 64, avg, avg * 4) {
            let mut b = l + c.offset + c.length;
            while !t.is_char_boundary(b) {
                b += 1
            }
            let seg = [id, a, b];
            if b - a >= MIN {
                ret.push(*seen.entry(&t[a..b]).or_insert(seg))
            } else {
                ret.push(seg)
            }
            a = b;
        }
    }
    ret
}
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
