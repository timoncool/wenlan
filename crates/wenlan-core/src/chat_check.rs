// SPDX-License-Identifier: Apache-2.0
//! The in-chat check (UX-CHAT-1/2/6).
//!
//! Two passes, both daemon-side so every AI tool gets the same answer:
//!
//! - [`check_against_decisions`] (Stop hook, MCP `check_reply`): does the AI's latest
//!   reply go against something decided earlier? Each hit becomes a reminder
//!   with the decided statement, its date and an openable source, logged as a
//!   `chat.reminder` history entry. At most [`CHAT_REMINDER_DAILY_CAP`] per
//!   local day, counted from that log.
//! - [`decision_context`] (UserPromptSubmit hook): the past decisions a prompt
//!   touches, handed to the AI before it answers.
//! - [`fact_context`] (the same UserPromptSubmit call, UX-MEM-8): the
//!   remembered facts of the project's Space that bear on the prompt, found
//!   with recall's own ranking. Unlike decisions these are not behind the
//!   in-chat check's switch.
//!
//! The comparison is the decision comparison the background resolution
//! already uses (`contradiction::fields_may_contradict` on decision fields),
//! reached through `contradiction::statement_contradicts_decision`. It is
//! deterministic and needs no model, so it fits the one-second budget.

use crate::contradiction::{decision_terms, statement_contradicts_decision, DecisionConflict};
use crate::db::MemoryDB;
use crate::error::WenlanError;
use crate::read_scope::ReadScope;
use chrono::{DateTime, Local, TimeZone, Utc};
use std::collections::HashSet;
use wenlan_types::chat_check::{
    memory_link, page_link, ChatCheckResponse, ChatCheckSkipped, ChatReminder, DecisionSource,
    PastDecision, RememberedFact, SourcePageRef, CHAT_REMINDER_DAILY_CAP, CHAT_REMINDER_OP,
};
use wenlan_types::{MemoryItem, SearchResult};

/// The work of one check must finish within this, or the route answers
/// empty (`skipped: timeout`). It is under one second so the answer, framing
/// included, reaches a hook that waits one second.
pub const CHECK_BUDGET: std::time::Duration = std::time::Duration::from_millis(800);
/// Decision memories read per check (newest first).
const DECISION_SCAN_LIMIT: usize = 300;
/// Characters of a reply that are read.
const REPLY_CHAR_LIMIT: usize = 20_000;
/// Decisions handed to the AI for one prompt.
const CONTEXT_LIMIT: usize = 3;
const DECIDED_CHAR_LIMIT: usize = 240;

/// Unix seconds of the start of the local day holding `now`.
pub fn local_day_start(now: DateTime<Local>) -> i64 {
    let midnight = now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .expect("midnight exists");
    Local
        .from_local_datetime(&midnight)
        .earliest()
        .map(|t| t.timestamp())
        .unwrap_or_else(|| now.timestamp() - 86_400)
}

/// Sentences of a reply, outside fenced code, with list markers stripped.
pub fn split_sentences(text: &str) -> Vec<String> {
    let text: String = text.chars().take(REPLY_CHAR_LIMIT).collect();
    let mut out = Vec::new();
    let mut in_fence = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let line = trimmed
            .trim_start_matches(['-', '*', '+', '>', '#'])
            .trim_start();
        let mut current = String::new();
        for c in line.chars() {
            current.push(c);
            if matches!(c, '.' | '!' | '?' | '。' | '！' | '？' | ';' | '；') {
                push_sentence(&mut out, &mut current);
            }
        }
        push_sentence(&mut out, &mut current);
    }
    out
}

fn push_sentence(out: &mut Vec<String>, current: &mut String) {
    let sentence = current.trim();
    let letters = sentence.chars().filter(|c| c.is_alphanumeric()).count();
    if letters >= 3 || (letters >= 2 && has_cjk(sentence)) {
        out.push(sentence.to_string());
    }
    current.clear();
}

fn has_cjk(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF))
}

fn cut(text: &str, limit: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut out: String = text.chars().take(limit.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The local date a decision was made: its structured `date` when that is a
/// `YYYY-MM-DD` date, else the day the memory was last written.
fn decided_on(memory: &MemoryItem) -> String {
    let explicit = memory
        .structured_fields
        .as_deref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .and_then(|fields| {
            fields
                .get("date")
                .and_then(|d| d.as_str())
                .map(str::to_string)
        })
        .and_then(|date| {
            let head: String = date.chars().take(10).collect();
            chrono::NaiveDate::parse_from_str(&head, "%Y-%m-%d")
                .ok()
                .map(|d| d.format("%Y-%m-%d").to_string())
        });
    explicit.unwrap_or_else(|| {
        Local
            .timestamp_opt(memory.last_modified, 0)
            .single()
            .map(|t| t.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| "unknown".to_string())
    })
}

fn decided_text(memory: &MemoryItem) -> String {
    let text = if memory.content.trim().is_empty() {
        memory.title.as_str()
    } else {
        memory.content.as_str()
    };
    cut(
        &text.split_whitespace().collect::<Vec<_>>().join(" "),
        DECIDED_CHAR_LIMIT,
    )
}

/// The openable source: the newest page in scope that cites the memory, else
/// the memory itself.
async fn decision_source(
    db: &MemoryDB,
    memory: &MemoryItem,
    scope: &ReadScope,
) -> Result<DecisionSource, WenlanError> {
    let mut pages: Vec<_> = db
        .get_pages_for_memory(&memory.source_id)
        .await?
        .into_iter()
        .filter(|page| page.status == "active" && scope.matches(page.space.as_deref()))
        .collect();
    pages.sort_by(|a, b| b.last_modified.cmp(&a.last_modified));
    let page = pages.into_iter().next().map(|page| SourcePageRef {
        page_id: page.id,
        version: page.version,
        title: page.title,
    });
    let link = page
        .as_ref()
        .map(|p| page_link(&p.page_id))
        .unwrap_or_else(|| memory_link(&memory.source_id));
    Ok(DecisionSource {
        memory_id: memory.source_id.clone(),
        memory_version: memory.version,
        page,
        link,
    })
}

/// The one line the person sees.
pub fn reminder_text(decided: &str, decided_on: &str, link: &str) -> String {
    if has_cjk(decided) {
        format!("之前的決定（{decided_on}）：{decided} {link}")
    } else {
        format!("Earlier decision ({decided_on}): {decided} {link}")
    }
}

async fn decisions_in_scope(
    db: &MemoryDB,
    scope: &ReadScope,
) -> Result<Vec<MemoryItem>, WenlanError> {
    db.list_memories_for_context(
        scope,
        Some("decision"),
        Some(true),
        None,
        DECISION_SCAN_LIMIT,
    )
    .await
}

/// A reminder found but not yet logged.
struct Found {
    memory: MemoryItem,
    sentence: String,
    conflict: DecisionConflict,
}

/// Check `reply` against the decisions in `scope` and log what is handed out.
/// `now` decides the local day for the cap.
pub async fn check_against_decisions(
    db: &MemoryDB,
    reply: &str,
    session: Option<&str>,
    scope: &ReadScope,
    now: DateTime<Local>,
) -> Result<ChatCheckResponse, WenlanError> {
    let sentences = split_sentences(reply);
    if sentences.is_empty() {
        return Ok(ChatCheckResponse {
            skipped: Some(ChatCheckSkipped::Empty),
            remaining_today: remaining(db, now).await?,
            ..Default::default()
        });
    }
    let day_start = local_day_start(now);
    let used = db.count_chat_reminders_since(day_start).await?;
    if used >= CHAT_REMINDER_DAILY_CAP {
        return Ok(ChatCheckResponse {
            skipped: Some(ChatCheckSkipped::DailyCap),
            ..Default::default()
        });
    }
    let budget = (CHAT_REMINDER_DAILY_CAP - used) as usize;
    let already = match session {
        Some(session) => {
            db.chat_reminder_targets_since(day_start, Some(session))
                .await?
        }
        None => HashSet::new(),
    };

    let mut found: Vec<Found> = Vec::new();
    for memory in decisions_in_scope(db, scope).await? {
        if found.len() >= budget {
            break;
        }
        if already.contains(&memory.source_id) {
            continue;
        }
        let terms = decision_terms(memory.structured_fields.as_deref(), &memory.content);
        if terms.chosen.is_empty() && terms.rejected.is_empty() {
            continue;
        }
        let hit = sentences.iter().find_map(|sentence| {
            statement_contradicts_decision(&terms, sentence).map(|c| (sentence.clone(), c))
        });
        if let Some((sentence, conflict)) = hit {
            found.push(Found {
                memory,
                sentence,
                conflict,
            });
        }
    }

    let mut reminders = Vec::new();
    for hit in found {
        let decided = decided_text(&hit.memory);
        let on = decided_on(&hit.memory);
        let source = decision_source(db, &hit.memory, scope).await?;
        let text = reminder_text(&decided, &on, &source.link);
        let reply_excerpt = cut(&hit.sentence, DECIDED_CHAR_LIMIT);
        let option = hit.conflict.option().to_string();
        let conflict = match hit.conflict {
            DecisionConflict::AdoptsRejected { .. } => "adopts_rejected",
            DecisionConflict::DropsChosen { .. } => "drops_chosen",
        };
        let data = serde_json::json!({
            "decided": decided,
            "decided_on": on,
            "reply_excerpt": reply_excerpt,
            "option": option,
            "conflict": conflict,
            "source": source,
        });
        let ts = now.timestamp();
        let target_id = hit.memory.source_id.clone();
        let version = hit.memory.version;
        let entry_text = text.clone();
        let (seq, _) = db
            .append_chat_reminder(ts, session, "memory", &target_id, |seq| {
                reminder_history_entry(ReminderEntry {
                    seq,
                    at: now.with_timezone(&Utc),
                    session,
                    target_id: &target_id,
                    version,
                    text: &entry_text,
                    data,
                })
            })
            .await?;
        reminders.push(ChatReminder {
            seq,
            text,
            decided,
            decided_on: on,
            reply_excerpt,
            option,
            source,
        });
    }
    let remaining_today = CHAT_REMINDER_DAILY_CAP.saturating_sub(used + reminders.len() as u32);
    Ok(ChatCheckResponse {
        reminders,
        skipped: None,
        remaining_today,
    })
}

async fn remaining(db: &MemoryDB, now: DateTime<Local>) -> Result<u32, WenlanError> {
    let used = db.count_chat_reminders_since(local_day_start(now)).await?;
    Ok(CHAT_REMINDER_DAILY_CAP.saturating_sub(used))
}

/// Inputs of one `chat.reminder` history entry.
pub struct ReminderEntry<'a> {
    pub seq: i64,
    pub at: DateTime<Utc>,
    pub session: Option<&'a str>,
    pub target_id: &'a str,
    pub version: i64,
    pub text: &'a str,
    pub data: serde_json::Value,
}

/// A `chat.reminder` entry in the history format of the migration spec
/// (section 4): `{seq, ts, tx, actor, op, target, version, why, text, data,
/// crc}`. `crc` is the CRC-32 of the entry serialized without it.
pub fn reminder_history_entry(entry: ReminderEntry<'_>) -> serde_json::Value {
    let agent = entry
        .session
        .and_then(|s| s.split_once(':'))
        .map(|(tool, _)| tool.to_string());
    let mut value = serde_json::json!({
        "seq": entry.seq,
        "ts": entry.at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "tx": format!("tx_{}", uuid::Uuid::new_v4().simple()),
        "actor": {
            "kind": "system",
            "name": "wenlan",
            "agent": agent,
            "session": entry.session,
        },
        "op": CHAT_REMINDER_OP,
        "target": {"type": "memory", "id": entry.target_id},
        "version": entry.version,
        "why": "the reply goes against an earlier decision",
        "text": entry.text,
        "data": entry.data,
    });
    let crc = crc32(value.to_string().as_bytes());
    value["crc"] = serde_json::Value::String(format!("{crc:08x}"));
    value
}

/// CRC-32 (IEEE 802.3), as the history format uses per entry.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

const STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "this", "that", "from", "into", "should", "would", "could",
    "what", "when", "where", "which", "how", "why", "are", "was", "were", "have", "has", "will",
    "can", "you", "your", "our", "use", "using", "let", "lets", "let's", "make", "about", "not",
    "but", "all", "any", "now", "then", "there", "here", "just", "also", "please", "want", "need",
];

fn tokens(text: &str) -> HashSet<String> {
    let lower = text.to_lowercase();
    let mut out = HashSet::new();
    let mut word = String::new();
    let mut cjk_run: Vec<char> = Vec::new();
    let flush_word = |word: &mut String, out: &mut HashSet<String>| {
        if word.chars().count() >= 3 && !STOPWORDS.contains(&word.as_str()) {
            out.insert(std::mem::take(word));
        } else {
            word.clear();
        }
    };
    let flush_cjk = |run: &mut Vec<char>, out: &mut HashSet<String>| {
        for pair in run.windows(2) {
            out.insert(pair.iter().collect());
        }
        run.clear();
    };
    for c in lower.chars() {
        if matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF) {
            flush_word(&mut word, &mut out);
            cjk_run.push(c);
        } else if c.is_alphanumeric() {
            flush_cjk(&mut cjk_run, &mut out);
            word.push(c);
        } else {
            flush_word(&mut word, &mut out);
            flush_cjk(&mut cjk_run, &mut out);
        }
    }
    flush_word(&mut word, &mut out);
    flush_cjk(&mut cjk_run, &mut out);
    out
}

/// The past decisions `prompt` touches, most relevant first.
pub async fn decision_context(
    db: &MemoryDB,
    prompt: &str,
    scope: &ReadScope,
) -> Result<Vec<PastDecision>, WenlanError> {
    let prompt_tokens = tokens(prompt);
    if prompt_tokens.is_empty() {
        return Ok(Vec::new());
    }
    let mut scored: Vec<(usize, MemoryItem)> = Vec::new();
    for memory in decisions_in_scope(db, scope).await? {
        let terms = decision_terms(memory.structured_fields.as_deref(), &memory.content);
        let mut decision_tokens = tokens(&memory.content);
        if let Some(context) = &terms.context {
            decision_tokens.extend(tokens(context));
        }
        let shared = decision_tokens.intersection(&prompt_tokens).count();
        let names_option = terms
            .chosen
            .iter()
            .chain(terms.rejected.iter())
            .any(|option| {
                let option_tokens = tokens(option);
                !option_tokens.is_empty() && option_tokens.is_subset(&prompt_tokens)
            });
        let score = shared + if names_option { 2 } else { 0 };
        if score >= 2 {
            scored.push((score, memory));
        }
    }
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.last_modified.cmp(&a.1.last_modified))
    });
    let mut out = Vec::new();
    for (_, memory) in scored.into_iter().take(CONTEXT_LIMIT) {
        out.push(PastDecision {
            decided: decided_text(&memory),
            decided_on: decided_on(&memory),
            source: decision_source(db, &memory, scope).await?,
        });
    }
    Ok(out)
}

/// How closely a remembered fact must match the prompt to be handed out
/// with it (UX-MEM-8): both bars must pass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FactFloor {
    /// recall's own score for the hit (`SearchResult::score`, normalized by
    /// `search_memory`) is at least this.
    pub score: f32,
    /// The fact and the prompt share at least this many content words
    /// (the words [`decision_context`] compares).
    pub shared_words: usize,
}

/// The bar a fact must pass to come with a prompt, and how many may come.
/// Set from a measurement on a copy of the maintainer's real library
/// (2026-12-11, 40 of his own prompts in 4 Spaces, every recall hit
/// labelled): sending recall's top 10 was 0.08 precise (about 950 tokens a
/// prompt); a score or a word bar alone never passed 0.17, because recall's
/// score follows the Space's size (a 9-memory Space scores every memory
/// 0.26-0.50 for any prompt). Both bars together, at most 2, was the most
/// precise (0.67, about 8 tokens a prompt on average; 9 prompts in 10 get
/// nothing). Kept strict on purpose: a wrong fact in every prompt costs more
/// than a missed one, which a tool can still find with recall.
pub const FACT_FLOOR: FactFloor = FactFloor {
    score: 0.15,
    shared_words: 3,
};
/// The most facts handed out with one prompt (see [`FACT_FLOOR`]).
pub const FACTS_PER_PROMPT: usize = 2;
/// Hits read from recall's ranking before the fact bar is applied: recall's
/// own default limit (`SearchMemoryRequest::limit` default, and MCP `recall`'s
/// `limit.unwrap_or(10)`), or the most facts asked for when that is more.
const RECALL_DEFAULT_LIMIT: usize = 10;

/// The hits of recall's ranking that pass `floor`, best first, at most `max`,
/// one per memory. Only memory rows that are current count: a page row or an
/// archived (replaced) memory is never a fact to hand out, as in recall. A
/// remembered decision is a fact like any other, as in recall: with the Beta
/// in-chat check off it still comes, under the facts, not as a reminder.
pub fn pick_facts<'a>(
    prompt: &str,
    hits: &'a [SearchResult],
    floor: FactFloor,
    max: usize,
) -> Vec<&'a SearchResult> {
    let prompt_tokens = tokens(prompt);
    let mut seen = HashSet::new();
    hits.iter()
        .filter(|hit| hit.source == "memory" && !hit.is_archived)
        .filter(|hit| hit.score.is_finite() && hit.score >= floor.score)
        .filter(|hit| {
            let mut words = tokens(&hit.content);
            words.extend(tokens(&hit.title));
            words.intersection(&prompt_tokens).count() >= floor.shared_words
        })
        .filter(|hit| seen.insert(hit.source_id.clone()))
        .take(max)
        .collect()
}

/// The remembered facts `prompt` bears on, most relevant first (UX-MEM-8).
///
/// Ranked by recall's own search (`MemoryDB::search_memory`, which already
/// leaves out held, forgotten, pending and superseded memories) in `scope`,
/// then cut by `floor` and `max`: the daemon passes [`FACT_FLOOR`] and
/// [`FACTS_PER_PROMPT`]; a test of the plumbing may pass a looser bar, since
/// recall's score in a tiny test library is far below one measured on a real
/// library. Facts come only when
/// `scope` is one Space: with no Space (or only the unsorted memories) the
/// project is unknown, and such facts are kept out of project work rather
/// than guessed (UX-MEM-6). `leave_out` names memories already handed out in
/// the same answer (the decisions), so nothing is given twice.
pub async fn fact_context(
    db: &MemoryDB,
    prompt: &str,
    scope: &ReadScope,
    leave_out: &HashSet<String>,
    floor: FactFloor,
    max: usize,
) -> Result<Vec<RememberedFact>, WenlanError> {
    if !matches!(scope, ReadScope::Space(_)) || prompt.trim().is_empty() {
        return Ok(Vec::new());
    }
    let fusion = db.reading_project_snapshot() && floor == FACT_FLOOR && max > 0
        && std::env::var("WENLAN_PROJECT_FUSION").as_deref() == Ok("1");
    let width = if fusion {
        RECALL_DEFAULT_LIMIT.max(crate::retrieval::fact_channel::fact_channel_limit())
    } else {
        RECALL_DEFAULT_LIMIT
    };
    let hits = db
        .search_memory(
            prompt,
            width.max(max),
            None,
            scope,
            None,
            None,
            None,
            None,
        )
        .await?;
    let hits: Vec<SearchResult> = hits
        .into_iter()
        .filter(|hit| !leave_out.contains(&hit.source_id))
        .collect();
    let ordinary = if fusion { &hits[..hits.len().min(RECALL_DEFAULT_LIMIT.max(max))] } else { &hits[..] };
    let mut picked: Vec<String> = pick_facts(prompt, ordinary, floor, max)
        .into_iter()
        .map(|hit| hit.source_id.clone())
        .collect();
    // A model-free reciprocal-rank FTS hit has a different score scale.
    // Do not lower FACT_FLOOR for normal memories. Batch results must
    // separately match an individual, attested statement and its page.
    if !db.embedder_ready() && floor == FACT_FLOOR && max > 0 {
        for hit in hits.iter().filter(|hit| {
            hit.source == "memory"
                && !hit.is_archived
                && hit.score.is_finite()
                && hit.score > 0.
                && hit.source_agent.as_deref() == Some(crate::project_batch::PAGE_AGENT)
        }) {
            if !picked.contains(&hit.source_id) {
                picked.push(hit.source_id.clone());
            }
        }
    }
    // The whole memory, read again in the same scope, for its full text and
    // version; one the scope does not hold is not handed out.
    let memories = db.get_memories_by_source_ids_scoped(&picked, scope).await?;
    let mut out = Vec::new();
    let query = tokens(prompt);
    // Fuse the existing document order with matches in claims themselves.
    // Only project rows move, never a normal memory, and every candidate
    // still passes live topic, scope, citation and evidence checks below.
    let mut statements = std::collections::HashMap::new();
    if fusion {
        let priority = std::env::var("WENLAN_PROJECT_EVIDENCE").as_deref() == Ok("1");
        let inflect = priority && crate::retrieval::fts_query::project_inflections();
        let terms = inflect && crate::retrieval::fts_query::project_terms_enabled();
        let ask_rule = terms && crate::retrieval::fts_query::asks_for_rule(
            prompt.split(|c: char| !c.is_alphanumeric()),
        );
        let roots = if inflect { project_query_roots(prompt, &query, terms) } else { None };
        let mut ranks = Vec::new();
        let mut coverage = std::collections::HashMap::new();
        for item in &memories {
            if item.source_agent.as_deref() == Some(crate::project_batch::PAGE_AGENT) {
                let mut shared = None;
                let found = score_statement(&item.content, &item.title, &query, floor, priority, roots.as_ref(), ask_rule, &mut shared);
                coverage.insert(&item.source_id, shared);
                statements.insert(&item.source_id, found);
            }
        }
        for id in &picked {
            if let Some(found) = statements.get(id) {
                ranks.push((id.clone(), found.as_ref().map(|(weight, _)| *weight)));
            }
        }
        if priority {
            // Preserve ordinary memories and break ties by the initial retrieval rank.
            ranks.sort_by_key(|(_,weight)| std::cmp::Reverse(*weight));
            // Keep equally strong evidence together. If there is a single
            // winner, reserve the next project slot for the original RRF
            // leader instead of displacing it with a weaker statement.
            if ranks.len() > 1 && ranks[0].1 != ranks[1].1 {
                let mut original = picked.clone();
                let plain = picked.iter().filter_map(|id| {
                    coverage.get(id).map(|weight| (id.clone(), *weight))
                }).collect();
                fuse_project_order(&mut original, plain);
                let leader = original.iter().find(|id| statements.get(*id).is_some_and(Option::is_some));
                if let Some(i) = leader.and_then(|first| ranks.iter().position(|(id,_)| id == first)) {
                    if i > 1 {
                        ranks[1..=i].rotate_right(1);
                    }
                }
            }
            if std::env::var("WENLAN_PROJECT_SPECIFICITY").as_deref() == Ok("1") {
                // BM25 IDF over the current eligible, cited statements only.
                // Exclude state labels and quotes; no corpus scan or extra FTS.
                let matches: Vec<_> = ranks.iter().filter_map(|(id,_)| {
                    let (_, text) = statements.get(id)?.as_ref()?;
                    let (_, claim) = text.split_once("] ")?;
                    Some((id.clone(), tokens(claim).intersection(&query).cloned().collect::<Vec<_>>()))
                }).collect();
                let mut df = std::collections::HashMap::new();
                for (_, words) in &matches {
                    for word in words { *df.entry(word).or_insert(0usize) += 1; }
                }
                let weights: std::collections::HashMap<_,_> = matches.iter().map(|(id, words)| {
                    let score: f64 = words.iter().map(|w| {
                        (1. + (matches.len() as f64 - df[w] as f64 + 0.5) / (df[w] as f64 + 0.5)).ln()
                    }).sum();
                    (id, (score * 1000.) as usize)
                }).collect();
                // Retain both established project leaders, then interleave
                // one specificity hit and the next original result.
                if ranks.len() > FACTS_PER_PROMPT {
                    let rest = &mut ranks[FACTS_PER_PROMPT..];
                    let best = rest.iter().enumerate().min_by_key(|(_, (id,_))|
                        std::cmp::Reverse(weights.get(id).copied())).unwrap().0;
                    rest[..=best].rotate_right(1);
                }
            }
            let mut slots = picked.iter_mut().filter(|id| statements.contains_key(&**id));
            for ((id,_), dest) in ranks.into_iter().zip(&mut slots) {
                *dest = id;
            }
        } else {
            fuse_project_order(&mut picked, ranks);
        }
    }
    for id in &picked {
        let Some(memory) = memories.iter().find(|m| &m.source_id == id) else {
            continue;
        };
        if memory.source_agent.as_deref() == Some(crate::project_batch::PAGE_AGENT) {
            let Some(fact) = (if fusion {
                statements.remove(id).flatten().map(|(_, text)| text)
            } else {
                project_statement(&memory.content, &memory.title, &query, floor)
            })
            else {
                continue;
            };
            // A project citation must resolve to a verified topic below.
            // Do not fetch and sort generic pages only to discard them.
            let mut source = DecisionSource {
                memory_id: memory.source_id.clone(),
                memory_version: memory.version,
                page: None,
                link: String::new(),
            };
            // OKF source pages can cite a particular chunk, not the document ID.
            let mut found = false;
            for hit in hits.iter().filter(|h| &h.source_id == id) {
                let mut pages = db.get_pages_for_memory(&hit.id).await?;
                if pages.is_empty() {
                    pages = db.get_pages_for_memory(id).await?;
                }
                for page in pages
                    .into_iter()
                    .filter(|p| p.status == "active" && scope.matches(p.space.as_deref()))
                {
                    let Some(meta) = db.get_okf_concept(&page.id).await? else {
                        continue;
                    };
                    if meta.frontmatter["wenlan_batch"]["version"] != 1
                        || !meta.concept_id.starts_with("topic-")
                    {
                        continue;
                    }
                    source.link = page_link(&page.id);
                    source.page = Some(SourcePageRef {
                        page_id: page.id,
                        version: page.version,
                        title: page.title,
                    });
                    found = true;
                    break;
                }
                if found {
                    break;
                }
            }
            if found {
                out.push(RememberedFact { fact, source });
            }
        } else {
            out.push(RememberedFact {
                fact: decided_text(memory),
                source: decision_source(db, memory, scope).await?,
            });
        }
        if out.len() >= max {
            break;
        }
    }
    Ok(out)
}

// Do not include raw evidence, filenames, logs or graph markup in prompts.
fn fuse_project_order(picked: &mut [String], mut ranks: Vec<(String, Option<usize>)>) {
    let base: Vec<_> = ranks.iter().map(|(id, _)| id.clone()).collect();
    let slots: Vec<_> = picked.iter().enumerate().filter_map(|(i,id)| base.contains(id).then_some(i)).collect();
    ranks.sort_by_key(|(_,score)| std::cmp::Reverse(*score));
    let claims = ranks.into_iter().filter_map(|(id,score)| score.map(|_| id)).collect();
    let fused = crate::retrieval::fact_channel::rrf_merge_ids(&[base, claims], slots.len());
    for (i,id) in slots.into_iter().zip(fused) {
        picked[i] = id;
    }
}

#[test]
fn fusion_keeps_nonproject_positions_and_all_candidates() {
    let mut ids = ["quoted","ordinary","partial","best"].map(String::from);
    fuse_project_order(&mut ids, vec![("quoted".into(),None),("partial".into(),Some(3)),("best".into(),Some(6))]);
    assert_eq!(ids, ["best","ordinary","partial","quoted"]);
}

fn project_statement(
    body: &str,
    title: &str,
    query: &HashSet<String>,
    floor: FactFloor,
) -> Option<String> {
    score_statement(body, title, query, floor, false, None, false, &mut None).map(|(_, text)| text)
}

fn project_query_roots(prompt: &str, query: &HashSet<String>, terms: bool) -> Option<HashSet<String>> {
    use crate::retrieval::fts_query::{plural_base, russian_root};
    // Check spelling before tokens() lowercases platform names and identifiers.
    let plurals: std::collections::HashMap<_, _> = prompt
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter(|w| terms && query.contains(*w))
        .filter_map(|w| plural_base(w).map(|base| (w, base)))
        .collect();
    if plurals.is_empty() && query.iter().filter(|w| russian_root(w).is_some()).nth(1).is_none() {
        return None;
    }
    let mut roots = project_roots(query);
    for (plural, base) in plurals {
        roots.remove(plural);
        roots.insert(base.to_owned());
    }
    Some(roots)
}

#[test]
fn expansion_uses_original_spelling() {
    let text = "Windows APIKeys lib-servers";
    assert!(project_query_roots(text, &tokens(text), true).is_none());
    let text = "Windows servers";
    assert_eq!(project_query_roots(text, &tokens(text), true), Some(tokens("windows server")));
}
fn project_roots(words: &HashSet<String>) -> HashSet<String> {
    words.iter().map(|word| crate::retrieval::fts_query::russian_root(word)
        .unwrap_or_else(|| word.clone())).collect()
}

#[test]
fn project_roots_preserve_distinct_identifiers_and_collapse_case_forms() {
    let roots = project_roots(&tokens("трек трека треку cuda12 cuda13 имя"));
    assert_eq!(roots, tokens("трек cuda12 cuda13 имя"));
}

#[test]
fn inflections_never_promote_a_quote_or_an_unmatched_claim() {
    let query = tokens("сборка пакетов компонентов");
    let keys = project_roots(&query);
    let score = |body: &str| score_statement(body, "пакеты компонентов", &query,
        FACT_FLOOR, true, Some(&keys), false, &mut None);
    assert!(score("- **rule** · другое — Источники: code «сборка пакетов компонентов»").is_none());
    assert!(score("- **rule** · сборка отключена — Источники: code «ok»").is_some());
    assert!(score("- **rule** · сборка отключена").is_none());
}

fn score_statement(
    body: &str,
    title: &str,
    query: &HashSet<String>,
    floor: FactFloor,
    priority: bool,
    roots: Option<&HashSet<String>>,
    ask_rule: bool,
    coverage: &mut Option<usize>,
) -> Option<(usize, String)> {
    let subject = tokens(title);
    body.lines()
        .filter_map(|line| {
            let (kind, rest) = line.strip_prefix("- **")?.split_once("** · ")?;
            if !matches!(
                kind,
                "implemented"
                    | "observed"
                    | "rule"
                    | "release"
                    | "preference"
                    | "historical"
                    | "report"
                    | "research"
            ) {
                return None;
            }
            let (claim, proof) = rest.split_once(" — Источники: ")?;
            if !proof.contains('«') || !proof.contains('»') {
                return None;
            }
            let mut terms = tokens(claim);
            let own = terms.intersection(query).count();
            terms.extend(subject.iter().cloned());
            let exact = terms.intersection(query).count();
            let shared = match roots {
                Some(keys) if own > 0 => {
                    let n = project_roots(&terms).intersection(keys).count();
                    // At least one claim word must be exact. Count each
                    // independent root once; never sum surface and root scores.
                    exact.max(n)
                }
                _ => exact,
            };
            if shared < floor.shared_words || own == 0 {
                return None;
            }
            *coverage = (*coverage).max(Some(shared));
            let weight = if priority {
                // Only origin metadata before the first quotation is trusted for
                // ranking. Never score query matches inside a citation.
                let header = proof.split_once('«')?.0;
                let primary = header.split(" · ").any(|field| {
                    matches!(field.split_whitespace().next(),
                        Some("code" | "docs" | "memory" | "skill" | "release"))
                });
                2 * shared + 3 * usize::from(primary) + 3 * usize::from(primary && ask_rule && kind=="rule")
            } else {
                shared
            };
            // The hook drops quotations and locators, but must retain draft status.
            let header = proof.split_once('«')?.0;
            if header.split(" · ").any(|field| matches!(
                field.split_whitespace().next(), Some("draft" | "legacy-draft")))
            {
                return Some((weight, format!("[{kind}; черновик] {title}: {claim}")));
            }
            Some((weight, format!("[{kind}] {title}: {claim}")))
        })
        .max_by_key(|x| x.0)
}

#[test]
fn draft_qualifier_survives_the_hook_but_a_quoted_tag_cannot_forge_it() {
    let query = tokens("alpha release gate");
    let row = "- **observed** · alpha release gate — Источники: sample · legacy-draft 2026 · ref «code»";
    let render = |s: &str| project_statement(s, "release", &query, FACT_FLOOR).unwrap();
    assert!(render(row).starts_with("[observed; черновик]"));
    assert_eq!(render(&row.replace("legacy-draft 2026", "code 2026")
        .replace("«code»", "«legacy-draft 2026»")), "[observed] release: alpha release gate");
}
#[test]
fn evidence_boost_never_qualifies_a_quote_or_changes_conditions() {
    let query = tokens("alpha release gate");
    let raw = "- **rule** · alpha release gate only if signed — Источники: project · code 2026 «record»";
    let ordinary = raw.replace("code 2026 «record»","notes 2026 «code 2026»");
    let score = |body: &str| score_statement(body,"topic",&query,FACT_FLOOR,true,None,false,&mut None);
    let (weight, fact) = score(raw).unwrap();
    assert!(weight > score(&ordinary).unwrap().0);
    assert!(fact.ends_with("only if signed"));
    assert!(score(&raw.replace("alpha release gate","release gate")).is_none());
    assert!(score(&raw.replace("rule","proposal")).is_none());
}

#[test]
fn project_context_never_uses_quote_only_hits_or_truncates_rule_conditions() {
    let text="- **rule** · keep_lines для tokf — только после проверки — Источники: code «raw private quoted source»";
    assert_eq!(
        project_statement(
            text,
            "tokf",
            &tokens("Что делает keep_lines для tokf?"),
            FACT_FLOOR
        )
        .as_deref(),
        Some("[rule] tokf: keep_lines для tokf — только после проверки")
    );
    assert!(project_statement(
        text,
        "tokf",
        &tokens("raw private quoted source"),
        FACT_FLOOR
    )
    .is_none());
    assert!(project_statement(
        &text.replace("**rule**", "**proposal**"),
        "tokf",
        &tokens("keep_lines для tokf"),
        FACT_FLOOR
    )
    .is_none());
}

/// The context block the UserPromptSubmit hook hands the AI: the past
/// decisions, then the remembered facts. Empty when there are neither.
pub fn context_block(decisions: &[PastDecision], facts: &[RememberedFact]) -> String {
    let mut out = String::new();
    if !decisions.is_empty() {
        out.push_str(
            "Past decisions in Wenlan that bear on this (check before contradicting them):\n",
        );
        for decision in decisions {
            out.push_str(&format!(
                "- {}: {} ({})\n",
                decision.decided_on, decision.decided, decision.source.link
            ));
        }
    }
    if !facts.is_empty() {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str("Wenlan remembers (from your earlier work):\n");
        for fact in facts {
            out.push_str(&format!("- {} ({})\n", fact.fact, fact.source.link));
        }
    }
    out
}

#[cfg(test)]
#[path = "chat_check_test.rs"]
mod tests;
