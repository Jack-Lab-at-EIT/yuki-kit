use super::*;

fn sample(t: &mut Turn, now: Instant) -> Result<ResponseId, End> {
    match t.poll(now) {
        Some(Action::Sample { response, .. }) => Ok(response),
        Some(Action::Finished(end)) => Err(end),
        Some(Action::Tool(_)) | None => Err(End::Protocol),
    }
}

fn tool_key(t: &mut Turn, now: Instant) -> Result<Key, End> {
    match t.poll(now) {
        Some(Action::Tool(call)) => Ok(call.key.clone()),
        Some(Action::Finished(end)) => Err(end),
        Some(Action::Sample { .. }) | None => Err(End::Protocol),
    }
}

fn finish(t: &mut Turn, now: Instant, expected: End) {
    assert!(matches!(t.poll(now), Some(Action::Finished(end)) if end == expected));
}

#[test]
fn text_response_completes_one_sample_at_a_time() -> Result<(), End> {
    let now = Instant::now();
    let mut t = Turn::new(1, "问题", Limits::default(), now)?;
    let first = sample(&mut t, now)?;
    t.model(first, Event::Text("答"), now);
    t.model(first, Event::Text("案"), now);
    assert_eq!(t.text(), "答案");
    t.model(first, Event::Success, now);
    finish(&mut t, now, End::Success);
    Ok(())
}

#[test]
fn chunks_and_matching_complete_item_are_dispatched_once() -> Result<(), End> {
    let now = Instant::now();
    let mut t = Turn::new(2, "运行", Limits::default(), now)?;
    let response = sample(&mut t, now)?;
    t.model(
        response,
        Event::Part {
            id: "a",
            name: "run",
            chunk: "{\"x\":",
        },
        now,
    );
    t.model(
        response,
        Event::Part {
            id: "a",
            name: "run",
            chunk: "1}",
        },
        now,
    );
    t.model(
        response,
        Event::Done {
            id: "a",
            name: "run",
            args: "{\"x\":1}",
        },
        now,
    );
    t.model(response, Event::Success, now);
    let key = tool_key(&mut t, now)?;
    assert_eq!(key.id, "a");
    t.receipt(&key, "完成", true, now);
    let next = sample(&mut t, now)?;
    assert_eq!(next.round, 2);
    t.model(next, Event::Success, now);
    finish(&mut t, now, End::Success);
    Ok(())
}

#[test]
fn conflicting_or_incomplete_calls_are_never_dispatched() -> Result<(), End> {
    let now = Instant::now();
    let mut t = Turn::new(3, "运行", Limits::default(), now)?;
    let response = sample(&mut t, now)?;
    t.model(
        response,
        Event::Part {
            id: "a",
            name: "run",
            chunk: "{}",
        },
        now,
    );
    t.model(
        response,
        Event::Done {
            id: "a",
            name: "run",
            args: "[]",
        },
        now,
    );
    finish(&mut t, now, End::Protocol);

    let mut t = Turn::new(4, "运行", Limits::default(), now)?;
    let response = sample(&mut t, now)?;
    t.model(
        response,
        Event::Part {
            id: "a",
            name: "run",
            chunk: "{}",
        },
        now,
    );
    t.model(response, Event::Success, now);
    finish(&mut t, now, End::Protocol);
    Ok(())
}

#[test]
fn disconnected_model_response_fails_without_dispatch() -> Result<(), End> {
    let now = Instant::now();
    let mut t = Turn::new(5, "问题", Limits::default(), now)?;
    let response = sample(&mut t, now)?;
    t.model(
        response,
        Event::Part {
            id: "a",
            name: "run",
            chunk: "{}",
        },
        now,
    );
    t.model(response, Event::Disconnected, now);
    finish(&mut t, now, End::ModelFailed);
    Ok(())
}

#[test]
fn same_call_ids_in_separate_responses_get_serial_receipts() -> Result<(), End> {
    let now = Instant::now();
    let mut t = Turn::new(6, "串行", Limits::default(), now)?;
    let first = sample(&mut t, now)?;
    t.model(
        first,
        Event::Done {
            id: "same",
            name: "one",
            args: "{}",
        },
        now,
    );
    t.model(first, Event::Success, now);
    let first_key = tool_key(&mut t, now)?;
    t.receipt(&first_key, "一", true, now);
    let second = sample(&mut t, now)?;
    t.model(
        second,
        Event::Done {
            id: "same",
            name: "two",
            args: "[]",
        },
        now,
    );
    t.model(second, Event::Success, now);
    let second_key = tool_key(&mut t, now)?;
    assert_ne!(first_key.response, second_key.response);
    t.receipt(&first_key, "迟到", true, now);
    assert!(t.poll(now).is_none());
    t.receipt(&second_key, "二", true, now);
    let third = sample(&mut t, now)?;
    match t.poll(now) {
        None => {}
        _ => return Err(End::Protocol),
    }
    t.model(third, Event::Success, now);
    finish(&mut t, now, End::Success);
    Ok(())
}

#[test]
fn stop_before_or_after_success_prevents_dispatch() -> Result<(), End> {
    let now = Instant::now();
    for before in [true, false] {
        let mut t = Turn::new(7, "停止", Limits::default(), now)?;
        let r = sample(&mut t, now)?;
        t.model(r, read("a", "{}"), now);
        if before {
            t.stop()
        }
        t.model(r, Event::Success, now);
        t.stop();
        finish(&mut t, now, End::Stopped);
        assert!(t.poll(now).is_none());
    }
    Ok(())
}

fn read<'a>(id: &'a str, args: &'a str) -> Event<'a> {
    Event::Done {
        id,
        name: "read",
        args,
    }
}

// 宿主只有一个槽位，授权后持有键直到实际完成信号。
#[derive(Default)]
struct Host(Option<Key>);
impl Host {
    fn start(&mut self, t: &mut Turn, now: Instant) {
        assert!(self.0.is_none());
        let Some(Action::Tool(c)) = t.poll(now) else {
            panic!("缺少调用")
        };
        if c.name == "read" && c.args == "{}" {
            self.0 = Some(c.key.clone())
        } else {
            let key = c.key.clone();
            t.reject(&key, now)
        }
    }
    fn complete(&mut self, t: &mut Turn, now: Instant, data: &str) {
        let Some(key) = self.0.take() else {
            panic!("没有在途任务")
        };
        t.receipt(&key, data, true, now);
    }
}
#[test]
fn serial_read_replay_and_host_ownership() -> Result<(), End> {
    let now = Instant::now();
    for cancel in [false, true] {
        let mut t = Turn::new(8, "查询", Limits::default(), now)?;
        let r = sample(&mut t, now)?;
        for event in [read("a", "{}"), read("b", "{}"), read("a", "{}")] {
            t.model(r, event, now);
            assert!(t.poll(now).is_none());
        }
        t.model(r, Event::Success, now);
        let mut host = Host::default();
        host.start(&mut t, now);
        assert!(t.poll(now).is_none());
        // 同一响应中，尚未派发的 b 不能替 a 完成。
        let wrong = Key {
            response: r,
            id: "b".into(),
        };
        t.receipt(&wrong, "错配", true, now);
        assert!(t.poll(now).is_none());
        if cancel {
            t.stop();
            finish(&mut t, now, End::Stopped);
            assert!(host.0.is_some());
            host.complete(&mut t, now, "迟到");
            assert!(host.0.is_none());
            assert!(t.poll(now).is_none());
            continue;
        }
        host.complete(&mut t, now, "一");
        host.start(&mut t, now);
        host.complete(&mut t, now, "二");
        let Some(Action::Sample {
            response, history, ..
        }) = t.poll(now)
        else {
            panic!("缺少续轮")
        };
        assert_eq!(
            history
                .iter()
                .map(|p| (p.call.key.id.as_str(), p.receipt.as_str()))
                .collect::<Vec<_>>(),
            [("a", "一"), ("b", "二")]
        );
        t.model(r, Event::Text("迟到"), now);
        t.model(response, Event::Text("已查询"), now);
        t.model(response, Event::Success, now);
        t.stop();
        finish(&mut t, now, End::Success);
        assert_eq!(t.text(), "已查询");
        assert!(t.poll(now).is_none());
    }
    Ok(())
}

#[test]
fn complete_item_needs_success_and_host_validation() -> Result<(), End> {
    let now = Instant::now();
    for (event, end) in [
        (Event::Disconnected, End::ModelFailed),
        (Event::Failed, End::ModelFailed),
        (read("a", "[]"), End::Protocol),
    ] {
        let mut t = Turn::new(9, "查询", Limits::default(), now)?;
        let r = sample(&mut t, now)?;
        t.model(r, read("a", "{}"), now);
        t.model(r, event, now);
        t.model(r, Event::Success, now);
        finish(&mut t, now, end);
    }
    let mut t = Turn::new(10, "查询", Limits::default(), now)?;
    let r = sample(&mut t, now)?;
    t.model(r, read("a", "{"), now);
    t.model(r, Event::Success, now);
    let mut host = Host::default();
    host.start(&mut t, now);
    assert!(host.0.is_none());
    finish(&mut t, now, End::Rejected);
    Ok(())
}

#[test]
fn slow_reader_observes_bounded_draft_and_control_events() -> Result<(), End> {
    let now = Instant::now();
    let mut t = Turn::new(
        11,
        "",
        Limits {
            context: 132,
            ..Limits::default()
        },
        now,
    )?;
    let r = sample(&mut t, now)?;
    for _ in 0..125 {
        t.model(r, Event::Text("x"), now)
    }
    t.model(r, read("a", "{}"), now);
    t.model(r, Event::Success, now);
    assert_eq!(t.text().len(), 125);
    let key = tool_key(&mut t, now)?;
    t.receipt(&key, "x", true, now);
    finish(&mut t, now, End::Context);
    Ok(())
}
