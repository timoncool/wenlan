//! Independent reverse check. Reconstruct each admitted document using only
//! the user-data field of the final requests and the backreferences.
use super::*;
pub(super) fn check(root: &Path, m: &Manifest, entries: &[Entry]) -> Result<()> {
    rebuild(root, m, entries).map(drop)
}
pub(super) fn rebuild(root: &Path, m: &Manifest, entries: &[Entry]) -> Result<Vec<Vec<u8>>> {
    reconstruct(root, m, entries, None)
}

// Keep the exact same receipt and reconstruction checks for every dependency.
// This is for derived views only. It is never a substitute for the full audit.
pub(super) fn selected(root: &Path, m: &Manifest, entries: &[Entry],
    mut needed: HashSet<usize>) -> Result<Vec<Vec<u8>>> {
    ensure!(needed.iter().all(|&i| i < entries.len()), "unknown requested source");
    for i in (0..entries.len()).rev() {
        if needed.contains(&i) {
            for &[d, _, _] in &entries[i].recipe {
                ensure!(d <= i, "forward reference");
                needed.insert(d);
            }
        }
    }
    reconstruct(root, m, entries, Some(&needed))
}

fn reconstruct(root: &Path, m: &Manifest, entries: &[Entry], selected: Option<&HashSet<usize>>)
    -> Result<Vec<Vec<u8>>> {
    let wanted = |id: usize| selected.is_none_or(|ids| ids.contains(&id));
    let mut chunks: Vec<Vec<(usize, String)>> = (0..entries.len()).map(|_| vec![]).collect();
    let mut seen = HashSet::new();
    for r in m.packets.iter().flat_map(|p| &p.requests) {
        ensure!(seen.insert(&r.key), "custom_id repeated across packets");
    }
    // The packet integrity check already decodes the body. Consume that
    // very payload instead of deserializing hundreds of MB a second time.
    let decoded = m
        .packets
        .par_iter()
        .filter(|p| selected.is_none() || p.requests.iter().flat_map(|r| &r.parts).any(|part| wanted(part.doc)))
        .map(|packet| -> Result<_> {
            let mut segments = vec![];
            provider::visit_inputs(root, packet, |r, parts| {
                for (part, mut wire) in r.parts.iter().zip(parts) {
                    let e = entries.get(part.doc).context("orphan part")?;
                    ensure!(
                        e.decision == "ready"
                            && e.hash.get(..16).is_some_and(|id| wire["id"] == id)
                            && wire["start"] == part.start,
                        "wrong source"
                    );
                    let V::String(s) = wire["text"].take() else {
                        anyhow::bail!("missing text")
                    };
                    ensure!(
                        part.end > part.start && s.len() == part.end - part.start,
                        "wrong part length"
                    );
                    if wanted(part.doc) { segments.push((part.doc, part.start, s)); }
                }
                Ok(())
            })?;
            Ok(segments)
        })
        .collect::<Result<Vec<_>>>()?;
    for (doc, start, s) in decoded.into_iter().flatten() {
        chunks[doc].push((start, s));
    }
    let mut rebuilt = Vec::<Vec<u8>>::with_capacity(entries.len());
    for (id, (e, mut parts)) in entries.iter().zip(chunks).enumerate() {
        if !wanted(id) {
            rebuilt.push(vec![]);
            continue;
        }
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
    Ok(rebuilt)
}
