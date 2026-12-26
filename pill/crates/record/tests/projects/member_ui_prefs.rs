//! A member's own UI preferences, kept on his member row (`ui_prefs`) and
//! synced to every device of his: Search's and the sidebar's order and
//! folding, and the models he starred. `member.set_ui_prefs` is a patch,
//! the member's alone, and never another's.
//!
//! Run with `cargo test -p pill-record --test projects member_ui_prefs::`.

use crate::common;

use std::collections::BTreeMap;

use common::*;
use pill_proto::command::*;
use pill_proto::ui_prefs::MemberSetUiPrefs;
use pill_proto::*;

fn me(w: &World) -> Member {
    w.store.find::<Member>(w.owner.as_str()).unwrap().expect("the owner's row")
}

fn prefs(w: &World) -> Option<MemberUiPrefs> {
    me(w).ui_prefs
}

fn set(patch: MemberSetUiPrefs) -> Command {
    Command::MemberSetUiPrefs(patch)
}

fn fav(harness: &str, model: &str) -> FavoriteModel {
    FavoriteModel { harness: harness.into(), model: model.into() }
}

fn favorites(list: Vec<FavoriteModel>) -> MemberSetUiPrefs {
    MemberSetUiPrefs { favorite_models: Some(list), ..Default::default() }
}

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-member-ui-prefs-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("record.db")
}

/// A member row written straight into the record (no command makes a
/// second member yet), as the hub's tests do.
fn another_member(path: &std::path::Path, id: &MemberId, revoked: bool) {
    let row = Member { id: id.clone(), name: "Bea".into(), role: MemberRole::Member, revoked, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute(
        "INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, ?3)",
        rusqlite::params![id.as_str(), serde_json::to_string(&row).unwrap(), revoked as i64],
    )
    .unwrap();
}

#[test]
fn a_fresh_member_has_no_prefs_and_an_older_row_reads_as_before() {
    let w = World::new();
    assert_eq!(prefs(&w), None, "every default");
    // A member row written before `ui_prefs` was kept reads, with none.
    let old = serde_json::json!({ "id": w.owner, "name": "The owner", "role": "owner", "revoked": false, "rev": 1, "created_rev": 1 });
    let row: Member = serde_json::from_value(old).unwrap();
    assert_eq!(row.ui_prefs, None);
    // And none is written back as no field at all.
    let back = serde_json::to_value(&row).unwrap();
    assert!(back.get("ui_prefs").is_none(), "{back}");
}

#[test]
fn each_field_is_set_alone_and_a_patch_never_clobbers_the_others() {
    let mut w = World::new();
    let done = w.ok(w.member(), set(MemberSetUiPrefs { search_order: Some(vec![SearchCategory::Tasks, SearchCategory::Threads]), ..Default::default() }));
    assert_eq!(events_of(&done.events, EventKind::MemberUiPrefsSet).len(), 1);
    // The ones left out follow in the default order.
    assert_eq!(prefs(&w).unwrap().search_order.unwrap(), [SearchCategory::Tasks, SearchCategory::Threads, SearchCategory::Discussions, SearchCategory::Outcomes]);

    w.ok(w.member(), set(MemberSetUiPrefs { sidebar_order: Some(vec![SidebarSection::Discussions]), ..Default::default() }));
    w.ok(w.member(), set(MemberSetUiPrefs { search_collapsed: Some(BTreeMap::from([(SearchCategory::Outcomes, true)])), ..Default::default() }));
    w.ok(w.member(), set(MemberSetUiPrefs { sidebar_collapsed: Some(BTreeMap::from([(SidebarSection::Outcomes, true)])), ..Default::default() }));
    w.ok(w.member(), set(favorites(vec![fav("codex", "gpt-6.1")])));

    let kept = prefs(&w).unwrap();
    assert_eq!(kept.search_order.unwrap()[0], SearchCategory::Tasks, "still as set first");
    assert_eq!(kept.sidebar_order.unwrap(), [SidebarSection::Discussions, SidebarSection::Outcomes]);
    assert_eq!(kept.search_collapsed.unwrap(), BTreeMap::from([(SearchCategory::Outcomes, true)]));
    assert_eq!(kept.sidebar_collapsed.unwrap(), BTreeMap::from([(SidebarSection::Outcomes, true)]));
    assert_eq!(kept.favorite_models.unwrap(), [fav("codex", "gpt-6.1")]);
}

#[test]
fn folding_merges_by_key_and_unfolding_is_dropped() {
    let mut w = World::new();
    let fold = |pairs: &[(SearchCategory, bool)]| set(MemberSetUiPrefs { search_collapsed: Some(pairs.iter().copied().collect()), ..Default::default() });
    w.ok(w.member(), fold(&[(SearchCategory::Tasks, true)]));
    w.ok(w.member(), fold(&[(SearchCategory::Threads, true)]));
    assert_eq!(prefs(&w).unwrap().search_collapsed.unwrap(), BTreeMap::from([(SearchCategory::Threads, true), (SearchCategory::Tasks, true)]));
    // Unfolded: gone from the map, the others kept.
    w.ok(w.member(), fold(&[(SearchCategory::Tasks, false)]));
    assert_eq!(prefs(&w).unwrap().search_collapsed.unwrap(), BTreeMap::from([(SearchCategory::Threads, true)]));
    // Unfolding what is not folded changes nothing.
    assert!(matches!(w.ok(w.member(), fold(&[(SearchCategory::Outcomes, false)])).output, Output::Skipped { .. }));
    // The last one unfolded: no map, and nothing else set, no prefs at all.
    w.ok(w.member(), fold(&[(SearchCategory::Threads, false)]));
    assert_eq!(prefs(&w), None);

    let side = |section: SidebarSection, folded: bool| set(MemberSetUiPrefs { sidebar_collapsed: Some(BTreeMap::from([(section, folded)])), ..Default::default() });
    w.ok(w.member(), side(SidebarSection::Discussions, true));
    w.ok(w.member(), side(SidebarSection::Outcomes, true));
    w.ok(w.member(), side(SidebarSection::Discussions, false));
    assert_eq!(prefs(&w).unwrap().sidebar_collapsed.unwrap(), BTreeMap::from([(SidebarSection::Outcomes, true)]));
}

#[test]
fn what_is_not_a_preference_is_refused_and_nothing_changes() {
    let mut w = World::new();
    w.ok(w.member(), set(favorites(vec![fav("codex", "gpt-6.1")])));
    let before = prefs(&w);
    let refused = [
        MemberSetUiPrefs { search_order: Some(vec![]), ..Default::default() },
        MemberSetUiPrefs { sidebar_order: Some(vec![]), ..Default::default() },
        MemberSetUiPrefs { search_order: Some(vec![SearchCategory::Tasks, SearchCategory::Tasks]), ..Default::default() },
        MemberSetUiPrefs { sidebar_order: Some(vec![SidebarSection::Outcomes, SidebarSection::Discussions, SidebarSection::Outcomes]), ..Default::default() },
        favorites(vec![fav("codex", "m"); 101]),
        favorites(vec![fav("", "m")]),
        favorites(vec![fav("   ", "m")]),
        favorites(vec![fav("codex", "")]),
        favorites(vec![fav(&"h".repeat(65), "m")]),
        favorites(vec![fav("codex", &"m".repeat(201))]),
        favorites(vec![fav("co\u{0}dex", "m")]),
        favorites(vec![fav("codex", "gpt\n6")]),
        // A good field beside a bad one: the whole patch is refused.
        MemberSetUiPrefs { search_order: Some(vec![SearchCategory::Outcomes]), favorite_models: Some(vec![fav("", "x")]), ..Default::default() },
    ];
    for patch in refused {
        let why = w.refused(w.member(), set(patch.clone()));
        assert!(matches!(why, Rejected::Invalid { .. }), "{patch:?}: {why:?}");
        assert_eq!(prefs(&w), before, "{patch:?} changed them");
    }
    // At the edges: kept.
    w.ok(w.member(), set(favorites(vec![fav(&"h".repeat(64), &"m".repeat(200))])));
    let hundred: Vec<FavoriteModel> = (0..100).map(|n| fav("codex", &format!("model-{n}"))).collect();
    w.ok(w.member(), set(favorites(hundred)));
    assert_eq!(prefs(&w).unwrap().favorite_models.unwrap().len(), 100);
    // An unknown category never reads.
    assert!(serde_json::from_value::<MemberSetUiPrefs>(serde_json::json!({ "search_order": ["inbox"] })).is_err());
    assert!(serde_json::from_value::<MemberSetUiPrefs>(serde_json::json!({ "sidebar_collapsed": { "tasks": true } })).is_err());
}

#[test]
fn favorites_keep_their_order_once_each_and_clear_to_empty() {
    let mut w = World::new();
    let list = vec![fav("codex", "gpt:6.1/terra"), fav("claude-code", "opus"), fav(" codex ", " gpt:6.1/terra "), fav("antigravity", "gemini/4:neon"), fav("claude-code", "opus")];
    w.ok(w.member(), set(favorites(list)));
    assert_eq!(prefs(&w).unwrap().favorite_models.unwrap(), [fav("codex", "gpt:6.1/terra"), fav("claude-code", "opus"), fav("antigravity", "gemini/4:neon")]);
    // The same list in another order is another list.
    w.ok(w.member(), set(favorites(vec![fav("claude-code", "opus"), fav("codex", "gpt:6.1/terra")])));
    assert_eq!(prefs(&w).unwrap().favorite_models.unwrap(), [fav("claude-code", "opus"), fav("codex", "gpt:6.1/terra")]);
    // Cleared: an empty list, kept as one.
    let cleared = w.ok(w.member(), set(favorites(vec![])));
    assert_eq!(events_of(&cleared.events, EventKind::MemberUiPrefsSet).len(), 1);
    assert_eq!(prefs(&w).unwrap().favorite_models, Some(vec![]));
    assert!(matches!(w.ok(w.member(), set(favorites(vec![]))).output, Output::Skipped { .. }), "cleared again");
}

#[test]
fn nothing_given_or_nothing_changed_is_skipped_with_no_event() {
    let mut w = World::new();
    let empty = w.ok(w.member(), set(MemberSetUiPrefs::default()));
    assert!(matches!(empty.output, Output::Skipped { .. }));
    assert!(events_of(&empty.events, EventKind::MemberUiPrefsSet).is_empty());
    w.ok(w.member(), set(MemberSetUiPrefs { search_order: Some(vec![SearchCategory::Outcomes]), ..Default::default() }));
    let rev = me(&w).rev;
    // The same order, said in full or in part, is the order kept.
    for again in [vec![SearchCategory::Outcomes], vec![SearchCategory::Outcomes, SearchCategory::Discussions, SearchCategory::Threads, SearchCategory::Tasks]] {
        let applied = w.ok(w.member(), set(MemberSetUiPrefs { search_order: Some(again.clone()), ..Default::default() }));
        assert!(matches!(applied.output, Output::Skipped { .. }), "{again:?}");
        assert!(events_of(&applied.events, EventKind::MemberUiPrefsSet).is_empty());
    }
    assert_eq!(me(&w).rev, rev, "nothing written");
    // The default order, said, is kept as said.
    w.ok(w.member(), set(MemberSetUiPrefs { sidebar_order: Some(DEFAULT_SIDEBAR_ORDER.to_vec()), ..Default::default() }));
    assert_eq!(prefs(&w).unwrap().sidebar_order.unwrap(), DEFAULT_SIDEBAR_ORDER);
}

#[test]
fn only_the_member_sets_them_and_only_on_his_own_row() {
    // A thread's tool since TP-3: asked of the member when uninstructed
    // (this test drives an idle worker thread); on a direct-instruction
    // turn it applies via `DirectAuth` (`15a35edd89`).
    assert!(!human_only("member.set_ui_prefs"), "a thread's tool (TP-3)");
    assert!(thread_may_send("member.set_ui_prefs"), "offered to a thread (TP-3)");
    let spec = registry().into_iter().find(|spec| spec.name == "member.set_ui_prefs").expect("member.set_ui_prefs");
    assert_eq!(spec.caller, Caller::Member);
    assert!(spec.args["properties"].get("member").is_none(), "it names no member: {}", spec.args);

    let path = temp_db("who");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Print quotes");
    let patch = || set(MemberSetUiPrefs { search_order: Some(vec![SearchCategory::Tasks]), ..Default::default() });
    assert!(matches!(w.ok(World::agent(&worker), patch()).output, Output::Raised { .. }), "a thread's is asked of the member");
    w.refused(Actor::Hub, patch());
    assert_eq!(prefs(&w), None);

    // A second member sets his own; the owner's stays as it was.
    let bea: MemberId = IdGen::new().id(1_900_000_000_200);
    another_member(&path, &bea, false);
    w.ok(Actor::Member { member: bea.clone() }, patch());
    let bea_row = w.store.find::<Member>(bea.as_str()).unwrap().unwrap();
    assert_eq!(bea_row.ui_prefs.unwrap().search_order.unwrap()[0], SearchCategory::Tasks);
    assert_eq!(prefs(&w), None, "the owner's were never touched");
    w.ok(w.member(), set(favorites(vec![fav("codex", "m")])));
    let bea_row = w.store.find::<Member>(bea.as_str()).unwrap().unwrap();
    assert_eq!(bea_row.ui_prefs.unwrap().favorite_models, None, "nor his by the owner's");

    // A revoked member sets nothing.
    let gone: MemberId = IdGen::new().id(1_900_000_000_300);
    another_member(&path, &gone, true);
    let why = w.refused(Actor::Member { member: gone.clone() }, patch());
    let said = why.to_string();
    assert!(said.contains("revoked") || said.contains("no longer has access"), "{why:?}");
    assert_eq!(w.store.find::<Member>(gone.as_str()).unwrap().unwrap().ui_prefs, None);
    // A member with no row has none to change.
    w.refused(Actor::Member { member: IdGen::new().id(1_900_000_000_400) }, patch());
}

#[test]
fn the_prefs_outlive_a_reopen_and_sync_with_the_member_row() {
    let path = temp_db("reopen");
    let owner = {
        let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
        w.ok(w.member(), set(MemberSetUiPrefs { sidebar_order: Some(vec![SidebarSection::Discussions]), favorite_models: Some(vec![fav("codex", "gpt:6/x")]), ..Default::default() }));
        w.owner.clone()
    };
    let store = pill_record::SqliteStore::open(&path).unwrap();
    let row = store.find::<Member>(owner.as_str()).unwrap().unwrap();
    let kept = row.ui_prefs.clone().unwrap();
    assert_eq!(kept.sidebar_order.unwrap(), [SidebarSection::Discussions, SidebarSection::Outcomes]);
    assert_eq!(kept.favorite_models.unwrap(), [fav("codex", "gpt:6/x")]);
    // A device catching up is sent the member row with them on it.
    let (_, rows) = store.rows_in(SyncCollection::Core).unwrap();
    let synced = rows.iter().any(|r| matches!(r, AnyRow::Member(m) if m.ui_prefs == row.ui_prefs));
    assert!(synced, "the member row with its prefs is synced");
    // As the wire carries it.
    let wire = serde_json::to_value(&row).unwrap();
    assert_eq!(wire["ui_prefs"], serde_json::json!({ "sidebar_order": ["discussions", "outcomes"], "favorite_models": [{ "harness": "codex", "model": "gpt:6/x" }] }));
}

/// A member row a later release wrote, its prefs naming a category and a
/// section this build does not know, still reads (as the hub reads it to
/// let the member in, and every thread's sight reads every member): the
/// unknown values are dropped. What a member sends stays strict.
#[test]
fn a_row_a_later_release_wrote_reads_with_its_unknown_prefs_dropped() {
    let path = temp_db("later");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let later: MemberId = IdGen::new().id(1_900_000_000_500);
    let body = serde_json::json!({
        "id": later, "name": "Later", "role": "member", "revoked": false, "rev": 1, "created_rev": 1,
        "ui_prefs": {
            "search_order": ["files", "tasks"],
            "search_collapsed": { "files": true, "tasks": true },
            "sidebar_order": ["pinned", "discussions"],
            "sidebar_collapsed": { "pinned": true }
        }
    });
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![later.as_str(), body.to_string()]).unwrap();
    let row = w.store.find::<Member>(later.as_str()).unwrap().expect("the row reads");
    let kept = row.ui_prefs.expect("its known prefs");
    assert_eq!(kept.search_order, Some(vec![SearchCategory::Tasks]));
    assert_eq!(kept.search_collapsed, Some(BTreeMap::from([(SearchCategory::Tasks, true)])));
    assert_eq!(kept.sidebar_order, Some(vec![SidebarSection::Discussions]));
    assert_eq!(kept.sidebar_collapsed, None);
    assert!(w.store.all::<Member>().unwrap().iter().any(|m| m.id == later), "every member still reads");
    // All unknown: no order.
    let only: MemberUiPrefs = serde_json::from_value(serde_json::json!({ "search_order": ["files"] })).unwrap();
    assert_eq!(only.search_order, None);
    // He sets his prefs from what this build knows, over what was kept.
    w.ok(Actor::Member { member: later.clone() }, set(MemberSetUiPrefs { sidebar_collapsed: Some(BTreeMap::from([(SidebarSection::Outcomes, true)])), ..Default::default() }));
    let kept = w.store.find::<Member>(later.as_str()).unwrap().unwrap().ui_prefs.unwrap();
    assert_eq!(kept.search_order, Some(vec![SearchCategory::Tasks]), "kept as read");
    assert_eq!(kept.sidebar_collapsed, Some(BTreeMap::from([(SidebarSection::Outcomes, true)])));
    // `files` and `pinned` sent by a member: refused, as the command reads them.
    for bad in [serde_json::json!({ "search_order": ["files"] }), serde_json::json!({ "sidebar_collapsed": { "pinned": true } })] {
        let sent = serde_json::from_value::<Command>(serde_json::json!({ "name": "member.set_ui_prefs", "args": bad.clone() }));
        assert!(sent.is_err(), "{bad}");
    }
}

fn hide(outcomes: Option<bool>, threads: Option<bool>, discussions: Option<bool>) -> Command {
    set(MemberSetUiPrefs { hide_settled_outcomes: outcomes, hide_settled_threads: threads, hide_settled_discussions: discussions, ..Default::default() })
}

/// Hiding Settled outcomes, threads or discussions: off by default, each
/// switch set alone without touching the others or any other pref, the
/// same switch again skipped, and every switch off (nothing else set)
/// back to no prefs at all.
#[test]
fn hide_settled_switches_set_alone_skip_repeats_and_clear_back_to_none() {
    let mut w = World::new();
    assert_eq!(prefs(&w), None, "every switch off by default");

    let on = w.ok(w.member(), hide(Some(true), None, None));
    assert_eq!(events_of(&on.events, EventKind::MemberUiPrefsSet).len(), 1);
    let kept = prefs(&w).unwrap();
    assert!(kept.hide_settled_outcomes && !kept.hide_settled_threads && !kept.hide_settled_discussions);

    w.ok(w.member(), set(favorites(vec![fav("codex", "gpt-6.1")])));
    w.ok(w.member(), hide(None, Some(true), None));
    w.ok(w.member(), hide(None, None, Some(true)));
    let kept = prefs(&w).unwrap();
    assert!(kept.hide_settled_outcomes && kept.hide_settled_threads && kept.hide_settled_discussions);
    assert_eq!(kept.favorite_models, Some(vec![fav("codex", "gpt-6.1")]), "never clobbered");

    // The same switch again: skipped, nothing written.
    let rev = me(&w).rev;
    let again = w.ok(w.member(), hide(Some(true), Some(true), None));
    assert!(matches!(again.output, Output::Skipped { .. }));
    assert!(events_of(&again.events, EventKind::MemberUiPrefsSet).is_empty());
    assert_eq!(me(&w).rev, rev);

    // One off: the others kept.
    w.ok(w.member(), hide(None, Some(false), None));
    let kept = prefs(&w).unwrap();
    assert!(kept.hide_settled_outcomes && !kept.hide_settled_threads && kept.hide_settled_discussions);
    // A switch never touches the other prefs, nor they the switches.
    w.ok(w.member(), set(MemberSetUiPrefs { sidebar_order: Some(vec![SidebarSection::Discussions]), ..Default::default() }));
    assert!(prefs(&w).unwrap().hide_settled_outcomes);

    // Every switch off: none of them is written, while what else is kept stays (the order, and the starred models
    // emptied to `[]`, which is kept as a list); only with nothing else kept does the last switch off leave no prefs
    // (`fresh`, below).
    w.ok(w.member(), set(MemberSetUiPrefs { favorite_models: Some(vec![]), ..Default::default() }));
    w.ok(w.member(), hide(Some(false), None, Some(false)));
    let left = prefs(&w).unwrap();
    assert!(!left.hide_settled_outcomes && !left.hide_settled_threads && !left.hide_settled_discussions);
    assert!(left.sidebar_order.is_some(), "the order stays: {left:?}");
    let wire = serde_json::to_value(me(&w)).unwrap();
    assert!(wire["ui_prefs"].get("hide_settled_outcomes").is_none(), "off is never written: {wire}");

    let mut fresh = World::new();
    fresh.ok(fresh.member(), hide(None, None, Some(true)));
    assert_eq!(serde_json::to_value(me(&fresh)).unwrap()["ui_prefs"], serde_json::json!({ "hide_settled_discussions": true }));
    fresh.ok(fresh.member(), hide(None, None, Some(false)));
    assert_eq!(prefs(&fresh), None, "the last switch off: no prefs");
    assert!(serde_json::to_value(me(&fresh)).unwrap().get("ui_prefs").is_none());
    // Off while already off: skipped.
    assert!(matches!(fresh.ok(fresh.member(), hide(Some(false), Some(false), Some(false))).output, Output::Skipped { .. }));
}

/// A member sends a switch as `true` or `false`, never anything else; a
/// row a later release wrote, with a switch in a shape this build does
/// not know, still reads (the switch off).
#[test]
fn hide_settled_switches_are_strict_when_sent_and_tolerant_when_kept() {
    for bad in [serde_json::json!({ "hide_settled_outcomes": "true" }), serde_json::json!({ "hide_settled_threads": 1 }), serde_json::json!({ "hide_settled_discussions": { "on": true } })] {
        let sent = serde_json::from_value::<Command>(serde_json::json!({ "name": "member.set_ui_prefs", "args": bad.clone() }));
        assert!(sent.is_err(), "{bad}");
    }
    let path = temp_db("hide-later");
    let w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let later: MemberId = IdGen::new().id(1_900_000_000_600);
    let body = serde_json::json!({
        "id": later, "name": "Later", "role": "member", "revoked": false, "rev": 1, "created_rev": 1,
        "ui_prefs": { "hide_settled_outcomes": "sometimes", "hide_settled_threads": null, "hide_settled_discussions": true }
    });
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![later.as_str(), body.to_string()]).unwrap();
    let kept = w.store.find::<Member>(later.as_str()).unwrap().expect("the row reads").ui_prefs.expect("its known prefs");
    assert!(!kept.hide_settled_outcomes && !kept.hide_settled_threads && kept.hide_settled_discussions);
}

/// A revoked member turns no switch on, and another member's switch
/// never moves the owner's.
#[test]
fn hide_settled_switches_are_refused_for_a_revoked_member_and_never_cross_members() {
    let path = temp_db("hide-who");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let gone: MemberId = IdGen::new().id(1_900_000_000_700);
    another_member(&path, &gone, true);
    let why = w.refused(Actor::Member { member: gone.clone() }, hide(Some(true), Some(true), Some(true)));
    let said = why.to_string();
    assert!(said.contains("revoked") || said.contains("no longer has access"), "{why:?}");
    assert_eq!(w.store.find::<Member>(gone.as_str()).unwrap().unwrap().ui_prefs, None);

    let bea: MemberId = IdGen::new().id(1_900_000_000_800);
    another_member(&path, &bea, false);
    w.ok(Actor::Member { member: bea.clone() }, hide(None, Some(true), None));
    assert!(w.store.find::<Member>(bea.as_str()).unwrap().unwrap().ui_prefs.unwrap().hide_settled_threads);
    assert_eq!(prefs(&w), None, "the owner's were never touched");
}

fn sections(waiting: Option<bool>, hide_working: Option<bool>, hide_snoozed: Option<bool>) -> Command {
    set(MemberSetUiPrefs { show_waiting_section: waiting, hide_working_section: hide_working, hide_snoozed_threads: hide_snoozed, ..Default::default() })
}

/// The sidebar's section switches (Waiting shown, Working hidden, Snoozed
/// hidden): off by default, each set alone without touching the others or
/// the hide-settled switches, the same again skipped, every one off back
/// to no prefs at all; strict when sent, tolerant when kept.
#[test]
fn sidebar_section_switches_set_alone_skip_repeats_and_clear_back_to_none() {
    let mut w = World::new();
    assert_eq!(prefs(&w), None, "every switch off by default");

    let on = w.ok(w.member(), sections(Some(true), None, None));
    assert_eq!(events_of(&on.events, EventKind::MemberUiPrefsSet).len(), 1);
    let kept = prefs(&w).unwrap();
    assert!(kept.show_waiting_section && !kept.hide_working_section && !kept.hide_snoozed_threads);

    w.ok(w.member(), hide(None, Some(true), None));
    w.ok(w.member(), sections(None, Some(true), Some(true)));
    let kept = prefs(&w).unwrap();
    assert!(kept.show_waiting_section && kept.hide_working_section && kept.hide_snoozed_threads);
    assert!(kept.hide_settled_threads, "a hide-settled switch is never clobbered");

    let rev = me(&w).rev;
    let again = w.ok(w.member(), sections(Some(true), Some(true), None));
    assert!(matches!(again.output, Output::Skipped { .. }));
    assert_eq!(me(&w).rev, rev);

    w.ok(w.member(), sections(Some(false), None, None));
    let kept = prefs(&w).unwrap();
    assert!(!kept.show_waiting_section && kept.hide_working_section && kept.hide_snoozed_threads);
    let wire = serde_json::to_value(me(&w)).unwrap();
    assert!(wire["ui_prefs"].get("show_waiting_section").is_none(), "off is never written: {wire}");

    w.ok(w.member(), sections(None, Some(false), Some(false)));
    w.ok(w.member(), hide(None, Some(false), None));
    assert_eq!(prefs(&w), None, "the last switch off: no prefs");

    for bad in [serde_json::json!({ "show_waiting_section": "true" }), serde_json::json!({ "hide_working_section": 1 }), serde_json::json!({ "hide_snoozed_threads": { "on": true } })] {
        let sent = serde_json::from_value::<Command>(serde_json::json!({ "name": "member.set_ui_prefs", "args": bad.clone() }));
        assert!(sent.is_err(), "{bad}");
    }
    let path = temp_db("sections-later");
    let w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let later: MemberId = IdGen::new().id(1_900_000_000_900);
    let body = serde_json::json!({
        "id": later, "name": "Later", "role": "member", "revoked": false, "rev": 1, "created_rev": 1,
        "ui_prefs": { "show_waiting_section": "sometimes", "hide_working_section": null, "hide_snoozed_threads": true }
    });
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![later.as_str(), body.to_string()]).unwrap();
    let kept = w.store.find::<Member>(later.as_str()).unwrap().expect("the row reads").ui_prefs.expect("its known prefs");
    assert!(!kept.show_waiting_section && !kept.hide_working_section && kept.hide_snoozed_threads);
}

fn looks(patch: serde_json::Value) -> Command {
    serde_json::from_value(serde_json::json!({ "name": "member.set_ui_prefs", "args": { "appearance": patch } })).unwrap_or_else(|e| panic!("{e}"))
}

fn kept_looks(w: &World) -> serde_json::Value {
    serde_json::to_value(me(w)).unwrap()["ui_prefs"]["appearance"].clone()
}

fn own_theme(id: &str) -> serde_json::Value {
    let side = serde_json::json!({ "ground": "#101112", "panel": "#181a1b", "control": "#222426", "text": "#f0f0f0", "text_muted": "#9a9a9a" });
    serde_json::json!({ "id": id, "name": "Mine", "dark": side, "light": side })
}

/// How the app looks: each field set alone beside the other prefs, the
/// same again skipped, a field cleared by `null`, one of the member's own
/// themes made, used and dropped, and all back to no prefs; kept over a
/// reopen. (`pill_proto::ui_prefs` holds every rule of it.)
#[test]
fn an_appearance_is_patched_skipped_when_unchanged_and_cleared_back_to_none() {
    let path = temp_db("looks");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let on = w.ok(w.member(), looks(serde_json::json!({ "theme": "nord", "accent": "#a1b2c3" })));
    assert_eq!(events_of(&on.events, EventKind::MemberUiPrefsSet).len(), 1);
    w.ok(w.member(), hide(None, Some(true), None));
    w.ok(w.member(), looks(serde_json::json!({ "code_font": "fira_code" })));
    assert_eq!(kept_looks(&w), serde_json::json!({ "theme": "nord", "accent": "#A1B2C3", "code_font": "fira_code" }));
    assert!(prefs(&w).unwrap().hide_settled_threads, "never clobbered");

    // The same said again, a default over a default, or nothing: skipped.
    let rev = me(&w).rev;
    for same in [serde_json::json!({ "accent": "#A1B2C3" }), serde_json::json!({ "ui_font": "instrument_sans", "terminal_sync": true, "custom_themes": [] }), serde_json::json!({ "ui_font": null }), serde_json::json!({})] {
        let again = w.ok(w.member(), looks(same.clone()));
        assert!(matches!(again.output, Output::Skipped { .. }), "{same}");
        assert!(events_of(&again.events, EventKind::MemberUiPrefsSet).is_empty(), "{same}");
    }
    assert_eq!(me(&w).rev, rev, "nothing written");

    // His own theme, made and used in one change; refused where it is not there.
    w.ok(w.member(), looks(serde_json::json!({ "theme": "custom:mine", "custom_themes": [own_theme("mine"), own_theme("two")] })));
    let before = prefs(&w);
    assert_eq!(before.as_ref().unwrap().appearance.as_ref().unwrap().custom_themes.as_ref().unwrap()[0].dark.panel, "#181A1B");
    for bad in [serde_json::json!({ "theme": "custom:gone" }), serde_json::json!({ "accent": "url(x)" }), serde_json::json!({ "code_wrap": true, "custom_themes": [own_theme("a"), own_theme("a")] })] {
        let why = w.refused(w.member(), looks(bad.clone()));
        assert!(matches!(why, Rejected::Invalid { .. }), "{bad}: {why:?}");
        assert_eq!(prefs(&w), before, "{bad} changed them");
    }
    // Closed, then opened again.
    w.store = pill_record::SqliteStore::in_memory().unwrap();
    w.store = pill_record::SqliteStore::open(&path).unwrap();
    assert_eq!(prefs(&w), before, "kept over a reopen");

    // The theme in use dropped from the list: back to Pill's own.
    w.ok(w.member(), looks(serde_json::json!({ "custom_themes": [own_theme("two")] })));
    assert_eq!(prefs(&w).unwrap().appearance.unwrap().theme, None);
    w.ok(w.member(), looks(serde_json::json!({ "accent": null, "code_font": null, "custom_themes": null })));
    assert!(serde_json::to_value(me(&w)).unwrap()["ui_prefs"].get("appearance").is_none(), "nothing left of it");
    w.ok(w.member(), hide(None, Some(false), None));
    assert_eq!(prefs(&w), None);
}

/// A member row whose appearance a later release wrote still reads, what
/// this build does not know dropped, and his other prefs change over it.
#[test]
fn a_later_releases_appearance_never_fails_the_member_row() {
    for (at, (kept, want)) in [
        (serde_json::json!({ "theme": { "id": "later" }, "ui_font": "later_sans", "accent": "moss", "custom_themes": [{ "id": "x" }], "later": [1] }), serde_json::json!({ "accent": "moss" })),
        (serde_json::json!("later"), serde_json::Value::Null),
        (serde_json::json!([1, 2]), serde_json::Value::Null),
    ]
    .into_iter()
    .enumerate()
    {
        let path = temp_db(&format!("looks-later-{at}"));
        let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
        let later: MemberId = IdGen::new().id(1_900_000_001_000);
        let body = serde_json::json!({
            "id": later, "name": "Later", "role": "member", "revoked": false, "rev": 1, "created_rev": 1,
            "ui_prefs": { "hide_settled_threads": true, "appearance": kept }
        });
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![later.as_str(), body.to_string()]).unwrap();
        let row = w.store.find::<Member>(later.as_str()).unwrap().expect("the row reads");
        assert!(row.ui_prefs.as_ref().unwrap().hide_settled_threads);
        assert_eq!(serde_json::to_value(&row.ui_prefs.unwrap().appearance).unwrap(), want);
        w.ok(Actor::Member { member: later.clone() }, hide(Some(true), None, None));
        assert!(w.store.find::<Member>(later.as_str()).unwrap().unwrap().ui_prefs.unwrap().hide_settled_outcomes);
    }
}

/// A thread's change of a member's screens that his yes would refuse is
/// refused before it is asked; one it would take is asked in words that say
/// what it lets go; and with nobody's word on the turn, one that some
/// member could take is asked still.
#[test]
fn a_threads_appearance_no_yes_could_apply_is_refused_before_it_is_asked() {
    let path = temp_db("looks-asked");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Print quotes");
    let seventeen: Vec<serde_json::Value> = (0..17).map(|n| own_theme(&format!("t{n}"))).collect();
    for bad in [
        serde_json::json!({ "accent": "#12345" }),
        serde_json::json!({ "theme": "Not An Id" }),
        serde_json::json!({ "theme": "custom:mine" }),
        serde_json::json!({ "custom_themes": [own_theme("Bad Id")] }),
        serde_json::json!({ "custom_themes": seventeen }),
    ] {
        let why = w.refused(World::agent(&worker), looks(bad.clone()));
        assert!(matches!(why, Rejected::Invalid { .. }), "{bad}: {why:?}");
    }
    assert!(matches!(w.refused(World::agent(&worker), set(MemberSetUiPrefs { search_order: Some(vec![]), ..Default::default() })), Rejected::Invalid { .. }), "every preference, not the appearance alone");
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing was asked");

    // Bea has the theme and the owner has not: either may answer.
    let bea: MemberId = IdGen::new().id(1_900_000_001_100);
    another_member(&path, &bea, false);
    w.ok(Actor::Member { member: bea }, looks(serde_json::json!({ "custom_themes": [own_theme("mine")] })));
    assert!(matches!(w.ok(World::agent(&worker), looks(serde_json::json!({ "theme": "custom:mine" }))).output, Output::Raised { .. }));

    // One that only lets go says so, in the ask as it is kept.
    let Output::Raised { ask } = w.ok(World::agent(&worker), looks(serde_json::json!({ "custom_themes": null }))).output else { panic!("asked of the member") };
    let said = serde_json::to_string(&ask).unwrap();
    assert!(said.contains("custom themes none") && !said.contains("As asked"), "{said}");
    assert!(said.contains("Change how your screens look and are laid out"), "{said}");
}

/// What the ask a thread's change raises says it would be, as its text and
/// as its rows are kept.
fn asked_after(w: &mut World, thread: &ThreadId, patch: serde_json::Value) -> (String, String) {
    let Output::Raised { ask } = w.ok(World::agent(thread), looks(patch.clone())).output else { panic!("{patch} is asked of the member") };
    let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!("a change: {:?}", ask.parts[0].spec) };
    (after.clone(), serde_json::to_string(&ask.parts[0].blocks).unwrap())
}

fn called(id: &str, name: &str) -> serde_json::Value {
    let mut theme = own_theme(id);
    theme["name"] = name.into();
    theme
}

/// A thread's shorter list of the member's own themes deletes those it
/// leaves out: the ask names each, and says so when the one in use goes.
/// One it gives another version of is named as changed. A list that does
/// neither, or a change of anything else, says nothing of it.
#[test]
fn an_ask_names_the_custom_themes_a_yes_would_delete() {
    let path = temp_db("looks-removed");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Print quotes");
    let (forest, ocean, dusk) = (called("forest", "Forest"), called("ocean", "Ocean"), called("dusk", "Dusk"));
    w.ok(w.member(), looks(serde_json::json!({ "theme": "custom:ocean", "custom_themes": [forest, ocean, dusk] })));

    for (patch, removed) in [
        // One not in use; the one in use; the one in use as another is chosen.
        (serde_json::json!({ "custom_themes": [ocean, dusk] }), Some("Forest")),
        (serde_json::json!({ "custom_themes": [dusk] }), Some("Forest, Ocean (in use, so the theme goes back to the default)")),
        (serde_json::json!({ "theme": "nord", "custom_themes": [dusk] }), Some("Forest, Ocean")),
        // All of them replaced by one new, and all let go.
        (serde_json::json!({ "custom_themes": [called("new", "New")] }), Some("Forest, Ocean (in use, so the theme goes back to the default), Dusk")),
        (serde_json::json!({ "custom_themes": null, "theme": null }), Some("Forest, Ocean, Dusk")),
        (serde_json::json!({ "custom_themes": [] , "theme": "pill" }), Some("Forest, Ocean, Dusk")),
        // None goes: one added, another order, and no list at all.
        (serde_json::json!({ "custom_themes": [dusk, ocean, forest, called("new", "New")] }), None),
        (serde_json::json!({ "accent": "moss" }), None),
    ] {
        let (after, rows) = asked_after(&mut w, &worker, patch.clone());
        match removed {
            Some(names) => {
                assert!(after.ends_with(&format!("; Custom themes removed: {names}")), "{patch}: {after}");
                assert!(rows.contains("Custom themes removed") && rows.contains(names), "{patch}: {rows}");
            }
            None => assert!(!after.contains("removed") && !rows.contains("removed"), "{patch}: {after} {rows}"),
        }
        assert!(!after.contains("themes changed") && !rows.contains("themes changed"), "{patch}: {after} {rows}");
    }

    // Another name, or other colors alone, under an id he has: that theme is overwritten, and said by the name he knows.
    let mut repainted = forest.clone();
    repainted["dark"]["panel"] = "#334455".into();
    for (themes, said) in [
        (serde_json::json!([forest, called("ocean", "Deep ocean"), dusk]), "; Custom themes changed: Ocean"),
        (serde_json::json!([repainted, ocean, dusk]), "; Custom themes changed: Forest"),
        (serde_json::json!([repainted, ocean]), "; Custom themes removed: Dusk; Custom themes changed: Forest"),
    ] {
        let (after, rows) = asked_after(&mut w, &worker, serde_json::json!({ "custom_themes": themes }));
        assert!(after.ends_with(said), "{after}");
        assert!(rows.contains("Custom themes changed"), "{rows}");
    }

    // With nobody's word on the turn any member may answer: each one's own are named, with whose they are.
    let bea: MemberId = IdGen::new().id(1_900_000_001_200);
    another_member(&path, &bea, false);
    let (after, _) = asked_after(&mut w, &worker, serde_json::json!({ "custom_themes": [ocean, dusk] }));
    assert!(after.ends_with("; Custom themes removed: The owner: Forest"), "Bea has none to lose: {after}");
    w.ok(Actor::Member { member: bea }, looks(serde_json::json!({ "custom_themes": [called("sand", "Sand")] })));
    let (after, _) = asked_after(&mut w, &worker, serde_json::json!({ "custom_themes": [ocean, dusk] }));
    assert!(after.contains("The owner: Forest") && after.contains("Bea: Sand"), "{after}");
}

/// An empty accent goes back to the default, and the ask says so: alone, and
/// beside another field.
#[test]
fn an_ask_says_an_empty_accent_goes_back_to_the_default() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Print quotes");
    w.ok(w.member(), looks(serde_json::json!({ "accent": "moss" })));
    assert_eq!(asked_after(&mut w, &worker, serde_json::json!({ "accent": "" })).0, "Appearance: accent back to the default");
    assert_eq!(asked_after(&mut w, &worker, serde_json::json!({ "accent": "", "code_wrap": true })).0, "Appearance: accent back to the default, code wrap on");
}

/// Raises a thread's change of the member's own themes.
fn themes_asked(w: &mut World, thread: &ThreadId, themes: serde_json::Value) -> Ask {
    let Output::Raised { ask } = w.ok(World::agent(thread), looks(serde_json::json!({ "custom_themes": themes }))).output else { panic!("asked of the member") };
    *ask
}

fn say_yes(w: &mut World, who: &MemberId, ask: &Ask) -> Applied {
    let answer = AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, note: String::new(), through: "web".into(), expect_rev: None };
    w.ok(Actor::Member { member: who.clone() }, Command::AskAnswer(answer))
}

fn themes_of(w: &World, who: &MemberId) -> Vec<String> {
    let row = w.store.find::<Member>(who.as_str()).unwrap().unwrap();
    row.ui_prefs.and_then(|p| p.appearance).and_then(|a| a.custom_themes).unwrap_or_default().into_iter().map(|t| t.name).collect()
}

/// A yes that lapses: nothing of `who`'s prefs moves, the ask is closed
/// saying why, and the thread that asked is told, with no theme's name.
fn lapses(w: &mut World, who: &MemberId, thread: &ThreadId, ask: &Ask, why: &str) {
    let before = w.store.find::<Member>(who.as_str()).unwrap().unwrap().ui_prefs;
    let done = say_yes(w, who, ask);
    assert!(events_of(&done.events, EventKind::SettingChanged).is_empty() && events_of(&done.events, EventKind::MemberUiPrefsSet).is_empty(), "{why}: {:?}", done.events);
    assert_eq!(w.store.find::<Member>(who.as_str()).unwrap().unwrap().ui_prefs, before, "{why}: left as it was");
    let kept = w.ask(&ask.id);
    assert_eq!(kept.state, AskState::Withdrawn, "{why}");
    assert!(serde_json::to_string(&kept).unwrap().contains("Your custom themes are not as they were when this was asked"), "{why}: {kept:?}");
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    let told = serde_json::to_string(&row.queued).unwrap();
    assert!(told.contains("was not made") && told.contains("member_set_ui_prefs"), "{why}: {told}");
    for name in ["Forest", "Dusk", "Sand"] {
        assert!(!told.contains(name), "{why}: tells `{name}`: {told}");
    }
}

fn applies(w: &mut World, who: &MemberId, ask: &Ask, names: &[&str], why: &str) {
    let done = say_yes(w, who, ask);
    assert_eq!(events_of(&done.events, EventKind::SettingChanged).len(), 1, "{why}: {:?}", done.events);
    assert_ne!(w.ask(&ask.id).state, AskState::Withdrawn, "{why}");
    assert_eq!(themes_of(w, who), names, "{why}");
}

/// A yes never deletes a theme the ask did not say: one the member made
/// while it waited lapses it. What he did since that costs him nothing
/// unsaid does not: a theme deleted, another preference set, a release's
/// news read.
#[test]
fn a_theme_made_while_an_ask_waits_is_never_deleted_by_its_yes() {
    let mut w = World::new();
    let owner = w.owner.clone();
    let worker = w.thread(None, "Paint the app");
    let (forest, ocean, dusk, new) = (called("forest", "Forest"), called("ocean", "Ocean"), called("dusk", "Dusk"), called("new", "New"));
    w.ok(w.member(), looks(serde_json::json!({ "custom_themes": [forest] })));

    // Only adds one, as asked; then he makes Dusk, and uses it.
    let ask = themes_asked(&mut w, &worker, serde_json::json!([forest, new]));
    w.ok(w.member(), looks(serde_json::json!({ "theme": "custom:dusk", "custom_themes": [forest, dusk] })));
    lapses(&mut w, &owner, &worker, &ask, "Dusk made since");
    assert_eq!(prefs(&w).unwrap().appearance.unwrap().theme.as_deref(), Some("custom:dusk"));

    // One that said it deletes Forest, and never Dusk, made again since.
    w.ok(w.member(), looks(serde_json::json!({ "custom_themes": [forest] })));
    let ask = themes_asked(&mut w, &worker, serde_json::json!([]));
    w.ok(w.member(), looks(serde_json::json!({ "custom_themes": [forest, dusk] })));
    lapses(&mut w, &owner, &worker, &ask, "Forest was said, Dusk was not");

    // Asked anew, it says both, and is made: other prefs set since are no change to them.
    let ask = themes_asked(&mut w, &worker, serde_json::json!([new]));
    let rev = me(&w).rev;
    w.ok(w.member(), looks(serde_json::json!({ "accent": "moss" })));
    w.ok(w.member(), hide(None, Some(true), None));
    w.ok(w.member(), Command::MemberWhatsNewSeen(MemberWhatsNewSeen { version: "1.2.3".into() }));
    assert!(me(&w).rev > rev, "his row moved on");
    applies(&mut w, &owner, &ask, &["New"], "nothing of his themes moved");

    // One it said is gone already: the yes costs him less than it said.
    w.ok(w.member(), looks(serde_json::json!({ "custom_themes": [forest, ocean] })));
    let ask = themes_asked(&mut w, &worker, serde_json::json!([new]));
    w.ok(w.member(), looks(serde_json::json!({ "custom_themes": [ocean] })));
    applies(&mut w, &owner, &ask, &["New"], "Forest deleted by him since");

    // A change with no list never lapses for his themes.
    let Output::Raised { ask } = w.ok(World::agent(&worker), looks(serde_json::json!({ "accent": "rust" }))).output else { panic!("asked") };
    w.ok(w.member(), looks(serde_json::json!({ "custom_themes": [new, dusk] })));
    applies(&mut w, &owner, &ask, &["New", "Dusk"], "an accent alone");
}

/// A theme given anew under an id he has is overwritten by the yes, as the
/// ask said; one he edited while it waited, its name or its colors alone, is
/// not the one it said, and lapses it.
#[test]
fn a_theme_edited_while_an_ask_waits_is_never_overwritten_by_its_yes() {
    let mut w = World::new();
    let owner = w.owner.clone();
    let worker = w.thread(None, "Paint the app");
    let forest = called("forest", "Forest");
    let mut repainted = forest.clone();
    repainted["light"]["text"] = "#223344".into();

    let wanted = serde_json::json!([called("forest", "Pine")]);
    for (edit, why) in [(&repainted, "repainted, its name kept"), (&called("forest", "Old forest"), "renamed")] {
        w.ok(w.member(), looks(serde_json::json!({ "custom_themes": [forest] })));
        let ask = themes_asked(&mut w, &worker, wanted.clone());
        assert!(serde_json::to_string(&ask).unwrap().contains("Custom themes changed: Forest"), "{ask:?}");
        w.ok(w.member(), looks(serde_json::json!({ "custom_themes": [edit] })));
        lapses(&mut w, &owner, &worker, &ask, why);
    }

    // Given as he has it, so nothing was said of it; edited since, the yes would undo that.
    w.ok(w.member(), looks(serde_json::json!({ "custom_themes": [forest] })));
    let ask = themes_asked(&mut w, &worker, serde_json::json!([forest, called("new", "New")]));
    w.ok(w.member(), looks(serde_json::json!({ "custom_themes": [repainted] })));
    lapses(&mut w, &owner, &worker, &ask, "his edit since would be undone");

    // Left as it was: overwritten, as the ask said.
    let ask = themes_asked(&mut w, &worker, wanted);
    applies(&mut w, &owner, &ask, &["Pine"], "as he read it");
}

/// An ask names no member, so any may answer: one whose own themes it did
/// not say loses none by his yes. One whose themes it said is held to them.
#[test]
fn a_members_yes_never_deletes_themes_the_ask_said_only_of_another() {
    let path = temp_db("looks-other-yes");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let owner = w.owner.clone();
    let worker = w.thread(None, "Paint the app");
    let bea: MemberId = IdGen::new().id(1_900_000_001_300);
    another_member(&path, &bea, false);
    let (forest, sand, new) = (called("forest", "Forest"), called("sand", "Sand"), called("new", "New"));
    w.ok(w.member(), looks(serde_json::json!({ "custom_themes": [forest] })));

    // Bea had none when it was asked, so it said only the owner's; Bea makes Sand, then answers.
    let ask = themes_asked(&mut w, &worker, serde_json::json!([new]));
    w.ok(Actor::Member { member: bea.clone() }, looks(serde_json::json!({ "custom_themes": [sand] })));
    lapses(&mut w, &bea, &worker, &ask, "only Forest was said");
    assert_eq!((themes_of(&w, &owner), themes_of(&w, &bea)), (vec!["Forest".to_owned()], vec!["Sand".to_owned()]));

    // Asked anew it says both, each held to their own: Bea's yes moves Bea's alone.
    let ask = themes_asked(&mut w, &worker, serde_json::json!([new]));
    applies(&mut w, &bea, &ask, &["New"], "Sand was said of Bea");
    assert_eq!(themes_of(&w, &owner), ["Forest"]);

    // On the owner's word, asked for his approvals say so, it says his themes alone, though anyone may answer.
    w.ok(Actor::Member { member: bea.clone() }, looks(serde_json::json!({ "custom_themes": [sand] })));
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    let talk = w.thread(None, "Repaint it");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: talk.clone(), text: "Keep only New".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: talk.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let ask = themes_asked(&mut w, &talk, serde_json::json!([new]));
    let said = serde_json::to_string(&ask).unwrap();
    assert!(said.contains("Custom themes removed: Forest") && !said.contains("Sand"), "{said}");
    let before = w.store.find::<Member>(bea.as_str()).unwrap().unwrap().ui_prefs;
    let done = say_yes(&mut w, &bea, &ask);
    assert!(events_of(&done.events, EventKind::MemberUiPrefsSet).is_empty(), "{:?}", done.events);
    assert_eq!(w.store.find::<Member>(bea.as_str()).unwrap().unwrap().ui_prefs, before, "Sand is Bea's still");
    assert_eq!(w.ask(&ask.id).state, AskState::Withdrawn);
}

/// Answers only: none by default, on for the member who chose it and for no
/// other, beside his other switches, the same again skipped, off back to
/// none; strict when sent, tolerant when kept.
#[test]
fn answers_only_is_the_members_own_and_clears_back_to_none() {
    let answers = |on: bool| set(MemberSetUiPrefs { answers_only: Some(on), ..Default::default() });
    let path = temp_db("answers");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let bea: MemberId = IdGen::new().id(1_900_000_000_850);
    another_member(&path, &bea, false);
    assert_eq!(prefs(&w), None);

    w.ok(w.member(), hide(None, Some(true), None));
    let on = w.ok(w.member(), answers(true));
    assert_eq!(events_of(&on.events, EventKind::MemberUiPrefsSet).len(), 1);
    assert_eq!(serde_json::to_value(me(&w)).unwrap()["ui_prefs"], serde_json::json!({ "hide_settled_threads": true, "answers_only": true }));
    assert_eq!(w.store.find::<Member>(bea.as_str()).unwrap().unwrap().ui_prefs, None, "another member's screens are theirs");

    let rev = me(&w).rev;
    let again = w.ok(w.member(), answers(true));
    assert!(matches!(again.output, Output::Skipped { .. }));
    assert_eq!(me(&w).rev, rev);

    w.ok(w.member(), hide(None, Some(false), None));
    assert_eq!(prefs(&w).unwrap().answers_only, Some(true), "left out, kept");
    w.ok(w.member(), answers(false));
    assert_eq!(prefs(&w), None, "off, with nothing else kept: no prefs");

    for bad in [serde_json::json!("true"), serde_json::json!(1), serde_json::json!({ "on": true })] {
        let sent = serde_json::from_value::<Command>(serde_json::json!({ "name": "member.set_ui_prefs", "args": { "answers_only": bad.clone() } }));
        assert!(sent.is_err(), "{bad}");
    }
    let path = temp_db("answers-later");
    let w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let later: MemberId = IdGen::new().id(1_900_000_000_901);
    let body = serde_json::json!({
        "id": later, "name": "Later", "role": "member", "revoked": false, "rev": 1, "created_rev": 1,
        "ui_prefs": { "answers_only": { "mode": "later" }, "hide_snoozed_threads": true }
    });
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![later.as_str(), body.to_string()]).unwrap();
    let kept = w.store.find::<Member>(later.as_str()).unwrap().expect("the row reads").ui_prefs.expect("its known prefs");
    assert_eq!(kept.answers_only, None);
    assert!(kept.hide_snoozed_threads);
}
