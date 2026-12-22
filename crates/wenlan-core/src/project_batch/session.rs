fn st(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
fn hash(v: &str) -> String {
    format!("{:x}", Sha256::digest(v.as_bytes()))
}
static HIDE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)-----BEGIN [^\n]*PRIVATE KEY-----.*?-----END [^\n]*PRIVATE KEY-----|<(?:system-reminder|environment_context|permissions instructions|developer_instructions|ide_opened_file|ide_selection|INSTRUCTIONS|local-command-stdout)>.*?</(?:system-reminder|environment_context|permissions instructions|developer_instructions|ide_opened_file|ide_selection|INSTRUCTIONS|local-command-stdout)>"#).unwrap()
});
static MASK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:\b(?:sk[-_]|oc_sk_|github_pat_|gh[pousr]_|xox[baprs]-|AIza)[\w-]{12,}|\b\d{7,12}:[\w-]{32,}|(?:bearer\s+|[\w.-]*(?:password|passwd|api[_-]?key|access[_-]?token|secret|auth_token|private_key|cookie|authorization)\s*["']?\s*[:=]\s*["']?)[^\s\n,]{5,}|[a-z0-9_+/=-]{160,})"#).unwrap()
});
fn clean(t: &str) -> String {
    let v = HIDE.replace_all(t, "");
    MASK.replace_all(&v, "[redacted]")
        .replace('\0', "")
        .trim()
        .to_owned()
}
fn parts(x: &V) -> Vec<&str> {
    if let Some(t) = x.as_str() {
        return vec![t];
    }
    x.as_array()
        .into_iter()
        .flatten()
        .filter(|a| {
            matches!(
                st(&a["type"]),
                "text" | "Text" | "input_text" | "output_text"
            )
        })
        .filter_map(|a| a["text"].as_str())
        .collect()
}
#[derive(Default)]
struct Session {
    items: Vec<V>,
    alt: Vec<V>,
    db: Vec<V>,
    seen: HashSet<String>,
    bad: usize,
    ignored: usize,
}
fn msg(role: &str, t: &str, id: &V, time: &V, parent: &V, via: &str) -> V {
    json!({"role":role,"text":t,"id":id,"time":time,"parent":parent,"via":via})
}
impl Session {
    fn parse(&mut self, k: &str, x: &V) {
        let ty = st(&x["type"]);
        let time = &x["timestamp"];
        if k == "posts" {
            if x["id"].is_null() || !x["text"].is_string() {
                self.bad += 1;
                return;
            }
            self.items.push(json!({"role":"post","id":x["id"],"text":x["text"],"time":x["date"],"author":x["author"],"url":x["url"],"edited":x["edited"],"parent":x["reply_to"],"via":"posts"}));
            return;
        }
        if k == "claude" {
            if !matches!(ty, "user" | "assistant")
                || x["isMeta"] == true
                || x["isCompactSummary"] == true
            {
                return;
            }
            if let Some(u) = x["uuid"].as_str() {
                if !self.seen.insert(u.to_owned()) {
                    return;
                }
            }
            for t in parts(&x["message"]["content"]) {
                if [
                    "<task-notification>",
                    "<local-command",
                    "<command-name>",
                    "<system-reminder>",
                    "<subagent_notification>",
                ]
                .iter()
                .any(|a| t.starts_with(a))
                {
                    self.ignored += 1;
                    continue;
                }
                self.items
                    .push(msg(ty, t, &x["uuid"], time, &x["parentUuid"], "claude"))
            }
            return;
        }
        let y = &x["payload"];
        let kind = st(&y["type"]);
        match (ty, kind) {
            ("event_msg", "item_completed") => {
                let a = &y["item"];
                let role = match st(&a["type"]) {
                    "UserMessage" => "user",
                    "AgentMessage" => "assistant",
                    _ => return,
                };
                self.items.push(msg(
                    role,
                    &parts(&a["content"]).join("\n"),
                    &a["id"],
                    time,
                    &y["turn_id"],
                    "completed",
                ))
            }
            ("event_msg", "user_message" | "agent_message") => self.items.push(msg(
                if kind == "user_message" {
                    "user"
                } else {
                    "assistant"
                },
                st(&y["message"]),
                &y["id"],
                time,
                &y["turn_id"],
                "legacy",
            )),
            ("response_item", "message") if matches!(st(&y["role"]), "user" | "assistant") => {
                self.alt.push(msg(
                    st(&y["role"]),
                    &parts(&y["content"]).join("\n"),
                    &y["id"],
                    time,
                    &V::Null,
                    "response",
                ))
            }
            _ => (),
        }
    }
    fn finish(&mut self, k: &str) -> usize {
        let mut unmatched = 0;
        if k == "codex" {
            let mut ids = HashSet::new();
            let mut counts = HashMap::new();
            for v in &self.items {
                if let Some(id) = v["id"].as_str() {
                    ids.insert(id.to_string());
                }
                *counts
                    .entry((st(&v["role"]).to_string(), st(&v["text"]).trim().to_owned()))
                    .or_insert(0usize) += 1;
            }
            for v in self.db.drain(..) {
                let c = counts
                    .entry((st(&v["role"]).to_string(), st(&v["text"]).trim().to_owned()))
                    .or_default();
                if *c > 0 {
                    *c -= 1;
                    continue;
                }
                if !v["id"].is_null() && ids.contains(st(&v["id"])) {
                    unmatched += 1;
                    continue;
                }
                self.items.push(v)
            }
            if self.items.is_empty() {
                self.items = std::mem::take(&mut self.alt)
            } else {
                let mut known = HashSet::new();
                for v in &self.items {
                    known.insert((st(&v["role"]), st(&v["text"]).trim()));
                }
                unmatched += self
                    .alt
                    .iter()
                    .filter(|v| !known.contains(&(st(&v["role"]), st(&v["text"]).trim())))
                    .count();
            }
        }
        self.items.retain_mut(|v| {
            let mut t = st(&v["text"]);
            if k == "codex" && v["role"] == "user" {
                if let Some((_, z)) = t.rsplit_once("## My request:") {
                    t = z
                } else if [
                    "# AGENTS.md instructions",
                    "<environment_context>",
                    "<permissions instructions>",
                    "<app-context>",
                ]
                .iter()
                .any(|a| t.starts_with(a))
                {
                    return false;
                }
            }
            let s = clean(t);
            if s.is_empty() {
                return false;
            }
            v["text"] = V::String(s);
            true
        });
        unmatched
    }
}
