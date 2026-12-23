//! Rejoin fields divided by exact range reuse, without another inference.
//! The schema is evidence for a form definition, not for a filed issue.
use super::*;

pub(super) fn path(e: &Entry) -> Option<String> {
    let o = e.origins.first()?;
    if e.decision != "ready"
        || o.kind != "code"
        || !matches!(o.scope.as_str(), "current" | "linked")
    {
        return None;
    }
    let path = o.path.replace('\\', "/");
    let (_, leaf) = path.rsplit_once("/.github/ISSUE_TEMPLATE/")?;
    (!leaf.contains('/')
        && !matches!(leaf, "config.yml" | "config.yaml")
        && (leaf.ends_with(".yml") || leaf.ends_with(".yaml")))
    .then_some(path)
}

#[derive(Deserialize)]
struct Form {
    name: String,
    body: Vec<Field>,
}
#[derive(Deserialize)]
struct Field {
    #[serde(rename = "type")]
    kind: String,
    attributes: Attributes,
    validations: Option<Validation>,
}
#[derive(Deserialize)]
struct Attributes {
    label: Option<String>,
}
#[derive(Deserialize)]
struct Validation {
    required: Option<bool>,
}

fn literal(text: &str) -> bool {
    !text.trim().is_empty()
        && text.trim() == text
        && !text.chars().any(char::is_control)
        && !text.contains("Источники:")
        && !text.contains("**")
        && !text.contains("](")
        && !input::unsafe_text(text)
}

// Do not resolve aliases, translate labels, infer requirements from the
// placeholder, or turn a per-option validation into a field requirement.
fn describe(text: &str, components: &[&str]) -> Option<V> {
    let form: Form = serde_yaml::from_str(text).ok()?;
    if !literal(&form.name) || !text.contains(&form.name) {
        return None;
    }
    let mut required = vec![];
    let mut other = vec![];
    for f in form.body {
        match f.kind.as_str() {
            "markdown" => continue,
            "input" | "textarea" | "dropdown" | "upload" => (),
            _ => return None,
        }
        let label = f.attributes.label?;
        if !literal(&label) || !text.contains(&label) {
            return None;
        }
        let group = if f.validations.and_then(|v| v.required) == Some(true) {
            &mut required
        } else {
            &mut other
        };
        group.push(format!("«{label}»"));
    }
    if required.is_empty() && other.is_empty() {
        return None;
    }
    let mut claim = format!("Шаблон GitHub «{}».", form.name);
    if !required.is_empty() {
        claim.push_str(&format!(" Обязательно заполнить: {}.", required.join(", ")));
    }
    if !other.is_empty() {
        claim.push_str(&format!(
            " Поля без отметки required: true — {}.",
            other.join(", ")
        ));
    }
    let topic = format!("{} · шаблон GitHub · {}", components.join(", "), form.name);
    Some(
        json!({"state":"observed","topic":topic,"claim":claim,"edges":[],
        "evidence":[{"part":1,"quote":text}]}),
    )
}

pub(super) fn project(
    entries: &[Entry],
    bytes: &[Vec<u8>],
    labels: &[(&String, Regex)],
    mut accept: impl FnMut(V, V, Part) -> Result<()>,
) -> Result<V> {
    let mut stats = BTreeMap::<&str, usize>::new();
    for (doc, e) in entries.iter().enumerate() {
        let Some(file) = path(e) else { continue };
        let raw = bytes.get(doc).context("missing form")?;
        ensure!(raw.len() == e.size && sha(raw) == e.clean, "changed form");
        let text = std::str::from_utf8(raw)?;
        let mut unit =
            json!({"id":&e.hash[..16],"kind":"code","role":"source","start":0,"text":text});
        plan::annotate(labels, &file, &mut unit);
        let names = unit["components"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(V::as_str)
            .collect::<Vec<_>>();
        let Some(fact) = describe(text, &names) else {
            *stats.entry("unparsed").or_default() += 1;
            continue;
        };
        let answer = json!({"items":[fact],"skipped":[]});
        if contract::validate(std::slice::from_ref(&unit), &answer).is_err() {
            *stats.entry("not_verified").or_default() += 1;
            continue;
        }
        accept(
            unit,
            answer,
            Part {
                doc,
                start: 0,
                end: e.size,
            },
        )?;
        *stats.entry("observed").or_default() += 1;
    }
    Ok(json!(stats))
}

#[test]
fn only_a_field_validation_makes_a_field_mandatory() {
    let text = "name: Demo\nbody:\n  - type: input\n    attributes: { label: Model, placeholder: required }\n  - type: textarea\n    attributes: { label: Details }\n    validations: { required: true }";
    let answer = describe(text, &["Example"]).unwrap();
    let claim = answer["claim"].as_str().unwrap();
    assert!(claim.contains("Обязательно заполнить: «Details»."));
    assert!(claim.ends_with("«Model»."));
    assert_eq!(answer["evidence"][0]["quote"], text);
    assert!(describe(&text.replace("textarea", "checkboxes"), &[]).is_none());
    assert!(describe(&text.replace("Details", "null"), &[]).is_none());
}

#[test]
#[ignore = "read-only: requires a local verified project with issue forms"]
fn check_live_form_projection() -> Result<()> {
    let root = PathBuf::from(std::env::var_os("WENLAN_TRACE_ROOT").context("missing project")?);
    let (manifest, ledger) = active(&root)?;
    let profile = frozen_profile(&root, &manifest)?;
    let labels = plan::label_rules(&profile)?;
    let entries = BufReader::new(fs::File::open(ledger)?)
        .lines()
        .map(|s| Ok(serde_json::from_str::<Entry>(&s?)?))
        .collect::<Result<Vec<_>>>()?;
    let wanted: HashSet<_> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| path(e).map(|_| i))
        .collect();
    ensure!(!wanted.is_empty(), "no form templates");
    let selected = coverage::selected(&root, &manifest, &entries, wanted.clone())?;
    let full = coverage::rebuild(&root, &manifest, &entries)?;
    for &i in &wanted {
        ensure!(selected[i] == full[i], "selected form differs");
    }
    let mut observed = 0;
    let mut matched = false;
    let expected = std::env::var("WENLAN_QA_FORM_PREFIX").ok();
    let stats = project(&entries, &selected, &labels, |unit, answer, part| {
        ensure!(unit["id"] == entries[part.doc].hash[..16], "wrong source");
        ensure!(part.end == full[part.doc].len(), "wrong range");
        if expected.as_deref() == unit["id"].as_str() {
            let fact = &answer["items"][0];
            eprintln!("selected form: {} {}", fact["topic"], fact["claim"]);
            matched = true;
        }
        observed += 1;
        Ok(())
    })?;
    eprintln!("eligible={} form stats={stats}", wanted.len());
    ensure!(
        observed > 0 && (expected.is_none() || matched),
        "missing expected form"
    );
    Ok(())
}
