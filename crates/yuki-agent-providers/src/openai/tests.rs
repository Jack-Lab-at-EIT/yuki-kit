use super::*;
use yuki_agent_core::{Action, End, Limits};

const CREATED: &str = ": ping\r\n\r\nevent: response.created\r\ndata: {\"type\":\"response.created\",\r\ndata: \"response\":{\"id\":\"r\"}}\r\n\r\n";
const CALL: &str = r#"data: {"type":"response.completed","response":{"id":"r","status":"completed","output":[{"type":"function_call","id":"item","call_id":"call","name":"lookup","arguments":"{}","status":"completed"}]}}

"#;
const ANSWER: &str = r#"data: {"type":"response.completed","response":{"id":"r","status":"completed","output":[{"type":"message","role":"assistant","id":"m","status":"completed","content":[{"type":"output_text","text":"答案🌱"}]}]}}

"#;

fn sample(now: Instant) -> (Turn, Decoder) {
    let Ok(mut turn) = Turn::new(42, "query", Limits::default(), now) else {
        panic!()
    };
    let Some(Action::Sample { response, .. }) = turn.poll(now) else {
        panic!()
    };
    (turn, Decoder::new(response))
}

#[test]
fn serial_handoff_and_explicit_history() -> Result<(), Error> {
    let now = Instant::now();
    for size in [1, 2, 3, 11, 61, 4096] {
        let (mut turn, mut first) = sample(now);
        for bytes in format!("{CREATED}{CALL}{CALL}").as_bytes().chunks(size) {
            first.push(&mut turn, bytes, now)?;
        }
        first.eof(&mut turn, now)?;
        let Some(Action::Tool(call)) = turn.poll(now) else {
            panic!()
        };
        assert_eq!(call.key.id, "call");
        let key = call.key.clone();
        turn.receipt(&key, "17", true, now);
        let Some(Action::Sample {
            response,
            input,
            history,
        }) = turn.poll(now)
        else {
            panic!()
        };
        let body = encode(
            "model",
            input,
            None,
            history.front(),
            crate::Options::default(),
        )?;
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&body) else {
            panic!()
        };
        assert_eq!(value["input"][1]["name"], "lookup");
        assert_eq!(value["input"][1]["call_id"], "call");
        assert_eq!(value["input"][2]["call_id"], "call");
        assert_eq!(value["input"][2]["output"], "17");
        let mut second = Decoder::new(response);
        first.push(&mut turn, CALL.as_bytes(), now)?;
        for bytes in format!("{CREATED}{ANSWER}").as_bytes().chunks(size) {
            second.push(&mut turn, bytes, now)?;
        }
        assert!(matches!(
            turn.poll(now),
            Some(Action::Finished(End::Success))
        ));
        assert_eq!(turn.text(), "答案🌱");
        assert!(turn.poll(now).is_none());
    }
    Ok(())
}

#[test]
fn invalid_streams_never_dispatch() {
    let now = Instant::now();
    for bytes in [
        vec![b'x'; MAX_FRAME + 1],
        vec![255, b'\n', b'\n'],
        b"event: wrong\ndata: {}\n\n".to_vec(),
        CREATED.as_bytes().to_vec(),
    ] {
        let (mut turn, mut decoder) = sample(now);
        assert!(
            decoder
                .push(&mut turn, &bytes, now)
                .and_then(|_| decoder.eof(&mut turn, now))
                .is_err()
        );
        assert_eq!(decoder.push(&mut turn, CALL.as_bytes(), now), Ok(true));
        assert!(matches!(
            turn.poll(now),
            Some(Action::Finished(End::ModelFailed))
        ));
        assert!(turn.poll(now).is_none());
    }
}

#[test]
fn late_completion_after_stop_or_silent_timeout() -> Result<(), Error> {
    let now = Instant::now();
    for end in [End::Stopped, End::Timeout] {
        let (mut turn, mut decoder) = sample(now);
        decoder.push(&mut turn, CREATED.as_bytes(), now)?;
        if end == End::Stopped {
            turn.stop()
        }
        let later = now + Limits::default().duration;
        assert!(matches!(turn.poll(later),Some(Action::Finished(actual)) if actual==end));
        decoder.push(&mut turn, CALL.as_bytes(), later)?;
        assert!(turn.poll(later).is_none());
    }
    Ok(())
}

#[test]
fn completed_item_needs_unambiguous_provider_success() {
    let now = Instant::now();
    let done = r#"data: {"type":"response.output_item.done","output_index":0,"item":{"type":"function_call","id":"item","call_id":"call","name":"lookup","arguments":"{}","status":"completed"}}

"#;
    for tail in [
        String::new(),
        "data: {\"type\":\"response.failed\"}\n\n".into(),
        "data: {\"type\":\"response.incomplete\"}\n\n".into(),
        CALL.replacen("\"status\":", "\"status\":\"failed\",\"status\":", 1),
        CALL.replace("\"call_id\":", r#""call_id":"bad","call\u005fid":"#),
    ] {
        let (mut turn, mut decoder) = sample(now);
        let bytes = format!("{CREATED}{done}{tail}");
        assert!(
            decoder
                .push(&mut turn, bytes.as_bytes(), now)
                .and_then(|_| decoder.eof(&mut turn, now))
                .is_err()
        );
        assert!(matches!(
            turn.poll(now),
            Some(Action::Finished(End::ModelFailed))
        ));
    }
}

#[test]
fn second_round_is_answer_only() -> Result<(), Error> {
    let now = Instant::now();
    let (mut turn, mut first) = sample(now);
    let bytes = format!("{CREATED}{CALL}");
    first.push(&mut turn, bytes.as_bytes(), now)?;
    let Some(Action::Tool(call)) = turn.poll(now) else {
        panic!()
    };
    let key = call.key.clone();
    turn.receipt(&key, "17", true, now);
    let Some(Action::Sample { response, .. }) = turn.poll(now) else {
        panic!()
    };
    let mut second = Decoder::new(response);
    assert_eq!(
        second.push(&mut turn, bytes.as_bytes(), now),
        Err(Error::Protocol)
    );
    assert!(matches!(
        turn.poll(now),
        Some(Action::Finished(End::ModelFailed))
    ));
    Ok(())
}

#[test]
fn only_answer_text_reaches_turn_after_streamed_reasoning() -> Result<(), Error> {
    let now = Instant::now();
    let (mut turn, mut first) = sample(now);
    first.push(&mut turn, format!("{CREATED}{CALL}").as_bytes(), now)?;
    let Some(Action::Tool(call)) = turn.poll(now) else {
        panic!()
    };
    let key = call.key.clone();
    turn.receipt(&key, "17", true, now);
    let Some(Action::Sample { response, .. }) = turn.poll(now) else {
        panic!()
    };
    let mut second = Decoder::new(response);
    let stream = r#"data: {"type":"response.output_item.added","output_index":0,"item":{"id":"rs","type":"reasoning","status":"in_progress","summary":[]}}

data: {"type":"response.output_item.done","output_index":0,"item":{"id":"rs","type":"reasoning","status":"completed","summary":[{"type":"summary_text","text":"private"}]}}

data: {"type":"response.output_item.added","output_index":1,"item":{"id":"m","type":"message","role":"assistant","content":[]}}

data: {"type":"response.output_text.delta","output_index":1,"item_id":"m","content_index":0,"delta":"答案🌱"}

data: {"type":"response.output_item.done","output_index":1,"item":{"id":"m","type":"message","role":"assistant","content":[{"type":"output_text","text":"答案🌱"}]}}

"#;
    let end=ANSWER.replace(r#""output":["#,r#""output":[{"id":"rs","type":"reasoning","status":"completed","summary":[{"type":"summary_text","text":"private"}]},"#);
    for chunk in format!("{CREATED}{stream}").as_bytes().chunks(7) {
        assert!(!second.push(&mut turn, chunk, now)?);
    }
    assert!(turn.poll(now).is_none());
    assert!(turn.text().is_empty());
    assert!(second.push(&mut turn, end.as_bytes(), now)?);
    assert!(matches!(
        turn.poll(now),
        Some(Action::Finished(End::Success))
    ));
    assert_eq!(turn.text(), "答案🌱");
    Ok(())
}

#[test]
fn usage_is_published_only_after_valid_completion() -> Result<(), Error> {
    let now = Instant::now();
    for (usage, input, cached) in [
        ("null", None, None),
        (r#"{"input_tokens":12}"#, Some(12), None),
        (
            r#"{"input_tokens":12,"input_tokens_details":{"cached_tokens":0}}"#,
            Some(12),
            Some(0),
        ),
        (
            r#"{"input_tokens":12,"output_tokens":7,"input_tokens_details":{"cached_tokens":8}}"#,
            Some(12),
            Some(8),
        ),
    ] {
        let (mut turn, mut decoder) = sample(now);
        decoder.push(&mut turn, CREATED.as_bytes(), now)?;
        assert_eq!(decoder.usage().input_tokens, None);
        assert_eq!(decoder.usage().cached_tokens, None);
        let end = ANSWER.replace(r#""output":"#, &format!(r#""usage":{usage},"output":"#));
        assert!(decoder.push(&mut turn, end.as_bytes(), now)?);
        assert!(decoder.push(&mut turn, ANSWER.as_bytes(), now)?);
        assert_eq!(decoder.usage().input_tokens, input);
        assert_eq!(
            decoder.usage().output_tokens,
            (cached == Some(8)).then_some(7)
        );
        assert_eq!(decoder.usage().cached_tokens, cached);
        let (mut rejected, mut invalid) = sample(now);
        invalid.push(&mut rejected, CREATED.as_bytes(), now)?;
        let wrong = end.replace(r#""id":"r""#, r#""id":"other""#);
        assert_eq!(
            invalid.push(&mut rejected, wrong.as_bytes(), now),
            Err(Error::Protocol)
        );
        assert_eq!(invalid.usage().input_tokens, None);
        assert_eq!(invalid.usage().cached_tokens, None);
    }
    Ok(())
}

#[test]
fn bound_reasoning_precedes_only_the_original_call() -> Result<(), Error> {
    let now = Instant::now();
    let (mut turn, mut decoder) = sample(now);
    let end = CALL.replace(r#""output":["#, r#""output":[{"id":"rs","type":"reasoning","encrypted_content":"cipher","summary":[{"text":"secret"}]},"#);
    decoder.push(&mut turn, CREATED.as_bytes(), now)?;
    assert!(decoder.take_reasoning().is_none());
    assert!(decoder.push(&mut turn, end.as_bytes(), now)?);
    let reasoning = decoder.take_reasoning().ok_or(Error::Protocol)?;
    assert!(decoder.take_reasoning().is_none());
    let Some(Action::Tool(call)) = turn.poll(now) else {
        panic!()
    };
    let key = call.key.clone();
    turn.receipt(&key, "17", true, now);
    let Some(Action::Sample { history, input, .. }) = turn.poll(now) else {
        panic!()
    };
    let pair = history.front().ok_or(Error::Protocol)?;
    let encode_pair = |pair: &yuki_agent_core::Pair| {
        encode_with_reasoning(
            "model",
            input,
            None,
            Some(pair),
            crate::Options::default(),
            &reasoning,
        )
    };
    let bytes = encode_pair(pair)?;
    let body: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)?;
    assert_eq!(
        body["input"][1],
        serde_json::json!({"id":"rs","type":"reasoning","summary":[],"encrypted_content":"cipher"})
    );
    assert_eq!(body["input"][2]["type"], "function_call");
    assert_eq!(body["input"][3]["type"], "function_call_output");
    let mut wrong = yuki_agent_core::Pair {
        call: yuki_agent_core::Call {
            key,
            name: "lookup".into(),
            args: "{}".into(),
        },
        receipt: "17".into(),
    };
    wrong.call.key.response.turn += 1;
    assert_eq!(encode_pair(&wrong), Err(Error::Protocol));
    wrong.call.key.response.turn -= 1;
    wrong.call.args = "[]".into();
    assert_eq!(encode_pair(&wrong), Err(Error::Protocol));
    Ok(())
}

#[test]
fn invalid_counts_and_missing_ciphertext_prevent_dispatch() -> Result<(), Error> {
    let now = Instant::now();
    for prefix in [
        r#""usage":{"input_tokens":-1},"output":["#,
        r#""usage":{"output_tokens":"2"},"output":["#,
        r#""usage":{"input_tokens_details":{"cached_tokens":1.5}},"output":["#,
        r#""usage":{"input_tokens":1,"input_tokens_details":{"cached_tokens":2}},"output":["#,
        r#""usage":{"input_tokens_details":[]},"output":["#,
        r#""usage":[],"output":["#,
        r#""output":[{"id":"rs","type":"reasoning"},"#,
        r#""output":[{"id":"rs","type":"reasoning","encrypted_content":" "},"#,
    ] {
        let (mut turn, mut decoder) = sample(now);
        decoder.push(&mut turn, CREATED.as_bytes(), now)?;
        let end = CALL.replace(r#""output":["#, prefix);
        assert_eq!(
            decoder.push(&mut turn, end.as_bytes(), now),
            Err(Error::Protocol)
        );
        assert!(decoder.take_reasoning().is_none());
        assert_eq!(decoder.usage(), crate::Usage::default());
        assert!(matches!(
            turn.poll(now),
            Some(Action::Finished(End::ModelFailed))
        ));
    }
    Ok(())
}
