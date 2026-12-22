//! An item's `touches` name what its work changes, narrowly: a broad
//! folder (a repo, crate or app root, a `src`/`tests` folder, a feature
//! folder right under one) holds back every ready item beside it, so it is
//! refused where it is written:
//!
//! 1. `item.file` refuses a broad touch, saying why and what would do, and
//!    makes no item; specific files, nested leaf folders and `[]` pass.
//! 2. `item.set_scope` refuses one the same way and keeps the touches the
//!    item had; narrowing to leaf files, or `[]`, passes. Both take what
//!    their docs say: files, or folders 5+ levels deep, at most 32.
//! 3. Broad touches kept from before the check still read as kept; while
//!    one holds back five or more ready items the check-in's friction says
//!    so, until `item.set_scope` narrows it; five waiting on one leaf file
//!    is contention, never friction.
//! 4. A shallow touch (`Cargo.toml`, `src/lib.rs`) under a repo-root read
//!    grant holds back that file and the whole repo, never a file of that
//!    name in another folder; and a nested leaf folder anchored under a
//!    repo-root grant, though its path reads absolute, holds five sweeps
//!    back as contention, never friction, while a legacy broad touch so
//!    anchored is friction (`itm_01MAC66HXE3ZA88BEGBR789TRD`,
//!    `waves/active #44145`).
//!
//! `itm_01MAB789YF3VDDTE728Q4MAY97` (`waves/active #42864`).
//!
//! Run with `cargo test -p pill-record --test claims touch_path_validation::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{SqliteStore, EVENT_COALESCE_MS};
use serde_json::{json, Value};
use std::path::PathBuf;

const LEASE: Millis = 6 * HOUR;

/// The broad touches that held a whole queue back (the incident), and the
/// broad classes beside them.
const BROAD: &[&str] = &[
    "client/app/src/asks/",
    "client/app/src/attach/",
    "pill/client/app/src/design",
    "pill/client/app/src/asks",
    "pill/client/app/src/search",
    "pill/client/app/src/shell",
    "pill/client/app/src/deliverables",
    "pill/crates/hub/src/runner",
    "pill/crates/hub/src",
    "pill/client/app/test",
    "pill/crates/record/tests",
    "pill/client/app/e2e",
    "pill",
    "crates/hub",
    "pill/crates/record",
    "assets/press-kit",
    "pill/client/app/styles",
    "/Volumes/ExternalSSD/pill",
    "crates/hub/**",
    ".",
];

/// Narrow touches: specific files, scripts and nested leaf folders.
const NARROW: &[&str] = &[
    "pill/crates/hub/src/runner/mod.rs",
    "pill/client/app/src/asks/AskCard.tsx",
    "pill/client/app/src/asks/new-drawer",
    "pill/client/app/src/design/tokens",
    "pill/scripts/boat-rust",
    "Cargo.toml",
];

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn file_world(tag: &str) -> (World, PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-touch-paths-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(SqliteStore::open(&path).unwrap()), path)
}

fn invalid_saying(refused: &Rejected, words: &[&str]) {
    match refused {
        Rejected::Invalid { reason } => {
            for said in words {
                assert!(reason.contains(said), "`{said}` not in: {reason}");
            }
        }
        other => panic!("refused as {other:?}, not invalid"),
    }
}

/// An item held for `role`, touching `touches`, Hive's to place.
fn touching(outcome: &OutcomeId, role: &RoleId, title: &str, touches: &[&str]) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    file.touches = touches.iter().map(|t| t.to_string()).collect();
    file
}

fn items(w: &World) -> usize {
    w.store.all::<Item>().unwrap().len()
}

fn set_touches(item: &ItemId, touches: &[&str]) -> Command {
    command("item.set_scope", json!({ "item": item, "touches": touches }))
}

/// A project with an outcome and its workhorse.
fn launch(w: &mut World) -> (ProjectId, OutcomeId, RoleId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    (project, outcome, workhorse)
}

// ------------------------------------------------------------ (1) filing

#[test]
fn filing_an_item_touching_a_broad_folder_is_refused_and_makes_no_item() {
    let mut w = World::new();
    let (_, outcome, workhorse) = launch(&mut w);
    let before = items(&w);
    for broad in BROAD {
        let refused = w.refused(w.member(), Command::ItemFile(touching(&outcome, &workhorse, "Too broad", &["pill/crates/hub/src/jobs.rs", broad])));
        invalid_saying(&refused, &[&format!("`{broad}`"), "touches: []", "pill/client/app/src/asks/new-drawer"]);
        assert_eq!(items(&w), before, "{broad}: a refused filing made an item");
    }
    // Narrow touches, each kept as written; none at all is fine too.
    let (item, _) = w.file(w.member(), touching(&outcome, &workhorse, "Narrow", NARROW));
    assert_eq!(w.item(&item).touches, NARROW);
    let (none, _) = w.file(w.member(), touching(&outcome, &workhorse, "Unscoped", &[]));
    assert!(w.item(&none).touches.is_empty());
}

// ------------------------------------------------------- (2) setting scope

#[test]
fn setting_a_broad_touch_is_refused_and_keeps_what_the_item_had() {
    let mut w = World::new();
    let (_, outcome, workhorse) = launch(&mut w);
    let (item, _) = w.file(w.member(), touching(&outcome, &workhorse, "Runner fix", &["pill/crates/hub/src/runner/mod.rs"]));
    let kept = w.item(&item).touches;
    for broad in BROAD {
        let refused = w.refused(w.member(), set_touches(&item, &[broad]));
        invalid_saying(&refused, &[&format!("`{broad}`"), "touches: []"]);
        assert_eq!(w.item(&item).touches, kept, "{broad}: a refused scope changed the item");
    }
    // One broad touch among narrow ones refuses the whole list.
    let refused = w.refused(w.member(), set_touches(&item, &["pill/client/app/src/asks/AskCard.tsx", "pill/client/app/src/asks"]));
    invalid_saying(&refused, &["`pill/client/app/src/asks`", "right under `src`"]);
    assert_eq!(w.item(&item).touches, kept);
    // Narrow touches pass, as written; `[]` clears them.
    w.ok(w.member(), set_touches(&item, NARROW));
    assert_eq!(w.item(&item).touches, NARROW);
    w.ok(w.member(), set_touches(&item, &[]));
    assert!(w.item(&item).touches.is_empty());
}

/// What the `touches` docs say is what the record takes: a folder 5 levels
/// deep passes and one 4 deep is refused, a trailing `/` or a leading `./`
/// counting for neither; a file passes at any depth; at most 32, `[]`
/// clears and a list left out keeps. A refusal names the path as sent and
/// how deep it is.
#[test]
fn an_items_touches_are_taken_as_their_docs_say() {
    const DEEP: &[&str] = &["a/b/c/d/e", "a/b/c/d/f/", "./a/b/c/d/g", "Cargo.toml", "./README.md", "src/main.rs"];
    let mut w = World::new();
    let (_, outcome, workhorse) = launch(&mut w);
    let (item, _) = w.file(w.member(), touching(&outcome, &workhorse, "Deep enough", DEEP));
    assert_eq!(w.item(&item).touches, DEEP);
    for (shallow, depth) in [("a/b/c", 3), ("a/b/c/d", 4), ("a/b/c/d/", 4), ("./a/b/c/d", 4), ("./a/b/c/d/", 4)] {
        let said = [format!("`{shallow}`"), format!("a folder only {depth} levels deep"), "at least 5 levels deep".to_owned()];
        let said: Vec<&str> = said.iter().map(String::as_str).collect();
        invalid_saying(&w.refused(w.member(), Command::ItemFile(touching(&outcome, &workhorse, "Too shallow", &[shallow]))), &said);
        invalid_saying(&w.refused(w.member(), set_touches(&item, &[shallow])), &said);
        assert_eq!(w.item(&item).touches, DEEP, "{shallow}: a refused scope changed the item");
    }

    let many: Vec<String> = (0..33).map(|n| format!("src/f{n}.rs")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    invalid_saying(&w.refused(w.member(), set_touches(&item, &many)), &["at most 32"]);
    assert_eq!(w.item(&item).touches, DEEP);
    w.ok(w.member(), set_touches(&item, &many[..32]));
    assert_eq!(w.item(&item).touches, many[..32], "the list is replaced, not added to");
    w.ok(w.member(), command("item.set_scope", json!({ "item": item, "lanes": ["hub"] })));
    assert_eq!(w.item(&item).touches, many[..32], "left out, kept");
    w.ok(w.member(), set_touches(&item, &[]));
    assert!(w.item(&item).touches.is_empty(), "`[]` clears");
}

// --------------------------------------------- (3) kept from before, friction

/// The fan-out line the check-in's friction says for `touch`, blocking `n`.
fn fanout(n: usize, touch: &str) -> String {
    format!("{n} ready items blocked on touches `{touch}` under way — narrow to leaf files")
}

#[test]
fn a_broad_touch_kept_from_before_reads_as_kept_its_fanout_is_friction_until_narrowed() {
    let (mut w, path) = file_world("kept-broad");
    let (project, outcome, workhorse) = launch(&mut w);
    let (blocker, _) = w.file(w.member(), touching(&outcome, &workhorse, "Hub sweep", &["pill/crates/hub/src/jobs.rs"]));
    let worker = w.thread_in(&project, &workhorse, "Hub sweep");
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: blocker.clone(), thread: None, lease: LEASE }));
    assert_eq!(w.item(&blocker).claim.map(|c| c.thread), Some(worker.clone()), "the premise: claimed");

    // Kept before the check: a whole crate.
    let raw = rusqlite::Connection::open(&path).unwrap();
    let written = raw
        .execute("UPDATE r_item SET body = json_set(body, '$.touches', json(?1)) WHERE id = ?2", [r#"["pill/crates/hub"]"#, blocker.as_str()])
        .unwrap();
    assert_eq!(written, 1);
    drop(raw);
    assert_eq!(w.item(&blocker).touches, ["pill/crates/hub"], "read as kept, never refused");
    // A scope change that leaves touches out keeps them, unchecked.
    w.ok(w.member(), command("item.set_scope", json!({ "item": blocker, "lanes": ["hub"] })));
    assert_eq!(w.item(&blocker).touches, ["pill/crates/hub"], "a list left out is kept");

    let leaves = ["runner/mod.rs", "gateway.rs", "tools.rs", "files.rs", "board.rs"];
    let ready: Vec<ItemId> = leaves
        .iter()
        .map(|leaf| w.file(w.member(), touching(&outcome, &workhorse, &format!("Beside the sweep: {leaf}"), &[&format!("pill/crates/hub/src/{leaf}")])).0)
        .collect();
    let read = |w: &World| {
        let (digest, text) = w.store.check_in_digest(&project, w.now + EVENT_COALESCE_MS, None, Some(&pill_record::ReadGate::open())).unwrap();
        let conflicts: Vec<Option<String>> = ready
            .iter()
            .map(|id| digest.ready.iter().find(|r| r.item == *id).unwrap_or_else(|| panic!("{id} not ready in {text}")).conflict.clone())
            .collect();
        let fanouts: Vec<String> = digest.friction.iter().filter(|line| line.contains("narrow to leaf files")).cloned().collect();
        (conflicts, fanouts, text)
    };

    let (conflicts, fanouts, text) = read(&w);
    let crate_held = format!("claimed `{blocker}` touches `pill/crates/hub` under way");
    assert!(conflicts.iter().all(|c| c.as_deref() == Some(crate_held.as_str())), "named by the claimed item: {conflicts:?}");
    assert_eq!(fanouts, [fanout(5, "pill/crates/hub")], "{text}");
    assert!(text.contains(&fanout(5, "pill/crates/hub")), "the digest's text says it: {text}");

    // Four blocked is no fan-out yet.
    w.ok(w.member(), set_touches(&ready[4], &["pill/crates/record/src/check_in.rs"]));
    let (conflicts, fanouts, text) = read(&w);
    assert_eq!(conflicts[4], None, "{text}");
    assert!(fanouts.is_empty(), "{text}");
    w.ok(w.member(), set_touches(&ready[4], &["pill/crates/hub/src/board.rs"]));
    assert_eq!(read(&w).1, [fanout(5, "pill/crates/hub")]);

    // Narrowed to the file it changes: nothing beside it waits.
    w.ok(w.member(), set_touches(&blocker, &["pill/crates/hub/src/jobs.rs"]));
    assert_eq!(w.item(&blocker).touches, ["pill/crates/hub/src/jobs.rs"]);
    let (conflicts, fanouts, text) = read(&w);
    assert!(conflicts.iter().all(Option::is_none), "{conflicts:?}");
    assert!(fanouts.is_empty(), "{text}");
    // Five waiting on that one file is real contention, never friction.
    for item in &ready {
        w.ok(w.member(), set_touches(item, &["pill/crates/hub/src/jobs.rs"]));
    }
    let (conflicts, fanouts, text) = read(&w);
    let file_held = format!("claimed `{blocker}` touches `pill/crates/hub/src/jobs.rs` under way");
    assert!(conflicts.iter().all(|c| c.as_deref() == Some(file_held.as_str())), "{conflicts:?}");
    assert!(fanouts.is_empty(), "{text}");
}

// ------------------------- (4) shallow touches and anchored leaf folders

/// A repo root an item reads, as `item.paths` grants it.
const REPO_ROOT: &str = "/Volumes/ExternalSSD/pill";

/// What the check-in digest says beside one claimed item (`blocker`): each
/// ready item's conflict, the friction lines on broad touches, and its text.
struct Beside {
    blocker: ItemId,
    conflicts: Vec<Option<String>>,
    fanouts: Vec<String>,
    text: String,
}

/// One item on `claimed` (`(paths, touches)`) claimed by a workhorse, its
/// touches then set to `kept` straight in the record when given (a broad
/// touch kept from before the check), and ready items on each of `ready`
/// filed beside it.
fn beside(tag: &str, claimed: (&[&str], &[&str]), kept: Option<&str>, ready: &[(&[&str], &[&str])]) -> Beside {
    let (mut w, path) = file_world(tag);
    let (project, outcome, workhorse) = launch(&mut w);
    let on = |title: &str, (paths, touches): (&[&str], &[&str])| {
        let mut file = touching(&outcome, &workhorse, title, touches);
        file.paths = paths.iter().map(|p| p.to_string()).collect();
        file
    };
    let (blocker, _) = w.file(w.member(), on("Under way", claimed));
    let worker = w.thread_in(&project, &workhorse, "Under way");
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: blocker.clone(), thread: None, lease: LEASE }));
    assert_eq!(w.item(&blocker).claim.map(|c| c.thread), Some(worker), "the premise: claimed");
    if let Some(kept) = kept {
        let raw = rusqlite::Connection::open(&path).unwrap();
        let written = raw.execute("UPDATE r_item SET body = json_set(body, '$.touches', json(?1)) WHERE id = ?2", [kept, blocker.as_str()]).unwrap();
        assert_eq!(written, 1);
    }
    let items: Vec<ItemId> = ready.iter().enumerate().map(|(n, scope)| w.file(w.member(), on(&format!("Ready {n}"), *scope)).0).collect();
    let (digest, text) = w.store.check_in_digest(&project, w.now + EVENT_COALESCE_MS, None, Some(&pill_record::ReadGate::open())).unwrap();
    let conflicts = items
        .iter()
        .map(|id| digest.ready.iter().find(|r| r.item == *id).unwrap_or_else(|| panic!("{id} not ready in {text}")).conflict.clone())
        .collect();
    let fanouts = digest.friction.iter().filter(|line| line.contains("narrow to leaf files")).cloned().collect();
    Beside { blocker, conflicts, fanouts, text }
}

/// A ready item's conflict on `path`, held by the claimed item `blocker`.
fn held(blocker: &ItemId, path: &str) -> Option<String> {
    Some(format!("claimed `{blocker}` touches `{path}` under way"))
}

#[test]
fn a_shallow_touch_under_a_repo_grant_holds_back_its_own_file_never_one_of_that_name_elsewhere() {
    for (tag, shallow, elsewhere) in [("shallow-cargo", "Cargo.toml", "pill/crates/hub/Cargo.toml"), ("shallow-lib", "src/lib.rs", "pill/crates/hub/src/lib.rs")] {
        let own = format!("{REPO_ROOT}/{shallow}");
        let rooted_elsewhere = format!("{REPO_ROOT}/{elsewhere}");
        let ready: [(&[&str], &[&str]); 5] = [(&[own.as_str()], &[]), (&[], &[shallow]), (&[REPO_ROOT], &[]), (&[], &[elsewhere]), (&[rooted_elsewhere.as_str()], &[])];
        let said = beside(tag, (&[REPO_ROOT], &[shallow]), None, &ready);
        assert_eq!(
            said.conflicts,
            vec![held(&said.blocker, &own), held(&said.blocker, shallow), held(&said.blocker, &own), None, None],
            "`{shallow}` holds back its own file and the whole repo, never `{elsewhere}`: {}",
            said.text,
        );
        assert!(said.fanouts.is_empty(), "a file is contention, never friction: {}", said.text);
    }
}

#[test]
fn a_leaf_folder_anchored_under_a_repo_grant_holding_five_sweeps_back_is_contention_never_friction() {
    let leaf = "pill/client/app/src/asks/new-drawer";
    let sweep: (&[&str], &[&str]) = (&[REPO_ROOT], &[]);
    let sweeps = [sweep; 5];
    let said = beside("anchored-leaf", (&[REPO_ROOT], &[leaf]), None, &sweeps);
    let anchored = format!("{REPO_ROOT}/{leaf}");
    // Named by the claimed item, its words cut to the digest's length
    // (the path still whole): never weighed as friction either way.
    let named = format!("claimed `{}` touches `{anchored}`", said.blocker);
    assert!(said.conflicts.iter().all(|c| c.as_deref().is_some_and(|c| c.starts_with(&named) && c.ends_with('…'))), "{:?}\n{}", said.conflicts, said.text);
    assert!(said.fanouts.is_empty(), "a nested leaf folder blames nobody: {:?}\n{}", said.fanouts, said.text);

    // A broad touch kept from before, anchored the same way: friction.
    let said = beside("anchored-legacy", (&[REPO_ROOT], &[leaf]), Some(r#"["pill/crates/hub"]"#), &sweeps);
    let anchored = format!("{REPO_ROOT}/pill/crates/hub");
    assert_eq!(said.conflicts, vec![held(&said.blocker, &anchored); 5], "{}", said.text);
    // Its words, cut to the friction label's length, still name the path.
    assert_eq!(said.fanouts.len(), 1, "{:?}\n{}", said.fanouts, said.text);
    let line = &said.fanouts[0];
    assert!(line.starts_with(&format!("5 ready items blocked on touches `{anchored}`")) && line.ends_with(" — narrow to leaf files"), "{line}");
}

/// A broad path long enough that its holder's name pushes the digest's
/// words past their cut still holds five sweeps back as friction: the
/// friction weighs the path whole and with no holder, while each ready
/// item's conflict still names the claimed item that holds it.
#[test]
fn a_long_broad_path_named_by_its_holder_is_still_friction() {
    let long_root = format!("/Volumes/ExternalSSD/{}/pill", "a".repeat(70));
    let within: Vec<String> = ["runner.rs", "gateway.rs", "tools.rs", "files.rs", "board.rs"].iter().map(|leaf| format!("{long_root}/pill/crates/hub/src/{leaf}")).collect();
    let paths: Vec<[&str; 1]> = within.iter().map(|path| [path.as_str()]).collect();
    let ready: Vec<(&[&str], &[&str])> = paths.iter().map(|path| (&path[..], &[][..])).collect();
    let said = beside("long-broad", (&[long_root.as_str()], &[]), None, &ready);
    let words = format!("claimed `{}` touches `{long_root}` under way", said.blocker);
    assert!(words.chars().count() > 120, "the premise: past the digest's cut");
    assert!(said.conflicts.iter().all(|c| c.as_deref().is_some_and(|c| c.starts_with(&format!("claimed `{}` touches `", said.blocker)))), "named by the claimed item: {:?}", said.conflicts);
    assert_eq!(said.fanouts.len(), 1, "{:?}\n{}", said.fanouts, said.text);
    assert!(said.fanouts[0].starts_with("5 ready items blocked on touches `/Volumes/ExternalSSD/aaa") && said.fanouts[0].ends_with(" — narrow to leaf files"), "{}", said.fanouts[0]);
}
