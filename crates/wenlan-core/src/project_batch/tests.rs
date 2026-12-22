//! Local-only regression tests. No model, credentials or network required.
use super::*;
#[tokio::test]
async fn roundtrip_and_tamper() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("job");
    fs::create_dir(&root)?;
    let files = temp.path().join("src");
    fs::create_dir(&files)?;
    // Real Rust files, one identical copy and one changed suffix.
    let original = include_str!("exact.rs");
    fs::write(files.join("a.rs"), original)?;
    fs::write(files.join("copy.rs"), original)?;
    fs::write(
        files.join("b.rs"),
        format!("{original}{}", include_str!("terminal.rs")),
    )?;
    save(
        &root.join("project.json"),
        &json!({"name":"Wenlan","sources":[{"path":files,"kind":"files"}],"roots":"src","anchors":"Wenlan","other_topics":"^never$","packet_tokens":512,"request_tokens":256}),
    )?;
    let first = prepare(&root, false).await?;
    ensure!(
        first["documents"] == 2 && first["records"] == 3,
        "lost origin"
    );
    ensure!(
        first["unique_ready_bytes"].as_u64().unwrap() < first["source_bytes"].as_u64().unwrap(),
        "no shared intervals"
    );
    ensure!(verify(&root).await? == first, "offline round trip");
    let m = load(&root)?;
    let path = packet_path(&root, &m.packets[0].digest);
    fs::OpenOptions::new()
        .append(true)
        .open(path)?
        .write_all(b"\n")?;
    ensure!(verify(&root).await.is_err(), "modified payload admitted");
    Ok(())
}
#[test]
fn evidence_rejects_wrong_numbers_missing_parts_and_fake_quotes() {
    let text = include_str!("exact.rs");
    let src = json!([{"role":"source","text":text}]);
    let mut v = json!({"items":[{"topic":"FastCDC","state":"observed","evidence":[{"part":1,"quote":"const MIN: usize = 96;"}],"claim":"MIN: 96","edges":[]}],"skipped":[]});
    assert!(contract::validate(src.as_array().unwrap(), &v).is_ok());
    v["items"][0]["claim"] = json!("MIN: 97");
    assert!(contract::validate(src.as_array().unwrap(), &v).is_err());
    v["items"][0]["evidence"][0]["quote"] = json!("const MIN: usize = 97;");
    assert!(contract::validate(src.as_array().unwrap(), &v).is_err());
    v["items"] = json!([]);
    assert!(contract::validate(src.as_array().unwrap(), &v).is_err());
}
