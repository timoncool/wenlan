//! Independent reverse check. Reconstruct each admitted document using only
//! the user-data field of the final requests and the backreferences.
use super::*;
pub(super) fn check(root: &Path, m: &Manifest, entries: &[Entry]) -> Result<()> {
    let mut chunks: Vec<Vec<(usize, String)>> = (0..entries.len()).map(|_| vec![]).collect();
    let mut seen = HashSet::new();
    for packet in &m.packets {
        let bytes = provider::read_inputs(root, packet)?;
        for (r, line) in packet.requests.iter().zip(bytes.split(|b| *b == b'\n')) {
            ensure!(seen.insert(&r.key), "custom_id repeated across packets");
            let row: V = serde_json::from_slice(line)?;
            let parts: Vec<V> =
                serde_json::from_str(row["body"]["input"].as_str().context("no payload")?)?;
            for (part, wire) in r.parts.iter().zip(parts) {
                let e = entries.get(part.doc).context("orphan part")?;
                ensure!(
                    e.decision == "ready"
                        && wire["id"] == e.hash[..16]
                        && wire["start"] == part.start,
                    "wrong source"
                );
                let s = wire["text"].as_str().context("missing text")?;
                ensure!(
                    part.end > part.start && s.len() == part.end - part.start,
                    "wrong part length"
                );
                chunks[part.doc].push((part.start, s.to_owned()));
            }
        }
    }
    let mut rebuilt = Vec::<Vec<u8>>::with_capacity(entries.len());
    for (id, (e, mut parts)) in entries.iter().zip(chunks).enumerate() {
        if e.decision != "ready" {
            ensure!(
                parts.is_empty() && e.recipe.is_empty(),
                "non-admitted data in input"
            );
            rebuilt.push(vec![]);
            continue;
        }
        parts.sort_by_key(|p| std::cmp::Reverse(p.0));
        let mut dst = Vec::with_capacity(e.size);
        for &[d, a, b] in &e.recipe {
            ensure!(b > a && d <= id, "bad reference");
            if d == id && a == dst.len() {
                while dst.len() < b {
                    let (off, s) = parts.pop().context("gap in final model input")?;
                    ensure!(off == dst.len(), "missing or overlapping range");
                    dst.extend_from_slice(s.as_bytes());
                }
                ensure!(dst.len() == b, "fragment overlaps duplicate range");
            } else if d == id {
                ensure!(b <= dst.len(), "self reference");
                dst.extend_from_within(a..b);
            } else {
                dst.extend_from_slice(rebuilt[d].get(a..b).context("unresolved origin")?);
            }
        }
        ensure!(
            parts.is_empty() && dst.len() == e.size && sha(&dst) == e.clean,
            "cannot recover source {id} from final input"
        );
        rebuilt.push(dst);
    }
    Ok(())
}
