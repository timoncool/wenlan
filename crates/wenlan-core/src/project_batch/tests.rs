//! Local-only regression tests. No model, credentials or network required.
use super::*;
#[tokio::test]
async fn physical_utf8_literal_is_not_a_failed_decode() -> Result<()> {
    let t = tempfile::tempdir()?;
    let root = t.path().join("job");
    let files = t.path().join("files");
    fs::create_dir(&root)?;
    fs::create_dir(&files)?;
    let body = include_str!("../../../../tools/studio-ingest/src/main.rs");
    assert!(body.contains('\u{fffd}'));
    fs::write(files.join("main.rs"), body)?;
    fs::write(files.join("opaque"), [255u8, 254, 0, 1])?;
    fs::write(
        files.join("noise.txt"),
        "Process exited with code 1\n\u{fffd}",
    )?;
    save(
        &root.join("project.json"),
        &json!({"name":"File source","structured_documents":true,"source_symbols":true,"sources":[{"path":files,"kind":"files"}],
        "roots":"files","anchors":"Wenlan","other_topics":"^never$","request_tokens":2048,"packet_tokens":8192}),
    )?;
    prepare(&root, false).await?;
    let info = trace(&root, None, Some(&sha(body)))?;
    assert_eq!(info["document"]["decision"], "ready");
    assert_eq!(info["documents"]["local:private"], 1);
    assert_eq!(info["documents"]["hold:noise"], 1);
    assert_eq!(fs::read_to_string(files.join("main.rs"))?, body);
    Ok(())
}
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
    assert_eq!(audit_holds(&root, None).await?["held"], 0);
    let chain = trace(&root, None, Some(&sha(original)))?;
    assert_eq!(chain["document"]["origins"], 2);
    assert_eq!(chain["documents_all_parts_checked"], 0);
    assert_eq!(
        chain["unique_bytes_by_state"]["unsubmitted"],
        first["unique_ready_bytes"]
    );
    assert_eq!(
        chain["reconstructed_bytes_by_state"]["unsubmitted"],
        first["source_bytes"]
    );
    assert!(chain["exact_reuse_bytes"].as_u64().unwrap() > 0);
    ensure!(
        first["documents"] == 2 && first["records"] == 3,
        "lost origin"
    );
    ensure!(
        first["unique_ready_bytes"].as_u64().unwrap() < first["source_bytes"].as_u64().unwrap(),
        "no shared intervals"
    );
    ensure!(verify(&root).await? == first, "offline round trip");
    let original_plan = fs::read(root.join("plan.json"))?;
    let original_ledger = fs::read(root.join("ledger.jsonl"))?;
    let empty = delta(&root).await?;
    assert_eq!(empty["unique_extra_bytes"], 0);
    assert_eq!(empty["unchanged_planned"], 2);
    assert_eq!(
        first["cleaned_texts"], 0,
        "parser source misclassified as its own transcript"
    );
    fs::write(
        files.join("delta.rs"),
        format!("{original}{}", include_str!("coverage.rs")),
    )?;
    let added = delta(&root).await?;
    assert!(audit_holds(&root, None).await.is_err());
    assert_eq!(added["added_documents"], 1);
    assert_eq!(added["additional_candidates"], 1);
    assert!((1..=include_str!("coverage.rs").len())
        .contains(&(added["unique_extra_bytes"].as_u64().unwrap() as usize)));
    assert_eq!(fs::read(root.join("plan.json"))?, original_plan);
    assert_eq!(fs::read(root.join("ledger.jsonl"))?, original_ledger);
    assert!(!root.join("queue.json").exists());
    assert!(verify(&root).await.is_err());
    // Check the original payload independently of source drift.
    let m = load(&root)?;
    let digest = &m.packets[0].digest;
    let mock = json!({"file":"local","attempted":true,"batch":"local","phase":"review","input":0,"output":0,"verified":0,"failed":0,"skipped":0});
    save(
        &root.join("queue.json"),
        &json!({"plan":sha(&original_plan),"jobs":{(digest):mock}}),
    )?;
    let staged = stage(&root).await?;
    assert_eq!(
        audit_holds(&root, staged["projection"].as_str()).await?["held"],
        0
    );
    let chain = trace(&root, staged["projection"].as_str(), None)?;
    assert!(chain["unique_bytes_by_state"]["review"].as_u64().unwrap() > 0);
    assert_eq!(chain["jobs"], 1);
    assert_eq!(chain["documents_containing_located_quote"], 0);
    assert_eq!(staged["reproduced"], false);
    let hash = staged["projection"].as_str().unwrap();
    assert!(adopt(&root, hash).is_err());
    let replay = stage(&root).await?;
    assert_eq!(replay["reproduced"], true);
    assert_eq!(adopt(&root, hash)?["submitted"], 0);
    let (live, _) = active(&root)?;
    assert_eq!(live.packets[0].digest, *digest);
    let journal: V = read(&root.join("queue.json"))?;
    assert_eq!(journal["jobs"][digest]["phase"], "review");
    // A second source addition must be possible after an adopted, redacted
    // generation. The first paid request cannot drift or be assigned twice.
    fs::write(
        files.join("newer.rs"),
        format!("{} \n// C:/Users/Private/Notes\n", include_str!("graph.rs")),
    )?;
    let mut profile: V = read(&root.join("project.json"))?;
    profile["anchors"] = json!("Wenlan|extended-alias");
    save(&root.join("delta/project.json"), &profile)?;
    let next = stage(&root).await?;
    let id = next["projection"].as_str().unwrap();
    assert_eq!(next["stats"]["parent"], hash);
    assert_ne!(hash, id);
    assert_eq!(stage(&root).await?["reproduced"], true);
    assert!(!matches_prompt(&root, "/outside", "extended-alias")?);
    assert_eq!(adopt(&root, id)?["submitted"], 0);
    assert!(matches_prompt(&root, "/outside", "extended-alias")?);
    assert!(!matches_prompt(&root, "/outside", "unrelated")?);
    let (latest, _) = active(&root)?;
    assert_eq!(latest.packets[0].digest, *digest);
    assert_eq!(delta(&root).await?["review_prior"], 0);
    assert_eq!(delta(&root).await?["unique_extra_bytes"], 0);
    assert!(adopt(&root, id).is_err());
    for packet in latest.packets.iter().skip(1) {
        let s = String::from_utf8(provider::read_inputs(&root, packet)?)?;
        assert!(!s.contains("C:/Users/Private/Notes"));
    }
    assert_eq!(fs::read(root.join("plan.json"))?, original_plan);
    assert_eq!(fs::read(root.join("ledger.jsonl"))?, original_ledger);
    let path = packet_path(&root, &m.packets[0].digest);
    assert!(provider::read_inputs(&root, &m.packets[0]).is_ok());
    fs::OpenOptions::new()
        .append(true)
        .open(path)?
        .write_all(b"\n")?;
    assert!(trace(&root, None, None).is_err());
    ensure!(
        provider::read_inputs(&root, &m.packets[0]).is_err(),
        "modified payload admitted"
    );
    Ok(())
}
#[tokio::test]
async fn zstd_session_and_edit_provenance() -> Result<()> {
    let t = tempfile::tempdir()?;
    let dir = t.path().join("chats");
    fs::create_dir(&dir)?;
    let record = json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","text":"Wenlan"}}});
    fs::write(
        dir.join("history.jsonl.zst"),
        zstd::encode_all(record.to_string().as_bytes(), 1)?,
    )?;
    let p: Project = serde_json::from_value(
        json!({"name":"Wenlan","sources":[{"path":dir,"kind":"codex","mixed":true}],"roots":"/Wenlan/","anchors":"Wenlan","other_topics":"OtherStudio","packet_tokens":512,"request_tokens":256}),
    )?;
    let mut v = input::collect(&p, &t.path().join("job")).await?;
    assert_eq!(v.len(), 1);
    let d = &mut v[0];
    assert_eq!(d.text, "Wenlan");
    d.origins[0].kind = "legacy-draft".into();
    d.origins[0].target = "D:\\work\\Wenlan\\main.rs".into();
    let policy = input::Policy::new(&p)?;
    assert_eq!(policy.assess(d), "ready");
    d.origins[0].target = "D:\\work\\OtherStudio\\main.rs".into();
    assert_ne!(policy.assess(d), "ready");
    d.origins[0].target = "D:\\work\\Wenlan\\.env".into();
    assert_eq!(policy.assess(d), "local:private");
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
#[test]
fn preserve_annotated_rule_without_admitting_the_mixed_parent() -> Result<()> {
    let p: Project = serde_json::from_value(
        json!({"name":"Music","roots":"/musical/","anchors":"UMS","other_topics":"other-project|<response-annotations>","packet_tokens":5000,"request_tokens":1024}),
    )?;
    let policy = input::Policy::new(&p)?;
    let anns = json!([{"text":"UMS: install?","annotation":"only after verification"},{"text":"UMS other-project","annotation":"private"}]);
    let text=format!("<response-annotations>{anns}</response-annotations>\n## My request:\nUMS: do not change the archive");
    let o = Origin {
        kind: "codex".into(),
        actor: "user".into(),
        path: "a/session.jsonl".into(),
        reason: "turn:mixed".into(),
        scope: "review".into(),
        pos: "123".into(),
        stamp: "2026-01-01".into(),
        target: String::new(),
    };
    let mut docs = vec![Document {
        digest: sha(&text),
        text,
        origins: vec![o],
    }];
    input::supplement_turns(&mut docs, &policy);
    assert_eq!(docs.len(), 3);
    assert_eq!(policy.assess(&mut docs[0]), "hold:mixed");
    assert!(docs[1].text.contains("only after verification"));
    assert!(!docs[1].text.contains("private"));
    assert!(docs[2].origins[0].reason.contains(&docs[0].digest));
    assert_eq!(docs[2].origins[0].pos, "123");
    let mut chain = vec![];
    let texts = vec![
        "UMS rules".to_string(),
        docs[1].text.clone(),
        "next turn".to_string(),
    ];
    for (i, text) in texts.iter().enumerate() {
        let mut o = docs[1].origins[0].clone();
        if i != 1 {
            o.reason = "turn:context".into();
            o.scope = "ums".into();
        }
        o.pos = (123 + i).to_string();
        chain.push(Entry {
            hash: sha(text),
            bytes: text.len(),
            origins: vec![o],
            decision: if i == 2 {
                "hold:unresolved"
            } else {
                "hold:context"
            }
            .into(),
            clean: sha(text),
            size: text.len(),
            recipe: vec![],
            diagnostic_ranges: None,
        });
    }
    policy.conversations(&mut chain, &texts);
    assert!(chain.iter().all(|e| e.decision == "ready"));
    chain[0].decision = "hold:mixed".into();
    chain[2].decision = "hold:unresolved".into();
    policy.conversations(&mut chain, &texts);
    assert_eq!(chain[2].decision, "hold:unresolved");
    Ok(())
}
