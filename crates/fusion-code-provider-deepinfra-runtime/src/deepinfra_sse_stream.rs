use anyhow::Result;
use futures::StreamExt;
use fusion_code_message_types::StreamEvent;
use fusion_code_provider_deepinfra::stream::parse_sse_line;
use reqwest::Response;
use std::collections::HashMap;

#[derive(Default)]
struct ToolCallBuffer {
    id: String,
    name: String,
    arguments: String,
}

pub fn create_deepinfra_stream(
    response: Response,
) -> impl futures::Stream<Item = Result<StreamEvent>> + Send {
    async_stream::try_stream! {
        let mut byte_stream = response.bytes_stream();
        // Keep a raw byte buffer: chunks can split a multi-byte UTF-8
        // character across boundaries, and decoding each chunk independently
        // would corrupt it with U+FFFD replacement chars.
        let mut buffer: Vec<u8> = Vec::new();
        let mut tool_buffers: HashMap<u32, ToolCallBuffer> = HashMap::new();
        let mut in_thinking = false;

        'stream: while let Some(chunk_result) = byte_stream.next().await {
            let bytes = chunk_result?;
            buffer.extend_from_slice(&bytes);

            while let Some(pos) = buffer.iter().position(|b| *b == b'\n') {
                let mut line = String::from_utf8_lossy(&buffer[..pos]).into_owned();
                if line.ends_with('\r') {
                    line.pop();
                }
                buffer.drain(..pos + 1);

                if let Some(parsed) = parse_sse_line(&line) {
                    match parsed {
                        Ok(chunk) => {
                            // Extract usage statistics if present
                            if let Some(ref usage) = chunk.usage {
                                let cached = usage
                                    .prompt_tokens_details
                                    .as_ref()
                                    .and_then(|d| d.cached_tokens);

                                yield StreamEvent::TokenUsage {
                                    input_tokens: usage.prompt_tokens,
                                    output_tokens: usage.completion_tokens,
                                    cache_read_input_tokens: cached,
                                    cache_creation_input_tokens: None,
                                };
                            }

                            for choice in chunk.choices {
                                // 1. Reasoning / thinking content
                                if let Some(ref reasoning) = choice.delta.reasoning_content {
                                    if !reasoning.is_empty() {
                                        if !in_thinking {
                                            in_thinking = true;
                                            yield StreamEvent::ThinkingStart;
                                        }
                                        yield StreamEvent::ThinkingDelta(reasoning.clone());
                                    }
                                }

                                // 2. Text content
                                if let Some(ref text) = choice.delta.content {
                                    if !text.is_empty() {
                                        if in_thinking {
                                            in_thinking = false;
                                            yield StreamEvent::ThinkingEnd;
                                        }
                                        yield StreamEvent::TextDelta(text.clone());
                                    }
                                }

                                // 3. Tool calls
                                if let Some(ref tcs) = choice.delta.tool_calls {
                                    for (i, tc) in tcs.iter().enumerate() {
                                        let idx = tc.index.unwrap_or(i as u32);
                                        let buf = tool_buffers.entry(idx).or_default();
                                        if let Some(ref id) = tc.id {
                                            buf.id = id.clone();
                                        }
                                        if let Some(ref func) = tc.function {
                                            if let Some(ref name) = func.name {
                                                buf.name.push_str(name);
                                            }
                                            if let Some(ref args) = func.arguments {
                                                buf.arguments.push_str(args);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Err(done_or_err) => {
                            if done_or_err == "DONE" {
                                // [DONE] terminates the stream; without this
                                // break the outer loop would keep reading
                                // until EOF or hang on a kept-alive connection.
                                break 'stream;
                            }
                        }
                    }
                }
            }
        }

        if in_thinking {
            yield StreamEvent::ThinkingEnd;
        }

        // Flush tool calls
        for (_idx, buf) in tool_buffers {
            if !buf.name.is_empty() {
                yield StreamEvent::ToolUseStart {
                    id: buf.id,
                    name: buf.name,
                };
                if !buf.arguments.is_empty() {
                    yield StreamEvent::ToolInputDelta(buf.arguments);
                }
                yield StreamEvent::ToolUseEnd;
            }
        }

        yield StreamEvent::MessageEnd { stop_reason: None };
    }
}
