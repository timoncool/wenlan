//! A snapshot may redact a Rust expression into unparseable syntax. Match
//! the exact local file to its pre-redaction digest for syntax analysis only.
//! Return neither source text nor parsed names to any network code.
use super::*;

fn verified_file(base: &Path, name: &str, expected: &str) -> Option<Vec<u8>> {
    let path = Path::new(name);
    if !path.starts_with(base)
        || path.extension()?.to_str()? != "rs"
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let file = path.canonicalize().ok()?;
    if !file.starts_with(base.canonicalize().ok()?)
        || !file.is_file()
        || file.extension()?.to_str()? != "rs"
    {
        return None;
    }
    let bytes = fs::read(file).ok()?;
    (sha(&bytes) == expected).then_some(bytes)
}

#[test]
fn file_witness_requires_the_right_root_and_revision() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().join("project");
    fs::create_dir(&base).unwrap();
    for root in [temp.path(), base.as_path()] {
        let file = root.join("lib.rs");
        fs::write(&file, "pub mod test;").unwrap();
        let r = verified_file(&base, file.to_str().unwrap(), &sha("pub mod test;"));
        assert_eq!(r.is_some(), root == base);
        assert!(verified_file(&base, file.to_str().unwrap(), &sha("pub mod other;")).is_none());
    }
}

pub(super) async fn originals(
    snapshot: &Path,
    entries: &[Entry],
    base: &Path,
) -> Result<HashMap<String, Vec<u8>>> {
    ensure!(
        base.is_absolute() && base.is_dir(),
        "expected local checkout root"
    );
    let candidates: HashSet<_> = entries
        .iter()
        .filter(|e| e.decision != "ready")
        .flat_map(|e| {
            e.origins
                .iter()
                .filter(|o| modules::local_origin(o))
                .map(|o| {
                    (
                        o.path.as_str(),
                        e.hash.as_str(),
                        o.stamp.as_str(),
                        o.reason.as_str(),
                        o.scope.as_str(),
                    )
                })
        })
        .collect();
    let db = libsql::Builder::new_local(snapshot)
        .flags(libsql::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .build()
        .await?;
    let con = db.connect()?;
    let mut rows = con
        .query(
            "SELECT path,digest,stamp,reason,scope,raw FROM records
        WHERE kind='code' AND (scope IN ('current','direct') OR
        (scope='review' AND reason='current:sensitive')) AND path LIKE '%.rs'",
            (),
        )
        .await?;
    let mut expected = HashMap::new();
    while let Some(row) = rows.next().await? {
        let p = row.get::<String>(0)?;
        let d = row.get::<String>(1)?;
        let stamp = row.get::<String>(2)?;
        let reason = row.get::<String>(3)?;
        let scope = row.get::<String>(4)?;
        if !candidates.contains(&(
            p.as_str(),
            d.as_str(),
            stamp.as_str(),
            reason.as_str(),
            scope.as_str(),
        )) {
            continue;
        }
        let Some(raw) = row.get::<Option<String>>(5)? else {
            continue;
        };
        ensure!(
            expected.insert(p, raw.clone()).is_none_or(|old| old == raw),
            "conflicting file revisions"
        );
    }
    Ok(expected
        .into_par_iter()
        .filter_map(|(path, digest)| {
            let data = verified_file(base, &path, &digest)?;
            Some((path, data))
        })
        .collect())
}
