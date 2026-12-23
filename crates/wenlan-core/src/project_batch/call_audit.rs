//! Read-only diagnostic. An AST name match is not semantic resolution; a
//! missing match is not a disproof (macros, aliases and dispatch exist).
use super::*;
use syn::visit::{self, Visit};

#[derive(Default)]
struct Bodies {
    owner: Option<String>,
    calls: HashMap<String, HashSet<String>>,
    paths: HashMap<String, HashSet<String>>,
    ambiguous: HashSet<String>,
}

impl Bodies {
    fn body(&mut self, sig: &syn::Signature, block: &syn::Block) {
        let name = sig.ident.to_string();
        if self.calls.contains_key(&name) {
            // The same method name may belong to different impls. Do not
            // pool them into a positive result for one unqualified owner.
            self.ambiguous.insert(name.clone());
        }
        self.calls.entry(name.clone()).or_default();
        let old = self.owner.replace(name);
        self.visit_block(block);
        self.owner = old;
    }

    fn record(&mut self, name: &syn::Ident) {
        if let Some(owner) = &self.owner {
            self.calls.get_mut(owner).unwrap().insert(name.to_string());
        }
    }

    fn classify(&self, owner: &str, callee: &str) -> &'static str {
        if self.ambiguous.contains(owner) {
            return "ambiguous_owner";
        }
        let Some(calls) = self.calls.get(owner) else {
            return "no_exact_owner";
        };
        if self.paths.get(owner).is_some_and(|paths| paths.contains(callee)) {
            "qualified_match"
        } else if calls.contains(callee) {
            "syntactic_match"
        } else {
            "not_observed"
        }
    }
}

impl<'a> Visit<'a> for Bodies {
    fn visit_item_fn(&mut self, n: &'a syn::ItemFn) {
        self.body(&n.sig, &n.block);
    }
    fn visit_impl_item_fn(&mut self, n: &'a syn::ImplItemFn) {
        self.body(&n.sig, &n.block);
    }
    fn visit_expr_call(&mut self, n: &'a syn::ExprCall) {
        if let syn::Expr::Path(p) = &*n.func {
            if let Some(last) = p.path.segments.last() {
                self.record(&last.ident);
            }
            if p.qself.is_none() && p.path.segments.len() > 1 {
                if let Some(owner) = &self.owner {
                    let name = p.path.segments.iter().map(|s| s.ident.to_string())
                        .collect::<Vec<_>>().join("::");
                    let prefix = if p.path.leading_colon.is_some() { "::" } else { "" };
                    self.paths.entry(owner.clone()).or_default().insert(format!("{prefix}{name}"));
                }
            }
        }
        visit::visit_expr_call(self, n);
    }
    fn visit_expr_method_call(&mut self, n: &'a syn::ExprMethodCall) {
        self.record(&n.method);
        visit::visit_expr_method_call(self, n);
    }
}

#[test]
fn siblings_are_not_callers() {
    let mut b = Bodies::default();
    b.visit_file(
        &syn::parse_file(
            "impl R { fn ready(&self) {} }
        fn outer(){fn nested(){private_fn();} runtime.ready(&state) && assets::missing()}",
        )
        .unwrap(),
    );
    assert!(b.calls["ready"].is_empty());
    assert!(b.calls["nested"].contains("private_fn"));
    assert_eq!(b.classify("outer", "assets::missing"), "qualified_match");
    assert_eq!(b.classify("outer", "other::missing"), "not_observed");
    assert_eq!(b.classify("ready", "assets::missing"), "not_observed");
    assert_eq!(
        b.calls["outer"],
        HashSet::from(["ready".into(), "missing".into()])
    );
}

#[test]
fn same_method_in_different_impls_is_not_a_proven_owner() {
    let mut b = Bodies::default();
    b.visit_file(&syn::parse_file(
        "impl A { fn run(){ abc::parse::<u8>(); } } impl B { fn run(){} }"
    ).unwrap());
    assert_eq!(b.classify("run", "abc::parse"), "ambiguous_owner");
}

#[tokio::test]
#[ignore = "requires a real local project and its read-only index"]
async fn live_calls() -> Result<()> {
    let root = PathBuf::from(std::env::var("WENLAN_AUDIT_PROJECT")?);
    let (manifest, _) = active(&root)?;
    let db = libsql::Builder::new_local(std::env::var("WENLAN_AUDIT_DB")?)
        .flags(libsql::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .build()
        .await?;
    let con = db.connect()?;
    con.execute_batch("PRAGMA query_only=ON; BEGIN;").await?;
    let mut live = HashSet::new();
    let mut rows = con
        .query(
            "SELECT a.title,b.title FROM edges e
        JOIN entity_page_map x ON x.entity_id=e.src_id JOIN pages a ON a.id=x.page_id
        JOIN entity_page_map y ON y.entity_id=e.dst_id JOIN pages b ON b.id=y.page_id
        WHERE e.edge_type='relates' AND e.semantic_type='calls'
        AND e.valid_until IS NULL AND e.space=?1",
            [std::env::var("WENLAN_AUDIT_SPACE")?],
        )
        .await?;
    while let Some(r) = rows.next().await? {
        live.insert((r.get::<String>(0)?, r.get::<String>(1)?));
    }
    drop(rows);
    ensure!(!live.is_empty(), "no live call pairs in requested space");
    let mut sources = HashMap::<String, Vec<_>>::new();
    let mut rows = con
        .query(
            "SELECT p.content,o.frontmatter_json FROM okf_concepts o
        JOIN pages p ON p.id=o.page_id WHERE o.source_id=?1 AND p.status='active'
        AND p.space=?2 AND json_array_length(o.frontmatter_json,'$.wenlan_batch.edges')>0",
            [std::env::var("WENLAN_AUDIT_SOURCE")?, std::env::var("WENLAN_AUDIT_SPACE")?],
        )
        .await?;
    let cite = Regex::new(r" · ([0-9a-f]{16}):[0-9]+–[0-9]+ «")?;
    let mut counts = BTreeMap::new();
    while let Some(r) = rows.next().await? {
        let text: String = r.get(0)?;
        let data: V = serde_json::from_str(&r.get::<String>(1)?)?;
        let lines: HashMap<_, _> = text
            .lines()
            .filter_map(|l| l.strip_prefix("- "))
            .map(|l| (sha(l), l))
            .collect();
        for e in serde_json::from_value::<Vec<graph::Edge>>(data["wenlan_batch"]["edges"].clone())?
        {
            if e.predicate != "calls" {
                continue;
            }
            let line = lines.get(&e.line_hash).context("missing citation")?;
            let mut ids = cite
                .captures_iter(line)
                .map(|m| m[1].to_owned())
                .collect::<HashSet<_>>();
            let pair = (e.subject, e.object);
            let scope = if live.contains(&pair) {
                "live_pair"
            } else {
                "other_pair"
            };
            if ids.len() != 1 {
                *counts.entry((scope, "ambiguous_source")).or_insert(0usize) += 1;
            } else {
                sources
                    .entry(ids.drain().next().unwrap())
                    .or_default()
                    .push((scope, pair));
            }
        }
    }
    drop(rows);
    con.execute_batch("ROLLBACK;").await?;
    let docs = manifest
        .packets
        .par_iter()
        .map(|p| -> Result<Vec<_>> {
            let bytes = fs::read(packet_path(&root, &p.digest))?;
            ensure!(sha(&bytes) == p.digest, "packet changed");
            let mut parts = Vec::new();
            for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
                let req: V = serde_json::from_slice(line)?;
                for item in
                    serde_json::from_str::<Vec<V>>(req["body"]["input"].as_str().context("body")?)?
                {
                    let id = item["id"].as_str().context("id")?;
                    if sources.contains_key(id)
                        && item["file"].as_str().is_some_and(|f| f.ends_with(".rs"))
                    {
                        parts.push((
                            id.to_owned(),
                            item["start"].as_u64().context("start")?,
                            item["text"].as_str().context("text")?.to_owned(),
                        ));
                    }
                }
            }
            Ok(parts)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut code = HashMap::<String, BTreeMap<u64, String>>::new();
    for (id, start, s) in docs.into_iter().flatten() {
        ensure!(
            code.entry(id).or_default().insert(start, s).is_none(),
            "ambiguous offset"
        );
    }
    let parsed: HashMap<_, _> = code
        .into_par_iter()
        .map(|(id, parts)| {
            let mut text = String::new();
            for (start, s) in parts {
                if start != text.len() as u64 {
                    return (id, None);
                }
                text.push_str(&s);
            }
            let bodies = syn::parse_file(&text).ok().map(|f| {
                let mut b = Bodies::default();
                b.visit_file(&f);
                b
            });
            (id, bodies)
        })
        .collect();
    for (id, pairs) in sources {
        for (scope, (a, b)) in pairs {
            let category = match parsed.get(&id) {
                None => "outside_rust",
                Some(None) => "fragment_or_parse_error",
                Some(Some(f)) => f.classify(&a, &b),
            };
            *counts.entry((scope, category)).or_default() += 1;
        }
    }
    ensure!(
        !live.is_empty() && !counts.is_empty(),
        "no comparable graph"
    );
    eprintln!("live pairs={} citation counts={counts:?}", live.len());
    Ok(())
}
