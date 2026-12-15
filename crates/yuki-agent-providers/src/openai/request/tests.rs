use super::*;
use crate::{MAX_ARGUMENTS, MAX_ID};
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
    let request = |tool, pair, thinking| {
        let body = encode("sample", "查\n询", tool, pair, thinking)?;
        serde_json::from_slice::<Value>(&body).map_err(|_| Error::Protocol)
    };
    let first = request(Some(tool()), None, true)?;
    let pair = pair();
    let next = request(None, Some(&pair), true)?;
    let disabled = request(None, Some(&pair), false)?;
    assert_eq!(first["reasoning"]["effort"], "none");
    assert_eq!(next["reasoning"]["effort"], "medium");
    assert_eq!(disabled["reasoning"]["effort"], "none");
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
        encode("m", "i", None, None, false),
        Err(Error::Protocol)
    ));
    assert!(matches!(
        encode("m", "i", Some(tool()), Some(&pair), false),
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
            encode("m", "i", Some(invalid), None, false),
            Err(Error::Protocol)
        ));
    }
    pair.call.key.response.round = 2;
    assert!(matches!(
        encode("m", "i", None, Some(&pair), false),
        Err(Error::Protocol)
    ));
    pair.call.key.response.round = 1;
    pair.call.key.id.clear();
    assert!(matches!(
        encode("m", "i", None, Some(&pair), false),
        Err(Error::Protocol)
    ));
}

#[test]
fn rejects_oversized_fields_before_encoding() {
    let limits = Limits::default();
    let input = "温".repeat(limits.input / 3 + 1);
    assert!(matches!(
        encode("m", &input, Some(tool()), None, false),
        Err(Error::Limit)
    ));
    let large = Tool {
        parameters: &"X".repeat(16385),
        ..tool()
    };
    assert!(matches!(
        encode("m", "i", Some(large), None, false),
        Err(Error::Limit)
    ));
    let mut pair = pair();
    let check =
        |pair: &Pair| matches!(encode("m", "i", None, Some(pair), false), Err(Error::Limit));
    pair.receipt = "x".repeat(limits.receipt + 1);
    assert!(check(&pair));
    pair.receipt.pop();
    assert!(encode("m", "i", None, Some(&pair), false).is_ok());
    pair.call.args = "x".repeat(MAX_ARGUMENTS + 1);
    assert!(check(&pair));
    pair.call.args = "{}".into();
    pair.call.key.id = "x".repeat(MAX_ID + 1);
    assert!(check(&pair));
}
