//! Diagnose non-admitted texts without logging the source, paths or secrets.
//! Uses the plan's frozen profile, never the latest settings by accident.
use super::*;
type Summary = BTreeMap<String, [usize; 2]>;

fn secret_type(t: &str) -> &'static str {
    let s = t.to_ascii_lowercase();
    if s.starts_with("hf_") {
        return if s == "hf_hub_download" {
            "hub-symbol"
        } else if s.contains('_') && s[3..].contains('_') {
            "hf-separated"
        } else {
            "hf"
        };
    }
    if s.starts_with("sk_") {
        return "sk-underscore";
    }
    if s.starts_with("data:") {
        return "media";
    }
    if s.starts_with("-----") {
        return "key-header";
    }
    if s.starts_with("http") {
        return "url";
    }
    if s.starts_with("bearer") {
        return "bearer";
    }
    if s.starts_with("eyjh") {
        return "jwt";
    }
    if s.starts_with("secret")
        || s.starts_with("cookie")
        || s.starts_with("authorization")
        || s.starts_with("password")
        || s.starts_with("passwd")
        || s.contains("token")
        || s.contains("key")
    {
        if s.contains("==") {
            return "comparison-or-padding";
        }
        if s.contains("::") {
            return "namespace";
        }
        if s.contains("env.") || s.contains("os.getenv") {
            return "environment-like";
        }
        if s.contains("self.") || s.contains("this.") {
            return "member-like";
        }
        return "assignment";
    }
    "other-credential"
}

fn classify(policy: &Policy, e: &Entry, s: &str) -> (String, BTreeSet<String>) {
    let roots = e.origins.iter().any(|o| {
        let p = o.path.replace('\\', "/");
        let target = o.target.replace('\\', "/");
        let key = format!("{}:{}:{}:{}", o.kind, o.scope, o.reason, p);
        !policy.other.is_match(&p)
            && (o.scope == "direct"
                || policy.roots.is_match(&p)
                || policy.allow.as_ref().is_some_and(|r| r.is_match(&key))
                || (!target.is_empty()
                    && policy.roots.is_match(&target)
                    && !policy.other.is_match(&target)))
    });
    let anchored = policy.anchors.is_match(s);
    let scope = match (roots, anchored) {
        (true, true) => "root+mention",
        (true, false) => "root",
        (false, true) => "mention",
        (false, false) => "unattributed",
    };
    let mut reasons = BTreeSet::new();
    if e.decision == "hold:foreign-context" {
        reasons.insert("shared-name-in-another-workflow".into());
    }
    if e.decision == "hold:secrets" {
        for m in SECRET.find_iter(s) {
            reasons.insert(secret_type(m.as_str()).to_owned());
        }
        if let Some(pattern) = crate::quality_gate::check_credentials(s) {
            reasons.insert(format!("gate:{pattern}"));
        }
    }
    if e.decision == "hold:mixed" {
        if policy.other.is_match(s) {
            reasons.insert("foreign-marker-in-text".into());
        }
        if e.origins
            .iter()
            .any(|o| policy.other.is_match(&o.path.replace('\\', "/")))
        {
            reasons.insert("foreign-marker-in-path".into());
        }
    }
    if e.decision == "hold:noise" {
        if s.contains('\u{fffd}') {
            reasons.insert("encoding".into());
        }
        if s.contains('\0') {
            reasons.insert("binary".into());
        }
    }
    (scope.to_owned(), reasons)
}

pub async fn audit_holds(root: &Path, id: Option<&str>) -> Result<V> {
    let started = std::time::Instant::now();
    let (m, path) = match id {
        Some(x) => projection(root, x)?,
        None => (load(root)?, root.join("ledger.jsonl")),
    };
    let mut p = frozen_profile(root, &m)?;
    p.edit_targets |= id.is_some() || m.stats["wire_version"] == 2;
    let policy = Policy::new(&p)?;
    let docs = collect(&p, root).await?;
    let index: HashMap<_, _> = docs.iter().map(|d| (d.digest.as_str(), d)).collect();
    let mut held = vec![];
    let mut expected = 0usize;
    for row in BufReader::new(fs::File::open(path)?).lines() {
        let e: Entry = serde_json::from_str(&row?)?;
        expected += 1;
        ensure!(
            index.contains_key(e.hash.as_str()),
            "a source document is no longer available; rebuild the local inventory"
        );
        if e.decision.starts_with("hold:") {
            held.push(e)
        }
    }
    ensure!(
        expected == index.len(),
        "inventory changed; audit the newer snapshot"
    );
    let data = held
        .par_iter()
        .map(|e| {
            let d = index[e.hash.as_str()];
            let (scope, reasons) = classify(&policy, e, &d.text);
            (&e.decision, e.bytes, scope, reasons)
        })
        .collect::<Vec<_>>();
    let mut scopes = Summary::new();
    let mut details = Summary::new();
    let add = |target: &mut Summary, name: String, n: usize| {
        let count = target.entry(name).or_default();
        count[0] += 1;
        count[1] += n;
    };
    for (name, n, scope, reasons) in data {
        add(&mut scopes, format!("{name}/{scope}"), n);
        for reason in reasons {
            add(&mut details, format!("{name}/{reason}"), n);
        }
    }
    let candidates = if p.structured_documents {
        let mut rows = held
            .par_iter()
            .filter(|e| matches!(e.decision.as_str(), "hold:mixed" | "hold:noise"))
            .flat_map_iter(|e| sections::review_candidates(index[e.hash.as_str()], &policy))
            .collect::<Vec<_>>();
        rows.sort_unstable();
        rows.dedup();
        rows
    } else {
        vec![]
    };
    Ok(
        json!({"ledger":m.ledger,"held":held.len(),"document_count_bytes":scopes,"reviewable_units":candidates,
        "overlapping_flags":details,"workers":rayon::current_num_threads(),"elapsed_ms":started.elapsed().as_millis()}),
    )
}
