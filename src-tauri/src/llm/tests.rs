//! Tests of the multi-provider layer (S28): presets, pricing, capabilities, the
//! OpenAI-compatible provider and the settings-driven router.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::capabilities::vision_support;
use super::configured::{ConfiguredProvider, KeySource};
use super::openai::*;
use super::presets::*;
use super::pricing::*;
use super::testing::*;
use super::*;
use crate::storage::{open_memory, SettingsRepo};

// ------------------------------------------------------------------ presets

#[test]
fn the_presets_cover_every_requested_provider() {
    let ids: Vec<&str> = PRESETS.iter().map(|p| p.id).collect();
    assert_eq!(
        ids,
        [
            "anthropic",
            "openai",
            "gemini",
            "openrouter",
            "groq",
            "mistral",
            "deepseek",
            "xai",
            "ollama",
            "lmstudio",
            "custom"
        ]
    );
    for p in PRESETS {
        assert!(!p.name.is_empty(), "{}", p.id);
        assert_eq!(p.needs_key, !p.local && p.id != "custom", "{}", p.id);
    }
    assert_eq!(
        preset("gemini").unwrap().base_url,
        "https://generativelanguage.googleapis.com/v1beta/openai"
    );
    assert_eq!(
        preset("ollama").unwrap().base_url,
        "http://localhost:11434/v1"
    );
    assert_eq!(
        preset("lmstudio").unwrap().base_url,
        "http://localhost:1234/v1"
    );
    assert!(preset("ollama").unwrap().local && preset("lmstudio").unwrap().local);
    assert!(preset("nope").is_none());
}

#[test]
fn every_preset_base_url_obeys_the_url_rules() {
    for p in PRESETS.iter().filter(|p| !p.base_url.is_empty()) {
        assert_eq!(
            validate_base_url(p.base_url).as_deref(),
            Ok(p.base_url),
            "{}",
            p.id
        );
        assert_eq!(p.base_url.starts_with("http://"), p.local, "{}", p.id);
        assert!(
            p.docs_url.starts_with("https://") || p.docs_url.is_empty(),
            "{}",
            p.id
        );
    }
}

#[test]
fn base_urls_are_https_except_localhost_and_never_carry_credentials() {
    assert_eq!(
        validate_base_url(" https://api.example.com/v1/ ").unwrap(),
        "https://api.example.com/v1"
    );
    assert_eq!(
        validate_base_url("http://localhost:11434/v1").unwrap(),
        "http://localhost:11434/v1"
    );
    assert_eq!(
        validate_base_url("http://127.0.0.1:8080").unwrap(),
        "http://127.0.0.1:8080"
    );
    assert!(is_local_url("http://localhost:1/v1") && is_local_url("http://127.0.0.1:9"));
    assert!(!is_local_url("https://api.example.com"));
    for bad in [
        "",
        "api.example.com/v1",
        "http://api.example.com/v1",
        "http://localhost.evil.com/v1",
        "http://127.0.0.1.evil.com/v1",
        "ftp://localhost/v1",
        "https://user:secret@api.example.com/v1",
        "https://user@api.example.com/v1",
        "http://:pw@localhost:11434/v1",
        "https://api.example.com/v1?key=abc",
        "https://api.example.com/v1#frag",
        "https://",
    ] {
        assert!(validate_base_url(bad).is_err(), "{bad}");
    }
    let e = validate_base_url("https://u:p@api.example.com").unwrap_err();
    assert!(!e.contains("secret") && !e.contains(":p@"), "{e}");
}

// ------------------------------------------------------------------ pricing

fn price(i: f64, o: f64) -> Price {
    Price {
        input_per_mtok: i,
        output_per_mtok: o,
    }
}

#[test]
fn price_resolution_order_is_override_then_live_then_table_then_default() {
    let m = "claude-sonnet-5-6";
    assert_eq!(
        resolve(m, Some(price(1.0, 2.0)), Some(price(3.0, 4.0)), false),
        (price(1.0, 2.0), PriceSource::Override)
    );
    assert_eq!(
        resolve(m, None, Some(price(3.0, 4.0)), false),
        (price(3.0, 4.0), PriceSource::Live)
    );
    assert_eq!(
        resolve(m, None, None, false),
        (price(2.0, 10.0), PriceSource::Table)
    );
    assert_eq!(
        resolve("modelo-raro", None, None, false),
        (price(15.0, 75.0), PriceSource::Default)
    );
    assert_eq!(DEFAULT_PRICE, price(15.0, 75.0));
}

#[test]
fn local_models_cost_nothing_unless_the_user_sets_a_price() {
    assert_eq!(
        resolve("llama3.2", None, None, true),
        (price(0.0, 0.0), PriceSource::Local)
    );
    assert_eq!(
        resolve("llama3.2", Some(price(1.0, 1.0)), None, true),
        (price(1.0, 1.0), PriceSource::Override)
    );
}

#[test]
fn the_table_prices_well_known_models_and_ignores_the_models_prefix() {
    assert_eq!(table_price("gpt-4.1"), Some(price(2.0, 8.0)));
    assert_eq!(table_price("gpt-4o-mini"), Some(price(0.15, 0.60)));
    assert_eq!(
        table_price("models/gemini-3-flash-preview"),
        Some(price(0.50, 3.0))
    );
    assert_eq!(table_price("deepseek-flash"), Some(price(0.30, 1.20)));
    assert_eq!(table_price("claude-haiku-5-5"), Some(price(0.10, 0.50)));
    assert_eq!(table_price("llama-3.3-70b"), None);
}

#[test]
fn cost_uses_the_resolved_price_and_the_conservative_default() {
    let u = LlmUsage {
        input_tokens: 1_000_000,
        output_tokens: 1_000_000,
        ..Default::default()
    };
    assert!((cost_with(price(1.0, 2.0), &u) - 3.0).abs() < 1e-9);
    assert!((cost_usd("modelo-raro", &u) - 90.0).abs() < 1e-9);
    assert_eq!(price_per_mtok("modelo-raro"), (15.0, 75.0));
}

// ------------------------------------------------------------- capabilities

#[test]
fn vision_support_is_known_for_common_models_and_unknown_otherwise() {
    assert_eq!(vision_support("anthropic", "claude-sonnet-5-6"), Some(true));
    assert_eq!(vision_support("openai", "gpt-4o"), Some(true));
    assert_eq!(vision_support("openai", "gpt-3.5-turbo"), Some(false));
    assert_eq!(
        vision_support("gemini", "gemini-3-flash-preview"),
        Some(true)
    );
    assert_eq!(vision_support("deepseek", "deepseek-v4-pro"), Some(false));
    assert_eq!(vision_support("deepseek", "deepseek-flash"), Some(true));
    assert_eq!(vision_support("ollama", "llava:13b"), Some(true));
    assert_eq!(vision_support("ollama", "llama3.2-vision"), Some(true));
    assert_eq!(vision_support("ollama", "deepseek-r1:8b"), Some(false));
    assert_eq!(vision_support("ollama", "algo-nuevo"), None);
    assert_eq!(vision_support("custom", "algo-nuevo"), None);
}

// ------------------------------------------------------------- request body

fn cfg() -> OpenAiConfig {
    OpenAiConfig {
        id: "openai".into(),
        label: "OpenAI".into(),
        base_url: "https://api.openai.com/v1".into(),
        max_tokens_field: "max_completion_tokens",
        short_ids: false,
        local: false,
        needs_key: true,
    }
}

fn tool_spec() -> LlmToolSpec {
    LlmToolSpec {
        name: "file_read".into(),
        description: "Lee un archivo".into(),
        input_schema: json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
    }
}

fn req_with(messages: Vec<LlmMessage>) -> LlmRequest {
    LlmRequest {
        model: "gpt-4.1".into(),
        system: "Eres Farrx".into(),
        messages,
        tools: vec![tool_spec()],
        max_tokens: 4096,
    }
}

fn assistant_tool_call(id: &str) -> LlmMessage {
    LlmMessage {
        role: LlmRole::Assistant,
        content: vec![
            LlmContentBlock::Text {
                text: "Voy a leerlo".into(),
            },
            LlmContentBlock::ToolUse {
                id: id.into(),
                name: "file_read".into(),
                input: json!({"path":"C:\\a.txt"}),
            },
        ],
    }
}

#[test]
fn body_has_system_first_tools_stream_and_usage_options() {
    let b = build_body(&req_with(vec![LlmMessage::user_text("hola")]), &cfg(), true);
    assert_eq!(b["model"], "gpt-4.1");
    assert_eq!(b["stream"], true);
    assert_eq!(b["stream_options"], json!({"include_usage": true}));
    assert_eq!(b["max_completion_tokens"], 4096);
    assert!(b.get("max_tokens").is_none());
    assert_eq!(
        b["messages"][0],
        json!({"role":"system","content":"Eres Farrx"})
    );
    assert_eq!(b["messages"][1], json!({"role":"user","content":"hola"}));
    assert_eq!(
        b["tools"][0],
        json!({"type":"function","function":{
            "name":"file_read","description":"Lee un archivo",
            "parameters":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}}})
    );
    let b = build_body(
        &req_with(vec![LlmMessage::user_text("hola")]),
        &OpenAiConfig {
            max_tokens_field: "max_tokens",
            ..cfg()
        },
        false,
    );
    assert!(b.get("stream_options").is_none());
    assert_eq!(b["max_tokens"], 4096);
    assert!(b.get("max_completion_tokens").is_none());
    let mut no_tools = req_with(vec![LlmMessage::user_text("hola")]);
    no_tools.tools.clear();
    assert!(build_body(&no_tools, &cfg(), true).get("tools").is_none());
}

#[test]
fn assistant_tool_use_becomes_tool_calls_with_json_string_arguments() {
    let b = build_body(
        &req_with(vec![
            LlmMessage::user_text("lee"),
            assistant_tool_call("call_1"),
        ]),
        &cfg(),
        true,
    );
    let m = &b["messages"][2];
    assert_eq!(m["role"], "assistant");
    assert_eq!(m["content"], "Voy a leerlo");
    assert_eq!(m["tool_calls"][0]["id"], "call_1");
    assert_eq!(m["tool_calls"][0]["type"], "function");
    assert_eq!(m["tool_calls"][0]["function"]["name"], "file_read");
    let args = m["tool_calls"][0]["function"]["arguments"]
        .as_str()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(args).unwrap(),
        json!({"path":"C:\\a.txt"})
    );
}

#[test]
fn tool_results_become_tool_messages_and_errors_are_flagged() {
    let user = LlmMessage {
        role: LlmRole::User,
        content: vec![
            LlmContentBlock::ToolResult {
                tool_use_id: "call_1".into(),
                content: "contenido".into(),
                is_error: false,
            },
            LlmContentBlock::ToolResult {
                tool_use_id: "call_2".into(),
                content: "no existe".into(),
                is_error: true,
            },
        ],
    };
    let b = build_body(
        &req_with(vec![
            LlmMessage::user_text("x"),
            assistant_tool_call("call_1"),
            user,
        ]),
        &cfg(),
        true,
    );
    let msgs = b["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 5);
    assert_eq!(
        msgs[3],
        json!({"role":"tool","tool_call_id":"call_1","content":"contenido"})
    );
    assert_eq!(msgs[4]["role"], "tool");
    assert_eq!(msgs[4]["tool_call_id"], "call_2");
    assert!(
        msgs[4]["content"].as_str().unwrap().starts_with("ERROR"),
        "{}",
        msgs[4]
    );
}

#[test]
fn images_after_a_tool_result_go_in_a_user_message_right_after_the_tool_messages() {
    let user = LlmMessage {
        role: LlmRole::User,
        content: vec![
            LlmContentBlock::ToolResult {
                tool_use_id: "call_1".into(),
                content: "Captura adjunta".into(),
                is_error: false,
            },
            LlmContentBlock::Image {
                media_type: "image/png".into(),
                data_base64: "QUJD".into(),
            },
        ],
    };
    let b = build_body(
        &req_with(vec![
            LlmMessage::user_text("x"),
            assistant_tool_call("call_1"),
            user,
        ]),
        &cfg(),
        true,
    );
    let msgs = b["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 5);
    assert_eq!(
        msgs[3],
        json!({"role":"tool","tool_call_id":"call_1","content":"Captura adjunta"})
    );
    assert_eq!(msgs[4]["role"], "user");
    let parts = msgs[4]["content"].as_array().unwrap();
    assert_eq!(parts[0]["type"], "text");
    assert_eq!(
        parts[1],
        json!({"type":"image_url","image_url":{"url":"data:image/png;base64,QUJD"}})
    );
    // The tool message itself never carries the image.
    assert!(!msgs[3].to_string().contains("QUJD"));
}

#[test]
fn several_tool_results_stay_contiguous_before_the_image_message() {
    let user = LlmMessage {
        role: LlmRole::User,
        content: vec![
            LlmContentBlock::ToolResult {
                tool_use_id: "a".into(),
                content: "1".into(),
                is_error: false,
            },
            LlmContentBlock::Image {
                media_type: "image/png".into(),
                data_base64: "QQ==".into(),
            },
            LlmContentBlock::ToolResult {
                tool_use_id: "b".into(),
                content: "2".into(),
                is_error: false,
            },
        ],
    };
    let b = build_body(&req_with(vec![user]), &cfg(), true);
    let roles: Vec<&str> = b["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["system", "tool", "tool", "user"]);
}

#[test]
fn a_plain_user_image_is_a_multipart_user_message() {
    let user = LlmMessage {
        role: LlmRole::User,
        content: vec![
            LlmContentBlock::Text {
                text: "mira".into(),
            },
            LlmContentBlock::Image {
                media_type: "image/jpeg".into(),
                data_base64: "QQ==".into(),
            },
        ],
    };
    let b = build_body(&req_with(vec![user]), &cfg(), true);
    let parts = &b["messages"][1]["content"];
    assert_eq!(parts[0], json!({"type":"text","text":"mira"}));
    assert_eq!(parts[1]["image_url"]["url"], "data:image/jpeg;base64,QQ==");
}

#[test]
fn tool_call_ids_are_normalized_consistently_for_strict_providers() {
    let strict = OpenAiConfig {
        short_ids: true,
        ..cfg()
    };
    let user = LlmMessage {
        role: LlmRole::User,
        content: vec![LlmContentBlock::ToolResult {
            tool_use_id: "toolu_01ABCDEFGHIJKLMNOPQRSTUV".into(),
            content: "ok".into(),
            is_error: false,
        }],
    };
    let b = build_body(
        &req_with(vec![
            assistant_tool_call("toolu_01ABCDEFGHIJKLMNOPQRSTUV"),
            user,
        ]),
        &strict,
        true,
    );
    let call_id = b["messages"][1]["tool_calls"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(call_id.len(), 9);
    assert!(call_id.chars().all(|c| c.is_ascii_alphanumeric()));
    assert_eq!(b["messages"][2]["tool_call_id"], call_id.as_str());
    // Already valid ids are kept.
    let b = build_body(
        &req_with(vec![assistant_tool_call("abc123XYZ")]),
        &strict,
        true,
    );
    assert_eq!(b["messages"][1]["tool_calls"][0]["id"], "abc123XYZ");
}

// -------------------------------------------------------------- stream parse

fn run(chunks: &[&str]) -> (Result<LlmResponse, LlmError>, String, bool) {
    let text = Mutex::new(String::new());
    let on_text = |s: &str| text.lock().unwrap().push_str(s);
    let mut acc = OpenAiAccumulator::new("OpenAI");
    for c in chunks {
        if let Err(e) = acc.handle(c, &on_text) {
            return (Err(e), text.into_inner().unwrap(), acc.usage_seen());
        }
    }
    let seen = acc.usage_seen();
    (acc.finish(), text.into_inner().unwrap(), seen)
}

#[test]
fn text_deltas_stream_and_the_usage_chunk_is_read() {
    let (r, text, seen) = run(&[
        r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":""}}]}"#,
        r#"{"choices":[{"index":0,"delta":{"content":"Ho"}}]}"#,
        r#"{"choices":[{"index":0,"delta":{"content":"la"}}]}"#,
        r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":4,"total_tokens":16,"prompt_tokens_details":{"cached_tokens":5}}}"#,
        "[DONE]",
    ]);
    let r = r.unwrap();
    assert_eq!(text, "Hola");
    assert_eq!(
        r.content,
        vec![LlmContentBlock::Text {
            text: "Hola".into()
        }]
    );
    assert_eq!(r.stop_reason, LlmStopReason::EndTurn);
    // Cached prompt tokens are billed as normal input (conservative).
    assert_eq!(
        (
            r.usage.input_tokens,
            r.usage.output_tokens,
            r.usage.cache_read_tokens
        ),
        (12, 4, 0)
    );
    assert!(!r.usage.estimated);
    assert!(seen);
}

#[test]
fn multiple_tool_calls_split_across_chunks_are_accumulated_by_index() {
    let (r, text, _) = run(&[
        r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":null,"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"file_read","arguments":""}}]}}]}"#,
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"pa"}}]}}]}"#,
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":1,"id":"call_b","type":"function","function":{"name":"plan_set","arguments":"{\"steps\":"}}]}}]}"#,
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"th\":\"a.txt\"}"}}]}}]}"#,
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":1,"function":{"arguments":"[\"x\"]}"}}]}}]}"#,
        r#"{"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}"#,
        "[DONE]",
    ]);
    let r = r.unwrap();
    assert_eq!(text, "");
    assert_eq!(
        r.content,
        vec![
            LlmContentBlock::ToolUse {
                id: "call_a".into(),
                name: "file_read".into(),
                input: json!({"path":"a.txt"})
            },
            LlmContentBlock::ToolUse {
                id: "call_b".into(),
                name: "plan_set".into(),
                input: json!({"steps":["x"]})
            },
        ]
    );
    assert_eq!(r.stop_reason, LlmStopReason::ToolUse);
}

#[test]
fn parallel_calls_without_an_index_are_told_apart_by_id() {
    let (r, _, _) = run(&[
        r#"{"choices":[{"delta":{"tool_calls":[{"id":"c1","function":{"name":"a","arguments":"{}"}}]}}]}"#,
        r#"{"choices":[{"delta":{"tool_calls":[{"id":"c2","function":{"name":"b","arguments":"{\"x\":1}"}}]}}]}"#,
        r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
        "[DONE]",
    ]);
    let r = r.unwrap();
    let names: Vec<_> = r
        .content
        .iter()
        .map(|b| match b {
            LlmContentBlock::ToolUse { id, name, input } => {
                (id.clone(), name.clone(), input.clone())
            }
            _ => panic!(),
        })
        .collect();
    assert_eq!(
        names,
        [
            ("c1".into(), "a".into(), json!({})),
            ("c2".into(), "b".into(), json!({"x":1}))
        ]
    );
    // Some servers say "stop" even when they call tools.
    assert_eq!(r.stop_reason, LlmStopReason::ToolUse);
}

#[test]
fn a_call_without_id_gets_a_generated_one_and_empty_arguments_are_an_empty_object() {
    let (r, _, _) = run(&[
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"","function":{"name":"plan_set","arguments":""}}]}}]}"#,
        r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        "[DONE]",
    ]);
    match &r.unwrap().content[0] {
        LlmContentBlock::ToolUse { id, input, .. } => {
            assert!(!id.is_empty());
            assert_eq!(input, &json!({}));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn finish_reasons_map_to_stop_reasons() {
    for (fr, want) in [
        ("stop", LlmStopReason::EndTurn),
        ("tool_calls", LlmStopReason::EndTurn), // no call was made: nothing to run
        ("length", LlmStopReason::MaxTokens),
        ("content_filter", LlmStopReason::Refusal),
        ("raro", LlmStopReason::Other),
    ] {
        let chunk =
            format!(r#"{{"choices":[{{"delta":{{"content":"x"}},"finish_reason":"{fr}"}}]}}"#);
        let (r, _, _) = run(&[&chunk, "[DONE]"]);
        let got = r.unwrap().stop_reason;
        // "tool_calls" without calls is reported as the neutral end of turn.
        assert_eq!(got, want, "{fr}");
    }
}

#[test]
fn a_stream_without_done_but_with_a_finish_reason_is_complete() {
    let (r, _, _) = run(&[r#"{"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}"#]);
    assert_eq!(
        r.unwrap().content,
        vec![LlmContentBlock::Text { text: "ok".into() }]
    );
}

#[test]
fn a_stream_cut_before_finishing_is_a_retryable_error() {
    let (r, _, _) = run(&[r#"{"choices":[{"delta":{"content":"ho"}}]}"#]);
    let e = r.unwrap_err();
    assert!(e.retryable, "{e}");
}

#[test]
fn usage_missing_is_reported_so_it_can_be_estimated() {
    let (r, _, seen) = run(&[
        r#"{"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}"#,
        "[DONE]",
    ]);
    assert!(!seen);
    assert_eq!(r.unwrap().usage, LlmUsage::default());
}

#[test]
fn estimated_usage_is_marked_and_grows_with_the_request() {
    let small = estimate_usage(
        &req_with(vec![LlmMessage::user_text("hola")]),
        &[LlmContentBlock::Text { text: "ok".into() }],
    );
    let big_text = "palabra ".repeat(2000);
    let big = estimate_usage(
        &req_with(vec![LlmMessage::user_text(&big_text)]),
        &[LlmContentBlock::Text { text: "ok".into() }],
    );
    assert!(small.estimated && big.estimated);
    assert!(small.input_tokens > 0 && small.output_tokens > 0);
    assert!(big.input_tokens > small.input_tokens + 3000);
    let with_image = estimate_usage(
        &req_with(vec![LlmMessage {
            role: LlmRole::User,
            content: vec![LlmContentBlock::Image {
                media_type: "image/png".into(),
                data_base64: "QQ==".into(),
            }],
        }]),
        &[],
    );
    assert!(
        with_image.input_tokens >= 500,
        "{}",
        with_image.input_tokens
    );
}

#[test]
fn error_chunks_become_errors_and_tool_rejections_get_the_spanish_message() {
    let (r, _, _) = run(&[
        r#"{"error":{"message":"Rate limit reached","type":"rate_limit_error","code":"rate_limit_exceeded"}}"#,
    ]);
    let e = r.unwrap_err();
    assert!(e.retryable && e.message.contains("Rate limit"), "{e}");
    let (r, _, _) = run(&[
        r#"{"error":{"message":"registry.ollama.ai/library/gemma:2b does not support tools","type":"api_error"}}"#,
    ]);
    let e = r.unwrap_err();
    assert_eq!(
        e.message,
        "Este modelo no admite herramientas; Farrx necesita un modelo con tool calling."
    );
    assert!(!e.retryable);
    let (r, _, _) = run(&[r#"{"error":{"message":"Invalid API key","code":"invalid_api_key"}}"#]);
    assert!(r.unwrap_err().message.to_lowercase().contains("clave"));
}

#[test]
fn malformed_tool_arguments_are_rejected() {
    let (r, _, _) = run(&[
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"file_read","arguments":"{\"pa"}}]}}]}"#,
        r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        "[DONE]",
    ]);
    let e = r.unwrap_err();
    assert!(
        e.message.contains("file_read") && e.message.contains("mal formados"),
        "{e}"
    );
}

#[test]
fn non_json_chunks_and_unknown_fields_are_ignored() {
    let (r, text, _) = run(&[
        ": ping",
        "not json",
        r#"{"id":"x","object":"chat.completion.chunk","choices":[{"delta":{"content":"a","reasoning_content":"pienso"}}]}"#,
        r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
        "[DONE]",
    ]);
    assert_eq!(text, "a");
    assert!(r.is_ok());
}

#[test]
fn http_errors_map_to_clear_spanish_messages() {
    let e = http_error(401, r#"{"error":{"message":"bad key sk-abc"}}"#, "OpenAI");
    assert!(
        !e.retryable && e.message.to_lowercase().contains("clave") && e.message.contains("OpenAI"),
        "{e}"
    );
    assert!(!e.message.contains("sk-abc"));
    let e = http_error(
        404,
        r#"{"error":{"message":"The model `x` does not exist"}}"#,
        "OpenAI",
    );
    assert!(!e.retryable && e.message.contains("modelo"), "{e}");
    assert!(http_error(429, "", "OpenAI").retryable);
    assert!(http_error(503, "", "OpenAI").retryable);
    let e = http_error(
        400,
        r#"{"error":{"message":"tools is not supported for this model"}}"#,
        "Groq",
    );
    assert_eq!(e.message, TOOLS_UNSUPPORTED);
    let e = http_error(
        400,
        r#"{"error":{"message":"No endpoints found that support tool use"}}"#,
        "OpenRouter",
    );
    assert_eq!(e.message, TOOLS_UNSUPPORTED);
    let e = http_error(
        400,
        r#"{"error":{"message":"context length exceeded"}}"#,
        "Groq",
    );
    assert!(
        !e.retryable && e.message.contains("context length exceeded") && e.message.contains("400"),
        "{e}"
    );
    // Plain-text error bodies work too.
    assert!(http_error(400, "boom", "Groq").message.contains("400"));
}

// ------------------------------------------------------------- model listing

#[test]
fn model_lists_are_parsed_for_openai_gemini_and_openrouter_shapes() {
    let openai = json!({"data":[{"id":"gpt-4.1"},{"id":"text-embedding-3-small"},{"id":"whisper-1"},{"id":"gpt-4o-mini"}]});
    let ids: Vec<_> = parse_models(&openai, "openai")
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(ids, ["gpt-4.1", "gpt-4o-mini"]);

    let gemini =
        json!({"data":[{"id":"models/gemini-3-flash-preview"},{"id":"models/text-embedding-004"}]});
    let ids: Vec<_> = parse_models(&gemini, "gemini")
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(ids, ["gemini-3-flash-preview"]);

    let or = json!({"data":[
        {"id":"vendor/vision-1","name":"Vendor: Vision","pricing":{"prompt":"0.000001","completion":"0.000004"},
         "architecture":{"input_modalities":["text","image"]}},
        {"id":"vendor/text-1","pricing":{"prompt":"0.0000005","completion":"0.000002"},
         "architecture":{"input_modalities":["text"]}},
        {"id":"openrouter/auto","pricing":{"prompt":"-1","completion":"-1"}},
        {"id":"vendor/free:free","pricing":{"prompt":"0","completion":"0"}}
    ]});
    let ms = parse_models(&or, "openrouter");
    assert_eq!(ms[0].name.as_deref(), Some("Vendor: Vision"));
    assert_eq!(ms[0].vision, Some(true));
    let p = ms[0].price.unwrap();
    assert!((p.input_per_mtok - 1.0).abs() < 1e-9 && (p.output_per_mtok - 4.0).abs() < 1e-9);
    assert_eq!(ms[1].vision, Some(false));
    assert!((ms[1].price.unwrap().input_per_mtok - 0.5).abs() < 1e-9);
    // Variable pricing (-1) is unknown, never negative.
    assert_eq!(ms[2].price, None);
    assert_eq!(ms[3].price, Some(price(0.0, 0.0)));
}

// ------------------------------------------------------------ HTTP provider

fn provider(url: &str, key: Option<&str>) -> OpenAiProvider {
    let key = key.map(str::to_string);
    OpenAiProvider::with_backoff(
        OpenAiConfig {
            id: "custom".into(),
            label: "Personalizado".into(),
            base_url: url.to_string(),
            max_tokens_field: "max_tokens",
            short_ids: false,
            local: true,
            needs_key: false,
        },
        Arc::new(move || key.clone()),
        [Duration::from_millis(5), Duration::from_millis(5)],
    )
}

fn simple_req() -> LlmRequest {
    LlmRequest {
        model: "m".into(),
        system: "s".into(),
        messages: vec![LlmMessage::user_text("hola")],
        tools: vec![tool_spec()],
        max_tokens: 50,
    }
}

#[tokio::test]
async fn the_provider_streams_text_sends_the_bearer_key_and_asks_for_usage() {
    let srv = FakeServer::start(vec![sse(200, &text_chunks("Hola"))]).await;
    let got = Mutex::new(String::new());
    let r = provider(&srv.url, Some("sk-test-KEY"))
        .stream(
            &simple_req(),
            &|d| got.lock().unwrap().push_str(d),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(&*got.lock().unwrap(), "Hola");
    assert_eq!(r.usage.input_tokens, 11);
    assert!(!r.usage.estimated);
    let rec = srv.recorded();
    assert_eq!(rec.len(), 1);
    assert!(rec[0].path.ends_with("/chat/completions"));
    assert!(
        rec[0]
            .headers
            .to_lowercase()
            .contains("authorization: bearer sk-test-key"),
        "{}",
        rec[0].headers
    );
    let body: Value = serde_json::from_str(&rec[0].body).unwrap();
    assert_eq!(body["stream_options"], json!({"include_usage": true}));
    assert_eq!(body["tools"][0]["function"]["name"], "file_read");
}

#[tokio::test]
async fn a_server_that_rejects_stream_options_is_retried_without_them() {
    let srv = FakeServer::start(vec![
        sse(
            400,
            r#"{"error":{"message":"Unknown parameter: stream_options"}}"#,
        ),
        sse(
            200,
            &sse_body(&[r#"{"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}"#]),
        ),
    ])
    .await;
    let p = provider(&srv.url, None);
    let r = p
        .stream(&simple_req(), &|_| {}, &CancellationToken::new())
        .await
        .unwrap();
    // No usage came back: it is estimated and marked.
    assert!(r.usage.estimated && r.usage.input_tokens > 0);
    let posts = srv.posts();
    assert_eq!(posts.len(), 2);
    assert!(posts[0].get("stream_options").is_some());
    assert!(posts[1].get("stream_options").is_none());
    // And the provider remembers it.
    let _ = p
        .stream(&simple_req(), &|_| {}, &CancellationToken::new())
        .await;
    assert!(srv.posts().last().unwrap().get("stream_options").is_none());
}

#[tokio::test]
async fn a_missing_key_fails_before_any_request_when_the_provider_needs_one() {
    let srv = FakeServer::start(vec![sse(200, &text_chunks("x"))]).await;
    let p = OpenAiProvider::with_backoff(
        OpenAiConfig {
            needs_key: true,
            local: false,
            ..cfg_for(&srv.url)
        },
        Arc::new(|| None),
        [Duration::from_millis(5); 2],
    );
    let e = p
        .stream(&simple_req(), &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(
        e.message.contains("clave") && e.message.contains("Configuración"),
        "{e}"
    );
    assert!(srv.recorded().is_empty());
}

fn cfg_for(url: &str) -> OpenAiConfig {
    OpenAiConfig {
        base_url: url.to_string(),
        ..cfg()
    }
}

#[tokio::test]
async fn an_invalid_key_error_never_echoes_the_key() {
    let srv = FakeServer::start(vec![sse(
        401,
        r#"{"error":{"message":"Incorrect API key provided: sk-test-SECRET"}}"#,
    )])
    .await;
    let e = provider(&srv.url, Some("sk-test-SECRET"))
        .stream(&simple_req(), &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(!e.retryable);
    assert!(!e.message.contains("SECRET"), "{e}");
}

#[tokio::test]
async fn a_5xx_is_retried_and_a_refused_connection_names_the_provider() {
    let srv = FakeServer::start(vec![sse(503, "{}"), sse(200, &text_chunks("listo"))]).await;
    let r = provider(&srv.url, None)
        .stream(&simple_req(), &|_| {}, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        r.content,
        vec![LlmContentBlock::Text {
            text: "listo".into()
        }]
    );
    let e = provider("http://127.0.0.1:1", None)
        .stream(&simple_req(), &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(
        e.message.contains("Personalizado") && e.message.contains("127.0.0.1:1"),
        "{e}"
    );
}

#[tokio::test]
async fn cancellation_interrupts_a_pending_request() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (_s, _) = listener.accept().await.unwrap();
        tokio::time::sleep(Duration::from_secs(30)).await;
    });
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        c2.cancel();
    });
    let started = std::time::Instant::now();
    let e = provider(&url, None)
        .stream(&simple_req(), &|_| {}, &cancel)
        .await
        .unwrap_err();
    assert!(e.cancelled);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn list_models_sends_the_key_and_returns_the_ids() {
    let srv = FakeServer::start(vec![json_get(
        "/models",
        200,
        r#"{"data":[{"id":"llama3.2"},{"id":"qwen3"}]}"#,
    )])
    .await;
    let ms = list_models(
        &reqwest::Client::new(),
        &cfg_for(&srv.url),
        Some("sk-test-KEY"),
        "ollama",
    )
    .await
    .unwrap();
    assert_eq!(
        ms.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["llama3.2", "qwen3"]
    );
    assert!(srv.recorded()[0]
        .headers
        .to_lowercase()
        .contains("bearer sk-test-key"));
    let srv = FakeServer::start(vec![json_get(
        "/models",
        401,
        r#"{"error":{"message":"no"}}"#,
    )])
    .await;
    let e = list_models(
        &reqwest::Client::new(),
        &cfg_for(&srv.url),
        Some("k"),
        "openai",
    )
    .await
    .unwrap_err();
    assert!(e.to_lowercase().contains("clave"), "{e}");
}

// -------------------------------------------------------- settings routing

fn keys(map: &[(&str, &str)]) -> KeySource {
    let map: Vec<(String, String)> = map
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    Arc::new(move |p: &str| map.iter().find(|(k, _)| k == p).map(|(_, v)| v.clone()))
}

fn configured(patch: Value, key_list: &[(&str, &str)]) -> (ConfiguredProvider, SettingsRepo) {
    let settings = SettingsRepo::new(open_memory().unwrap());
    settings.update(patch).unwrap();
    (
        ConfiguredProvider::new(settings.clone(), keys(key_list)),
        settings,
    )
}

#[tokio::test]
async fn the_router_sends_to_the_selected_custom_endpoint_with_that_providers_key() {
    let srv = FakeServer::start(vec![sse(200, &text_chunks("desde custom"))]).await;
    let (p, _) = configured(
        json!({"provider":"custom","baseUrl":srv.url,"model":"mi-modelo"}),
        &[("custom", "sk-test-CUSTOM"), ("openai", "sk-test-OTHER")],
    );
    assert_eq!(p.id(), "custom");
    assert_eq!(p.label(), "Personalizado");
    let mut req = simple_req();
    req.model = "mi-modelo".into();
    let r = p
        .stream(&req, &|_| {}, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        r.content,
        vec![LlmContentBlock::Text {
            text: "desde custom".into()
        }]
    );
    let rec = srv.recorded();
    assert!(rec[0].headers.to_lowercase().contains("sk-test-custom"));
    assert!(!rec[0].headers.to_lowercase().contains("sk-test-other"));
    assert_eq!(srv.posts()[0]["model"], "mi-modelo");
}

#[tokio::test]
async fn the_router_reports_a_missing_key_with_the_provider_name() {
    let (p, _) = configured(json!({"provider":"openai","model":"gpt-4.1"}), &[]);
    assert_eq!((p.id(), p.label().as_str()), ("openai", "OpenAI"));
    let e = p
        .stream(&simple_req(), &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(
        e.message.contains("OpenAI") && e.message.contains("clave"),
        "{e}"
    );
}

#[test]
fn prices_come_from_override_then_live_then_table_then_default_and_local_is_free() {
    let (p, settings) = configured(
        json!({"provider":"openrouter","model":"vendor/vision-1"}),
        &[],
    );
    // Unknown model: conservative default.
    let (pr, src) = p.price("vendor/vision-1", None);
    assert_eq!((pr, src), (price(15.0, 75.0), PriceSource::Default));
    // Live prices cached from the OpenRouter models endpoint.
    p.absorb_models(
        "openrouter",
        &[ModelInfo {
            id: "vendor/vision-1".into(),
            name: None,
            vision: Some(true),
            price: Some(price(1.0, 4.0)),
        }],
    );
    assert_eq!(
        p.price("vendor/vision-1", None),
        (price(1.0, 4.0), PriceSource::Live)
    );
    assert_eq!(p.supports_images("vendor/vision-1"), Some(true));
    // A user price wins over everything.
    let o = price(0.5, 0.5);
    assert_eq!(
        p.price("vendor/vision-1", Some(o)),
        (o, PriceSource::Override)
    );
    let view = p.price_info("vendor/vision-1");
    assert_eq!(view.source, PriceSource::Live);
    settings
        .update(json!({"modelPrices":{"vendor/vision-1":{"inputPerMTok":0.5,"outputPerMTok":0.5}}}))
        .unwrap();
    assert_eq!(
        p.price_info("vendor/vision-1").source,
        PriceSource::Override
    );

    // Live data of another provider never leaks into this one's prices.
    let (q, _) = configured(json!({"provider":"openai","model":"gpt-4.1"}), &[]);
    q.absorb_models(
        "openrouter",
        &[ModelInfo {
            id: "gpt-4.1".into(),
            name: None,
            vision: None,
            price: Some(price(9.0, 9.0)),
        }],
    );
    assert_eq!(
        q.price("gpt-4.1", None),
        (price(2.0, 8.0), PriceSource::Table)
    );

    let (l, _) = configured(json!({"provider":"ollama","model":"llama3.2"}), &[]);
    assert!(l.is_local());
    assert_eq!(
        l.price("llama3.2", None),
        (price(0.0, 0.0), PriceSource::Local)
    );
    let (c, _) = configured(
        json!({"provider":"custom","baseUrl":"http://127.0.0.1:8080/v1","model":"x"}),
        &[],
    );
    assert!(c.is_local());
    let (c, _) = configured(
        json!({"provider":"custom","baseUrl":"https://api.example.com/v1","model":"x"}),
        &[],
    );
    assert!(!c.is_local());
}

#[tokio::test]
async fn list_models_through_the_router_adds_prices_vision_and_uses_the_saved_key() {
    let srv = FakeServer::start(vec![json_get(
        "/models",
        200,
        r#"{"data":[{"id":"gpt-4.1"},{"id":"mi-local"}]}"#,
    )])
    .await;
    let (p, _) = configured(
        json!({"provider":"custom","baseUrl":srv.url,"model":"mi-local"}),
        &[("custom", "sk-test-K")],
    );
    let ms = p.list_models("custom", Some(&srv.url)).await.unwrap();
    assert_eq!(ms.len(), 2);
    assert_eq!(ms[0].id, "gpt-4.1");
    assert_eq!(ms[0].price.source, PriceSource::Local); // custom on localhost is local
    assert!(srv.recorded()[0]
        .headers
        .to_lowercase()
        .contains("bearer sk-test-k"));
    // Invalid URLs are refused before any request.
    assert!(p
        .list_models("custom", Some("http://example.com/v1"))
        .await
        .is_err());
    assert!(p.list_models("nope", None).await.is_err());
    assert_eq!(srv.recorded().len(), 1);
}

#[tokio::test]
async fn test_confirms_tool_calling_with_a_dummy_tool() {
    let srv = FakeServer::start(vec![sse(
        200,
        &tool_call_chunks("call_t", "ping", r#"{"message":"hola"}"#),
    )])
    .await;
    let (p, _) = configured(
        json!({"provider":"custom","baseUrl":srv.url,"model":"llava-x"}),
        &[],
    );
    let r = p.test("custom", "llava-x", Some(&srv.url)).await.unwrap();
    assert!(r.tool_calling);
    assert_eq!(r.vision, Some(true));
    assert_eq!(r.price.source, PriceSource::Local);
    let body = &srv.posts()[0];
    assert_eq!(body["tools"].as_array().unwrap().len(), 1);
    assert_eq!(body["model"], "llava-x");
}

#[tokio::test]
async fn test_reports_when_the_model_ignores_tools_and_when_vision_is_unknown() {
    let srv = FakeServer::start(vec![sse(200, &text_chunks("hola"))]).await;
    let (p, _) = configured(
        json!({"provider":"custom","baseUrl":srv.url,"model":"raro"}),
        &[],
    );
    let r = p.test("custom", "raro", Some(&srv.url)).await.unwrap();
    assert!(!r.tool_calling);
    assert_eq!(r.vision, None);
    assert!(r.message.contains("herramienta"), "{}", r.message);
}

#[tokio::test]
async fn test_fails_clearly_when_the_model_rejects_tools() {
    let srv = FakeServer::start(vec![sse(
        400,
        r#"{"error":{"message":"registry.ollama.ai/library/gemma:2b does not support tools"}}"#,
    )])
    .await;
    let (p, _) = configured(
        json!({"provider":"custom","baseUrl":srv.url,"model":"gemma:2b"}),
        &[],
    );
    let e = p
        .test("custom", "gemma:2b", Some(&srv.url))
        .await
        .unwrap_err();
    assert_eq!(
        e,
        "Este modelo no admite herramientas; Farrx necesita un modelo con tool calling."
    );
}
