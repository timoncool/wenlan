//! Trial results are useful project evidence; an arbitrary JSON object in
//! the same directory is not. Match the whole document, not an excerpt.
use super::*;
fn plain(t: &str) -> bool {
    !t.is_empty()
        && !t.chars().any(char::is_control)
        && !t.contains(":\\")
        && !t.contains(":/")
        && !t.contains('@')
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Comparison {
    ahead: u64,
    behind: u64,
    base: String,
    url: String,
    commits: Vec<Change>,
    files: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    sha: String,
    subject: String,
}
fn subject(t: &str) -> bool {
    if plain(t) {
        return true;
    }
    if t.contains('?') || t.contains("://") && !t.contains("https://github.com/") {
        return false;
    }
    // Evaluate the exact same PII transform used before wire splitting.
    // An unrecognized @-handle or URI still blocks the comparison.
    let mut masked = t.to_owned();
    super::super::plan::redact_transfer(&mut masked);
    plain(&masked.replace("https://github.com/", "github.com/"))
}
fn relative_name(s: &str) -> bool {
    let leaf = s.rsplit(['/', '\\']).next().unwrap_or_default();
    let safe_name = matches!(leaf, "credentials.rs" | ".env.example")
        && !SENSITIVE.is_match(s.strip_suffix(leaf).unwrap_or(s));
    let plain_file = if let Some(stem) = s
        .strip_suffix("@2x.png")
        .or_else(|| s.strip_suffix("@3x.png"))
    {
        plain(stem)
    } else {
        plain(s)
    };
    plain_file
        && !s.starts_with(['/', '\\'])
        && !s.split(['/', '\\']).any(|v| v == "..")
        && (safe_name || !SENSITIVE.is_match(s))
}
impl Comparison {
    fn valid(&self) -> bool {
        static URL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"^https://github\.com/[a-zA-Z0-9._-]+/[a-zA-Z0-9._-]+/compare/[a-zA-Z0-9._:/%-]+$",
            )
            .unwrap()
        });
        let hash = |s: &str| s.len() == 40 && s.bytes().all(|c| c.is_ascii_hexdigit());
        URL.is_match(&self.url)
            && !self.url[8..].contains("://")
            && hash(&self.base)
            && self.ahead.checked_add(self.behind).is_some()
            && self
                .commits
                .iter()
                .all(|c| hash(&c.sha) && subject(&c.subject))
            && self.files.iter().all(|p| relative_name(p))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Gpu {
    name: String,
    device_baseline_bytes: u64,
    device_peak_bytes: u64,
    device_increase_bytes: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Measurement {
    gpus: Vec<Gpu>,
    status: String,
    nvidia_driver: String,
    wall_seconds: f64,
    sample_interval_ms: u64,
    sample_count: u64,
    #[serde(rename = "sampling_error")]
    _no_error: (),
    #[serde(rename = "server_tree_peak_rss_bytes")]
    _rss: u64,
    #[serde(rename = "server_tree_peak_private_commit_bytes")]
    _commit: Option<u64>,
    #[serde(rename = "device_index")]
    _index: Option<u64>,
    engine: Option<String>,
    backend: Option<String>,
    family: Option<String>,
    scope: Option<String>,
    revision: Option<String>,
    compute: Option<String>,
}
impl Measurement {
    fn valid(&self) -> bool {
        (self.backend.is_some() || self.engine.is_some())
            && [
                &self.engine,
                &self.backend,
                &self.family,
                &self.scope,
                &self.revision,
                &self.compute,
            ]
            .into_iter()
            .flatten()
            .all(|s| plain(s))
            && plain(&self.nvidia_driver)
            && plain(&self.status)
            && self.wall_seconds.is_finite()
            && self.wall_seconds >= 0.0
            && self.sample_interval_ms > 0
            && self.sample_count > 0
            && !self.gpus.is_empty()
            && self.gpus.iter().all(|g| {
                plain(&g.name)
                    && g.device_peak_bytes >= g.device_baseline_bytes
                    && g.device_increase_bytes <= g.device_peak_bytes
            })
    }
}
pub(super) fn recognized(s: &str) -> bool {
    // Screening and transfer operate on the original JSON. Do not let
    // an escaped marker become visible only to a downstream JSON decoder.
    // Go HTML-safe JSON writes literal <, >, & as escapes even in commit
    // subjects. The other escapes require a decoded audit, not admission.
    if !s.trim_start().starts_with('{')
        || s.contains(r"\/")
        || s.match_indices(r"\u").any(|(i, _)| {
            !matches!(
                s.get(i + 2..i + 6),
                Some("003e" | "003c" | "0026" | "003E" | "003C")
            )
        })
    {
        return false;
    }
    if s.contains("\"commits\"") {
        serde_json::from_str::<Comparison>(s).is_ok_and(|c| c.valid())
    } else if s.contains("\"gpus\"") {
        serde_json::from_str::<Measurement>(s).is_ok_and(|g| g.valid())
    } else {
        false
    }
}
#[test]
fn holds_commands_and_unknown_payloads_even_beside_valid_evidence() {
    assert!(relative_name("assets/mark@2x.png"));
    assert!(relative_name("src/credentials.rs"));
    assert!(relative_name("packaging/.env.example"));
    assert!(!relative_name("../../.env.example"));
    assert!(!relative_name("credentials.json"));
    assert!(!subject("private://git/anything"));
    assert!(!subject("link @private"));
    assert!(subject("Merge https://github.com/team/project"));
    assert!(subject("Commit by account@example.test"));
    assert!(!recognized(
        r#"{"commits":[{"subject":"mail\u0040address"}]}"#
    ));
    let sha = "1234567890abcdef1234567890abcdef12345678";
    let mut v = json!({"url":"https://github.com/team/project/compare/main...team:dev","base":sha,
        "commits":[{"sha":sha,"subject":"improve buffer metrics"}],"ahead":1,"behind":0,"files":["src/lib.rs"]});
    assert!(recognized(&v.to_string()));
    v["commits"][0]["subject"] = json!("Build A -> B");
    assert!(recognized(&v.to_string().replace(">", r"\u003e")));
    assert!(!recognized(&v.to_string().replace(">", r"\u0040")));
    v["commits"][0]["stderr"] = json!("extra");
    assert!(!recognized(&v.to_string()));
    v["commits"][0].as_object_mut().unwrap().remove("stderr");
    v["files"] = json!([".env"]);
    assert!(!recognized(&v.to_string()));
    let mut m = json!({"backend":"cuda","nvidia_driver":"driver","status":"ok","sample_count":3,
        "sample_interval_ms":10,"wall_seconds":0.03,"sampling_error":null,"server_tree_peak_rss_bytes":100,
        "gpus":[{"name":"GPU","device_baseline_bytes":100,"device_peak_bytes":120,"device_increase_bytes":20}]});
    assert!(recognized(&m.to_string()));
    m["stdout"] = json!("terminal");
    assert!(!recognized(&m.to_string()));
}
