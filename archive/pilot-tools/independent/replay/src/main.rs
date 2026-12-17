use txcript::{Codec,TextCodec,common::{Role,Block,Message},harness::{codex::Codex,claude_code::ClaudeCode}};
fn count(name:&str,m:Vec<Message>){
let(mut u,mut a,mut t)=(0,0,0);
for msg in m {for part in msg.content {match part {
Block::Text{text} if text=="привет" && msg.role==Role::User=>u+=1,
Block::Text{text} if text=="ответ" && msg.role==Role::Assistant=>a+=1,
Block::ToolResult{..}=>t+=1,_=>{}
}}}
println!("{name}: user={u} assistant={a} tool_result={t}");
}
fn main(){
count("nested",Codex::to_common(&Codex::from_text(r#"{"timestamp":"2026-11-02T10:00:00Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"u","content":[{"type":"text","text":"привет","text_elements":[]}]}}}
{"timestamp":"2026-11-02T10:00:01Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"a","content":[{"type":"Text","text":"ответ"}]}}}"#).unwrap()).unwrap().body);
count("legacy",Codex::to_common(&Codex::from_text(r#"{"timestamp":"2026-11-02T10:00:00Z","type":"event_msg","payload":{"type":"user_message","message":"привет"}}
{"timestamp":"2026-11-02T10:00:01Z","type":"event_msg","payload":{"type":"agent_message","message":"ответ"}}"#).unwrap()).unwrap().body);
count("response",Codex::to_common(&Codex::from_text(r#"{"timestamp":"2026-11-02T10:00:00Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"привет"}]}}
{"timestamp":"2026-11-02T10:00:01Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"ответ"}]}}"#).unwrap()).unwrap().body);
count("both",Codex::to_common(&Codex::from_text(r#"{"timestamp":"2026-11-02T10:00:00Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"u","content":[{"type":"text","text":"привет","text_elements":[]}]}}}
{"timestamp":"2026-11-02T10:00:01Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"a","content":[{"type":"Text","text":"ответ"}]}}}
{"timestamp":"2026-11-02T10:00:02Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"привет"}]}}
{"timestamp":"2026-11-02T10:00:03Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"ответ"}]}}"#).unwrap()).unwrap().body);
let c=r#"{"timestamp":"2026-11-02T10:00:00Z","sessionId":"s","type":"user","uuid":"1","message":{"role":"user","content":"привет"}}
{"timestamp":"2026-11-02T10:00:01Z","sessionId":"s","type":"assistant","uuid":"2","parentUuid":"1","message":{"role":"assistant","content":[{"type":"text","text":"ответ"},{"type":"tool_use","id":"tool_1","name":"Read","input":{"file_path":"demo.rs"}}]}}
{"timestamp":"2026-11-02T10:00:02Z","sessionId":"s","type":"user","uuid":"3","parentUuid":"2","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tool_1","content":"привет"}]}}"#;
count("Claude",ClaudeCode::to_common(&ClaudeCode::from_text(c).unwrap()).unwrap().body);
}
