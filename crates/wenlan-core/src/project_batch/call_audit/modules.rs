//! Syntax-only evidence inside a frozen ledger. Never infer a definition
//! from a matching leaf name or from a different checkout.
use super::*;

#[derive(Default)]
struct Module {
    prefix_only: bool,
    files: Vec<String>,
    defs: HashMap<String, usize>,
}

#[derive(Default)]
pub(super) struct Modules {
    files: HashMap<String, Module>,
    roots: HashMap<String, Vec<String>>,
    targets: HashMap<(String, Vec<String>), Vec<String>>,
    reachable: HashMap<String, Vec<(String, Vec<String>)>>,
}

fn path(o: &Origin) -> Option<String> {
    (o.kind == "code"
        && matches!(o.scope.as_str(), "current" | "direct")
        && o.target.is_empty()
        && o.path.ends_with(".rs"))
    .then(|| o.path.replace('\\', "/"))
}

fn unconditional(attrs: &[syn::Attribute]) -> bool {
    !attrs.iter().any(|a| {
        ["cfg", "cfg_attr", "path"]
            .iter()
            .any(|s| a.path().is_ident(s))
    })
}

pub(super) fn local_origin(o: &Origin) -> bool {
    o.kind == "code"
        && (matches!(o.scope.as_str(), "direct" | "current")
            || (o.scope == "review" && o.reason == "current:sensitive"))
        && o.target.is_empty()
        && o.path.ends_with(".rs")
}

// When local redaction makes the remainder unparsable, parse the uninterrupted
// leading declarations only. Never scan strings/comments or infer a function
// from a broken file. Such routes get a distinct, weaker diagnostic label.
fn leading_modules(text: &str) -> Module {
    let mut prefix = String::new();
    let mut info = Module {
        prefix_only: true,
        ..Default::default()
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        prefix.push_str(line);
        prefix.push('\n');
        if trimmed.starts_with("#[") && trimmed.ends_with(']') {
            continue;
        }
        let Ok(decl) = syn::parse_str::<syn::ItemMod>(&prefix) else {
            break;
        };
        if decl.content.is_none() && unconditional(&decl.attrs) {
            info.files.push(decl.ident.to_string());
        }
        prefix.clear();
    }
    info
}

#[test]
fn prefix_does_not_read_module_names_from_strings_or_disabled_code() {
    let info=leading_modules("#[macro_use]\npub mod log;\n#[cfg(test)]\nmod check;\nmod engine;\nconst A:&str=r#\"\nmod forged;\n\"#;\nfn invalid(");
    assert_eq!(info.files, ["log", "engine"]);
    assert!(info.defs.is_empty() && info.prefix_only);
}

impl Modules {
    pub(super) fn prefix_route(&self, origin: &Origin, dest: &str) -> bool {
        let Some(src) = path(origin) else { return true };
        for file in [src.as_str(), dest] {
            let Some([(root, parts)]) = self.reachable.get(file).map(Vec::as_slice) else {
                return true;
            };
            for n in 0..=parts.len() {
                let Some([ancestor]) = self
                    .targets
                    .get(&(root.clone(), parts[..n].to_vec()))
                    .map(Vec::as_slice)
                else {
                    return true;
                };
                if self.files[ancestor].prefix_only {
                    return true;
                }
            }
        }
        false
    }
    pub(super) fn stats(&self) -> (usize, usize, usize, usize) {
        (
            self.files.len(),
            self.reachable.len(),
            self.files.values().filter(|m| m.prefix_only).count(),
            self.files
                .values()
                .filter(|m| m.prefix_only)
                .map(|m| m.files.len())
                .sum(),
        )
    }
    pub(super) fn load(entries: &[Entry], docs: &[Vec<u8>]) -> Self {
        Self::with_local(entries, docs, &HashMap::new(), &HashMap::new())
    }

    // Local-only declarations can establish module topology, but never enter
    // the provider projection, claims, or production graph. The only accepted
    // extra inputs are hash-bound to the current held source or local snapshot.
    pub(super) fn with_local(
        entries: &[Entry],
        docs: &[Vec<u8>],
        held: &HashMap<String, String>,
        originals: &HashMap<String, Vec<u8>>,
    ) -> Self {
        let mut m = Self::default();
        let files: Vec<_> = entries
            .par_iter()
            .zip(docs)
            .flat_map_iter(|(e, text)| {
                e.origins.iter().filter_map(move |o| {
                    if e.decision == "ready" {
                        return Some((path(o)?, text.as_slice()));
                    }
                    if !local_origin(o) {
                        return None;
                    }
                    Some((
                        o.path.replace('\\', "/"),
                        originals
                            .get(&o.path)
                            .map(Vec::as_slice)
                            .or_else(|| held.get(&e.hash).map(String::as_bytes))?,
                    ))
                })
            })
            .map(|(file, text)| {
                let Some(parsed) = std::str::from_utf8(text)
                    .ok()
                    .and_then(|t| syn::parse_file(t).ok())
                else {
                    return (
                        file,
                        leading_modules(std::str::from_utf8(text).unwrap_or_default()),
                    );
                };
                let mut info = Module::default();
                for item in parsed.items {
                    match item {
                        syn::Item::Mod(n) if n.content.is_none() && unconditional(&n.attrs) => {
                            info.files.push(n.ident.to_string())
                        }
                        syn::Item::Fn(n) => {
                            let count = info.defs.entry(n.sig.ident.to_string()).or_default();
                            if unconditional(&n.attrs) {
                                *count += 1;
                            } else {
                                *count += 2;
                            }
                        }
                        _ => {}
                    }
                }
                (file, info)
            })
            .collect();
        for (file, info) in files {
            let Some((prefix, rel)) = file.rsplit_once("/src/") else {
                continue;
            };
            if matches!(rel, "lib.rs" | "main.rs") {
                m.roots.entry(prefix.into()).or_default().push(file.clone());
            }
            m.files
                .entry(file)
                .and_modify(|old| *old = Module::default())
                .or_insert(info);
        }
        for (root, files) in &m.roots {
            for file in files {
                let mut todo = vec![(file.clone(), Vec::<String>::new())];
                while let Some((current, parts)) = todo.pop() {
                    let Some(info) = m.files.get(&current) else {
                        continue;
                    };
                    m.targets
                        .entry((file.clone(), parts.clone()))
                        .or_default()
                        .push(current.clone());
                    m.reachable
                        .entry(current)
                        .or_default()
                        .push((file.clone(), parts.clone()));
                    for name in &info.files {
                        let mut next = parts.clone();
                        next.push(name.clone());
                        let base = format!("{root}/src/{}", next.join("/"));
                        let flat = format!("{base}.rs");
                        let nested = format!("{base}/mod.rs");
                        match (m.files.contains_key(&flat), m.files.contains_key(&nested)) {
                            (true, false) => todo.push((flat, next)),
                            (false, true) => todo.push((nested, next)),
                            _ => {}
                        }
                    }
                }
            }
        }
        m
    }

    pub(super) fn destination(&self, origin: &Origin, callee: &str) -> Result<&str, &'static str> {
        let src = path(origin).ok_or("non_current")?;
        let Some([(root, parts)]) = self.reachable.get(&src).map(Vec::as_slice) else {
            return Err("ambiguous_or_missing_owner_module");
        };
        let mut seg = callee.split("::").peekable();
        let mut target = match seg.peek().copied() {
            Some("crate") => {
                seg.next();
                Vec::new()
            }
            Some("self") => {
                seg.next();
                parts.clone()
            }
            Some("super") => parts.clone(),
            _ => return Err("alias_or_external"),
        };
        while seg.peek() == Some(&"super") {
            seg.next();
            target.pop().ok_or("outside_root")?;
        }
        let mut tail = seg.collect::<Vec<_>>();
        let leaf = tail.pop().ok_or("no_function")?;
        target.extend(tail.into_iter().map(str::to_string));
        let Some([file]) = self.targets.get(&(root.clone(), target)).map(Vec::as_slice) else {
            return Err("missing_module");
        };
        if self.reachable[file].len() != 1 || self.files[file].defs.get(leaf) != Some(&1) {
            return Err("ambiguous_or_missing_definition");
        }
        Ok(file)
    }
}

#[test]
fn scoped_paths_require_declarations_and_never_jump_checkouts() {
    let mut entries = Vec::new();
    let mut docs = Vec::new();
    for (file, text) in [
        ("old/src/main.rs", "mod a; mod b; mod c;"),
        ("old/src/a.rs", "fn run(){super::b::go()}"),
        ("old/src/b/mod.rs", "fn go(){} #[cfg(test)] fn hidden(){}"),
        ("new/src/main.rs", "mod c;"),
        ("new/src/c.rs", "fn go(){}"),
        ("old/src/d.rs", "fn go(){}"),
    ] {
        let origin = Origin {
            kind: "code".into(),
            path: file.into(),
            scope: "current".into(),
            pos: String::new(),
            stamp: String::new(),
            actor: String::new(),
            reason: String::new(),
            target: String::new(),
        };
        entries.push(Entry {
            hash: sha(text),
            bytes: text.len(),
            clean: sha(text),
            origins: vec![origin],
            decision: "ready".into(),
            diagnostic_ranges: None,
            size: text.len(),
            recipe: vec![],
        });
        docs.push(text.as_bytes().to_vec());
    }
    let m = Modules::load(&entries, &docs);
    let src = &entries[1].origins[0];
    for name in ["crate::b::go", "super::b::go"] {
        assert_eq!(m.destination(src, name), Ok("old/src/b/mod.rs"));
    }
    for name in [
        "crate::c::go",
        "crate::d::go",
        "crate::b::hidden",
        "b::go",
        "super::super::b::go",
    ] {
        assert!(m.destination(src, name).is_err());
    }
}
