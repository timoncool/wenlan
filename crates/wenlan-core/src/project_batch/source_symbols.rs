//! A source may contain names of public APIs, not their credentials. Do not
//! match arbitrary prefixes or decide from entropy. A second hit always wins.
use super::*;

pub(super) fn suspect(s: &str) -> bool {
    SECRET.find_iter(s).any(|m| {
        let a = m.as_str();
        let tail = &s[m.end()..];
        // Only complete, case-sensitive public names. A key value in an assignment
        // is matched with the assignment itself, never by this list.
        if matches!(
            a,
            "hf_hub_download"
                | "hf_hub_download_to_cache_dir"
                | "HF_HUB_OFFLINE"
                | "HF_HUB_CACHE"
                | "HF_HUB_DISABLE_TELEMETRY"
                | "HF_HUB_DISABLE_PROGRESS_BARS"
                | "HF_HUB_ENABLE_HF_TRANSFER"
                | "HF_HUB_DISABLE_SYMLINKS_WARNING"
                | "HF_HUB_DISABLE_XET"
                | "HF_HUB_DOWNLOAD_TIMEOUT"
                | "HF_HUB_ETAG_TIMEOUT"
                | "HF_HOME"
                | "hf_hub_is_available"
                | "hf_hub_download_url"
        ) {
            return !tail.is_empty()
                && !tail
                    .starts_with(|c: char| c.is_ascii_whitespace() || "()[],;':\"}=".contains(c));
        }
        if matches!(
            a,
            "sk_X509_INFO_num"
                | "sk_X509_INFO_value"
                | "sk_X509_INFO_pop_free"
                | "sk_X509_NAME_new_null"
                | "sk_X509_NAME_pop_free"
                | "sk_X509_NAME_push"
                | "sk_X509_OBJECT_num"
                | "sk_X509_OBJECT_value"
                | "sk_GENERAL_NAME_num"
                | "sk_GENERAL_NAME_value"
        ) && tail.starts_with('(')
        {
            return false;
        }
        // Avoid treating the two header names of a C++ ternary as a key:value pair.
        let pre = &s[..m.start()];
        // A member access with an empty fallback in a JS object, not a
        // credential. Do not accept lookalike string literals or prefixes.
        if a == "apiKey: pol.apiKey"
            && pre.lines().next_back().is_some_and(|s| s.trim().is_empty())
            && tail.lines().next().is_some_and(|s| s.trim() == "|| '',")
        {
            return false;
        }
        if pre.ends_with("? \"Proxy-")
            && tail.starts_with('"')
            && a.split_whitespace()
                .eq(["Authorization\"", ":", "\"Authorization"])
        {
            return false;
        }
        if pre.ends_with("const auto &")
            && a.split_whitespace().eq(["password", "=", "is_proxy"])
            && tail.trim_start().starts_with('?')
        {
            return false;
        }
        if pre.ends_with("const char *")
            && a.split_whitespace()
                .eq(["password", "=", "private_key_password.empty"])
            && tail.starts_with("()")
        {
            return false;
        }
        true
    })
}

// The second, generic prose gate sees an API key in the RHS of this
// conditional. Mask only the exact C++ expression in the gate's view, not
// the source; run the full gate again so another hit cannot hide behind it.
pub(super) fn credential_gate(s: &str, code: bool) -> bool {
    match crate::quality_gate::check_credentials(s).as_deref() {
        None => false,
        Some("api_key_assignment") if code => {
            static TEST: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(r"const char \*password\s*=\s*private_key_password\.empty\(\)\s*\?")
                    .unwrap()
            });
            let scanned = TEST.replace_all(s, "const char *password = (condition) ?");
            crate::quality_gate::check_credentials(&scanned).is_some()
        }
        _ => true,
    }
}
// An example in a redactor test may contain a credential twice: once
// as a quoted assignment, then as a bare string in the expected value.
// Do not assume it's fake. Only project complete quoted pairs and only
// when every occurrence is accounted for. Leave all other hits for both
// credential gates. Never rewrite the original file.
pub(super) fn mask_literal_pairs(s: &mut String) {
    static PAIR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)"(?:api[_-]?key|access[_-]?token|auth_token|password|secret)=([a-z0-9_./+~=-]{8,})""#).unwrap()
    });
    let mut spans = vec![];
    for cap in PAIR.captures_iter(s) {
        let value = cap.get(1).unwrap();
        let mut hits = s.match_indices(value.as_str());
        let Some((a, _)) = hits.next() else { continue };
        let Some((b, _)) = hits.next() else { continue };
        if a != value.start()
            || hits.next().is_some()
            || !s[..b].ends_with('"')
            || !s[b + value.len()..].starts_with('"')
        {
            continue;
        }
        spans.extend([(a, a + value.len()), (b, b + value.len())]);
    }
    spans.sort_unstable();
    if spans.windows(2).any(|w| w[0].1 > w[1].0) {
        return;
    }
    for (a, b) in spans.into_iter().rev() {
        s.replace_range(a..b, "[redacted]");
    }
}
#[test]
fn both_literal_and_echo_must_be_redacted() {
    let mut v =
        String::from(r#"input("auth_token=example_protected").contains("example_protected")"#);
    let mut more = format!("{v} // example_protected");
    mask_literal_pairs(&mut v);
    assert!(!v.contains("example_protected") && v.matches("[redacted]").count() == 2);
    mask_literal_pairs(&mut more);
    assert!(suspect(&more));
    let mut unpaired = String::from(r#"input("secret=example_protected").contains("other")"#);
    mask_literal_pairs(&mut unpaired);
    assert!(suspect(&unpaired));
}
pub(super) fn project_source(s: &mut String) {
    // Never substitute the CI secret; keep the target field and the reference
    // type. Only an exact reference is eligible, not a string value or script.
    static CI: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\$\{\{\s*secrets\.HF_[A-Z0-9_]+\s*\}\}").unwrap());
    if CI.is_match(s) {
        *s = CI
            .replace_all(s, regex::NoExpand("[CI secret reference: HF]"))
            .into_owned();
    }
    // Reuse the binary recogniser; never remove the URI flag for unverified
    // data or for an undecodable, truncated or textual payload.
    if s.contains(";base64,") {
        static MEDIA: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"data:((?:image|audio|video)/[\w+.-]+);base64,(\[embedded (?:PNG|JPEG|RIFF|binary), bytes=\d+, sha256=[a-f0-9]{64}\])").unwrap()
        });
        super::super::plan::compact_embedded_data(s);
        *s = MEDIA.replace_all(s, "attachment:$1 $2").into_owned();
    }
}

#[test]
fn public_names_are_not_values() {
    assert!(!suspect("  apiKey: pol.apiKey || '',\n"));
    assert!(suspect("  apiKey: 'pol.apiKey' || '',\n"));
    assert!(suspect(
        "  apiKey: pol.apiKey || '',\npassword=another_protected_value"
    ));
    let test = "const char *password =\n    private_key_password.empty() ? nullptr : ptr;";
    assert!(!credential_gate(test, true));
    assert!(credential_gate(test, false));
    assert!(credential_gate(
        &format!("{test}\npassword=another_protected_value"),
        true
    ));
    assert!(credential_gate(
        "const char *password = private_key_password.empty;",
        true
    ));
    assert!(!suspect(
        "from huggingface_hub import hf_hub_download\nhf_hub_download(repo_id)"
    ));
    assert!(!suspect("auto count = sk_GENERAL_NAME_num(names);"));
    assert!(suspect("hf_hub_download_more"));
    assert!(suspect("hf_hub_download.other"));
    assert!(suspect("hf_hub_download(repo)\napi_key='hf_hub_download'"));
    assert!(suspect("sk_GENERAL_NAME_value_suffix"));
    assert!(suspect("password = is_proxy"));
    assert!(suspect("password = private_key_password.empty"));
    assert!(suspect("Authorization: Authorization"));
    assert!(!suspect(
        "auto k = is_proxy ? \"Proxy-Authorization\" : \"Authorization\";"
    ));
    let mut t = String::from("HF_TOKEN: ${{ secrets.HF_EXAMPLE_SECRET_NAME }}\nnext: build");
    project_source(&mut t);
    assert_eq!(t, "HF_TOKEN: [CI secret reference: HF]\nnext: build");
}

#[test]
fn data_uri_requires_proven_binary() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let png = include_bytes!("../../../../app/icons/32x32.png");
    let mut text = format!("head 'data:image/png;base64,{}' tail", STANDARD.encode(png));
    assert!(suspect(&text));
    project_source(&mut text);
    assert!(text.contains(&sha(png)) && text.ends_with("' tail"));
    assert!(!suspect(&text));
    let mut other = format!(
        "data:image/png;base64,{}",
        STANDARD.encode(include_str!("exact.rs"))
    );
    project_source(&mut other);
    assert!(suspect(&other));
}
