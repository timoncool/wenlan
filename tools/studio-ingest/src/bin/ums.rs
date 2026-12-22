use std::io::{self, BufRead, Read, Write};
#[allow(dead_code)]
mod original {
    include!("../main.rs");
    // Return all role-bearing records before finish() removes annotation context.
    pub fn parse(kind: &str, data: &[u8]) -> Vec<u8> {
        let mut session = Session::default();
        let mut result = Vec::new();
        for (i, b) in data.split(|x| *x == b'\n').enumerate() {
            if b.is_empty() {
                continue;
            }
            if kind == "codex" && !b.starts_with(b"{") {
                continue;
            }
            let Ok(v) = serde_json::from_slice::<V>(b) else {
                result.push(json!([i + 1, "bad", "", "", "", false]));
                continue;
            };
            session.parse(kind, &v);
            for mut item in session.items.drain(..).chain(session.alt.drain(..)) {
                let via = st(&item["via"]);
                let mut text = st(&item["text"]).to_string();
                if via == "completed" && text.is_empty() {
                    text = st(&v["payload"]["item"]["text"]).to_owned()
                }
                if text.is_empty() {
                    continue;
                }
                item["text"] = V::String(text);
                result.push(json!([
                    i + 1,
                    item["via"],
                    item["role"],
                    item["text"],
                    item["time"],
                    item["id"]
                ]));
            }
        }
        serde_json::to_vec(&result).unwrap()
    }
}
#[allow(dead_code)]
mod exact {
    include!("compact.rs");
    pub fn export(docs: Vec<String>) {
        let mut out = BufWriter::new(std::io::stdout().lock());
        let mut dict = Dict::default();
        let mut seen = HashMap::new();
        for (i, s) in docs.iter().enumerate() {
            let spans = chunk(s, i, &mut seen, dict.index(&docs, i), 512);
            let mut off = 0;
            let mut merged = Vec::<Span>::new();
            for [d, a, b] in spans {
                assert_eq!(s.as_bytes()[off..off + b - a], docs[d].as_bytes()[a..b]);
                assert!(d < i || (d == i && a <= off));
                off += b - a;
                if let Some(last) = merged.last_mut() {
                    if last[0] == d && last[2] == a {
                        last[2] = b;
                        continue;
                    }
                }
                merged.push([d, a, b]);
            }
            assert_eq!(off, s.len());
            serde_json::to_writer(&mut out, &merged).unwrap();
            out.write_all(b"\n").unwrap();
        }
    }
}
fn main() -> io::Result<()> {
    let mut input = io::BufReader::new(io::stdin().lock());
    let mut docs = vec![];
    while !input.fill_buf()?.is_empty() {
        let mut header = [0; 5];
        input.read_exact(&mut header)?;
        let n = u32::from_le_bytes(header[1..].try_into().unwrap()) as usize;
        let mut data = vec![0; n];
        input.read_exact(&mut data)?;
        if header[0] == 0 {
            docs.push(String::from_utf8(data).unwrap());
            continue;
        }
        let result = original::parse(if header[0] == 1 { "claude" } else { "codex" }, &data);
        let mut out = io::stdout().lock();
        out.write_all(&(result.len() as u32).to_le_bytes())?;
        out.write_all(&result)?;
        out.flush()?;
    }
    if !docs.is_empty() {
        exact::export(docs);
    }
    Ok(())
}
