use super::*;

/// The token goes to this machine and nowhere else, whatever the environment says.
#[test]
fn only_a_loopback_address_is_taken() {
    let token = "ab".repeat(32);
    let at = Access::new("http://127.0.0.1:51234", &token).unwrap();
    assert_eq!(at.host, "127.0.0.1:51234");
    assert!(!format!("{at:?}").contains(&token), "never said in a log");
    assert!(Access::new(" http://127.0.0.1:51234/ ", &token).is_some());
    for url in [
        "", "127.0.0.1:51234", "https://127.0.0.1:51234", "http://localhost:51234", "http://127.0.0.2:51234", "http://0.0.0.0:51234", "http://[::1]:51234",
        "http://10.0.0.4:51234", "http://evil.example:51234", "http://127.0.0.1", "http://127.0.0.1:0", "http://127.0.0.1:51234/x", "http://127.0.0.1:51234@evil.example",
    ] {
        assert!(Access::new(url, &token).is_none(), "{url}");
    }
    for token in ["", " ", "two words", "a\r\nHost: evil", &"a".repeat(257)] {
        assert!(Access::new("http://127.0.0.1:51234", token).is_none(), "{token:?}");
    }
}

/// Both variables leave the environment whatever they say.
#[test]
fn nothing_the_hub_starts_inherits_the_token() {
    for url in ["http://127.0.0.1:51234", "http://evil.example"] {
        std::env::set_var(URL_ENV, url);
        std::env::set_var(TOKEN_ENV, "ab".repeat(32));
        let _ = take_env();
        assert!(std::env::var_os(URL_ENV).is_none() && std::env::var_os(TOKEN_ENV).is_none(), "{url}");
    }
    assert!(take_env().is_none(), "none given");
    let token = "ab".repeat(32);
    assert!(given(Some("1"), "http://127.0.0.1:51234", &token).is_some());
    assert!(given(None, "http://127.0.0.1:51234", &token).is_none(), "no desktop app runs it");
    assert!(given(Some("0"), "http://127.0.0.1:51234", &token).is_none());
}

/// What the app says is read whole, a word a newer one says is no reason to
/// stop listening, and what says nothing to a screen is nothing.
#[test]
fn what_the_app_says_is_read() {
    let said = |json: serde_json::Value| serde_json::from_value::<DesktopUpdateState>(json).unwrap();
    let newer = said(serde_json::json!({ "phase": "staging", "install_mode": "store", "fault": "too_warm", "available_version": "1.0.3", "one_more": true }));
    assert_eq!(newer.phase, DesktopUpdatePhase::Unknown);
    assert!(!newer.is_active());
    let control = DesktopControl::default();
    for (phase, active) in [("idle", false), ("checking", false), ("available", true), ("downloading", true), ("verifying", true), ("ready", true), ("restarting", true), ("error", true)] {
        control.set_live(Some(said(serde_json::json!({ "phase": phase }))));
        assert_eq!(control.live().is_some(), active, "{phase}");
    }
    control.set_live(None);
    assert_eq!(control.live(), None);
}

/// Auto-update downloads what the app found, restarts it only where that may
/// interrupt what it would, and takes back its own countdown alone.
#[test]
fn auto_update_asks_only_what_the_workspace_lets_it() {
    use AutoStep::{Download, Restart, TakeBack};
    use AutoUpdate::{All, NonInterrupting, Off};
    let said = |more: serde_json::Value| {
        let mut said = serde_json::json!({ "phase": "ready", "available_version": "1.0.3", "install_mode": "self_update", "can_restart": true });
        said.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value::<DesktopUpdateState>(said).unwrap()
    };
    let (ready, available) = (said(serde_json::json!({})), said(serde_json::json!({ "phase": "available", "can_restart": false })));
    let counting = |auto: bool| said(serde_json::json!({ "restart_at": 30_000, "restart_auto": auto }));
    let (own, persons) = (counting(true), counting(false));
    for (now, mode, ahead, open, running, step) in [
        (&available, All, false, true, 3, Some(Download)),
        (&available, NonInterrupting, false, true, 3, Some(Download)),
        (&available, Off, false, true, 0, None),
        (&available, All, false, false, 0, None),
        // Ahead of time: whatever the mode, and at any hour.
        (&available, Off, true, true, 3, Some(Download)),
        (&available, Off, true, false, 0, Some(Download)),
        (&available, All, true, false, 0, Some(Download)),
        (&ready, All, false, true, 3, Some(Restart)),
        (&ready, NonInterrupting, false, true, 0, Some(Restart)),
        (&ready, NonInterrupting, false, true, 1, None),
        (&ready, All, false, false, 0, None),
        // Only downloaded ahead of time: it waits for a person.
        (&ready, Off, false, true, 0, None),
        (&ready, Off, true, true, 0, None),
        (&own, All, false, true, 3, None),
        (&own, NonInterrupting, false, true, 0, None),
        (&own, NonInterrupting, false, true, 1, Some(TakeBack)),
        (&own, All, false, false, 0, Some(TakeBack)),
        (&own, Off, true, true, 0, Some(TakeBack)),
        // A person's own.
        (&persons, NonInterrupting, false, true, 1, None),
        (&persons, Off, false, true, 0, None),
    ] {
        assert_eq!(auto_step(now, mode, ahead, open, running), step, "{:?} auto {} {mode:?} ahead {ahead} open {open} running {running}", now.phase, now.restart_auto);
    }
    for not in [
        serde_json::json!({ "can_restart": false, "unproven": true }),
        serde_json::json!({ "install_mode": "read_only" }),
        serde_json::json!({ "install_mode": "package_manager", "phase": "available" }),
        serde_json::json!({ "phase": "downloading" }),
        serde_json::json!({ "phase": "restarting" }),
        serde_json::json!({ "phase": "error" }),
    ] {
        assert_eq!(auto_step(&said(not.clone()), All, true, true, 0), None, "{not}");
    }
}

/// What the owner's three presses are, and that no other command is one.
#[test]
fn the_owners_presses_are_three() {
    let command = |name: &str| serde_json::from_value::<Command>(serde_json::json!({ "name": name, "args": {} })).unwrap();
    for press in [Press::Restart, Press::Update, Press::Cancel] {
        assert_eq!(Press::of(&command(press.command())), Some(press));
    }
    assert_eq!(Press::of(&command("fleet.update_cancel")), None);
    assert_eq!(Press::Cancel.not(refusal("busy")), "Not cancelled: an update is already under way");
}

#[tokio::test]
async fn a_line_is_bounded() {
    let mut from = BufReader::new(&b"one\r\n\n12345678901\nlast"[..]);
    assert_eq!(line(&mut from, 10).await.as_deref(), Ok("one"));
    assert_eq!(line(&mut from, 10).await.as_deref(), Ok(""));
    assert!(line(&mut from, 10).await.is_err(), "too long");
    let mut from = BufReader::new(&b"last"[..]);
    assert_eq!(line(&mut from, 10).await.as_deref(), Ok("last"));
    assert!(line(&mut from, 10).await.is_err(), "the end");
}
