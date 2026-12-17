use txcript::harness::{claude_code::ClaudeCode, codex::Codex};
use txcript::{Codec, TextCodec};
fn main() {
    let c = r#"{"timestamp":"2026-01-01T00:00:00Z","sessionId":"session","uuid":"u","type":"user","parentUuid":null,"message":{"role":"user","content":"USERMARKER"}}
{"timestamp":"2026-01-01T00:00:01Z","sessionId":"session","uuid":"a","type":"assistant","parentUuid":"u","message":{"role":"assistant","content":[{"type":"text","text":"REPLYMARKER"},{"type":"tool_use","id":"toolu_1","name":"Read","input":{"file_path":"demo.rs"}}]}}
{"timestamp":"2026-01-01T00:00:02Z","sessionId":"session","uuid":"t","type":"user","parentUuid":"a","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"TOOLMARKER"}]}}"#;
    let co = r#"{"timestamp":"2026-01-01T00:00:00Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"u","content":[{"type":"text","text":"USERMARKER"}]}}}
{"timestamp":"2026-01-01T00:00:01Z","type":"response_item","payload":{"type":"message","id":"a","role":"assistant","content":[{"type":"output_text","text":"REPLYMARKER"}]}}"#;
    let dual = String::from(co)
        + "\n"
        + r#"{"timestamp":"2026-01-01T00:00:02Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"USERMARKER"}]}}"#;
    for x in [
        format!(
            "{:?}",
            Codex::from_text(&dual).and_then(|v| Codex::to_common(&v))
        ),
        format!(
            "{:?}",
            ClaudeCode::from_text(c).and_then(|v| ClaudeCode::to_common(&v))
        ),
        format!(
            "{:?}",
            Codex::from_text(co).and_then(|v| Codex::to_common(&v))
        ),
    ] {
        println!(
            "status={} user={} assistant={} tool={}",
            &x[..2],
            x.contains("USERMARKER"),
            x.contains("REPLYMARKER"),
            x.contains("TOOLMARKER")
        );
        if x.starts_with("Err") {
            println!("{}", x)
        }
    }
}
