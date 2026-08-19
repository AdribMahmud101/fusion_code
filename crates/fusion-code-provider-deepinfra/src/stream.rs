use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepInfraStreamChunk {
    pub id: Option<String>,
    pub object: Option<String>,
    pub created: Option<u64>,
    pub model: Option<String>,
    #[serde(default)]
    pub choices: Vec<DeepInfraStreamChoice>,
    #[serde(default)]
    pub usage: Option<DeepInfraUsage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepInfraStreamChoice {
    pub index: u32,
    #[serde(default)]
    pub delta: DeepInfraStreamDelta,
    pub finish_reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeepInfraStreamDelta {
    pub role: Option<String>,
    pub content: Option<String>,
    pub reasoning_content: Option<String>,
    #[serde(default)]
    pub tool_calls: Option<Vec<DeepInfraStreamToolCall>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepInfraStreamToolCall {
    pub index: Option<u32>,
    pub id: Option<String>,
    pub r#type: Option<String>,
    pub function: Option<DeepInfraStreamFunction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepInfraStreamFunction {
    pub name: Option<String>,
    pub arguments: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PromptTokensDetails {
    pub cached_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeepInfraUsage {
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
    pub estimated_cost: Option<f64>,
    #[serde(default)]
    pub prompt_tokens_details: Option<PromptTokensDetails>,
}

/// Parses an SSE line from DeepInfra endpoint. Returns `None` if line is heartbeat/empty/comments.
/// Returns `Some(Ok(chunk))` for JSON payloads, or `Some(Err(reason))` for `[DONE]` or errors.
pub fn parse_sse_line(line: &str) -> Option<Result<DeepInfraStreamChunk, String>> {
    let line = line.trim();
    if line.is_empty() || line.starts_with(':') {
        return None;
    }

    let payload = line.strip_prefix("data:")?.trim();
    if payload == "[DONE]" {
        return Some(Err("DONE".to_string()));
    }

    match serde_json::from_str::<DeepInfraStreamChunk>(payload) {
        Ok(chunk) => Some(Ok(chunk)),
        Err(err) => Some(Err(format!("Failed to parse DeepInfra SSE JSON: {err}"))),
    }
}
