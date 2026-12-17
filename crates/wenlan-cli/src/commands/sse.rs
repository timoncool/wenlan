use anyhow::{ensure, Result};
use serde_json::{json, Value};
// No generation length cap. A stalled non-thinking stream is retried separately.
fn cycle(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 512 {
        return None;
    }
    for period in 1..=(bytes.len() / 8).min(1024) {
        let n = (8 * period).max(512);
        let tail = &bytes[bytes.len() - n..];
        if tail[period..] == tail[..n - period] {
            return Some(period);
        }
    }
    None
}
// A loop with a changing counter or punctuation may have no exact byte period.
// Require two consecutive windows dominated by the same long phrases.
fn recycled(bytes: &[u8]) -> bool {
    const BLOCK: usize = 4096;
    const WIDTH: usize = 48;
    if bytes.len() < BLOCK * 3 {
        return false;
    }
    let window = &bytes[bytes.len() - 3 * BLOCK..];
    let first = window[..BLOCK]
        .windows(WIDTH)
        .collect::<std::collections::HashSet<_>>();
    window[BLOCK..].chunks_exact(BLOCK).all(|part| {
        let mut count = 0;
        let mut reused = 0;
        for phrase in part.windows(WIDTH).step_by(17) {
            count += 1;
            if first.contains(phrase) {
                reused += 1
            }
        }
        reused * 100 >= count * 90
    })
}
// In a digest, long runs of JSON separators/whitespace or changing counters
// are not technical prose. Check diversity, not an overall response length.
fn degenerate_tail(body: &str) -> bool {
    let bytes = body.as_bytes();
    if bytes.len() < 2048 {
        return false;
    }
    let window = &bytes[bytes.len() - 2048..];
    let mut histogram = [0usize; 256];
    let mut syntax = 0;
    for &c in window {
        histogram[c as usize] += 1;
        if c.is_ascii_whitespace() || c.is_ascii_digit() || b"[]{}:,.\"\\-".contains(&c) {
            syntax += 1
        }
    }
    if syntax >= 2000 || histogram.iter().max().copied().unwrap_or(0) >= 1945 {
        return true;
    }
    // Catch a drifting, low-diversity loop even if separators, counters and
    // ordering vary. Check both halves so a repeated example in prose is safe.
    if bytes.len() < 8192 {
        return false;
    }
    bytes[bytes.len() - 8192..].chunks_exact(4096).all(|block| {
        let distinct = block
            .windows(4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
            .collect::<std::collections::HashSet<_>>();
        distinct.len() < 512
    })
}
#[derive(Default)]
pub(super) struct Stream {
    pending: Vec<u8>,
    body: String,
    checked: usize,
    finish: Value,
    usage: Value,
    done: bool,
    period: Option<usize>,
    recycled_checked: usize,
    tokens: usize,
    refs: Option<ReferenceGuard>,
}
// Only for the digest schema: every unquoted number must be an input ordinal.
// Detect impossible prefixes while streaming, never cap prose or valid answers.
struct ReferenceGuard {
    max: usize,
    quoted: bool,
    escape: bool,
    n: usize,
}
impl ReferenceGuard {
    fn accept(&mut self, delta: &str) -> bool {
        for c in delta.bytes() {
            if self.escape {
                self.escape = false;
                continue;
            }
            if self.quoted && c == b'\\' {
                self.escape = true;
                continue;
            }
            if c == b'"' {
                self.quoted = !self.quoted;
                self.n = 0;
                continue;
            }
            if self.quoted {
                continue;
            }
            if c.is_ascii_digit() {
                self.n = self
                    .n
                    .saturating_mul(10)
                    .saturating_add((c - b'0') as usize);
                if self.n > self.max {
                    return false;
                }
            } else {
                self.n = 0
            }
        }
        true
    }
}
impl Stream {
    // Seppia suppresses empty deltas. A stuck grammar can consume the entire KV
    // cache without sending a single new byte of JSON. Count only idle time
    // after visible output begins. Small, serialized non-thinking digest calls
    // additionally detect an empty initial stream after response headers.
    pub(super) async fn read(&mut self, response: &mut reqwest::Response) -> Result<()> {
        use tokio::time::{timeout_at, Duration, Instant};
        let mut deadline = self
            .refs
            .as_ref()
            .map(|_| Instant::now() + Duration::from_secs(15));
        loop {
            let next = match deadline {
                None => response.chunk().await?,
                Some(at) => match timeout_at(at, response.chunk()).await {
                    Ok(chunk) => chunk?,
                    Err(_) => {
                        self.done = true;
                        self.finish = json!("stalled_stream");
                        self.body.clear();
                        break;
                    }
                },
            };
            let Some(chunk) = next else { break };
            let prev = self.body.len();
            if !self.push(&chunk)? {
                break;
            }
            if self.body.len() > prev {
                deadline = Some(Instant::now() + Duration::from_secs(8));
            }
        }
        Ok(())
    }
    #[allow(dead_code)]
    pub(super) fn digest(max: usize) -> Self {
        Self {
            refs: Some(ReferenceGuard {
                max,
                quoted: false,
                escape: false,
                n: 0,
            }),
            ..Self::default()
        }
    }
    pub(super) fn push(&mut self, chunk: &[u8]) -> Result<bool> {
        self.pending.extend_from_slice(chunk);
        let mut start = 0;
        for (i, c) in self.pending.iter().enumerate() {
            if *c != b'\n' {
                continue;
            }
            let line = std::str::from_utf8(&self.pending[start..i])?.trim();
            start = i + 1;
            let Some(payload) = line.strip_prefix("data:") else {
                continue;
            };
            let payload = payload.trim();
            if payload == "[DONE]" {
                self.done = true;
                break;
            }
            let event: Value = serde_json::from_str(payload)?;
            if let Some(n) = event["x_completion_tokens"].as_u64() {
                self.tokens = n as usize;
            }
            ensure!(event["error"].is_null(), "Seppia stream error");
            if !event["usage"].is_null() {
                self.usage = event["usage"].clone()
            }
            let choice = &event["choices"][0];
            if !choice["finish_reason"].is_null() {
                self.finish = choice["finish_reason"].clone();
            }
            if let Some(s) = choice["delta"]["content"].as_str() {
                if self.refs.as_mut().is_some_and(|r| !r.accept(s)) {
                    self.body.clear();
                    self.done = true;
                    self.finish = json!("invalid_reference");
                    return Ok(false);
                }
                self.body.push_str(s);
                if self.body.len() >= self.checked + 64 {
                    self.checked = self.body.len();
                    if self.refs.is_some()
                        && self.body.len() >= self.recycled_checked + 1024
                        && degenerate_tail(&self.body)
                    {
                        self.done = true;
                        self.body.clear();
                        self.finish = json!("degenerate_tail");
                        return Ok(false);
                    }
                    if let Some(p) = cycle(self.body.as_bytes()) {
                        self.period = Some(p);
                        self.body.clear();
                        self.finish = json!("repeat_cycle");
                        return Ok(false);
                    }
                    if self.body.len() >= self.recycled_checked + 1024 {
                        self.recycled_checked = self.body.len();
                        if recycled(self.body.as_bytes()) {
                            self.period = Some(0);
                            self.body.clear();
                            self.finish = json!("repeat_phrases");
                            return Ok(false);
                        }
                    }
                }
            }
        }
        self.pending.drain(..start);
        Ok(!self.done)
    }
    pub(super) fn result(self) -> Value {
        let finish = if self.done || self.period.is_some() {
            self.finish
        } else {
            json!("incomplete")
        };
        json!({"usage":self.usage,"period":self.period,"stream_tokens":self.tokens,"content_bytes":self.checked,"choices":[{"finish_reason":finish,"message":{"content":self.body}}]})
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loops_and_real_prose() {
        let counters = (0..1200).map(|i| format!("{i}, ")).collect::<String>();
        assert!(degenerate_tail(&counters));
        assert!(degenerate_tail(&"  \n\t  \t\n".repeat(400)));
        let mut drift = String::new();
        for i in 0..1000 {
            drift.push_str(&format!("array[{}]:{}; ", i % 19, (i * 17) % 43))
        }
        assert!(degenerate_tail(&drift));
        assert!(!degenerate_tail(
            &"Видеокарта RTX 4090: 24 ГБ, 32 пакета.".repeat(120)
        ));
    }
    #[test]
    fn guard_rejects_only_unquoted_out_of_range_ordinals() {
        let mut g = ReferenceGuard {
            max: 123,
            quoted: false,
            escape: false,
            n: 0,
        };
        assert!(g.accept(r#"{"title":"RTX 4090","items":[[[1,12"#));
        assert!(g.accept(r#"3],"версия \"5000\" вышла 2026"],[[12"#));
        assert!(!g.accept("4"));
    }
    #[test]
    fn incremental() {
        let data=": ping\r\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"пример\"}}]}\r\n\ndata: {\"choices\":[{\"finish_reason\":\"stop\"}]}\n\ndata: {\"usage\":{\"completion_tokens\":3},\"choices\":[]}\n\ndata: [DONE]\n\n";
        for n in 1..data.len() {
            let mut s = Stream::default();
            for c in data.as_bytes().chunks(n) {
                if !s.push(c).unwrap() {
                    break;
                }
            }
            let x = s.result();
            assert_eq!(x["choices"][0]["message"]["content"], "пример");
            assert_eq!(x["choices"][0]["finish_reason"], "stop");
            assert_eq!(x["usage"]["completion_tokens"], 3);
        }
    }
    #[test]
    fn runaway() {
        let mut s = Stream::default();
        let line = format!(
            "data: {}\n\n",
            json!({"choices":[{"delta":{"content":"123,456,"}}]})
        );
        for _ in 0..100 {
            if !s.push(line.as_bytes()).unwrap() {
                break;
            }
        }
        let x = s.result();
        assert_eq!(x["period"], 8);
        assert_eq!(x["choices"][0]["message"]["content"], "");
        let long = (0..50000)
            .map(|i| format!("факт {i}, "))
            .collect::<String>();
        assert_eq!(cycle(long.as_bytes()), None);
        assert!(!recycled(long.as_bytes()));
        let variant = (0..200)
            .map(|n| format!("{} {n}. ", "повторяющийся абзац ".repeat(24)))
            .collect::<String>();
        assert!(recycled(variant.as_bytes()));
        assert_eq!(
            Stream::default().result()["choices"][0]["finish_reason"],
            "incomplete"
        );
    }
}
