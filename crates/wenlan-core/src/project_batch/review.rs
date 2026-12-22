//! Audit the actual responses at item granularity. This is not a second extractor.
//! Never approve an incomplete packet, alter original outputs, or create paid work.
use super::*;
type Counts = BTreeMap<String, usize>;
fn add(c: &mut Counts, key: &str, n: usize) {
    *c.entry(key.into()).or_default() += n;
}

fn align(src: &[V], item: &mut V) -> Result<Vec<V>> {
    let mut fixed = vec![];
    for ev in item["evidence"].as_array_mut().context("evidence")? {
        let quote = ev["quote"].as_str().context("quote")?;
        ensure!(!quote.trim().is_empty(), "empty quote");
        let hit = |v: &V| v["text"].as_str().is_some_and(|s| s.contains(quote));
        if contract::index(ev, src.len()).is_ok_and(|i| hit(&src[i])) {
            continue;
        }
        let mut it = src.iter().enumerate().filter(|(_, s)| hit(s));
        let (i, _) = it.next().context("unsupported quote")?;
        ensure!(it.next().is_none(), "ambiguous quote");
        fixed.push(json!({"from":ev["part"],"to":i+1}));
        ev["part"] = json!(i + 1);
    }
    Ok(fixed)
}
fn inspect(src: &[V], answer: &V, c: &mut Counts) -> Result<V> {
    let mut covered = vec![false; src.len()];
    let mut skipped = vec![false; src.len()];
    let mut by_part = vec![vec![]; src.len()];
    let mut quotes = vec![vec![]; src.len()];
    let mut skip_reasons = vec![V::Null; src.len()];
    let mut facts = vec![];
    let mut issues = vec![];
    for (k, item) in answer["items"]
        .as_array()
        .context("items")?
        .iter()
        .enumerate()
    {
        add(c, "claims", 1);
        let mut candidate = item.clone();
        let corrections = match align(src, &mut candidate) {
            Ok(changes) => changes,
            Err(e) => {
                add(c, &format!("claim: {e}"), 1);
                issues.push(json!({"item":k,"reason":e.to_string()}));
                continue;
            }
        };
        let edges = candidate["edges"].take();
        candidate["edges"] = json!([]);
        let ids = match contract::check_item(src, &candidate) {
            Ok(i) => i,
            Err(e) => {
                add(c, &format!("claim: {e}"), 1);
                issues.push(json!({"item":k,"reason":e.to_string()}));
                continue;
            }
        };
        for i in ids {
            covered[i] = true;
            if by_part[i].last() != Some(&k) {
                by_part[i].push(k);
            }
        }
        for evidence in candidate["evidence"]
            .as_array()
            .context("missing evidence")?
        {
            let i = contract::index(evidence, src.len())?;
            let q = evidence["quote"].as_str().context("missing quote")?;
            let t = src[i]["text"].as_str().context("source text")?;
            let start = t.find(q).context("unmatched quote")?;
            // Do not invent a byte location for repeated quotations.
            if t.rfind(q) == Some(start) {
                quotes[i].push([start, start + q.len()]);
            } else {
                add(c, "ambiguous_quote_ranges", 1);
            }
        }
        add(c, "citation_index_corrections", corrections.len());
        let mut kept = vec![];
        for (j, edge) in edges.as_array().context("edges")?.iter().enumerate() {
            candidate["edges"] = json!([edge]);
            match contract::check_item(src, &candidate) {
                Ok(_) => {
                    kept.push(edge);
                    add(c, "edges_with_endpoints", 1);
                }
                Err(e) => {
                    add(c, &format!("edge: {e}"), 1);
                    issues.push(json!({"item":k,"edge":j,"reason":e.to_string()}));
                }
            }
        }
        candidate["edges"] = json!(kept);
        add(c, "claims_with_evidence", 1);
        facts.push(json!({"index":k,"candidate":candidate,"corrections":corrections}));
    }
    for (k, skip) in answer["skipped"]
        .as_array()
        .context("skipped")?
        .iter()
        .enumerate()
    {
        match contract::index(skip, src.len()) {
            Ok(i) if !skipped[i] && !covered[i] => {
                skipped[i] = true;
                skip_reasons[i] = skip["reason"].clone();
            }
            _ => {
                add(c, "invalid_skip", 1);
                issues.push(json!({"skip":k,"reason":"conflicting or invalid part"}));
            }
        }
    }
    let mut gaps = vec![];
    let mut sources = vec![];
    add(c, "parts", src.len());
    for (i, v) in src.iter().enumerate() {
        let bytes = v["text"].as_str().context("source text")?.len();
        add(c, "input_text_bytes", bytes);
        quotes[i].sort_unstable();
        let mut end = 0;
        let mut quoted = 0;
        for &[a, b] in &quotes[i] {
            quoted += b.saturating_sub(a.max(end));
            end = end.max(b);
        }
        add(c, "unique_quoted_bytes", quoted);
        sources.push(json!({"part":i+1,"document":v["id"],"offset":v["start"],"bytes":bytes,
            "kind":v["kind"],"claims":by_part[i],"unique_quote_locations":quotes[i],"quoted_bytes":quoted}));
        if covered[i] {
            add(c, "parts_cited", 1);
            add(c, "bytes_in_cited_parts", bytes);
            continue;
        }
        let why = if skipped[i] { "skipped" } else { "uncited" };
        add(c, why, 1);
        add(c, "uncited_bytes", bytes);
        gaps.push(json!({"part":i+1,"reason":why,"bytes":bytes,"provider_reason":skip_reasons[i]}));
    }
    Ok(json!({"facts":facts,"issues":issues,"gaps":gaps,"sources":sources}))
}
fn packet(root: &Path, p: &Packet, job: &V) -> Result<Counts> {
    let mut seen = HashMap::new();
    let mut hashes = BTreeMap::new();
    for k in ["response_file", "errors_file"] {
        let Some(id) = job[k].as_str() else { continue };
        ensure!(
            id.chars()
                .all(|v| v.is_ascii_alphanumeric() || v == '-' || v == '_'),
            "invalid result filename"
        );
        let file = fs::read(root.join(format!("{id}.result")))?;
        hashes.insert(k, sha(&file));
        for line in file.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            let v: V = serde_json::from_slice(line)?;
            let key = v["custom_id"]
                .as_str()
                .context("result missing id")?
                .to_owned();
            ensure!(seen.insert(key, v).is_none(), "duplicate id");
        }
    }
    ensure!(
        job["checked_hash"] == sha(fs::read(root.join(format!("{}.checked.json", p.digest)))?),
        "changed receipt"
    );
    let input = provider::read_inputs(root, p)?;
    let mut totals = Counts::new();
    let mut reports = vec![];
    for (r, line) in p.requests.iter().zip(input.split(|b| *b == b'\n')) {
        let v: V = serde_json::from_slice(line)?;
        let src: Vec<V> = serde_json::from_str(v["body"]["input"].as_str().context("source")?)?;
        let data = seen.remove(&r.key);
        let mut report = match data
            .as_ref()
            .context("missing result")
            .and_then(contract::decode)
        {
            Ok((answer, _, _)) => inspect(&src, &answer, &mut totals)?,
            Err(e) => {
                add(&mut totals, "parts", src.len());
                add(&mut totals, "failed_parts", src.len());
                add(&mut totals, &format!("request: {e}"), 1);
                json!({"failure":e.to_string(),"retry_parts":src.len()})
            }
        };
        report["id"] = json!(r.key);
        reports.push(report);
    }
    ensure!(
        seen.is_empty() && reports.len() == p.requests.len(),
        "extraneous or missing row"
    );
    add(&mut totals, "requests", reports.len());
    save(
        &root.join(format!("{}.review.json", p.digest)),
        &json!({"packet":p.digest,"files":hashes,"totals":totals,"reports":reports}),
    )?;
    Ok(totals)
}
pub fn review(root: &Path) -> Result<V> {
    let _guard = lock(root)?;
    let (m, _) = active(root)?;
    let q: V = read(&root.join("queue.json"))?;
    ensure!(
        q["plan"] == sha(fs::read(root.join("plan.json"))?),
        "wrong queue"
    );
    let finished = m
        .packets
        .par_iter()
        .filter(|p| {
            matches!(
                q["jobs"][&p.digest]["phase"].as_str(),
                Some("review" | "verified")
            )
        })
        .map(|p| packet(root, p, &q["jobs"][&p.digest]))
        .collect::<Result<Vec<_>>>()?;
    let mut all = Counts::new();
    for c in &finished {
        for (k, n) in c {
            add(&mut all, k, *n)
        }
    }
    Ok(json!({"completed_packets":finished.len(),"diagnostic":all}))
}
#[test]
fn exact_reattribution_only_and_independent_edges() -> Result<()> {
    let src = json!([{"text":"const MIN: usize = 96;"},{"text":"const MAX: usize = 1024;"}]);
    let item = json!({"state":"observed","topic":"MIN","claim":"MIN: 96","evidence":[{"part":2,"quote":"const MIN: usize = 96;"}],"edges":[{"from":"MIN","relation":"type","to":"usize"},{"from":"MIN","relation":"type","to":"String"}]});
    let mut other = item.clone();
    other["evidence"][0] = json!({"part":3,"quote":"usize"});
    let mut c = Counts::new();
    let answer = json!({"items":[item,other],"skipped":[{"part":1,"reason":"invalid"}]});
    let data = inspect(src.as_array().unwrap(), &answer, &mut c)?;
    assert_eq!(c["claims_with_evidence"], 1);
    assert_eq!(c["invalid_skip"], 1);
    assert_eq!(c["claim: ambiguous quote"], 1);
    assert_eq!(c["uncited"], 1);
    assert_eq!(data["sources"][0]["claims"], json!([0]));
    assert_eq!(c["unique_quoted_bytes"], "const MIN: usize = 96;".len());
    assert_eq!(data["sources"][1]["quoted_bytes"], 0);
    assert_eq!(
        data["facts"][0]["candidate"]["edges"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(data["facts"][0]["candidate"]["evidence"][0]["part"], 1);
    assert_eq!(answer["items"][0]["evidence"][0]["part"], 2);
    assert!(contract::validate(src.as_array().unwrap(), &answer).is_err());
    Ok(())
}
