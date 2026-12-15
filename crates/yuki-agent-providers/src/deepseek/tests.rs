use super::*;
use serde_json::Value;
use yuki_agent_core::{Action, End, Limits};

const ARGS: &str = r#"{ "key": "样本" }"#;

fn call() -> Value {
    json!({
        "object":"chat.completion", "id":"chat-12",
        "choices":[{"index":0, "finish_reason":"tool_calls",
            "message":{"role":"assistant","content":null,
              "tool_calls":[{"id":"call-23","type":"function","function":{
                   "name":"lookup","arguments":ARGS
              }}]
            }
        }]
    })
}

fn start(now: Instant) -> (Turn, ResponseId) {
    let Ok(mut turn) = Turn::new(3, "Query", Limits::default(), now) else {
        panic!()
    };
    let Some(Action::Sample { response, .. }) = turn.poll(now) else {
        panic!()
    };
    (turn, response)
}

fn reject(bytes: &[u8], error: Error) {
    let now = Instant::now();
    let (mut turn, id) = start(now);
    assert_eq!(deliver(bytes, &mut turn, id, now), Err(error));
    assert!(matches!(
        turn.poll(now),
        Some(Action::Finished(End::ModelFailed))
    ));
    assert!(turn.poll(now).is_none());
}

fn tool() -> Tool<'static> {
    Tool {
        name: "lookup",
        description: "Look up by key",
        parameters: r#"{"type":"object","properties":{"key":{"type":"string"}},"required":["key"],"additionalProperties":false}"#,
    }
}

#[test]
fn preserve_explicit_pair_and_answer() -> Result<(), Error> {
    let now = Instant::now();
    let (mut turn, id) = start(now);
    let previous = [("question".to_owned(), "answer".to_owned())];
    let options = Options {
        effort: Effort::High,
        prompt_cache_key: Some("ignored"),
        history: &previous,
    };
    let body = encode("model", "Query", Some(tool()), None, options)?;
    let request: Value = serde_json::from_slice(&body).map_err(|_| Error::Protocol)?;
    assert_eq!(request["model"], "model");
    assert_eq!(request["stream"], false);
    assert_eq!(request["thinking"]["type"], "enabled");
    assert_eq!(request["reasoning_effort"], "high");
    assert!(request.get("prompt_cache_key").is_none());
    let prefix = request["messages"].as_array().ok_or(Error::Protocol)?;
    assert_eq!(prefix.len(), 3);
    assert_eq!(prefix[0]["content"], "question");
    assert!(
        prefix[1]["content"]
            .as_str()
            .is_some_and(|s| s.contains("answer"))
    );
    assert_eq!(
        prefix.last(),
        Some(&json!({"role":"user","content":"Query"}))
    );
    let function = &request["tools"][0]["function"];
    assert_eq!(request["tools"][0]["type"], "function");
    assert_eq!(function["name"], "lookup");
    assert_eq!(function["parameters"]["required"], json!(["key"]));
    assert!(function.get("strict").is_none() && function.get("type").is_none());
    let mut first = call();
    first["choices"][0]["message"]["content"] = json!("Let me check the selected field.");
    first["choices"][0]["message"]["reasoning_content"] = json!("private");
    let bytes = first.to_string();
    assert_eq!(
        deliver(bytes.as_bytes(), &mut turn, id, now)?,
        Usage::default()
    );
    assert!(turn.text().is_empty());
    let Some(Action::Tool(call)) = turn.poll(now) else {
        panic!()
    };
    assert_eq!(call.key.id, "call-23");
    assert_eq!(call.args, ARGS);
    let key = call.key.clone();
    turn.receipt(&key, "reply", true, now);
    let Some(Action::Sample {
        input,
        history,
        response,
    }) = turn.poll(now)
    else {
        panic!()
    };
    let body = encode("model", input, None, history.front(), options)?;
    let next: Value = serde_json::from_slice(&body).map_err(|_| Error::Protocol)?;
    assert_eq!(next["reasoning_effort"], "high");
    assert_eq!(next["thinking"]["type"], "enabled");
    assert!(!next.to_string().contains("private"));
    assert!(!next.to_string().contains("Let me check"));
    let messages = next["messages"].as_array().ok_or(Error::Protocol)?;
    assert!(messages.starts_with(prefix));
    let suffix = &messages[prefix.len()..];
    assert_eq!(suffix.len(), 2);
    assert!(next.get("tools").is_none());
    assert_eq!(
        suffix[0]["tool_calls"][0],
        json!({"type":"function","id":"call-23","function":{"name":"lookup","arguments":ARGS}})
    );
    assert_eq!(
        suffix[1],
        json!({"role":"tool","tool_call_id":"call-23","content":"reply"})
    );
    deliver(bytes.as_bytes(), &mut turn, id, now)?;
    assert!(turn.poll(now).is_none());
    let answer = json!({"object":"chat.completion","id":"chat-13","choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":"结果","reasoning_content":"private"}}]});
    deliver(answer.to_string().as_bytes(), &mut turn, response, now)?;
    assert!(matches!(
        turn.poll(now),
        Some(Action::Finished(End::Success))
    ));
    assert_eq!(turn.text(), "结果");
    let mut extended = previous.to_vec();
    extended.push(("Query".into(), turn.text().into()));
    let body = encode(
        "model",
        "More",
        Some(tool()),
        None,
        Options {
            history: &extended,
            ..options
        },
    )?;
    let later: Value = serde_json::from_slice(&body).map_err(|_| Error::Protocol)?;
    assert!(
        later["messages"]
            .as_array()
            .is_some_and(|messages| messages.starts_with(prefix))
    );
    assert!(!later.to_string().contains("private"));
    Ok(())
}

#[test]
fn malformed_partial_or_excessive_responses_fail_without_handoff() {
    for (pointer, value) in [
        ("/object", json!("chat.completion.chunk")),
        ("/choices/0/finish_reason", json!("stop")),
        ("/choices/0/index", json!(1)),
        ("/choices/0/message/content", json!({"text":"invalid"})),
        ("/choices/0/message/role", json!("tool")),
        ("/choices/0/message/tool_calls/0/id", json!("")),
        (
            "/choices/0/message/tool_calls/0/function/name",
            json!("bad name"),
        ),
    ] {
        let mut item = call();
        *item.pointer_mut(pointer).unwrap_or_else(|| panic!()) = value;
        reject(item.to_string().as_bytes(), Error::Protocol);
    }
    let mut item = call();
    item["choices"][0]["message"]["content"] = json!("x".repeat(MAX_TEXT + 1));
    reject(item.to_string().as_bytes(), Error::Limit);
    let mut item = call();
    item["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
        json!("x".repeat(MAX_ARGUMENTS + 1));
    reject(item.to_string().as_bytes(), Error::Limit);
    let mut item = call();
    let calls = &mut item["choices"][0]["message"]["tool_calls"];
    *calls = json!([calls[0], calls[0]]);
    reject(item.to_string().as_bytes(), Error::Protocol);
    let raw = call().to_string();
    reject(
        raw.replace(
            "\"finish_reason\":",
            "\"finish_reason\":\"length\",\"finish_reason\":",
        )
        .as_bytes(),
        Error::Protocol,
    );
    reject(
        raw.replace(
            "\"finish_reason\":\"tool_calls\"",
            "\"finish_reason\":\"length\"",
        )
        .as_bytes(),
        Error::Provider,
    );
    reject(br#"{"error":{"message":"private"}}"#, Error::Provider);
    reject(&raw.as_bytes()[..raw.len() - 1], Error::Disconnected);
    reject(&vec![b' '; MAX_BODY + 1], Error::Limit);
}

#[test]
fn followup_counts_the_receipt_against_the_history_budget() -> Result<(), Error> {
    let now = Instant::now();
    let (mut turn, id) = start(now);
    deliver(call().to_string().as_bytes(), &mut turn, id, now)?;
    let Some(Action::Tool(call)) = turn.poll(now) else {
        panic!()
    };
    let key = call.key.clone();
    let limits = Limits::default();
    turn.receipt(&key, &"r".repeat(limits.receipt), true, now);
    let Some(Action::Sample { input, history, .. }) = turn.poll(now) else {
        panic!()
    };
    let prior = vec![
        (
            "q".into(),
            "a".repeat((limits.context - limits.receipt) / 2)
        );
        2
    ];
    let options = Options {
        effort: Effort::High,
        prompt_cache_key: None,
        history: &prior,
    };
    encode("model", input, Some(tool()), None, options)?;
    assert_eq!(
        encode("model", input, None, history.front(), options),
        Err(Error::Limit)
    );
    Ok(())
}

#[test]
fn followup_cannot_request_another_tool() -> Result<(), Error> {
    let now = Instant::now();
    let (mut turn, id) = start(now);
    let bytes = call().to_string();
    deliver(bytes.as_bytes(), &mut turn, id, now)?;
    let Some(Action::Tool(call)) = turn.poll(now) else {
        panic!()
    };
    let key = call.key.clone();
    turn.receipt(&key, "ok", true, now);
    let Some(Action::Sample { response, .. }) = turn.poll(now) else {
        panic!()
    };
    assert_eq!(
        deliver(bytes.as_bytes(), &mut turn, response, now),
        Err(Error::Protocol)
    );
    assert!(matches!(
        turn.poll(now),
        Some(Action::Finished(End::ModelFailed))
    ));
    Ok(())
}

#[test]
fn positional_arrays_cannot_stand_in_for_json_objects() {
    let original = call();
    let choices = &original["choices"];
    let message = &choices[0]["message"];
    let calls = &message["tool_calls"];
    for (path, positional) in [
        ("", json!(["chat-12", "chat.completion", null, choices])),
        ("/choices/0", json!([0, "tool_calls", message])),
        (
            "/choices/0/message",
            json!(["assistant", null, null, null, null, calls]),
        ),
        (
            "/choices/0/message/tool_calls/0",
            json!(["call-23", "function", calls[0]["function"]]),
        ),
        (
            "/choices/0/message/tool_calls/0/function",
            json!(["lookup", ARGS]),
        ),
    ] {
        let mut item = original.clone();
        *item.pointer_mut(path).unwrap_or_else(|| panic!()) = positional;
        reject(item.to_string().as_bytes(), Error::Protocol);
    }
}

#[test]
fn reasoning_is_bounded_and_never_contributes_to_answer() -> Result<(), Error> {
    let mut item = call();
    item["choices"][0]["message"]["reasoning_content"] = json!("x".repeat(MAX_TEXT + 1));
    reject(item.to_string().as_bytes(), Error::Limit);
    item["choices"][0]["finish_reason"] = json!("stop");
    item["choices"][0]["message"] =
        json!({"role":"assistant","content":"answer","reasoning_content":"private"});
    let now = Instant::now();
    let (mut turn, id) = start(now);
    deliver(item.to_string().as_bytes(), &mut turn, id, now)?;
    assert_eq!(turn.text(), "answer");
    assert!(matches!(
        turn.poll(now),
        Some(Action::Finished(End::Success))
    ));
    Ok(())
}

#[test]
fn only_native_efforts_are_encoded() -> Result<(), Error> {
    for (effort, wire) in [
        (Effort::Low, "low"),
        (Effort::High, "high"),
        (Effort::Max, "max"),
    ] {
        let options = Options {
            effort,
            prompt_cache_key: None,
            history: &[],
        };
        let body = encode("model", "Query", Some(tool()), None, options)?;
        let request: Value = serde_json::from_slice(&body).map_err(|_| Error::Protocol)?;
        assert_eq!(request["reasoning_effort"], wire);
        assert_eq!(request["thinking"]["type"], "enabled");
    }
    for effort in [Effort::Medium, Effort::XHigh] {
        let options = Options {
            effort,
            prompt_cache_key: None,
            history: &[],
        };
        assert_eq!(
            encode("model", "Query", Some(tool()), None, options),
            Err(Error::Protocol)
        );
    }
    Ok(())
}

#[test]
fn usage_keeps_zero_and_missing_distinct() -> Result<(), Error> {
    for (reported, input_tokens, cached_tokens) in [
        (
            json!({"prompt_tokens":42,"prompt_cache_hit_tokens":17}),
            Some(42),
            Some(17),
        ),
        (
            json!({"prompt_tokens":42,"prompt_cache_hit_tokens":0}),
            Some(42),
            Some(0),
        ),
        (json!({"prompt_tokens":42}), Some(42), None),
        (json!({"prompt_cache_hit_tokens":5}), None, Some(5)),
        (json!({"total_tokens":128}), None, None),
    ] {
        let now = Instant::now();
        let (mut turn, id) = start(now);
        let mut item = call();
        item["usage"] = reported;
        item["usage"]["completion_tokens"] = json!(7);
        let usage = deliver(item.to_string().as_bytes(), &mut turn, id, now)?;
        assert_eq!(
            usage,
            Usage {
                input_tokens,
                cached_tokens,
                output_tokens: Some(7)
            }
        );
    }
    Ok(())
}

#[test]
fn invalid_usage_prevents_tool_handoff() {
    for usage in [
        json!({"prompt_tokens":10,"prompt_cache_hit_tokens":11}),
        json!({"prompt_tokens":-1}),
        json!({"prompt_cache_hit_tokens":1.5}),
        json!({"completion_tokens":"7"}),
        json!([1, 2, 3]),
    ] {
        let mut item = call();
        item["usage"] = usage;
        reject(item.to_string().as_bytes(), Error::Protocol);
    }
    let raw =
        call()
            .to_string()
            .replacen('{', r#"{"usage":{"prompt_tokens":5,"prompt_tokens":6},"#, 1);
    reject(raw.as_bytes(), Error::Protocol);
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
    let messages = &body["messages"];
    assert_eq!(messages[0]["content"], "question");
    assert_eq!(messages[2]["content"], crate::SUMMARY_PROMPT);
    assert!(body.get("tools").is_none());
    options.effort = Effort::Medium;
    assert_eq!(encode_summary("m", options), Err(Error::Protocol));
    Ok(())
}
