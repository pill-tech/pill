//! The runtime with a person driving in place of a thread's agent, against
//! the stand-in `cua-driver`.

use pill_proto::cua::{CuaController, CuaHumanInput, CuaInputOrder, CuaMouseButton, CuaTargetKind};

use super::*;

async fn hand(runtime: &Arc<CuaRuntime>, controller: CuaController) {
    runtime.control(CuaControl::Takeover { thread: thread(1), controller }).await.unwrap();
}

fn does(runtime: &CuaRuntime, event: CuaHumanInput) {
    runtime.take_input(CuaInputOrder { thread: thread(1), seq: 1, event });
}

fn click(x: f32, y: f32) -> CuaHumanInput {
    CuaHumanInput::Click { x, y, button: CuaMouseButton::Left, count: 1, modifiers: vec![] }
}

fn held(result: &Value) -> bool {
    result["isError"] == true && serde_json::from_str::<Value>(&text(result)).is_ok_and(|said| said["code"] == "human_in_control")
}

/// What the stand-in was given on the node's own connection, but for looks.
fn by_hand(mock: &Mock) -> Vec<Value> {
    const LOOKS: [&str; 6] = ["get_window_state", "get_desktop_state", "health_report", "check_permissions", "list_windows", "set_agent_cursor"];
    mock.calls_with().into_iter().filter(|call| call["agent"] == false && !LOOKS.contains(&call["name"].as_str().unwrap())).collect()
}

/// Waits until `count` calls were made by hand.
async fn hands(mock: &Mock, count: usize) -> Vec<Value> {
    for _ in 0..500 {
        let calls = by_hand(mock);
        if calls.len() >= count {
            return calls;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{count} calls by hand, not {:?}", by_hand(mock));
}

/// Thread 1 in the app of process 42, its window 88 known.
async fn in_an_app(mock: &Mock, runtime: &Arc<CuaRuntime>) {
    std::fs::write(mock.dir.join("log/packed"), "").unwrap();
    runtime.call(&thread(1), json!({ "name": "apps", "arguments": { "select": 42 } })).await;
    runtime.call(&thread(1), json!({ "name": "computer", "arguments": {} })).await;
    assert_eq!(followed(runtime).0, Some((42, 88)));
}

/// Whether a live frame is sent, once what the person did last is done: none is
/// taken while the node's connection is at something else.
async fn framed(runtime: &Arc<CuaRuntime>) -> bool {
    for _ in 0..500 {
        if runtime.take_frame(&thread(1)).await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

/// Whether one is, with the node's connection free now.
async fn free_and_framed(runtime: &Arc<CuaRuntime>) -> bool {
    drop(runtime.supervisor.observe().await);
    runtime.take_frame(&thread(1)).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_only_looks_while_a_person_drives_and_goes_on_where_it_was() {
    let Some(mock) = Mock::new("takeover-gate") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    assert!(runtime.control(CuaControl::Takeover { thread: thread(1), controller: CuaController::Human }).await.is_err(), "it holds no desktop");
    in_an_app(&mock, &runtime).await;
    let (agents, said) = (mock.agents(), recorded.entries.lock().unwrap().len());
    let before = runtime.status().lease;

    hand(&runtime, CuaController::Human).await;
    let status = recorded.statuses.lock().unwrap().last().cloned().unwrap();
    assert!(status.takeover_supported && status.lease.controller == CuaController::Human && status.lease.human_since.is_some(), "the hub is told");
    assert_eq!((status.lease.holder, status.lease.since), (before.holder, before.since), "the hold is the same");

    let ran = mock.calls().len();
    for (name, arguments) in [
        ("computer", json!({ "actions": [{ "click": 1 }] })),
        ("computer", json!({ "stop": true })),
        ("apps", json!({ "select": 7 })),
        ("browser", json!({ "profile": "isolated" })),
        ("type_text", json!({ "text": "x" })),
    ] {
        let refused = runtime.call(&thread(1), json!({ "name": name, "arguments": arguments })).await;
        assert!(held(&refused), "{name}: {refused}");
    }
    assert_eq!(mock.calls().len(), ran, "none reached the driver");
    assert_eq!(recorded.entries.lock().unwrap().len(), said, "and none is a step in the thread");
    for name in ["apps", "computer"] {
        let looked = runtime.call(&thread(1), json!({ "name": name, "arguments": {} })).await;
        assert_ne!(looked["isError"], true, "{name}: {looked}");
    }

    hand(&runtime, CuaController::Agent).await;
    assert_eq!(runtime.status().lease.controller, CuaController::Agent);
    let acted = runtime.call(&thread(1), json!({ "name": "computer", "arguments": { "actions": [{ "click": 1 }] } })).await;
    assert_eq!(text(&acted), "Window 88", "in the app it had selected: {acted}");
    assert_eq!(mock.agents(), agents, "on the connection it had");
    assert_eq!(leases_of(&recorded, &thread(1)), [CuaLeaseState::Active], "it never let go");
}

/// A step at the driver as the person takes over is never cancelled, which
/// would cost the agent its app and browser, and its end lets go of nothing;
/// one not sent yet is not sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_step_under_way_ends_by_itself_and_one_not_sent_is_held_back() {
    let Some(mock) = Mock::new("takeover-flight") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    in_an_app(&mock, &runtime).await;
    std::fs::write(mock.dir.join("log/slow-computer"), "").unwrap();
    let stopping = begun(&runtime, "computer", json!({ "stop": true }));
    ran(&mock, "computer", 2).await;
    // Behind it, for the driver's one line: past the first look at who drives.
    let lane = runtime.where_look.clone().lock_owned().await;
    let waiting = begun(&runtime, "apps", json!({ "select": 7 }));
    while actions_of(&recorded, &thread(1)).iter().filter(|(tool, _)| tool == "apps").count() < 3 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    hand(&runtime, CuaController::Human).await;
    drop(lane);
    assert!(held(&waiting.await.unwrap()));
    assert_eq!(actions_of(&recorded, &thread(1)).last(), Some(&("apps".to_owned(), CuaActionStatus::Stopped)));
    std::fs::remove_file(mock.dir.join("log/slow-computer")).unwrap();
    assert!(text(&stopping.await.unwrap()).starts_with("Stopped."));
    assert!(!mock.dir.join("log/cancelled.log").exists(), "nothing was cancelled");
    assert!(runtime.lease.is_human(&thread(1)), "the agent being done with its app takes nothing from the person");
    assert_eq!(mock.ran("apps"), 1, "never sent");
}

/// A person's points are pixels of the picture they see, in a driver session
/// of their own; their input is done in the order it came.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_persons_input_lands_on_the_picture_they_see() {
    let Some(mock) = Mock::new("takeover-input") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    in_an_app(&mock, &runtime).await;
    runtime.set_watched([thread(1)]);
    assert!(framed(&runtime).await);
    does(&runtime, click(0.5, 0.5));
    hand(&runtime, CuaController::Human).await;
    assert!(framed(&runtime).await);
    let frame = recorded.pips.lock().unwrap().last().cloned().unwrap();
    assert_eq!((frame.width, frame.height, frame.target_kind), (800, 480, Some(CuaTargetKind::Window)));
    let looks: Vec<Value> = mock.calls_with().into_iter().filter(|call| call["name"] == "get_window_state").map(|call| call["arguments"].clone()).collect();
    let session = looks.last().unwrap()["session"].as_str().unwrap().to_owned();
    assert!(session.starts_with("pill-human-"), "{session}");
    assert_eq!((&looks[0]["display_only"], looks[0].get("session")), (&json!(true), None), "the agent's own is for a screen alone");
    let last = looks.last().unwrap();
    assert_eq!((&last["display_only"], &last["include_accessibility_tree"], &last["max_image_dimension"]), (&json!(false), &json!(false), &json!(960)));

    does(&runtime, click(1.0, 0.0));
    does(&runtime, CuaHumanInput::TypeText { text: "hunter2 \"é\"".into() });
    does(&runtime, CuaHumanInput::PressKey { key: "enter".into(), modifiers: vec![] });
    does(&runtime, CuaHumanInput::Scroll { x: 0.0, y: 1.0, dx: 0, dy: -2 });
    does(&runtime, CuaHumanInput::FocusTarget);
    let target = json!({ "kind": "window", "pid": 42, "window_id": 88 });
    let calls: Vec<(Value, Value)> = hands(&mock, 5).await.into_iter().map(|call| (call["name"].clone(), call["arguments"].clone())).collect();
    assert_eq!(
        calls,
        [
            (json!("click"), json!({ "x": 799, "y": 0, "button": "left", "count": 1, "session": session, "target": target, "delivery_mode": "background" })),
            (json!("type_text"), json!({ "text": "hunter2 \"é\"", "literal": true, "session": session, "target": target, "delivery_mode": "background" })),
            (json!("press_key"), json!({ "key": "enter", "session": session, "target": target, "delivery_mode": "background" })),
            (json!("scroll"), json!({ "x": 0, "y": 479, "direction": "up", "amount": 2, "session": session, "target": target, "delivery_mode": "background" })),
            (json!("bring_to_front"), json!({ "pid": 42, "window_id": 88, "session": session })),
        ],
        "the click before they took over was let go"
    );
    let kept = format!("{:?}{:?}", recorded.entries.lock().unwrap(), recorded.statuses.lock().unwrap());
    assert!(!kept.contains("hunter2"), "what they typed is said nowhere");

    // Input a hub should have refused is refused here too.
    does(&runtime, click(1.5, 0.0));
    does(&runtime, CuaHumanInput::PressKey { key: "escape".into(), modifiers: vec![] });
    assert_eq!(hands(&mock, 6).await[5]["arguments"]["key"], "escape");

    // Handed back, its session ends; taken over again, another begins, since
    // the driver refuses an ended one for good.
    hand(&runtime, CuaController::Agent).await;
    assert_eq!(hands(&mock, 7).await[6]["arguments"], json!({ "session": session }));
    does(&runtime, click(0.0, 0.0));
    hand(&runtime, CuaController::Human).await;
    does(&runtime, click(0.0, 0.0));
    let again = hands(&mock, 8).await[7].clone();
    assert_eq!(again["name"], "click", "{again}");
    assert_ne!(again["arguments"]["session"], json!(session));
    assert_eq!(mock.ran("click"), 2);
}

/// What the node's own connection last took a picture of, by its window.
fn pictured(mock: &Mock) -> Value {
    mock.calls_with().into_iter().rfind(|call| call["name"] == "get_window_state" && call["agent"] == false).unwrap()["arguments"]["window_id"].clone()
}

/// A look of the agent's, at whatever it likes, moves neither the picture the
/// person sees nor where their password goes; handed back, the frames are of
/// where the agent is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_the_agent_looks_at_moves_what_a_person_drives() {
    let Some(mock) = Mock::new("takeover-pinned") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    in_an_app(&mock, &runtime).await;
    runtime.set_watched([thread(1)]);
    hand(&runtime, CuaController::Human).await;
    assert!(framed(&runtime).await);

    let typed = |count: usize| {
        let (mock, runtime) = (&mock, &runtime);
        async move {
            does(runtime, CuaHumanInput::TypeText { text: "hunter2".into() });
            does(runtime, click(1.0, 1.0));
            for call in &hands(mock, count).await[count - 2..] {
                assert_eq!(call["arguments"]["target"], json!({ "kind": "window", "pid": 42, "window_id": 88 }), "{call}");
            }
        }
    };
    settled(&runtime, "computer", json!({ "window": 90 })).await;
    assert_eq!(followed(&runtime).0, Some((42, 90)), "where the agent is goes on being known");
    // Before any other picture, and after one.
    typed(2).await;
    assert!(framed(&runtime).await);
    assert_eq!(pictured(&mock), 88);
    typed(4).await;
    settled(&runtime, "browser", json!({})).await;
    assert_ne!(followed(&runtime).0, Some((42, 90)));
    assert!(framed(&runtime).await, "nor does it stop the picture");
    assert_eq!(pictured(&mock), 88);
    typed(6).await;
    settled(&runtime, "get_desktop_state", json!({})).await;
    assert!(framed(&runtime).await);
    assert_eq!(recorded.pips.lock().unwrap().last().unwrap().target_kind, Some(CuaTargetKind::Window));
    typed(8).await;

    // What they copied is not the agent's to read.
    let refused = runtime.call(&thread(1), call("clipboard_read", json!({}))).await;
    assert!(held(&refused) && text(&refused).contains("clipboard"), "{refused}");
    assert!(!mock.calls().contains(&"clipboard_read".to_owned()));

    settled(&runtime, "computer", json!({ "window": 90 })).await;
    let at = followed(&runtime).0;
    assert!(at.is_some_and(|(_, window)| window == 90), "{at:?}");
    hand(&runtime, CuaController::Agent).await;
    assert!(framed(&runtime).await);
    assert_eq!(pictured(&mock), 90, "the agent's own again");
    assert_ne!(runtime.call(&thread(1), call("clipboard_read", json!({}))).await["isError"], true);
}

/// A step at the driver as the person takes over ends by itself: where it took
/// the agent is not where the person is taken, unless they were nowhere yet.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_step_that_lands_after_moves_no_one_but_one_who_was_nowhere() {
    let Some(mock) = Mock::new("takeover-lands") else { return };
    let (runtime, _) = runtime(&mock).await;
    in_an_app(&mock, &runtime).await;
    runtime.set_watched([thread(1)]);
    std::fs::write(mock.dir.join("log/slow-computer"), "").unwrap();
    let under_way = begun(&runtime, "computer", json!({ "window": 90, "actions": [{ "key": "tab" }] }));
    ran(&mock, "computer", 2).await;
    hand(&runtime, CuaController::Human).await;
    std::fs::remove_file(mock.dir.join("log/slow-computer")).unwrap();
    under_way.await.unwrap();
    assert_eq!(followed(&runtime).0, Some((42, 90)));
    assert!(framed(&runtime).await);
    assert_eq!(pictured(&mock), 88);
    hand(&runtime, CuaController::Agent).await;

    // On its way into a browser from the desktop: no window is known.
    settled(&runtime, "computer", json!({ "stop": true })).await;
    std::fs::write(mock.dir.join("log/slow-browser"), "").unwrap();
    let under_way = begun(&runtime, "browser", json!({ "profile": "isolated" }));
    ran(&mock, "browser", 1).await;
    hand(&runtime, CuaController::Human).await;
    assert!(!free_and_framed(&runtime).await, "never the person's own desktop");
    does(&runtime, CuaHumanInput::TypeText { text: "hunter2".into() });
    does(&runtime, click(0.5, 0.5));
    tokio::time::sleep(Duration::from_millis(200)).await;
    std::fs::remove_file(mock.dir.join("log/slow-browser")).unwrap();
    under_way.await.unwrap();
    drop(runtime.where_look.lock().await);
    assert_eq!(followed(&runtime).0, Some((9100, 91)));
    assert!(framed(&runtime).await);
    assert_eq!(pictured(&mock), 91);
    settled(&runtime, "computer", json!({ "window": 90 })).await;
    does(&runtime, CuaHumanInput::PressKey { key: "tab".into(), modifiers: vec![] });
    // The first takeover's session ended, too.
    let calls: Vec<Value> = hands(&mock, 2).await.into_iter().filter(|call| call["name"] != "end_session").collect();
    assert_eq!((calls.len(), &calls[0]["name"], &calls[0]["arguments"]["target"]["window_id"]), (1, &json!("press_key"), &json!(91)), "what came while there was nowhere for it went nowhere");
}

/// The window the person drives closes: nothing more is aimed at it, nor at
/// what takes its place before they were shown it, and never at the agent's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_window_that_closes_under_a_person_takes_no_more_of_their_points() {
    let Some(mock) = Mock::new("takeover-closed") else { return };
    let (runtime, _) = runtime(&mock).await;
    std::fs::write(mock.dir.join("log/packed"), "").unwrap();
    settled(&runtime, "apps", json!({ "select": 9200 })).await;
    settled(&runtime, "computer", json!({})).await;
    assert_eq!(followed(&runtime).0, Some((9200, 92)));
    runtime.set_watched([thread(1)]);
    hand(&runtime, CuaController::Human).await;
    assert!(framed(&runtime).await);
    settled(&runtime, "computer", json!({ "window": 90 })).await;

    std::fs::write(mock.dir.join("log/closed-92"), "").unwrap();
    assert!(!free_and_framed(&runtime).await);
    assert!(!free_and_framed(&runtime).await, "no other window of its app: no picture, not the agent's either");
    does(&runtime, click(0.5, 0.5));
    does(&runtime, CuaHumanInput::TypeText { text: "hunter2".into() });
    // Another of its windows is there, which they have not seen.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(by_hand(&mock).is_empty(), "{:?}", by_hand(&mock));
    std::fs::write(mock.dir.join("log/reopened-92"), "").unwrap();
    does(&runtime, click(0.5, 0.5));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(by_hand(&mock).is_empty(), "{:?}", by_hand(&mock));
    assert!(framed(&runtime).await);
    assert_eq!(pictured(&mock), 192);
    does(&runtime, click(0.5, 0.5));
    assert_eq!(hands(&mock, 1).await[0]["arguments"]["target"], json!({ "kind": "window", "pid": 9200, "window_id": 192 }));
}

/// Nor is anything typed into what takes its place before they were shown it: a
/// password on its way as their window closed lands in no other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_typed_into_a_window_a_person_was_not_shown() {
    let Some(mock) = Mock::new("takeover-typed-unseen") else { return };
    let (runtime, _) = runtime(&mock).await;
    std::fs::write(mock.dir.join("log/packed"), "").unwrap();
    settled(&runtime, "apps", json!({ "select": 9200 })).await;
    settled(&runtime, "computer", json!({})).await;
    runtime.set_watched([thread(1)]);
    hand(&runtime, CuaController::Human).await;
    assert!(framed(&runtime).await);

    std::fs::write(mock.dir.join("log/closed-92"), "").unwrap();
    assert!(!free_and_framed(&runtime).await);
    std::fs::write(mock.dir.join("log/reopened-92"), "").unwrap();
    let keys = || {
        does(&runtime, CuaHumanInput::TypeText { text: "hunter2".into() });
        does(&runtime, CuaHumanInput::PressKey { key: "v".into(), modifiers: vec!["ctrl".into()] });
        does(&runtime, CuaHumanInput::PressKey { key: "enter".into(), modifiers: vec![] });
    };
    keys();
    // Done after them, in its turn: they were weighed by then, and it alone goes.
    does(&runtime, CuaHumanInput::FocusTarget);
    let names = |calls: Vec<Value>| calls.iter().map(|call| call["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(names(hands(&mock, 1).await), ["bring_to_front"]);

    assert!(framed(&runtime).await);
    assert_eq!(pictured(&mock), 192);
    keys();
    let calls = hands(&mock, 4).await;
    for call in &calls[1..] {
        assert_eq!(call["arguments"]["target"], json!({ "kind": "window", "pid": 9200, "window_id": 192 }), "{call}");
    }
    assert_eq!(names(calls), ["bring_to_front", "type_text", "press_key", "press_key"]);
}

/// A picture that is not sent is none to point at: one taken as the desktop
/// changed hands grounds nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_picture_that_was_not_sent_moves_no_point() {
    let Some(mock) = Mock::new("takeover-unsent") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    in_an_app(&mock, &runtime).await;
    runtime.set_watched([thread(1)]);
    std::fs::write(mock.dir.join("log/slow-get_window_state"), "").unwrap();
    let taking = tokio::spawn({
        let runtime = runtime.clone();
        async move { runtime.take_frame(&thread(1)).await }
    });
    ran(&mock, "get_window_state", 1).await;
    hand(&runtime, CuaController::Human).await;
    std::fs::remove_file(mock.dir.join("log/slow-get_window_state")).unwrap();
    assert!(!taking.await.unwrap(), "taken for the agent's frames, as the person took over");
    assert!(recorded.pips.lock().unwrap().is_empty());
    let (session, _) = runtime.takeovers.pinned(&thread(1)).unwrap();
    std::fs::write(mock.dir.join("log/slow-get_window_state"), "").unwrap();
    let taking = tokio::spawn({
        let runtime = runtime.clone();
        async move { runtime.take_frame(&thread(1)).await }
    });
    ran(&mock, "get_window_state", 2).await;
    hand(&runtime, CuaController::Agent).await;
    hand(&runtime, CuaController::Human).await;
    std::fs::remove_file(mock.dir.join("log/slow-get_window_state")).unwrap();
    assert!(!taking.await.unwrap(), "one of the takeover before");
    assert_ne!(runtime.takeovers.pinned(&thread(1)).unwrap().0, session);
    assert!(recorded.pips.lock().unwrap().is_empty());
}

/// The agent's own picture comes back as the desktop does, though it does
/// nothing: one due while the person's session is ended is asked for again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn handed_back_the_picture_comes_once_the_persons_session_is_ended() {
    let Some(mock) = Mock::new("takeover-back") else { return };
    let (runtime, _) = runtime(&mock).await;
    in_an_app(&mock, &runtime).await;
    runtime.set_watched([thread(1)]);
    hand(&runtime, CuaController::Human).await;
    assert!(framed(&runtime).await);
    std::fs::write(mock.dir.join("log/slow-end_session"), "").unwrap();
    hand(&runtime, CuaController::Agent).await;
    ran(&mock, "end_session", 1).await;
    assert!(tokio::time::timeout(Duration::ZERO, runtime.pip_wake.notified()).await.is_ok(), "due at once");
    assert!(!runtime.take_frame(&thread(1)).await, "but the connection is at the session's end");
    std::fs::remove_file(mock.dir.join("log/slow-end_session")).unwrap();
    tokio::time::timeout(Duration::from_secs(10), runtime.pip_wake.notified()).await.expect("due again");
    assert!(runtime.take_frame(&thread(1)).await);
}

/// With no picture taken yet, one is taken to point on; the desktop's own
/// takes no word of front or behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_point_before_any_picture_has_one_taken_and_the_desktop_is_a_target() {
    let Some(mock) = Mock::new("takeover-desktop") else { return };
    let (runtime, _) = runtime(&mock).await;
    runtime.call(&thread(1), json!({ "name": "get_desktop_state", "arguments": {} })).await;
    hand(&runtime, CuaController::Human).await;
    does(&runtime, click(1.0, 1.0));
    let calls = hands(&mock, 1).await;
    let args = &calls[0]["arguments"];
    assert_eq!((&args["x"], &args["y"], &args["target"], args.get("delivery_mode")), (&json!(639), &json!(399), &json!({ "kind": "desktop", "display_id": "primary" }), None));
    let looks: Vec<Value> = mock.calls_with().into_iter().filter(|call| call["name"] == "get_desktop_state" && call["agent"] == false).collect();
    assert_eq!((looks.len(), &looks[0]["arguments"]["display_only"], &looks[0]["arguments"]["session"]), (1, &json!(false), &args["session"]));
}

/// While the agent is in an app with no window known, there is no picture, so
/// nothing is pointed at: never the person's own desktop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_picture_nothing_is_pressed() {
    let Some(mock) = Mock::new("takeover-blind") else { return };
    let (runtime, _) = runtime(&mock).await;
    in_an_app(&mock, &runtime).await;
    std::fs::write(mock.dir.join("log/hidden-88"), "").unwrap();
    hand(&runtime, CuaController::Human).await;
    does(&runtime, click(0.5, 0.5));
    does(&runtime, CuaHumanInput::PressKey { key: "tab".into(), modifiers: vec![] });
    let calls = hands(&mock, 1).await;
    assert_eq!((calls.len(), &calls[0]["name"]), (1, &json!("press_key")), "a key needs no point");
}

/// A window that takes no input behind others is asked once more in front.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn input_refused_from_behind_is_sent_once_in_front() {
    let Some(mock) = Mock::new("takeover-front") else { return };
    let (runtime, _) = runtime(&mock).await;
    in_an_app(&mock, &runtime).await;
    for tool in ["type_text", "click"] {
        std::fs::write(mock.dir.join(format!("log/front-{tool}")), "").unwrap();
    }
    hand(&runtime, CuaController::Human).await;
    does(&runtime, CuaHumanInput::TypeText { text: "a".into() });
    does(&runtime, click(0.0, 0.0));
    does(&runtime, CuaHumanInput::PressKey { key: "tab".into(), modifiers: vec![] });
    let modes: Vec<(String, String)> = hands(&mock, 5).await.iter().map(|call| (call["name"].as_str().unwrap().to_owned(), call["arguments"]["delivery_mode"].as_str().unwrap().to_owned())).collect();
    let of = |tool: &str, mode: &str| (tool.to_owned(), mode.to_owned());
    assert_eq!(modes, [of("type_text", "background"), of("type_text", "foreground"), of("click", "background"), of("click", "foreground"), of("press_key", "background")]);
}

/// A driver still at another call ran none of what it refused: the input is
/// sent again, not lost, and once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn input_a_busy_driver_refused_is_sent_again() {
    let Some(mock) = Mock::new("takeover-busy") else { return };
    let (runtime, _) = runtime(&mock).await;
    in_an_app(&mock, &runtime).await;
    hand(&runtime, CuaController::Human).await;
    for tool in ["click", "type_text"] {
        std::fs::write(mock.dir.join(format!("log/refuse-{tool}")), "").unwrap();
    }
    does(&runtime, click(0.0, 0.0));
    does(&runtime, CuaHumanInput::TypeText { text: "a".into() });
    let names: Vec<String> = hands(&mock, 4).await.iter().map(|call| call["name"].as_str().unwrap().to_owned()).collect();
    assert_eq!(names, ["click", "click", "type_text", "type_text"], "in order still");
    ran(&mock, "type_text", 1).await;
    assert_eq!((mock.ran("click"), mock.ran("type_text")), (1, 1));
}

/// While a person drives, frames keep coming with nothing done, more often
/// than the member's setting; handed back, they are as they were.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_person_who_drives_sees_the_desktop_all_along() {
    let Some(mock) = Mock::new("takeover-pip") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    runtime.apply_settings(ComputerUseSettings { pip_fps: 1, ..ComputerUseSettings::default() }).await;
    in_an_app(&mock, &runtime).await;
    runtime.set_watched([thread(1)]);
    assert_eq!(runtime.takeover_interval(), Duration::from_millis(250));
    hand(&runtime, CuaController::Human).await;
    locked(&runtime.pip).threads.get_mut(&thread(1)).unwrap().active_until = None;
    let began = tokio::time::Instant::now();
    for _ in 0..4 {
        runtime.pip_once().await;
    }
    assert_eq!(recorded.pips.lock().unwrap().len(), 4);
    assert!(began.elapsed() < Duration::from_secs(3), "four a second, not the one set: {:?}", began.elapsed());
    hand(&runtime, CuaController::Agent).await;
    ran(&mock, "end_session", 1).await;
    // Due as the desktop changed hands, and as the person's session ended.
    for _ in 0..2 {
        runtime.pip_once().await;
    }
    let taken = recorded.pips.lock().unwrap().len();
    assert!((5..=6).contains(&taken), "the agent's picture is back: {taken}");
    runtime.pip_once().await;
    assert_eq!(recorded.pips.lock().unwrap().len(), taken, "idle again, none is taken");
}

/// Stopped, the turn over, or turned off: the takeover goes with the hold.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_takeover_ends_with_its_hold() {
    let Some(mock) = Mock::new("takeover-ends") else { return };
    let (runtime, recorded) = runtime(&mock).await;
    for how in ["stop", "release", "turn", "off"] {
        in_an_app(&mock, &runtime).await;
        hand(&runtime, CuaController::Human).await;
        match how {
            "stop" => runtime.control(CuaControl::StopThread { thread: thread(1) }).await.unwrap(),
            "release" => runtime.control(CuaControl::ReleaseLease).await.unwrap(),
            "turn" => runtime.turn_ended(&thread(1)),
            _ => runtime.apply_settings(ComputerUseSettings { enabled: false, ..ComputerUseSettings::default() }).await,
        }
        assert_eq!(runtime.status().lease, Default::default(), "{how}");
        assert_eq!(runtime.takeovers.session_of(&thread(1)), None, "{how}");
        assert!(runtime.control(CuaControl::FocusTarget { thread: thread(1) }).await.is_err(), "{how}");
        hand(&runtime, CuaController::Agent).await;
        // Its next turn.
        runtime.turn_ended(&thread(1));
        *recorded.turns.lock().unwrap().get_mut(&thread(1)).unwrap() += 1;
    }
    assert_eq!(runtime.control(CuaControl::Takeover { thread: thread(1), controller: CuaController::Human }).await, Err("computer use is turned off on this machine".into()));
}

/// A vaulted login is not typed over the person's hands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_login_is_typed_while_a_person_drives() {
    use pill_proto::vault::{LoginField, VaultLoginCuaTarget};
    let Some(mock) = Mock::new("takeover-fill") else { return };
    let (runtime, _) = runtime(&mock).await;
    in_an_app(&mock, &runtime).await;
    hand(&runtime, CuaController::Human).await;
    let target = VaultLoginCuaTarget { pid: Some(42), window_id: Some(88), control: None, focused: true, delivery_mode: None };
    let value = zeroize::Zeroizing::new("s3cret".to_owned());
    let refused = runtime.type_secret(Some(&thread(1)), LoginField::Password, &target, &value, Duration::from_secs(5)).await.unwrap_err();
    assert_eq!((refused, refused.code()), (crate::vault_fill::FillError::CuaHumanInControl, "cua_busy"));
    assert!(!mock.calls().contains(&"type_text".to_owned()));
}
