//! 固定时钟下的累计上限与裁剪。
use super::*;

fn sample(t: &mut Turn, now: Instant) -> ResponseId {
    let Some(Action::Sample { response, .. }) = t.poll(now) else {
        panic!("缺少采样")
    };
    response
}
fn call(t: &mut Turn, now: Instant, id: &str) -> Key {
    let r = sample(t, now);
    t.model(
        r,
        Event::Done {
            id,
            name: "f",
            args: "{}",
        },
        now,
    );
    t.model(r, Event::Success, now);
    let Some(Action::Tool(c)) = t.poll(now) else {
        panic!("缺少工具请求")
    };
    c.key.clone()
}
fn ends(t: &mut Turn, now: Instant, expected: End) {
    let Some(Action::Finished(end)) = t.poll(now) else {
        panic!("缺少终态")
    };
    assert_eq!(end, expected);
    assert!(t.poll(now).is_none());
}

#[test]
fn byte_limits_before_append() -> Result<(), End> {
    let now = Instant::now();
    let limits = Limits {
        input: 2,
        arguments: 3,
        receipt: 3,
        context: 10,
        ..Limits::default()
    };
    assert!(matches!(Turn::new(0, "问", limits, now), Err(End::Input)));
    let mut t = Turn::new(1, "", limits, now)?;
    let r = sample(&mut t, now);
    for chunk in ["问", "!"] {
        t.model(
            r,
            Event::Part {
                id: "a",
                name: "f",
                chunk,
            },
            now,
        )
    }
    ends(&mut t, now, End::Arguments);
    let mut t = Turn::new(2, "", limits, now)?;
    let key = call(&mut t, now, "a");
    t.receipt(&key, "答", false, now);
    t.receipt(&key, "!", true, now);
    ends(&mut t, now, End::Receipt);
    let mut t = Turn::new(3, "?", limits, now)?;
    let r = sample(&mut t, now);
    t.model(r, Event::Text("123456789"), now);
    t.model(r, Event::Text("!"), now);
    assert_eq!(t.text(), "123456789");
    ends(&mut t, now, End::Context);
    Ok(())
}

#[test]
fn trim_only_whole_older_pairs() -> Result<(), End> {
    let now = Instant::now();
    let mut t = Turn::new(
        1,
        "?",
        Limits {
            context: 10,
            ..Limits::default()
        },
        now,
    )?;
    for id in ["a", "b"] {
        let key = call(&mut t, now, id);
        t.receipt(&key, "1", true, now);
    }
    let Some(Action::Sample { history, input, .. }) = t.poll(now) else {
        panic!("缺少续轮")
    };
    assert_eq!(input, "?");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].call.key.id, "b");
    assert_eq!(history[0].receipt, "1");
    Ok(())
}

#[test]
fn count_and_deadline() -> Result<(), End> {
    let now = Instant::now();
    let limits = Limits {
        tools: 1,
        rounds: 1,
        ..Limits::default()
    };
    let mut t = Turn::new(1, "", limits, now)?;
    let key = call(&mut t, now, "a");
    t.receipt(&key, "ok", true, now);
    ends(&mut t, now, End::Rounds);
    let mut t = Turn::new(2, "", limits, now)?;
    let r = sample(&mut t, now);
    for id in ["a", "b"] {
        t.model(
            r,
            Event::Done {
                id,
                name: "f",
                args: "{}",
            },
            now,
        )
    }
    t.model(r, Event::Success, now);
    ends(&mut t, now, End::Tools);
    let mut t = Turn::new(3, "", limits, now)?;
    let key = call(&mut t, now, "a");
    let deadline = now + limits.duration;
    t.receipt(&key, "ok", true, deadline);
    ends(&mut t, deadline, End::Timeout);
    Ok(())
}

#[test]
fn tool_budget_survives_resampling() -> Result<(), End> {
    let now = Instant::now();
    let limits = Limits {
        tools: 1,
        rounds: 2,
        ..Limits::default()
    };
    let mut t = Turn::new(1, "?", limits, now)?;
    let key = call(&mut t, now, "a");
    t.receipt(&key, "ok", true, now);
    let second = sample(&mut t, now);
    t.model(
        second,
        Event::Done {
            id: "b",
            name: "f",
            args: "{}",
        },
        now,
    );
    t.model(second, Event::Success, now);
    ends(&mut t, now, End::Tools);
    Ok(())
}
