use super::*;
use serde_json::json;

fn stream() -> Events {
    let mut events = Events::default();
    pending(
        &mut events,
        json!({"type":"response.created","response":{"id":"r"}}),
    );
    events
}

fn pending(events: &mut Events, event: Value) {
    assert!(matches!(events.accept(event), Ok(None)));
}

fn call(args: &str) -> Value {
    json!({"type":"function_call","name":"read","id":"i","call_id":"c","arguments":args})
}

fn item_event(phase: &str, item: Value) -> Value {
    json!({"type":format!("response.output_item.{phase}"),"output_index":0,"item":item})
}

fn completed(item: Value) -> Value {
    json!({"type":"response.completed","response":{"status":"completed","id":"r","output":[item]}})
}

fn delta(value: &str) -> Value {
    json!({"type":"response.function_call_arguments.delta","item_id":"i","output_index":0,"delta":value})
}

#[test]
fn only_completed_returns_a_call_and_uses_call_id() {
    let mut events = stream();
    pending(&mut events, item_event("added", call("")));
    pending(&mut events, delta("{"));
    pending(&mut events, delta("}"));
    pending(
        &mut events,
        json!({"type":"response.function_call_arguments.done","item_id":"i","output_index":0,"name":"read","arguments":"{}"}),
    );
    pending(&mut events, item_event("done", call("{}")));
    pending(&mut events, item_event("done", call("{}")));
    assert!(matches!(events.accept(completed(call("{}"))),
        Ok(Some(Output::Call{id,name,args})) if id == "c" && name == "read" && args == "{}"));
}

#[test]
fn registered_call_and_final_response_must_agree() {
    for field in ["id", "call_id", "name", "arguments"] {
        let mut events = stream();
        pending(&mut events, item_event("done", call("{}")));
        let mut changed = call("{}");
        changed[field] = json!("other");
        assert!(matches!(
            events.accept(completed(changed)),
            Err(Error::Protocol)
        ));
    }
    let mut events = stream();
    pending(&mut events, item_event("added", call("")));
    pending(&mut events, delta("{"));
    assert!(matches!(
        events.accept(item_event("done", call("{}"))),
        Err(Error::Protocol)
    ));
}

#[test]
fn rejects_extra_items_and_unknown_output() {
    let mut extra = completed(call("{}"));
    extra["response"]["output"] = json!([call("{}"), call("{}")]);
    for event in [extra, completed(json!({"id":"r1","type":"reasoning"}))] {
        assert!(matches!(stream().accept(event), Err(Error::Protocol)));
    }
}

#[test]
fn delta_checks_item_response_position_order_and_limit() {
    assert!(matches!(stream().accept(delta("{}")), Err(Error::Protocol)));
    for (field, value) in [
        ("item_id", json!("c")),
        ("output_index", json!(1)),
        ("response_id", json!("wrong")),
        ("sequence_number", json!(3)),
    ] {
        let mut events = stream();
        let mut added = item_event("added", call(""));
        added["sequence_number"] = json!(4);
        pending(&mut events, added);
        let mut fragment = delta("{}");
        fragment[field] = value;
        assert!(matches!(events.accept(fragment), Err(Error::Protocol)));
    }
    let mut events = stream();
    pending(&mut events, item_event("added", call("")));
    pending(&mut events, delta(&"a".repeat(MAX_ARGUMENTS - 1)));
    assert!(matches!(events.accept(delta("字")), Err(Error::Limit)));
}

#[test]
fn text_part_does_not_override_deltas() {
    let mut events = stream();
    let mut message = json!({"type":"message","id":"m","role":"assistant","content":[]});
    pending(&mut events, item_event("added", message.clone()));
    let mut fragment = json!({"type":"response.content_part.added","item_id":"m","output_index":0,"content_index":0,"part":{"type":"output_text","text":""}});
    pending(&mut events, fragment.clone());
    fragment["type"] = json!("response.output_text.delta");
    fragment["delta"] = json!("好");
    pending(&mut events, fragment.clone());
    fragment["type"] = json!("response.output_text.done");
    fragment["text"] = json!("好");
    pending(&mut events, fragment.clone());
    fragment["type"] = json!("response.content_part.done");
    fragment["part"]["text"] = json!("好");
    pending(&mut events, fragment.clone());
    message["content"] = json!([fragment["part"]]);
    pending(&mut events, item_event("done", message.clone()));
    message["content"][0]["text"] = json!("错");
    assert!(matches!(
        events.accept(completed(message)),
        Err(Error::Protocol)
    ));
}

#[test]
fn only_matching_completed_response_can_supply_an_unstreamed_item() {
    assert!(matches!(
        Events::default().accept(completed(call("{}"))),
        Err(Error::Protocol)
    ));
    for (field, invalid) in [
        ("id", json!("other")),
        ("error", json!({"code":"example"})),
        ("status", json!("incomplete")),
    ] {
        let mut response = completed(call("{}"));
        response["response"][field] = invalid;
        assert!(matches!(stream().accept(response), Err(Error::Protocol)));
    }
    assert!(matches!(
        stream().accept(completed(call("{}"))),
        Ok(Some(Output::Call { .. }))
    ));
}
