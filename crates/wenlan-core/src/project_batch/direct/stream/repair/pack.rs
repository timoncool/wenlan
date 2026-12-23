//! Pack small independent corrections. Record one physical receipt per call,
//! with an exact, replayable, one-to-one mapping to source-level decisions.
use super::*;
#[test]
fn two_members_are_checked_separately_and_swapped_pointer_fails() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("direct");
    let src = [
        json!({"id":"a","start":0,"kind":"code","text":"const A = 12;"}),
        json!({"id":"b","start":7,"kind":"test","text":"assert_eq!(B, 32);"}),
    ];
    let digest = sha("packet");
    let parent = json!({"metadata":{"digest":digest,"first":1,"end":2,"packet_parts":2,"source_positions":[[1,1],[1,2]]},"work_id":sha("parent"),"body":request("Example",&src)?});
    let mut tasks = vec![];
    for pos in 0..2 {
        let dir = root
            .join("waves")
            .join(&digest)
            .join("1/repair")
            .join((pos + 1).to_string())
            .join("2");
        fs::create_dir_all(&dir)?;
        tasks.push(Task {
            dir,
            pos,
            round: 2,
            input: child(&parent, &src[pos], pos, 2, "ошибка цитирования")?,
        });
    }
    let groups = group(tasks);
    assert_eq!(groups.len(), 1);
    let tasks = &groups[0];
    let r = make(tasks, &src)?;
    let id = hash_id(&r["work_id"])?;
    let folder = root.join("corrections/groups").join(id);
    fs::create_dir_all(&folder)?;
    save(&folder.join("input"), &r)?;
    let item =
        json!({"claim_ru":"Значение B = 32","state":"observed","topic":"B","edges":[],"lines":[1]});
    let slots = json!({"p0001":{"items":[item],"reason":""},"p0002":{"items":[item],"reason":""}});
    let raw=json!({"status":"completed","output":[{"type":"message","status":"completed","content":[{"type":"output_text","text":slots.to_string()}]}],"usage":{"input_tokens":1,"output_tokens":1}}).to_string();
    fs::write(folder.join("response"), &raw)?;
    save(&folder.join("attempt"), &json!({"id":sha("attempt")}))?;
    save(
        &folder.join("receipt"),
        &json!({"http":200,"request":sha(r.to_string()),"reply":sha(&raw),"attempt":sha("attempt")}),
    )?;
    for (i, t) in tasks.iter().enumerate() {
        save(&t.dir.join("group"), &json!({"id":id,"index":i}))?;
        let (v, _, _) = read_member(&t.dir, &t.input, &src, i)?.unwrap();
        assert_eq!(v.len(), i);
        save(&t.dir.join("group"), &json!({"id":id,"index":1-i}))?;
        assert!(read_member(&t.dir, &t.input, &src, i).is_err());
    }
    Ok(())
}
pub(super) fn group(tasks: Vec<Task>) -> Vec<Vec<Task>> {
    let mut groups = vec![];
    let mut pending = vec![];
    let mut size = 0;
    for t in tasks {
        let body = &t.input["body"];
        let feedback = body["instructions"]
            .as_str()
            .unwrap_or("")
            .split("[WENLAN-RECHECK]")
            .last()
            .unwrap_or("");
        let units =
            plan::tokens(body["input"].as_str().unwrap_or("")) + plan::tokens(feedback) + 32;
        if size + units > 6500 && !pending.is_empty() {
            groups.push(std::mem::take(&mut pending));
            size = 0;
        }
        size += units;
        pending.push(t);
    }
    if !pending.is_empty() {
        groups.push(pending)
    }
    groups
}
fn root(dir: &Path) -> Result<PathBuf> {
    // direct/waves/<digest>/<first>/repair/<position>/<round>
    let base = dir.ancestors().nth(6).context("missing parent")?;
    ensure!(base.ends_with("direct"), "wrong repair root");
    Ok(base.join("corrections").join("groups"))
}
fn make(tasks: &[Task], src: &[V]) -> Result<V> {
    let mut parts = vec![];
    let mut ids = vec![];
    let mut notes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut seen = HashSet::new();
    for (i, t) in tasks.iter().enumerate() {
        ensure!(
            seen.insert(t.pos)
                && t.round == tasks[0].round
                && t.input["metadata"]["digest"] == tasks[0].input["metadata"]["digest"],
            "overlap or mixed correction"
        );
        let bound: V = serde_json::from_str(t.input["body"]["input"].as_str().context("source")?)?;
        let mut v = bound["p0001"].clone();
        v["text"] = src[t.pos]["text"].clone();
        parts.push(v);
        ids.push(t.input["work_id"].clone());
        let feedback = t.input["body"]["instructions"]
            .as_str()
            .context("instructions")?
            .split_once("[WENLAN-RECHECK]")
            .context("missing feedback")?
            .1
            .replace("p0001", "соответствующего ключа");
        notes.entry(feedback).or_default().push(slot(i));
    }
    pipeline::outbound(&parts)?;
    let mut body = request("Исправление проверенных источников", &parts)?;
    let mut prompt = body["instructions"].as_str().context("prompt")?.to_owned();
    prompt.push_str("\nИсправь ошибки отдельных ключей. У каждого свой источник. Не переноси между ключами строки и факты. Пустое сообщение, приветствие или реплика без обоснованного факта не повод его выдумывать. В тестах описывай наблюдаемые проверки, не поведение продукта.");
    for (note, keys) in notes {
        prompt.push_str(&format!("\nДля {}: {note}", keys.join(", ")))
    }
    body["instructions"] = json!(prompt);
    constrain_evidence(&parts, &mut body)?;
    preflight(&parts, &body)?;
    let meta = json!({"members":ids,"digest":tasks[0].input["metadata"]["digest"],"round":tasks[0].round,"body_sha":sha(body.to_string()),"end":tasks.last().context("empty")?.pos+1});
    Ok(json!({"metadata":meta,"work_id":sha(meta.to_string()),"body":body}))
}
// Only data from the authenticated model output may reach evaluate_slots.
// The index, member identity and exact request input must all agree.
pub(super) fn read_member(
    dir: &Path,
    input: &V,
    src: &[V],
    pos: usize,
) -> Result<Option<(Vec<V>, V, usize)>> {
    let pointer: V = read(&dir.join("group"))?;
    let id = hash_id(&pointer["id"])?;
    let index = pointer["index"].as_u64().context("member")? as usize;
    let path = root(dir)?.join(id);
    let g: V = read(&path.join("input"))?;
    let m = &g["metadata"];
    ensure!(
        g["work_id"] == id
            && sha(m.to_string()) == id
            && m["body_sha"] == sha(g["body"].to_string())
            && m["digest"] == input["metadata"]["digest"]
            && m["round"] == input["metadata"]["round"]
            && m["members"][index] == input["work_id"],
        "group membership changed"
    );
    let bound: V = serde_json::from_str(g["body"]["input"].as_str().context("input")?)?;
    let local: V = serde_json::from_str(input["body"]["input"].as_str().context("local")?)?;
    let mut expected = local["p0001"].clone();
    expected["part"] = json!(index + 1);
    ensure!(bound[slot(index)] == expected, "changed member source");
    if !path.join("receipt").try_exists()? {
        return Ok(None);
    }
    let proof: V = read(&path.join("receipt"))?;
    let attempt: V = read(&path.join("attempt"))?;
    let bytes = fs::read(path.join("response"))?;
    ensure!(
        proof["request"] == sha(g.to_string())
            && proof["reply"] == sha(&bytes)
            && proof["attempt"] == hash_id(&attempt["id"])?,
        "invalid shared receipt"
    );
    if wave::quarantine(&path, &g, &proof)? {
        ensure!(
            !dir.join("group-review").try_exists()?,
            "changed group transport"
        );
        return Ok(None);
    }
    let raw: V = serde_json::from_slice(&bytes)?;
    let refused = wave::refused(proof["http"].as_u64().context("missing HTTP status")?, &raw);
    ensure!(
        proof["http"] == 200 || refused,
        "invalid shared HTTP status"
    );
    let valid = (|| -> Result<V> {
        if refused {
            anyhow::bail!(
                "provider_refused: {}",
                raw["error"]["code"].as_str().context("code")?
            );
        }
        let (slots, _, _) =
            contract::decode(&json!({"response":{"body":raw,"status_code":200},"error":null}))?;
        let len = m["members"].as_array().context("members")?.len();
        ensure!(
            slots
                .as_object()
                .is_some_and(|o| o.len() == len && (0..len).all(|i| o.contains_key(&slot(i)))),
            "wrong correction slots"
        );
        let unit = &src[pos..=pos];
        let check = evaluate_slots(unit, json!({"p0001":slots[slot(index)]}), 0, 0)?;
        pipeline::screen(&check, input)?;
        let answer = supported(&check, unit)?;
        contract::validate(unit, &answer)?;
        Ok(
            json!({"id":input["work_id"],"digest":m["digest"],"start":pos,"end":pos+1,"knowledge":answer,"held_edges":check["report"]["issues"]}),
        )
    })();
    let status = match &valid {
        Ok(v) => {
            json!({"status":"accepted","result":sha(v.to_string()),"reply":proof["reply"],"group":id,"claims":v["knowledge"]["items"].as_array().context("items")?.len()})
        }
        Err(e) => {
            json!({"status":if refused {"provider_refused"} else {"held"},"reason":e.to_string(),"group":id,"reply":proof["reply"]})
        }
    };
    let verdict = dir.join("group-review");
    if verdict.try_exists()? {
        ensure!(read::<V>(&verdict)? == status, "changed group verdict")
    } else {
        save(&verdict, &status)?;
    }
    Ok(Some((valid.into_iter().collect(), raw, index)))
}
pub(super) async fn dispatch(
    mut group: Vec<Task>,
    client: &reqwest::Client,
    src: &[V],
    tx: &Ready,
) -> Result<usize> {
    if group.len() == 1 {
        return Ok(usize::from(
            send(group.pop().unwrap(), client, src, tx).await?,
        ));
    }
    if let Some(tx) = tx {
        ensure!(!tx.is_closed(), "writer stopped")
    }
    let r = make(&group, src)?;
    let base = root(&group[0].dir)?;
    fs::create_dir_all(&base)?;
    let path = base.join(hash_id(&r["work_id"])?);
    fs::create_dir(&path).context("already reserved shared call; no resend")?;
    save(&path.join("input"), &r)?;
    for (index, t) in group.iter().enumerate() {
        fs::create_dir_all(t.dir.parent().context("unit")?)?;
        fs::create_dir(&t.dir)?;
        save(&t.dir.join("input"), &t.input)?;
        save(
            &t.dir.join("group"),
            &json!({"id":r["work_id"],"index":index}),
        )?;
    }
    wave::fetch(client, &path, &r).await?;
    if path.join("transport-hold").try_exists()? {
        return Ok(0);
    }
    let mut n = 0;
    for t in &group {
        let (rows, _, _) = read_member(&t.dir, &t.input, src, t.pos)?.context("missing receipt")?;
        n += rows.len();
        if let Some(tx) = tx {
            for row in rows {
                tx.send(Verified(row)).await.context("writer stopped")?;
            }
        }
    }
    eprintln!(
        "{}",
        json!({"packet":group[0].input["metadata"]["packet"],"correction":group[0].round,"group_parts":group.len(),"accepted_parts":n})
    );
    Ok(n)
}
