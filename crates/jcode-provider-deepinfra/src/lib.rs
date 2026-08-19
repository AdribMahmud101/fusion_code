pub mod request;
pub mod stream;

use serde::{Deserialize, Serialize};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

pub const DEFAULT_DEEPINFRA_API_BASE: &str = "https://api.deepinfra.com/v1/openai";
pub const DEFAULT_DEEPINFRA_MODEL: &str = "deepseek-ai/DeepSeek-V4-Flash-0731";
pub const DEFAULT_ENV_FILE: &str = "deepinfra.env";
pub const API_KEY_ENV_VAR: &str = "DEEPINFRA_API_KEY";

pub const DEEPINFRA_FALLBACK_MODELS: &[&str] = &[
    "deepseek-ai/DeepSeek-V4-Flash-0731",
    "deepseek-ai/DeepSeek-V3",
    "deepseek-ai/DeepSeek-R1",
    "Qwen/Qwen2.5-Coder-32B-Instruct",
    "meta-llama/Llama-3.3-70B-Instruct",
];

/// Precise Cost Rates for DeepSeek V4 Flash on DeepInfra (USD per 1M tokens)
pub const DEEPSEEK_V4_FLASH_INPUT_USD_PER_MTOK: f64 = 0.09;
pub const DEEPSEEK_V4_FLASH_OUTPUT_USD_PER_MTOK: f64 = 0.18;
pub const DEEPSEEK_V4_FLASH_CACHED_USD_PER_MTOK: f64 = 0.018;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepInfraModelMetadata {
    pub description: Option<String>,
    pub context_length: Option<u64>,
    pub max_tokens: Option<u64>,
    pub pricing: Option<DeepInfraModelPricing>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepInfraModelPricing {
    pub input_tokens: Option<f64>,
    pub output_tokens: Option<f64>,
    pub cache_read_tokens: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepInfraModelInfo {
    pub id: String,
    pub object: Option<String>,
    pub created: Option<u64>,
    pub owned_by: Option<String>,
    pub metadata: Option<DeepInfraModelMetadata>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepInfraModelsResponse {
    pub data: Vec<DeepInfraModelInfo>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DeepInfraCostEstimate {
    pub total_input_tokens: u64,
    pub cached_input_tokens: u64,
    pub uncached_input_tokens: u64,
    pub output_tokens: u64,
    pub uncached_input_cost_usd: f64,
    pub cached_input_cost_usd: f64,
    pub output_cost_usd: f64,
    pub total_cost_usd: f64,
    pub baseline_cost_without_cache_usd: f64,
    pub savings_usd: f64,
    pub savings_percentage: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct DeepInfraCostEstimator {
    pub input_usd_per_mtok: f64,
    pub output_usd_per_mtok: f64,
    pub cache_read_usd_per_mtok: f64,
}

impl Default for DeepInfraCostEstimator {
    fn default() -> Self {
        Self::deepseek_v4_flash()
    }
}

impl DeepInfraCostEstimator {
    pub const fn deepseek_v4_flash() -> Self {
        Self {
            input_usd_per_mtok: DEEPSEEK_V4_FLASH_INPUT_USD_PER_MTOK,
            output_usd_per_mtok: DEEPSEEK_V4_FLASH_OUTPUT_USD_PER_MTOK,
            cache_read_usd_per_mtok: DEEPSEEK_V4_FLASH_CACHED_USD_PER_MTOK,
        }
    }

    pub fn new(input_usd_per_mtok: f64, output_usd_per_mtok: f64, cache_read_usd_per_mtok: f64) -> Self {
        Self {
            input_usd_per_mtok,
            output_usd_per_mtok,
            cache_read_usd_per_mtok,
        }
    }

    pub fn estimate(&self, total_input: u64, cached_input: u64, output: u64) -> DeepInfraCostEstimate {
        let cached_input = cached_input.min(total_input);
        let uncached_input = total_input - cached_input;

        let uncached_input_cost_usd = (uncached_input as f64) * (self.input_usd_per_mtok / 1_000_000.0);
        let cached_input_cost_usd = (cached_input as f64) * (self.cache_read_usd_per_mtok / 1_000_000.0);
        let output_cost_usd = (output as f64) * (self.output_usd_per_mtok / 1_000_000.0);

        let total_cost_usd = uncached_input_cost_usd + cached_input_cost_usd + output_cost_usd;
        let baseline_cost_without_cache_usd =
            (total_input as f64) * (self.input_usd_per_mtok / 1_000_000.0) + output_cost_usd;
        
        let savings_usd = (baseline_cost_without_cache_usd - total_cost_usd).max(0.0);
        let savings_percentage = if baseline_cost_without_cache_usd > 0.0 {
            (savings_usd / baseline_cost_without_cache_usd) * 100.0
        } else {
            0.0
        };

        DeepInfraCostEstimate {
            total_input_tokens: total_input,
            cached_input_tokens: cached_input,
            uncached_input_tokens: uncached_input,
            output_tokens: output,
            uncached_input_cost_usd,
            cached_input_cost_usd,
            output_cost_usd,
            total_cost_usd,
            baseline_cost_without_cache_usd,
            savings_usd,
            savings_percentage,
        }
    }
}

/// In-memory cache for DeepInfra catalog
static CATALOG_CACHE: LazyLock<Mutex<Option<(Instant, Vec<DeepInfraModelInfo>)>>> =
    LazyLock::new(|| Mutex::new(None));

pub async fn fetch_deepinfra_models(
    api_key: Option<&str>,
    api_base: Option<&str>,
) -> anyhow::Result<Vec<DeepInfraModelInfo>> {
    let base = api_base.unwrap_or(DEFAULT_DEEPINFRA_API_BASE);
    let url = format!("{}/models", base.trim_end_matches('/'));

    let mut req = reqwest::Client::new().get(&url);
    if let Some(key) = api_key {
        if !key.is_empty() {
            req = req.header("Authorization", format!("Bearer {key}"));
        }
    }

    let resp = req.send().await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!("DeepInfra models API error (HTTP {status}): {text}");
    }

    let parsed: DeepInfraModelsResponse = resp.json().await?;
    
    // Update memory cache
    if let Ok(mut cache) = CATALOG_CACHE.lock() {
        *cache = Some((Instant::now(), parsed.data.clone()));
    }

    Ok(parsed.data)
}

pub fn cached_deepinfra_models() -> Option<Vec<DeepInfraModelInfo>> {
    if let Ok(cache) = CATALOG_CACHE.lock() {
        if let Some((inserted, ref models)) = *cache {
            if inserted.elapsed().as_secs() < 3600 {
                return Some(models.clone());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deepinfra_cost_estimator_precision() {
        let estimator = DeepInfraCostEstimator::deepseek_v4_flash();
        // Test 1,000,000 uncached input, 0 cached, 1,000,000 output
        let est1 = estimator.estimate(1_000_000, 0, 1_000_000);
        assert_eq!(est1.uncached_input_cost_usd, 0.09);
        assert_eq!(est1.output_cost_usd, 0.18);
        assert_eq!(est1.total_cost_usd, 0.27);
        assert_eq!(est1.savings_usd, 0.0);

        // Test 2,500 total input, 2,304 cached input (92.16% cache hit rate), 500 output tokens
        let est2 = estimator.estimate(2500, 2304, 500);
        assert_eq!(est2.uncached_input_tokens, 196);
        assert_eq!(est2.cached_input_tokens, 2304);
        
        let expected_uncached = 196.0 * (0.09 / 1_000_000.0);
        let expected_cached = 2304.0 * (0.018 / 1_000_000.0);
        let expected_output = 500.0 * (0.18 / 1_000_000.0);
        let expected_total = expected_uncached + expected_cached + expected_output;

        assert!((est2.total_cost_usd - expected_total).abs() < 1e-12);
        assert!(est2.savings_usd > 0.0);
        println!("Cost estimate for 2,500 tokens (2,304 cached): ${:.8} USD (Savings: ${:.8} USD / {:.2}%)", 
                 est2.total_cost_usd, est2.savings_usd, est2.savings_percentage);
    }
}
