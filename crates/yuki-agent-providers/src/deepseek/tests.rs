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

#[test]
fn preserve_explicit_pair_and_answer() -> Result<(), Error> {
    let now = Instant::now();
    let (mut turn, id) = start(now);
    let tool = Tool {
        name: "lookup",
        description: "Look up by key",
        parameters: r#"{"type":"object","properties":{"key":{"type":"string"}},"required":["key"],"additionalProperties":false}"#,
    };
    let body = encode("model", "Query", Some(tool), None, true)?;
    let request: Value = serde_json::from_slice(&body).map_err(|_| Error::Protocol)?;
    assert_eq!(request["model"], "model");
    assert_eq!(request["stream"], false);
    assert_eq!(request["thinking"]["type"], "disabled");
    assert_eq!(
        request["messages"],
        json!([{"role":"user","content":"Query"}])
    );
    let function = &request["tools"][0]["function"];
    assert_eq!(request["tools"][0]["type"], "function");
    assert_eq!(function["name"], "lookup");
    assert_eq!(function["parameters"]["required"], json!(["key"]));
    assert!(function.get("strict").is_none() && function.get("type").is_none());
    let bytes = call().to_string();
    deliver(bytes.as_bytes(), &mut turn, id, now)?;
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
    let plain = encode("model", input, None, history.front(), false)?;
    let plain: Value = serde_json::from_slice(&plain).map_err(|_| Error::Protocol)?;
    assert_eq!(plain["thinking"]["type"], "disabled");
    let body = encode("model", input, None, history.front(), true)?;
    let next: Value = serde_json::from_slice(&body).map_err(|_| Error::Protocol)?;
    assert_eq!(next["thinking"]["type"], "enabled");
    assert!(next.get("tools").is_none());
    assert_eq!(
        next["messages"][1]["tool_calls"][0],
        json!({"type":"function","id":"call-23","function":{"name":"lookup","arguments":ARGS}})
    );
    assert_eq!(
        next["messages"][2],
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
    Ok(())
}

#[test]
fn malformed_partial_or_excessive_responses_fail_without_handoff() {
    for (pointer, value) in [
        ("/object", json!("chat.completion.chunk")),
        ("/choices/0/finish_reason", json!("stop")),
        ("/choices/0/index", json!(1)),
        ("/choices/0/message/content", json!("untrusted")),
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
fn reasoning_is_bounded_and_only_valid_in_final_text() -> Result<(), Error> {
    let mut item = call();
    item["choices"][0]["message"]["reasoning_content"] = json!("private");
    reject(item.to_string().as_bytes(), Error::Protocol);
    item["choices"][0]["finish_reason"] = json!("stop");
    item["choices"][0]["message"] =
        json!({"role":"assistant","content":"answer","reasoning_content":"private"});
    reject(item.to_string().as_bytes(), Error::Protocol);
    let now = Instant::now();
    let (mut turn, id) = start(now);
    deliver(call().to_string().as_bytes(), &mut turn, id, now)?;
    let Some(Action::Tool(call)) = turn.poll(now) else {
        panic!()
    };
    let key = call.key.clone();
    turn.receipt(&key, "ok", true, now);
    let Some(Action::Sample { response, .. }) = turn.poll(now) else {
        panic!()
    };
    item["choices"][0]["message"]["reasoning_content"] = json!("x".repeat(MAX_TEXT + 1));
    assert_eq!(
        deliver(item.to_string().as_bytes(), &mut turn, response, now),
        Err(Error::Limit)
    );
    assert!(turn.text().is_empty());
    assert!(matches!(
        turn.poll(now),
        Some(Action::Finished(End::ModelFailed))
    ));
    Ok(())
}
