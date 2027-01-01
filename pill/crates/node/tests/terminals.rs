//! Standalone terminals on a real PTY: a real node, its engine's PTYs, and
//! the hub's terminal orders (`pill_proto::terminal`).
//!
//! The node says `terminal_pty`; opens a login shell only while remote
//! commands are on (in the folder named, else home); its shell keeps its
//! folder and environment from one command to the next, and its folder and
//! title are told as they change; Ctrl+C stops a program; a resize reaches
//! the PTY; input numbered by a viewer is written once; output goes to the hub only while it subscribes, and a
//! viewer that comes back is replayed what it lacks from the last 1 MiB, or
//! told it lacks too much; the shell outlives the line to the hub; and a
//! close or an exit ends it.
//!
//! Run with `cargo test -p pill-node --test terminals`.

#![cfg(unix)]

mod common;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use common::*;
use pill_proto::terminal::{
    HubTerminalFrame, NodeTerminalFrame, TerminalEventKind, TerminalReply, TerminalSessionInfo, TERMINAL_EVENT_BYTES_MOST, TERMINAL_NOT_FOUND, TERMINAL_PTY_FEATURE, TERMINAL_REMOTE_OFF,
};
#[cfg(target_os = "linux")]
use pill_proto::terminal::{TERMINAL_CLIPBOARD_EMPTY, TERMINAL_CLIPBOARD_FEATURE, TERMINAL_CLIPBOARD_UNAVAILABLE};
use pill_proto::wire::{HubFrame, Settings};

const SOON: Duration = Duration::from_secs(60);

static REQ: AtomicU64 = AtomicU64::new(1);

fn req() -> u64 {
    REQ.fetch_add(1, Ordering::Relaxed)
}

/// Asks the node, and waits for its answer: a subscribe's replay is the
/// pieces it sent ahead of its answer (each at most 64 KiB), in order.
async fn ask(hub: &Hub, order: impl FnOnce(u64) -> HubTerminalFrame) -> TerminalReply {
    ask_within(hub, SOON, order).await
}

async fn ask_within(hub: &Hub, within: Duration, order: impl FnOnce(u64) -> HubTerminalFrame) -> TerminalReply {
    let req = req();
    assert!(hub.send(&HubFrame::Terminal(order(req))));
    hub.wait("the node's answer", within, move |seen| {
        let reply = seen.terminals.iter().find_map(|frame| match frame {
            NodeTerminalFrame::Reply { req: of, reply } if *of == req => Some(reply.clone()),
            _ => None,
        })?;
        Some(match reply {
            TerminalReply::Subscribed { session, replay: inline, gap } => {
                let mut replay: Vec<TerminalEventKind> = seen
                    .terminals
                    .iter()
                    .filter_map(|frame| match frame {
                        NodeTerminalFrame::Replay { req: of, event, .. } if *of == req => Some(event.clone()),
                        _ => None,
                    })
                    .collect();
                assert!(inline.is_empty(), "a replay rode inside the answer");
                for event in &replay {
                    if let TerminalEventKind::Data { data_b64, .. } = event {
                        assert!(BASE64.decode(data_b64).unwrap().len() <= TERMINAL_EVENT_BYTES_MOST, "a replay piece of more than 64 KiB");
                    }
                }
                replay.extend(inline);
                TerminalReply::Subscribed { session, replay, gap }
            }
            other => other,
        })
    })
    .await
}

fn session(reply: TerminalReply) -> TerminalSessionInfo {
    match reply {
        TerminalReply::Session { session } => session,
        other => panic!("not a terminal: {other:?}"),
    }
}

async fn remote_commands(hub: &Hub, id: &str, on: bool) {
    let settings = Settings { id: id.into(), remote_commands: on, ..Settings::default() };
    let applied = hub.order(id, &HubFrame::Settings(settings)).await;
    assert!(applied.ok, "{:?}", applied.error);
}

/// The live events the node sent of `id`, in order.
fn events(seen: &Seen, id: &str) -> Vec<TerminalEventKind> {
    seen.terminals
        .iter()
        .filter_map(|frame| match frame {
            NodeTerminalFrame::Event { terminal_id, event } if terminal_id == id => Some(event.clone()),
            _ => None,
        })
        .collect()
}

/// The live events the node sent of `id`, by reference: a look at a flood
/// copies none of it.
fn events_of<'a>(seen: &'a Seen, id: &'a str) -> impl Iterator<Item = &'a TerminalEventKind> + 'a {
    seen.terminals.iter().filter_map(move |frame| match frame {
        NodeTerminalFrame::Event { terminal_id, event } if terminal_id == id => Some(event),
        _ => None,
    })
}

/// The output among `events`, each `seq` once, as text.
fn text_of(events: &[TerminalEventKind]) -> String {
    let mut last = 0u64;
    let mut bytes = Vec::new();
    for event in events {
        if let TerminalEventKind::Data { seq, data_b64 } = event
            && *seq > last
        {
            last = *seq;
            bytes.extend(BASE64.decode(data_b64).unwrap());
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn last_seq(events: &[TerminalEventKind]) -> u64 {
    events.iter().filter_map(TerminalEventKind::seq).max().unwrap_or(0)
}

/// One viewer's typing, numbered.
struct Keys {
    viewer: String,
    seq: u64,
}

impl Keys {
    fn new(viewer: &str) -> Keys {
        Keys { viewer: viewer.into(), seq: 0 }
    }

    fn frame(&mut self, id: &str, text: &str) -> HubFrame {
        self.seq += 1;
        HubFrame::Terminal(HubTerminalFrame::Input { terminal_id: id.into(), viewer_id: self.viewer.clone(), seq: self.seq, data_b64: BASE64.encode(text) })
    }

    fn type_in(&mut self, hub: &Hub, id: &str, text: &str) {
        assert!(hub.send(&self.frame(id, text)));
    }
}

/// Waits until the live output of `id` holds `needle` `times` times.
async fn shows(hub: &Hub, id: &str, needle: &str, times: usize) -> String {
    let (id, needle) = (id.to_owned(), needle.to_owned());
    hub.wait(&format!("`{needle}` in the terminal"), SOON, move |seen| {
        let text = text_of(&events(seen, &id));
        (text.matches(needle.as_str()).count() >= times).then_some(text)
    })
    .await
}

/// How often a terminal is asked again for what comes in its own time.
const AGAIN: Duration = Duration::from_millis(50);

/// How a terminal stands. Its answer waits behind all the node had to send
/// of it, so what was sent of it before is seen by then.
async fn status_of(hub: &Hub, id: &str) -> TerminalSessionInfo {
    session(ask(hub, |req| HubTerminalFrame::Status { req, terminal_id: id.into() }).await)
}

/// Asks how a terminal stands until it `holds`: a size is applied, and a
/// program that ended gives the terminal back, each in its own time.
async fn stands(hub: &Hub, id: &str, what: &str, holds: impl Fn(&TerminalSessionInfo) -> bool) -> TerminalSessionInfo {
    let began = Instant::now();
    loop {
        let status = status_of(hub, id).await;
        if holds(&status) {
            return status;
        }
        assert!(began.elapsed() < SOON, "the terminal never stood {what}: {status:?}");
        tokio::time::sleep(AGAIN).await;
    }
}

/// Subscribes to `id`: its replay after `after_seq`, and whether the viewer
/// lacks too much for one.
async fn subscribe(hub: &Hub, id: &str, after_seq: Option<u64>) -> (Vec<TerminalEventKind>, bool) {
    match ask(hub, |req| HubTerminalFrame::Subscribe { req, terminal_id: id.into(), after_seq }).await {
        TerminalReply::Subscribed { replay, gap, .. } => (replay, gap),
        other => panic!("not subscribed: {other:?}"),
    }
}

/// Subscribes until the replay after `after_seq` holds `needle`: what a
/// program wrote reaches the window a little after it was written.
async fn replayed(hub: &Hub, id: &str, after_seq: Option<u64>, needle: &str) -> Vec<TerminalEventKind> {
    let began = Instant::now();
    loop {
        let (replay, gap) = subscribe(hub, id, after_seq).await;
        assert!(!gap, "the window lacks what follows {after_seq:?}");
        let text = text_of(&replay);
        if text.contains(needle) {
            return replay;
        }
        let end: String = text.chars().skip(text.chars().count().saturating_sub(400)).collect();
        assert!(began.elapsed() < SOON, "the replay never held `{needle}`; it ends: {end}");
        tokio::time::sleep(AGAIN).await;
    }
}

/// What the node starts is given its loader variables without an empty or
/// relative entry: a library would be loaded from the folder it is started in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shell_looks_for_no_library_in_its_folder() {
    let scratch = Scratch::new("terminals-loader");
    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("LD_LIBRARY_PATH", "/none::/other:."), ("LD_PRELOAD", "./none.so")]);
    hub.hellos(1, SOON).await;
    remote_commands(&hub, "settings-term-on", true).await;
    let opened = session(ask(&hub, |req| HubTerminalFrame::Open { req, cwd: Some("~".into()), cols: 200, rows: 24, shell: Some("/bin/sh".into()) }).await);
    Keys::new("viewer-a").type_in(&hub, &opened.id, "echo \"said-$((40+2)) [$LD_LIBRARY_PATH] [${LD_PRELOAD-none}] end-$((40+2))\"\r");
    let text = text_of(&replayed(&hub, &opened.id, None, "end-42").await);
    assert!(text.contains("said-42 [/none:/other] [none] end-42"), "{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_real_shell_on_a_pty_from_open_to_close() {
    let scratch = Scratch::new("terminals");
    let hub = Hub::start().await;
    let home = scratch.dir.join("home");
    let work = home.join("work");
    std::fs::create_dir_all(work.join("sub")).unwrap();
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    assert!(hub.seen(|seen| seen.hellos[0].features.iter().any(|f| f == TERMINAL_PTY_FEATURE)), "no `terminal_pty` in its hello");
    let open = |cwd: &'static str| move |req| HubTerminalFrame::Open { req, cwd: Some(cwd.into()), cols: 80, rows: 24, shell: Some("/bin/sh".into()) };

    // Off until the member turns remote commands on.
    assert_eq!(ask(&hub, open("~/work")).await, TerminalReply::Failed { error: TERMINAL_REMOTE_OFF.into() });
    remote_commands(&hub, "settings-term-on", true).await;
    // A folder not here, or not absolute: refused in plain words.
    let TerminalReply::Failed { error } = ask(&hub, open("~/nowhere")).await else { panic!("opened in a folder not here") };
    assert!(error.starts_with("Folder not found on this machine"), "{error}");
    let TerminalReply::Failed { error } = ask(&hub, open("work")).await else { panic!("opened in a relative folder") };
    assert!(error.contains("absolute or under ~"), "{error}");

    let opened = session(ask(&hub, open("~/work")).await);
    let id = opened.id.clone();
    assert_eq!((opened.shell.as_str(), opened.cols, opened.rows, opened.exited, opened.host_replies), ("sh", 80, 24, false, true));
    assert_eq!(std::fs::canonicalize(&opened.cwd).unwrap(), std::fs::canonicalize(&work).unwrap());

    // Nothing of it goes to the hub until the hub subscribes.
    let mut keys = Keys::new("viewer-a");
    keys.type_in(&hub, &id, "echo before-$((20+1)); touch ~/before-done\r");
    until("the first command to end", SOON, || home.join("before-done").exists()).await;
    status_of(&hub, &id).await;
    assert!(hub.seen(|seen| events(seen, &id).is_empty()), "output went to a hub that has no viewer");
    replayed(&hub, &id, None, "before-21").await;

    // One shell: `cd` and the environment last from one command to the next.
    keys.type_in(&hub, &id, "cd sub && export PILL_T=kept\r");
    keys.type_in(&hub, &id, "echo \"at:$(pwd) $PILL_T\"\r");
    let text = shows(&hub, &id, "/work/sub kept", 1).await;
    let sub = std::fs::canonicalize(work.join("sub")).unwrap();
    let shown = text.rsplit("at:").next().unwrap();
    assert!(shown.starts_with(&format!("{} kept", sub.display())) || shown.contains("/work/sub kept"), "{text}");

    // Its viewers are told the folder it is in now and the title it set, by
    // the tick alone, and a look at it says the same.
    keys.type_in(&hub, &id, "printf '\\033]2;a title\\007'\r");
    let id_for = id.clone();
    hub.wait("its folder and title said", SOON, move |seen| {
        events(seen, &id_for)
            .iter()
            .any(|event| matches!(event, TerminalEventKind::Status { cwd: Some(cwd), title: Some(title), .. } if cwd.ends_with("/work/sub") && title == "a title"))
            .then_some(())
    })
    .await;
    let status = status_of(&hub, &id).await;
    assert_eq!((std::fs::canonicalize(&status.cwd).unwrap(), status.title.as_deref()), (sub.clone(), Some("a title")));

    // Input sent twice under one number is written once.
    let twice = keys.frame(&id, "echo dup-$((40+2))\r");
    assert!(hub.send(&twice));
    assert!(hub.send(&twice));
    keys.type_in(&hub, &id, "echo after-$((1+1))dup\r");
    let text = shows(&hub, &id, "after-2dup", 1).await;
    assert_eq!(text.matches("dup-42").count(), 1, "{text}");

    // A resize reaches the PTY; the program that says so ends.
    assert!(hub.send(&HubFrame::Terminal(HubTerminalFrame::Resize { terminal_id: id.clone(), cols: 120, rows: 40 })));
    stands(&hub, &id, "at its new size", |status| (status.cols, status.rows) == (120, 40)).await;
    keys.type_in(&hub, &id, "stty size\r");
    shows(&hub, &id, "40 120", 1).await;
    let status = stands(&hub, &id, "idle again", |status| !status.busy).await;
    assert_eq!((status.cols, status.rows, status.busy, status.exited), (120, 40, false, false));

    // A program in the foreground is said, even when a look at the
    // terminal (a status, a list) saw it first (Review 1 P2-8); Ctrl+C stops
    // it.
    keys.type_in(&hub, &id, "sleep 30\r");
    for _ in 0..100 {
        if session(ask(&hub, |req| HubTerminalFrame::Status { req, terminal_id: id.clone() }).await).busy {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let id_for = id.clone();
    hub.wait("the program said", SOON, move |seen| {
        events(seen, &id_for).iter().any(|event| matches!(event, TerminalEventKind::Status { busy: true, program: Some(program), .. } if program == "sleep")).then_some(())
    })
    .await;
    let began = std::time::Instant::now();
    keys.type_in(&hub, &id, "\u{3}");
    keys.type_in(&hub, &id, "echo after-$((2+3))int\r");
    shows(&hub, &id, "after-5int", 1).await;
    assert!(began.elapsed() < Duration::from_secs(20), "Ctrl+C did not stop the program");

    // Unsubscribed, its output stays on the node; it says more than the
    // window holds, and a viewer named too old a `seq` starts over.
    assert!(hub.send(&HubFrame::Terminal(HubTerminalFrame::Unsubscribe { terminal_id: id.clone() })));
    status_of(&hub, &id).await;
    let seen_until = hub.seen(|seen| last_seq(&events(seen, &id)));
    keys.type_in(&hub, &id, "head -c 900000 /dev/zero | tr '\\000' x; sleep 1; head -c 900000 /dev/zero | tr '\\000' y; echo; echo DONE-$((7*6)); touch ~/done\r");
    until("the output to be all written", SOON, || home.join("done").exists()).await;
    status_of(&hub, &id).await;
    assert_eq!(hub.seen(|seen| last_seq(&events(seen, &id))), seen_until, "output went to the hub after it unsubscribed");
    // The last of it in the window, all before it has been through.
    let replay = replayed(&hub, &id, None, "DONE-42").await;
    let text = text_of(&replay);
    let held: usize = replay.iter().map(|event| if let TerminalEventKind::Data { data_b64, .. } = event { BASE64.decode(data_b64).unwrap().len() } else { 0 }).sum();
    // The engine keeps 1 MiB of base64, each event at most 64 KiB:
    // bounded, and less than all that was said.
    assert!(held < 1_200_000, "the window holds {held} bytes of the 1.8 MB said: too little was let go");
    assert!(!text.contains('x'), "the first burst is still held");
    let first = replay.iter().find_map(TerminalEventKind::seq).unwrap();
    assert!(first > seen_until + 1);
    let (replay, gap) = subscribe(&hub, &id, Some(seen_until)).await;
    assert!(gap && replay.is_empty(), "a viewer too far behind was not told to start over");
    // From a `seq` it holds: only what follows. Looked at while the shell
    // says nothing more (its prompt may still be on its way): nothing after
    // the last means the tail before it was that last alone.
    stands(&hub, &id, "idle after its output", |status| !status.busy).await;
    let began = Instant::now();
    let last = loop {
        let (replay, gap) = subscribe(&hub, &id, None).await;
        assert!(!gap);
        let last = last_seq(&replay);
        let (tail, gap) = subscribe(&hub, &id, Some(last - 1)).await;
        assert!(!gap);
        let (since, gap) = subscribe(&hub, &id, Some(last)).await;
        assert!(!gap);
        if since.is_empty() {
            assert_eq!(tail.iter().map(TerminalEventKind::seq).collect::<Vec<_>>(), [Some(last)]);
            assert!(text_of(&replay).ends_with(&text_of(&tail)), "the tail is not the end of the window: {}", text_of(&tail));
            break last;
        }
        assert!(began.elapsed() < SOON, "an idle shell went on talking: {}", text_of(&since));
        tokio::time::sleep(AGAIN).await;
    };

    // The shell outlives the line to the hub: after the line comes back,
    // nothing goes until the hub subscribes again, which replays what it
    // lacks.
    hub.cut();
    hub.hellos(2, SOON).await;
    remote_commands(&hub, "settings-term-on-again", true).await;
    let listed = match ask(&hub, |req| HubTerminalFrame::List { req }).await {
        TerminalReply::Sessions { sessions } => sessions,
        other => panic!("{other:?}"),
    };
    assert_eq!(listed.iter().map(|s| (s.id.as_str(), s.exited)).collect::<Vec<_>>(), [(id.as_str(), false)]);
    let before = hub.seen(|seen| events(seen, &id).len());
    keys.type_in(&hub, &id, "echo while-$((9+1))unwatched; touch ~/unwatched-done\r");
    until("the unwatched command to end", SOON, || home.join("unwatched-done").exists()).await;
    status_of(&hub, &id).await;
    assert_eq!(hub.seen(|seen| events(seen, &id).len()), before, "output went to a line that has no viewer");
    replayed(&hub, &id, Some(last), "while-10unwatched").await;

    // Remote commands off: nothing typed is written, nothing opened.
    remote_commands(&hub, "settings-term-off", false).await;
    keys.type_in(&hub, &id, "touch ~/typed-while-off\r");
    assert_eq!(ask(&hub, open("~")).await, TerminalReply::Failed { error: TERMINAL_REMOTE_OFF.into() });
    // ... and said to its viewers (Review 1 P2-1): never lost in silence.
    let refused_seq = keys.seq;
    hub.wait("the refusal", SOON, {
        let id = id.clone();
        move |seen| {
            events(seen, &id)
                .iter()
                .any(|event| matches!(event, TerminalEventKind::InputRefused { viewer_id, seq, reason } if viewer_id == "viewer-a" && *seq == refused_seq && reason == TERMINAL_REMOTE_OFF))
                .then_some(())
        }
    })
    .await;
    assert!(!home.join("typed-while-off").exists(), "input was written with remote commands off");
    // Input numbered 0 is refused, and said so.
    assert!(hub.send(&HubFrame::Terminal(HubTerminalFrame::Input { terminal_id: id.clone(), viewer_id: "viewer-z".into(), seq: 0, data_b64: BASE64.encode("x") })));
    hub.wait("the refusal of 0", SOON, {
        let id = id.clone();
        move |seen| events(seen, &id).iter().any(|event| matches!(event, TerminalEventKind::InputRefused { viewer_id, seq: 0, .. } if viewer_id == "viewer-z")).then_some(())
    })
    .await;
    remote_commands(&hub, "settings-term-on-third", true).await;
    // Typed after it and run: had it been written, it would have run first.
    keys.type_in(&hub, &id, "touch ~/typed-while-on\r");
    until("what was typed with remote commands on again", SOON, || home.join("typed-while-on").exists()).await;
    assert!(!home.join("typed-while-off").exists(), "input refused with remote commands off was written");

    // A shell that exits says its code.
    let second = session(ask(&hub, open("~")).await).id;
    let TerminalReply::Subscribed { .. } = ask(&hub, |req| HubTerminalFrame::Subscribe { req, terminal_id: second.clone(), after_seq: None }).await else { panic!() };
    let mut other = Keys::new("viewer-b");
    other.type_in(&hub, &second, "exit 7\r");
    let second_for = second.clone();
    hub.wait("its exit", SOON, move |seen| events(seen, &second_for).iter().any(|event| matches!(event, TerminalEventKind::Exit { exit_code: 7, .. })).then_some(())).await;
    let status = session(ask(&hub, |req| HubTerminalFrame::Status { req, terminal_id: second.clone() }).await);
    assert_eq!((status.exited, status.exit_code, status.busy), (true, Some(7), false));

    // A close ends the shell and lets go of it.
    let closed = session(ask(&hub, |req| HubTerminalFrame::Close { req, terminal_id: id.clone() }).await);
    assert!(closed.exited);
    assert_eq!(ask(&hub, |req| HubTerminalFrame::Status { req, terminal_id: id.clone() }).await, TerminalReply::Failed { error: TERMINAL_NOT_FOUND.into() });
    let listed = match ask(&hub, |req| HubTerminalFrame::List { req }).await {
        TerminalReply::Sessions { sessions } => sessions,
        other => panic!("{other:?}"),
    };
    assert!(listed.iter().all(|s| s.id != id), "a closed terminal is still listed");
}

/// Opens a `/bin/sh` terminal in the home folder and subscribes to it.
async fn opened_and_watched(hub: &Hub) -> String {
    let opened = session(ask(hub, |req| HubTerminalFrame::Open { req, cwd: Some("~".into()), cols: 80, rows: 24, shell: Some("/bin/sh".into()) }).await);
    let TerminalReply::Subscribed { .. } = ask(hub, |req| HubTerminalFrame::Subscribe { req, terminal_id: opened.id.clone(), after_seq: None }).await else { panic!("not subscribed") };
    opened.id
}

/// Review 1 N1 (#96204): behind each subscribe's answer comes a status, even
/// one that says what the last said: what the answer said may be over by
/// then, and the viewer has only this to know it by.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_subscribes_answer_is_followed_by_how_the_terminal_stands() {
    let scratch = Scratch::new("terminals-said-again");
    let hub = Hub::start().await;
    std::fs::create_dir_all(scratch.dir.join("home")).unwrap();
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    remote_commands(&hub, "settings-said-again-on", true).await;
    let id = opened_and_watched(&hub).await;

    // A program that stays: nothing about the terminal changes from here on.
    Keys::new("viewer-again").type_in(&hub, &id, "sleep 600\r");
    let sleeping = |event: &TerminalEventKind| matches!(event, TerminalEventKind::Status { busy: true, program: Some(program), .. } if program == "sleep");
    let of = id.clone();
    hub.wait("sleep in the foreground", SOON, move |seen| events_of(seen, &of).any(sleeping).then_some(())).await;

    assert!(hub.send(&HubFrame::Terminal(HubTerminalFrame::Unsubscribe { terminal_id: id.clone() })));
    subscribe(&hub, &id, None).await;
    let of = id.clone();
    hub.wait("its status behind the answer", Duration::from_secs(20), move |seen| {
        let answered = seen.terminals.iter().rposition(|frame| matches!(frame, NodeTerminalFrame::Reply { reply: TerminalReply::Subscribed { .. }, .. }))?;
        seen.terminals[answered..].iter().any(|frame| matches!(frame, NodeTerminalFrame::Event { terminal_id, event } if *terminal_id == of && sleeping(event))).then_some(())
    })
    .await;
}

/// Review 1 P1-1: a terminal whose program reads no input, pasted into far
/// past what its PTY holds, holds up nothing: its resize, its status, the
/// list, another terminal's typing and output, and the node's other orders
/// all answer within 3 s, and a close kills it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_terminal_whose_program_reads_nothing_holds_up_nothing() {
    const PROMPTLY: Duration = Duration::from_secs(3);
    let scratch = Scratch::new("terminals-wedged");
    let hub = Hub::start().await;
    std::fs::create_dir_all(scratch.dir.join("home")).unwrap();
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    remote_commands(&hub, "settings-wedged-on", true).await;
    let stuck = opened_and_watched(&hub).await;
    let other = opened_and_watched(&hub).await;

    // A program that reads nothing in the foreground...
    let mut keys = Keys::new("viewer-paste");
    keys.type_in(&hub, &stuck, "sleep 600\r");
    let id = stuck.clone();
    hub.wait("sleep in the foreground", SOON, move |seen| {
        events(seen, &id).iter().any(|event| matches!(event, TerminalEventKind::Status { busy: true, program: Some(program), .. } if program == "sleep")).then_some(())
    })
    .await;
    // ... pasted 480 KiB of lines into, far past what its PTY takes.
    let lines = "\n".repeat(60 * 1024);
    for _ in 0..8 {
        keys.type_in(&hub, &stuck, &lines);
    }
    tokio::time::sleep(Duration::from_millis(1_500)).await;

    // Everything else answers at once.
    assert!(hub.send(&HubFrame::Terminal(HubTerminalFrame::Resize { terminal_id: stuck.clone(), cols: 100, rows: 30 })));
    let status = session(ask_within(&hub, PROMPTLY, |req| HubTerminalFrame::Status { req, terminal_id: stuck.clone() }).await);
    assert!(status.busy && !status.exited, "{status:?}");
    let listed = match ask_within(&hub, PROMPTLY, |req| HubTerminalFrame::List { req }).await {
        TerminalReply::Sessions { sessions } => sessions,
        other => panic!("{other:?}"),
    };
    assert!(listed.iter().any(|s| s.id == stuck) && listed.iter().any(|s| s.id == other), "{listed:?}");
    let TerminalReply::Subscribed { .. } = ask_within(&hub, PROMPTLY, |req| HubTerminalFrame::Subscribe { req, terminal_id: stuck.clone(), after_seq: None }).await else { panic!() };
    let mut typing = Keys::new("viewer-other");
    typing.type_in(&hub, &other, "echo other-$((6*7))\r");
    let id = other.clone();
    hub.wait("the other terminal's echo", PROMPTLY, move |seen| text_of(&events(seen, &id)).contains("other-42").then_some(())).await;
    // The node's line still takes every other order.
    let settings = Settings { id: "settings-wedged-still".into(), remote_commands: true, ..Settings::default() };
    let applied = tokio::time::timeout(PROMPTLY, hub.order("settings-wedged-still", &HubFrame::Settings(settings))).await.expect("the node's line waited on a PTY");
    assert!(applied.ok, "{:?}", applied.error);

    // A close kills it at once; it is gone.
    let closed = session(ask_within(&hub, PROMPTLY, |req| HubTerminalFrame::Close { req, terminal_id: stuck.clone() }).await);
    assert!(closed.exited);
    assert_eq!(ask_within(&hub, PROMPTLY, |req| HubTerminalFrame::Status { req, terminal_id: stuck.clone() }).await, TerminalReply::Failed { error: TERMINAL_NOT_FOUND.into() });
    // And a new terminal opens and types as ever.
    let fresh = opened_and_watched(&hub).await;
    let mut again = Keys::new("viewer-fresh");
    again.type_in(&hub, &fresh, "echo fresh-$((1+2))\r");
    shows(&hub, &fresh, "fresh-3", 1).await;
}

/// Review 1 P2-6 + P2-9 (iii): a flood of output through the node's
/// terminal lane, on a line that backs up: every event is at most 64 KiB,
/// the flood is told `Lagged` and nothing more of it is sent, another
/// terminal is untouched, and a subscribe from the start recovers it
/// (its replay in pieces of at most 64 KiB) and it goes on live.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flood_on_a_slow_line_lags_and_recovers_cleanly() {
    let scratch = Scratch::new("terminals-flood");
    let hub = Hub::start().await;
    std::fs::create_dir_all(scratch.dir.join("home")).unwrap();
    // It beats as a real node does. This hub, its reads held, answers no
    // ping; at the tests' 300 ms the node would give it up as silent after
    // 2.9 s (three beats and 2 s), long before a flood on a busy machine ends.
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("PILL_HEARTBEAT_MS", "15000")]);
    hub.hellos(1, SOON).await;
    remote_commands(&hub, "settings-flood-on", true).await;
    let flood = opened_and_watched(&hub).await;
    let quiet = opened_and_watched(&hub).await;

    // The line backs up while the terminal says 60 MB: 12 s at most, short
    // of the node's own bounds (20 s for a write that stalls, 47 s for a hub
    // not heard).
    hub.hold_reads(true);
    let mut keys = Keys::new("viewer-flood");
    keys.type_in(&hub, &flood, "head -c 60000000 /dev/zero | tr '\\000' x; echo; echo FLOOD-DONE-$((3*3)); touch ~/flood-done\r");
    let done = scratch.dir.join("home").join("flood-done");
    let began = std::time::Instant::now();
    while !done.exists() && began.elapsed() < Duration::from_secs(12) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    hub.hold_reads(false);

    // Told on the line it backed up on: a node that gave that line up says
    // hello again, read only now that reads go on, and never says `Lagged`.
    let id = flood.clone();
    let (lagged_at, hellos) = hub
        .wait("the flood told it lagged", SOON, move |seen| {
            let lagged_at = events_of(seen, &id).position(|event| matches!(event, TerminalEventKind::Lagged { .. }));
            (lagged_at.is_some() || seen.hellos.len() > 1).then_some((lagged_at, seen.hellos.len()))
        })
        .await;
    assert_eq!(hellos, 1, "the line was given up while it backed up");
    let lagged_at = lagged_at.expect("the flood told it lagged");
    tokio::time::sleep(Duration::from_secs(2)).await;
    hub.seen(|seen| {
        for event in events_of(seen, &flood) {
            if let TerminalEventKind::Data { data_b64, .. } = event {
                assert!(data_b64.len() <= TERMINAL_EVENT_BYTES_MOST.div_ceil(3) * 4, "a live event of more than 64 KiB");
            }
        }
        assert!(events_of(seen, &flood).skip(lagged_at + 1).all(|event| event.seq().is_none()), "output of the flood went after its `Lagged`");
    });
    // The quiet terminal is untouched.
    let mut other = Keys::new("viewer-quiet");
    other.type_in(&hub, &quiet, "echo quiet-$((4+4))\r");
    shows(&hub, &quiet, "quiet-8", 1).await;

    // Subscribed from the start: the window in bounded pieces, then live.
    // The node may still be going through the flood behind that window, and
    // lag again: told so, during the subscribe or after it, the hub starts
    // over. Output that stops with no `Lagged` said is a hole.
    let told_lagged = |seen: &Seen, id: &str| events_of(seen, id).filter(|event| matches!(event, TerminalEventKind::Lagged { .. })).count();
    let mut live = false;
    for again in 0..600 {
        let lags = hub.seen(|seen| told_lagged(seen, &flood));
        let (replay, gap) = subscribe(&hub, &flood, None).await;
        assert!(!gap);
        if !text_of(&replay).contains("FLOOD-DONE-9") || hub.seen(|seen| told_lagged(seen, &flood)) > lags {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        }
        assert!(replay.len() > 1, "the window came as one piece");
        let before = hub.seen(|seen| events_of(seen, &flood).count());
        keys.type_in(&hub, &flood, &format!("echo live-again-$((1000+{again}))\r"));
        let (id, said) = (flood.clone(), format!("live-again-{}", 1000 + again));
        live = hub
            .wait("live again, or told it lagged", SOON, move |seen| {
                let tail: Vec<TerminalEventKind> = events_of(seen, &id).skip(before).cloned().collect();
                if text_of(&tail).contains(&said) {
                    return Some(true);
                }
                (told_lagged(seen, &id) > lags).then_some(false)
            })
            .await;
        if live {
            break;
        }
    }
    assert!(live, "the flood never ended, or its terminal never went on live");
    // Live, it stays so: what it says next comes with no `Lagged` before it,
    // nor behind it (the status answers on the terminal's own lane).
    let (before, lags) = hub.seen(|seen| (events_of(seen, &flood).count(), told_lagged(seen, &flood)));
    keys.type_in(&hub, &flood, "echo still-live-$((6*7))\r");
    let id = flood.clone();
    hub.wait("the second echo, or told it lagged", SOON, move |seen| {
        let tail: Vec<TerminalEventKind> = events_of(seen, &id).skip(before).cloned().collect();
        (text_of(&tail).contains("still-live-42") || told_lagged(seen, &id) > lags).then_some(())
    })
    .await;
    status_of(&hub, &flood).await;
    assert_eq!(hub.seen(|seen| told_lagged(seen, &flood)), lags, "it lagged again once live");
    assert_eq!(hub.seen(|seen| seen.hellos.len()), 1, "the line was given up after it backed up");
}

/// A machine's clipboard: read by its own tool for the hub that asks, only
/// while remote commands are on (a machine that is watched alone is never
/// read, its tool never started), and every failure one of the fixed
/// reasons.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_machines_clipboard_is_read_only_while_remote_commands_are_on() {
    let scratch = Scratch::new("terminals-clipboard");
    let hub = Hub::start().await;
    std::fs::create_dir_all(scratch.dir.join("home")).unwrap();
    // An `xclip` of the test's own: it says each time it is started, and
    // gives what is in a file, or fails in words of its own.
    let bin = scratch.dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let (started, held) = (scratch.dir.join("started"), scratch.dir.join("held"));
    let script = format!("#!/bin/sh\necho \"$*\" >> '{}'\n[ -f '{held}' ] || {{ echo \"Error: Can't open display: private\" >&2; exit 1; }}\nexec cat '{held}'\n", started.display(), held = held.display());
    write_executable(&bin.join("xclip"), script);
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("PATH", path.as_str()), ("DISPLAY", ":97"), ("WAYLAND_DISPLAY", "")]);
    hub.hellos(1, SOON).await;
    assert!(hub.seen(|seen| seen.hellos[0].features.iter().any(|f| f == TERMINAL_CLIPBOARD_FEATURE)), "no `terminal_clipboard` in its hello");
    std::fs::write(&held, "echo one\necho $(two) `three`\n").unwrap();

    remote_commands(&hub, "settings-clipboard-off", false).await;
    assert_eq!(ask(&hub, |req| HubTerminalFrame::ClipboardRead { req }).await, TerminalReply::Failed { error: TERMINAL_REMOTE_OFF.into() });
    assert!(!started.exists(), "the clipboard's tool ran on a machine that is only watched");

    remote_commands(&hub, "settings-clipboard-on", true).await;
    let opened = session(ask(&hub, |req| HubTerminalFrame::Open { req, cwd: Some("~".into()), cols: 80, rows: 24, shell: Some("/bin/sh".into()) }).await);
    assert!(opened.clipboard_read, "a machine's terminal does not say its clipboard is read");
    let TerminalReply::Clipboard { text } = ask(&hub, |req| HubTerminalFrame::ClipboardRead { req }).await else { panic!("no clipboard") };
    assert_eq!(text.0, "echo one\necho $(two) `three`\n");
    assert_eq!(std::fs::read_to_string(&started).unwrap(), "-selection clipboard -o\n");

    std::fs::write(&held, "").unwrap();
    assert_eq!(ask(&hub, |req| HubTerminalFrame::ClipboardRead { req }).await, TerminalReply::Failed { error: TERMINAL_CLIPBOARD_EMPTY.into() });
    std::fs::remove_file(&held).unwrap();
    assert_eq!(ask(&hub, |req| HubTerminalFrame::ClipboardRead { req }).await, TerminalReply::Failed { error: TERMINAL_CLIPBOARD_UNAVAILABLE.into() });
}
