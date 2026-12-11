//! Pure protocol helpers shared across all wire API implementations.

use std::collections::BTreeMap;

use serde_json::{Map, Number, Value};

use crate::error::{AiError, Result};
use crate::schema::events::{StreamEvent, ToolCallEvent, ToolInputErrorEvent};
use crate::schema::options::{NativeMetadata, NativeOptions, deep_merge_json};
use crate::schema::tools::{ToolDefinition, ToolEntry};

/// Merge unknown `native` keys under the protocol-encoded request body (`Protocol.withNative`).
///
/// Keys listed in `typed_keys` are owned by the protocol's encoder and are not copied blindly;
/// every other key in `native` passes through unchanged to the provider wire body.
pub fn with_native(
    encoded: Map<String, Value>,
    native: &NativeOptions,
    typed_keys: &[&str],
    native_field: Option<&str>,
) -> Map<String, Value> {
    if native.is_empty() {
        return encoded;
    }
    let mut extras = Map::new();
    for (k, v) in native {
        if !typed_keys.contains(&k.as_str()) {
            extras.insert(k.clone(), v.clone());
        }
    }
    if extras.is_empty() {
        return encoded;
    }
    if let Some(field) = native_field {
        let mut out = encoded;
        let mut merged = extras;
        if let Some(Value::Object(existing)) = out.remove(field) {
            deep_merge_json(&mut merged, existing);
        }
        out.insert(field.to_owned(), Value::Object(merged));
        return out;
    }
    // Unknown native keys merge under the protocol-built body so protocol fields win on conflicts;
    // callers wanting to override protocol fields use `http.body`.
    let mut out = extras;
    deep_merge_json(&mut out, encoded);
    out
}

/// Flatten nested [`ToolEntry`] namespaces into a flat list of [`ToolDefinition`]s,
/// preserving declaration order for prompt-cache stability.
pub fn flatten_tools(entries: &[ToolEntry]) -> Vec<ToolDefinition> {
    fn walk(entries: &[ToolEntry], prefix: Option<&str>, out: &mut Vec<ToolDefinition>) {
        for entry in entries {
            match entry {
                ToolEntry::Tool(def) => {
                    let mut cloned = (**def).clone();
                    if let Some(ns) = prefix {
                        cloned.name = format!("{ns}_{}", def.name);
                    }
                    out.push(cloned);
                }
                ToolEntry::Namespace(ns) => {
                    let next = match prefix {
                        Some(p) => format!("{p}_{}", ns.name),
                        None => ns.name.clone(),
                    };
                    walk(&ns.tools, Some(&next), out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(entries, None, &mut out);
    out
}

/// Join `base_url` and `path` cleanly and append `query` parameters.
pub fn join_url(base_url: &str, path: &str, query: &BTreeMap<String, String>) -> Result<String> {
    let base_trimmed = base_url.trim_end_matches('/');
    let path_trimmed = path.trim_start_matches('/');
    let combined = if path_trimmed.is_empty() {
        base_trimmed.to_owned()
    } else {
        format!("{base_trimmed}/{path_trimmed}")
    };
    let mut parsed = url::Url::parse(&combined).map_err(|err| {
        AiError::invalid_request(format!("Invalid request URL `{combined}`: {err}"))
    })?;
    if !query.is_empty() {
        let mut pairs = parsed.query_pairs_mut();
        for (k, v) in query {
            pairs.append_pair(k, v);
        }
    }
    Ok(parsed.to_string())
}

/// Parse a tool call's accumulated JSON argument string into either `ToolCall` or `ToolInputError`.
///
/// Empty text decodes as `{}` (matching `StreamEvent.toolCallText` in TS).
pub fn tool_call_from_json_text(
    id: String,
    name: String,
    namespace: Option<String>,
    raw_arguments: String,
    provider_executed: Option<bool>,
    native: Option<NativeMetadata>,
) -> StreamEvent {
    let text = if raw_arguments.is_empty() {
        "{}"
    } else {
        raw_arguments.as_str()
    };
    match serde_json::from_str::<Value>(text) {
        Ok(input) => StreamEvent::ToolCall(ToolCallEvent {
            id,
            name,
            namespace,
            input,
            provider_executed,
            native,
        }),
        Err(_) => StreamEvent::ToolInputError(ToolInputErrorEvent {
            id,
            name,
            namespace,
            raw: raw_arguments,
        }),
    }
}

/// Encode an `f64` as a JSON number using JS-compatible integer representation for whole numbers
/// (e.g. `0.0` -> `0`, `0.5` -> `0.5`).
pub fn json_number_f64(value: f64) -> Option<Value> {
    if !value.is_finite() {
        return None;
    }
    if value.fract() == 0.0 && value >= (i64::MIN as f64) && value <= (i64::MAX as f64) {
        return Some(Value::Number(Number::from(value as i64)));
    }
    Number::from_f64(value).map(Value::Number)
}

pub fn sum_tokens(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (None, None) => None,
        (x, y) => Some(x.unwrap_or(0).saturating_add(y.unwrap_or(0))),
    }
}

pub fn subtract_tokens(total: Option<u64>, part: Option<u64>) -> Option<u64> {
    total.map(|t| t.saturating_sub(part.unwrap_or(0)))
}

/// Shared total-token policy matching `ProviderShared.totalTokens` in TS.
pub fn total_tokens(
    input: Option<u64>,
    output: Option<u64>,
    provider_total: Option<u64>,
) -> Option<u64> {
    if provider_total.is_some() {
        return provider_total;
    }
    if input.is_none() && output.is_none() {
        return None;
    }
    Some(input.unwrap_or(0).saturating_add(output.unwrap_or(0)))
}

/// Fit a Claude thinking budget below `max_tokens`, clamped to `minimum`.
pub fn fit_thinking_budget(budget: u64, max_tokens: Option<u64>, minimum: u64) -> u64 {
    match max_tokens {
        None => budget,
        Some(max) if budget <= max / 2 => budget,
        Some(max) => (max / 2).max(minimum),
    }
}

/// Escape `&`, `<`, `>` and wrap a chronological system update in `<system-update>`.
pub fn wrap_system_update(parts: &[crate::schema::messages::SystemPart]) -> String {
    let joined = parts
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let escaped = joined
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!("<system-update>\n{escaped}\n</system-update>")
}

/// Sanitize a replayed tool call/result name when it is not in the declared tool set
/// (mirrors `flattenToolName` in `packages/ai/src/protocols/shared.ts`).
pub fn sanitize_tool_name(
    name: &str,
    namespace: Option<&str>,
    declared: &std::collections::HashSet<String>,
) -> String {
    let flat = match namespace {
        Some(ns) => format!("{ns}_{name}"),
        None => name.to_owned(),
    };
    if declared.contains(&flat) {
        return flat;
    }
    let sanitized: String = flat
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "_".to_owned()
    } else {
        sanitized
    }
}

/// Normalize tool-call history before protocol encoding (port of `packages/ai/src/tool-history.ts`):
/// - appends synthetic `"Tool result missing"` error tool results for unanswered calls,
/// - holds chronological system updates until pending tool calls are answered,
/// - normalizes tool result names/empty outputs (`"(no tool output)"`).
pub fn normalize_tool_history(
    messages: &[crate::schema::messages::Message],
) -> Vec<crate::schema::messages::Message> {
    use crate::schema::messages::{
        AssistantContentPart, Message, ToolCallPart, ToolMessage, ToolResultPart,
    };
    use crate::schema::tools::{ToolResultContentPart, ToolResultValue};

    const EMPTY_TOOL_OUTPUT: &str = "(no tool output)";
    const MISSING_TOOL_RESULT: &str = "Tool result missing";

    let mut normalized: Vec<Message> = Vec::with_capacity(messages.len());
    let mut pending: Vec<ToolCallPart> = Vec::new();
    let mut held: Vec<Message> = Vec::new();

    let flush_missing = |normalized: &mut Vec<Message>,
                         pending: &mut Vec<ToolCallPart>,
                         held: &mut Vec<Message>| {
        if !pending.is_empty() {
            let parts = pending
                .drain(..)
                .map(|call| ToolResultPart {
                    id: call.id,
                    name: call.name,
                    namespace: call.namespace,
                    result: ToolResultValue::error(MISSING_TOOL_RESULT),
                    provider_executed: None,
                    cache: None,
                    native: None,
                })
                .collect();
            normalized.push(Message::Tool(ToolMessage { content: parts }));
        }
        if pending.is_empty() && !held.is_empty() {
            normalized.append(held);
        }
    };

    for message in messages {
        if matches!(message, Message::User(_) | Message::Assistant(_)) {
            flush_missing(&mut normalized, &mut pending, &mut held);
        }

        match message {
            Message::Tool(tool_msg) => {
                let mut content = Vec::with_capacity(tool_msg.content.len());
                for part in &tool_msg.content {
                    if part.provider_executed == Some(true) {
                        content.push(part.clone());
                        continue;
                    }
                    let mut next = part.clone();
                    if let Some(pos) = pending.iter().position(|c| c.id == part.id) {
                        let call = pending.remove(pos);
                        next.name = call.name;
                        next.namespace = call.namespace;
                    }
                    next.result = match next.result {
                        ToolResultValue::Text {
                            value: Value::String(ref s),
                        } if s.is_empty() => ToolResultValue::text(EMPTY_TOOL_OUTPUT),
                        ToolResultValue::Error {
                            value: Value::String(ref s),
                        } if s.is_empty() => ToolResultValue::error(EMPTY_TOOL_OUTPUT),
                        ToolResultValue::Content { value } => {
                            let filtered: Vec<ToolResultContentPart> = value
                                .into_iter()
                                .filter(|item| {
                                    !matches!(item, ToolResultContentPart::Text { text } if text.is_empty())
                                })
                                .collect();
                            if filtered.is_empty() {
                                ToolResultValue::text(EMPTY_TOOL_OUTPUT)
                            } else {
                                ToolResultValue::Content { value: filtered }
                            }
                        }
                        other => other,
                    };
                    content.push(next);
                }
                if !content.is_empty() {
                    normalized.push(Message::Tool(ToolMessage { content }));
                }
                if pending.is_empty() && !held.is_empty() {
                    normalized.append(&mut held);
                }
            }
            Message::System(_) if !pending.is_empty() => {
                held.push(message.clone());
            }
            other => {
                normalized.push(other.clone());
                if let Message::Assistant(assistant) = other {
                    for part in &assistant.content {
                        if let AssistantContentPart::ToolCall(call) = part
                            && call.provider_executed != Some(true)
                        {
                            if let Some(existing) = pending.iter_mut().find(|c| c.id == call.id) {
                                *existing = call.clone();
                            } else {
                                pending.push(call.clone());
                            }
                        }
                    }
                }
            }
        }
    }
    flush_missing(&mut normalized, &mut pending, &mut held);
    normalized
}

/// Apply automatic prompt cache breakpoints to a request (port of `packages/ai/src/cache-policy.ts`).
///
/// Only runs for models whose capabilities enable explicit cache markers. Manual hints on individual
/// parts are preserved and counted against the 4-breakpoint budget.
pub fn apply_cache_policy(request: &mut crate::schema::request::Request) {
    use crate::schema::messages::{AssistantContentPart, Message, UserContentPart};
    use crate::schema::options::{CacheHint, CachePolicy};
    use crate::schema::tools::ToolEntry;

    const MAX_BREAKPOINTS: usize = 4;

    let caps = request.model.capabilities();
    if caps.explicit_cache == Some(false) {
        return;
    }
    let has_explicit = caps.explicit_cache == Some(true) || caps.explicit_cache_targets.is_some();
    if !has_explicit {
        return;
    }

    let hint = match &request.cache {
        Some(CachePolicy::None) => return,
        None | Some(CachePolicy::Auto) => CacheHint::ephemeral(),
        Some(CachePolicy::Explicit { ttl }) => CacheHint { ttl: ttl.clone() },
    };

    let targets = caps.explicit_cache_targets.as_deref();
    let allow_target = |name: &str| match targets {
        None => true,
        Some(list) => list.iter().any(|t| t == name),
    };

    fn count_tool_hints(entries: &[ToolEntry]) -> usize {
        entries
            .iter()
            .map(|e| match e {
                ToolEntry::Tool(def) => usize::from(def.cache.is_some()),
                ToolEntry::Namespace(ns) => count_tool_hints(&ns.tools),
            })
            .sum()
    }

    let existing_messages: usize = request
        .messages
        .iter()
        .map(|m| match m {
            Message::System(s) => s.content.iter().filter(|p| p.cache.is_some()).count(),
            Message::User(u) => u
                .content
                .iter()
                .filter(|p| match p {
                    UserContentPart::Text(t) => t.cache.is_some(),
                    UserContentPart::Media(m) => m.cache.is_some(),
                })
                .count(),
            Message::Assistant(a) => a
                .content
                .iter()
                .filter(|p| match p {
                    AssistantContentPart::Text(t) => t.cache.is_some(),
                    AssistantContentPart::Reasoning(r) => r.cache.is_some(),
                    AssistantContentPart::Media(m) => m.cache.is_some(),
                    AssistantContentPart::ToolCall(tc) => tc.cache.is_some(),
                    AssistantContentPart::ToolResult(tr) => tr.cache.is_some(),
                    AssistantContentPart::Compaction(_) | AssistantContentPart::Effort(_) => false,
                })
                .count(),
            Message::Tool(t) => t.content.iter().filter(|p| p.cache.is_some()).count(),
        })
        .sum();
    let existing = count_tool_hints(&request.tools)
        + request.system.iter().filter(|p| p.cache.is_some()).count()
        + existing_messages;

    let mut remaining = MAX_BREAKPOINTS.saturating_sub(existing);
    if remaining == 0 {
        return;
    }

    // 1. Mark last tool definition
    if allow_target("tools") && remaining > 0 {
        fn mark_last_tool(entries: &mut [ToolEntry], hint: &CacheHint, remaining: &mut usize) {
            let Some(last) = entries.last_mut() else {
                return;
            };
            match last {
                ToolEntry::Tool(def) => {
                    if def.cache.is_none() && *remaining > 0 {
                        def.cache = Some(hint.clone());
                        *remaining -= 1;
                    }
                }
                ToolEntry::Namespace(ns) => mark_last_tool(&mut ns.tools, hint, remaining),
            }
        }
        mark_last_tool(&mut request.tools, &hint, &mut remaining);
    }

    // 2. Mark first and last system parts
    if allow_target("system") && remaining > 0 && !request.system.is_empty() {
        let last_idx = request.system.len() - 1;
        for idx in [0, last_idx] {
            if remaining == 0 {
                break;
            }
            if request.system[idx].cache.is_none() {
                request.system[idx].cache = Some(hint.clone());
                remaining -= 1;
            }
        }
    }

    // 3. Mark conversation tail (last message's last text part, or last cacheable part)
    if allow_target("messages") && remaining > 0 {
        if let Some(last_msg) = request.messages.last_mut() {
            match last_msg {
                Message::System(s) => {
                    if let Some(part) = s.content.last_mut()
                        && part.cache.is_none()
                    {
                        part.cache = Some(hint);
                    }
                }
                Message::User(u) => {
                    let idx = u
                        .content
                        .iter()
                        .rposition(|p| matches!(p, UserContentPart::Text(_)))
                        .or_else(|| u.content.len().checked_sub(1));
                    if let Some(i) = idx {
                        match &mut u.content[i] {
                            UserContentPart::Text(t) if t.cache.is_none() => t.cache = Some(hint),
                            UserContentPart::Media(m) if m.cache.is_none() => m.cache = Some(hint),
                            _ => {}
                        }
                    }
                }
                Message::Assistant(a) => {
                    let idx = a
                        .content
                        .iter()
                        .rposition(|p| matches!(p, AssistantContentPart::Text(_)))
                        .or_else(|| {
                            a.content.iter().rposition(|p| {
                                !matches!(
                                    p,
                                    AssistantContentPart::Compaction(_)
                                        | AssistantContentPart::Effort(_)
                                )
                            })
                        });
                    if let Some(i) = idx {
                        match &mut a.content[i] {
                            AssistantContentPart::Text(t) if t.cache.is_none() => {
                                t.cache = Some(hint)
                            }
                            AssistantContentPart::Reasoning(r) if r.cache.is_none() => {
                                r.cache = Some(hint)
                            }
                            AssistantContentPart::Media(m) if m.cache.is_none() => {
                                m.cache = Some(hint)
                            }
                            AssistantContentPart::ToolCall(tc) if tc.cache.is_none() => {
                                tc.cache = Some(hint)
                            }
                            AssistantContentPart::ToolResult(tr) if tr.cache.is_none() => {
                                tr.cache = Some(hint)
                            }
                            _ => {}
                        }
                    }
                }
                Message::Tool(t) => {
                    if let Some(part) = t.content.last_mut()
                        && part.cache.is_none()
                    {
                        part.cache = Some(hint);
                    }
                }
            }
        }
    }
}

/// Default OpenAI native options per model ID (port of `packages/ai/src/providers/openai-options.ts`).
///
/// Sets `store: false` for all models and adds GPT-5 stateless reasoning defaults
/// (`reasoningEffort: "medium"`, `reasoningSummary: "auto"`, `include: ["reasoning.encrypted_content"]`)
/// for `gpt-5*` models other than `gpt-5-chat` and `gpt-5-pro`.
pub fn openai_default_options(model_id: &str) -> NativeOptions {
    let mut map = Map::new();
    map.insert("store".into(), Value::Bool(false));
    let id = model_id.to_ascii_lowercase();
    if id.contains("gpt-5") && !id.contains("gpt-5-chat") && !id.contains("gpt-5-pro") {
        map.insert("reasoningEffort".into(), Value::String("medium".into()));
        map.insert("reasoningSummary".into(), Value::String("auto".into()));
        map.insert(
            "include".into(),
            Value::Array(vec![Value::String("reasoning.encrypted_content".into())]),
        );
    }
    map
}
