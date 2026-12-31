//! Opt-in prompt cache lifetime and pre-expiry idle compaction, in the
//! record:
//!
//! - `prompt_cache_ttl` (`5m` or `1h`) on a role (`role.create`,
//!   `role.update`, emptied by `clear`) and a thread's own
//!   (`thread.set_prompt_cache_ttl`, null back to its role's), said in its
//!   events; left out of old rows' JSON, read back as none;
//! - `workspace.set_idle_compact`: off by default, its lead and floor
//!   checked, unchanged skipped, said in its event; a thread's call asks
//!   the member first;
//! - which idle threads wait on background work
//!   (`SqliteStore::waiting_on_background_work`): a job of its own or whose
//!   end wakes it, an indefinite wait on helpers, a pending wake, a blocking
//!   wait; a plain idle thread does not.
//!
//! Run with `cargo test -p pill-record --test routines idle_compact::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

fn update(role: &RoleId) -> RoleUpdate {
    serde_json::from_value(json!({ "role": role })).unwrap()
}

fn role_row(w: &World, role: &RoleId) -> Role {
    w.store.find::<Role>(role.as_str()).unwrap().unwrap()
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

fn set_idle(mode: IdleCompactMode, lead_ms: Option<Millis>, min_tokens: Option<u64>) -> Command {
    Command::WorkspaceSetIdleCompact(SetIdleCompact { mode, lead_ms, min_tokens })
}

fn set_ttl(thread: &ThreadId, ttl: Option<PromptCacheTtl>) -> Command {
    Command::ThreadSetPromptCacheTtl(ThreadSetPromptCacheTtl { thread: thread.clone(), prompt_cache_ttl: ttl })
}

#[test]
fn the_lifetime_reads_as_the_cli_spells_it_and_nothing_else() {
    assert_eq!(serde_json::to_value(PromptCacheTtl::Long1h).unwrap(), json!("1h"));
    assert_eq!(serde_json::to_value(PromptCacheTtl::Short5m).unwrap(), json!("5m"));
    assert_eq!(serde_json::from_value::<PromptCacheTtl>(json!("1h")).unwrap(), PromptCacheTtl::Long1h);
    for bad in [json!("2h"), json!("1H"), json!(3600), json!("long1h")] {
        assert!(serde_json::from_value::<PromptCacheTtl>(bad.clone()).is_err(), "{bad}");
    }
    assert_eq!((PromptCacheTtl::Short5m.ttl_ms(), PromptCacheTtl::Long1h.ttl_ms()), (300_000, 3_600_000));
    assert_eq!((PromptCacheTtl::Short5m.as_str(), PromptCacheTtl::Long1h.as_str()), ("5m", "1h"));
    // `thread.set_prompt_cache_ttl` always says it: left out is refused,
    // null clears it.
    let thread = "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1";
    assert!(serde_json::from_value::<Command>(json!({ "name": "thread.set_prompt_cache_ttl", "args": { "thread": thread } })).is_err());
    let cleared = serde_json::from_value::<ThreadSetPromptCacheTtl>(json!({ "thread": thread, "prompt_cache_ttl": null })).unwrap();
    assert_eq!(cleared.prompt_cache_ttl, None);
}

#[test]
fn a_roles_lifetime_is_set_said_and_emptied() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    assert_eq!(role_row(&w, &workhorse).prompt_cache_ttl, None, "none by default");
    let old = serde_json::to_value(role_row(&w, &workhorse)).unwrap();
    assert!(old.get("prompt_cache_ttl").is_none(), "left out while none: {old}");

    let mut long = update(&workhorse);
    long.prompt_cache_ttl = Some(PromptCacheTtl::Long1h);
    let applied = w.ok(w.member(), Command::RoleUpdate(long.clone()));
    assert_eq!(role_row(&w, &workhorse).prompt_cache_ttl, Some(PromptCacheTtl::Long1h));
    let said = &events_of(&applied.events, EventKind::RoleUpdated)[0].detail;
    assert_eq!((said["prompt_cache_ttl"].clone(), said["was_prompt_cache_ttl"].clone()), (json!("1h"), json!(null)));

    let mut both = long.clone();
    both.clear = vec![RoleField::PromptCacheTtl];
    assert!(matches!(w.refused(w.member(), Command::RoleUpdate(both)), Rejected::Invalid { .. }), "set and emptied at once");

    let mut empty = update(&workhorse);
    empty.clear = vec![RoleField::PromptCacheTtl];
    w.ok(w.member(), Command::RoleUpdate(empty));
    assert_eq!(role_row(&w, &workhorse).prompt_cache_ttl, None);
    let read: RoleUpdate = serde_json::from_value(json!({ "role": workhorse, "clear": ["prompt_cache_ttl"] })).unwrap();
    assert_eq!(read.clear, vec![RoleField::PromptCacheTtl]);

    // Made with one.
    let made = w.role("Researcher", |create| create.prompt_cache_ttl = Some(PromptCacheTtl::Short5m));
    assert_eq!(role_row(&w, &made).prompt_cache_ttl, Some(PromptCacheTtl::Short5m));
}

#[test]
fn a_threads_own_lifetime_is_set_said_and_cleared() {
    let mut w = World::new();
    let t = w.thread(None, "Notes");
    assert_eq!(thread_row(&w, &t).prompt_cache_ttl, None);
    let applied = w.ok(w.member(), set_ttl(&t, Some(PromptCacheTtl::Long1h)));
    assert_eq!(applied.output, Output::Done);
    assert_eq!(events_of(&applied.events, EventKind::ThreadPromptCacheTtlSet)[0].detail["prompt_cache_ttl"], "1h");
    assert_eq!(thread_row(&w, &t).prompt_cache_ttl, Some(PromptCacheTtl::Long1h));
    assert!(matches!(w.ok(w.member(), set_ttl(&t, Some(PromptCacheTtl::Long1h))).output, Output::Skipped { .. }), "unchanged");
    // The thread itself may set its own.
    w.ok(World::agent(&t), set_ttl(&t, Some(PromptCacheTtl::Short5m)));
    assert_eq!(thread_row(&w, &t).prompt_cache_ttl, Some(PromptCacheTtl::Short5m));
    let cleared = w.ok(w.member(), set_ttl(&t, None));
    assert!(events_of(&cleared.events, EventKind::ThreadPromptCacheTtlSet)[0].detail["prompt_cache_ttl"].is_null());
    assert_eq!(thread_row(&w, &t).prompt_cache_ttl, None);
}

#[test]
fn idle_compaction_is_off_by_default_and_checked() {
    let mut w = World::new();
    assert_eq!(workspace(&w).idle_compact, IdleCompact::default());
    assert_eq!(workspace(&w).idle_compact.mode, IdleCompactMode::Off);
    let old = serde_json::to_value(workspace(&w)).unwrap();
    assert!(old.get("idle_compact").is_none(), "left out while off: {old}");
    let member = w.member();
    for (lead, floor) in [(Some(9_999), None), (Some(180_001), None), (None, Some(9_999))] {
        let refused = w.refused(member.clone(), set_idle(IdleCompactMode::Idle, lead, floor));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{lead:?} {floor:?}: {refused:?}");
    }
    assert_eq!(workspace(&w).idle_compact.mode, IdleCompactMode::Off);
    let done = w.ok(member.clone(), set_idle(IdleCompactMode::Idle, None, None));
    assert_eq!(done.output, Output::Done);
    let said = events_of(&done.events, EventKind::WorkspaceIdleCompactSet);
    assert_eq!(said[0].detail, json!({ "mode": "idle", "lead_ms": null, "min_tokens": null }));
    assert_eq!(workspace(&w).idle_compact.min_tokens(), IdleCompact::DEFAULT_MIN_TOKENS);
    assert!(matches!(w.ok(member.clone(), set_idle(IdleCompactMode::Idle, None, None)).output, Output::Skipped { .. }));
    w.ok(member.clone(), set_idle(IdleCompactMode::Waiting, Some(10_000), Some(10_000)));
    assert_eq!(workspace(&w).idle_compact, IdleCompact { mode: IdleCompactMode::Waiting, lead_ms: Some(10_000), min_tokens: Some(10_000) });
    w.ok(member.clone(), set_idle(IdleCompactMode::Waiting, Some(180_000), None));
    w.ok(member, set_idle(IdleCompactMode::Off, None, None));
    assert_eq!(workspace(&w).idle_compact, IdleCompact::default());
    // `mode` is always said.
    assert!(serde_json::from_value::<Command>(json!({ "name": "workspace.set_idle_compact", "args": {} })).is_err());
    for mode in ["off", "waiting", "idle"] {
        assert!(serde_json::from_value::<Command>(json!({ "name": "workspace.set_idle_compact", "args": { "mode": mode } })).is_ok(), "{mode}");
    }
}

#[test]
fn a_threads_change_to_idle_compaction_is_asked_of_the_member() {
    let mut w = World::new();
    let t = w.thread(None, "Helper");
    let asked = w.ok(World::agent(&t), set_idle(IdleCompactMode::Idle, None, None));
    let Output::Raised { ask } = asked.output else { panic!("asked of the member: {:?}", asked.output) };
    assert_eq!(ask.title, "Change when idle threads are compacted");
    assert_eq!(workspace(&w).idle_compact.mode, IdleCompactMode::Off, "not before his yes");
}

#[test]
fn which_idle_threads_wait_on_background_work() {
    let waits = |w: &World, t: &ThreadId| w.store.waiting_on_background_work(t).unwrap().unwrap();
    let mut w = World::new();
    let plain = w.thread(None, "Quiet");
    assert!(!waits(&w, &plain), "a plain idle thread");

    // A job of its own, queued.
    let building = w.thread(None, "Building");
    let job = |thread: &ThreadId| Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false });
    let id: JobId = made(&w.ok(w.member(), job(&building)));
    assert!(waits(&w, &building), "its own job");
    w.hub(Command::HubJobState(JobStateSet { job: id, state: JobState::Done, exit_code: Some(0), reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
    assert!(!waits(&w, &building), "its job done");

    // An indefinite wait on its helpers.
    let lead = w.thread(None, "Lead");
    w.ok(w.member(), Command::ThreadWaitHelpers(serde_json::from_value(json!({ "thread": lead, "indefinite": true })).unwrap()));
    assert!(waits(&w, &lead), "an indefinite wait");

    // A pending wake.
    let sleeper = w.thread(None, "Sleeper");
    w.ok(World::agent(&sleeper), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: sleeper.clone() }, due_at: Some(w.now + 3_600_000), event: None }));
    assert!(waits(&w, &sleeper), "a pending wake");

    assert!(!waits(&w, &plain), "still plain");
    assert_eq!(w.store.waiting_on_background_work(&"thr_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap()).unwrap(), None, "no such thread");
}

/// P2-1: the 1-hour cache is a paid cost setting, the member's alone, as a
/// role's context window and speed are. A thread never sets a role's
/// lifetime itself (set or emptied, on `role.create` or `role.update`: the
/// member is asked) nor turns its own to `1h`; it may go back to `5m` or
/// clear its own.
#[test]
fn a_thread_never_turns_on_the_hour_nor_sets_a_roles_lifetime() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let t = w.thread(Some(&launch), "Exports");
    let agent = World::agent(&t);

    // A role's lifetime, set or emptied: asked of the member, never applied
    // by the thread itself ([`World::role_change_asked`]: his no changes
    // nothing).
    for ttl in [PromptCacheTtl::Long1h, PromptCacheTtl::Short5m] {
        let mut set = update(&workhorse);
        set.prompt_cache_ttl = Some(ttl);
        w.role_change_asked(&t, set);
        assert_eq!(role_row(&w, &workhorse).prompt_cache_ttl, None, "{ttl:?}: never the thread's to set");
    }
    let mut long = update(&workhorse);
    long.prompt_cache_ttl = Some(PromptCacheTtl::Long1h);
    w.ok(w.member(), Command::RoleUpdate(long));
    let mut empty = update(&workhorse);
    empty.clear = vec![RoleField::PromptCacheTtl];
    w.role_change_asked(&t, empty);
    assert_eq!(role_row(&w, &workhorse).prompt_cache_ttl, Some(PromptCacheTtl::Long1h), "never the thread's to empty");

    let create = |ttl: PromptCacheTtl| {
        let mut create: RoleCreate = serde_json::from_value(json!({ "scope": { "kind": "project", "project": launch }, "name": "letters" })).unwrap();
        create.prompt_cache_ttl = Some(ttl);
        Command::RoleCreate(create)
    };
    for ttl in [PromptCacheTtl::Long1h, PromptCacheTtl::Short5m] {
        match w.send(agent.clone(), create(ttl)).map(|applied| applied.output) {
            Ok(Output::Raised { .. }) | Err(Rejected::MembersOnly { .. }) => {}
            other => panic!("{ttl:?} on role.create: asked of the member or refused, never made: {other:?}"),
        }
        assert!(!w.store.all::<Role>().unwrap().iter().any(|role| role.name == "letters"), "{ttl:?}: no role made");
    }

    // Its own: never the hour; five minutes or cleared, as it likes.
    assert!(matches!(w.refused(agent.clone(), set_ttl(&t, Some(PromptCacheTtl::Long1h))), Rejected::NotAllowed { .. }), "an agent's 1h");
    assert_eq!(thread_row(&w, &t).prompt_cache_ttl, None);
    w.ok(agent.clone(), set_ttl(&t, Some(PromptCacheTtl::Short5m)));
    assert_eq!(thread_row(&w, &t).prompt_cache_ttl, Some(PromptCacheTtl::Short5m));
    w.ok(agent.clone(), set_ttl(&t, None));
    assert_eq!(thread_row(&w, &t).prompt_cache_ttl, None);
    // The member's hour.
    w.ok(w.member(), set_ttl(&t, Some(PromptCacheTtl::Long1h)));
    assert_eq!(thread_row(&w, &t).prompt_cache_ttl, Some(PromptCacheTtl::Long1h));
}

