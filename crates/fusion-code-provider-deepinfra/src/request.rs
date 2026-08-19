use fusion_code_message_types::{ContentBlock, Message, Role, ToolDefinition};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const DEFAULT_DEEPINFRA_API_BASE: &str = "https://api.deepinfra.com/v1/openai";
pub const DEFAULT_DEEPINFRA_MODEL: &str = "deepseek-ai/DeepSeek-V4-Flash-0731";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepInfraMessage {
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamOptions {
    /// Ask DeepInfra to include token-usage (including cached_tokens) in the
    /// final SSE chunk. Required for the 90 % cache-hit tracking to be visible.
    pub include_usage: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepInfraChatRequest {
    pub model: String,
    pub messages: Vec<DeepInfraMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    pub stream: bool,
    /// Always set so we get cached_tokens back in the final usage chunk.
    pub stream_options: StreamOptions,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<Value>>,
}

/// Recursively sort JSON object keys to guarantee byte-for-byte prefix determinism for prompt caching.
pub fn sort_json_keys(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut sorted = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.clone(), sort_json_keys(v));
            }
            let mut new_map = serde_json::Map::new();
            for (k, v) in sorted {
                new_map.insert(k, v);
            }
            Value::Object(new_map)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(sort_json_keys).collect()),
        other => other.clone(),
    }
}

/// Convert fusion_code internal `Message` array into DeepInfra (OpenAI-compatible) message format,
/// strictly preserving prefix invariance across turns for >90% prompt cache hit rates.
pub fn build_chat_messages(
    messages: &[Message],
    system_prompt: &str,
    _allow_reasoning: bool,
) -> Vec<DeepInfraMessage> {
    let mut out = Vec::new();

    // 1. Stable System Anchor at Index 0
    if !system_prompt.trim().is_empty() {
        out.push(DeepInfraMessage {
            role: "system".to_string(),
            content: Some(json!(system_prompt.trim())),
            name: None,
            tool_calls: None,
            tool_call_id: None,
        });
    }

    // 2. Sequential Immutable Messages
    for msg in messages {
        match &msg.role {
            Role::User => {
                let mut text_parts = Vec::new();
                let mut parts = Vec::new();

                for block in &msg.content {
                    match block {
                        ContentBlock::Text { text, .. } => {
                            text_parts.push(text.clone());
                            parts.push(json!({"type": "text", "text": text}));
                        }
                        ContentBlock::Image { media_type, data } => {
                            let data_url = format!("data:{};base64,{}", media_type, data);
                            parts.push(json!({
                                "type": "image_url",
                                "image_url": { "url": data_url }
                            }));
                        }
                        ContentBlock::ToolResult {
                            tool_use_id,
                            content,
                            is_error: _,
                        } => {
                            out.push(DeepInfraMessage {
                                role: "tool".to_string(),
                                content: Some(json!(content)),
                                name: None,
                                tool_calls: None,
                                tool_call_id: Some(tool_use_id.clone()),
                            });
                        }
                        _ => {}
                    }
                }

                if parts.len() == 1 && !text_parts.is_empty() {
                    out.push(DeepInfraMessage {
                        role: "user".to_string(),
                        content: Some(json!(text_parts.join("\n"))),
                        name: None,
                        tool_calls: None,
                        tool_call_id: None,
                    });
                } else if !parts.is_empty() {
                    out.push(DeepInfraMessage {
                        role: "user".to_string(),
                        content: Some(Value::Array(parts)),
                        name: None,
                        tool_calls: None,
                        tool_call_id: None,
                    });
                }
            }
            Role::Assistant => {
                let mut text_parts = Vec::new();
                let mut tool_calls = Vec::new();

                for block in &msg.content {
                    match block {
                        ContentBlock::Text { text, .. } => {
                            text_parts.push(text.clone());
                        }
                        ContentBlock::ToolUse { id, name, input, .. } => {
                            let sorted_input = sort_json_keys(input);
                            tool_calls.push(json!({
                                "id": id,
                                "type": "function",
                                "function": {
                                    "name": name,
                                    "arguments": sorted_input.to_string()
                                }
                            }));
                        }
                        _ => {}
                    }
                }

                let formatted_tool_calls = if !tool_calls.is_empty() {
                    Some(tool_calls)
                } else {
                    None
                };

                let text = text_parts.join("\n");
                let content_val = if text.is_empty() { None } else { Some(json!(text)) };

                out.push(DeepInfraMessage {
                    role: "assistant".to_string(),
                    content: content_val,
                    name: None,
                    tool_calls: formatted_tool_calls,
                    tool_call_id: None,
                });
            }
        }
    }

    out
}

/// Convert fusion_code ToolDefinitions to deterministically sorted OpenAI-style tools payload.
/// Alphabetically sorts tool definitions and normalizes JSON schema key order.
pub fn build_tools_payload(tools: &[ToolDefinition]) -> Option<Vec<Value>> {
    if tools.is_empty() {
        return None;
    }

    let mut sorted_tools = tools.to_vec();
    sorted_tools.sort_by(|a, b| a.name.cmp(&b.name));

    Some(
        sorted_tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": sort_json_keys(&t.input_schema)
                    }
                })
            })
            .collect(),
    )
}
