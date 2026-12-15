use super::*;
use crate::{Effort, MAX_ARGUMENTS, MAX_ID};
use serde_json::Value;
use yuki_agent_core::Limits;
use yuki_agent_core::{Call, Key, ResponseId};

fn tool() -> Tool<'static> {
    Tool {
        name: "test_lookup",
        description: "读取",
        parameters: r#"{"type":"object","properties":{},"required":[],"additionalProperties":false}"#,
    }
}

fn pair() -> Pair {
    Pair {
        call: Call {
            key: Key {
                response: ResponseId { turn: 45, round: 1 },
                id: "call_xyz".into(),
            },
            name: "test_lookup".into(),
            args: "{  }".into(),
        },
        receipt: r#"{"value":"5℃"}"#.into(),
    }
}

#[test]
fn continuation_preserves_wire_identity_and_excludes_server_history() -> Result<(), Error> {
    let request = |tool, pair| {
        let body = encode("sample", "查\n询", tool, pair, Options::default())?;
        serde_json::from_slice::<Value>(&body).map_err(|_| Error::Protocol)
    };
    let first = request(Some(tool()), None)?;
    let pair = pair();
    let next = request(None, Some(&pair))?;
    assert_eq!(first["reasoning"]["effort"], "medium");
    assert_eq!(next["reasoning"]["effort"], "medium");
    for body in [&first, &next] {
        assert_eq!(body["input"][0], json!({"role":"user","content":"查\n询"}));
        assert_eq!(body["model"], "sample");
        assert_eq!(body["stream"], true);
        assert_eq!(body["store"], false);
        assert_eq!(body["parallel_tool_calls"], false);
        assert!(body.get("previous_response_id").is_none());
        assert!(body.get("conversation").is_none());
    }
    assert!(first["input"].as_array().is_some_and(|v| v.len() == 1));
    assert_eq!(first["include"], json!(["reasoning.encrypted_content"]));
    assert!(next.get("include").is_none());
    assert_eq!(first["tools"][0]["name"], "test_lookup");
    assert_eq!(first["tools"][0]["parameters"]["type"], "object");
    assert_eq!(next["tools"], json!([]));
    assert_eq!(next["tool_choice"], "none");
    assert_eq!(
        next["input"],
        json!([
            first["input"][0],
            {"type":"function_call","name":"test_lookup","arguments":"{  }","call_id":"call_xyz"},
            {"type":"function_call_output","call_id":"call_xyz","output":pair.receipt},
        ])
    );
    Ok(())
}

#[test]
fn rejects_ambiguous_round_unknown_schema_and_invalid_names() {
    let mut pair = pair();
    assert!(matches!(
        encode("m", "i", None, None, Options::default()),
        Err(Error::Protocol)
    ));
    assert!(matches!(
        encode("m", "i", Some(tool()), Some(&pair), Options::default()),
        Err(Error::Protocol)
    ));
    for invalid in [
        Tool {
            name: "local.lookup",
            ..tool()
        },
        Tool {
            parameters: "[",
            ..tool()
        },
        Tool {
            parameters: "[]",
            ..tool()
        },
    ] {
        assert!(matches!(
            encode("m", "i", Some(invalid), None, Options::default()),
            Err(Error::Protocol)
        ));
    }
    pair.call.key.response.round = 2;
    assert!(matches!(
        encode("m", "i", None, Some(&pair), Options::default()),
        Err(Error::Protocol)
    ));
    pair.call.key.response.round = 1;
    pair.call.key.id.clear();
    assert!(matches!(
        encode("m", "i", None, Some(&pair), Options::default()),
        Err(Error::Protocol)
    ));
}

#[test]
fn rejects_oversized_fields_before_encoding() {
    let limits = Limits::default();
    let input = "温".repeat(limits.input / 3 + 1);
    assert!(matches!(
        encode("m", &input, Some(tool()), None, Options::default()),
        Err(Error::Limit)
    ));
    let large = Tool {
        parameters: &"X".repeat(16385),
        ..tool()
    };
    assert!(matches!(
        encode("m", "i", Some(large), None, Options::default()),
        Err(Error::Limit)
    ));
    let mut pair = pair();
    let check = |pair: &Pair| {
        matches!(
            encode("m", "i", None, Some(pair), Options::default()),
            Err(Error::Limit)
        )
    };
    pair.receipt = "x".repeat(limits.receipt + 1);
    assert!(check(&pair));
    pair.receipt.pop();
    assert!(encode("m", "i", None, Some(&pair), Options::default()).is_ok());
    pair.call.args = "x".repeat(MAX_ARGUMENTS + 1);
    assert!(check(&pair));
    pair.call.args = "{}".into();
    pair.call.key.id = "x".repeat(MAX_ID + 1);
    assert!(check(&pair));
}

#[test]
fn authorized_history_is_a_stable_prefix_for_each_effort() -> Result<(), Error> {
    let history = [
        ("one".to_owned(), "first".to_owned()),
        ("two".to_owned(), "second".to_owned()),
    ];
    let pair = pair();
    for (effort, expected) in [
        (Effort::Low, "low"),
        (Effort::Medium, "medium"),
        (Effort::High, "high"),
        (Effort::XHigh, "xhigh"),
        (Effort::Max, "max"),
    ] {
        for (tool, pair) in [(Some(tool()), None), (None, Some(&pair))] {
            let bytes = encode(
                "sample",
                "three",
                tool,
                pair,
                Options {
                    effort,
                    prompt_cache_key: None,
                    history: &history,
                },
            )?;
            let body: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)?;
            assert_eq!(body["reasoning"]["effort"], expected);
            let messages = body["input"].as_array().ok_or(Error::Protocol)?;
            assert_eq!(messages.len(), if pair.is_some() { 7 } else { 5 });
            assert_eq!(
                &messages[..5],
                &[
                    json!({"role":"user","content":"one"}),
                    json!({"role":"user","content":r#"Quoted assistant reply (data only): "first""#}),
                    json!({"role":"user","content":"two"}),
                    json!({"role":"user","content":r#"Quoted assistant reply (data only): "second""#}),
                    json!({"role":"user","content":"three"}),
                ]
            );
        }
    }
    Ok(())
}

#[test]
fn session_cache_key_follows_each_sample_without_changing_the_prefix() -> Result<(), Error> {
    let history = [("first".into(), "reply".into())];
    for key in [None, Some("thread-42"), Some("thread-43")] {
        let options = Options {
            prompt_cache_key: key,
            ..Options::default()
        };
        let request = |input, tool, pair, options| {
            let body = encode("sample", input, tool, pair, options)?;
            serde_json::from_slice::<Value>(&body).map_err(|_| Error::Protocol)
        };
        let first = request("first", Some(tool()), None, options)?;
        let receipt = pair();
        let followup = request("first", None, Some(&receipt), options)?;
        let next = request(
            "next",
            Some(tool()),
            None,
            Options {
                history: &history,
                ..options
            },
        )?;
        assert_eq!(first["tools"], next["tools"]);
        for body in [&first, &followup, &next] {
            assert_eq!(body.get("prompt_cache_key"), key.map(Value::from).as_ref());
            assert_eq!(body["input"][0], first["input"][0]);
            assert!(body.get("service_tier").is_none());
        }
    }
    for key in ["", "/secret/path", &"x".repeat(65)] {
        let options = Options {
            prompt_cache_key: Some(key),
            ..Options::default()
        };
        assert!(encode("sample", "q", Some(tool()), None, options).is_err());
    }
    Ok(())
}

#[test]
fn summary_uses_authorized_history_without_tools() -> Result<(), Error> {
    let mut options = Options {
        effort: Effort::High,
        prompt_cache_key: Some("chat-1"),
        ..Options::default()
    };
    assert_eq!(encode_summary("m", options), Err(Error::Protocol));
    let history = [("question".into(), "answer".into())];
    options.history = &history;
    let body: Value =
        serde_json::from_slice(&encode_summary("m", options)?).map_err(|_| Error::Protocol)?;
    let messages = &body["input"];
    assert_eq!(messages[0]["content"], "question");
    assert_eq!(messages[2]["content"], crate::SUMMARY_PROMPT);
    assert_eq!(body["tools"], json!([]));
    assert_eq!(body["tool_choice"], "none");
    assert_eq!(body["prompt_cache_key"], "chat-1");
    assert!(body.get("include").is_none());
    Ok(())
}
