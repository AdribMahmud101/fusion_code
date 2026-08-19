use super::*;
use async_trait::async_trait;
use fusion_code_message_types::{Message, ToolDefinition};
use fusion_code_provider_core::{EventStream, Provider};
use fusion_code_provider_deepinfra::request::{
    DEFAULT_DEEPINFRA_MODEL, DeepInfraChatRequest, StreamOptions, build_chat_messages,
    build_tools_payload,
};
use reqwest::Client;

#[async_trait]
impl Provider for DeepInfraProvider {
    fn name(&self) -> &str {
        "deepinfra"
    }

    fn model(&self) -> String {
        self.model.clone()
    }

    fn fork(&self) -> std::sync::Arc<dyn Provider> {
        std::sync::Arc::new(self.clone())
    }

    fn runtime_display_name(&self) -> String {
        "DeepInfra".to_string()
    }

    fn supports_provider_routing_features(&self) -> bool {
        true
    }

    fn direct_openai_compatible_route_parts(&self) -> Option<(String, String, String)> {
        Some((
            "deepinfra".to_string(),
            self.api_base.clone(),
            self.model.clone(),
        ))
    }

    fn explicit_provider_pin_for_current_model(&self) -> Option<String> {
        Some("DeepInfra".to_string())
    }

    fn maybe_schedule_endpoint_refresh_for_display(
        &self,
        _model: &str,
        _cache_age_secs: Option<u64>,
        _context: &'static str,
    ) -> bool {
        false
    }

    async fn complete(
        &self,
        messages: &[Message],
        tools: &[ToolDefinition],
        system: &str,
        _resume_session_id: Option<&str>,
    ) -> anyhow::Result<EventStream> {
        let api_key = self
            .api_key
            .clone()
            .or_else(get_deepinfra_api_key_from_env)
            .ok_or_else(|| anyhow::anyhow!("DeepInfra API key not configured in environment or config"))?;

        let model = if self.model.is_empty() {
            DEFAULT_DEEPINFRA_MODEL.to_string()
        } else {
            self.model.clone()
        };

        let messages_payload = build_chat_messages(messages, system, true);
        let tools_payload = build_tools_payload(tools);

        let body = DeepInfraChatRequest {
            model: model.clone(),
            messages: messages_payload,
            temperature: self.temperature,
            top_p: self.top_p,
            max_tokens: self.max_tokens.or(Some(4096)),
            stream: true,
            // Required so the final SSE chunk carries usage.cached_tokens —
            // without this the 90 % cache-hit tracking is blind.
            stream_options: StreamOptions { include_usage: true },
            tools: tools_payload,
        };

        let endpoint = format!("{}/chat/completions", self.api_base.trim_end_matches('/'));

        let resp = Client::new()
            .post(&endpoint)
            .header("Authorization", format!("Bearer {api_key}"))
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status();
            let err_text = resp.text().await.unwrap_or_default();
            anyhow::bail!("DeepInfra API call failed (HTTP {status}): {err_text}");
        }

        let stream = deepinfra_sse_stream::create_deepinfra_stream(resp);
        Ok(Box::pin(stream))
    }
}
