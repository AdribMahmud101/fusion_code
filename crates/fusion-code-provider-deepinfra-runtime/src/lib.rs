pub mod deepinfra_provider_impl;
pub mod deepinfra_sse_stream;

#[cfg(test)]
mod deepinfra_tests;

use fusion_code_provider_deepinfra::{
    API_KEY_ENV_VAR, DEFAULT_DEEPINFRA_API_BASE, DEFAULT_DEEPINFRA_MODEL, DEFAULT_ENV_FILE,
    DeepInfraModelInfo, fetch_deepinfra_models,
};

#[derive(Debug, Clone)]
pub struct DeepInfraProvider {
    pub api_key: Option<String>,
    pub api_base: String,
    pub model: String,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub max_tokens: Option<u32>,
}

impl Default for DeepInfraProvider {
    fn default() -> Self {
        Self {
            api_key: get_deepinfra_api_key_from_env(),
            api_base: DEFAULT_DEEPINFRA_API_BASE.to_string(),
            model: DEFAULT_DEEPINFRA_MODEL.to_string(),
            temperature: None,
            top_p: None,
            max_tokens: Some(4096),
        }
    }
}

impl DeepInfraProvider {
    pub fn new() -> anyhow::Result<Self> {
        let api_key = get_deepinfra_api_key_from_env();
        Ok(Self {
            api_key,
            api_base: DEFAULT_DEEPINFRA_API_BASE.to_string(),
            model: DEFAULT_DEEPINFRA_MODEL.to_string(),
            temperature: None,
            top_p: None,
            max_tokens: Some(4096),
        })
    }

    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = model.into();
        self
    }

    pub fn with_api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = Some(api_key.into());
        self
    }

    pub fn with_api_base(mut self, api_base: impl Into<String>) -> Self {
        self.api_base = api_base.into();
        self
    }

    pub fn has_credentials() -> bool {
        get_deepinfra_api_key_from_env().is_some()
    }

    pub async fn fetch_models(&self) -> anyhow::Result<Vec<DeepInfraModelInfo>> {
        fetch_deepinfra_models(self.api_key.as_deref(), Some(&self.api_base)).await
    }
}

/// Retrieve the DeepInfra API key from environment variable or `deepinfra.env` config file.
pub fn get_deepinfra_api_key_from_env() -> Option<String> {
    if let Ok(key) = std::env::var(API_KEY_ENV_VAR) {
        if !key.trim().is_empty() {
            return Some(key.trim().to_string());
        }
    }

    // Try loading from ~/.config/fusion_code/deepinfra.env or $FUSION_CODE_HOME/config/fusion_code/deepinfra.env
    if let Ok(config_dir) = fusion_code_base::storage::app_config_dir() {
        let env_file = config_dir.join(DEFAULT_ENV_FILE);
        if env_file.exists() {
            if let Ok(content) = std::fs::read_to_string(&env_file) {
                for line in content.lines() {
                    let line = line.trim();
                    if line.starts_with('#') || line.is_empty() {
                        continue;
                    }
                    if let Some(val) = line.strip_prefix(&format!("{API_KEY_ENV_VAR}=")) {
                        let trimmed = val.trim().trim_matches('"').trim_matches('\'');
                        if !trimmed.is_empty() {
                            return Some(trimmed.to_string());
                        }
                    } else if !line.contains('=') && !line.is_empty() {
                        // Plain raw key file
                        return Some(line.to_string());
                    }
                }
            }
        }
    }

    None
}
