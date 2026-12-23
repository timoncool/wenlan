//! Pinned reference sources. No checkout, filtering through a shell, or
//! network access. One native Git batch reader per requested tree.
use super::*;
use crate::{code_basis_recheck::is_git_blob_id, repo_wiki::git};
use std::{
    io::Read,
    process::{Command, Stdio},
};

fn local(path: &Path) -> Command {
    let mut cmd = git(path);
    cmd.env("GIT_NO_LAZY_FETCH", "1").args([
        "--no-lazy-fetch",
        "--no-replace-objects",
        "--no-optional-locks",
    ]);
    cmd
}
fn object_id(id: &str) -> bool {
    is_git_blob_id(id)
        || (id.len() == 64
            && id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
}
pub(super) fn tree(p: &Pin) -> Result<Vec<(String, String, Origin)>> {
    ensure!(object_id(&p.revision), "expected full commit id");
    let path = p.path.canonicalize()?;
    let rev = p.revision.as_str();
    let info = local(&path)
        .args([
            "show",
            "-s",
            "--no-show-signature",
            "--format=%H%n%cI",
            rev,
            "--",
        ])
        .output()?;
    ensure!(info.status.success(), "unavailable pinned commit {rev}");
    let meta = std::str::from_utf8(&info.stdout)?;
    let mut fields = meta.lines();
    ensure!(fields.next() == Some(rev), "wrong commit id");
    let stamp = fields.next().context("missing commit timestamp")?;
    let ls = local(&path).args(["ls-tree", "-r", "-z", rev]).output()?;
    ensure!(ls.status.success(), "cannot enumerate {rev}");
    let mut child = local(&path)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let result = (|| -> Result<_> {
        let mut input = child.stdin.take().context("blob reader stdin")?;
        let mut output = BufReader::new(child.stdout.take().context("blob reader stdout")?);
        let mut rows = vec![];
        for record in ls.stdout.split(|&c| c == 0).filter(|s| !s.is_empty()) {
            let (header, name) = std::str::from_utf8(record)?
                .split_once('\t')
                .context("invalid tree record")?;
            let mut parts = header.split_ascii_whitespace();
            let mode = parts.next().context("mode")?;
            let kind = parts.next().context("type")?;
            let oid = parts.next().filter(|id| object_id(id)).context("blob id")?;
            let (source, text) = if kind == "commit" && mode == "160000" {
                ("gitlink", oid.to_owned())
            } else {
                ensure!(kind == "blob", "unsupported tree entry");
                writeln!(input, "{oid}")?;
                input.flush()?;
                let mut head = String::new();
                output.read_line(&mut head)?;
                let n: usize = head
                    .trim_end()
                    .strip_prefix(&format!("{oid} blob "))
                    .with_context(|| {
                        format!("missing pinned blob {oid} at {rev}; fetch it separately")
                    })?
                    .parse()?;
                let mut data = vec![0; n];
                output.read_exact(&mut data)?;
                let mut end = [0u8; 1];
                output.read_exact(&mut end)?;
                ensure!(end[0] == b'\n', "invalid batch delimiter");
                let prefix = format!("blob {n}\0");
                let actual = if oid.len() == 40 {
                    format!(
                        "{:x}",
                        sha1::Sha1::new()
                            .chain_update(prefix)
                            .chain_update(&data)
                            .finalize()
                    )
                } else {
                    format!(
                        "{:x}",
                        Sha256::new()
                            .chain_update(prefix)
                            .chain_update(&data)
                            .finalize()
                    )
                };
                ensure!(actual == oid, "object hash mismatch");
                if mode == "120000" || data.contains(&0) {
                    ("binary", oid.to_owned())
                } else {
                    match String::from_utf8(data) {
                        Ok(s) => ("pinned-source", s),
                        Err(_) => ("binary", oid.to_owned()),
                    }
                }
            };
            let o = Origin {
                path: format!("{}@{rev}!{name}", p.path.to_string_lossy()),
                reason: "verified-tree".into(),
                kind: source.into(),
                scope: "reference".into(),
                pos: oid.to_owned(),
                stamp: stamp.to_owned(),
                actor: String::new(),
                target: String::new(),
            };
            rows.push((sha(&text), text, o));
        }
        Ok(rows)
    })();
    let status = child.wait()?;
    let rows = result?;
    ensure!(status.success(), "pinned tree reader failed");
    Ok(rows)
}

#[test]
fn reads_exact_commit_not_uncommitted_changes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let d = root.path();
    let cmd = |args: &[&str]| -> Result<String> {
        let out = git(d).args(args).output()?;
        ensure!(out.status.success(), "prepare test repository");
        Ok(String::from_utf8(out.stdout)?.trim().into())
    };
    cmd(&["init", "-q"])?;
    cmd(&["config", "core.autocrlf", "false"])?;
    let text = include_str!("exact.rs");
    fs::write(d.join("real file.rs"), text)?;
    fs::write(d.join("binary"), [0u8, 1])?;
    cmd(&["add", "."])?;
    cmd(&[
        "-c",
        "user.name=Wenlan",
        "-c",
        "user.email=test@invalid.local",
        "commit",
        "-qm",
        "fixture",
        "--no-gpg-sign",
    ])?;
    let mut pin = Pin {
        path: d.into(),
        revision: cmd(&["rev-parse", "HEAD"])?,
    };
    fs::write(d.join("real file.rs"), "modified")?;
    let rows = tree(&pin)?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].2.kind, "binary");
    assert_eq!(rows[1].1, text);
    assert_eq!(rows[1].0, sha(text));
    assert_eq!(fs::read_to_string(d.join("real file.rs"))?, "modified");
    pin.revision = "HEAD".into();
    assert!(tree(&pin).is_err());
    Ok(())
}
