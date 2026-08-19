use super::*;
use futures::StreamExt;
use fusion_code_message_types::{Message, StreamEvent, ToolDefinition};
use fusion_code_provider_core::Provider;
use fusion_code_provider_deepinfra::request::{build_tools_payload, sort_json_keys};
use fusion_code_provider_deepinfra::stream::parse_sse_line;
use serde_json::json;

#[test]
fn test_deterministic_tool_serialization() {
    let unsorted_schema = json!({
        "z_field": 100,
        "a_field": "hello",
        "nested": {
            "b_sub": true,
            "a_sub": "world"
        }
    });

    let sorted_val = sort_json_keys(&unsorted_schema);
    let json_str = serde_json::to_string(&sorted_val).unwrap();

    // Verify alphabetical key order in JSON string output
    let a_pos = json_str.find("a_field").unwrap();
    let z_pos = json_str.find("z_field").unwrap();
    assert!(a_pos < z_pos, "Keys must be serialized in sorted alphabetical order");

    let tools = vec![
        ToolDefinition {
            name: "zeta_tool".to_string(),
            description: "Zeta tool".to_string(),
            input_schema: unsorted_schema.clone(),
        },
        ToolDefinition {
            name: "alpha_tool".to_string(),
            description: "Alpha tool".to_string(),
            input_schema: unsorted_schema,
        },
    ];

    let payload = build_tools_payload(&tools).unwrap();
    assert_eq!(payload.len(), 2);
    assert_eq!(payload[0]["function"]["name"], "alpha_tool");
    assert_eq!(payload[1]["function"]["name"], "zeta_tool");
}

#[test]
fn test_parse_sse_line_with_cached_tokens() {
    let raw_line = r#"data: {"id":"123","choices":[{"index":0,"delta":{"content":"Hi"}}],"usage":{"prompt_tokens":1500,"completion_tokens":10,"prompt_tokens_details":{"cached_tokens":1024}}}"#;
    let parsed = parse_sse_line(raw_line);
    assert!(parsed.is_some());
    let res = parsed.unwrap().unwrap();
    assert_eq!(res.id.as_deref(), Some("123"));
    let usage = res.usage.unwrap();
    assert_eq!(usage.prompt_tokens, Some(1500));
    assert_eq!(
        usage.prompt_tokens_details.unwrap().cached_tokens,
        Some(1024)
    );
}

#[test]
fn test_get_deepinfra_api_key_from_env_or_config() {
    // Never assert a specific key value (CI-safe). The key is loaded from
    // DEEPINFRA_API_KEY or ~/.config/fusion_code/deepinfra.env; when neither exists
    // the loader must return None rather than panic.
    let key = get_deepinfra_api_key_from_env();
    if key.is_none() {
        eprintln!("no DeepInfra API key configured; skipping key-presence assertion");
    }
}

#[tokio::test]
#[ignore = "live DeepInfra API call; run with --ignored and DEEPINFRA_API_KEY set"]
async fn live_test_fetch_deepinfra_models() {
    let provider = DeepInfraProvider::new().expect("provider init");
    let models = provider
        .fetch_models()
        .await
        .expect("fetching live DeepInfra models should succeed");

    assert!(
        !models.is_empty(),
        "DeepInfra model catalog should return models"
    );
    println!("Fetched {} live DeepInfra models", models.len());
}

#[tokio::test]
#[ignore = "live DeepInfra API call; run with --ignored and DEEPINFRA_API_KEY set"]
async fn live_test_deepinfra_prompt_cache_hit_rate() {
    let provider = DeepInfraProvider::new()
        .expect("provider init")
        .with_model("deepseek-ai/DeepSeek-V4-Flash-0731");

    // Construct a stable 2400+ token system prompt prefix
    let stable_prefix = format!(
        "SYSTEM PROMPT / STABLE AGENT INSTRUCTIONS:\n{}\nREPOS/ENVIRONMENT CONTEXT:\n{}",
        "You are an expert AI software engineer in fusion_code with Stark-level prompt cache optimizations.\n".repeat(100),
        "fn example_code_block() { println!(\"stable code snippet\"); }\n".repeat(50)
    );

    let mut history = vec![Message::user("Turn 1: Respond with 'OK'")];

    // Turn 1
    let mut stream1 = provider
        .complete(&history, &[], &stable_prefix, None)
        .await
        .expect("Turn 1 stream init");

    let mut turn1_text = String::new();
    let mut turn1_cached_tokens = 0u64;
    let mut turn1_prompt_tokens = 0u64;

    while let Some(event) = stream1.next().await {
        if let Ok(ev) = event {
            match ev {
                StreamEvent::TextDelta(d) => turn1_text.push_str(&d),
                StreamEvent::TokenUsage {
                    input_tokens,
                    cache_read_input_tokens,
                    ..
                } => {
                    if let Some(pt) = input_tokens {
                        turn1_prompt_tokens = pt;
                    }
                    if let Some(ct) = cache_read_input_tokens {
                        turn1_cached_tokens = ct;
                    }
                }
                _ => {}
            }
        }
    }

    assert!(!turn1_text.is_empty(), "Turn 1 output must not be empty");
    println!(
        "Turn 1 prompt_tokens={}, cached_tokens={}",
        turn1_prompt_tokens, turn1_cached_tokens
    );

    // Turn 2: Append Assistant response & User request 2 while preserving identical prefix
    history.push(Message::assistant_text(turn1_text.trim()));
    history.push(Message::user("Turn 2: Respond with 'OK' again"));

    let mut stream2 = provider
        .complete(&history, &[], &stable_prefix, None)
        .await
        .expect("Turn 2 stream init");

    let mut turn2_text = String::new();
    let mut turn2_cached_tokens = 0u64;
    let mut turn2_prompt_tokens = 0u64;

    while let Some(event) = stream2.next().await {
        if let Ok(ev) = event {
            match ev {
                StreamEvent::TextDelta(d) => turn2_text.push_str(&d),
                StreamEvent::TokenUsage {
                    input_tokens,
                    cache_read_input_tokens,
                    ..
                } => {
                    if let Some(pt) = input_tokens {
                        turn2_prompt_tokens = pt;
                    }
                    if let Some(ct) = cache_read_input_tokens {
                        turn2_cached_tokens = ct;
                    }
                }
                _ => {}
            }
        }
    }

    assert!(!turn2_text.is_empty(), "Turn 2 output must not be empty");

    let prefix_hit_rate = if turn1_prompt_tokens > 0 {
        (turn2_cached_tokens as f64 / turn1_prompt_tokens as f64) * 100.0
    } else {
        0.0
    };

    let total_hit_rate = if turn2_prompt_tokens > 0 {
        (turn2_cached_tokens as f64 / turn2_prompt_tokens as f64) * 100.0
    } else {
        0.0
    };

    println!(
        "Turn 2 prompt_tokens={}, cached_tokens={} (Prefix Hit Rate: {:.2}%, Total Hit Rate: {:.2}%)",
        turn2_prompt_tokens, turn2_cached_tokens, prefix_hit_rate, total_hit_rate
    );

    assert!(
        turn2_cached_tokens > 0,
        "DeepInfra prompt cache must hit on Turn 2"
    );
    assert!(
        prefix_hit_rate >= 80.0,
        "Prefix cache hit rate on Turn 2 must be >= 80% (achieved {:.2}%)",
        prefix_hit_rate
    );
}
