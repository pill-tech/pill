use super::*;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use pill_proto::wire::{GitBundlePiece, GitBundleStaged};

/// A folder of the test's own, removed when it ends.
struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        let dir = std::env::temp_dir().join(unique_name("pill-hub-gho-"));
        std::fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn handoff(id: &str, project: &str, branch: &str, commit: &str, at: i64) -> Handoff {
    Handoff {
        id: id.into(),
        project: project.into(),
        repo: "https://github.com/o/r".into(),
        branch: branch.into(),
        commit: commit.into(),
        base_commit: "b".repeat(40),
        base_ref: "origin/main".into(),
        origin_url: Some("https://github.com/o/r.git".into()),
        source_thread: "thr_01JD0000000000000000000009".into(),
        item: Some("itm_01JD00000000000000000000IT".into()),
        note: None,
        commit_count: 2,
        subjects: vec!["C2".into(), "C1".into()],
        files: vec!["a.rs".into()],
        dirty: false,
        bundle_bytes: 3,
        bundle_sha256: "c".repeat(64),
        created_at: at,
        expires_at: at + TTL_MS,
        auto: false,
    }
}

fn keep(store: &Store, tmp: &Tmp, h: &Handoff) {
    let incoming = tmp.0.join(unique_name("in-"));
    std::fs::write(&incoming, b"abc").unwrap();
    store.insert(h, &incoming).unwrap();
    assert!(!incoming.exists(), "moved into place");
}

#[test]
fn handoffs_are_kept_found_by_commit_prefix_and_held_to_their_project() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let (c2, c3) = (format!("abcdef1{}", "0".repeat(33)), format!("abcdef2{}", "1".repeat(33)));
    keep(&store, &tmp, &handoff("gho_1", "prj_a", "feat/x", &c2, 1_000));
    keep(&store, &tmp, &handoff("gho_2", "prj_a", "feat/x", &c3, 2_000));
    keep(&store, &tmp, &handoff("gho_3", "prj_b", "feat/x", &c3, 3_000));
    let now = 5_000;
    // By id, and never another project's.
    assert_eq!(resolve(&store, "prj_a", Some("gho_1"), None, None, now).unwrap().commit, c2);
    assert!(resolve(&store, "prj_b", Some("gho_1"), None, None, now).is_err(), "project B never sees A's handoff");
    assert!(resolve(&store, "prj_a", Some("gho_3"), None, None, now).is_err(), "project A never sees B's handoff");
    // By branch and a commit prefix, as a merge note names one.
    assert_eq!(resolve(&store, "prj_a", None, Some("feat/x"), Some("abcdef1"), now).unwrap().id, "gho_1");
    assert_eq!(resolve(&store, "prj_a", None, Some("feat/x"), Some("ABCDEF2"), now).unwrap().id, "gho_2");
    assert_eq!(resolve(&store, "prj_a", None, Some("feat/x"), Some(&c2), now).unwrap().id, "gho_1");
    let ambiguous = resolve(&store, "prj_a", None, Some("feat/x"), Some("abcdef"), now).unwrap_err();
    assert!(ambiguous.contains("7 to 40"), "{ambiguous}");
    assert!(resolve(&store, "prj_a", None, None, Some("abcdef0"), now).unwrap_err().contains("no handoff at"));
    // A prefix two handoffs share is refused, not guessed.
    keep(&store, &tmp, &handoff("gho_4", "prj_a", "feat/y", &format!("abcdef1{}", "f".repeat(33)), 2_500));
    let both = resolve(&store, "prj_a", None, None, Some("abcdef1"), now).unwrap_err();
    assert!(both.contains("more than one"), "{both}");
    // By branch alone: the newest.
    assert_eq!(resolve(&store, "prj_a", None, Some("feat/x"), None, now).unwrap().id, "gho_2");
    assert!(resolve(&store, "prj_a", None, Some("feat/none"), None, now).is_err());
    // Unsafe names never reach the store.
    for bad in ["--all", "a..b", "x@{1}"] {
        assert!(resolve(&store, "prj_a", None, Some(bad), None, now).is_err(), "{bad}");
    }
    assert!(resolve(&store, "prj_a", None, Some("feat/x"), Some("zzzzzzz"), now).is_err());
    assert!(resolve(&store, "prj_a", None, None, None, now).is_err());
    // Lists: newest first, narrowed, held to the project.
    let listed = store.list("prj_a", &Filter { limit: 10, ..Filter::default() }, now).unwrap();
    assert_eq!(listed.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["gho_4", "gho_2", "gho_1"]);
    let listed = store.list("prj_b", &Filter { limit: 10, ..Filter::default() }, now).unwrap();
    assert_eq!(listed.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["gho_3"]);
    let listed = store.list("prj_a", &Filter { branch: Some("feat/x".into()), limit: 1, ..Filter::default() }, now).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(store.list("prj_a", &Filter { item: Some("itm_other".into()), limit: 10, ..Filter::default() }, now).unwrap().len(), 0);
    assert_eq!(store.list("prj_a", &Filter { repo: Some("o/r".into()), limit: 10, ..Filter::default() }, now).unwrap().len(), 3);
    // Bundles are the hub user's alone.
    let path = store.bundle_path("prj_a", "gho_1");
    assert_eq!(std::fs::read(&path).unwrap(), b"abc");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
    }
    // A bundle path never leaves its folder, whatever the names say.
    assert!(store.bundle_path("../../etc", "../passwd").starts_with(tmp.0.join("git-handoffs")));
    // The JSON a tool answers with names the handoff, never a key.
    let shown = resolve(&store, "prj_a", Some("gho_1"), None, None, now).unwrap().json(true, true);
    assert_eq!(shown["handoff"], "gho_1");
    assert_eq!(shown["subjects"], json!(["C2", "C1"]));
}

/// A list narrowed by the thread that made a handoff, its item and its
/// commit, alone or together; the hub's own backups among them only when
/// asked, an item's or a thread's alike; each narrowing served by an
/// index of the project's handoffs.
#[test]
fn handoffs_are_listed_by_their_thread_item_and_commit_and_auto_ones_only_when_asked() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let (worker, other) = ("thr_01JD00000000000000000000W1", "thr_01JD00000000000000000000W2");
    let item = "itm_01JD00000000000000000000IT";
    let (c1, c2) = (format!("aaaaaaa{}", "1".repeat(33)), format!("bbbbbbb{}", "2".repeat(33)));
    let made = |id: &str, thread: &str, commit: &str, at: i64, item: Option<&str>, auto: bool| Handoff { source_thread: thread.into(), item: item.map(str::to_owned), auto, ..handoff(id, "prj_a", "feat/x", commit, at) };
    keep(&store, &tmp, &made("gho_pub", worker, &c1, 1_000, Some(item), false));
    keep(&store, &tmp, &made("gho_auto", worker, &c2, 2_000, Some(item), true));
    keep(&store, &tmp, &made("gho_bare", worker, &c2, 2_500, None, true));
    keep(&store, &tmp, &made("gho_other", other, &c1, 3_000, None, false));
    keep(&store, &tmp, &Handoff { source_thread: worker.into(), ..handoff("gho_elsewhere", "prj_b", "feat/x", &c2, 3_500) });
    let ids = |filter: Filter| -> Vec<String> { store.list("prj_a", &Filter { limit: 10, ..filter }, 4_000).unwrap().into_iter().map(|h| h.id).collect() };
    let thread = |t: &str| Some(t.to_owned());

    // By thread: its own alone, auto ones only when asked; never another
    // project's.
    assert_eq!(ids(Filter { thread: thread(worker), ..Filter::default() }), ["gho_pub"]);
    assert_eq!(ids(Filter { thread: thread(worker), include_auto: true, ..Filter::default() }), ["gho_bare", "gho_auto", "gho_pub"]);
    assert_eq!(ids(Filter { thread: thread(other), include_auto: true, ..Filter::default() }), ["gho_other"]);
    assert!(ids(Filter { thread: thread("thr_01JD00000000000000000000W9"), include_auto: true, ..Filter::default() }).is_empty());
    // By item: the published one, and its backup only when asked.
    assert_eq!(ids(Filter { item: Some(item.into()), ..Filter::default() }), ["gho_pub"]);
    assert_eq!(ids(Filter { item: Some(item.into()), include_auto: true, ..Filter::default() }), ["gho_auto", "gho_pub"]);
    // By commit, and all together.
    assert!(ids(Filter { commit: Some("bbbbbbb".into()), ..Filter::default() }).is_empty());
    assert_eq!(ids(Filter { commit: Some("bbbbbbb".into()), include_auto: true, ..Filter::default() }), ["gho_bare", "gho_auto"]);
    assert_eq!(ids(Filter { thread: thread(worker), item: Some(item.into()), commit: Some(c2.clone()), include_auto: true, ..Filter::default() }), ["gho_auto"]);
    assert!(ids(Filter { thread: thread(other), item: Some(item.into()), include_auto: true, ..Filter::default() }).is_empty());
    // Never resolved by its branch or commit: by its id alone.
    assert!(resolve(&store, "prj_a", None, Some("feat/x"), Some("bbbbbbb"), 4_000).is_err());
    assert_eq!(resolve(&store, "prj_a", Some("gho_auto"), None, None, 4_000).unwrap().item.as_deref(), Some(item));

    // The tool reads `thread` as a list narrowed to it.
    let filter = filter_of(&json!({ "thread": worker, "item": item, "include_auto": true })).unwrap();
    assert_eq!((filter.thread.as_deref(), filter.item.as_deref(), filter.include_auto), (Some(worker), Some(item), true));
    assert_eq!(filter_of(&json!({})).unwrap().thread, None);
    let list = specs().into_iter().find(|spec| spec.name == LIST).unwrap();
    assert!(list.input.to_string().contains("\"thread\""), "{}", list.input);

    // Each narrowing has its index.
    let db = store.db();
    let mut indexes: Vec<String> = db.prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'git_handoffs'").unwrap().query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    indexes.sort();
    for wanted in ["git_handoffs_item", "git_handoffs_thread"] {
        assert!(indexes.iter().any(|name| name == wanted), "{wanted}: {indexes:?}");
    }
    // As `Store::list` asks, auto ones and all: by thread, and by item.
    let plan = |narrowed: &str| -> Vec<String> {
        let sql = format!("EXPLAIN QUERY PLAN SELECT {COLUMNS} FROM git_handoffs WHERE project_id = ?1 AND expires_at > ?2 AND {narrowed} = ?3 ORDER BY created_at DESC, id DESC LIMIT ?4");
        db.prepare(&sql).unwrap().query_map(rusqlite::params!["prj_a", 0, "x", 20], |row| row.get::<_, String>(3)).unwrap().map(Result::unwrap).collect()
    };
    let by_thread = plan("source_thread");
    assert!(by_thread.iter().any(|step| step.contains("git_handoffs_thread")), "{by_thread:?}");
    let by_item = plan("item_id");
    assert!(by_item.iter().any(|step| step.contains("git_handoffs_item")), "{by_item:?}");
}

/// A `branch_list` that fits is the list alone: nothing says it was cut.
#[test]
fn a_list_that_fits_says_nothing_of_being_cut() {
    assert_eq!(list_page(Vec::new()), json!({ "handoffs": [] }));
    let entries: Vec<Value> = (0..3).map(|n| handoff(&format!("gho_{n}"), "prj_a", "feat/x", &"a".repeat(40), 1_000 + n).json(true, true)).collect();
    let page = list_page(entries.clone());
    assert_eq!(page, json!({ "handoffs": entries }), "whole, in order, and no other key");
    assert!(crate::projection::json_bytes(&page) <= crate::projection::AGENT_READ_BYTE_CAP);
}

/// The ids a cut page lists in full, then those it names in short.
fn listed_and_named(page: &Value) -> (Vec<String>, Vec<String>) {
    let ids = |key: &str| page[key].as_array().unwrap().iter().map(|entry| entry["handoff"].as_str().unwrap().to_owned()).collect();
    (ids("handoffs"), ids("more_handoffs"))
}

/// A `branch_list` past the cap keeps its newest entries, names the next in
/// short, and says how many of those the caller may see were neither (never
/// another project's), and how to narrow it.
#[test]
fn a_list_past_the_cap_keeps_its_first_entries_and_names_the_rest() {
    use crate::projection::{json_bytes, AGENT_READ_BYTE_CAP};
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    for n in 0..LIST_MOST as i64 {
        keep(&store, &tmp, &Handoff { files: (0..3).map(|f| format!("crates/hub/src/part_{f}.rs")).collect(), ..handoff(&format!("gho_{n:026}"), "prj_a", "feat/x", &"a".repeat(40), 1_000 + n) });
        keep(&store, &tmp, &handoff(&format!("gho_b{n:025}"), "prj_b", "feat/x", &"a".repeat(40), 1_000 + n));
    }
    // The default limit: every one is listed or named. The most: as many as
    // fit are, and the rest counted.
    for (args, total) in [(json!({}), LIST_DEFAULT), (json!({ "limit": LIST_MOST }), LIST_MOST)] {
        let found = store.list("prj_a", &filter_of(&args).unwrap(), 5_000).unwrap();
        let entries: Vec<Value> = found.iter().map(|handoff| handoff.json(true, true)).collect();
        assert_eq!(entries.len(), total, "the premise");
        let page = list_page(entries.clone());
        assert!(json_bytes(&page) <= AGENT_READ_BYTE_CAP, "{} B", json_bytes(&page));
        assert_eq!(page.to_string().len(), json_bytes(&page), "as the tool answers it");
        let kept = page["handoffs"].as_array().unwrap();
        assert_eq!(kept[..], entries[..kept.len()], "ordinary ones are whole, the newest first");
        let (listed, named) = listed_and_named(&page);
        let shown = listed.len() + named.len();
        assert_eq!([listed.clone(), named.clone()].concat(), found[..shown].iter().map(|h| h.id.clone()).collect::<Vec<_>>(), "in order, none twice");
        assert_eq!((&page["truncated"], &page["remaining"]), (&json!(true), &json!(total - shown)));
        assert_eq!(page["more_handoffs"][0], json!({ "handoff": named[0], "branch": "feat/x", "commit": "a".repeat(12) }));
        // One more would not have fit: in full where all are named, in
        // short where not.
        let mut over = page.clone();
        if total == LIST_DEFAULT {
            assert_eq!(shown, total);
            assert!(listed.len() > 1, "{listed:?}");
            over["more_handoffs"].as_array_mut().unwrap().remove(0);
            over["handoffs"].as_array_mut().unwrap().push(entries[listed.len()].clone());
        } else {
            assert!(listed.len() == 1 && shown > LIST_DEFAULT && shown < total, "{shown}");
            over["more_handoffs"].as_array_mut().unwrap().push(short_row(&entries[shown]));
        }
        assert!(json_bytes(&over) > AGENT_READ_BYTE_CAP, "{} B", json_bytes(&over));
    }
    assert!(LIST_CUT_NOTE.contains(&AGENT_READ_BYTE_CAP.to_string()), "{LIST_CUT_NOTE}");
    let list = specs().into_iter().find(|spec| spec.name == LIST).unwrap();
    for named in ["branch", "item", "commit", "thread", "repo", "limit"] {
        assert!(LIST_CUT_NOTE.contains(&format!("`{named}`")) && list.input["properties"][named].is_object(), "{named}: {LIST_CUT_NOTE}");
    }
    let fetch = specs().into_iter().find(|spec| spec.name == FETCH).unwrap();
    assert!(LIST_CUT_NOTE.contains(FETCH) && LIST_CUT_NOTE.contains("`handoff`") && fetch.input["properties"]["handoff"].is_object());
}

/// A sandbox's backup of every branch it may carry, as its thread is told
/// to list them (`sandbox_links`, "+N more via branch_list"): each one's id
/// is in the answer, as a backup is fetched by nothing else.
#[test]
fn every_backup_of_a_replaced_sandbox_is_listed_or_named() {
    use crate::projection::{json_bytes, AGENT_READ_BYTE_CAP};
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let thread = "thr_01JD00000000000000000000W1";
    let count = 16;
    for n in 0..count {
        let backup = Handoff {
            source_thread: thread.into(),
            files: (0..7).map(|f| format!("pill/crates/hub/src/some_module/part_{f}.rs")).collect(),
            subjects: vec!["fix(hub): hold a list to what an agent reads at once".into()],
            auto: true,
            ..handoff(&format!("gho_{n:026}"), "prj_a", &format!("wip/some-longer-branch-name-{n:02}"), &format!("{n:040x}"), 1_000 + n)
        };
        keep(&store, &tmp, &backup);
    }
    let found = store.list("prj_a", &filter_of(&json!({ "include_auto": true, "thread": thread })).unwrap(), 5_000).unwrap();
    assert_eq!(found.len(), count as usize, "the premise");
    let page = list_page(found.iter().map(|handoff| handoff.json(true, true)).collect());
    assert!(json_bytes(&page) <= AGENT_READ_BYTE_CAP, "{} B", json_bytes(&page));
    assert_eq!((&page["truncated"], &page["remaining"]), (&json!(true), &json!(0)));
    let (listed, named) = listed_and_named(&page);
    assert_eq!([listed, named].concat(), found.iter().map(|h| h.id.clone()).collect::<Vec<_>>());
}

/// A newest entry of a hundred files is trimmed to its share: those after
/// it are listed as they would be behind an ordinary one.
#[test]
fn an_oversized_newest_entry_leaves_room_for_those_after_it() {
    use crate::projection::{json_bytes, AGENT_READ_BYTE_CAP};
    let commit = "a".repeat(40);
    let wide = Handoff { files: (0..100).map(|f| format!("crates/hub/src/a_rather_long_folder/part_{f}.rs")).collect(), ..handoff("gho_wide", "prj_a", "feat/x", &commit, 9_000) };
    let after: Vec<Value> = (0..7).map(|n| handoff(&format!("gho_{n:026}"), "prj_a", "feat/x", &commit, 1_000 + n).json(true, true)).collect();
    let page = list_page([vec![wide.json(true, true)], after.clone()].concat());
    assert!(json_bytes(&page) <= AGENT_READ_BYTE_CAP, "{} B", json_bytes(&page));
    let kept = page["handoffs"].as_array().unwrap();
    assert!(kept.len() >= 4, "{}", kept.len());
    assert!(json_bytes(&kept[0]) <= LIST_ENTRY_BYTES, "{} B", json_bytes(&kept[0]));
    let files = kept[0]["files_changed"].as_array().unwrap().len();
    assert!(files > 0 && kept[0]["files_omitted"] == json!(100 - files), "{}", kept[0]);
    assert_eq!(kept[1..], after[..kept.len() - 1], "the others whole");
    assert_eq!((&page["remaining"], kept.len() + page["more_handoffs"].as_array().unwrap().len()), (&json!(0), 8));
    // Every one oversized: each is trimmed, not the first alone.
    let page = list_page(vec![wide.json(true, true); 3]);
    assert!(json_bytes(&page) <= AGENT_READ_BYTE_CAP, "{} B", json_bytes(&page));
    let kept = page["handoffs"].as_array().unwrap();
    assert_eq!((kept.len(), &page["more_handoffs"], &page["remaining"]), (3, &json!([]), &json!(0)));
    assert!(kept.iter().all(|entry| entry["files_omitted"].as_u64().unwrap() > 0 && !entry["files_changed"].as_array().unwrap().is_empty()), "{page}");
}

/// The one entry a cut list always keeps never passes the cap by itself:
/// its files give way first, then its subjects, each saying how many were
/// left, then its longest texts; what names the handoff stays whole.
#[test]
fn the_one_entry_a_cut_list_keeps_is_held_under_the_cap_too() {
    use crate::projection::{json_bytes, AGENT_READ_BYTE_CAP};
    let commit = "a".repeat(40);
    // Many files: they alone are cut.
    let wide = Handoff { files: (0..FILES_MOST).map(|f| format!("crates/hub/src/a_rather_long_folder/part_{f}.rs")).collect(), note: Some("ready".into()), ..handoff("gho_wide", "prj_a", "feat/x", &commit, 2_000) };
    let page = list_page(vec![wide.json(true, true)]);
    assert!(json_bytes(&page) <= AGENT_READ_BYTE_CAP, "{} B", json_bytes(&page));
    assert_eq!((&page["truncated"], &page["more_handoffs"], &page["remaining"]), (&json!(true), &json!([]), &json!(0)));
    let [entry] = &page["handoffs"].as_array().unwrap()[..] else { panic!("{page}") };
    let files = entry["files_changed"].as_array().unwrap();
    assert!(!files.is_empty() && files[..] == wide.json(true, true)["files_changed"].as_array().unwrap()[..files.len()], "{entry}");
    assert!(json_bytes(entry) > LIST_ENTRY_BYTES, "alone, it has the page");
    assert_eq!(entry["files_omitted"], json!(FILES_MOST - files.len()));
    assert_eq!((&entry["subjects"], &entry["note"], entry.get("subjects_omitted")), (&json!(["C2", "C1"]), &json!("ready"), None));
    // Everything a node or a caller may say at its longest, four bytes a
    // character.
    let long = |chars: usize| "\u{1F41D}".repeat(chars);
    let worst = Handoff {
        repo: long(2_048),
        branch: "b".repeat(255),
        base_ref: long(BASE_REF_CHARS),
        note: Some(long(500)),
        subjects: vec![long(SUBJECT_CHARS); SUBJECTS_MOST],
        files: vec![long(FILE_CHARS); FILES_MOST],
        ..handoff("gho_worst", "prj_a", "feat/x", &commit, 2_000)
    };
    let page = list_page(vec![worst.json(true, true), worst.json(true, true)]);
    assert!(json_bytes(&page) <= AGENT_READ_BYTE_CAP, "{} B", json_bytes(&page));
    let entry = &page["handoffs"][0];
    assert_eq!((&entry["handoff"], &entry["commit"], &entry["branch"]), (&json!("gho_worst"), &json!(commit), &json!(worst.branch)));
    assert_eq!((&entry["files_omitted"], &entry["subjects_omitted"]), (&json!(FILES_MOST), &json!(SUBJECTS_MOST)));
    let (listed, named) = listed_and_named(&page);
    assert_eq!((listed.len(), &page["remaining"]), (1, &json!(1 - named.len())));
}

#[test]
fn handoffs_past_their_fourteen_days_are_swept_with_their_bundles() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    keep(&store, &tmp, &handoff("gho_old", "prj_a", "feat/x", &"1".repeat(40), 0));
    keep(&store, &tmp, &handoff("gho_new", "prj_a", "feat/x", &"2".repeat(40), TTL_MS));
    let now = TTL_MS + 1;
    assert!(store.get("prj_a", "gho_old", now).unwrap().is_none(), "past its time, it is not found");
    assert_eq!(store.sweep(now).unwrap(), 1);
    assert!(!store.bundle_path("prj_a", "gho_old").exists());
    assert!(store.bundle_path("prj_a", "gho_new").exists());
    assert!(store.get("prj_a", "gho_new", now).unwrap().is_some());
    // Opened again, the store is the one kept.
    drop(store);
    let again = Store::open(&tmp.0).unwrap();
    assert!(again.get("prj_a", "gho_new", now).unwrap().is_some());
}

/// Every kept handoff's id, past its time or not, in the order kept.
fn kept_ids(store: &Store) -> Vec<String> {
    store.db().prepare("SELECT id FROM git_handoffs ORDER BY rowid").unwrap().query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

/// A push of `handoff` of `project` to a branch of its own, at `new`.
fn pushed(id: &str, project: &str, handoff: &str, new: &str) -> PushRecord {
    PushRecord {
        id: id.into(),
        project: project.into(),
        thread: "thr_01JD0000000000000000000009".into(),
        parent: None,
        item: None,
        handoff: handoff.into(),
        repo: "https://github.com/o/r".into(),
        remote_ref: format!("refs/heads/wip/{id}"),
        old: None,
        new: new.into(),
        at: 3_500,
        any_branch: Some(false),
        pusher_seen: false,
        item_seen: false,
    }
}

/// Takes one 10-byte handoff of a kind out at a time, asserting that each is
/// the next of `order` and goes with its bundle, then that the one kept
/// stays though it alone is over.
fn let_go_in_turn(store: &Store, auto: bool, keep_id: &str, now: i64, order: &[&str]) {
    let mut left = kept_ids(store);
    let full = 10 * (order.len() as u64 + 1);
    // At its budget, nothing goes.
    assert_eq!(store.enforce_budget_for(auto, keep_id, now, full).unwrap(), 0);
    assert_eq!(kept_ids(store), left);
    for (n, gone) in order.iter().enumerate() {
        let project: String = store.db().query_row("SELECT project_id FROM git_handoffs WHERE id = ?1", [gone], |row| row.get(0)).unwrap();
        let bundle = store.bundle_path(&project, gone);
        assert!(bundle.exists(), "{gone}");
        assert_eq!(store.enforce_budget_for(auto, keep_id, now, full - 10 * n as u64 - 1).unwrap(), 1, "{gone}");
        left.retain(|id| id != gone);
        assert_eq!(kept_ids(store), left, "{gone}");
        assert!(!bundle.exists(), "{gone}'s bundle goes with its row");
    }
    assert_eq!(store.enforce_budget_for(auto, keep_id, now, 5).unwrap(), 0);
    assert_eq!(kept_ids(store), left);
    assert!(store.bundle_path("prj_a", keep_id).exists());
}

/// Past their budget the published handoffs go in turn: what is past its
/// time first, then those pushed to origin, then those a later one of their
/// branch replaced, then the newest of each branch and what a live one is
/// made on, the oldest first in each: row and bundle both, never the one
/// just kept, never a checkpoint, never the ledger.
#[test]
fn published_past_their_budget_go_expired_then_pushed_then_replaced_then_the_rest() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let sha = |n: u8| format!("{n:x}").repeat(40);
    let made = |id: &str, branch: &str, commit: &str, at: i64| Handoff { bundle_bytes: 10, ..handoff(id, "prj_a", branch, commit, at) };
    // Each tier's are newer than every one of the tier after it, so age
    // alone would take them in the other order.
    keep(&store, &tmp, &made("gho_kept", "feat/kept", &sha(1), 50));
    keep(&store, &tmp, &made("gho_latest_old", "feat/alone", &sha(2), 100));
    // A later one of its branch is kept, but a live one is made on it.
    keep(&store, &tmp, &made("gho_base", "feat/stack", &sha(3), 200));
    keep(&store, &tmp, &Handoff { base_commit: sha(3), ..made("gho_child", "feat/child", &sha(4), 300) });
    keep(&store, &tmp, &made("gho_replaced_old", "feat/stack", &sha(5), 1_000));
    // As new as the one that replaces it: the one kept first goes first.
    keep(&store, &tmp, &made("gho_replaced_new", "feat/stack", &sha(6), 1_100));
    keep(&store, &tmp, &made("gho_latest", "feat/stack", &sha(7), 1_100));
    // Later ones of its branch, none of which replaces it: one of another
    // repository, one of another project, a checkpoint, one past its time.
    keep(&store, &tmp, &Handoff { repo: "https://github.com/o/other".into(), ..made("gho_other_repo", "feat/alone", &sha(8), 1_200) });
    keep(&store, &tmp, &Handoff { project: "prj_b".into(), ..made("gho_other_project", "feat/alone", &sha(8), 1_200) });
    keep(&store, &tmp, &Handoff { auto: true, ..made("gho_auto", "feat/alone", &sha(8), 1_200) });
    keep(&store, &tmp, &made("gho_pushed_new", "feat/p1", &sha(9), 3_000));
    keep(&store, &tmp, &made("gho_pushed_old", "feat/p2", &sha(9), 2_000));
    // Past its time, and said to be made on one that was replaced: no live
    // one is, so that one is replaced all the same.
    keep(&store, &tmp, &Handoff { expires_at: 4_500, base_commit: sha(5), ..made("gho_expired", "feat/alone", &sha(10), 4_000) });
    let pushes = [
        pushed("ghp_1", "prj_a", "gho_pushed_old", &sha(9)),
        pushed("ghp_2", "prj_a", "gho_pushed_new", &sha(9)),
        // Pushed too, so deleted from origin: still pushed.
        pushed("ghp_3", "prj_a", "gho_pushed_new", ZERO_OID),
        // Neither is a push of a handoff of this project: a deletion alone,
        // and another project's.
        pushed("ghp_4", "prj_a", "gho_latest", ZERO_OID),
        pushed("ghp_5", "prj_b", "gho_latest", &sha(7)),
    ];
    for push in &pushes {
        store.record_push(push).unwrap();
    }
    let_go_in_turn(
        &store,
        false,
        "gho_kept",
        5_000,
        &["gho_expired", "gho_pushed_old", "gho_pushed_new", "gho_replaced_old", "gho_replaced_new", "gho_latest_old", "gho_base", "gho_child", "gho_latest", "gho_other_repo", "gho_other_project"],
    );
    assert_eq!(kept_ids(&store), ["gho_kept", "gho_auto"]);
    // Who pushed what is still known, its handoff gone or not.
    for push in &pushes {
        assert_eq!(store.last_push(&push.project, &push.repo, &push.remote_ref).unwrap().as_ref(), Some(push));
    }
}

/// Past their budget the hub's own checkpoints go in turn: what is past its
/// time first, then those a later one of the same thread and branch
/// replaced, then the newest of each and what a live one is made on, the
/// oldest first in each, never the one just kept.
#[test]
fn checkpoints_past_their_budget_go_expired_then_replaced_then_the_rest() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let sha = |n: u8| format!("{n:x}").repeat(40);
    let made = |id: &str, branch: &str, commit: &str, at: i64| Handoff { bundle_bytes: 10, auto: true, ..handoff(id, "prj_a", branch, commit, at) };
    keep(&store, &tmp, &made("gho_kept", "feat/x", &sha(1), 50));
    // The last of its thread: another thread's later one of the same branch
    // does not replace it.
    keep(&store, &tmp, &Handoff { source_thread: "thr_01JD0000000000000000000008".into(), ..made("gho_other_thread", "feat/x", &sha(2), 100) });
    // Replaced, but a live published one is made on it.
    keep(&store, &tmp, &made("gho_base", "feat/x", &sha(3), 200));
    keep(&store, &tmp, &Handoff { auto: false, base_commit: sha(3), ..made("gho_published", "feat/x", &sha(4), 9_000) });
    keep(&store, &tmp, &made("gho_replaced_new", "feat/x", &sha(5), 1_100));
    keep(&store, &tmp, &made("gho_replaced_old", "feat/x", &sha(6), 1_000));
    keep(&store, &tmp, &made("gho_latest", "feat/x", &sha(7), 1_200));
    // The last of its branch: only a published one is later.
    keep(&store, &tmp, &made("gho_alone", "feat/y", &sha(8), 900));
    keep(&store, &tmp, &Handoff { auto: false, ..made("gho_published_y", "feat/y", &sha(9), 9_000) });
    keep(&store, &tmp, &Handoff { expires_at: 4_500, ..made("gho_expired", "feat/x", &sha(10), 4_000) });
    // A push says nothing of a checkpoint's turn.
    store.record_push(&pushed("ghp_1", "prj_a", "gho_latest", &sha(7))).unwrap();
    let_go_in_turn(&store, true, "gho_kept", 5_000, &["gho_expired", "gho_replaced_old", "gho_replaced_new", "gho_other_thread", "gho_base", "gho_alone", "gho_latest"]);
    assert_eq!(kept_ids(&store), ["gho_kept", "gho_published", "gho_published_y"]);
}

/// What a live handoff is made on outlasts what was replaced though the two
/// name their repository in another case, as a stack is found.
#[test]
fn a_stack_base_is_kept_whatever_the_case_of_its_repository() {
    for auto in [false, true] {
        let tmp = Tmp::new();
        let store = Store::open(&tmp.0).unwrap();
        let sha = |n: u8| format!("{n:x}").repeat(40);
        let made = |id: &str, branch: &str, commit: &str, at: i64| Handoff { bundle_bytes: 10, auto, ..handoff(id, "prj_a", branch, commit, at) };
        keep(&store, &tmp, &made("gho_kept", "feat/kept", &sha(1), 50));
        let base = made("gho_base", "feat/stack", &sha(2), 200);
        let repo = base.repo.to_uppercase();
        assert_ne!(repo, base.repo);
        keep(&store, &tmp, &base);
        keep(&store, &tmp, &Handoff { repo, base_commit: sha(2), ..made("gho_child", "feat/child", &sha(3), 300) });
        keep(&store, &tmp, &made("gho_replaced", "feat/stack", &sha(4), 1_000));
        keep(&store, &tmp, &made("gho_latest", "feat/stack", &sha(5), 1_100));
        let_go_in_turn(&store, auto, "gho_kept", 5_000, &["gho_replaced", "gho_base", "gho_child", "gho_latest"]);
    }
}

/// Neither kind is let go of for the other, however much the other takes,
/// nor because it is past its time.
#[test]
fn neither_kind_makes_room_for_the_other() {
    for auto in [false, true] {
        let tmp = Tmp::new();
        let store = Store::open(&tmp.0).unwrap();
        let made = |id: &str, auto: bool, bytes: u64, at: i64| Handoff { bundle_bytes: bytes, auto, ..handoff(id, "prj_a", "feat/x", &"1".repeat(40), at) };
        keep(&store, &tmp, &made("gho_other", !auto, 1_000_000, 1));
        keep(&store, &tmp, &Handoff { expires_at: 3, ..made("gho_other_expired", !auto, 1_000_000, 2) });
        keep(&store, &tmp, &made("gho_own_old", auto, 10, 1_000));
        keep(&store, &tmp, &made("gho_own_new", auto, 10, 2_000));
        // The other's bytes do not count here.
        assert_eq!(store.enforce_budget_for(auto, "", 3_000, 20).unwrap(), 0, "auto {auto}");
        assert_eq!(store.enforce_budget_for(auto, "", 3_000, 0).unwrap(), 2, "auto {auto}");
        assert_eq!(kept_ids(&store), ["gho_other", "gho_other_expired"], "auto {auto}");
        for id in ["gho_other", "gho_other_expired"] {
            assert!(store.bundle_path("prj_a", id).exists(), "{id}");
        }
    }
}

/// What a kind takes, whether each of it was pushed or replaced, and what is
/// made on it are looked up, never the whole store or ledger read.
#[test]
fn a_budget_is_held_by_its_indexes() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let db = store.db();
    let plan = |sql: &str, with: &[&dyn rusqlite::ToSql]| -> Vec<String> {
        db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap().query_map(with, |row| row.get(3)).unwrap().map(Result::unwrap).collect()
    };
    let kept = plan(KEPT_BYTES, &[&false]);
    let published = plan(PUBLISHED_EVICTION, &[&false, &"", &0, &ZERO_OID]);
    let checkpoints = plan(CHECKPOINT_EVICTION, &[&true, &"", &0]);
    for (steps, wanted) in [
        (&kept, &["git_handoffs_auto"][..]),
        (&published, &["git_handoffs_auto", "git_handoff_pushes_handoff", "git_handoffs_branch", "git_handoffs_base"][..]),
        (&checkpoints, &["git_handoffs_auto", "git_handoffs_thread", "git_handoffs_base"][..]),
    ] {
        for index in wanted {
            assert!(steps.iter().any(|step| step.contains(index)), "{index}: {steps:?}");
        }
        assert!(!steps.iter().any(|step| step.starts_with("SCAN")), "{steps:?}");
    }
}

/// A file from before the hub kept checkpoints opens, its handoffs all
/// published ones, and has the indexes of one made new.
#[test]
fn a_store_from_before_checkpoints_opens_and_is_held_to_its_budget() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    keep(&store, &tmp, &Handoff { bundle_bytes: 10, ..handoff("gho_old", "prj_a", "feat/x", &"1".repeat(40), 1_000) });
    store.db().execute_batch("DROP INDEX git_handoffs_auto; DROP INDEX git_handoffs_base; ALTER TABLE git_handoffs DROP COLUMN auto;").unwrap();
    drop(store);
    // Twice: what is made on the way is made once.
    for _ in 0..2 {
        let store = Store::open(&tmp.0).unwrap();
        assert!(!store.get("prj_a", "gho_old", 2_000).unwrap().unwrap().auto);
        let made: i64 = store.db().query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN ('git_handoffs_auto', 'git_handoffs_base')", [], |row| row.get(0)).unwrap();
        assert_eq!(made, 2);
    }
    let store = Store::open(&tmp.0).unwrap();
    assert_eq!(store.enforce_budget_for(true, "", 2_000, 0).unwrap(), 0);
    assert_eq!(store.enforce_budget_for(false, "", 2_000, 0).unwrap(), 1);
}

/// A column an older file lacks that cannot be added fails its opening, and
/// says why. A generated one of its name is not listed as there, and is in
/// the way.
#[test]
fn a_store_whose_columns_cannot_be_added_does_not_open() {
    for (table, column, before) in [("git_handoffs", "auto", "DROP INDEX git_handoffs_auto;"), ("git_handoff_pushes", "any_branch", "")] {
        let tmp = Tmp::new();
        let store = Store::open(&tmp.0).unwrap();
        store.db().execute_batch(&format!("{before} ALTER TABLE {table} DROP COLUMN {column}; ALTER TABLE {table} ADD COLUMN {column} INTEGER GENERATED ALWAYS AS (0) VIRTUAL;")).unwrap();
        drop(store);
        let why = Store::open(&tmp.0).err().unwrap();
        assert!(why.contains("duplicate column name") && why.contains(column), "{why}");
    }
}

/// Room that cannot be made never fails the handoff just kept: its row and
/// bundle stay, as does what should have gone. A sweep says so.
#[test]
fn a_handoff_is_kept_though_no_room_can_be_made() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let made = |id: &str, bytes: u64, at: i64| Handoff { bundle_bytes: bytes, ..handoff(id, "prj_a", "feat/x", &"1".repeat(40), at) };
    keep(&store, &tmp, &made("gho_old", PUBLISHED_BUDGET_BYTES, 1_000));
    store.db().execute_batch("CREATE TRIGGER no_room BEFORE DELETE ON git_handoffs BEGIN SELECT RAISE(ABORT, 'no room'); END").unwrap();
    // `keep` asserts that it was.
    keep(&store, &tmp, &made("gho_new", 3, 2_000));
    assert_eq!(kept_ids(&store), ["gho_old", "gho_new"]);
    assert_eq!(std::fs::read(store.bundle_path("prj_a", "gho_new")).unwrap(), b"abc");
    assert!(store.bundle_path("prj_a", "gho_old").exists(), "its row stays, so its bundle does");
    let why = store.sweep(3_000).unwrap_err();
    assert!(why.contains("no room"), "{why}");
    // Room can be made again: the next sweep does.
    store.db().execute_batch("DROP TRIGGER no_room").unwrap();
    assert_eq!(store.sweep(3_000).unwrap(), 1);
    assert_eq!(kept_ids(&store), ["gho_new"]);
    assert!(!store.bundle_path("prj_a", "gho_old").exists());
}

/// A sweep that cannot hold one kind to its budget holds the other to its
/// own all the same, and says what failed.
#[test]
fn a_sweep_holds_each_kind_to_its_budget_though_the_other_cannot_be() {
    for stuck in [false, true] {
        let tmp = Tmp::new();
        let store = Store::open(&tmp.0).unwrap();
        for (id, auto, budget) in [("gho_published", false, PUBLISHED_BUDGET_BYTES), ("gho_checkpoint", true, CHECKPOINT_BUDGET_BYTES)] {
            keep(&store, &tmp, &Handoff { bundle_bytes: budget + 1, auto, ..handoff(id, "prj_a", "feat/x", &"1".repeat(40), 1_000) });
        }
        store.db().execute_batch(&format!("CREATE TRIGGER no_room BEFORE DELETE ON git_handoffs WHEN OLD.auto = {} BEGIN SELECT RAISE(ABORT, 'no room'); END", i64::from(stuck))).unwrap();
        let why = store.sweep(3_000).unwrap_err();
        assert!(why.contains("no room"), "{why}");
        let (stays, gone) = if stuck { ("gho_checkpoint", "gho_published") } else { ("gho_published", "gho_checkpoint") };
        assert_eq!(kept_ids(&store), [stays]);
        assert!(store.bundle_path("prj_a", stays).exists());
        assert!(!store.bundle_path("prj_a", gone).exists());
    }
}

/// A sweep that cannot look for bundles no handoff is kept for holds both
/// kinds to their budgets all the same, and says the first thing that failed.
#[test]
fn a_sweep_holds_both_kinds_to_their_budgets_though_orphans_cannot_be_cleared() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let made = |id: &str, auto: bool, branch: &str, at: i64| Handoff { bundle_bytes: 1, auto, ..handoff(id, "prj_a", branch, &"1".repeat(40), at) };
    keep(&store, &tmp, &made("gho_published", false, "feat/x", 1_000));
    keep(&store, &tmp, &made("gho_checkpoint", true, "feat/x", 1_000));
    keep(&store, &tmp, &made("gho_unread", false, "feat/y", 2_000));
    for (id, budget) in [("gho_published", PUBLISHED_BUDGET_BYTES), ("gho_checkpoint", CHECKPOINT_BUDGET_BYTES)] {
        store.db().execute("UPDATE git_handoffs SET bundle_bytes = ?1 WHERE id = ?2", rusqlite::params![budget as i64 + 1, id]).unwrap();
    }
    let orphan = store.bundle_path("prj_a", "gho_orphan");
    std::fs::write(&orphan, "x").unwrap();
    std::fs::File::options().write(true).open(&orphan).unwrap().set_modified(std::time::SystemTime::now() - STALE * 2).unwrap();
    // A row whose project cannot be read, which no budget gets to: what is
    // kept is not known, so no bundle is taken for an orphan.
    store.db().execute("UPDATE git_handoffs SET project_id = CAST(project_id AS BLOB) WHERE id = 'gho_unread'", []).unwrap();
    store.db().execute_batch("CREATE TRIGGER no_room BEFORE DELETE ON git_handoffs BEGIN SELECT RAISE(ABORT, 'no room'); END").unwrap();
    let why = store.sweep(3_000).unwrap_err();
    assert!(why.contains("project_id"), "the first of the three: {why}");
    assert_eq!(kept_ids(&store), ["gho_published", "gho_checkpoint", "gho_unread"]);
    store.db().execute_batch("DROP TRIGGER no_room").unwrap();
    let why = store.sweep(3_000).unwrap_err();
    assert!(why.contains("project_id"), "{why}");
    assert_eq!(kept_ids(&store), ["gho_unread"]);
    for gone in ["gho_published", "gho_checkpoint"] {
        assert!(!store.bundle_path("prj_a", gone).exists(), "{gone}");
    }
    assert!(orphan.exists());
    // Readable again: the next sweep clears it.
    store.db().execute("UPDATE git_handoffs SET project_id = CAST(project_id AS TEXT) WHERE id = 'gho_unread'", []).unwrap();
    assert_eq!(store.sweep(3_000).unwrap(), 0);
    assert!(!orphan.exists() && store.bundle_path("prj_a", "gho_unread").exists());
}

/// Of the checkpoints let go of, those past their time or replaced by a
/// later one are not missed: the newest of a branch and what a live one is
/// made on are. Of the published ones, every live one is.
#[test]
fn what_is_missed_of_what_makes_room_leaves_out_replaced_checkpoints() {
    for (auto, missed) in [(true, [0, 0, 1, 1]), (false, [0, 1, 1, 1])] {
        let tmp = Tmp::new();
        let store = Store::open(&tmp.0).unwrap();
        let sha = |n: u8| format!("{n:x}").repeat(40);
        let made = |id: &str, branch: &str, commit: &str, at: i64| Handoff { bundle_bytes: 10, auto, ..handoff(id, "prj_a", branch, commit, at) };
        keep(&store, &tmp, &Handoff { expires_at: 4_500, ..made("gho_expired", "feat/x", &sha(1), 100) });
        keep(&store, &tmp, &made("gho_base", "feat/x", &sha(2), 200));
        keep(&store, &tmp, &made("gho_replaced", "feat/x", &sha(3), 300));
        keep(&store, &tmp, &made("gho_latest", "feat/x", &sha(4), 400));
        keep(&store, &tmp, &Handoff { base_commit: sha(2), ..made("gho_child", "feat/child", &sha(5), 500) });
        for ((gone, missed), left) in ["gho_expired", "gho_replaced", "gho_base", "gho_latest"].into_iter().zip(missed).zip([40, 30, 20, 10]) {
            assert_eq!(store.make_room(auto, "", 5_000, left).unwrap(), (1, missed), "{gone}, auto {auto}");
            assert!(!kept_ids(&store).iter().any(|id| id == gone), "{gone}, auto {auto}");
        }
        assert_eq!(store.make_room(auto, "", 5_000, 10).unwrap(), (0, 0));
        assert_eq!(kept_ids(&store), ["gho_child"]);
    }
}

/// Several go at once when one is not enough, no more than are needed.
#[test]
fn a_budget_takes_no_more_than_it_needs() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    for n in 1..=5 {
        keep(&store, &tmp, &Handoff { bundle_bytes: 10, ..handoff(&format!("gho_{n}"), "prj_a", "feat/x", &"1".repeat(40), n) });
    }
    assert_eq!(store.enforce_budget_for(false, "", 10, 25).unwrap(), 3);
    assert_eq!(kept_ids(&store), ["gho_4", "gho_5"]);
}

/// Each kind is held to its own budget as one of it is kept, which leaves
/// the other kind as it is, and both are as the store is swept.
#[test]
fn keeping_holds_its_own_kind_to_its_budget_and_sweeping_holds_both() {
    for (auto, budget) in [(false, PUBLISHED_BUDGET_BYTES), (true, CHECKPOINT_BUDGET_BYTES)] {
        let other_budget = STORE_BUDGET_BYTES - budget;
        let tmp = Tmp::new();
        let store = Store::open(&tmp.0).unwrap();
        let made = |id: &str, auto: bool, bytes: u64, at: i64| Handoff { bundle_bytes: bytes, auto, ..handoff(id, "prj_a", "feat/x", &"1".repeat(40), at) };
        let grow = |id: &str, bytes: u64| assert_eq!(store.db().execute("UPDATE git_handoffs SET bundle_bytes = ?1 WHERE id = ?2", rusqlite::params![bytes as i64, id]).unwrap(), 1);
        // The other kind, past its own budget.
        keep(&store, &tmp, &made("gho_other_1", !auto, 1, 10));
        keep(&store, &tmp, &made("gho_other_2", !auto, 1, 20));
        grow("gho_other_1", other_budget);
        keep(&store, &tmp, &made("gho_1", auto, budget / 2, 1_000));
        keep(&store, &tmp, &made("gho_2", auto, budget / 2, 2_000));
        assert_eq!(kept_ids(&store), ["gho_other_1", "gho_other_2", "gho_1", "gho_2"], "at its budget, both stay");
        // The one just kept stays, though it is said to be the oldest.
        keep(&store, &tmp, &made("gho_3", auto, 1, 500));
        assert_eq!(kept_ids(&store), ["gho_other_1", "gho_other_2", "gho_2", "gho_3"]);
        assert!(!store.bundle_path("prj_a", "gho_1").exists());
        // Swept: the kind that is over lets its oldest go, the other none.
        assert_eq!(store.sweep(3_000).unwrap(), 1);
        assert_eq!(kept_ids(&store), ["gho_other_2", "gho_2", "gho_3"]);
        assert_eq!(store.sweep(3_000).unwrap(), 0);
        // Both over: one of each.
        keep(&store, &tmp, &made("gho_other_3", !auto, 1, 30));
        grow("gho_other_3", other_budget);
        grow("gho_2", budget);
        assert_eq!(store.sweep(3_000).unwrap(), 2);
        assert_eq!(kept_ids(&store), ["gho_2", "gho_other_3"]);
        for gone in ["gho_other_1", "gho_other_2", "gho_3"] {
            assert!(!store.bundle_path("prj_a", gone).exists(), "{gone}");
        }
    }
}

#[test]
fn addresses_compare_without_keys_case_or_suffix() {
    assert_eq!(normal_url("https://bot:ghp_x@GitHub.com/Org/Repo.git/"), "https://github.com/Org/Repo");
    assert_eq!(normal_url("https://github.com/Org/Repo"), normal_url("HTTPS://GITHUB.COM/Org/Repo.git"));
    assert_ne!(normal_url("https://github.com/org/a"), normal_url("https://github.com/org/b"));
    // A checkout cloned over SSH matches its https repository, for matching alone.
    for same in ["git@github.com:Org/Repo.git", "git@GitHub.com:Org/Repo", "ssh://git@github.com/Org/Repo.git", "ssh://git@github.com:22/Org/Repo/", "https://github.com/Org/Repo.git/", "HTTPS://GITHUB.COM/Org/Repo", "https://x-access-token:k@github.com/Org/Repo.git"] {
        assert_eq!(normal_url(same), "https://github.com/Org/Repo", "{same}");
    }
    assert_ne!(normal_url("git@github.com:org/a.git"), normal_url("https://github.com/org/b"));
    assert_ne!(normal_url("git@evil.example:org/repo.git"), normal_url("https://github.com/org/repo"));
    assert_eq!(normal_url("/srv/git/repo.git"), "/srv/git/repo", "a local path is left a path");
    assert_eq!(normal_url("https://host:8443/a/b.git"), "https://host:8443/a/b");
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    assert_eq!(store.cache_path("prj_a", "https://github.com/o/r.git"), store.cache_path("prj_a", "https://x:y@GITHUB.com/o/r"));
    assert_ne!(store.cache_path("prj_a", "https://github.com/o/r.git"), store.cache_path("prj_b", "https://github.com/o/r.git"), "each project its own cache");
}

/// A node's side of the pieces, in memory: a bundle staged for reading,
/// and files staged in order.
struct FakeNode {
    export: Vec<u8>,
    staged: Mutex<Vec<u8>>,
    asked: AtomicUsize,
    /// Says a bundle's size other than it is.
    lie_size: bool,
}

impl FakeNode {
    async fn answer(&self, order: HubFrame) -> Result<NodeFrame, String> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let b64 = base64::engine::general_purpose::STANDARD;
        Ok(match order {
            HubFrame::GitBundleReadPiece(o) => {
                assert!(o.length <= ATTACHMENT_PIECE_MOST, "a piece is at most 1 MiB");
                let end = (o.offset + o.length).min(self.export.len() as u64) as usize;
                let size = if self.lie_size { self.export.len() as u64 + 1 } else { self.export.len() as u64 };
                NodeFrame::GitBundlePiece(GitBundlePiece { id: o.id, offset: o.offset, size, base64: Some(b64.encode(&self.export[o.offset as usize..end])), error: None })
            }
            HubFrame::GitBundleStagePiece(o) => {
                let bytes = b64.decode(&o.base64).unwrap();
                assert!(bytes.len() as u64 <= ATTACHMENT_PIECE_MOST, "a piece is at most 1 MiB");
                let mut staged = self.staged.lock().unwrap();
                assert_eq!(o.offset, staged.len() as u64, "in order");
                assert_eq!(o.token.is_some(), !staged.is_empty(), "the first piece has no token, each next one has");
                staged.extend(bytes);
                NodeFrame::GitBundleStaged(GitBundleStaged { id: o.id, token: Some("gh-token".into()), received: staged.len() as u64, error: None })
            }
            other => panic!("not a piece: {other:?}"),
        })
    }
}

fn noise(n: usize) -> Vec<u8> {
    let mut seed = 0x2545f4914f6cdd1du64;
    (0..n)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u8
        })
        .collect()
}

#[tokio::test]
async fn more_than_a_mebibyte_is_read_and_sent_in_pieces_of_at_most_one() {
    let tmp = Tmp::new();
    let body = noise(ATTACHMENT_PIECE_MOST as usize * 2 + 777);
    let node = FakeNode { export: body.clone(), staged: Mutex::new(Vec::new()), asked: AtomicUsize::new(0), lie_size: false };
    let out = tmp.0.join("read.bundle");
    read_pieces(|order| node.answer(order), "gh-token", body.len() as u64, &out).await.unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), body);
    assert_eq!(node.asked.load(Ordering::Relaxed), 3);
    // Sent back in pieces, staged in order, with the digest it is known by.
    let (digest, tokens) = (sha256_file(&out).unwrap(), Mutex::<Vec<String>>::default());
    let payload = send_file(|order| node.answer(order), &ThreadId::parse("thr_01JD0000000000000000000009").unwrap(), GitStageKind::Bundle, &out, &digest, &tokens, &alone()).await.unwrap();
    assert_eq!(*tokens.lock().unwrap(), ["gh-token"], "named once, as soon as it was said");
    assert_eq!(*node.staged.lock().unwrap(), body);
    assert_eq!((payload.base64.as_deref(), payload.token.as_deref()), (None, Some("gh-token")));
    assert_eq!(payload.sha256, sha256_file(&out).unwrap());
    // Small: inline, no piece staged.
    let small = tmp.0.join("small.bundle");
    std::fs::write(&small, b"tiny").unwrap();
    let before = node.asked.load(Ordering::Relaxed);
    let inline = send_file(|order| node.answer(order), &ThreadId::parse("thr_01JD0000000000000000000009").unwrap(), GitStageKind::Bundle, &small, &digest, &tokens, &alone()).await.unwrap();
    assert_eq!(tokens.lock().unwrap().len(), 1, "nothing staged for it");
    assert_eq!(inline.base64.as_deref(), Some("dGlueQ=="));
    assert_eq!(node.asked.load(Ordering::Relaxed), before);
    // A bundle that changes size while read is refused.
    let liar = FakeNode { export: body.clone(), staged: Mutex::new(Vec::new()), asked: AtomicUsize::new(0), lie_size: true };
    let why = read_pieces(|order| liar.answer(order), "gh-token", body.len() as u64, &tmp.0.join("liar.bundle")).await.unwrap_err();
    assert!(why.contains("changed"), "{why}");
    // Past the limit, nothing is asked.
    let why = read_pieces(|order| node.answer(order), "gh-token", GIT_HANDOFF_BUNDLE_MOST + 1, &tmp.0.join("huge.bundle")).await.unwrap_err();
    assert!(why.contains("at most 1024 MiB"), "{why}");
    assert_eq!(node.asked.load(Ordering::Relaxed), before);
    assert!(!tmp.0.join("huge.bundle").exists());
}

/// A node whose pieces take a while, a later one often answered before an
/// earlier: how many were asked, and how many were on the way at once.
#[derive(Default)]
struct SlowNode {
    export: Vec<u8>,
    asked: AtomicUsize,
    done: AtomicUsize,
    in_flight: AtomicUsize,
    most_in_flight: AtomicUsize,
    /// The offset of each piece that had the bundle let go.
    released: Mutex<Vec<u64>>,
    /// Answers the piece at this offset one byte short.
    short_at: Option<u64>,
    /// Answers the piece at this offset one byte long.
    long_at: Option<u64>,
}

impl SlowNode {
    async fn answer(&self, order: HubFrame) -> Result<NodeFrame, String> {
        let HubFrame::GitBundleReadPiece(o) = order else { panic!("not a piece: {order:?}") };
        assert!((1..=ATTACHMENT_PIECE_MOST).contains(&o.length), "a piece is 1 byte to 1 MiB");
        let nth = self.asked.fetch_add(1, Ordering::SeqCst);
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.most_in_flight.fetch_max(now, Ordering::SeqCst);
        if o.release {
            assert_eq!((now, self.done.load(Ordering::SeqCst)), (1, nth), "the bundle is let go only once every other piece has come");
            self.released.lock().unwrap().push(o.offset);
        }
        for _ in 0..(READ_PIECES_WINDOW - nth % READ_PIECES_WINDOW) * 3 {
            tokio::task::yield_now().await;
        }
        let mut bytes = self.export[o.offset as usize..(o.offset + o.length) as usize].to_vec();
        if self.short_at == Some(o.offset) {
            bytes.pop();
        }
        if self.long_at == Some(o.offset) {
            bytes.push(0);
        }
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        self.done.fetch_add(1, Ordering::SeqCst);
        Ok(NodeFrame::GitBundlePiece(GitBundlePiece { id: o.id, offset: o.offset, size: self.export.len() as u64, base64: Some(base64::engine::general_purpose::STANDARD.encode(bytes)), error: None }))
    }
}

/// A bundle past the 32 MiB a handoff once held to is read whole, several
/// pieces on the way at once and never more than the window, each asked for
/// once, and let go with its last, alone.
#[tokio::test]
async fn a_large_bundles_pieces_come_several_at_once_and_its_last_alone() {
    let tmp = Tmp::new();
    let piece = ATTACHMENT_PIECE_MOST as usize;
    // The last piece part of one, then a whole one; and fewer than a window.
    for (n, size) in [33 * piece + 777, 10 * piece, 2 * piece, piece + 1].into_iter().enumerate() {
        let node = SlowNode { export: noise(size), ..Default::default() };
        let out = tmp.0.join(format!("read-{n}.bundle"));
        read_pieces(|order| node.answer(order), "gh-token", size as u64, &out).await.unwrap();
        assert!(std::fs::read(&out).unwrap() == node.export, "{size} bytes, as they were");
        let pieces = size.div_ceil(piece);
        assert_eq!(node.asked.load(Ordering::SeqCst), pieces, "{size} bytes: each piece asked for once");
        assert_eq!(node.most_in_flight.load(Ordering::SeqCst), (pieces - 1).min(READ_PIECES_WINDOW), "{size} bytes");
        assert_eq!(*node.released.lock().unwrap(), [((pieces - 1) * piece) as u64], "{size} bytes: let go once, with the last");
    }
}

#[tokio::test]
async fn an_empty_bundle_asks_nothing_and_a_small_one_asks_once() {
    let tmp = Tmp::new();
    for (size, asked) in [(0, 0), (1, 1), (ATTACHMENT_PIECE_MOST as usize, 1)] {
        let node = SlowNode { export: noise(size), ..Default::default() };
        let out = tmp.0.join(format!("small-{size}.bundle"));
        read_pieces(|order| node.answer(order), "gh-token", size as u64, &out).await.unwrap();
        assert!(std::fs::read(&out).unwrap() == node.export, "{size} bytes, as they were");
        assert_eq!((node.asked.load(Ordering::SeqCst), node.released.lock().unwrap().len()), (asked, asked), "{size} bytes");
    }
}

/// A piece short or long, first, in the middle or last, is refused: never a
/// gap in what is written, and nothing let go before its time.
#[tokio::test]
async fn a_piece_that_comes_short_or_long_is_refused() {
    let tmp = Tmp::new();
    let size = 10 * ATTACHMENT_PIECE_MOST + 5;
    for nth in [0, 4, 10] {
        let at = Some(nth * ATTACHMENT_PIECE_MOST);
        for (what, short_at, long_at) in [("short", at, None), ("long", None, at)] {
            let node = SlowNode { export: noise(size as usize), short_at, long_at, ..Default::default() };
            let why = read_pieces(|order| node.answer(order), "gh-token", size, &tmp.0.join(format!("{what}-{nth}.bundle"))).await.unwrap_err();
            assert!(why.contains("short or long"), "{what} {nth}: {why}");
            assert_eq!(node.released.lock().unwrap().len(), usize::from(nth == 10), "{what} {nth}");
        }
    }
}

/// What a machine says of a bundle is taken up to 1 GiB, and no further.
#[test]
fn a_handoff_carries_up_to_a_gibibyte() {
    assert_eq!(GIT_HANDOFF_BUNDLE_MOST, 1 << 30);
    let said = |bundle_bytes: u64| GitExportInfo {
        branch: "feat/x".into(),
        commit: "a".repeat(40),
        base_commit: "b".repeat(40),
        base_ref: "origin/main".into(),
        bundle_bytes,
        bundle_sha256: "c".repeat(64),
        ..Default::default()
    };
    for fits in [33 << 20, GIT_HANDOFF_BUNDLE_MOST] {
        assert_eq!(bounded(said(fits)).unwrap().bundle_bytes, fits);
    }
    let why = bounded(said(GIT_HANDOFF_BUNDLE_MOST + 1)).unwrap_err();
    assert!(why.contains("at most 1024 MiB"), "{why}");
}

/// A workspace with a project, its Hive's discussion, a workhorse thread
/// the Hive started, a Home thread, and a run of a routine in the project.
struct World {
    store: pill_record::SqliteStore,
    me: Actor,
    hive: ThreadId,
    workhorse: ThreadId,
    home: ThreadId,
    routine_run: ThreadId,
    hive_role: pill_proto::RoleId,
    workhorse_role: pill_proto::RoleId,
    now: pill_proto::Millis,
    n: u32,
}

impl World {
    fn apply(&mut self, by: Actor, command: pill_proto::Command) -> pill_proto::Output {
        use pill_record::RecordStore;
        self.n += 1;
        self.store.apply(&pill_proto::Envelope::new(format!("g{}", self.n), by, command), self.now).unwrap().output
    }

    fn reads_only(&mut self, role: &pill_proto::RoleId, reads_only: bool) {
        let update: pill_proto::command::RoleUpdate = serde_json::from_value(json!({ "role": role, "reads_only": reads_only })).unwrap();
        let me = self.me.clone();
        self.apply(me, pill_proto::Command::RoleUpdate(update));
    }

    fn policy(&self, thread: &ThreadId) -> PushPolicy {
        push_policy(&self.store, &Actor::Thread { thread: thread.clone() }).unwrap()
    }

    fn row(&self, thread: &ThreadId) -> pill_proto::Thread {
        self.store.find::<pill_proto::Thread>(thread.as_str()).unwrap().unwrap()
    }

    /// A routine of the workspace's, on; under test if `test`.
    fn routine(&mut self, test: bool) -> pill_proto::RoutineId {
        use pill_proto::command::{OnRoutine, RoutineCreate};
        let me = self.me.clone();
        let made = self.apply(
            me.clone(),
            pill_proto::Command::RoutineCreate(RoutineCreate {
                id: None,
                scope: pill_proto::Scope::Workspace,
                name: format!("Sweep {}", self.n),
                note: String::new(),
                reads: None,
                when: pill_proto::RoutineWhen::Manual,
                does: pill_proto::RoutineDoes::Turn { text: "Look over what came in".into(), thread: None, role: None, to: pill_proto::RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None },
                settings: Default::default(),
                gate: None,
            }),
        );
        let pill_proto::Output::Created { row } = made else { panic!("{made:?}") };
        let routine: pill_proto::RoutineId = row.id.parse().unwrap();
        if test {
            self.apply(me, pill_proto::Command::RoutineTest(OnRoutine { routine: routine.clone() }));
        }
        let state = self.store.find::<pill_proto::Routine>(routine.as_str()).unwrap().unwrap().state;
        assert_eq!(state, if test { pill_proto::RoutineState::Test } else { pill_proto::RoutineState::On });
        routine
    }

    /// A thread `by` starts in the project, in `role`: it comes from `by`.
    fn helper_of(&mut self, by: &ThreadId, role: &pill_proto::RoleId) -> ThreadId {
        let project = self.row(by).project.unwrap();
        let create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "project": project, "title": "A helper", "role": role })).unwrap();
        match self.apply(Actor::Thread { thread: by.clone() }, pill_proto::Command::ThreadCreate(create)) {
            pill_proto::Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        }
    }

    fn denial(&self, row: &pill_proto::Thread) -> (PushPolicy, Option<&'static str>) {
        (policy_of(&self.store, row).unwrap(), denial_of(&self.store, row).unwrap())
    }

    fn verdict(&self, row: &pill_proto::Thread) -> Verdict {
        verdict_of(&self.store, row).unwrap()
    }
}

fn world() -> World {
    use pill_proto::command::*;
    use pill_proto::{Output, Role, Scope};
    use pill_record::RecordStore;
    let mut store = pill_record::SqliteStore::in_memory().unwrap();
    let now: pill_proto::Millis = 1_800_000_000_000;
    let member = store.init("A workspace", "The owner", now).unwrap();
    let me = Actor::Member { member };
    let mut n = 0u32;
    let mut made = |store: &mut pill_record::SqliteStore, by: Actor, command: Command| -> String {
        n += 1;
        match store.apply(&pill_proto::Envelope::new(format!("w{n}"), by, command), now).unwrap().output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        }
    };
    let project: ProjectId = made(&mut store, me.clone(), Command::ProjectCreate(ProjectCreate { id: None, name: "Engineering".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).parse().unwrap();
    let role_of = |store: &pill_record::SqliteStore, kind: pill_proto::ProjectRole| store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(kind) && matches!(&r.scope, Scope::Project { project: of } if *of == project)).unwrap().id;
    let (hive_role, workhorse_role) = (role_of(&store, pill_proto::ProjectRole::Hive), role_of(&store, pill_proto::ProjectRole::Workhorse));
    let hive: ThreadId = made(&mut store, me.clone(), Command::DiscussionCreate(DiscussionCreate { project: project.clone(), title: "Merge".into(), first_message: "Merge the wave".into(), mentions: vec![], from_thread: None })).parse().unwrap();
    let thread = |project: Option<ProjectId>, role: Option<pill_proto::RoleId>, origin: Option<pill_proto::ThreadOrigin>| ThreadCreate {
        id: None,
        project,
        title: "A thread".into(),
        ask: None,
        role,
        model: None,
        harness: None,
        place: None,
        origin,
        parent: None,
        outcomes: Vec::new(),
        short_desc: None,
        focus_paths: Vec::new(),
        target: None,
        anywhere: false,
        paths: Vec::new(),
        folder: None,
        effort: None,
        claim_item: None,
        worktree: None,
        claim_lease_ms: None,
        expected_holder_role: None,
        sandbox_image: None,
        first_message: None,
        speed: None,
        source: None,
        handoff: None,
        handoff_post: None,
    };
    let workhorse: ThreadId = made(&mut store, Actor::Thread { thread: hive.clone() }, Command::ThreadCreate(thread(Some(project.clone()), Some(workhorse_role.clone()), None))).parse().unwrap();
    let home: ThreadId = made(&mut store, me.clone(), Command::ThreadCreate(thread(None, None, None))).parse().unwrap();
    let routine = pill_proto::ThreadOrigin::Routine { routine: pill_proto::IdGen::new().id(7), listed: false };
    let routine_run: ThreadId = made(&mut store, Actor::Hub, Command::ThreadCreate(thread(Some(project.clone()), Some(workhorse_role.clone()), Some(routine)))).parse().unwrap();
    World { store, me, hive, workhorse, home, routine_run, hive_role, workhorse_role, now, n: 100 }
}

/// Hill-Climb 13A-2: a publish for an item the thread does not hold says
/// where the item stands, from the record: unclaimed (claim it first),
/// another thread's (named, never claimed for it), not open, or none of
/// this project's (another project's holder never told); each says to
/// pass `item: null` to publish without one.
#[test]
fn an_item_not_held_is_refused_saying_where_it_stands() {
    use pill_proto::Command;
    let mut w = world();
    let command = |name: &str, args: Value| -> Command { serde_json::from_value(json!({ "name": name, "args": args })).unwrap() };
    let project = w.store.find::<pill_proto::Thread>(w.workhorse.as_str()).unwrap().unwrap().project.unwrap();
    let filed = |w: &mut World, title: &str| -> String {
        let me = w.me.clone();
        match w.apply(me, command("item.file", json!({ "project": project, "title": title }))) {
            pill_proto::Output::Filed { item, .. } => item.to_string(),
            other => panic!("{other:?}"),
        }
    };
    let (open, held, dropped) = (filed(&mut w, "Open"), filed(&mut w, "Held"), filed(&mut w, "Dropped"));
    let worker = w.workhorse.clone();
    w.apply(Actor::Thread { thread: worker.clone() }, command("item.claim", json!({ "item": held })));
    let me = w.me.clone();
    w.apply(me, command("item.drop", json!({ "item": dropped, "note": "No longer owed" })));
    let now = w.now + 1;
    let caller = w.hive.clone();
    let standing = |item: &str| item_standing(&w.store, &caller, &project, item, now).unwrap();
    assert_eq!(standing(&open), ItemStanding::Unclaimed);
    assert_eq!(standing(&held), ItemStanding::HeldBy(Some(worker.clone())));
    assert_eq!(standing(&dropped), ItemStanding::NotOpen("dropped"));
    assert_eq!(standing("itm_01JD00000000000000000NONE"), ItemStanding::Unknown);
    assert_eq!(standing("not an id"), ItemStanding::Unknown);
    // Another project's item is none of this one's: its holder never told.
    let elsewhere: ProjectId = "prj_01JD0000000000000000000002".parse().unwrap();
    assert_eq!(item_standing(&w.store, &caller, &elsewhere, &held, now).unwrap(), ItemStanding::Unknown);
    // A claim whose lease ran out is no one's.
    assert_eq!(item_standing(&w.store, &caller, &project, &held, now + 365 * 24 * 3_600_000).unwrap(), ItemStanding::Unclaimed);

    let said = unheld_item(&open, Some(&ItemStanding::Unclaimed));
    assert!(said.contains(&format!("`{open}` is unclaimed")) && said.contains("claim it first (`item_claim`)"), "{said}");
    let said = unheld_item(&held, Some(&ItemStanding::HeldBy(Some(worker.clone()))));
    assert!(said.contains(&format!("held by {worker}")) && said.contains("`item_release`") && said.contains("`item_claim`") && !said.contains("`item_hold`") && !said.contains("claim it first"), "{said}");
    let said = unheld_item(&dropped, Some(&ItemStanding::NotOpen("dropped")));
    assert!(said.contains("is dropped, no longer open") && said.contains("reopen it (`item_reopen`) and claim it (`item_claim`), or pass `item: null`"), "{said}");
    // Hill-Climb 13A-2 residual: a parked item is neither reopened nor
    // claimed (both refused on it), and a worker never wakes it.
    let parked = filed(&mut w, "Parked");
    let me = w.me.clone();
    w.apply(me, command("item.park", json!({ "item": parked, "until": now + 3_600_000 })));
    assert_eq!(item_standing(&w.store, &caller, &project, &parked, now).unwrap(), ItemStanding::NotOpen("later"));
    let said = unheld_item(&parked, Some(&ItemStanding::NotOpen("later")));
    assert!(said.contains(&format!("`{parked}` is parked (later)")) && said.contains("its project's Hive brings it back") && said.contains("`item_claim`"), "{said}");
    assert!(!said.contains("item_reopen") && !said.contains("reopen it") && !said.contains("no longer open"), "{said}");
    let said = unheld_item(&dropped, Some(&ItemStanding::NotOpen("closed")));
    assert!(said.contains("is closed, no longer open") && said.contains("`item_reopen`"), "closed keeps its way back: {said}");
    let said = unheld_item("itm_x", Some(&ItemStanding::Unknown));
    assert!(said.contains("no item of this thread's project") && said.contains("`record_rows` with `collection: \"items\"`") && !said.contains("items_list"), "{said}");
    for standing in [None, Some(ItemStanding::Unclaimed), Some(ItemStanding::HeldBy(Some(worker.clone()))), Some(ItemStanding::HeldBy(None)), Some(ItemStanding::NotOpen("closed")), Some(ItemStanding::NotOpen("later")), Some(ItemStanding::Unknown)] {
        let said = unheld_item(&open, standing.as_ref());
        assert!(said.contains("or pass `item: null` to publish without linking an item"), "{standing:?}: {said}");
        // Leaving `item` out links the one item held: never the way to none.
        assert!(!said.contains("leave `item` out"), "{standing:?}: {said}");
    }
    // An id is said at most 64 characters, without control characters.
    let said = unheld_item(&format!("itm_\u{1b}[31m{}", "x".repeat(100)), None);
    assert!(!said.contains('\u{1b}') && !said.contains(&"x".repeat(61)), "{said}");
}

/// The holder of an item is named only to a thread that sees it: one of the
/// same project started from work that is sealed since, and the owner's
/// assistant's own conversation, are "another thread", with no id; a holder
/// that is seen is named as ever. From behind the wall the project's items
/// are not seen at all, so one is said as one there is none of.
#[test]
fn the_holder_of_an_item_is_named_only_to_a_thread_that_sees_it() {
    let mut w = world();
    let project = world_project(&w);
    let (hive, worker) = (w.hive.clone(), w.workhorse.clone());
    let hold = |w: &mut World, title: &str, by: &ThreadId| -> String {
        let item = file_for_agents(w, None, title, &[]);
        record_command(w, "item.claim", json!({ "item": item, "thread": by, "lease": 3_600_000 }));
        item
    };
    let said = |w: &World, caller: &ThreadId, item: &str| -> (ItemStanding, String) {
        let standing = item_standing(&w.store, caller, &project, item, w.now).unwrap();
        let why = unheld_item(item, Some(&standing));
        (standing, why)
    };
    let named = |w: &World, caller: &ThreadId, item: &str, holder: &ThreadId| {
        let (standing, why) = said(w, caller, item);
        assert_eq!(standing, ItemStanding::HeldBy(Some(holder.clone())), "{caller}");
        assert!(why.contains(&format!("held by {holder}, not by this thread")) && why.contains(&format!("({holder} hands it on")), "{why}");
    };
    let unnamed = |w: &World, caller: &ThreadId, item: &str| {
        let (standing, why) = said(w, caller, item);
        assert_eq!(standing, ItemStanding::HeldBy(None), "{caller}");
        assert!(why.contains(&format!("`{item}` is held by another thread, not by this thread")) && why.contains("(its holder hands it on by releasing it (`item_release`)"), "{why}");
        assert!(why.contains("or pass `item: null` to publish without linking an item"), "{why}");
        assert!(!why.contains("thr_"), "no thread is named: {why}");
    };

    // A thread of the project's, a helper of another project's thread:
    // named while that project is open, and not once it is sealed.
    let client: ProjectId = made(&mut w, "project.create", json!({ "name": "Client A" })).parse().unwrap();
    let client_hive = made(&mut w, "thread.create", json!({ "project": client, "title": "Hive" }));
    let walled: ThreadId = made(&mut w, "thread.create", json!({ "project": project, "title": "From Client A", "parent": { "thread": client_hive, "as": "helper" } })).parse().unwrap();
    let theirs = hold(&mut w, "Held from Client A", &walled);
    let ours = hold(&mut w, "Held by the worker", &worker);
    named(&w, &hive, &theirs, &walled);
    named(&w, &walled, &ours, &worker);
    let compartment = made(&mut w, "compartment.create", json!({ "name": "Client A work", "sealed": true }));
    record_command(&mut w, "project.set_compartment", json!({ "project": client, "compartment": compartment }));
    unnamed(&w, &hive, &theirs);
    unnamed(&w, &worker, &theirs);
    let (standing, why) = said(&w, &walled, &ours);
    assert_eq!(standing, ItemStanding::Unknown, "{why}");
    assert!(why.contains("no item of this thread's project") && !why.contains("thr_") && !why.contains("held by"), "{why}");
    named(&w, &hive, &ours, &worker);

    // The owner's assistant's own conversation, on his line.
    let assistant = owners_assistant(&mut w);
    let kept = hold(&mut w, "Held by the assistant", &assistant);
    unnamed(&w, &hive, &kept);
    unnamed(&w, &worker, &kept);
}

/// An item of the thread's own project that it does not see, owed by a thread
/// across a sealed wall, is to `branch_publish` one there is none of,
/// however it stands: unclaimed, held (by a thread it sees, or by one it
/// does not), parked or no longer open. Seen, it is said as ever.
#[test]
fn an_item_owed_by_a_thread_not_seen_stands_as_one_there_is_none_of() {
    let mut w = world();
    let project = world_project(&w);
    let (hive, worker) = (w.hive.clone(), w.workhorse.clone());
    let client: ProjectId = made(&mut w, "project.create", json!({ "name": "Client A" })).parse().unwrap();
    let client_hive = made(&mut w, "thread.create", json!({ "project": client, "title": "Hive" }));
    let walled: ThreadId = made(&mut w, "thread.create", json!({ "project": project, "title": "From Client A", "parent": { "thread": client_hive, "as": "helper" } })).parse().unwrap();
    let mut owed = |title: &str, by: &ThreadId| filed(&mut w, json!({ "project": project, "thread": by, "title": title, "holder": { "kind": "agent" }, "auto_dispatch": false }));
    let (free, held, theirs, parked, dropped) = (owed("Free", &walled), owed("Held", &walled), owed("Held by its own", &walled), owed("Parked", &walled), owed("Dropped", &walled));
    let ours = owed("Owed by the worker", &worker);
    for (item, by) in [(&held, &worker), (&theirs, &walled)] {
        record_command(&mut w, "item.claim", json!({ "item": item, "thread": by, "lease": 3_600_000 }));
    }
    let until = w.now + 3_600_000;
    record_command(&mut w, "item.park", json!({ "item": parked, "until": until }));
    record_command(&mut w, "item.drop", json!({ "item": dropped, "note": "No longer owed" }));
    let standings = |w: &World, caller: &ThreadId| [&free, &held, &theirs, &parked, &dropped, &ours].map(|item| item_standing(&w.store, caller, &project, item, w.now).unwrap());
    let open = [ItemStanding::Unclaimed, ItemStanding::HeldBy(Some(worker.clone())), ItemStanding::HeldBy(Some(walled.clone())), ItemStanding::NotOpen("later"), ItemStanding::NotOpen("dropped"), ItemStanding::Unclaimed];
    assert_eq!(standings(&w, &hive), open, "seen, each as it stands");

    let compartment = made(&mut w, "compartment.create", json!({ "name": "Client A work", "sealed": true }));
    record_command(&mut w, "project.set_compartment", json!({ "project": client, "compartment": compartment }));
    let none = ItemStanding::Unknown;
    let sealed = [none.clone(), none.clone(), none.clone(), none.clone(), none, ItemStanding::Unclaimed];
    assert_eq!(standings(&w, &hive), sealed, "unseen, there is none");
    assert_eq!(standings(&w, &worker), sealed, "nor to one that holds one of them");
    let never = item_id(9).to_string();
    let said = |item: &str| unheld_item(item, Some(&item_standing(&w.store, &hive, &project, item, w.now).unwrap()));
    assert_eq!(said(&theirs).replace(&theirs, &never), said(&never), "said in the very words of one never there");
}

/// Asked of no thread and no item, the record is not read at all: here one
/// that cannot be.
#[test]
fn nothing_asked_of_reads_nothing_of_the_record() {
    let tmp = Tmp::new();
    let path = tmp.0.join("record.db");
    let mut store = pill_record::SqliteStore::open(&path).unwrap();
    store.init("A workspace", "The owner", 1).unwrap();
    Connection::open(&path).unwrap().execute("DROP TABLE r_thread", []).unwrap();
    let caller = thread_n(1);
    assert!(named_seen(&store, &caller, asked_of(&[&thread_n(2)])).is_err(), "the premise: no thread can be read");
    assert!(named_seen(&store, &caller, asked_for(&[], &[item_id(1).as_str()])).is_err());
    assert_eq!(named_seen(&store, &caller, Named::default()).unwrap(), Named::default());
}

/// The owner's assistant's own conversation, on his iMessage line.
fn owners_assistant(w: &mut World) -> ThreadId {
    let plugin = pill_proto::command::PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: pill_proto::PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: pill_proto::PluginPermissions::default(),
        offers: pill_proto::PluginOffers { audience: pill_proto::Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    };
    w.apply(Actor::Hub, pill_proto::Command::HubPluginBuiltIn(plugin));
    let line = pill_proto::command::ChannelAdd {
        name: "imessage".into(),
        plugin: Some("dev.pill.sendblue".into()),
        assistant: true,
        member_address: Some(phone("+15550100")),
        ..Default::default()
    };
    let me = w.me.clone();
    w.apply(me, pill_proto::Command::ChannelAdd(line));
    w.store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread")
}

fn phone(address: &str) -> pill_proto::ChannelAddress {
    pill_proto::ChannelAddress { kind: "phone".into(), address: address.into() }
}

/// The assistant's conversation with a trusted contact, on the line
/// [`owners_assistant`] made.
fn contacts_conversation(w: &mut World) -> ThreadId {
    let place = made(w, "place.add", json!({ "kind": "node", "name": "Guests", "where": "here", "at_once": 4, "when_full": { "then": "queue" } }));
    w.apply(Actor::Hub, pill_proto::Command::HubChannelReceived(pill_proto::command::ChannelReceived::text("imessage", phone("+15550111"), "hi it's Maya", 2)));
    let request = w.store.all::<pill_proto::AssistantRequest>().unwrap().into_iter().find(|asked| asked.from.address == "+15550111").expect("her request").id;
    let approve = pill_proto::ContactApprove {
        request,
        access: pill_proto::AccessChoice::preset(pill_proto::Tier::Trusted),
        runs_at: Some(pill_proto::RunsAt::Place(place.parse().unwrap())),
        name: Some("Maya".into()),
        contact: None,
        confirm_preapproval: false,
        preapproval: None,
        messages: Vec::new(),
        change_access: false,
    };
    let me = w.me.clone();
    w.apply(me, pill_proto::Command::AssistantContactApprove(approve));
    w.store.all::<pill_proto::Thread>().unwrap().into_iter().find(pill_proto::Thread::contact_conversation).expect("her conversation").id
}

/// [`LocalOrigin`], the calling thread seeing only the threads and items of
/// `sees` (none said: its sight cannot be read), and each time it was asked,
/// of which, kept.
struct Eyes {
    origin: LocalOrigin,
    sees: Option<Named>,
    asked: Mutex<Vec<Named>>,
}

impl Eyes {
    /// Seeing these threads, and no item.
    fn new(bare: &Path, sees: Option<&[&ThreadId]>) -> Eyes {
        Eyes::seeing(bare, sees.map(asked_of))
    }

    fn seeing(bare: &Path, sees: Option<Named>) -> Eyes {
        Eyes { origin: LocalOrigin(bare.to_path_buf()), sees, asked: Mutex::default() }
    }

    /// What it was asked of since last read, one a read.
    fn asked(&self) -> Vec<Named> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

impl Remotes for Eyes {
    fn remote<'a>(&'a self, origin_url: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<Origin, String>> + Send + 'a>> {
        self.origin.remote(origin_url)
    }

    fn repo_of<'a>(&'a self, repo: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        self.origin.repo_of(repo)
    }

    fn allows_local_origin(&self) -> bool {
        true
    }

    fn named_seen<'a>(&'a self, asked: Named) -> Pin<Box<dyn Future<Output = Result<Named, String>> + Send + 'a>> {
        self.asked.lock().unwrap().push(asked.clone());
        let seen = self.sees.as_ref().ok_or_else(|| "the record is busy".to_owned()).map(|sees| Named { threads: &asked.threads & &sees.threads, items: &asked.items & &sees.items });
        Box::pin(async move { seen })
    }
}

/// `threads`, as one read asks of them.
fn asked_of(threads: &[&ThreadId]) -> Named {
    asked_for(threads, &[])
}

/// `threads` and `items`, as one read asks of them.
fn asked_for(threads: &[&ThreadId], items: &[&str]) -> Named {
    Named { threads: threads.iter().map(|thread| (*thread).clone()).collect(), items: items.iter().map(|item| item.parse().unwrap()).collect() }
}

/// What an answer or a refusal may name, read from the record at once for
/// every thread asked of: never one across a sealed wall, either way, the
/// owner's assistant's conversation or a contact's, a removed thread or one
/// never there; and nothing to a caller no longer there.
#[test]
fn the_threads_a_caller_sees_are_read_together_and_never_past_a_wall_an_assistants_hold_or_a_removal() {
    let mut w = world();
    let (project, hive, worker) = (world_project(&w), w.hive.clone(), w.workhorse.clone());
    let client: ProjectId = made(&mut w, "project.create", json!({ "name": "Client A" })).parse().unwrap();
    let client_hive = made(&mut w, "thread.create", json!({ "project": client, "title": "Hive" }));
    let walled: ThreadId = made(&mut w, "thread.create", json!({ "project": project, "title": "From Client A", "parent": { "thread": client_hive, "as": "helper" } })).parse().unwrap();
    let removed: ThreadId = made(&mut w, "thread.create", json!({ "project": project, "title": "Short-lived" })).parse().unwrap();
    let assistant = owners_assistant(&mut w);
    let contact = contacts_conversation(&mut w);
    let never = thread_n(9);
    let seen = |w: &World, caller: &ThreadId| named_seen(&w.store, caller, asked_of(&[&hive, &worker, &walled, &removed, &assistant, &contact, &never])).unwrap();

    assert_eq!(seen(&w, &worker), asked_of(&[&hive, &worker, &walled, &removed]), "all of its project's, open");
    record_command(&mut w, "thread.remove", json!({ "thread": removed }));
    assert_eq!(seen(&w, &worker), asked_of(&[&hive, &worker, &walled]), "but one removed");
    let compartment = made(&mut w, "compartment.create", json!({ "name": "Client A work", "sealed": true }));
    record_command(&mut w, "project.set_compartment", json!({ "project": client, "compartment": compartment }));
    assert_eq!(seen(&w, &worker), asked_of(&[&hive, &worker]), "nor one sealed from it");
    assert_eq!(seen(&w, &hive), asked_of(&[&hive, &worker]), "the Hive's as a worker's");
    let across = seen(&w, &walled);
    assert!(across.threads.contains(&walled) && !across.threads.contains(&worker) && !across.threads.contains(&hive), "nor from the other side: {across:?}");
    for gone in [&removed, &never] {
        assert!(seen(&w, gone).is_empty(), "a caller not there sees none");
    }
}

/// `branch_list` names the thread that published each handoff only when the
/// caller sees it, asked of all of them in one read; else null, the rest of
/// the row as it was. Narrowed to a thread the caller does not see (or whose
/// sight cannot be read), it is the answer for a thread that published
/// nothing.
#[tokio::test]
async fn a_list_names_only_the_threads_its_caller_sees_and_is_empty_narrowed_to_one_it_does_not() {
    let tmp = Tmp::new();
    let store = Arc::new(Store::open(&tmp.0).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let (caller, seen, unseen, idle) = (thread_n(20), thread_n(21), thread_n(22), thread_n(23));
    let rows = [("gho_own", caller.as_str()), ("gho_seen", seen.as_str()), ("gho_unseen", unseen.as_str()), ("gho_seen2", seen.as_str()), ("gho_odd", "not a thread")];
    for (n, (id, by)) in rows.iter().enumerate() {
        keep(&store, &tmp, &Handoff { source_thread: (*by).into(), item: None, ..handoff(id, project.as_str(), "feat/x", &format!("{n}").repeat(40), 1_000 - n as i64) });
    }
    let list = async |eyes: &Eyes, thread: Option<&str>| {
        let filter = Filter { thread: thread.map(str::to_owned), limit: 20, ..Filter::default() };
        list_with(store.clone(), &project, &caller, eyes, filter, 1_001).await.unwrap()
    };
    let by = |page: &Value| -> Vec<(String, Value)> { page["handoffs"].as_array().unwrap().iter().map(|row| (row["handoff"].as_str().unwrap().to_owned(), row["source_thread"].clone())).collect() };
    let named = |names: [Value; 5]| -> Vec<(String, Value)> { rows.iter().map(|(id, _)| (*id).to_owned()).zip(names).collect() };

    let eyes = Eyes::new(&tmp.0, Some(&[&seen, &idle]));
    let page = list(&eyes, None).await;
    assert_eq!(by(&page), named([json!(caller), json!(seen), json!(null), json!(seen), json!(null)]));
    assert_eq!(eyes.asked(), [asked_of(&[&seen, &unseen])], "one read, each thread once, never of itself");
    let mut whole = handoff("gho_unseen", project.as_str(), "feat/x", &"2".repeat(40), 998).json(true, true);
    (whole["source_thread"], whole["item"]) = (json!(null), json!(null));
    assert_eq!(page["handoffs"][2], whole, "the rest of its row stays");

    let nothing = json!({ "handoffs": [] });
    assert_eq!(list(&eyes, Some(unseen.as_str())).await, nothing, "one it does not see");
    assert_eq!(list(&eyes, Some(idle.as_str())).await, nothing, "one it sees that published nothing: the same");
    assert_eq!(list(&eyes, Some("not a thread")).await, nothing);
    eyes.asked();
    assert_eq!(by(&list(&eyes, Some(seen.as_str())).await), [("gho_seen".to_owned(), json!(seen)), ("gho_seen2".to_owned(), json!(seen))]);
    assert_eq!(eyes.asked(), [asked_of(&[&seen])], "asked once, for its rows too");
    assert_eq!(by(&list(&eyes, Some(caller.as_str())).await), [("gho_own".to_owned(), json!(caller))]);
    assert!(eyes.asked().is_empty(), "its own: nothing to ask");

    let blind = Eyes::new(&tmp.0, None);
    assert_eq!(by(&list(&blind, None).await), named([json!(caller), json!(null), json!(null), json!(null), json!(null)]), "a sight that cannot be read names none but itself");
    assert_eq!(list(&blind, Some(seen.as_str())).await, nothing);
}

/// `branch_fetch`, `branch_push` and a tag's push name the thread of the
/// handoff and of each one it is stacked on (`stacked_on`) only when the
/// caller sees it, else null: asked of them all in one read, which failing
/// names none and undoes nothing.
#[tokio::test]
async fn a_fetch_a_push_and_a_tag_name_only_the_threads_their_caller_sees() {
    let (caller, seen, unseen) = (thread_n(70), thread_n(71), thread_n(72));
    for sight in ["mixed", "all", "none", "failed"] {
        for way in ["fetch", "push", "tag"] {
            let what = format!("{way}, {sight}");
            let w = StackWorld::new();
            let node = EngineNode { repos: [&caller, &seen, &unseen].into_iter().map(|t| (t.clone(), w.a.clone())).collect(), ..w.engine(&w.a) };
            // Three handoffs, each on the last: one by each thread not the
            // caller, and the top by the one that is unseen when any is.
            let mut base = w.b0.clone();
            for (n, by) in [&seen, &unseen, &unseen].into_iter().enumerate() {
                let next = commit(&w.a, &format!("{n}.txt"), "x\n", &format!("C{n}"));
                publish_with(&project_flow(&w.store, &w.project, &w.origin, &node, by, false, 1), &json!({ "base": base }), format!("gho_{n}")).await.unwrap();
                base = next;
            }
            let sees: Option<&[&ThreadId]> = match sight {
                "mixed" => Some(&[&seen]),
                "all" => Some(&[&seen, &unseen]),
                "none" => Some(&[]),
                _ => None,
            };
            let eyes = Eyes::new(&w.bare, sees);
            let name = |thread: &ThreadId| if sees.is_some_and(|sees| sees.contains(&thread)) { json!(thread) } else { json!(null) };
            let flow = |hive| project_flow(&w.store, &w.project, &eyes, &node, &caller, hive, 2);
            let stacked = |out: &Value| -> Vec<(Value, Value)> { out["stacked_on"].as_array().unwrap().iter().map(|h| (h["handoff"].clone(), h["source_thread"].clone())).collect() };
            let below = vec![(json!("gho_0"), name(&seen)), (json!("gho_1"), name(&unseen))];
            let sorted = |mut rows: Vec<(Value, Value)>| {
                rows.sort_by_key(|(id, _)| id.to_string());
                rows
            };
            let out = match way {
                "fetch" => {
                    let lower = fetch_with(&flow(false), &json!({ "handoff": "gho_0", "ref_name": "refs/pill/handoffs/lower" })).await.unwrap();
                    assert_eq!(lower["source_thread"], name(&seen), "{what}: {lower}");
                    assert_eq!(eyes.asked(), [asked_of(&[&seen])], "{what}");
                    let out = fetch_with(&flow(false), &json!({ "handoff": "gho_2" })).await.unwrap();
                    assert_eq!(out["source_thread"], name(&unseen), "{what}: {out}");
                    assert_eq!(eyes.asked(), [asked_of(&[&unseen])], "{what}");
                    out
                }
                "push" => {
                    let out = push_with(&flow(false), &json!({ "handoff": "gho_2", "remote_branch": "wip/top" }), "ghp_1".into()).await.unwrap();
                    assert_eq!((&out["source_thread"], sorted(stacked(&out))), (&name(&unseen), below), "{what}: {out}");
                    assert_eq!(eyes.asked(), [asked_of(&[&seen, &unseen])], "{what}: one read for them all");
                    assert_eq!(on_origin(&w.bare, "wip/top"), Some(base.clone()), "{what}");
                    out
                }
                _ => {
                    let out = tag_with(&flow(true), &json!({ "action": "push", "tag": "snap", "handoff_id": "gho_2" })).await.unwrap();
                    assert_eq!(sorted(stacked(&out)), below, "{what}: {out}");
                    assert_eq!(eyes.asked(), [asked_of(&[&seen, &unseen])], "{what}: one read for them all");
                    assert_eq!(tag_on(&w.bare, "snap"), Some(base.clone()), "{what}");
                    out
                }
            };
            for (thread, seen) in [(&seen, name(&seen)), (&unseen, name(&unseen))] {
                assert!(!seen.is_null() || !out.to_string().contains(thread.as_str()), "{what}: {out}");
            }
        }
    }
}

/// `branch_list` names the item each handoff is for only when the caller sees
/// it, else null, asked of with the threads in one read. Narrowed to an item
/// the caller does not see (or whose sight cannot be read), it is the answer
/// for an item nothing was published for, the store never asked; narrowed
/// to one it sees, or to a thread, what else its rows name is held the same.
#[tokio::test]
async fn a_list_names_only_the_items_its_caller_sees_and_is_empty_narrowed_to_one_it_does_not() {
    let tmp = Tmp::new();
    let store = Arc::new(Store::open(&tmp.0).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let (caller, seen, unseen) = (thread_n(20), thread_n(21), thread_n(22));
    let (i1, i2, idle) = (item_id(1).to_string(), item_id(2).to_string(), item_id(3).to_string());
    let rows = [("gho_own", &caller, Some(i1.as_str())), ("gho_hidden", &seen, Some(i2.as_str())), ("gho_unseen", &unseen, Some(i1.as_str())), ("gho_none", &seen, None), ("gho_odd", &caller, Some("not an item"))];
    for (n, (id, by, item)) in rows.iter().enumerate() {
        keep(&store, &tmp, &Handoff { source_thread: by.to_string(), item: item.map(str::to_owned), ..handoff(id, project.as_str(), "feat/x", &format!("{n}").repeat(40), 1_000 - n as i64) });
    }
    let list = async |eyes: &Eyes, thread: Option<&ThreadId>, item: Option<&str>| {
        let filter = Filter { thread: thread.map(ThreadId::to_string), item: item.map(str::to_owned), limit: 20, ..Filter::default() };
        list_with(store.clone(), &project, &caller, eyes, filter, 1_001).await
    };
    let named = |page: Result<Value, String>| -> Vec<(String, Value, Value)> { page.unwrap()["handoffs"].as_array().unwrap().iter().map(|row| (row["handoff"].as_str().unwrap().to_owned(), row["source_thread"].clone(), row["item"].clone())).collect() };
    let row = |id: &str, by: Option<&ThreadId>, item: Option<&str>| (id.to_owned(), json!(by), json!(item));
    let nothing = json!({ "handoffs": [] });

    let eyes = Eyes::seeing(&tmp.0, Some(asked_for(&[&seen], &[&i1, &idle])));
    let all = named(list(&eyes, None, None).await);
    assert_eq!(all, [row("gho_own", Some(&caller), Some(&i1)), row("gho_hidden", Some(&seen), None), row("gho_unseen", None, Some(&i1)), row("gho_none", Some(&seen), None), row("gho_odd", Some(&caller), None)]);
    assert_eq!(eyes.asked(), [asked_for(&[&seen, &unseen], &[&i1, &i2])], "threads and items in one read");

    assert_eq!(named(list(&eyes, None, Some(&i1)).await), [row("gho_own", Some(&caller), Some(&i1)), row("gho_unseen", None, Some(&i1))], "narrowed to one it sees, a thread it does not is still not named");
    assert_eq!(eyes.asked(), [asked_for(&[], &[&i1]), asked_of(&[&unseen])], "the item not asked of again");
    assert_eq!(named(list(&eyes, Some(&seen), None).await), [row("gho_hidden", Some(&seen), None), row("gho_none", Some(&seen), None)], "narrowed to a thread it sees, an item it does not is still not named");
    assert_eq!(eyes.asked(), [asked_of(&[&seen]), asked_for(&[], &[&i2])], "the thread not asked of again");
    assert_eq!(named(list(&eyes, Some(&caller), Some(&i1)).await), [row("gho_own", Some(&caller), Some(&i1))]);
    assert_eq!(eyes.asked(), [asked_for(&[], &[&i1])], "narrowed to both, known before the store is asked");
    assert_eq!(list(&eyes, Some(&seen), Some(&i1)).await.unwrap(), nothing, "both seen, nothing of both");
    assert_eq!(eyes.asked(), [asked_for(&[&seen], &[&i1])], "both in one read");
    assert_eq!(list(&eyes, None, Some(&idle)).await.unwrap(), nothing, "one it sees nothing was published for");
    eyes.asked();

    // The store gone: only what is seen ever asks it.
    let blind = Eyes::new(&tmp.0, None);
    assert_eq!(named(list(&blind, None, None).await), all.iter().map(|(id, by, _)| (id.clone(), if *by == json!(caller) { by.clone() } else { json!(null) }, json!(null))).collect::<Vec<_>>(), "a sight that cannot be read names none");
    store.db().execute("DROP TABLE git_handoffs", []).unwrap();
    assert!(list(&eyes, None, Some(&i1)).await.is_err(), "the premise: the store cannot be asked");
    eyes.asked();
    for (thread, item) in [(None, i2.as_str()), (Some(&seen), &i2), (Some(&unseen), &i1), (None, "not an item"), (None, item_id(9).as_str())] {
        assert_eq!(list(&eyes, thread, Some(item)).await.unwrap(), nothing, "{thread:?}, {item}");
        assert!(eyes.asked().len() <= 1, "{thread:?}, {item}: at most one read");
    }
    assert_eq!(list(&blind, None, Some(&i1)).await.unwrap(), nothing);
}

/// `branch_publish`, `branch_fetch` and `branch_push` name the item of the
/// handoff only when the caller sees it, else null, asked of with the
/// threads in one read, which failing undoes nothing: the handoff and the
/// push stay kept for it. A tag's push names no item.
#[tokio::test]
async fn a_publish_a_fetch_and_a_push_name_the_item_only_when_their_caller_sees_it() {
    let (caller, below) = (thread_n(70), thread_n(71));
    let item = item_id(1).to_string();
    for (what, sees, told) in [("seen", Some(asked_for(&[], &[&item])), json!(item)), ("unseen", Some(asked_of(&[&below])), json!(null)), ("unread", None, json!(null))] {
        let w = StackWorld::new();
        let node = EngineNode { repos: [&caller, &below].into_iter().map(|t| (t.clone(), w.a.clone())).collect(), ..w.engine(&w.a) };
        let eyes = Eyes::seeing(&w.bare, sees);
        let holding = |thread: &ThreadId, hive: bool| Flow { claimed_items: vec![item.clone()], ..project_flow(&w.store, &w.project, &eyes, &node, thread, hive, 1) };
        let c1 = commit(&w.a, "1.txt", "x\n", "C1");
        let lower = publish_with(&holding(&below, false), &json!({ "base": w.b0 }), "gho_1".into()).await.unwrap();
        assert_eq!(lower["item"], told, "{what}: {lower}");
        commit(&w.a, "2.txt", "x\n", "C2");
        let upper = publish_with(&holding(&caller, false), &json!({ "base": c1 }), "gho_2".into()).await.unwrap();
        assert_eq!((&upper["item"], &upper["source_thread"]), (&told, &json!(caller)), "{what}: {upper}");
        assert_eq!(eyes.asked(), [asked_for(&[], &[&item]), asked_for(&[], &[&item])], "{what}");
        for id in ["gho_1", "gho_2"] {
            assert_eq!(w.store.get(w.project.as_str(), id, 2).unwrap().unwrap().item, Some(item.clone()), "{what}: kept for it");
        }

        let fetched = fetch_with(&holding(&caller, false), &json!({ "handoff": "gho_1" })).await.unwrap();
        assert_eq!(fetched["item"], told, "{what}: {fetched}");
        assert_eq!(eyes.asked(), [asked_for(&[&below], &[&item])], "{what}: one read");
        let pushed = push_with(&holding(&caller, false), &json!({ "handoff": "gho_2", "remote_branch": "wip/top" }), "ghp_1".into()).await.unwrap();
        assert_eq!((&pushed["item"], pushed["pushed"].as_bool(), pushed["stacked_on"].as_array().map(Vec::len)), (&told, Some(true), Some(1)), "{what}: {pushed}");
        assert_eq!(eyes.asked(), [asked_for(&[&below], &[&item])], "{what}: one read, with the threads it is stacked on");
        let repo = pushed["repo"].as_str().unwrap();
        assert_eq!(w.store.last_push(w.project.as_str(), repo, "refs/heads/wip/top").unwrap().unwrap().item, Some(item.clone()), "{what}: its push for it");
        let tagged = tag_with(&holding(&caller, true), &json!({ "action": "push", "tag": "snap", "handoff_id": "gho_2" })).await.unwrap();
        assert!(!tagged.to_string().contains("itm_"), "{what}: {tagged}");
        for out in [&lower, &upper, &fetched, &pushed] {
            assert!(!told.is_null() || !out.to_string().contains("itm_"), "{what}: {out}");
        }
    }
}

/// A publish that names an item the thread that started it holds is for it
/// only when the caller sees it. Not seen, or its sight not read, it is
/// refused in the very words of one there is none of, held or not, before
/// the machine is asked for a bundle; seen and not held, as ever.
#[tokio::test]
async fn a_publish_names_an_item_its_starter_holds_only_when_it_sees_it() {
    let w = StackWorld::new();
    commit(&w.a, "1.txt", "x\n", "C1");
    let node = w.engine(&w.a);
    let (held, other, never) = (item_id(1).to_string(), item_id(2).to_string(), item_id(9).to_string());
    let publish = async |eyes: &Eyes, item: &str, id: &str| {
        let flow = Flow { parent: Some(thread_n(71)), claimed_items: vec![held.clone()], ..project_flow(&w.store, &w.project, eyes, &node, &thread_n(70), false, 1) };
        publish_with(&flow, &json!({ "base": w.b0, "item": item }), id.into()).await
    };
    let none = |item: &str| unheld_item(item, Some(&ItemStanding::Unknown));
    for (what, sees) in [("unseen", Some(Named::default())), ("unread", None)] {
        let eyes = Eyes::seeing(&w.bare, sees);
        for item in [&held, &other, &never] {
            assert_eq!(publish(&eyes, item, "gho_no").await.unwrap_err(), none(item), "{what}: {item}");
            assert_eq!(eyes.asked(), [asked_for(&[], &[item])], "{what}: {item}, asked once");
        }
        assert_eq!(publish(&eyes, "not an id", "gho_no").await.unwrap_err(), none("not an id"), "{what}");
        assert!(eyes.asked().is_empty(), "{what}: no id, nothing to ask of");
    }
    assert!(handoff_rows(&w.store, &w.project).is_empty(), "nothing kept");
    assert_eq!(std::fs::read_dir(&w.node).unwrap().count(), 0, "no bundle asked for");

    let eyes = Eyes::seeing(&w.bare, Some(asked_for(&[], &[&held, &other])));
    let why = publish(&eyes, &other, "gho_no").await.unwrap_err();
    assert_eq!(why, unheld_item(&other, None), "seen, and held by neither");
    let published = publish(&eyes, &held, "gho_1").await.unwrap();
    assert_eq!(published["item"], json!(held), "seen, and its starter's: {published}");
    assert_eq!(w.store.get(w.project.as_str(), "gho_1", 2).unwrap().unwrap().item, Some(held.clone()));
}

/// A publish that names no item: its thread's own claims, its starter's, and
/// what the thread sees; the item it is kept for, whether the answer names
/// it, and each read of what the thread sees.
type LeftOut<'a> = (&'a str, &'a [&'a String], &'a [&'a String], Option<&'a Named>, Option<&'a String>, bool, &'a [&'a Named]);

/// A publish that names no item, when its thread and its starter hold
/// several between them, is for the one the thread itself claims, asked of
/// alone and only when seen: not seen, or its sight not read, for none,
/// never its starter's instead, though that one is seen. Claiming several
/// itself, for none. Claiming none, for the one its starter holds, as ever:
/// kept for it, and named only when seen.
#[tokio::test]
async fn a_publish_left_out_is_for_the_callers_own_one_claim_it_sees_before_its_starters() {
    let (own, also, starters, another) = (item_id(1).to_string(), item_id(2).to_string(), item_id(3).to_string(), item_id(4).to_string());
    let (none, only_own, only_starters, both) = (asked_for(&[], &[]), asked_for(&[], &[&own]), asked_for(&[], &[&starters]), asked_for(&[], &[&own, &starters]));
    let all = asked_for(&[], &[&own, &also, &starters, &another]);
    let cases: [LeftOut; 12] = [
        ("its own seen, its starter's not", &[&own], &[&starters], Some(&only_own), Some(&own), true, &[&only_own, &only_own]),
        ("its own seen, two of its starter's not", &[&own], &[&starters, &another], Some(&only_own), Some(&own), true, &[&only_own, &only_own]),
        ("both seen", &[&own], &[&starters], Some(&both), Some(&own), true, &[&only_own, &only_own]),
        ("its own not seen, its starter's seen", &[&own], &[&starters], Some(&only_starters), None, false, &[&only_own]),
        ("neither seen", &[&own], &[&starters], Some(&none), None, false, &[&only_own]),
        ("sight not read", &[&own], &[&starters], None, None, false, &[&only_own]),
        ("two of its own", &[&own, &also], &[], Some(&all), None, false, &[]),
        ("two of its own and its starter's", &[&own, &also], &[&starters], Some(&all), None, false, &[]),
        ("its starter's alone, seen", &[], &[&starters], Some(&only_starters), Some(&starters), true, &[&only_starters]),
        ("its starter's alone, not seen", &[], &[&starters], Some(&none), Some(&starters), false, &[&only_starters]),
        ("two of its starter's", &[], &[&starters, &another], Some(&all), None, false, &[]),
        ("its own alone, not seen", &[&own], &[], Some(&none), Some(&own), false, &[&only_own]),
    ];
    for (what, owns, its_starters, sees, kept, named, asked) in cases {
        let w = StackWorld::new();
        commit(&w.a, "1.txt", "x\n", "C1");
        let node = w.engine(&w.a);
        let eyes = Eyes::seeing(&w.bare, sees.cloned());
        let own_claimed_items: Vec<String> = owns.iter().copied().cloned().collect();
        let claimed_items = own_claimed_items.iter().chain(its_starters.iter().copied()).cloned().collect();
        let flow = Flow { parent: Some(thread_n(71)), claimed_items, own_claimed_items, ..project_flow(&w.store, &w.project, &eyes, &node, &thread_n(70), false, 1) };
        let published = publish_with(&flow, &json!({ "base": w.b0 }), "gho_1".into()).await.unwrap();
        assert_eq!(w.store.get(w.project.as_str(), "gho_1", 2).unwrap().unwrap().item.as_ref(), kept, "{what}: kept for");
        assert_eq!(published["item"], json!(kept.filter(|_| named)), "{what}: {published}");
        assert!(named || !published.to_string().contains("itm_"), "{what}: {published}");
        assert_eq!(eyes.asked().iter().collect::<Vec<_>>(), asked, "{what}: asked of");
    }
}

/// A push, a replace or a deletion of a branch another thread of its line
/// pushed asks nothing of the record on who that was, one branch or a
/// batch, and goes through though it could not be read. So does one that
/// must be built on another's last push and is, and a follow-up's replace
/// leased at it.
#[tokio::test]
async fn a_push_or_deletion_that_passes_never_waits_on_its_pushers_sight() {
    let tmp = Tmp::new();
    let (bare, _dev, a, _b0) = lease_world(&tmp);
    commit(&a, "x.txt", "x\n", "C1");
    let (starter, child, follow) = (thread_n(81), thread_n(82), thread_n(83));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: [&starter, &child, &follow].into_iter().map(|t| (t.clone(), a.clone())).collect(), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let blind = Eyes::new(&bare, None);
    let item = item_id(1).to_string();
    let by_starter = |now| Flow { claimed_items: vec![item.clone()], ..project_flow(&store, &project, &blind, &node, &starter, false, now) };
    let by_child = |now| Flow { parent: Some(starter.clone()), ..project_flow(&store, &project, &blind, &node, &child, false, now) };
    let push = |id: &str, branch: &str| json!({ "handoff": id, "remote_branch": branch });
    // Published for no item: an answer would ask of one. The ledger has
    // each push for the item its pusher holds all the same.
    let unlinked = json!({ "item": null });
    publish_with(&by_starter(1), &unlinked, "gho_1".into()).await.unwrap();
    for branch in ["wip/a", "wip/b", "wip/c", "feat/d", "wip/e", "wip/f", "wip/g"] {
        push_with(&by_starter(2), &push("gho_1", branch), format!("ghp_{}", branch.replace('/', "_"))).await.unwrap();
    }
    let c1 = sh(&a, &["rev-parse", "HEAD"]);
    let c2 = commit(&a, "y.txt", "y\n", "C2");
    publish_with(&by_child(3), &json!({}), "gho_2".into()).await.unwrap();
    assert!(blind.asked().is_empty(), "its own pushes ask nothing");

    push_with(&by_child(4), &push("gho_2", "wip/a"), "ghp_a2".into()).await.unwrap();
    let replaced = push_with(&by_child(4), &json!({ "handoff": "gho_2", "remote_branch": "wip/b", "force_with_lease": c1 }), "ghp_b2".into()).await.unwrap();
    assert_eq!((replaced["forced"].as_bool(), on_origin(&bare, "wip/a"), on_origin(&bare, "wip/b")), (Some(true), Some(c2.clone()), Some(c2.clone())));
    let gone = delete_with(&by_child(5), &json!({ "remote_branch": "wip/c" }), "ghd_c".into()).await.unwrap();
    assert_eq!(gone["deleted"], json!(true));
    // The lease named, and so read against the last push of each.
    let gone = delete_with(&by_child(5), &json!({ "remote_branches": ["feat/d", "wip/e"], "expected_shas": { "wip/e": c1 } }), "ghd_b".into()).await.unwrap();
    assert_eq!(gone["deleted"].as_array().map(Vec::len), Some(2), "{gone}");
    assert!(blind.asked().is_empty(), "nothing was asked of who pushed them");

    let by_follow = |now| Flow { claimed_items: vec![item_id(2).to_string()], lineage: Lineage { closed_kin: vec![item.clone()], ..Lineage::default() }, ..project_flow(&store, &project, &blind, &node, &follow, false, now) };
    publish_with(&by_follow(6), &unlinked, "gho_3".into()).await.unwrap();
    push_with(&by_follow(7), &push("gho_3", "wip/f"), "ghp_f2".into()).await.unwrap();
    assert_eq!(on_origin(&bare, "wip/f"), Some(c2.clone()));
    let replaced = push_with(&by_follow(8), &json!({ "handoff": "gho_3", "remote_branch": "wip/g", "force_with_lease": c1 }), "ghp_g2".into()).await.unwrap();
    assert_eq!((replaced["forced"].as_bool(), on_origin(&bare, "wip/g")), (Some(true), Some(c2)));
    assert!(blind.asked().is_empty(), "nor of one it is built on, nor of one replaced at its last push");
}

/// The refusals of a push that moves another thread's branch on only built
/// on it ([`Continuation::IfBuiltOn`]), and of a replace or a deletion not
/// leased at it, name that thread only when the caller sees it: not when
/// it does not, nor when that cannot be read. So for a batch, refused at
/// one branch of several, which asks of that one's pusher and item alone.
#[tokio::test]
async fn a_follow_ups_and_a_batchs_refusals_name_the_pusher_only_when_seen() {
    let tmp = Tmp::new();
    let (bare, _dev, a, b0) = lease_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let b = tmp.0.join("work").join("b");
    sh(&tmp.0, &["clone", "-q", "--depth=1", &file_url(&bare), b.to_str().unwrap()]);
    sh(&b, &["checkout", "-q", "-b", "feat/x"]);
    commit(&b, "z.txt", "z\n", "D1");
    let (step1, follow, stranger) = (thread_n(84), thread_n(85), thread_n(86));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(step1.clone(), a.clone()), (follow.clone(), b.clone()), (stranger.clone(), a.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let eyes = [Eyes::new(&bare, Some(&[&step1])), Eyes::new(&bare, Some(&[])), Eyes::new(&bare, None)];
    let item = item_id(1).to_string();
    let by_step1 = |now| Flow { claimed_items: vec![item.clone()], ..project_flow(&store, &project, &eyes[0], &node, &step1, false, now) };
    publish_with(&by_step1(1), &json!({}), "gho_1".into()).await.unwrap();
    publish_with(&project_flow(&store, &project, &eyes[0], &node, &follow, false, 1), &json!({}), "gho_2".into()).await.unwrap();
    push_with(&by_step1(2), &json!({ "handoff": "gho_1", "remote_branch": "wip/x" }), "ghp_1".into()).await.unwrap();
    push_with(&project_flow(&store, &project, &eyes[0], &node, &follow, false, 2), &json!({ "handoff": "gho_2", "remote_branch": "wip/own" }), "ghp_2".into()).await.unwrap();
    push_with(&project_flow(&store, &project, &eyes[0], &node, &stranger, false, 2), &json!({ "handoff": "gho_1", "remote_branch": "wip/other" }), "ghp_3".into()).await.unwrap();
    let for_item = asked_for(&[], &[&item]);
    assert_eq!(eyes[0].asked(), [for_item.clone(), for_item, asked_for(&[&step1], &[&item])], "Step 1's own answers, and the stranger's on its handoff");

    let kin = Lineage { closed_kin: vec![item.clone()], ..Lineage::default() };
    for (what, delete, args, says) in [
        ("push", false, json!({ "handoff": "gho_2", "remote_branch": "wip/x" }), format!("(not built on {})", &c1[..12])),
        ("replace", false, json!({ "handoff": "gho_2", "remote_branch": "wip/x", "force_with_lease": b0 }), "only leased at its last push".to_owned()),
        ("delete", true, json!({ "remote_branch": "wip/x" }), "only leased at its last push".to_owned()),
        ("batch", true, json!({ "remote_branches": ["wip/own", "wip/x", "wip/other"] }), "only leased at its last push".to_owned()),
    ] {
        let mut said = Vec::new();
        for eyes in &eyes {
            let flow = Flow { claimed_items: vec![item_id(2).to_string()], lineage: kin.clone(), ..project_flow(&store, &project, eyes, &node, &follow, false, 3) };
            let done = if delete { delete_with(&flow, &args, "ghd_n".into()).await } else { push_with(&flow, &args, "ghp_n".into()).await };
            said.push(done.unwrap_err());
            assert_eq!(eyes.asked(), [asked_for(&[&step1], &[&item])], "{what}: once, of the pusher and the item it is refused for");
        }
        assert!(said[0].contains(&format!("was pushed by thread {step1}, another line of work")) && said[0].contains(&says), "{what}: {}", said[0]);
        assert_eq!(said[1], said[0].replace(&format!("thread {step1}"), "another thread"), "{what}, unseen");
        assert_eq!(said[2], said[1], "{what}, its sight unread");
    }
    assert!(["wip/x", "wip/own", "wip/other"].into_iter().all(|branch| on_origin(&bare, branch).is_some()), "nothing was deleted");
}

/// The refusal of a branch an open pull request ties to the caller while the
/// item its last push was for is still owed names that item, as its pusher,
/// only when the caller sees it: not when it does not, nor when that cannot
/// be read, both looked up in one read. A push, a replace, a deletion and a
/// batch's.
#[tokio::test]
async fn an_item_still_owed_is_named_in_a_refusal_only_to_a_caller_that_sees_it() {
    let tmp = Tmp::new();
    let (bare, _dev, a, _b0) = lease_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let (step1, step4) = (thread_n(81), thread_n(84));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: [&step1, &step4].into_iter().map(|t| (t.clone(), a.clone())).collect(), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let origin = LocalOrigin(bare.clone());
    let (i1, i4) = (item_id(1).to_string(), item_id(4).to_string());
    let by_step1 = |now| Flow { claimed_items: vec![i1.clone()], ..project_flow(&store, &project, &origin, &node, &step1, false, now) };
    publish_with(&by_step1(1), &json!({}), "gho_1".into()).await.unwrap();
    push_with(&by_step1(2), &json!({ "handoff": "gho_1", "remote_branch": "feat/x" }), "ghp_1".into()).await.unwrap();

    let lineage = Lineage { pr_ties: vec![tie(None, Some("feat/x"), &[])], owed_other_items: vec![i1.clone()], ..Lineage::default() };
    let (thread_said, item_said) = (format!("feat/x was pushed by thread {step1}, another line of work: "), format!("but `{i1}`, which its last push was for, is still owed: parked, held by another thread, or not waiting on your item. Close `{i1}`, have the Hive"));
    let (thread_unsaid, item_unsaid) = ("feat/x was pushed by another thread, another line of work: ", "but the item its last push was for is still owed: parked, held by another thread, or not waiting on your item. Wait for it to close, have the Hive");
    for (what, delete, args) in [
        ("push", false, json!({ "handoff": "gho_1", "remote_branch": "feat/x" })),
        ("replace", false, json!({ "handoff": "gho_1", "remote_branch": "feat/x", "force_with_lease": c1 })),
        ("delete", true, json!({ "remote_branch": "feat/x" })),
        ("batch", true, json!({ "remote_branches": ["feat/x"] })),
    ] {
        for (sees, thread_seen, item_seen) in [
            (Some(asked_for(&[&step1], &[&i1])), true, true),
            (Some(asked_of(&[&step1])), true, false),
            (Some(asked_for(&[], &[&i1])), false, true),
            (Some(Named::default()), false, false),
            (None, false, false),
        ] {
            let eyes = Eyes::seeing(&bare, sees);
            let flow = Flow { claimed_items: vec![i4.clone()], lineage: lineage.clone(), ..project_flow(&store, &project, &eyes, &node, &step4, false, 3) };
            let done = if delete { delete_with(&flow, &args, "ghd_n".into()).await } else { push_with(&flow, &args, "ghp_n".into()).await };
            let why = done.unwrap_err();
            assert!(why.starts_with(if thread_seen { &thread_said } else { thread_unsaid }), "{what}: {why}");
            assert!(why.contains(if item_seen { &item_said } else { item_unsaid }), "{what}: {why}");
            assert_eq!((why.contains("thr_"), why.contains("itm_")), (thread_seen, item_seen), "{what}: {why}");
            assert_eq!(eyes.asked(), [asked_for(&[&step1], &[&i1])], "{what}: both in one read");
        }
    }
    assert_eq!(on_origin(&bare, "feat/x"), Some(c1));
}

/// [`Eyes`], with what happens as origin's key is asked for, and as a sight
/// is.
struct Meanwhile<'e> {
    eyes: &'e Eyes,
    on_remote: Box<dyn Fn() + Send + Sync + 'e>,
    on_sight: Box<dyn Fn() + Send + Sync + 'e>,
}

impl Remotes for Meanwhile<'_> {
    fn remote<'a>(&'a self, origin_url: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<Origin, String>> + Send + 'a>> {
        (self.on_remote)();
        self.eyes.remote(origin_url)
    }

    fn repo_of<'a>(&'a self, repo: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        self.eyes.repo_of(repo)
    }

    fn allows_local_origin(&self) -> bool {
        true
    }

    fn named_seen<'a>(&'a self, asked: Named) -> Pin<Box<dyn Future<Output = Result<Named, String>> + Send + 'a>> {
        (self.on_sight)();
        self.eyes.named_seen(asked)
    }
}

/// A branch another line pushes after a push of it is first checked, before
/// the cache is held: refused by the check made again then, its pusher and
/// the item it was for named only when seen, looked up once. And a push that
/// is not built on the last one is refused in the cache, which is let go of
/// before who made it is looked up.
#[tokio::test]
async fn a_refusal_first_met_while_the_cache_is_held_names_the_pusher_and_its_item_only_when_seen() {
    let tmp = Tmp::new();
    let (bare, _dev, a, _b0) = lease_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let b = tmp.0.join("work").join("b");
    sh(&tmp.0, &["clone", "-q", "--depth=1", &file_url(&bare), b.to_str().unwrap()]);
    sh(&b, &["checkout", "-q", "-b", "feat/x"]);
    commit(&b, "z.txt", "z\n", "D1");
    let (step1, step4) = (thread_n(81), thread_n(84));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(step1.clone(), a.clone()), (step4.clone(), b.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let origin = LocalOrigin(bare.clone());
    let (i1, i4) = (item_id(1).to_string(), item_id(4).to_string());
    publish_with(&project_flow(&store, &project, &origin, &node, &step4, false, 1), &json!({}), "gho_4".into()).await.unwrap();
    let repo = store.get(project.as_str(), "gho_4", 2).unwrap().unwrap().repo;
    let lock = cache_lock(&store.cache_path(project.as_str(), &file_url(&bare)));
    let cases = [
        ("both", Some(asked_for(&[&step1], &[&i1])), true, true),
        ("the thread", Some(asked_of(&[&step1])), true, false),
        ("the item", Some(asked_for(&[], &[&i1])), false, true),
        ("neither", Some(Named::default()), false, false),
        ("unread", None, false, false),
    ];
    for (n, (what, sees, thread_seen, item_seen)) in cases.into_iter().enumerate() {
        let by = if thread_seen { format!("was pushed by thread {step1}, another line of work") } else { "was pushed by another thread, another line of work".to_owned() };
        let eyes = Eyes::seeing(&bare, sees);

        // Free as it is first checked: Step 1's push lands as origin's key
        // is asked for.
        let branch = format!("feat/late-{n}");
        let land = || {
            let push = PushRecord { id: format!("ghp_late_{n}"), project: project.to_string(), thread: step1.to_string(), repo: repo.clone(), remote_ref: format!("refs/heads/{branch}"), new: c1.clone(), ..push_for(1) };
            store.record_push(&push).unwrap();
        };
        let remotes = Meanwhile { eyes: &eyes, on_remote: Box::new(land), on_sight: Box::new(|| {}) };
        let owed = Lineage { pr_ties: vec![tie(None, Some(&branch), &[])], owed_other_items: vec![i1.clone()], ..Lineage::default() };
        let flow = Flow { claimed_items: vec![i4.clone()], lineage: owed, ..project_flow(&store, &project, &remotes, &node, &step4, false, 3) };
        let why = push_with(&flow, &json!({ "handoff": "gho_4", "remote_branch": branch }), "ghp_n".into()).await.unwrap_err();
        assert!(why.contains(&by) && why.contains("is still owed"), "{what}: {why}");
        assert_eq!((why.contains("thr_"), why.contains(&i1), why.contains("itm_")), (thread_seen, item_seen, item_seen), "{what}: {why}");
        assert_eq!(eyes.asked(), [asked_for(&[&step1], &[&i1])], "{what}: once");
        assert_eq!(on_origin(&bare, &branch), None, "{what}: nothing pushed");

        // Built on nothing of Step 1's: judged in the cache.
        let branch = format!("wip/apart-{n}");
        store.record_push(&PushRecord { id: format!("ghp_apart_{n}"), project: project.to_string(), thread: step1.to_string(), repo: repo.clone(), remote_ref: format!("refs/heads/{branch}"), new: c1.clone(), ..push_for(1) }).unwrap();
        let remotes = Meanwhile { eyes: &eyes, on_remote: Box::new(|| {}), on_sight: Box::new(|| assert!(lock.try_lock().is_ok(), "the cache is still held as who pushed is looked up")) };
        let follows = Lineage { closed_kin: vec![i1.clone()], ..Lineage::default() };
        let flow = Flow { claimed_items: vec![i4.clone()], lineage: follows, ..project_flow(&store, &project, &remotes, &node, &step4, false, 4) };
        let why = push_with(&flow, &json!({ "handoff": "gho_4", "remote_branch": branch }), "ghp_n".into()).await.unwrap_err();
        assert_eq!(why, format!("{branch} {by}: {WAY_ON} (not built on {})", &c1[..12]), "{what}");
        assert_eq!(eyes.asked(), [asked_for(&[&step1], &[&i1])], "{what}: once");
        assert_eq!(on_origin(&bare, &branch), None, "{what}: nothing pushed");
    }
}

/// A stacked handoff not built on its branch's last push is refused as it is
/// checked beside the cache ([`take_stacked`]), which is given none of the
/// stack, and let go of before who made that push is looked up: named, as is
/// all else the refusal says, as for a handoff that stands alone.
#[tokio::test]
async fn a_stacked_handoff_not_built_on_the_last_push_names_its_pusher_only_when_seen() {
    let w = StackWorld::new();
    let c1 = commit(&w.a, "one.txt", "1\n", "C1");
    w.publish("gho_1", &w.b0).await;
    let c2 = commit(&w.a, "two.txt", "2\n", "C2");
    w.publish("gho_2", &c1).await;
    // Step 1's own, beside the stack: on origin, and its branch's last push.
    sh(&w.a, &["checkout", "-q", "-b", "apart", &w.b0]);
    let d1 = commit(&w.a, "apart.txt", "d\n", "D1");
    sh(&w.a, &["push", "-q", "origin", "apart:refs/heads/wip/apart"]);
    let (step1, i1) = (thread_n(81), item_id(1).to_string());
    let repo = w.store.get(w.project.as_str(), "gho_2", 2).unwrap().unwrap().repo;
    w.store.record_push(&PushRecord { id: "ghp_apart".into(), project: w.project.to_string(), thread: step1.to_string(), repo, remote_ref: "refs/heads/wip/apart".into(), new: d1.clone(), ..push_for(1) }).unwrap();

    let (node, lock) = (w.engine(&w.a), cache_lock(&w.cache()));
    for (what, sees, by) in [
        ("seen", Some(asked_for(&[&step1], &[&i1])), format!("thread {step1}")),
        ("unseen", Some(Named::default()), "another thread".to_owned()),
        ("unread", None, "another thread".to_owned()),
    ] {
        let eyes = Eyes::seeing(&w.bare, sees);
        let remotes = Meanwhile { eyes: &eyes, on_remote: Box::new(|| {}), on_sight: Box::new(|| assert!(lock.try_lock().is_ok(), "the cache is still held as who pushed is looked up")) };
        let follows = Lineage { closed_kin: vec![i1.clone()], ..Lineage::default() };
        let flow = Flow { claimed_items: vec![item_id(4).to_string()], lineage: follows, ..project_flow(&w.store, &w.project, &remotes, &node, &thread_n(70), false, 3) };
        let why = push_with(&flow, &json!({ "handoff": "gho_2", "remote_branch": "wip/apart" }), "ghp_n".into()).await.unwrap_err();
        assert_eq!(why, format!("wip/apart was pushed by {by}, another line of work: {WAY_ON} (not built on {})", &d1[..12]), "{what}");
        assert_eq!(eyes.asked(), [asked_for(&[&step1], &[&i1])], "{what}: once");
        assert_eq!(on_origin(&w.bare, "wip/apart").as_ref(), Some(&d1), "{what}: nothing pushed");
        w.cache_is_clean(&[&c1, &c2]);
    }
}

/// The thread that pushed a branch last is named in a refusal only to a
/// caller that sees it ([`PushRecord::pusher_seen`]), in every one that
/// would name it: a push, a replace, a deletion and a batch's, of a
/// worker's branch, a `wip/<slug>` and the Hive's. All else they say
/// stays.
#[tokio::test]
async fn who_pushed_a_branch_last_is_named_only_to_a_caller_that_sees_it() {
    let tmp = Tmp::new();
    let (bare, _dev, a, _b0, e1) = origin_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let (hive, worker, other) = (thread_n(96), thread_n(98), thread_n(99));
    let repos: HashMap<ThreadId, PathBuf> = [&hive, &worker, &other].into_iter().map(|t| (t.clone(), a.clone())).collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let (origin, unsighted, unread) = (LocalOrigin(bare.clone()), Eyes::new(&bare, Some(&[])), Eyes::new(&bare, None));
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let flow = |thread: &ThreadId, hive: bool, now: i64| flow_of(&store, &project, &origin, &node, thread, hive, now);
    let published = publish_with(&flow(&other, false, 1), &json!({}), "gho_1".into()).await.unwrap();
    let repo = published["repo"].as_str().unwrap();
    let push = |branch: &str| json!({ "handoff": "gho_1", "remote_branch": branch });
    let replace = |branch: &str, lease: &str| json!({ "handoff": "gho_1", "remote_branch": branch, "force_with_lease": lease });
    push_with(&flow(&other, false, 2), &push("feat/s"), "ghp_s".into()).await.unwrap();
    push_with(&flow(&other, false, 2), &push("wip/s"), "ghp_w".into()).await.unwrap();
    push_with(&flow(&hive, true, 2), &replace("fix/ext", &e1), "ghp_h".into()).await.unwrap();

    for (branch, pusher) in [("feat/s", &other), ("wip/s", &other), ("fix/ext", &hive)] {
        for capped in [None, Some(ROUTINE_CAP)] {
            for (what, delete, args) in [
                ("push", false, push(branch)),
                ("force_with_lease", false, replace(branch, &c1)),
                ("delete", true, json!({ "remote_branch": branch })),
                ("batch", true, json!({ "remote_branches": [branch] })),
            ] {
                let mut said = Vec::new();
                for remotes in [&origin as &dyn Remotes, &unsighted, &unread] {
                    let flow = Flow { capped, remotes, ..flow(&worker, false, 3) };
                    let why = if delete { delete_with(&flow, &args, "ghd_n".into()).await } else { push_with(&flow, &args, "ghp_n".into()).await };
                    said.push(why.unwrap_err());
                }
                assert!(said[0].contains(&format!("pushed by thread {pusher}")), "{what} {branch}: {}", said[0]);
                assert!(!said[1].contains("thr_"), "{what} {branch}: {}", said[1]);
                assert_eq!(said[1], said[0].replace(&format!("thread {pusher}"), "another thread"), "{what} {branch}");
                assert_eq!(said[2], said[1], "{what} {branch}: a sight that cannot be read names none");
            }
        }
        // Its own push is its own to see, whoever says so.
        let own = Flow { remotes: &unsighted, ..flow(pusher, false, 4) };
        let live = live_push(&own, repo, &push_target(PushPolicy::WipOnly, branch).unwrap()).await.unwrap().expect("pushed");
        assert!(live.pusher_seen, "{branch}");
    }

    // A push for no item whose thread is still at work, tied to by a pull
    // request: the same.
    let at_work = |seen: bool| {
        let prior = PushRecord { item: None, pusher_seen: seen, ..push_for(1) };
        let head = PrTie { host: None, repo: None, branch: Some("feat/x".into()), items: Vec::new() };
        let lineage = Lineage { pr_ties: vec![head], active_other_threads: vec![prior.thread.clone()], ..Lineage::default() };
        (not_its_line(&lineage, &prior.repo, "feat/x", &prior), prior.thread)
    };
    let ((seen, pusher), (unseen, _)) = (at_work(true), at_work(false));
    assert!(seen.contains(&format!("thread {pusher} (or the thread that started it) still holds live work")), "{seen}");
    assert!(unseen.contains("but another thread (or the thread that started it) still holds live work") && !unseen.contains("thr_"), "{unseen}");
}

/// A publish's `item`: left out, the one held is inherited; `null` or an
/// empty string links none; an id is that item; any other JSON type is
/// refused saying the two ways it may be given.
#[test]
fn a_publishs_item_is_inherited_left_out_none_when_null_and_otherwise_refused_unless_an_id() {
    assert_eq!(parse_publish_item(&json!({})), Ok(RequestedItem::Inherited));
    assert_eq!(parse_publish_item(&json!({ "note": "x" })), Ok(RequestedItem::Inherited));
    for unlinked in [json!(null), json!(""), json!("   "), json!("\t\n")] {
        assert_eq!(parse_publish_item(&json!({ "item": unlinked })), Ok(RequestedItem::Unlinked), "{unlinked}");
    }
    assert_eq!(parse_publish_item(&json!({ "item": "itm_1" })), Ok(RequestedItem::Named("itm_1")));
    assert_eq!(parse_publish_item(&json!({ "item": "  itm_1 " })), Ok(RequestedItem::Named("itm_1")), "trimmed");
    for other in [json!(false), json!(true), json!(0), json!(1.5), json!([]), json!(["itm_1"]), json!({}), json!({ "id": "itm_1" })] {
        let why = parse_publish_item(&json!({ "item": other })).unwrap_err();
        assert_eq!(why, ITEM_NOT_AN_ID, "{other}");
        assert!(why.contains("item id string or `null`") && why.contains("`item: null`"), "{why}");
    }
}

/// The schema says `item` may be null, and what leaving it out does.
#[test]
fn the_publish_schema_says_item_may_be_null_and_what_its_default_is() {
    let spec = specs().into_iter().find(|spec| spec.name == PUBLISH).unwrap();
    let item = &spec.input["properties"]["item"];
    assert_eq!(item["type"], json!(["string", "null"]), "{item}");
    let said = item["description"].as_str().unwrap();
    assert!(said.contains("Default: the single item this thread (or its parent) holds; of several, this thread's own one.") && said.contains("Pass null to publish without linking an item"), "{said}");
    assert!(said.chars().count() <= 160, "{said}");
}

#[test]
fn the_member_and_the_hive_push_any_branch_and_every_other_project_thread_that_writes_wip_alone() {
    let mut w = world();
    assert_eq!(push_policy(&w.store, &w.me).unwrap(), PushPolicy::AnyBranch, "the member");
    assert_eq!(w.policy(&w.hive.clone()), PushPolicy::AnyBranch, "the project's Hive");
    assert_eq!(w.policy(&w.workhorse.clone()), PushPolicy::WipOnly, "a workhorse: wip/<slug> and other unprotected branches");
    assert_eq!(w.policy(&w.home.clone()), PushPolicy::Denied, "a thread outside every project never");
    assert_eq!(w.policy(&w.routine_run.clone()), PushPolicy::Denied, "a routine's run never");
    assert_eq!(w.policy(&ThreadId::parse("thr_01JD0000000000000000000009").unwrap()), PushPolicy::Denied, "a thread not in the record never");
    assert_eq!(push_policy(&w.store, &Actor::Hub).unwrap(), PushPolicy::Denied);
    assert_eq!(push_policy(&w.store, &Actor::Outside { name: "x".into() }).unwrap(), PushPolicy::Denied);
    // A contact's conversation in the project: its row carries a contact's tag.
    let mut contact = w.store.find::<pill_proto::Thread>(w.workhorse.as_str()).unwrap().unwrap();
    contact.assistant = Some(pill_proto::AssistantSession {
        session_context: pill_proto::SessionContext::MessageAssistant,
        contact_id: pill_proto::IdGen::new().id(9),
        contact_name: "Maya".into(),
        contact_tier: pill_proto::Tier::Trusted,
        line: "imessage".into(),
        agent: false,
        stored: false,
        reads: false,
    });
    assert_eq!(policy_of(&w.store, &contact).unwrap(), PushPolicy::Denied, "a contact's conversation never");
    let mut begun = w.store.find::<pill_proto::Thread>(w.workhorse.as_str()).unwrap().unwrap();
    begun.from_routine_turn = Some(pill_proto::IdGen::new().id(8));
    assert_eq!(policy_of(&w.store, &begun).unwrap(), PushPolicy::WipOnly, "what a live routine's turn began: as a worker, wip/<slug> and other unprotected branches");
    // A role that only reads: its workhorse pushes nothing; a reading Hive neither.
    let (workhorse_role, hive_role) = (w.workhorse_role.clone(), w.hive_role.clone());
    w.reads_only(&workhorse_role, true);
    assert_eq!(w.policy(&w.workhorse.clone()), PushPolicy::Denied, "a workhorse that only reads");
    w.reads_only(&hive_role, true);
    assert_eq!(w.policy(&w.hive.clone()), PushPolicy::Denied, "a Hive that only reads");
    w.reads_only(&hive_role, false);
    assert_eq!(w.policy(&w.hive.clone()), PushPolicy::AnyBranch);
}

#[test]
fn a_routine_never_pushes_main_and_its_own_threads_test_runs_and_holds_push_nothing() {
    let mut w = world();
    let (workhorse_role, hive_role) = (w.workhorse_role.clone(), w.hive_role.clone());
    let (live, under_test) = (w.routine(false), w.routine(true));
    let (hive, workhorse) = (w.row(&w.hive.clone()), w.row(&w.workhorse.clone()));
    assert_eq!(w.denial(&hive), (PushPolicy::AnyBranch, None));
    assert_eq!(w.denial(&workhorse), (PushPolicy::WipOnly, None));
    // A live routine's turn, begun in or taken by a thread: wip/<slug>
    // alone, the Hive too; never any branch.
    for (name, of) in [("a workhorse", &workhorse), ("the Hive", &hive)] {
        let mut begun = of.clone();
        begun.from_routine_turn = Some(live.clone());
        assert_eq!(w.denial(&begun), (PushPolicy::WipOnly, None), "{name} a live routine's turn began");
        let mut turned = of.clone();
        turned.turn_routine = Some(live.clone());
        assert_eq!(w.denial(&turned), (PushPolicy::WipOnly, None), "{name} a live routine's run turns");
        // A routine under test: nothing, by either way.
        let mut begun = of.clone();
        begun.from_routine_turn = Some(under_test.clone());
        assert_eq!(w.denial(&begun), (PushPolicy::Denied, Some("routine test mode")), "{name} a routine under test began");
        let mut turned = of.clone();
        turned.from_routine_turn = Some(live.clone());
        turned.turn_routine = Some(under_test.clone());
        assert_eq!(w.denial(&turned), (PushPolicy::Denied, Some("routine test mode")), "{name} a routine under test turns");
        // On a routine's own turn, or held by a routine: nothing.
        let mut on_turn = of.clone();
        on_turn.turn_by = Some(Actor::Routine { routine: live.clone() });
        assert_eq!(w.denial(&on_turn), (PushPolicy::Denied, Some("routine run")), "{name} on a routine's own turn");
        let mut held = of.clone();
        held.routine_hold = Some(live.clone());
        assert_eq!(w.denial(&held), (PushPolicy::Denied, Some("workspace routine hold")), "{name} a routine holds");
        // A turn a member's message took is the member's, whatever ran before.
        let mut members = of.clone();
        members.turn_by = Some(w.me.clone());
        assert_eq!(w.denial(&members).0, w.denial(of).0, "{name} on a member's turn");
    }
    // A routine's own thread, and every thread under it however far down,
    // up its origin or its parent: nothing, even with its routine mark gone.
    let run = w.row(&w.routine_run.clone());
    assert_eq!(w.denial(&run), (PushPolicy::Denied, Some("routine run")));
    let one = w.helper_of(&w.routine_run.clone(), &workhorse_role);
    let two = w.helper_of(&one, &workhorse_role);
    for (hops, thread) in [(1, &one), (2, &two)] {
        let mut row = w.row(thread);
        assert_eq!(w.denial(&row), (PushPolicy::Denied, Some("helper of a routine run")), "{hops} hops down");
        row.from_routine_turn = None;
        row.turn_routine = None;
        assert_eq!(w.denial(&row), (PushPolicy::Denied, Some("helper of a routine run")), "{hops} hops down, unmarked");
        // Its parent alone names the routine's line: still nothing.
        let mut by_parent = row.clone();
        by_parent.origin = pill_proto::ThreadOrigin::Member { member: pill_proto::IdGen::new().id(3) };
        by_parent.parent = Some(pill_proto::ThreadParent { thread: if hops == 1 { w.routine_run.clone() } else { one.clone() }, parent_as: pill_proto::ParentAs::Helper });
        assert_eq!(w.denial(&by_parent), (PushPolicy::Denied, Some("helper of a routine run")), "{hops} hops down, by its parent");
    }
    // A Hive's helper is no routine's: as a worker, wip/<slug> and other
    // unprotected branches.
    let helper = w.helper_of(&w.hive.clone(), &workhorse_role);
    assert_eq!(w.denial(&w.row(&helper)), (PushPolicy::WipOnly, None));
    // A line that names itself, or a thread gone from the record, ends the walk.
    let mut looped = w.row(&helper);
    looped.origin = pill_proto::ThreadOrigin::Thread { thread: helper.clone() };
    assert_eq!(w.denial(&looped), (PushPolicy::WipOnly, None), "a cycle");
    looped.origin = pill_proto::ThreadOrigin::Thread { thread: ThreadId::parse("thr_01JD0000000000000000000009").unwrap() };
    assert_eq!(w.denial(&looped), (PushPolicy::WipOnly, None), "a missing ancestor");
    // Every other wall says which it is.
    let mut contact = workhorse.clone();
    contact.assistant = Some(pill_proto::AssistantSession {
        session_context: pill_proto::SessionContext::MessageAssistant,
        contact_id: pill_proto::IdGen::new().id(9),
        contact_name: "Maya".into(),
        contact_tier: pill_proto::Tier::Trusted,
        line: "imessage".into(),
        agent: false,
        stored: false,
        reads: false,
    });
    assert_eq!(w.denial(&contact), (PushPolicy::Denied, Some("contact conversation")));
    assert_eq!(w.denial(&w.row(&w.home.clone())), (PushPolicy::Denied, Some("thread is in no project")));
    w.reads_only(&hive_role, true);
    assert_eq!(w.denial(&w.row(&w.hive.clone())), (PushPolicy::Denied, Some("read-only role")));
    let mut tainted = w.row(&w.hive.clone());
    tainted.from_routine_turn = Some(live);
    assert_eq!(w.denial(&tainted), (PushPolicy::Denied, Some("read-only role")), "a reader is refused first, routine or not");
    // Each refusal keeps its first words, and adds why.
    assert_eq!(refused_why(PUSH_REFUSED.into(), Some("routine run"), None), format!("{PUSH_REFUSED}: routine run"));
    assert_eq!(refused_why(WIP_ONLY.into(), Some("routine run"), None), WIP_ONLY, "only a refusal of every branch says why");
    assert_eq!(refused_why(PUSH_REFUSED.into(), None, None), PUSH_REFUSED);
    assert_eq!(refused_why(DELETE_REFUSED.into(), Some("read-only role"), None), format!("{DELETE_REFUSED}: read-only role"));
    assert_eq!(refused_why(DELETE_REFUSED.into(), None, None), DELETE_REFUSED);
}

#[test]
fn a_hive_a_live_routine_began_or_turns_is_capped_and_says_so() {
    let mut w = world();
    let live = w.routine(false);
    let (hive, workhorse) = (w.row(&w.hive.clone()), w.row(&w.workhorse.clone()));
    assert_eq!(w.verdict(&hive), Verdict { policy: PushPolicy::AnyBranch, denied: None, capped: None });
    assert_eq!(w.verdict(&workhorse), Verdict { policy: PushPolicy::WipOnly, denied: None, capped: None });
    for (way, mark) in [("began", true), ("turns", false)] {
        let tainted = |of: &pill_proto::Thread| {
            let mut row = of.clone();
            if mark {
                row.from_routine_turn = Some(live.clone());
            } else {
                row.turn_routine = Some(live.clone());
            }
            row
        };
        // The Hive's seat is capped down, and says it is the routine's doing.
        assert_eq!(w.verdict(&tainted(&hive)), Verdict { policy: PushPolicy::WipOnly, denied: None, capped: Some("routine provenance") }, "a Hive a live routine {way}");
        // A worker was held to wip/<slug> already: nothing capped.
        assert_eq!(w.verdict(&tainted(&workhorse)), Verdict { policy: PushPolicy::WipOnly, denied: None, capped: None }, "a worker a live routine {way}");
    }
    // A refusal of every branch is never capped.
    let mut held = hive.clone();
    held.routine_hold = Some(live);
    assert_eq!(w.verdict(&held), Verdict { policy: PushPolicy::Denied, denied: Some("workspace routine hold"), capped: None });
}

/// A routine's item, worked on by the item's own hidden Hive worker, which
/// asks the member and has the item wait on his answer: the turn his answer
/// starts pushes as the Hive does. The same turn of a worker a routine
/// began, or of a routine's own thread, is capped or denied as before.
#[test]
fn the_members_answer_on_a_routines_item_lets_its_hive_worker_push_and_a_routines_never() {
    use pill_proto::{Command, Output, ReactionScope, ThreadOrigin};
    let mut w = world();
    let command = |name: &str, args: Value| -> Command { serde_json::from_value(json!({ "name": name, "args": args })).unwrap() };
    let created = |output: Output| -> String {
        match output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        }
    };
    let (me, run) = (w.me.clone(), w.routine_run.clone());
    let project = w.row(&run).project.unwrap();
    let outcome = created(w.apply(me.clone(), command("outcome.create", json!({ "project": project, "title": "Launch" }))));
    let item = match w.apply(Actor::Thread { thread: run.clone() }, command("item.file", json!({ "outcome": outcome, "title": "Merge the wave" }))) {
        Output::Filed { item, .. } => item,
        other => panic!("{other:?}"),
    };
    let marked = |w: &World| w.store.find::<pill_proto::Item>(item.as_str()).unwrap().unwrap().from_routine;
    let routine = marked(&w).expect("the premise: a routine's run filed it");
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "project": project, "title": "Hive: Merge the wave", "role": w.hive_role })).unwrap();
    create.origin = Some(ThreadOrigin::Hub { why: "Check-in".into(), hidden: true, scope: Some(ReactionScope::Item { item: item.clone() }) });
    let worker: ThreadId = created(w.apply(Actor::Hub, Command::ThreadCreate(create))).parse().unwrap();
    w.apply(Actor::Thread { thread: worker.clone() }, command("item.claim", json!({ "item": item })));

    let Actor::Member { member } = me.clone() else { panic!("{me:?}") };

    // Each asks, and the member says yes: the turn that starts.
    let answered = |w: &mut World, thread: &ThreadId, waits: bool| -> pill_proto::Thread {
        let options = json!([{ "id": "ship_now", "label": "Ship it now", "consequence": "It goes to main." }, { "id": "wait", "label": "Wait", "consequence": "Nothing is pushed." }]);
        let parts = json!([{ "id": "p1", "kind": "choice", "question": "Ship it now?", "options": options }]);
        let by = Actor::Thread { thread: thread.clone() };
        let ask = match w.apply(by.clone(), command("ask.raise", json!({ "to": member, "title": "Merge the wave?", "context": "The wave is ready, and goes to main once the member says so.", "parts": parts }))) {
            Output::Raised { ask } => ask.id.clone(),
            other => panic!("{other:?}"),
        };
        if waits {
            w.apply(by, command("item.wait", json!({ "item": item, "on": [{ "on": { "kind": "event", "pattern": format!("ask.answered:{ask}") } }] })));
        }
        w.apply(me.clone(), command("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "chosen", "options": ["ship_now"] } })));
        w.apply(Actor::Hub, command("hub.turn_wanted", json!({ "thread": thread })));
        w.row(thread)
    };
    let row = answered(&mut w, &worker, true);
    assert_eq!((&row.turn_routine, row.directed_by.is_some()), (&None, true), "nobody's run, on his word: {row:?}");
    assert_eq!(w.verdict(&row), Verdict { policy: PushPolicy::AnyBranch, denied: None, capped: None });
    assert_eq!(marked(&w), Some(routine.clone()), "the item is the routine's still");

    // The same turn, of a worker a routine's turn began: capped.
    let mut begun = row.clone();
    begun.from_routine_turn = Some(routine);
    assert_eq!(w.verdict(&begun), Verdict { policy: PushPolicy::WipOnly, denied: None, capped: Some(ROUTINE_CAP) });
    // A routine's own thread, told yes the same way: nothing.
    let row = answered(&mut w, &run, false);
    assert_eq!(w.denial(&row), (PushPolicy::Denied, Some("routine run")));
}

#[test]
fn a_capped_hive_is_told_it_is_capped_not_that_main_is_its_own() {
    let cap = Some("routine provenance");
    let main = push_target(PushPolicy::WipOnly, "main").unwrap_err();
    assert!(main.ends_with(WIP_ONLY), "{main}");
    let said = refused_why(main.clone(), None, cap);
    let prefix = main.strip_suffix(WIP_ONLY).unwrap();
    let capped = "this Hive thread is capped to wip/<slug> and other unprotected branches alone, as a worker is (routine provenance)";
    assert_eq!(said, format!("{prefix}{capped}"));
    assert!(said.contains("unprotected branches alone") && said.contains("routine provenance"), "{said}");
    assert!(!said.contains("are the Hive's"), "never self-contradictory: {said}");
    assert_eq!(refused_why(WIP_ONLY.into(), None, cap), capped);
    // A worker's refusal is unchanged.
    assert_eq!(refused_why(main.clone(), None, None), main);
    // A forced push is refused as it was, capped or not.
    let forced = push_target(PushPolicy::WipOnly, "+main").unwrap_err();
    assert_eq!(refused_why(forced.clone(), None, cap), forced);
    assert!(forced.contains("never forced"), "{forced}");
    // A refusal of every branch says why it is refused, not a cap.
    assert_eq!(refused_why(PUSH_REFUSED.into(), Some("routine run"), cap), format!("{PUSH_REFUSED}: routine run"));
}

#[test]
fn a_capped_hive_is_told_it_is_capped_when_it_may_tag_nothing() {
    let cap = Some(ROUTINE_CAP);
    let refused = tag_gate(PushPolicy::WipOnly, &json!({ "action": "push", "tag": "snap-1" })).unwrap_err();
    assert_eq!(refused, TAG_REFUSED);
    assert_eq!(tag_refused_why(refused.clone(), None, cap), format!("{TAG_REFUSED}; this Hive thread is capped as a worker is (routine provenance)"));
    // A worker's refusal is unchanged; a list is never capped.
    assert_eq!(tag_refused_why(refused.clone(), None, None), TAG_REFUSED);
    assert_eq!(tag_refused_why(TAG_LIST_REFUSED.into(), None, cap), TAG_LIST_REFUSED);
    // A refusal of every push says why it is refused, not a cap.
    assert_eq!(tag_refused_why(refused, Some("routine run"), cap), format!("{TAG_REFUSED} (routine run)"));
    assert_eq!(tag_refused_why(TAG_LIST_REFUSED.into(), Some("routine run"), cap), format!("{TAG_LIST_REFUSED} (routine run)"));
    // Anything else, as it was.
    assert_eq!(tag_refused_why("name the tag: `tag`".into(), None, cap), "name the tag: `tag`");
}

/// A Hive's seat a live routine caps ([`ROUTINE_CAP`]) is held as a worker
/// is past the gate too, and each refusal there says it is capped and by
/// what, never that the branch or the tag is the Hive's alone as though it
/// were none; a worker is told, word for word, what it always was.
#[tokio::test]
async fn a_capped_hive_is_told_it_is_capped_in_every_refusal_past_the_gate() {
    let tmp = Tmp::new();
    let (bare, dev, a, b0, e1) = origin_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let (hive, seat, worker, stranger) = (thread_n(96), thread_n(97), thread_n(98), thread_n(99));
    let repos: HashMap<ThreadId, PathBuf> = [&hive, &seat, &worker, &stranger].into_iter().map(|t| (t.clone(), a.clone())).collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let as_of = |thread: &ThreadId, policy: PushPolicy, capped: Option<&'static str>, now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: thread.clone(),
        policy,
        parent: None,
        claimed_items: Vec::new(),
        own_claimed_items: Vec::new(),
        lineage: Lineage::default(),
        capped,
        now,
        node: &node,
        remotes: &origin,
    };
    let h = |now: i64| as_of(&hive, PushPolicy::AnyBranch, None, now);
    let c = |now: i64| as_of(&seat, PushPolicy::WipOnly, Some(ROUTINE_CAP), now);
    let w = |now: i64| as_of(&worker, PushPolicy::WipOnly, None, now);
    let s = |now: i64| as_of(&stranger, PushPolicy::WipOnly, None, now);
    // The capped seat (true) or the plain worker (false).
    let who = |capped: bool, now: i64| if capped { c(now) } else { w(now) };
    let capped = "this Hive thread is capped as a worker is (routine provenance)";
    // Every capped refusal says why, and never as though it were no Hive.
    let says_capped = |what: &str, why: &str| {
        assert!(why.contains("routine provenance") && why.contains("as a worker is"), "{what}: {why}");
        assert!(!why.contains(": only the Hive") && !why.contains("so only the Hive") && !why.contains("are the Hive's"), "{what}: {why}");
        assert!(!why.contains("rtn_"), "no routine is named: {what}: {why}");
    };
    publish_with(&c(1), &json!({}), "gho_1".into()).await.unwrap();
    let push = |branch: &str| json!({ "handoff": "gho_1", "remote_branch": branch });
    let replace = |branch: &str, lease: &str| json!({ "handoff": "gho_1", "remote_branch": branch, "force_with_lease": lease });

    // A protected branch, refused before origin is asked.
    let main = push_target(PushPolicy::WipOnly, "main").unwrap_err();
    let why = push_with(&c(2), &push("main"), "ghp_n".into()).await.unwrap_err();
    assert_eq!(why, refused_why(main.clone(), None, Some(ROUTINE_CAP)));
    says_capped("push main", &why);
    assert_eq!(push_with(&w(2), &push("main"), "ghp_n".into()).await.unwrap_err(), main, "a worker's, unchanged");

    // owned_live: fix/ext, a person's, never pushed through Pill. Replaced,
    // deleted or deleted in a batch: refused, capped or not.
    let not_pushed = |tail: &str| format!("fix/ext was not pushed through Pill by your line of work (or was deleted since): {tail}");
    for (seat_capped, said) in [(true, not_pushed(&format!("{capped}, so only an uncapped Hive replaces or deletes it"))), (false, not_pushed("only the Hive replaces or deletes it"))] {
        for (what, why) in [
            ("force_with_lease", push_with(&who(seat_capped, 3), &replace("fix/ext", &e1), "ghp_n".into()).await.unwrap_err()),
            ("delete", delete_with(&who(seat_capped, 3), &json!({ "remote_branch": "fix/ext" }), "ghd_n".into()).await.unwrap_err()),
            ("batch", delete_with(&who(seat_capped, 3), &json!({ "remote_branches": ["fix/ext"] }), "ghd_n".into()).await.unwrap_err()),
        ] {
            assert_eq!(why, said, "{what}");
        }
    }
    says_capped("owned_live", &not_pushed(&format!("{capped}, so only an uncapped Hive replaces or deletes it")));

    // fresh_only: a fast-forward of fix/ext, already on origin.
    let on_origin_already = |tail: &str| format!("`fix/ext` is on origin already (at {}) and no push of it by your line of work is on record: {tail}; push to a branch of your own (a new name, or a wip/<slug>)", &e1[..12]);
    let why = push_with(&c(4), &push("fix/ext"), "ghp_n".into()).await.unwrap_err();
    assert_eq!(why, on_origin_already(&format!("{capped}, so only an uncapped Hive moves it")));
    says_capped("fresh_only", &why);
    assert_eq!(push_with(&w(4), &push("fix/ext"), "ghp_n".into()).await.unwrap_err(), on_origin_already("only the Hive moves it"));
    assert_eq!(on_origin(&bare, "fix/ext").as_deref(), Some(e1.as_str()));

    // line_of: the uncapped Hive replaces fix/ext; the capped seat never
    // moves, replaces or deletes it after.
    push_with(&h(5), &replace("fix/ext", &e1), "ghp_h".into()).await.unwrap();
    let as_the_hive = |tail: &str| format!("fix/ext was last pushed by thread {} as the Hive: {tail}; push to a branch of your own (a new name, or a wip/<slug>)", hive.as_str());
    for (seat_capped, said) in [(true, as_the_hive(&format!("{capped}, so only an uncapped Hive moves, replaces or deletes it"))), (false, as_the_hive("only the Hive moves, replaces or deletes it"))] {
        for (what, why) in [
            ("push", push_with(&who(seat_capped, 6), &push("fix/ext"), "ghp_n".into()).await.unwrap_err()),
            ("force_with_lease", push_with(&who(seat_capped, 6), &replace("fix/ext", &c1), "ghp_n".into()).await.unwrap_err()),
            ("delete", delete_with(&who(seat_capped, 6), &json!({ "remote_branch": "fix/ext" }), "ghd_n".into()).await.unwrap_err()),
            ("batch", delete_with(&who(seat_capped, 6), &json!({ "remote_branches": ["fix/ext"] }), "ghd_n".into()).await.unwrap_err()),
        ] {
            assert_eq!(why, said, "{what}");
        }
    }
    says_capped("line_of", &as_the_hive(&format!("{capped}, so only an uncapped Hive moves, replaces or deletes it")));
    assert_eq!(on_origin(&bare, "fix/ext").as_deref(), Some(c1.as_str()));

    // another_line: a branch another worker made.
    push_with(&s(7), &push("feat/s"), "ghp_s".into()).await.unwrap();
    let another = |tail: &str| format!("feat/s was pushed by thread {}, another line of work: {tail}push to a wip/<slug> of your own{}", stranger.as_str(), if tail.is_empty() { ", or have the Hive push it (or tie your item to its pull request)" } else { "" });
    for (seat_capped, said) in [(true, another(&format!("{capped}; "))), (false, another(""))] {
        for (what, why) in [
            ("push", push_with(&who(seat_capped, 8), &push("feat/s"), "ghp_n".into()).await.unwrap_err()),
            ("force_with_lease", push_with(&who(seat_capped, 8), &replace("feat/s", &c1), "ghp_n".into()).await.unwrap_err()),
            ("delete", delete_with(&who(seat_capped, 8), &json!({ "remote_branch": "feat/s" }), "ghd_n".into()).await.unwrap_err()),
        ] {
            assert_eq!(why, said, "{what}");
        }
    }
    says_capped("another_line", &another(&format!("{capped}; ")));

    // lease_on: each makes its own branch, then it is moved outside Pill to
    // X, built on none of it; a replace or a deletion named at X is refused.
    push_with(&c(9), &push("feat/c"), "ghp_c".into()).await.unwrap();
    push_with(&w(9), &push("feat/w"), "ghp_w".into()).await.unwrap();
    sh(&dev, &["checkout", "-q", "-b", "elsewhere", &b0]);
    let x = commit(&dev, "y.txt", "y\n", "X");
    sh(&dev, &["push", "-q", "-f", "origin", "HEAD:refs/heads/feat/c", "HEAD:refs/heads/feat/w"]);
    let moved = |branch: &str, tail: &str| format!("{branch} at {} is not built on your line of work's last push of it through Pill ({}): it was moved or made again outside it, {tail}", &x[..12], &c1[..12]);
    for (seat_capped, branch, said) in [
        (true, "feat/c", moved("feat/c", &format!("and {capped}, so only an uncapped Hive replaces or deletes it"))),
        (false, "feat/w", moved("feat/w", "so only the Hive replaces or deletes it")),
    ] {
        let why = push_with(&who(seat_capped, 10), &replace(branch, &x), "ghp_n".into()).await.unwrap_err();
        assert_eq!(why, said, "force_with_lease {branch}");
        let why = delete_with(&who(seat_capped, 10), &json!({ "remote_branch": branch, "expected_sha": x }), "ghd_n".into()).await.unwrap_err();
        assert_eq!(why, said, "delete {branch}");
        let why = delete_with(&who(seat_capped, 10), &json!({ "remote_branches": [branch], "expected_shas": { branch: x } }), "ghd_n".into()).await.unwrap_err();
        assert_eq!(why, format!("nothing was deleted: {said}"), "batch {branch}");
        assert_eq!(on_origin(&bare, branch).as_deref(), Some(x.as_str()));
    }
    says_capped("lease_on", &moved("feat/c", &format!("and {capped}, so only an uncapped Hive replaces or deletes it")));

    // Origin's default branch, whatever it is called (`native-v1`).
    sh(&dev, &["push", "-q", "origin", &format!("{b0}:refs/heads/native-v1")]);
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/native-v1"]);
    let default = format!("`native-v1` is origin's default branch: {WIP_ONLY}");
    let why = push_with(&c(11), &push("refs/heads/native-v1"), "ghp_n".into()).await.unwrap_err();
    assert_eq!(why, refused_why(default.clone(), None, Some(ROUTINE_CAP)));
    says_capped("default branch", &why);
    assert_eq!(push_with(&w(11), &push("refs/heads/native-v1"), "ghp_n".into()).await.unwrap_err(), default, "a worker's, unchanged");
    assert_eq!(on_origin(&bare, "native-v1").as_deref(), Some(b0.as_str()));

    // A tag: pushed or deleted by an uncapped Hive alone.
    for args in [json!({ "action": "push", "tag": "snap-1", "commit": b0 }), json!({ "action": "delete", "tag": "v1" })] {
        let why = tag_with(&c(12), &args).await.unwrap_err();
        assert_eq!(why, format!("{TAG_REFUSED}; {capped}"), "{args}");
        says_capped("tag", &why);
        assert_eq!(tag_with(&w(12), &args).await.unwrap_err(), TAG_REFUSED, "a worker's, unchanged: {args}");
    }
    assert_eq!((tag_on(&bare, "snap-1"), tag_on(&bare, "v1").as_deref()), (None, Some(b0.as_str())));
}

/// A bare `remote_branch` is the branch it names, never rewritten to a
/// `wip/<slug>`, whoever pushes: a capped Hive's push of `native-v1`, on
/// origin already from elsewhere, is refused as such and makes no
/// `wip/native-v1`; a worker makes, replaces and deletes its own bare
/// branch; the uncapped Hive fast-forwards `native-v1` itself.
#[tokio::test]
async fn a_bare_branch_is_pushed_as_named_never_as_a_wip_slug() {
    let tmp = Tmp::new();
    let (bare, dev, a, b0, _e1) = origin_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let (hive, seat, worker) = (thread_n(86), thread_n(87), thread_n(88));
    let repos: HashMap<ThreadId, PathBuf> = [&hive, &seat, &worker].into_iter().map(|t| (t.clone(), a.clone())).collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let as_of = |thread: &ThreadId, policy: PushPolicy, capped: Option<&'static str>, now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: thread.clone(),
        policy,
        parent: None,
        claimed_items: Vec::new(),
        own_claimed_items: Vec::new(),
        lineage: Lineage::default(),
        capped,
        now,
        node: &node,
        remotes: &origin,
    };
    let h = |now: i64| as_of(&hive, PushPolicy::AnyBranch, None, now);
    let c = |now: i64| as_of(&seat, PushPolicy::WipOnly, Some(ROUTINE_CAP), now);
    let w = |now: i64| as_of(&worker, PushPolicy::WipOnly, None, now);
    // `native-v1`, made on origin outside Pill (not its default branch).
    sh(&dev, &["push", "-q", "origin", &format!("{b0}:refs/heads/native-v1")]);
    publish_with(&c(1), &json!({}), "gho_1".into()).await.unwrap();
    let push = |handoff: &str, branch: &str| json!({ "handoff": handoff, "remote_branch": branch });

    // The incident: the capped Hive's bare `native-v1` is that branch,
    // refused as on origin already, and no wip/native-v1 is made.
    let why = push_with(&c(2), &push("gho_1", "native-v1"), "ghp_n".into()).await.unwrap_err();
    assert_eq!(
        why,
        format!(
            "`native-v1` is on origin already (at {}) and no push of it by your line of work is on record: this Hive thread is capped as a worker is (routine provenance), so only an uncapped Hive moves it; push to a branch of your own (a new name, or a wip/<slug>)",
            &b0[..12]
        )
    );
    assert!(why.contains("routine provenance") && why.contains("on origin already"), "{why}");
    assert_eq!((on_origin(&bare, "native-v1").as_deref(), on_origin(&bare, "wip/native-v1")), (Some(b0.as_str()), None));
    // Nor replaced or deleted by it: no push of its line of work made it.
    let not_pushed = "native-v1 was not pushed through Pill by your line of work (or was deleted since): this Hive thread is capped as a worker is (routine provenance), so only an uncapped Hive replaces or deletes it";
    for (what, why) in [
        ("force_with_lease", push_with(&c(2), &json!({ "handoff": "gho_1", "remote_branch": "native-v1", "force_with_lease": b0 }), "ghp_n".into()).await.unwrap_err()),
        ("delete", delete_with(&c(2), &json!({ "remote_branch": "native-v1" }), "ghd_n".into()).await.unwrap_err()),
        ("delete leased", delete_with(&c(2), &json!({ "remote_branch": "native-v1", "expected_sha": b0 }), "ghd_n".into()).await.unwrap_err()),
    ] {
        assert_eq!(why, not_pushed, "{what}");
        assert!(why.contains("not pushed through Pill") && why.contains("routine provenance") && !why.contains("are the Hive's"), "{what}: {why}");
    }
    assert_eq!((on_origin(&bare, "native-v1").as_deref(), on_origin(&bare, "wip/native-v1")), (Some(b0.as_str()), None));

    // Origin's default branch, whatever it is called: a bare `native-v1`
    // is refused as it, to a worker and a capped Hive, never taken as a
    // wip/native-v1.
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/native-v1"]);
    let default = format!("`native-v1` is origin's default branch: {WIP_ONLY}");
    assert_eq!(push_with(&w(2), &push("gho_1", "native-v1"), "ghp_n".into()).await.unwrap_err(), default, "a worker's");
    let why = push_with(&c(2), &push("gho_1", "native-v1"), "ghp_n".into()).await.unwrap_err();
    assert_eq!(why, "`native-v1` is origin's default branch: this Hive thread is capped to wip/<slug> and other unprotected branches alone, as a worker is (routine provenance)");
    assert!(!why.contains("are the Hive's"), "{why}");
    assert_eq!((on_origin(&bare, "native-v1").as_deref(), on_origin(&bare, "wip/native-v1")), (Some(b0.as_str()), None));
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);

    // A protected bare name, the capped Hive's: refused saying it is
    // capped, never that the branch is the Hive's; the wip hint kept.
    for (named, hint) in [("main", ""), ("release-timing-guards", " (for a wip branch, name `wip/release-timing-guards`)")] {
        let why = push_with(&c(3), &push("gho_1", named), "ghp_n".into()).await.unwrap_err();
        assert_eq!(why, format!("`{named}` is a protected branch{hint}: this Hive thread is capped to wip/<slug> and other unprotected branches alone, as a worker is (routine provenance)"));
        assert!(!why.contains("are the Hive's"), "{named}: {why}");
    }
    assert_eq!((on_origin(&bare, "main").as_deref(), on_origin(&bare, "wip/release-timing-guards")), (Some(b0.as_str()), None));

    // A worker's bare branch: made as named, replaced and deleted.
    let made = push_with(&w(4), &push("gho_1", "hotfix"), "ghp_w1".into()).await.unwrap();
    assert_eq!((made["pushed"].as_bool(), made["remote_ref"].as_str(), made["forced"].as_bool()), (Some(true), Some("refs/heads/hotfix"), Some(false)));
    assert_eq!((on_origin(&bare, "hotfix").as_deref(), on_origin(&bare, "wip/hotfix")), (Some(c1.as_str()), None));
    sh(&a, &["commit", "-q", "--amend", "-m", "C1 rewritten"]);
    let c1r = sh(&a, &["rev-parse", "HEAD"]);
    publish_with(&w(5), &json!({}), "gho_2".into()).await.unwrap();
    let forced = push_with(&w(6), &json!({ "handoff": "gho_2", "remote_branch": "hotfix", "force_with_lease": c1 }), "ghp_w2".into()).await.unwrap();
    assert_eq!((forced["forced"].as_bool(), forced["pushed"].as_bool(), forced["remote_ref"].as_str()), (Some(true), Some(true), Some("refs/heads/hotfix")));
    assert_eq!((on_origin(&bare, "hotfix").as_deref(), on_origin(&bare, "wip/hotfix")), (Some(c1r.as_str()), None));
    let gone = delete_with(&w(7), &json!({ "remote_branch": "hotfix" }), "ghd_w1".into()).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["remote_ref"].as_str(), gone["old"].as_str()), (Some(true), Some("refs/heads/hotfix"), Some(c1r.as_str())));
    assert_eq!((on_origin(&bare, "hotfix"), on_origin(&bare, "wip/hotfix")), (None, None));

    // The uncapped Hive: its bare `native-v1` is fast-forwarded as named.
    let ff = push_with(&h(8), &push("gho_1", "native-v1"), "ghp_h1".into()).await.unwrap();
    assert_eq!((ff["pushed"].as_bool(), ff["remote_ref"].as_str(), ff["forced"].as_bool()), (Some(true), Some("refs/heads/native-v1"), Some(false)));
    assert_eq!((on_origin(&bare, "native-v1").as_deref(), on_origin(&bare, "wip/native-v1")), (Some(c1.as_str()), None));
}

#[test]
fn a_routine_lineage_too_deep_to_walk_is_held_to_be_a_routines() {
    let mut w = world();
    let role = w.workhorse_role.clone();
    // The Hive and 31 helpers under it: 32 ancestors, walked to the end.
    let mut at = w.hive.clone();
    for _ in 0..ROUTINE_LINEAGE_MOST {
        at = w.helper_of(&at, &role);
    }
    let edge = w.row(&at);
    assert_eq!(w.denial(&edge), (PushPolicy::WipOnly, None), "{} ancestors, none a routine's", ROUTINE_LINEAGE_MOST);
    // One more: 33 ancestors, too deep to clear.
    at = w.helper_of(&at, &role);
    let deep = w.row(&at);
    let (policy, why) = w.denial(&deep);
    assert_eq!(policy, PushPolicy::Denied, "{why:?}");
    assert!(why.is_some_and(|why| why.contains("too deep")), "{why:?}");
}

#[test]
fn a_push_is_held_to_its_branch_before_anything_is_read() {
    // A worker: wip/<slug>, as wip-push.sh takes it, named outright.
    for (named, branch) in [("wip/feat-x", "wip/feat-x"), ("refs/heads/wip/feat-x", "wip/feat-x")] {
        let target = push_target(PushPolicy::WipOnly, named).unwrap();
        assert_eq!((target.branch.as_str(), target.remote_ref()), (branch, format!("refs/heads/{branch}")), "{named}");
        assert_eq!(target.wip.unwrap().slug, "feat-x");
    }
    for named in [
        "main", "master", "release-1", "refs/tags/v1", "tags/v1", "+wip/foo", "+feat/x", "wip/main", "wip/Feat", "wip/a/b", "refs/heads/main", "refs/heads/MASTER", "refs/heads/trunk", "refs/heads/develop", "refs/heads/gh-pages", "release/1.0", "origin/wip/x", "origin/feat/x",
    ] {
        let why = push_target(PushPolicy::WipOnly, named).unwrap_err();
        assert!(why.contains("wip") || why.contains("forced"), "{named}: {why}");
    }
    // A bare name is the branch it says, never rewritten to a wip/<slug>,
    // whoever pushes: one that reads as a protected branch is refused to a
    // worker, hinting at its wip branch when it is a slug...
    for named in ["wip/release-timing-guards", "refs/heads/wip/release-timing-guards"] {
        let target = push_target(PushPolicy::WipOnly, named).unwrap();
        assert_eq!(target.branch, "wip/release-timing-guards", "{named}");
        assert_eq!(target.wip.unwrap().slug, "release-timing-guards", "{named}");
    }
    let why = push_target(PushPolicy::WipOnly, "release-timing-guards").unwrap_err();
    assert_eq!(why, format!("`release-timing-guards` is a protected branch (for a wip branch, name `wip/release-timing-guards`): {WIP_ONLY}"));
    // ...and never when it is named outright, or is no slug.
    for named in ["refs/heads/release-timing-guards", "main", "release-1", "refs/heads/main"] {
        let why = push_target(PushPolicy::WipOnly, named).unwrap_err();
        let branch = named.strip_prefix("refs/heads/").unwrap_or(named);
        assert_eq!(why, format!("`{branch}` is a protected branch: {WIP_ONLY}"), "{named}");
    }
    // ...and any other unprotected branch, named with its `/` or bare.
    for (named, branch) in [
        ("feat/x", "feat/x"),
        ("fix/y", "fix/y"),
        ("refs/heads/chore/z", "chore/z"),
        ("docs/a", "docs/a"),
        ("refs/heads/hotfix", "hotfix"),
        ("hotfix", "hotfix"),
        ("feat-x", "feat-x"),
        ("native-v1", "native-v1"),
        ("refs/heads/mainline", "mainline"),
        ("mainline", "mainline"),
        ("v2", "v2"),
        ("refs/heads/v2", "v2"),
    ] {
        assert_eq!(push_target(PushPolicy::WipOnly, named).unwrap(), PushTarget { branch: branch.into(), wip: None }, "{named}");
        assert_eq!(push_target(PushPolicy::AnyBranch, named).unwrap(), PushTarget { branch: branch.into(), wip: None }, "the Hive's: {named}");
    }
    // A branch named `wip` itself is the namespace every wip/<slug> lives
    // in: refused to everyone, said the same to a capped Hive.
    for policy in [PushPolicy::WipOnly, PushPolicy::AnyBranch] {
        for named in ["wip", "WIP", "refs/heads/wip"] {
            let why = push_target(policy, named).unwrap_err();
            let branch = named.strip_prefix("refs/heads/").unwrap_or(named);
            assert_eq!(why, format!("`{branch}` is the `wip/<slug>` namespace: name `wip/<slug>`"), "{policy:?} {named}");
            assert!(why.contains("namespace") && why.contains("wip/<slug>"), "{policy:?} {named}: {why}");
            assert_eq!(refused_why(why.clone(), None, Some(ROUTINE_CAP)), why, "{policy:?} {named}");
        }
    }
    // A capped Hive's refusal of a protected bare name says it is capped,
    // never that the branch is the Hive's, the wip hint kept.
    for (named, hint) in [("main", ""), ("release-timing-guards", " (for a wip branch, name `wip/release-timing-guards`)")] {
        let why = refused_why(push_target(PushPolicy::WipOnly, named).unwrap_err(), None, Some(ROUTINE_CAP));
        assert_eq!(why, format!("`{named}` is a protected branch{hint}: this Hive thread is capped to wip/<slug> and other unprotected branches alone, as a worker is (routine provenance)"));
        assert!(!why.contains("are the Hive's"), "{named}: {why}");
    }
    // The Hive: any branch, a wip one held to the same rules.
    assert_eq!(push_target(PushPolicy::AnyBranch, "main").unwrap(), PushTarget { branch: "main".into(), wip: None });
    assert_eq!(push_target(PushPolicy::AnyBranch, "refs/heads/release/1").unwrap().branch, "release/1");
    assert!(push_target(PushPolicy::AnyBranch, "wip/feat-x").unwrap().wip.is_some());
    for named in ["+main", "refs/tags/v1", "wip/main", "--upload-pack=x", "a..b"] {
        assert!(push_target(PushPolicy::AnyBranch, named).is_err(), "{named}");
    }
    // Nobody else: refused whatever the branch.
    assert_eq!(push_target(PushPolicy::Denied, "wip/feat-x").unwrap_err(), PUSH_REFUSED);
}

#[test]
fn a_wip_branch_is_moved_on_only_by_its_own_line_of_work() {
    let prior = PushRecord {
        id: "ghp_1".into(),
        project: "prj_a".into(),
        thread: "thr_a".into(),
        parent: Some("thr_hive".into()),
        item: Some("itm_1".into()),
        handoff: "gho_1".into(),
        repo: "https://github.com/o/r".into(),
        remote_ref: "refs/heads/wip/feat-x".into(),
        old: None,
        new: "1".repeat(40),
        at: 1,
        any_branch: Some(false),
        pusher_seen: true,
        item_seen: true,
    };
    let none: &[String] = &[];
    assert!(may_continue(&prior, "thr_a", None, none), "the same thread");
    assert!(may_continue(&prior, "thr_b", Some("thr_a"), none), "a thread it started");
    assert!(may_continue(&prior, "thr_hive", None, none), "the thread that started it");
    assert!(may_continue(&prior, "thr_d", None, &["itm_1".to_owned()]), "work on the item, held now");
    assert!(!may_continue(&prior, "thr_c", Some("thr_hive"), none), "a sibling, for being one, never");
    assert!(!may_continue(&prior, "thr_e", None, none), "anyone else");
    assert!(!may_continue(&prior, "thr_e", Some("thr_other"), &["itm_2".to_owned()]), "another line, another item");
    let lone = PushRecord { parent: None, item: None, ..prior.clone() };
    assert!(!may_continue(&lone, "thr_e", None, &["itm_1".to_owned()]), "a push for no item names nothing in common");
}

#[test]
fn the_push_ledger_is_kept_across_a_restart() {
    let tmp = Tmp::new();
    let push = |id: &str, thread: &str, at: i64| PushRecord {
        id: id.into(),
        project: "prj_a".into(),
        thread: thread.into(),
        parent: None,
        item: None,
        handoff: "gho_1".into(),
        repo: "https://github.com/o/r".into(),
        remote_ref: "refs/heads/wip/feat-x".into(),
        old: None,
        new: "1".repeat(40),
        at,
        any_branch: Some(false),
        pusher_seen: true,
        item_seen: true,
    };
    {
        let store = Store::open(&tmp.0).unwrap();
        store.record_push(&push("ghp_1", "thr_a", 1)).unwrap();
        store.record_push(&push("ghp_2", "thr_b", 2)).unwrap();
    }
    let store = Store::open(&tmp.0).unwrap();
    assert_eq!(store.last_push("prj_a", "https://github.com/o/r", "refs/heads/wip/feat-x").unwrap().map(|p| p.id), Some("ghp_2".into()));
    assert_eq!(store.last_push("prj_b", "https://github.com/o/r", "refs/heads/wip/feat-x").unwrap(), None, "another project's is none of this one's");
    assert_eq!(store.last_push("prj_a", "https://github.com/o/r", "refs/heads/wip/other").unwrap(), None);
}

#[test]
fn the_handoff_tools_are_offered_to_every_project_thread() {
    use crate::tools::{allowed, AssistantCaller};
    let worker = AssistantCaller::Worker { drafts_outward: false };
    for tool in TOOLS {
        assert!(allowed(tool, &worker) && allowed(tool, &AssistantCaller::Hive), "{tool}");
        assert!(!allowed(tool, &AssistantCaller::Contact(pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap().into())), "{tool} is never a contact's");
    }
    let names: Vec<String> = crate::tools::hub_tools(None).into_iter().map(|t| t.name).collect();
    for tool in TOOLS {
        assert!(names.iter().any(|n| n == tool), "{tool} is served");
    }
    assert!(crate::tools::long_poll(PUBLISH, &json!({})) && crate::tools::long_poll(FETCH, &json!({})) && crate::tools::long_poll(PUSH, &json!({})));
    let list = specs().into_iter().find(|s| s.name == LIST).unwrap();
    assert!(list.reads);
    let push = specs().into_iter().find(|s| s.name == PUSH).unwrap();
    assert_eq!(push.input["required"], json!(["remote_branch"]));
}

#[test]
fn a_repository_name_with_an_underscore_is_listed_as_itself() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let mut mine = handoff("gho_m", "prj_a", "feat/x", &"1".repeat(40), 1);
    mine.repo = "https://github.com/o/my_repo".into();
    let mut other = handoff("gho_o", "prj_a", "feat/x", &"2".repeat(40), 2);
    other.repo = "https://github.com/o/myXrepo".into();
    keep(&store, &tmp, &mine);
    keep(&store, &tmp, &other);
    let found = store.list("prj_a", &Filter { repo: Some("my_repo".into()), limit: 10, ..Filter::default() }, 5).unwrap();
    assert_eq!(found.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["gho_m"], "`_` is a character, not a wildcard");
    assert_eq!(store.list("prj_a", &Filter { repo: Some("%".into()), limit: 10, ..Filter::default() }, 5).unwrap().len(), 0, "`%` is a character too");
}

// ------------------------------------------------- the hub's flows, whole

/// No upkeep left running behind a command: it would pack a repository's
/// loose objects and remove their folders while a test reads them.
const NO_UPKEEP: [&str; 4] = ["-c", "gc.auto=0", "-c", "maintenance.auto=false"];

/// Runs git as a person would: its output.
fn sh(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=Pill Test", "-c", "user.email=test@pill.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main", "-c", "protocol.file.allow=always"])
        .args(NO_UPKEEP)
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?} in {}: {}", dir.display(), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A bare repository at `at` to push to. Its own config says it does no
/// upkeep after a push: git hands the other side none of a push's `-c`.
fn init_bare(at: &Path) {
    sh(at.parent().unwrap(), &["init", "-q", "--bare", "-b", "main", at.to_str().unwrap()]);
    sh(at, &["config", "receive.autogc", "false"]);
}

fn commit(repo: &Path, name: &str, body: &str, message: &str) -> String {
    std::fs::write(repo.join(name), body).unwrap();
    sh(repo, &["add", "--", name]);
    sh(repo, &["commit", "-q", "-m", message]);
    sh(repo, &["rev-parse", "HEAD"])
}

fn file_url(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// A stand-in for threads' nodes: each order answered by the same engine a
/// node runs, in the thread's own repository.
struct EngineNode {
    repos: HashMap<ThreadId, PathBuf>,
    dir: PathBuf,
    exports: Mutex<HashMap<String, Vec<u8>>>,
    staged: Mutex<HashMap<String, Vec<u8>>>,
}

impl EngineNode {
    fn answer(&self, order: HubFrame) -> Result<NodeFrame, String> {
        let b64 = base64::engine::general_purpose::STANDARD;
        // As long as a node gives all of an order (its `git_handoff::NODE_GIT_WAIT`).
        let wait = Duration::from_secs(270);
        let git = Git::default().with_wait(wait).with_deadline(Instant::now() + wait);
        Ok(match order {
            HubFrame::GitBundleExport(o) => {
                let out = self.dir.join(unique_name("exp-"));
                let request = pill_git_handoff::ExportRequest { folder: &self.repos[&o.thread], branch: o.branch.as_deref(), commit: o.commit.as_deref(), base: o.base.as_deref(), max_bytes: o.max_bytes, skip_dirty: o.skip_dirty, out: &out };
                let base = pill_proto::wire::GitBundleExported { id: o.id.clone(), ..Default::default() };
                NodeFrame::GitBundleExported(match git.export(&request) {
                    Ok(info) => {
                        let bytes = std::fs::read(&out).unwrap();
                        if bytes.len() as u64 <= GIT_HANDOFF_INLINE_MOST {
                            pill_proto::wire::GitBundleExported { info: Some(info), base64: Some(b64.encode(&bytes)), ..base }
                        } else {
                            let token = unique_name("gh-");
                            self.exports.lock().unwrap().insert(token.clone(), bytes);
                            pill_proto::wire::GitBundleExported { info: Some(info), token: Some(token), ..base }
                        }
                    }
                    Err(why) => pill_proto::wire::GitBundleExported { error: Some(why), ..base },
                })
            }
            HubFrame::GitBundleReadPiece(o) => {
                let mut exports = self.exports.lock().unwrap();
                // The piece alone copied, never the whole for each.
                let (size, piece) = exports.get(&o.token).map_or((0, String::new()), |bytes| {
                    let end = ((o.offset + o.length) as usize).min(bytes.len());
                    (bytes.len(), b64.encode(&bytes[o.offset as usize..end]))
                });
                if o.release {
                    exports.remove(&o.token);
                }
                NodeFrame::GitBundlePiece(GitBundlePiece { id: o.id, offset: o.offset, size: size as u64, base64: Some(piece), error: None })
            }
            HubFrame::GitBundleCheckBase(o) => {
                // As a node does: the folder named, under the thread's own;
                // what it cannot check said in its answer.
                let at = o.folder.as_deref().map_or_else(|| self.repos[&o.thread].clone(), |folder| self.repos[&o.thread].join(folder));
                // A folder with no repository yet (a named one not there, or
                // one there and empty, under none) holds nothing and is
                // bridged from nothing, as a shallow one, with no `origin`:
                // never an error, as the node's `check_target` answers it.
                match no_repository_yet(&git, &self.repos[&o.thread], &at, o.folder.is_some(), &o.base_commit, &o.prerequisites) {
                    Some(Ok((root_dir, wanted))) => {
                        return Ok(NodeFrame::GitBundleBaseChecked(pill_proto::wire::GitBundleBaseChecked {
                            id: o.id,
                            is_shallow: true,
                            missing_prerequisites: wanted,
                            prerequisites_checked: true,
                            root_dir,
                            ..Default::default()
                        }))
                    }
                    Some(Err(why)) => return Ok(NodeFrame::GitBundleBaseChecked(pill_proto::wire::GitBundleBaseChecked { id: o.id, error: Some(why), ..Default::default() })),
                    None => {}
                }
                let c = match git.check_prerequisites(&at, &o.base_commit, &o.prerequisites) {
                    Ok(c) => c,
                    Err(why) => return Ok(NodeFrame::GitBundleBaseChecked(pill_proto::wire::GitBundleBaseChecked { id: o.id, error: Some(why), ..Default::default() })),
                };
                NodeFrame::GitBundleBaseChecked(pill_proto::wire::GitBundleBaseChecked {
                    id: o.id,
                    has_base: c.has_base,
                    head_commit: c.head_commit,
                    is_shallow: c.is_shallow,
                    shallow_roots: c.shallow_roots,
                    known_commits: c.known_commits,
                    missing_prerequisites: c.missing_prerequisites,
                    prerequisites_checked: true,
                    origin_url: c.origin_url,
                    root_dir: c.root_dir,
                    error: None,
                })
            }
            HubFrame::GitBundleStagePiece(o) => {
                let mut staged = self.staged.lock().unwrap();
                let token = o.token.clone().unwrap_or_else(|| unique_name("gh-"));
                let held = staged.entry(token.clone()).or_default();
                assert_eq!(o.offset, held.len() as u64, "in order");
                held.extend(b64.decode(&o.base64).unwrap());
                NodeFrame::GitBundleStaged(GitBundleStaged { id: o.id, token: Some(token), received: held.len() as u64, error: None })
            }
            HubFrame::GitBundleApply(o) => {
                let file = |payload: &GitPayload| -> PathBuf {
                    let bytes = match (&payload.base64, &payload.token) {
                        (Some(text), _) => b64.decode(text).unwrap(),
                        (None, Some(token)) => self.staged.lock().unwrap().remove(token).unwrap(),
                        _ => panic!("a payload is inline or staged"),
                    };
                    let path = self.dir.join(unique_name("in-"));
                    std::fs::write(&path, bytes).unwrap();
                    path
                };
                let bundle = file(&o.bundle);
                let pack = o.bridge.as_ref().map(|b| file(&b.pack));
                let extra: Vec<(PathBuf, &str)> = o.bridge.iter().flat_map(|b| &b.extra_packs).map(|payload| (file(payload), payload.sha256.as_str())).collect();
                let extra_packs: Vec<_> = extra.iter().map(|(pack, sha256)| pill_git_handoff::BridgePackFile { pack, sha256 }).collect();
                let bridge = o.bridge.as_ref().zip(pack.as_ref()).map(|(b, pack)| pill_git_handoff::BridgeFiles { pack, sha256: &b.pack.sha256, extra_packs: &extra_packs, new_shallow_roots: &b.new_shallow_roots, drop_shallow_roots: &b.drop_shallow_roots });
                let at = o.folder.as_deref().map_or_else(|| self.repos[&o.thread].clone(), |folder| self.repos[&o.thread].join(folder));
                let request = pill_git_handoff::ApplyRequest {
                    folder: &at,
                    branch: &o.branch,
                    bundle: &bundle,
                    bundle_sha256: &o.bundle.sha256,
                    bridge,
                    target_ref: &o.target_ref,
                    expected_commit: &o.expected_commit,
                    checkout: o.checkout,
                    reads_only: false,
                };
                let base = pill_proto::wire::GitBundleApplied { id: o.id.clone(), ..Default::default() };
                NodeFrame::GitBundleApplied(match git.apply(&request) {
                    Ok(a) => pill_proto::wire::GitBundleApplied { target_ref: a.target_ref, commit: a.commit, checked_out: a.checked_out, bridged: a.bridged, root_dir: a.root_dir, shallow: a.shallow, ..base },
                    Err(why) => pill_proto::wire::GitBundleApplied { error: Some(why), ..base },
                })
            }
            other => panic!("not a handoff's order: {other:?}"),
        })
    }
}

/// As a node answers a folder with no repository yet (its
/// `within_for_fetch` -> `FetchTarget::EmptyDir` or `NewDir`, then
/// `check_target`): `None` when `at` is not one (there and not empty, or
/// under a repository); else its real path (the nearest folder there,
/// canonical, and the names missing under it) and the prerequisites as
/// `checked_prerequisites` takes them, or why it is refused. Only a folder
/// named may be missing: the thread's own, gone, is refused as a node's
/// `within_for_fetch` says it ("is gone"); a node's `own_of` mostly says it
/// first ("this thread's folder <f>: No such file or directory"), and
/// both begin "this thread's folder".
fn no_repository_yet(git: &Git, own: &Path, at: &Path, named: bool, base_commit: &str, prerequisites: &[String]) -> Option<Result<(String, Vec<String>), String>> {
    if !named && at.symlink_metadata().is_err() {
        return Some(Err(format!("this thread's folder {} is gone", own.display())));
    }
    if at.symlink_metadata().is_ok() && !std::fs::read_dir(at).is_ok_and(|mut entries| entries.next().is_none()) {
        return None;
    }
    // Up to the nearest folder that is there, every missing name a plain
    // one (no `..`, no root), and it inside the thread's own.
    let mut nearest = at.to_path_buf();
    let mut tail = Vec::new();
    while nearest.symlink_metadata().is_err() {
        match nearest.components().next_back() {
            Some(std::path::Component::Normal(name)) => tail.push(name.to_owned()),
            _ => return Some(Err(format!("{}: a new folder's names are plain ones (no `..`)", at.display()))),
        }
        if !nearest.pop() {
            return None;
        }
    }
    let (real, own) = (nearest.canonicalize().ok()?, own.canonicalize().ok()?);
    if !real.starts_with(&own) {
        return Some(Err(format!("`folder` {} is outside this thread's folder {}", at.display(), own.display())));
    }
    if !real.is_dir() || !matches!(git.toplevel(&real), Ok(None)) || !matches!(git.in_repository(&real), Ok(false)) {
        return None;
    }
    let wanted = pill_proto::wire::check_commit_sha(base_commit).and_then(|()| pill_git_handoff::checked_prerequisites(prerequisites));
    Some(wanted.map(|wanted| (tail.iter().rev().fold(real, |at, name| at.join(name)).to_string_lossy().into_owned(), wanted)))
}

impl NodeLink for EngineNode {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        let answer = self.answer(order);
        Box::pin(async move { answer })
    }
}

/// The test's own `origin`, reached as a local address: the seam the hub's
/// remotes never open (`allow_local` is false there).
struct LocalOrigin(PathBuf);

impl Remotes for LocalOrigin {
    fn remote<'a>(&'a self, _origin_url: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<Origin, String>> + Send + 'a>> {
        let remote = Remote { url: file_url(&self.0), auth: None, allow_local: true };
        Box::pin(async move { Ok(Origin { remote, push: PushOptions::default(), token_note: None, cli_offline: false }) })
    }

    /// The project's one repository: this origin, as a handoff of a clone
    /// of it names it.
    fn repo_of<'a>(&'a self, repo: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        let picked = pick_repo(&[file_url(&self.0)], repo);
        Box::pin(async move { picked })
    }

    fn allows_local_origin(&self) -> bool {
        true
    }

    /// All is seen: what an answer or refusal then names is tested.
    fn named_seen<'a>(&'a self, asked: Named) -> Pin<Box<dyn Future<Output = Result<Named, String>> + Send + 'a>> {
        Box::pin(async { Ok(asked) })
    }
}

/// [`LocalOrigin`], for a repository whose project set `no_ai_attribution`.
struct StrictOrigin(PathBuf);

impl Remotes for StrictOrigin {
    fn remote<'a>(&'a self, _origin_url: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<Origin, String>> + Send + 'a>> {
        let remote = Remote { url: file_url(&self.0), auth: None, allow_local: true };
        Box::pin(async move { Ok(Origin { remote, push: PushOptions { no_ai_attribution: true }, token_note: None, cli_offline: false }) })
    }

    fn repo_of<'a>(&'a self, repo: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        let picked = pick_repo(&[file_url(&self.0)], repo);
        Box::pin(async move { picked })
    }

    fn allows_local_origin(&self) -> bool {
        true
    }

    /// All is seen: what an answer or refusal then names is tested.
    fn named_seen<'a>(&'a self, asked: Named) -> Pin<Box<dyn Future<Output = Result<Named, String>> + Send + 'a>> {
        Box::pin(async { Ok(asked) })
    }
}

fn flow_of<'a>(store: &Arc<Store>, project: &ProjectId, origin: &'a LocalOrigin, node: &'a EngineNode, thread: &ThreadId, hive: bool, now: i64) -> Flow<'a> {
    let policy = if hive { PushPolicy::AnyBranch } else { PushPolicy::WipOnly };
    Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: thread.clone(), policy, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node, remotes: origin }
}

fn thread_n(n: u8) -> ThreadId {
    ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap()
}

#[tokio::test]
async fn the_hubs_flows_publish_fetch_bridge_and_push_a_branch_between_shallow_checkouts() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    // origin at B0, a person's clone to move it on, and depth-1 checkouts.
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B-root");
    let b0 = commit(&dev, "lib.txt", "one\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let clone = |name: &str| {
        let at = work.join(name);
        sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), at.to_str().unwrap()]);
        at
    };
    let (a, b) = (clone("a"), clone("b"));
    sh(&a, &["checkout", "-q", "-b", "feat/x"]);
    commit(&a, "lib.txt", "ONE\n", "C1");
    let c2 = commit(&a, "new.txt", "new\n", "C2");

    let (ta, tb, tc, th, tf) = (thread_n(1), thread_n(2), thread_n(3), thread_n(4), thread_n(5));
    let mut repos = HashMap::new();
    repos.insert(ta.clone(), a.clone());
    repos.insert(tb.clone(), b.clone());
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = |repos: HashMap<ThreadId, PathBuf>| EngineNode { repos, dir: scratch.clone(), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();

    // 1. A publishes; B (same base) fetches by branch and a 7-hex prefix.
    let n1 = node(repos.clone());
    let published = publish_with(&flow_of(&store, &project, &origin, &n1, &ta, false, 1_000), &json!({ "note": "first cut" }), "gho_1".into()).await.unwrap();
    assert_eq!((published["branch"].as_str(), published["commit"].as_str(), published["base_commit"].as_str()), (Some("feat/x"), Some(c2.as_str()), Some(b0.as_str())));
    let fetched = fetch_with(&flow_of(&store, &project, &origin, &n1, &tb, false, 2_000), &json!({ "branch": "feat/x", "commit": &c2[..7] })).await.unwrap();
    assert_eq!((fetched["bridged"].as_bool(), fetched["ref"].as_str()), (Some(false), Some("refs/pill/handoffs/feat/x")));
    assert_eq!(sh(&b, &["rev-parse", "refs/pill/handoffs/feat/x"]), c2);

    // 2. origin drifts B0 -> B1 -> B2; C, cloned at B2, gets the bridge.
    commit(&dev, "other.txt", "b1\n", "B1");
    let b2 = commit(&dev, "other.txt", "b1\nb2\n", "B2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let c = clone("c");
    repos.insert(tc.clone(), c.clone());
    repos.insert(th.clone(), c.clone());
    let n2 = node(repos.clone());
    let fetched = fetch_with(&flow_of(&store, &project, &origin, &n2, &tc, false, 3_000), &json!({ "branch": "feat/x" })).await.unwrap();
    assert_eq!(fetched["bridged"].as_bool(), Some(true), "{fetched}");
    assert_eq!(sh(&c, &["merge-base", &b2, &c2]), b0);
    assert_eq!(sh(&c, &["diff", "--name-only", &format!("{b0}..{c2}")]), "lib.txt\nnew.txt");

    // 3. Fix round: A commits C3 and publishes again; C fetches it.
    let c3 = commit(&a, "new.txt", "new\nfixed\n", "C3");
    publish_with(&flow_of(&store, &project, &origin, &n2, &ta, false, 4_000), &json!({}), "gho_2".into()).await.unwrap();
    let fetched = fetch_with(&flow_of(&store, &project, &origin, &n2, &tc, false, 5_000), &json!({ "branch": "feat/x" })).await.unwrap();
    assert_eq!((fetched["commit"].as_str(), fetched["bridged"].as_bool()), (Some(c3.as_str()), Some(false)));
    assert_eq!(sh(&c, &["rev-parse", "refs/pill/handoffs/feat/x"]), c3);

    // 4. The Hive merges it onto main in C, publishes, and pushes it as a
    //    fast-forward; a worker never may.
    sh(&c, &["merge", "-q", "--no-ff", "-m", "M1", "refs/pill/handoffs/feat/x"]);
    let m1 = sh(&c, &["rev-parse", "HEAD"]);
    publish_with(&flow_of(&store, &project, &origin, &n2, &th, true, 6_000), &json!({ "branch": "main" }), "gho_3".into()).await.unwrap();
    let refused = push_with(&flow_of(&store, &project, &origin, &n2, &tc, false, 7_000), &json!({ "branch": "main", "remote_branch": "main" }), "ghp_0".into()).await.unwrap_err();
    assert!(refused.contains(WIP_ONLY), "{refused}");
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), b2, "nothing pushed for a worker");
    let pushed = push_with(&flow_of(&store, &project, &origin, &n2, &th, true, 7_000), &json!({ "branch": "main", "commit": &m1[..9], "remote_branch": "main" }), "ghp_t1".into()).await.unwrap();
    assert_eq!((pushed["old"].as_str(), pushed["new"].as_str(), pushed["pushed"].as_bool()), (Some(b2.as_str()), Some(m1.as_str()), Some(true)));
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), m1);
    let again = push_with(&flow_of(&store, &project, &origin, &n2, &th, true, 8_000), &json!({ "branch": "main", "remote_branch": "main" }), "ghp_t2".into()).await.unwrap();
    assert_eq!(again["pushed"].as_bool(), Some(false));
    // Not a fast-forward: C3 (built on B0) onto main (at M1). Refused, and
    // origin left as it was.
    let refused = push_with(&flow_of(&store, &project, &origin, &n2, &th, true, 9_000), &json!({ "branch": "feat/x", "remote_branch": "main" }), "ghp_t3".into()).await.unwrap_err();
    assert!(refused.contains("not a fast-forward"), "{refused}");
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), m1);
    assert!(push_with(&flow_of(&store, &project, &origin, &n2, &th, true, 9_000), &json!({ "branch": "main", "remote_branch": "+main" }), "ghp_t4".into()).await.unwrap_err().contains("never forced"));
    // The cache keeps no ref a push took a handoff in under.
    let cache = store.cache_path(project.as_str(), &file_url(&bare));
    assert_eq!(sh(&cache, &["for-each-ref", "refs/pill/"]), "", "the taken-in refs are gone");

    // 5. A full clone that shares nothing the hub knows is refused, never
    //    made shallow.
    let full = work.join("full");
    sh(&work, &["clone", "-q", &file_url(&bare), full.to_str().unwrap()]);
    commit(&full, "mine.txt", "mine\n", "mine");
    sh(&full, &["remote", "set-head", "origin", "-d"]);
    sh(&full, &["update-ref", "-d", "refs/remotes/origin/main"]);
    // A handoff whose base the full clone lacks: one built on a commit
    // origin has but `full` never fetched.
    sh(&dev, &["fetch", "-q", "origin"]);
    sh(&dev, &["merge", "-q", "--ff-only", "origin/main"]);
    let d = commit(&dev, "late.txt", "late\n", "B3");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let late = clone("late");
    sh(&late, &["checkout", "-q", "-b", "feat/late"]);
    commit(&late, "l.txt", "l\n", "L1");
    repos.insert(thread_n(6), late.clone());
    repos.insert(tf.clone(), full.clone());
    let n3 = node(repos.clone());
    let lp = publish_with(&flow_of(&store, &project, &origin, &n3, &thread_n(6), false, 10_000), &json!({}), "gho_4".into()).await.unwrap();
    assert_eq!(lp["base_commit"].as_str(), Some(d.as_str()));
    let why = fetch_with(&flow_of(&store, &project, &origin, &n3, &tf, false, 11_000), &json!({ "branch": "feat/late" })).await.unwrap_err();
    assert!(why.contains("git fetch origin"), "{why}");
    assert_eq!(sh(&full, &["rev-parse", "--is-shallow-repository"]), "false");

    // 6. A kept bundle that no longer matches what was published is never sent.
    let kept = store.bundle_path(project.as_str(), "gho_1");
    let mut bytes = std::fs::read(&kept).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    std::fs::write(&kept, &bytes).unwrap();
    let why = fetch_with(&flow_of(&store, &project, &origin, &n3, &tb, false, 12_000), &json!({ "handoff": "gho_1", "ref_name": "refs/pill/handoffs/again" })).await.unwrap_err();
    assert!(why.contains("no longer matches"), "{why}");
}

/// A handoff built on an older base (B0) fetched into a checkout seeded as
/// a sandbox's is ([`crate::sandbox_git::CHECKOUT`]: origin at B2 cloned
/// shallow and bare, packed, unpacked and checked out, its `origin` the
/// forge's address, not where the bridge is cut from): the base it lacks is
/// bridged first, and the branch lands on it; the checkout stays shallow,
/// its head and `origin` as seeded.
#[tokio::test]
async fn a_handoff_on_an_older_base_is_bridged_onto_a_checkout_seeded_as_a_sandboxs() {
    const FORGE: &str = "https://forge.invalid/acme/site.git";
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B-root");
    let b0 = commit(&dev, "lib.txt", "one\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    // A worker's depth-1 checkout at B0 publishes feat/x.
    let a = work.join("a");
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), a.to_str().unwrap()]);
    sh(&a, &["checkout", "-q", "-b", "feat/x"]);
    commit(&a, "lib.txt", "ONE\n", "C1");
    let c2 = commit(&a, "new.txt", "new\n", "C2");
    let (ta, ts) = (thread_n(1), thread_n(2));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = |repos: HashMap<ThreadId, PathBuf>| EngineNode { repos, dir: scratch.clone(), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let n1 = node(HashMap::from([(ta.clone(), a.clone())]));
    let published = publish_with(&flow_of(&store, &project, &origin, &n1, &ta, false, 1_000), &json!({}), "gho_seeded".into()).await.unwrap();
    assert_eq!(published["base_commit"].as_str(), Some(b0.as_str()));

    // origin drifts B0 -> B1 -> B2; a sandbox is seeded at B2 as the hub
    // seeds one.
    commit(&dev, "other.txt", "b1\n", "B1");
    let b2 = commit(&dev, "other.txt", "b1\nb2\n", "B2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let packed = tmp.0.join("seed.git");
    sh(&tmp.0, &["clone", "--bare", "--depth=1", "--no-local", "--quiet", &file_url(&bare), packed.to_str().unwrap()]);
    let home = tmp.0.join("home");
    let seed = home.join(".pill").join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    let tar = std::process::Command::new("tar").arg("-czf").arg(seed.join("one.tgz")).arg("-C").arg(&packed).arg(".").output().unwrap();
    assert!(tar.status.success());
    let s = work.join("s");
    std::fs::create_dir_all(&s).unwrap();
    let seeded = std::process::Command::new("sh")
        .args(["-c", crate::sandbox_git::CHECKOUT, "pill", s.to_str().unwrap(), ".", FORGE, "one.tgz"])
        .env("HOME", &home)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("PILL_SANDBOX_HOME")
        .output()
        .unwrap();
    assert!(seeded.status.success(), "{}", String::from_utf8_lossy(&seeded.stderr));
    assert_eq!(String::from_utf8_lossy(&seeded.stdout).trim(), "cloned");
    assert_eq!(sh(&s, &["rev-parse", "--is-shallow-repository"]), "true");
    assert_eq!(sh(&s, &["rev-parse", "HEAD"]), b2);
    assert!(!std::process::Command::new("git").args(["cat-file", "-e", &format!("{b0}^{{commit}}")]).current_dir(&s).status().unwrap().success(), "the seeded checkout lacks the handoff's base");

    // Fetched there: its base bridged first, then the branch lands.
    let n2 = node(HashMap::from([(ts.clone(), s.clone())]));
    let fetched = fetch_with(&flow_of(&store, &project, &origin, &n2, &ts, false, 2_000), &json!({ "branch": "feat/x" })).await.unwrap();
    assert_eq!((fetched["bridged"].as_bool(), fetched["commit"].as_str(), fetched["ref"].as_str()), (Some(true), Some(c2.as_str()), Some("refs/pill/handoffs/feat/x")), "{fetched}");
    assert!(fetched["bridged_commits"].as_u64().is_some_and(|n| n >= 1), "{fetched}");
    assert_eq!(sh(&s, &["rev-parse", "refs/pill/handoffs/feat/x"]), c2);
    assert_eq!(sh(&s, &["merge-base", &b2, &c2]), b0);
    assert_eq!(sh(&s, &["diff", "--name-only", &format!("{b0}..{c2}")]), "lib.txt\nnew.txt");
    // As seeded otherwise: shallow, on B2, `origin` the forge's address.
    assert_eq!(sh(&s, &["rev-parse", "--is-shallow-repository"]), "true");
    assert_eq!(sh(&s, &["rev-parse", "HEAD"]), b2);
    assert_eq!(sh(&s, &["remote", "get-url", "origin"]), FORGE);
    assert_eq!(sh(&s, &["status", "--porcelain"]), "", "its working tree untouched");
}

#[tokio::test]
async fn a_worker_pushes_its_own_wip_branch_and_no_other_line_of_work_moves_it() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    let b0 = commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let a = work.join("a");
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), a.to_str().unwrap()]);
    sh(&a, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit(&a, "x.txt", "x\n", "C1");

    // Threads on the one checkout: the worker holding the item, a stranger,
    // a sibling the same Hive started, one that also holds the item, and
    // one it started.
    let hive = thread_n(10);
    let (worker, stranger, sibling, same_item, child) = (thread_n(11), thread_n(12), thread_n(15), thread_n(13), thread_n(14));
    let mut repos = HashMap::new();
    for t in [&worker, &stranger, &sibling, &same_item, &child] {
        repos.insert(t.clone(), a.clone());
    }
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let item = "itm_01JD00000000000000000000TM".to_owned();
    // What the record says each holds is the flow's: never what a call names.
    let as_worker = |thread: &ThreadId, parent: Option<ThreadId>, claimed: &[String], now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: thread.clone(),
        policy: PushPolicy::WipOnly,
        parent,
        claimed_items: claimed.to_vec(),
        own_claimed_items: Vec::new(),
        lineage: Lineage::default(),
        capped: None,
        now,
        node: &node,
        remotes: &origin,
    };
    let holds = std::slice::from_ref(&item);
    let none: &[String] = &[];

    // The worker publishes (its item filled in from the record) and pushes
    // wip/feat-x: on origin as wip-push.sh would put it.
    let published = publish_with(&as_worker(&worker, Some(hive.clone()), holds, 1), &json!({}), "gho_w1".into()).await.unwrap();
    assert_eq!(published["item"].as_str(), Some(item.as_str()), "the one item it holds");
    let pushed = push_with(&as_worker(&worker, Some(hive.clone()), holds, 2), &json!({ "branch": "feat/x", "remote_branch": "wip/feat-x" }), "ghp_w1".into()).await.unwrap();
    assert_eq!((pushed["remote_branch"].as_str(), pushed["remote_ref"].as_str(), pushed["pushed"].as_bool(), pushed["ledger_id"].as_str()), (Some("wip/feat-x"), Some("refs/heads/wip/feat-x"), Some(true), Some("ghp_w1")));
    assert_eq!(pushed["old"], Value::Null, "made new");
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/wip/feat-x"]), c1);
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), b0, "main untouched");
    // Again: nothing to do, nothing kept.
    let again = push_with(&as_worker(&worker, Some(hive.clone()), holds, 3), &json!({ "branch": "feat/x", "remote_branch": "wip/feat-x" }), "ghp_w2".into()).await.unwrap();
    assert_eq!((again["pushed"].as_bool(), again["ledger_id"].as_str()), (Some(false), None));
    // Never main, a release or a tag, and nothing reached for them.
    for branch in ["main", "master", "release-1", "refs/tags/v1", "+wip/feat-x"] {
        assert!(push_with(&as_worker(&worker, Some(hive.clone()), holds, 4), &json!({ "branch": "feat/x", "remote_branch": branch }), "ghp_no".into()).await.is_err(), "{branch}");
    }

    // C2 on top. An item it does not hold is never one it may name.
    let c2 = commit(&a, "x.txt", "x\ny\n", "C2");
    let why = publish_with(&as_worker(&stranger, None, none, 5), &json!({ "item": item }), "gho_s0".into()).await.unwrap_err();
    assert!(why.contains("not an item this thread") && why.contains("`item_claim`") && why.contains("pass `item: null`"), "{why}");
    // A thread holding the item may still publish for none: `null` or an
    // empty string links nothing, where leaving it out links the one held;
    // any other type is refused before a bundle is asked for.
    for (id, unlinked) in [("gho_n1", json!(null)), ("gho_n2", json!("  "))] {
        let published = publish_with(&as_worker(&worker, Some(hive.clone()), holds, 5), &json!({ "item": unlinked }), id.into()).await.unwrap();
        assert_eq!(published["item"], Value::Null, "{unlinked}: {published}");
    }
    let inherited = publish_with(&as_worker(&worker, Some(hive.clone()), holds, 5), &json!({}), "gho_n3".into()).await.unwrap();
    assert_eq!(inherited["item"].as_str(), Some(item.as_str()), "{inherited}");
    for other in [json!(true), json!(7), json!([item]), json!({ "item": item })] {
        let why = publish_with(&as_worker(&worker, Some(hive.clone()), holds, 5), &json!({ "item": other }), "gho_bad".into()).await.unwrap_err();
        assert_eq!(why, ITEM_NOT_AN_ID, "{other}");
    }
    let kept = store.list(project.as_str(), &Filter { limit: 50, include_auto: true, ..Filter::default() }, 100).unwrap();
    assert!(kept.iter().all(|h| h.id != "gho_bad"), "nothing kept for a refused item");
    for (id, linked) in [("gho_n1", None), ("gho_n2", None), ("gho_n3", Some(item.as_str()))] {
        assert_eq!(kept.iter().find(|h| h.id == id).map(|h| h.item.as_deref()), Some(linked), "{id}");
    }
    // A stranger's own handoff, or the worker's that names the item: refused, origin as it was.
    publish_with(&as_worker(&stranger, None, none, 5), &json!({}), "gho_s1".into()).await.unwrap();
    for handoff in ["gho_s1", "gho_w1"] {
        let why = push_with(&as_worker(&stranger, None, none, 6), &json!({ "handoff": handoff, "remote_branch": "wip/feat-x" }), "ghp_s1".into()).await.unwrap_err();
        assert!(why.contains("another line of work"), "{handoff}: {why}");
    }
    // A sibling the same Hive started, for being one: refused too.
    let why = push_with(&as_worker(&sibling, Some(hive.clone()), none, 6), &json!({ "handoff": "gho_s1", "remote_branch": "wip/feat-x" }), "ghp_x1".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "{why}");
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/wip/feat-x"]), c1);
    // A thread that holds the item moves it on.
    publish_with(&as_worker(&same_item, None, holds, 7), &json!({ "item": item }), "gho_i1".into()).await.unwrap();
    let moved = push_with(&as_worker(&same_item, None, holds, 8), &json!({ "handoff": "gho_i1", "remote_branch": "wip/feat-x" }), "ghp_i1".into()).await.unwrap();
    assert_eq!((moved["old"].as_str(), moved["new"].as_str()), (Some(c1.as_str()), Some(c2.as_str())));
    // And a thread it started, after it (holding nothing itself).
    let c3 = commit(&a, "x.txt", "x\ny\nz\n", "C3");
    publish_with(&as_worker(&child, Some(same_item.clone()), none, 9), &json!({}), "gho_c1".into()).await.unwrap();
    push_with(&as_worker(&child, Some(same_item.clone()), none, 10), &json!({ "handoff": "gho_c1", "remote_branch": "wip/feat-x" }), "ghp_c1".into()).await.unwrap();
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/wip/feat-x"]), c3);
    // A commit carrying any trailer goes: what commits say is the
    // repository's own business.
    std::fs::write(a.join("x.txt"), "x\ny\nz\nw\n").unwrap();
    sh(&a, &["commit", "-q", "-a", "-m", "C4\n\nCo-Authored-By: Someone <someone@example.org>"]);
    let c4 = sh(&a, &["rev-parse", "HEAD"]);
    publish_with(&as_worker(&child, Some(same_item.clone()), none, 11), &json!({}), "gho_c2".into()).await.unwrap();
    push_with(&as_worker(&child, Some(same_item.clone()), none, 12), &json!({ "handoff": "gho_c2", "remote_branch": "wip/feat-x" }), "ghp_c2".into()).await.unwrap();
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/wip/feat-x"]), c4);

    // The ledger holds who pushed it last, read anew from its file; a
    // push's item is the one the record had its pusher holding.
    let reopened = Store::open(&tmp.0.join("hub")).unwrap();
    let repo = reopened.list(project.as_str(), &Filter { limit: 1, ..Filter::default() }, 100).unwrap()[0].repo.clone();
    let last = reopened.last_push(project.as_str(), &repo, "refs/heads/wip/feat-x").unwrap().expect("the ledger kept the push");
    assert_eq!((last.id.as_str(), last.thread.as_str(), last.parent.as_deref(), last.old.as_deref(), last.new.as_str(), last.item.as_deref()), ("ghp_c2", child.as_str(), Some(same_item.as_str()), Some(c3.as_str()), c4.as_str(), None));
}

#[tokio::test]
async fn a_repository_that_set_no_ai_attribution_takes_no_ai_commits_and_others_do() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    let b0 = commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let a = work.join("a");
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), a.to_str().unwrap()]);
    sh(&a, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit(&a, "x.txt", "x\n", "C1\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>");
    std::fs::write(a.join("y.txt"), "y\n").unwrap();
    sh(&a, &["add", "--", "y.txt"]);
    sh(&a, &["commit", "-q", "--author=Claude (workhorse) <noreply@anthropic.com>", "-m", "C2"]);
    let c2 = sh(&a, &["rev-parse", "HEAD"]);

    let (worker, hive) = (thread_n(21), thread_n(22));
    let repos = HashMap::from([(worker.clone(), a.clone()), (hive.clone(), a.clone())]);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let (strict, plain) = (StrictOrigin(bare.clone()), LocalOrigin(bare.clone()));
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let flow = |thread: &ThreadId, remotes: &'static str, hive: bool, now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: thread.clone(),
        policy: if hive { PushPolicy::AnyBranch } else { PushPolicy::WipOnly },
        parent: None,
        claimed_items: Vec::new(),
        own_claimed_items: Vec::new(),
        lineage: Lineage::default(),
        capped: None,
        now,
        node: &node,
        remotes: if remotes == "strict" { &strict as &dyn Remotes } else { &plain as &dyn Remotes },
    };
    publish_with(&flow(&worker, "plain", false, 1), &json!({}), "gho_n1".into()).await.unwrap();
    let cache = store.cache_path(project.as_str(), &file_url(&bare));
    let repo = store.list(project.as_str(), &Filter { limit: 1, ..Filter::default() }, 100).unwrap()[0].repo.clone();

    // Set: refused, each commit at fault named, nothing pushed, nothing in
    // the ledger, and no ref left behind in the cache.
    let why = push_with(&flow(&worker, "strict", false, 2), &json!({ "branch": "feat/x", "remote_branch": "wip/feat-x" }), "ghp_n1".into()).await.unwrap_err();
    assert!(why.contains("`no_ai_attribution` enabled") && why.contains("nothing was pushed"), "{why}");
    assert!(why.contains(&format!("{} trailer: Co-Authored-By: Claude Opus 5.5", &c1[..12])) && why.contains(&format!("{} author: Claude (workhorse)", &c2[..12])), "{why}");
    assert!(why.contains(&format!("from the oldest of them, {}", &c1[..12])) && why.contains(&format!("{}^", &c1[..12])), "{why}");
    assert_eq!(sh(&bare, &["for-each-ref", "refs/heads/wip/"]), "", "nothing went up");
    assert!(store.last_push(project.as_str(), &repo, "refs/heads/wip/feat-x").unwrap().is_none(), "no ledger row");
    assert_eq!(sh(&cache, &["for-each-ref", "refs/pill/"]), "", "the taken-in ref is gone");
    // For every branch and every pusher: the Hive's push to main too.
    let why = push_with(&flow(&hive, "strict", true, 3), &json!({ "branch": "feat/x", "remote_branch": "main" }), "ghp_n2".into()).await.unwrap_err();
    assert!(why.contains("no_ai_attribution"), "{why}");
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), b0);

    // Not set (the default): the same commits go up.
    let pushed = push_with(&flow(&worker, "plain", false, 4), &json!({ "branch": "feat/x", "remote_branch": "wip/feat-x" }), "ghp_n3".into()).await.unwrap();
    assert_eq!((pushed["pushed"].as_bool(), pushed["ledger_id"].as_str()), (Some(true), Some("ghp_n3")));
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/wip/feat-x"]), c2);
    assert_eq!(sh(&cache, &["for-each-ref", "refs/pill/"]), "");
}

/// An `origin` with no key, and the note [`remote_for`] would carry of why
/// (its CLI offline, slow or failing, its account out of reach).
struct NotedOrigin {
    path: PathBuf,
    allow_local: bool,
    note: Option<&'static str>,
}

impl Remotes for NotedOrigin {
    fn remote<'a>(&'a self, _origin_url: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<Origin, String>> + Send + 'a>> {
        let remote = Remote { url: file_url(&self.path), auth: None, allow_local: self.allow_local };
        let token_note = self.note.map(str::to_owned);
        Box::pin(async move { Ok(Origin { remote, push: PushOptions::default(), token_note, cli_offline: false }) })
    }

    /// All is seen: what an answer or refusal then names is tested.
    fn named_seen<'a>(&'a self, asked: Named) -> Pin<Box<dyn Future<Output = Result<Named, String>> + Send + 'a>> {
        Box::pin(async { Ok(asked) })
    }
}

fn noted_flow<'a>(store: &Arc<Store>, project: &ProjectId, node: &'a EngineNode, thread: &ThreadId, remotes: &'a NotedOrigin, now: i64) -> Flow<'a> {
    Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: thread.clone(), policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node, remotes }
}

#[test]
fn a_keyless_reason_is_its_note_when_there_is_one_and_said_once() {
    assert_eq!(no_key_reason(Some("gh on the laptop is offline")), "gh on the laptop is offline");
    assert_eq!(no_key_reason(Some("  gh on the laptop timed out while retrieving a token \n")), "gh on the laptop timed out while retrieving a token");
    for none in [None, Some(""), Some("   ")] {
        assert_eq!(no_key_reason(none), NO_KEY_KEPT, "{none:?}");
    }
    assert_eq!(with_token_note("fatal: could not read Username".into(), Some("gh on the laptop is offline")), "fatal: could not read Username (gh on the laptop is offline)");
    assert_eq!(with_token_note("fatal: gh on the laptop is offline".into(), Some("gh on the laptop is offline")), "fatal: gh on the laptop is offline", "never said twice");
    assert_eq!(with_token_note("fatal: no".into(), None), "fatal: no");
    assert_eq!(with_token_note("fatal: no".into(), Some(" ")), "fatal: no");
}

/// A push with no key says why there is none (its CLI offline, slow or
/// failing), or that none is kept when nothing says why; nothing goes up.
#[tokio::test]
async fn a_keyless_push_says_why_it_had_no_key() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let a = work.join("a");
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), a.to_str().unwrap()]);
    sh(&a, &["checkout", "-q", "-b", "feat/x"]);
    commit(&a, "x.txt", "x\n", "C1");

    let worker = thread_n(31);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(worker.clone(), a.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let keyless = |note: Option<&'static str>| NotedOrigin { path: bare.clone(), allow_local: false, note };
    publish_with(&noted_flow(&store, &project, &node, &worker, &keyless(None), 1), &json!({}), "gho_k1".into()).await.unwrap();

    let notes = [
        "gh on the laptop is offline; connect the laptop or switch this Git account to an app/token sign-in",
        "gh on the laptop timed out while retrieving a token",
        "gh on the laptop could not give a token for github.com: HTTP 502: Bad Gateway",
        "Git account octo@github.com does not reach this project",
    ];
    for (n, note) in notes.into_iter().enumerate() {
        let why = push_with(&noted_flow(&store, &project, &node, &worker, &keyless(Some(note)), 2 + n as i64), &json!({ "branch": "feat/x", "remote_branch": "wip/feat-x" }), format!("ghp_k{n}")).await.unwrap_err();
        assert_eq!(why, note);
        assert!(!why.contains("no key is kept"), "{why}");
    }
    for none in [None, Some(""), Some("  ")] {
        let why = push_with(&noted_flow(&store, &project, &node, &worker, &keyless(none), 10), &json!({ "branch": "feat/x", "remote_branch": "wip/feat-x" }), "ghp_kn".into()).await.unwrap_err();
        assert_eq!(why, NO_KEY_KEPT, "{none:?}");
    }
    assert_eq!(sh(&bare, &["for-each-ref", "refs/heads/wip/"]), "", "nothing went up");
}

/// A fetch that needs a bridge from an origin it cannot reach with no key
/// says why there was none; one it reaches (a public or local repository)
/// still bridges, its note aside.
#[tokio::test]
async fn a_keyless_bridge_fetch_that_fails_says_why_it_had_no_key() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B-root");
    let b0 = commit(&dev, "lib.txt", "one\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let clone = |name: &str| {
        let at = work.join(name);
        sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), at.to_str().unwrap()]);
        at
    };
    let a = clone("a");
    sh(&a, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit(&a, "lib.txt", "ONE\n", "C1");
    // origin moves on: a checkout cloned now lacks the handoff's base.
    commit(&dev, "other.txt", "b1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let c = clone("c");

    let (ta, tc) = (thread_n(41), thread_n(42));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(ta.clone(), a.clone()), (tc.clone(), c.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let local = |path: PathBuf, note: Option<&'static str>| NotedOrigin { path, allow_local: true, note };
    let published = publish_with(&noted_flow(&store, &project, &node, &ta, &local(bare.clone(), None), 1), &json!({}), "gho_b1".into()).await.unwrap();
    assert_eq!(published["base_commit"].as_str(), Some(b0.as_str()));

    // Unreachable with no key: its note said, once.
    let note = "gh on the laptop timed out while retrieving a token";
    let gone = tmp.0.join("gone.git");
    let why = fetch_with(&noted_flow(&store, &project, &node, &tc, &local(gone.clone(), Some(note)), 2), &json!({ "branch": "feat/x" })).await.unwrap_err();
    assert!(why.ends_with(&format!("({note})")), "{why}");
    assert_eq!(why.matches(note).count(), 1, "{why}");
    // With no note, as before.
    let plain = fetch_with(&noted_flow(&store, &project, &node, &tc, &local(gone, None), 3), &json!({ "branch": "feat/x" })).await.unwrap_err();
    assert!(!plain.contains(note), "{plain}");
    assert!(sh(&c, &["for-each-ref", "refs/pill/"]).is_empty(), "nothing applied");

    // Reachable with no key (public or local): bridged, note or not.
    let fetched = fetch_with(&noted_flow(&store, &project, &node, &tc, &local(bare.clone(), Some(note)), 4), &json!({ "branch": "feat/x" })).await.unwrap();
    assert_eq!(fetched["bridged"].as_bool(), Some(true), "{fetched}");
    assert_eq!(sh(&c, &["rev-parse", "refs/pill/handoffs/feat/x"]), c1);
}

// ------------------------------------- a bundle needing more than its base

/// A node from before prerequisites were asked: it checks the base alone,
/// and says nothing of the rest; nor (from before that too) whether a
/// shallow boundary is left once a handoff is applied.
struct LegacyNode<'n>(&'n EngineNode);

impl NodeLink for LegacyNode<'_> {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        let answer = match order {
            HubFrame::GitBundleCheckBase(mut o) => {
                o.prerequisites.clear();
                self.0.answer(HubFrame::GitBundleCheckBase(o)).map(|frame| match frame {
                    NodeFrame::GitBundleBaseChecked(c) => NodeFrame::GitBundleBaseChecked(pill_proto::wire::GitBundleBaseChecked { missing_prerequisites: Vec::new(), prerequisites_checked: false, ..c }),
                    other => other,
                })
            }
            HubFrame::GitBundleApply(o) => self.0.answer(HubFrame::GitBundleApply(o)).map(|frame| match frame {
                NodeFrame::GitBundleApplied(a) => NodeFrame::GitBundleApplied(pill_proto::wire::GitBundleApplied { shallow: None, ..a }),
                other => other,
            }),
            other => self.0.answer(other),
        };
        Box::pin(async move { answer })
    }
}

/// Wave J, through the hub's own flow: a depth-1 sandbox cloned at the
/// handoff's base (it holds it, as its shallow root) fetches a branch whose
/// merge brings a side commit made on an older main commit, B0, below its
/// boundary. The hub reads every commit the bundle needs and bridges B0,
/// whether the node checks them all or (from before) its base alone.
#[tokio::test]
async fn a_bundle_needing_a_commit_older_than_a_held_base_is_bridged_for_new_and_old_nodes() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B-root");
    let b0 = commit(&dev, "lib.txt", "one\n", "B0");
    commit(&dev, "other.txt", "b1\n", "B1");
    let b2 = commit(&dev, "other.txt", "b1\nb2\n", "B2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    // The publisher: a full clone, its branch at B2 merging a side commit
    // made on B0.
    let publisher = work.join("pub");
    sh(&work, &["clone", "-q", &file_url(&bare), publisher.to_str().unwrap()]);
    sh(&publisher, &["checkout", "-q", "-b", "side", &b0]);
    commit(&publisher, "side.txt", "side\n", "S1");
    sh(&publisher, &["checkout", "-q", "-b", "feat/j", "origin/main"]);
    sh(&publisher, &["merge", "-q", "--no-ff", "-m", "M", "side"]);
    let m = sh(&publisher, &["rev-parse", "HEAD"]);
    let clone = |name: &str| {
        let at = work.join(name);
        sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), at.to_str().unwrap()]);
        assert_eq!(sh(&at, &["rev-parse", "--is-shallow-repository"]), "true");
        at
    };
    let (new_box, old_box) = (clone("new"), clone("old"));
    let (tp, tn, to) = (thread_n(1), thread_n(2), thread_n(3));
    let repos: HashMap<ThreadId, PathBuf> = [(tp.clone(), publisher.clone()), (tn.clone(), new_box.clone()), (to.clone(), old_box.clone())].into_iter().collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();

    let published = publish_with(&flow_of(&store, &project, &origin, &node, &tp, false, 1_000), &json!({ "branch": "feat/j" }), "gho_j".into()).await.unwrap();
    assert_eq!((published["commit"].as_str(), published["base_commit"].as_str()), (Some(m.as_str()), Some(b2.as_str())));
    let (needs, _) = pill_git_handoff::bundle_header(&store.bundle_path(project.as_str(), "gho_j")).unwrap();
    assert!(needs.contains(&b0) && needs.contains(&b2), "the bundle needs B2 and B0: {needs:?}");

    // A node that checks every prerequisite.
    let fetched = fetch_with(&flow_of(&store, &project, &origin, &node, &tn, false, 2_000), &json!({ "handoff": "gho_j" })).await.unwrap();
    assert_eq!(fetched["bridged"].as_bool(), Some(true), "{fetched}");
    assert_eq!(fetched["bridged_commits"].as_u64(), Some(3), "B0, B1 and B2: {fetched}");
    // A node from before, that checks its base alone.
    let legacy = LegacyNode(&node);
    let flow = Flow { node: &legacy, ..flow_of(&store, &project, &origin, &node, &to, false, 3_000) };
    let fetched = fetch_with(&flow, &json!({ "handoff": "gho_j" })).await.unwrap();
    assert_eq!(fetched["bridged"].as_bool(), Some(true), "{fetched}");

    for at in [&new_box, &old_box] {
        assert_eq!(sh(at, &["rev-parse", "refs/pill/handoffs/feat/j"]), m);
        assert_eq!(std::fs::read_to_string(at.join(".git/shallow")).unwrap().trim(), b0, "the boundary deepened to B0");
        sh(at, &["fsck", "--connectivity-only", "--no-progress"]);
        assert_eq!(sh(at, &["merge-base", &b2, &m]), b2);
    }

    // Fetched again, nothing is missing: nothing is bridged, for either.
    let fetched = fetch_with(&flow_of(&store, &project, &origin, &node, &tn, false, 4_000), &json!({ "handoff": "gho_j", "ref_name": "refs/pill/handoffs/again" })).await.unwrap();
    assert_eq!(fetched["bridged"].as_bool(), Some(false), "{fetched}");
    let flow = Flow { node: &legacy, ..flow_of(&store, &project, &origin, &node, &to, false, 5_000) };
    let fetched = fetch_with(&flow, &json!({ "handoff": "gho_j", "ref_name": "refs/pill/handoffs/again" })).await.unwrap();
    assert_eq!(fetched["bridged"].as_bool(), Some(false), "{fetched}");
}

/// An origin the hub must never reach: each ask is counted, and refused.
struct NoOrigin(AtomicUsize);

impl Remotes for NoOrigin {
    fn remote<'a>(&'a self, _origin_url: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<Origin, String>> + Send + 'a>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Err("this test's origin cannot be reached".to_owned()) })
    }

    /// All is seen: what an answer or refusal then names is tested.
    fn named_seen<'a>(&'a self, asked: Named) -> Pin<Box<dyn Future<Output = Result<Named, String>> + Send + 'a>> {
        Box::pin(async { Ok(asked) })
    }
}

/// A node that says it lacks a commit the bundle never named.
struct RogueNode<'n>(&'n EngineNode);

impl NodeLink for RogueNode<'_> {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        let answer = self.0.answer(order).map(|frame| match frame {
            NodeFrame::GitBundleBaseChecked(mut c) => {
                c.missing_prerequisites.push("1".repeat(40));
                NodeFrame::GitBundleBaseChecked(c)
            }
            other => other,
        });
        Box::pin(async move { answer })
    }
}

/// A full checkout holding the base holds every commit a bundle cut at it
/// needs: a node from before (its base alone checked) gets no bridge, and
/// origin is never asked, however many commits the bundle needs. Nor does
/// a node that names a commit the bundle never needed draw a bridge.
#[tokio::test]
async fn a_full_checkout_holding_the_base_is_never_bridged_and_origin_never_asked() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B-root");
    let b0 = commit(&dev, "lib.txt", "one\n", "B0");
    let b1 = commit(&dev, "other.txt", "b1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let full = work.join("full");
    sh(&work, &["clone", "-q", &file_url(&bare), full.to_str().unwrap()]);
    let publisher = work.join("pub");
    sh(&work, &["clone", "-q", &file_url(&bare), publisher.to_str().unwrap()]);
    sh(&publisher, &["checkout", "-q", "-b", "side", &b0]);
    commit(&publisher, "side.txt", "side\n", "S1");
    sh(&publisher, &["checkout", "-q", "-b", "feat/p", "origin/main"]);
    sh(&publisher, &["merge", "-q", "--no-ff", "-m", "M", "side"]);
    let m = sh(&publisher, &["rev-parse", "HEAD"]);
    let (tp, tf) = (thread_n(1), thread_n(2));
    let repos: HashMap<ThreadId, PathBuf> = [(tp.clone(), publisher.clone()), (tf.clone(), full.clone())].into_iter().collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let published = publish_with(&flow_of(&store, &project, &origin, &node, &tp, false, 1_000), &json!({ "branch": "feat/p" }), "gho_p".into()).await.unwrap();
    assert_eq!(published["base_commit"].as_str(), Some(b1.as_str()));
    let (needs, _) = pill_git_handoff::bundle_header(&store.bundle_path(project.as_str(), "gho_p")).unwrap();
    assert!(needs.len() >= 2 && needs.contains(&b0) && needs.contains(&b1), "{needs:?}");

    let unreachable = NoOrigin(AtomicUsize::new(0));
    let legacy = LegacyNode(&node);
    let rogue = RogueNode(&node);
    let nodes: [(&str, &dyn NodeLink); 3] = [("legacy", &legacy), ("current", &node), ("rogue", &rogue)];
    for (n, (what, link)) in nodes.into_iter().enumerate() {
        let flow = Flow { node: link, remotes: &unreachable, ..flow_of(&store, &project, &origin, &node, &tf, false, 2_000 + n as i64) };
        let fetched = fetch_with(&flow, &json!({ "handoff": "gho_p", "ref_name": format!("refs/pill/handoffs/{what}") })).await.unwrap_or_else(|why| panic!("{what}: {why}"));
        assert_eq!(fetched["bridged"].as_bool(), Some(false), "{what}: {fetched}");
        assert_eq!(sh(&full, &["rev-parse", &format!("refs/pill/handoffs/{what}")]), m, "{what}");
    }
    assert_eq!(unreachable.0.load(Ordering::SeqCst), 0, "origin was never asked");
    assert_eq!(sh(&full, &["rev-parse", "--is-shallow-repository"]), "false");
}

/// A bundle needing more commits than a handoff carries is refused when
/// published, and (kept from before) when fetched.
#[test]
fn a_bundle_needing_more_than_the_most_prerequisites_is_refused_at_publish_and_fetch() {
    let tmp = Tmp::new();
    let commit_sha = "f".repeat(40);
    let header = |n: usize| {
        let path = tmp.0.join(format!("needs-{n}.bundle"));
        let mut text = String::from("# v2 git bundle\n");
        for i in 1..=n {
            text.push_str(&format!("-{i:040x} parent {i}\n"));
        }
        text.push_str(&format!("{commit_sha} refs/heads/feat/x\n\n"));
        std::fs::write(&path, text).unwrap();
        path
    };
    let base = format!("{:040x}", 1);
    let most = header(GIT_HANDOFF_PREREQUISITES_MOST);
    assert!(bundle_fits(&most, "feat/x", &commit_sha, &base).is_ok());
    assert_eq!(prerequisites_of(&most).unwrap().len(), GIT_HANDOFF_PREREQUISITES_MOST);
    let past = header(GIT_HANDOFF_PREREQUISITES_MOST + 1);
    let why = bundle_fits(&past, "feat/x", &commit_sha, &base).unwrap_err();
    assert!(why.contains("past the 64"), "{why}");
    let why = prerequisites_of(&past).unwrap_err();
    assert!(why.contains("past the 64"), "{why}");
}

// ------------------------------------- a line of work across its items

#[test]
fn a_wip_branch_moves_on_for_its_starters_the_items_its_own_wait_on_and_a_closed_items_follow_up() {
    let prior = PushRecord {
        id: "ghp_1".into(),
        project: "prj_a".into(),
        thread: "thr_a".into(),
        parent: Some("thr_hive".into()),
        item: Some("itm_1".into()),
        handoff: "gho_1".into(),
        repo: "https://github.com/o/r".into(),
        remote_ref: "refs/heads/wip/feat-x".into(),
        old: None,
        new: "1".repeat(40),
        at: 1,
        any_branch: Some(false),
        pusher_seen: true,
        item_seen: true,
    };
    let none: &[String] = &[];
    let of = |parents: &[&str], waited_on: &[&str], closed_kin: &[&str]| Lineage {
        parents: parents.iter().map(|t| (*t).to_owned()).collect(),
        waited_on: waited_on.iter().map(|t| (*t).to_owned()).collect(),
        closed_kin: closed_kin.iter().map(|t| (*t).to_owned()).collect(),
        ..Lineage::default()
    };
    // A helper or handoff of the thread that pushed it (its origin the hub's).
    assert_eq!(continuation(&prior, "thr_b", none, &of(&["thr_a"], &[], &[])), Continuation::Yes, "a helper or a handoff of it");
    assert_eq!(continuation(&prior, "thr_b", none, &of(&["thr_other", "thr_a"], &[], &[])), Continuation::Yes, "its second starter");
    // Step 4, whose item waits (through Step 3 and Step 2) on Step 1's,
    // closed: a commit built on its push alone.
    assert_eq!(continuation(&prior, "thr_s4", &["itm_4".to_owned()], &of(&[], &["itm_3", "itm_2", "itm_1"], &[])), Continuation::IfBuiltOn, "a closed item its own waits on");
    // The follow-up of a closed item under its outcome: a commit built on it alone.
    assert_eq!(continuation(&prior, "thr_f", &["itm_9".to_owned()], &of(&[], &[], &["itm_1"])), Continuation::IfBuiltOn, "a closed item's follow-up");
    // Never a sibling, nor another item's work, whatever else it holds.
    assert_eq!(continuation(&prior, "thr_c", none, &of(&["thr_hive"], &[], &[])), Continuation::No, "a sibling, for being one");
    assert_eq!(continuation(&prior, "thr_e", &["itm_2".to_owned()], &of(&[], &["itm_3"], &["itm_5"])), Continuation::No, "another line, other items");
    let lone = PushRecord { parent: None, item: None, ..prior.clone() };
    assert_eq!(continuation(&lone, "thr_e", none, &of(&[], &["itm_1"], &["itm_1"])), Continuation::No, "a push for no item names nothing in common");
    // `may_continue` is the Yes of it, for a caller with one starter.
    assert!(may_continue(&prior, "thr_b", Some("thr_a"), none));
    assert!(!may_continue(&prior, "thr_c", Some("thr_hive"), none));
}

fn record_command(w: &mut World, name: &str, args: Value) -> pill_proto::Output {
    let command: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
    let me = w.me.clone();
    w.apply(me, command)
}

fn filed(w: &mut World, args: Value) -> String {
    match record_command(w, "item.file", args) {
        pill_proto::Output::Filed { item, how: pill_proto::FiledAs::New | pill_proto::FiledAs::Queued, .. } => item.to_string(),
        other => panic!("{other:?}"),
    }
}

fn world_project(w: &World) -> ProjectId {
    w.store.find::<pill_proto::Thread>(w.hive.as_str()).unwrap().unwrap().project.unwrap()
}

/// An item of the world's project, filed for agents and left to be claimed.
fn file_for_agents(w: &mut World, outcome: Option<&str>, title: &str, waits_on: &[&str]) -> String {
    let project = world_project(w);
    let waits: Vec<Value> = waits_on.iter().map(|on| json!({ "on": { "kind": "item", "item": on } })).collect();
    let mut args = json!({ "title": title, "holder": { "kind": "agent" }, "auto_dispatch": false, "waits_on": waits });
    match outcome {
        Some(outcome) => args["outcome"] = json!(outcome),
        None => args["project"] = json!(project),
    }
    filed(w, args)
}

fn close(w: &mut World, item: &str) {
    record_command(w, "item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "done" } }));
    assert!(!w.store.find::<pill_proto::Item>(item).unwrap().unwrap().state.owed(), "{item} closed");
}

#[test]
fn the_record_ties_a_claimed_step_four_back_to_its_closed_step_one_and_closed_kin_under_its_outcome() {
    let mut w = world();
    let project = world_project(&w);
    let outcome_of = |w: &mut World, title: &str| match record_command(w, "outcome.create", json!({ "project": project, "title": title })) {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let (search, other) = (outcome_of(&mut w, "Search route"), outcome_of(&mut w, "Something else"));
    // A playbook's chain: Step 4 waits on Step 3, on Step 2, on Step 1.
    let s1 = file_for_agents(&mut w, Some(&search), "Step 1: build the search route", &[]);
    let s2 = file_for_agents(&mut w, Some(&search), "Step 2: review the search route", &[&s1]);
    let s3 = file_for_agents(&mut w, Some(&search), "Step 3: audit the search route", &[&s2]);
    let s4 = file_for_agents(&mut w, Some(&search), "Step 4: fix the search route", &[&s3]);
    // Under the same outcome, work still open; under another, closed; and
    // closed work under no outcome at all.
    let parallel = file_for_agents(&mut w, Some(&search), "A parallel line still open", &[]);
    let elsewhere = file_for_agents(&mut w, Some(&other), "Another outcome's step", &[]);
    let loose = file_for_agents(&mut w, None, "Loose work", &[]);
    for item in [&s1, &s2, &s3, &elsewhere, &loose] {
        close(&mut w, item);
    }
    // Step 4 claimed by its own thread, as the hub dispatches it.
    let workhorse = w.workhorse.clone();
    record_command(&mut w, "item.claim", json!({ "item": s4, "thread": workhorse, "lease": 3_600_000 }));
    let items = w.store.all::<pill_proto::Item>().unwrap();
    let claimed = claimed_items(&items, &project, &workhorse, None, w.now);
    assert_eq!(claimed, std::slice::from_ref(&s4), "what it holds is what it claimed");

    let lineage = lineage_of(&items, &project, &claimed, vec!["thr_hive".into()]);
    assert_eq!(lineage.parents, ["thr_hive"]);
    assert_eq!(lineage.waited_on, [s3.clone(), s2.clone(), s1.clone()], "back through every closed step, nearest first");
    let mut kin = vec![s1.clone(), s2.clone(), s3.clone()];
    kin.sort();
    assert_eq!(lineage.closed_kin, kin, "closed work under its outcome alone: never open work, another outcome's or none's");
    assert!(!lineage.closed_kin.contains(&parallel) && !lineage.closed_kin.contains(&elsewhere) && !lineage.closed_kin.contains(&loose));

    // Step 1's push moves on for Step 4 (with a commit built on it); the
    // open parallel line's never.
    let pushed_for = |item: &str| PushRecord {
        id: "ghp_1".into(),
        project: project.to_string(),
        thread: "thr_step1".into(),
        parent: None,
        item: Some(item.to_owned()),
        handoff: "gho_1".into(),
        repo: "https://github.com/o/r".into(),
        remote_ref: "refs/heads/wip/alpha-search-route".into(),
        old: None,
        new: "1".repeat(40),
        at: 1,
        any_branch: Some(false),
        pusher_seen: true,
        item_seen: true,
    };
    assert_eq!(continuation(&pushed_for(&s1), workhorse.as_str(), &claimed, &lineage), Continuation::IfBuiltOn);
    assert_eq!(continuation(&pushed_for(&parallel), workhorse.as_str(), &claimed, &lineage), Continuation::No, "an open item of the same outcome");
    assert_eq!(continuation(&pushed_for(&elsewhere), workhorse.as_str(), &claimed, &lineage), Continuation::No, "a closed item of another outcome");

    // A standalone follow-up (no waits) under the outcome: Step 1's closed
    // item only with a commit built on its push; another's, never.
    let follow_up = file_for_agents(&mut w, Some(&search), "A follow-up fix the Hive filed later", &[]);
    let items = w.store.all::<pill_proto::Item>().unwrap();
    let lineage = lineage_of(&items, &project, std::slice::from_ref(&follow_up), Vec::new());
    assert!(lineage.waited_on.is_empty());
    assert_eq!(continuation(&pushed_for(&s1), "thr_f", std::slice::from_ref(&follow_up), &lineage), Continuation::IfBuiltOn);
    assert_eq!(continuation(&pushed_for(&parallel), "thr_f", std::slice::from_ref(&follow_up), &lineage), Continuation::No);
    // Holding work under no outcome ties it to no closed work at all.
    let unfiled = file_for_agents(&mut w, None, "Unfiled work", &[]);
    let items = w.store.all::<pill_proto::Item>().unwrap();
    let lineage = lineage_of(&items, &project, std::slice::from_ref(&unfiled), Vec::new());
    assert!(lineage.closed_kin.is_empty() && lineage.waited_on.is_empty(), "{lineage:?}");
    // Another project's items are never followed.
    let elsewhere_project: ProjectId = "prj_01JD0000000000000000000099".parse().unwrap();
    assert_eq!(lineage_of(&items, &elsewhere_project, &claimed, Vec::new()), Lineage::default());
}

fn item_id(n: u32) -> pill_proto::ItemId {
    pill_proto::ItemId::parse(&format!("itm_01JD{n:022}")).unwrap()
}

fn outcome_id(n: u32) -> pill_proto::OutcomeId {
    pill_proto::OutcomeId::parse(&format!("out_01JD{n:022}")).unwrap()
}

/// An item cut from `base`: its own id, outcome, state and waits on items
/// (resolved, as once what they wait on closed).
fn kin_item(base: &pill_proto::Item, n: u32, outcome: Option<u32>, state: pill_proto::ItemState, waits: &[u32]) -> pill_proto::Item {
    let mut item = base.clone();
    item.id = item_id(n);
    item.outcome = outcome.map(outcome_id);
    item.state = state;
    item.claim = None;
    item.waits_on = waits.iter().map(|on| serde_json::from_value(json!({ "on": { "kind": "item", "item": item_id(*on) }, "resolved": { "at": 1, "how": "closed" } })).unwrap()).collect();
    item
}

#[test]
fn waits_are_followed_at_most_sixteen_steps_and_sixty_four_items_through_any_ring() {
    use pill_proto::ItemState::{Closed, Open};
    let mut w = world();
    let project = world_project(&w);
    let base_id = file_for_agents(&mut w, None, "A stand-in", &[]);
    let base = w.store.find::<pill_proto::Item>(&base_id).unwrap().unwrap();
    let ids = |range: std::ops::RangeInclusive<u32>| range.map(|n| item_id(n).to_string()).collect::<Vec<_>>();

    // A ring: 1 waits on 2, 2 on 3, 3 on 1 and on itself. Each once, no end.
    let ring = vec![kin_item(&base, 1, None, Open, &[2]), kin_item(&base, 2, None, Closed, &[3]), kin_item(&base, 3, None, Closed, &[1, 3])];
    let lineage = lineage_of(&ring, &project, &[item_id(1).to_string()], Vec::new());
    assert_eq!(lineage.waited_on, ids(2..=3), "a ring is walked once");

    // A chain of 30: 100 waits on 101, 101 on 102, ... Sixteen steps alone.
    let chain: Vec<_> = (100..130).map(|n| kin_item(&base, n, None, Closed, &[n + 1])).chain([kin_item(&base, 130, None, Closed, &[])]).collect();
    let lineage = lineage_of(&chain, &project, &[item_id(100).to_string()], Vec::new());
    assert_eq!(lineage.waited_on, ids(101..=116), "{} steps at most", WAITS_DEPTH_MOST);

    // One item waiting on 100 others (each on one more): 64 items at most.
    let mut wide: Vec<_> = vec![kin_item(&base, 200, Some(1), Open, &(201..=300).collect::<Vec<_>>())];
    wide.extend((201..=300).map(|n| kin_item(&base, n, Some(1), Closed, &[n + 1000])));
    wide.extend((1201..=1300).map(|n| kin_item(&base, n, Some(2), Closed, &[])));
    let lineage = lineage_of(&wide, &project, &[item_id(200).to_string()], Vec::new());
    assert_eq!(lineage.waited_on.len(), WAITS_ITEMS_MOST);
    assert_eq!(lineage.waited_on, ids(201..=264), "the nearest first");
    // Its closed kin: its own outcome's (1), never the other's (2).
    assert_eq!(lineage.closed_kin, ids(201..=300));

    // An open item on the way is walked through, never granted: 500 waits
    // on 501 (open), on 502 (closed), on 503 (open).
    let through = vec![kin_item(&base, 500, None, Open, &[501]), kin_item(&base, 501, None, Open, &[502]), kin_item(&base, 502, None, Closed, &[503]), kin_item(&base, 503, None, Open, &[])];
    let lineage = lineage_of(&through, &project, &[item_id(500).to_string()], Vec::new());
    assert_eq!(lineage.waited_on, ids(502..=502), "the closed one past an open one, never an open one");

    // A wait on an item of no project the caller is in counts for nothing.
    let mut stray = kin_item(&base, 401, Some(1), Closed, &[]);
    stray.project = Some("prj_01JD0000000000000000000099".parse().unwrap());
    let items = vec![kin_item(&base, 400, Some(1), Open, &[401]), stray];
    let lineage = lineage_of(&items, &project, &[item_id(400).to_string()], Vec::new());
    assert!(lineage.waited_on.is_empty() && lineage.closed_kin.is_empty(), "{lineage:?}");
}

#[tokio::test]
async fn a_closed_items_follow_up_moves_its_wip_branch_on_only_with_a_commit_built_on_its_push() {
    use pill_proto::ItemState::{Closed, Open};
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    // Step 1's checkout, and an unrelated one forked from main.
    let (a, b) = (work.join("a"), work.join("b"));
    for at in [&a, &b] {
        sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), at.to_str().unwrap()]);
    }
    sh(&a, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    sh(&b, &["checkout", "-q", "-b", "feat/x"]);
    let d1 = commit(&b, "y.txt", "y\n", "D1");

    let hive = thread_n(30);
    let (step1, follow, step5, helper, sibling, forked) = (thread_n(31), thread_n(32), thread_n(33), thread_n(34), thread_n(35), thread_n(36));
    let mut repos = HashMap::new();
    for t in [&step1, &follow, &step5, &helper, &sibling] {
        repos.insert(t.clone(), a.clone());
    }
    repos.insert(forked.clone(), b.clone());
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());

    // The record's items: Step 1 (1) under outcome 1; the follow-up (4)
    // the Hive filed under it later, with no waits; Step 5 (5) waiting on
    // the follow-up, under no outcome (tied by its wait alone); a parallel
    // line (6) under the same outcome.
    let mut w = world();
    let project = world_project(&w);
    let base_id = file_for_agents(&mut w, None, "A stand-in", &[]);
    let base = w.store.find::<pill_proto::Item>(&base_id).unwrap().unwrap();
    let id = |n: u32| item_id(n).to_string();
    let items = |step1: pill_proto::ItemState, follow_outcome: Option<u32>, follow: pill_proto::ItemState| {
        vec![
            kin_item(&base, 1, Some(1), step1, &[]),
            kin_item(&base, 4, follow_outcome, follow, &[]),
            kin_item(&base, 5, None, Open, &[4]),
            kin_item(&base, 6, Some(1), Open, &[]),
        ]
    };
    let flow = |thread: &ThreadId, parent: Option<ThreadId>, claimed: &[String], lineage: Lineage, now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: thread.clone(),
        policy: PushPolicy::WipOnly,
        parent,
        claimed_items: claimed.to_vec(),
        own_claimed_items: Vec::new(),
        lineage,
        capped: None,
        now,
        node: &node,
        remotes: &origin,
    };
    let tied = |items: &[pill_proto::Item], claimed: &[String], parents: Vec<String>| lineage_of(items, &project, claimed, parents);
    let to_x = |handoff: &str| json!({ "handoff": handoff, "remote_branch": "wip/feat-x" });
    let tip = || sh(&bare, &["rev-parse", "refs/heads/wip/feat-x"]);

    // Step 1 pushes wip/feat-x for its item.
    let s1 = [id(1)];
    publish_with(&flow(&step1, Some(hive.clone()), &s1, Lineage::default(), 1), &json!({}), "gho_1".into()).await.unwrap();
    push_with(&flow(&step1, Some(hive.clone()), &s1, Lineage::default(), 2), &to_x("gho_1"), "ghp_1".into()).await.unwrap();
    assert_eq!(tip(), c1);

    // The follow-up builds C2 on it and publishes, for its own item.
    let c2 = commit(&a, "x.txt", "x\ny\n", "C2");
    let f = [id(4)];
    publish_with(&flow(&follow, None, &f, Lineage::default(), 3), &json!({}), "gho_2".into()).await.unwrap();
    // Step 1 still open, though the outcome is the same: refused.
    let why = push_with(&flow(&follow, None, &f, tied(&items(Open, Some(1), Open), &f, Vec::new()), 4), &to_x("gho_2"), "ghp_n1".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "an open Step 1: {why}");
    // Step 1 closed, but the follow-up is another outcome's, or none's: refused.
    for outcome in [Some(2), None] {
        let why = push_with(&flow(&follow, None, &f, tied(&items(Closed, outcome, Open), &f, Vec::new()), 5), &to_x("gho_2"), "ghp_n2".into()).await.unwrap_err();
        assert!(why.contains("another line of work"), "{outcome:?}: {why}");
    }
    assert_eq!(tip(), c1, "origin as it was");

    // A commit forked from main, not built on Step 1's push, with the
    // branch gone from origin (so no fast-forward check could catch it):
    // refused in the cache, nothing pushed, the ledger as it was.
    let d = [id(4)];
    publish_with(&flow(&forked, None, &d, Lineage::default(), 6), &json!({}), "gho_3".into()).await.unwrap();
    sh(&bare, &["update-ref", "-d", "refs/heads/wip/feat-x"]);
    let why = push_with(&flow(&forked, None, &d, tied(&items(Closed, Some(1), Open), &d, Vec::new()), 7), &to_x("gho_3"), "ghp_n3".into()).await.unwrap_err();
    assert!(why.contains("another line of work") && why.contains(&format!("(not built on {})", &c1[..12])), "not built on it: {why}");
    assert!(std::process::Command::new("git").args(["-C", bare.to_str().unwrap(), "rev-parse", "--verify", "--quiet", "refs/heads/wip/feat-x"]).output().unwrap().stdout.is_empty(), "nothing pushed");
    let repo = store.list(project.as_str(), &Filter { limit: 1, ..Filter::default() }, 100).unwrap()[0].repo.clone();
    assert_eq!(store.last_push(project.as_str(), &repo, "refs/heads/wip/feat-x").unwrap().unwrap().id, "ghp_1");
    assert_ne!(d1, c1);
    sh(&bare, &["update-ref", "refs/heads/wip/feat-x", &c1]);

    // Step 1 closed, the follow-up under its outcome, C2 built on C1: moved on.
    let moved = push_with(&flow(&follow, None, &f, tied(&items(Closed, Some(1), Open), &f, Vec::new()), 8), &to_x("gho_2"), "ghp_2".into()).await.unwrap();
    assert_eq!((moved["old"].as_str(), moved["new"].as_str(), moved["pushed"].as_bool()), (Some(c1.as_str()), Some(c2.as_str()), Some(true)));
    let last = store.last_push(project.as_str(), &repo, "refs/heads/wip/feat-x").unwrap().unwrap();
    assert_eq!((last.thread.as_str(), last.item.as_deref()), (follow.as_str(), Some(id(4).as_str())), "stamped with the item it holds, never Step 1's");

    // Step 5, whose item waits on the follow-up's: refused while that is
    // still open, though it is built on its push.
    let c3 = commit(&a, "x.txt", "x\ny\nz\n", "C3");
    let s5 = [id(5)];
    publish_with(&flow(&step5, None, &s5, Lineage::default(), 9), &json!({}), "gho_4".into()).await.unwrap();
    let open = tied(&items(Closed, Some(1), Open), &s5, Vec::new());
    assert!(open.waited_on.is_empty(), "an open item waited on grants nothing: {open:?}");
    let why = push_with(&flow(&step5, None, &s5, open, 10), &to_x("gho_4"), "ghp_n4".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "the follow-up still open: {why}");
    assert_eq!(tip(), c2, "origin as it was");

    // The follow-up closed, a commit not built on its push (forked from
    // main), the branch gone from origin: refused in the cache, nothing
    // pushed, the ledger as it was.
    let closed = tied(&items(Closed, Some(1), Closed), &s5, Vec::new());
    assert_eq!(closed.waited_on, [id(4)]);
    sh(&bare, &["update-ref", "-d", "refs/heads/wip/feat-x"]);
    let why = push_with(&flow(&forked, None, &s5, closed.clone(), 11), &to_x("gho_3"), "ghp_n6".into()).await.unwrap_err();
    assert!(why.contains("another line of work") && why.contains(&format!("(not built on {})", &c2[..12])), "not built on the follow-up's push: {why}");
    assert!(std::process::Command::new("git").args(["-C", bare.to_str().unwrap(), "rev-parse", "--verify", "--quiet", "refs/heads/wip/feat-x"]).output().unwrap().stdout.is_empty(), "nothing pushed");
    assert_eq!(store.last_push(project.as_str(), &repo, "refs/heads/wip/feat-x").unwrap().unwrap().id, "ghp_2");
    sh(&bare, &["update-ref", "refs/heads/wip/feat-x", &c2]);

    // The follow-up closed, C3 built on its push: moved on.
    push_with(&flow(&step5, None, &s5, closed, 12), &to_x("gho_4"), "ghp_4".into()).await.unwrap();
    assert_eq!(tip(), c3);

    // A sibling the same Hive started, holding the parallel open line: refused.
    let c4 = commit(&a, "x.txt", "x\ny\nz\nw\n", "C4");
    let p = [id(6)];
    publish_with(&flow(&sibling, Some(hive.clone()), &p, Lineage::default(), 13), &json!({}), "gho_5".into()).await.unwrap();
    let why = push_with(&flow(&sibling, Some(hive.clone()), &p, tied(&items(Closed, Some(1), Closed), &p, vec![hive.to_string()]), 14), &to_x("gho_5"), "ghp_n5".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "a sibling: {why}");
    assert_eq!(tip(), c3);

    // A helper of Step 5 (its origin the hub's, its parent Step 5),
    // holding nothing: moved on.
    let none: &[String] = &[];
    publish_with(&flow(&helper, None, none, Lineage::default(), 15), &json!({}), "gho_6".into()).await.unwrap();
    push_with(&flow(&helper, None, none, tied(&items(Closed, Some(1), Closed), none, vec![step5.to_string()]), 16), &to_x("gho_6"), "ghp_6".into()).await.unwrap();
    assert_eq!(tip(), c4);
    let last = store.last_push(project.as_str(), &repo, "refs/heads/wip/feat-x").unwrap().unwrap();
    assert_eq!((last.parent.as_deref(), last.item.as_deref()), (Some(step5.as_str()), None), "its starter kept; no item it does not hold");
}

#[tokio::test]
async fn a_relay_holding_no_claim_keeps_its_branchs_item_so_a_takeover_under_its_outcome_moves_it_on() {
    use pill_proto::ItemState::{Closed, Open};
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let a = work.join("a");
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), a.to_str().unwrap()]);
    sh(&a, &["checkout", "-q", "-b", "docs/x"]);
    let c1 = commit(&a, "x.txt", "x\n", "C1");

    // Step 1 (item 1), the fix round (item 4) whose thread could not push,
    // the takeover (item 6) under the same outcome, and a stranger (item 7)
    // under another outcome.
    let (step1, fixer, takeover, stranger) = (thread_n(41), thread_n(42), thread_n(43), thread_n(44));
    let mut repos = HashMap::new();
    for t in [&step1, &fixer, &takeover, &stranger] {
        repos.insert(t.clone(), a.clone());
    }
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let mut w = world();
    let project = world_project(&w);
    let base_id = file_for_agents(&mut w, None, "A stand-in", &[]);
    let base = w.store.find::<pill_proto::Item>(&base_id).unwrap().unwrap();
    let id = |n: u32| item_id(n).to_string();
    let items = vec![kin_item(&base, 1, Some(1), Closed, &[]), kin_item(&base, 4, Some(1), Closed, &[]), kin_item(&base, 6, Some(1), Open, &[]), kin_item(&base, 7, Some(2), Open, &[])];
    let flow = |thread: &ThreadId, claimed: &[String], now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: thread.clone(),
        policy: PushPolicy::WipOnly,
        parent: None,
        claimed_items: claimed.to_vec(),
        own_claimed_items: Vec::new(),
        lineage: lineage_of(&items, &project, claimed, Vec::new()),
        capped: None,
        now,
        node: &node,
        remotes: &origin,
    };
    let to_x = |handoff: &str| json!({ "handoff": handoff, "remote_branch": "docs/x" });
    let tip = || sh(&bare, &["rev-parse", "refs/heads/docs/x"]);
    let none: &[String] = &[];

    // Step 1 makes docs/x for its item.
    publish_with(&flow(&step1, &[id(1)], 1), &json!({}), "gho_1".into()).await.unwrap();
    push_with(&flow(&step1, &[id(1)], 2), &to_x("gho_1"), "ghp_1".into()).await.unwrap();
    assert_eq!(tip(), c1);
    let repo = store.list(project.as_str(), &Filter { limit: 1, ..Filter::default() }, 100).unwrap()[0].repo.clone();
    let last = || store.last_push(project.as_str(), &repo, "refs/heads/docs/x").unwrap().unwrap();

    // Its item closed, Step 1 relays the fix round's C2 holding no claim:
    // its own line, and the push keeps item 1, never none.
    let c2 = commit(&a, "x.txt", "x\ny\n", "C2");
    publish_with(&flow(&fixer, &[id(4)], 3), &json!({}), "gho_2".into()).await.unwrap();
    push_with(&flow(&step1, none, 4), &to_x("gho_2"), "ghp_2".into()).await.unwrap();
    assert_eq!(tip(), c2);
    assert_eq!((last().thread.as_str(), last().item.as_deref()), (step1.as_str(), Some(id(1).as_str())), "the relay keeps its own last push's item");

    // A stranger under another outcome: still another line of work.
    let c3 = commit(&a, "x.txt", "x\ny\nz\n", "C3");
    publish_with(&flow(&takeover, &[id(6)], 5), &json!({}), "gho_3".into()).await.unwrap();
    let why = push_with(&flow(&stranger, &[id(7)], 6), &to_x("gho_3"), "ghp_n1".into()).await.unwrap_err();
    assert!(why.contains("another line of work") && why.contains("have the Hive push it"), "{why}");
    assert_eq!(tip(), c2, "origin as it was");

    // The takeover under item 1's outcome, built on the relay's push: moved
    // on, stamped with the item it holds.
    let moved = push_with(&flow(&takeover, &[id(6)], 7), &to_x("gho_3"), "ghp_3".into()).await.unwrap();
    assert_eq!((moved["old"].as_str(), moved["new"].as_str(), moved["pushed"].as_bool()), (Some(c2.as_str()), Some(c3.as_str()), Some(true)));
    assert_eq!(last().item.as_deref(), Some(id(6).as_str()));

    // Step 1 relaying again holds no claim, but the last push is the
    // takeover's, not its own: no item kept, and refused as another line.
    commit(&a, "x.txt", "x\ny\nz\nw\n", "C4");
    publish_with(&flow(&fixer, &[id(4)], 8), &json!({}), "gho_4".into()).await.unwrap();
    let why = push_with(&flow(&step1, none, 9), &to_x("gho_4"), "ghp_n2".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "{why}");
    assert_eq!((tip(), last().id), (c3, "ghp_3".to_owned()));
}

/// What a push by a thread holding no claim keeps of the item its own last
/// push of the branch was for: that item while it moves on or replaces the
/// branch, whatever item the handoff names; none once the branch is made
/// again (deleted through Pill, or pruned outside it), nor for the uncapped
/// Hive. A follow-up of the item kept still moves the branch on only with a
/// commit built on the relay's push.
#[tokio::test]
async fn a_relay_keeps_its_branchs_item_only_while_it_moves_that_branch_on_and_never_for_the_hive() {
    let tmp = Tmp::new();
    let (bare, dev, a, b0) = lease_world(&tmp);
    let (relay, fixer, takeover, hive) = (thread_n(45), thread_n(46), thread_n(47), thread_n(48));
    let repos: HashMap<ThreadId, PathBuf> = [&relay, &fixer, &takeover, &hive].into_iter().map(|t| (t.clone(), a.clone())).collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let id = |n: u32| item_id(n).to_string();
    let none: &[String] = &[];
    let flow = |thread: &ThreadId, claimed: &[String], now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: thread.clone(),
        policy: if *thread == hive { PushPolicy::AnyBranch } else { PushPolicy::WipOnly },
        parent: None,
        claimed_items: claimed.to_vec(),
        own_claimed_items: Vec::new(),
        // Item 1 closed, under the outcome of the takeover's item 6.
        lineage: Lineage { closed_kin: if *thread == takeover { vec![id(1)] } else { Vec::new() }, ..Lineage::default() },
        capped: None,
        now,
        node: &node,
        remotes: &origin,
    };
    let to = |handoff: &str, branch: &str| json!({ "handoff": handoff, "remote_branch": branch });
    let replace = |handoff: &str, branch: &str, lease: &str| json!({ "handoff": handoff, "remote_branch": branch, "force_with_lease": lease });

    // C1, C2 built on it for the fixer's own item 4, and D1, forked from
    // main, for the takeover's item 6.
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    publish_with(&flow(&relay, &[id(1)], 1), &json!({}), "gho_c1".into()).await.unwrap();
    let c2 = commit(&a, "x.txt", "x\ny\n", "C2");
    let fixed = publish_with(&flow(&fixer, &[id(4)], 2), &json!({}), "gho_c2".into()).await.unwrap();
    assert_eq!(fixed["item"].as_str(), Some(id(4).as_str()));
    sh(&a, &["checkout", "-q", "-b", "forked", &b0]);
    let d1 = commit(&a, "d.txt", "d\n", "D1");
    publish_with(&flow(&takeover, &[id(6)], 3), &json!({}), "gho_d1".into()).await.unwrap();
    let repo = store.list(project.as_str(), &Filter { limit: 1, ..Filter::default() }, 100).unwrap()[0].repo.clone();
    let last = |branch: &str| store.last_push(project.as_str(), &repo, &format!("refs/heads/{branch}")).unwrap().unwrap();

    // The relay makes docs/x for item 1, then moves it on holding nothing:
    // item 1 kept, never the handoff's item 4 it does not hold.
    push_with(&flow(&relay, &[id(1)], 4), &to("gho_c1", "docs/x"), "ghp_1".into()).await.unwrap();
    push_with(&flow(&relay, none, 5), &to("gho_c2", "docs/x"), "ghp_2".into()).await.unwrap();
    assert_eq!((last("docs/x").id.as_str(), last("docs/x").item.as_deref()), ("ghp_2", Some(id(1).as_str())), "its own last push's item, not the handoff's");

    // The takeover, on a commit not built on the relay's push: refused, on
    // its line already, so no tie to a pull request is named.
    let another = format!("docs/x was pushed by thread {}, another line of work: push to a wip/<slug> of your own, or have the Hive push it", relay.as_str());
    let why = push_with(&flow(&takeover, &[id(6)], 6), &to("gho_d1", "docs/x"), "ghp_n".into()).await.unwrap_err();
    assert_eq!(why, format!("{another} (not built on {})", &c2[..12]));
    let why = push_with(&flow(&takeover, &[id(6)], 6), &replace("gho_d1", "docs/x", &c1), "ghp_n".into()).await.unwrap_err();
    assert_eq!(why, format!("{another}; a follow-up replaces or deletes it only leased at its last push through Pill (the full commit of {})", &c2[..12]));
    assert_eq!((on_origin(&bare, "docs/x"), last("docs/x").id), (Some(c2.clone()), "ghp_2".to_owned()), "nothing pushed or kept");

    // The relay replaces it, holding nothing: item 1 kept.
    let replaced = push_with(&flow(&relay, none, 7), &replace("gho_d1", "docs/x", &c2), "ghp_3".into()).await.unwrap();
    assert_eq!((replaced["forced"].as_bool(), on_origin(&bare, "docs/x").as_deref()), (Some(true), Some(d1.as_str())));
    assert_eq!((last("docs/x").id.as_str(), last("docs/x").item.as_deref()), ("ghp_3", Some(id(1).as_str())), "a replace keeps it too");

    // Pruned outside Pill, not yet kept as deleted: the relay makes it
    // again, a fresh branch for no item.
    sh(&dev, &["push", "-q", "origin", ":refs/heads/docs/x"]);
    assert_eq!(last("docs/x").new, d1, "still live in the ledger");
    let made = push_with(&flow(&relay, none, 8), &to("gho_c1", "docs/x"), "ghp_4".into()).await.unwrap();
    assert_eq!((made["old"].clone(), made["pushed"].as_bool()), (Value::Null, Some(true)));
    assert_eq!((last("docs/x").id.as_str(), last("docs/x").item), ("ghp_4", None), "made again: for no item");

    // Deleted through Pill by the relay, item 1 held, then made again
    // outside it: the relay moves that one on for no item either.
    push_with(&flow(&relay, &[id(1)], 9), &to("gho_c1", "wip/y"), "ghp_5".into()).await.unwrap();
    delete_with(&flow(&relay, &[id(1)], 10), &json!({ "remote_branch": "wip/y" }), "ghd_1".into()).await.unwrap();
    assert_eq!((last("wip/y").thread.as_str(), last("wip/y").new.as_str()), (relay.as_str(), ZERO_OID));
    sh(&a, &["push", "-q", "origin", &format!("{c1}:refs/heads/wip/y")]);
    let moved = push_with(&flow(&relay, none, 11), &to("gho_c2", "wip/y"), "ghp_6".into()).await.unwrap();
    assert_eq!(moved["old"].as_str(), Some(c1.as_str()));
    assert_eq!((last("wip/y").id.as_str(), last("wip/y").item), ("ghp_6", None), "after a deletion: for no item");

    // The uncapped Hive, one push made while it held item 9: its next,
    // holding nothing, is for none.
    push_with(&flow(&hive, &[id(9)], 12), &to("gho_c1", "wip/h"), "ghp_7".into()).await.unwrap();
    assert_eq!((last("wip/h").item.as_deref(), last("wip/h").any_branch), (Some(id(9).as_str()), Some(true)));
    push_with(&flow(&hive, none, 13), &to("gho_c2", "wip/h"), "ghp_8".into()).await.unwrap();
    assert_eq!((last("wip/h").id.as_str(), last("wip/h").item, last("wip/h").any_branch), ("ghp_8", None, Some(true)), "never the Hive's");
}

/// A thread the hub starts in the world's project as a workhorse: its
/// origin the hub's, and `parent` its parent, if any.
fn hub_started(w: &mut World, title: &str, parent: Option<(&ThreadId, pill_proto::ParentAs)>) -> ThreadId {
    let project = world_project(w);
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "project": project, "title": title, "role": w.workhorse_role, "origin": { "kind": "hub", "why": "dispatched" } })).unwrap();
    create.parent = parent.map(|(thread, parent_as)| pill_proto::ThreadParent { thread: thread.clone(), parent_as });
    match w.apply(Actor::Hub, pill_proto::Command::ThreadCreate(create)) {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

fn caller_of(w: &World, thread: &ThreadId, with_lineage: bool) -> Caller {
    caller_from_store(&w.store, thread, w.now, with_lineage).unwrap().unwrap()
}

#[test]
fn the_record_reads_a_hub_started_handoff_or_helper_of_step_one_as_its_line_and_a_sibling_never() {
    let mut w = world();
    let project = world_project(&w);
    // Step 1, a workhorse the Hive started, holds its item (still open).
    let (hive, step1) = (w.hive.clone(), w.workhorse.clone());
    let s1 = file_for_agents(&mut w, None, "Step 1: build the search route", &[]);
    record_command(&mut w, "item.claim", json!({ "item": s1, "thread": step1, "lease": 3_600_000 }));
    let prior = PushRecord {
        id: "ghp_1".into(),
        project: project.to_string(),
        thread: step1.to_string(),
        parent: Some(hive.to_string()),
        item: Some(s1.clone()),
        handoff: "gho_1".into(),
        repo: "https://github.com/o/r".into(),
        remote_ref: "refs/heads/wip/alpha-search-route".into(),
        old: None,
        new: "1".repeat(40),
        at: 1,
        any_branch: Some(false),
        pusher_seen: true,
        item_seen: true,
    };
    // Its handoff and its helper, each started by the hub, its parent Step 1.
    for (name, parent_as) in [("a handoff", pill_proto::ParentAs::Handoff), ("a helper", pill_proto::ParentAs::Helper)] {
        let thread = hub_started(&mut w, name, Some((&step1, parent_as)));
        assert!(matches!(w.row(&thread).origin, pill_proto::ThreadOrigin::Hub { .. }), "{name}: the hub's");
        let caller = caller_of(&w, &thread, true);
        assert_eq!((caller.project.clone(), caller.parent.clone()), (project.clone(), None), "{name}: started by no thread by origin");
        assert!(caller.claimed_items.is_empty(), "{name} holds nothing: {:?}", caller.claimed_items);
        assert_eq!(caller.lineage.parents, [step1.to_string()], "{name}");
        assert_eq!(continuation(&prior, thread.as_str(), &caller.claimed_items, &caller.lineage), Continuation::Yes, "{name} of Step 1");
        // Read for a push or a deletion alone: every other tool reads no
        // lineage.
        for tool in [PUSH, DELETE] {
            assert!(reads_lineage(tool), "{tool}");
            assert_eq!(caller_of(&w, &thread, reads_lineage(tool)).lineage.parents, [step1.to_string()], "{name}: {tool} reads its lineage");
        }
        for tool in [LIST, PUBLISH, FETCH] {
            assert!(!reads_lineage(tool), "{tool}");
            assert_eq!(caller_of(&w, &thread, reads_lineage(tool)).lineage, Lineage::default(), "{name}: {tool} reads no lineage");
        }
    }
    // A sibling the hub started on its own, or as the Hive's helper: never.
    let alone = hub_started(&mut w, "a sibling", None);
    let under_hive = hub_started(&mut w, "the Hive's helper", Some((&hive, pill_proto::ParentAs::Helper)));
    for (name, thread) in [("a sibling", &alone), ("the Hive's helper", &under_hive)] {
        let caller = caller_of(&w, thread, true);
        assert!(!caller.lineage.parents.contains(&step1.to_string()), "{name}: {:?}", caller.lineage);
        assert_eq!(continuation(&prior, thread.as_str(), &caller.claimed_items, &caller.lineage), Continuation::No, "{name}");
    }
    // A fork of Step 1 (`thread.fork`): a thread of its own, its parent
    // Step 1 as a fork, never Step 1's line.
    let fork: ThreadId = match record_command(&mut w, "thread.fork", json!({ "thread": step1 })) {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    assert_eq!(w.row(&fork).parent.map(|p| (p.thread, p.parent_as)), Some((step1.clone(), pill_proto::ParentAs::Fork)));
    let caller = caller_of(&w, &fork, true);
    assert!(caller.lineage.parents.is_empty(), "a fork has no parent for its line: {:?}", caller.lineage);
    assert_eq!(continuation(&prior, fork.as_str(), &caller.claimed_items, &caller.lineage), Continuation::No, "a fork of Step 1");
}

#[test]
fn a_child_of_a_claim_holding_thread_never_inherits_its_waits_or_its_outcomes_closed_work() {
    let mut w = world();
    let project = world_project(&w);
    let outcome = match record_command(&mut w, "outcome.create", json!({ "project": project, "title": "Search route" })) {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    // Step 1 and Step 2 closed; Step 4 (waiting on Step 2) claimed by a
    // workhorse; a helper of that workhorse holding nothing itself.
    let s1 = file_for_agents(&mut w, Some(&outcome), "Step 1: build the search route", &[]);
    let s2 = file_for_agents(&mut w, Some(&outcome), "Step 2: review the search route", &[&s1]);
    let s4 = file_for_agents(&mut w, Some(&outcome), "Step 4: fix the search route", &[&s2]);
    for item in [&s1, &s2] {
        close(&mut w, item);
    }
    let (step4, workhorse_role) = (w.workhorse.clone(), w.workhorse_role.clone());
    record_command(&mut w, "item.claim", json!({ "item": s4, "thread": step4, "lease": 3_600_000 }));
    let child = w.helper_of(&step4, &workhorse_role);

    let own = caller_of(&w, &step4, true);
    assert_eq!(own.claimed_items, std::slice::from_ref(&s4));
    assert_eq!(own.lineage.waited_on, [s2.clone(), s1.clone()], "its own item's closed waits");
    let mut kin = vec![s1.clone(), s2.clone()];
    kin.sort();
    assert_eq!(own.lineage.closed_kin, kin, "its own item's outcome's closed work");

    let caller = caller_of(&w, &child, true);
    assert_eq!(caller.parent.as_ref(), Some(&step4), "started by Step 4");
    assert_eq!(caller.claimed_items, std::slice::from_ref(&s4), "what it may say it works on: its starter's, as before");
    assert_eq!(caller.lineage.parents, [step4.to_string()], "its starter, for its starter's own pushes");
    assert!(caller.lineage.waited_on.is_empty() && caller.lineage.closed_kin.is_empty(), "never its starter's waits or outcomes: {:?}", caller.lineage);

    // Step 1's push: Step 4 moves it on with a commit built on it; its
    // child never. Step 4's own push: the child moves it on.
    let pushed = |thread: &ThreadId, item: &str| PushRecord {
        id: "ghp_1".into(),
        project: project.to_string(),
        thread: thread.to_string(),
        parent: None,
        item: Some(item.to_owned()),
        handoff: "gho_1".into(),
        repo: "https://github.com/o/r".into(),
        remote_ref: "refs/heads/wip/alpha-search-route".into(),
        old: None,
        new: "1".repeat(40),
        at: 1,
        any_branch: Some(false),
        pusher_seen: true,
        item_seen: true,
    };
    let step1 = thread_n(41);
    assert_eq!(continuation(&pushed(&step1, &s1), step4.as_str(), &own.claimed_items, &own.lineage), Continuation::IfBuiltOn);
    assert_eq!(continuation(&pushed(&step1, &s1), child.as_str(), &caller.claimed_items, &caller.lineage), Continuation::No, "the child of Step 4");
    assert_eq!(continuation(&pushed(&step4, &s4), child.as_str(), &caller.claimed_items, &caller.lineage), Continuation::Yes, "its starter's own push");
}

/// The claims a caller holds (its own and its starter's) are read through
/// the `claim_thread` index (`open_items_claimed_by`): the same set as
/// filtering every item of the workspace, with its lineage read or not,
/// and never another thread's claim, a closed item's or a lapsed lease.
#[test]
fn a_callers_claims_read_through_the_index_are_what_a_scan_of_every_item_finds() {
    let mut w = world();
    let project = world_project(&w);
    let (hive, step4, stranger, workhorse_role) = (w.hive.clone(), w.workhorse.clone(), w.routine_run.clone(), w.workhorse_role.clone());
    let claim = |w: &mut World, item: &str, thread: &ThreadId, lease: i64| {
        record_command(w, "item.claim", json!({ "item": item, "thread": thread, "lease": lease }));
        let held = w.store.find::<pill_proto::Item>(item).unwrap().unwrap().claim.map(|c| c.thread);
        assert_eq!(held.as_ref(), Some(thread), "the premise: {item} claimed by {thread}");
    };
    let mine = file_for_agents(&mut w, None, "Mine", &[]);
    let also = file_for_agents(&mut w, None, "Also mine", &[]);
    let done = file_for_agents(&mut w, None, "Mine, then closed", &[]);
    let lapsing = file_for_agents(&mut w, None, "Mine, its lease lapsing", &[]);
    let hives = file_for_agents(&mut w, None, "The Hive's", &[]);
    let strangers = file_for_agents(&mut w, None, "A stranger's", &[]);
    for item in [&mine, &also, &done] {
        claim(&mut w, item, &step4, 3_600_000);
    }
    claim(&mut w, &lapsing, &step4, 600_000);
    claim(&mut w, &hives, &hive, 3_600_000);
    claim(&mut w, &strangers, &stranger, 3_600_000);
    close(&mut w, &done);
    let child = w.helper_of(&step4, &workhorse_role);
    let childs = file_for_agents(&mut w, None, "The child's own", &[]);
    claim(&mut w, &childs, &child, 3_600_000);
    for n in 0..12 {
        file_for_agents(&mut w, None, &format!("Unclaimed work {n}"), &[]);
    }
    // The shorter lease runs out; the record has not swept it yet.
    w.now += 1_200_000;

    // Step 4 was started by the Hive, its child by Step 4; the Hive and
    // the routine's run by no thread.
    let all = w.store.all::<pill_proto::Item>().unwrap();
    for (thread, parent) in [(&step4, Some(&hive)), (&child, Some(&step4)), (&hive, None), (&stranger, None)] {
        for with_lineage in [false, true] {
            let caller = caller_of(&w, thread, with_lineage);
            assert_eq!(caller.parent.as_ref(), parent, "the premise: {thread}'s starter");
            assert_eq!(caller.claimed_items, claimed_items(&all, &project, thread, parent, w.now), "{thread}, lineage {with_lineage}: the index and a scan of every item disagree");
            assert_eq!(caller.own_claimed_items, claimed_items(&all, &project, thread, None, w.now), "{thread}, lineage {with_lineage}: its own alone");
        }
    }
    let sorted = |mut ids: Vec<String>| {
        ids.sort();
        ids
    };
    assert_eq!(caller_of(&w, &step4, false).own_claimed_items, sorted(vec![mine.clone(), also.clone()]), "its own, never its starter's");
    assert_eq!(caller_of(&w, &child, false).own_claimed_items, std::slice::from_ref(&childs), "its own, never its starter's");
    assert_eq!(caller_of(&w, &step4, false).claimed_items, sorted(vec![mine.clone(), also.clone(), hives.clone()]), "its own open, live claims and its starter's");
    assert_eq!(caller_of(&w, &child, false).claimed_items, sorted(vec![mine, also, childs]), "its own and its starter's, never its starter's starter's");
    assert_eq!(caller_of(&w, &hive, false).claimed_items, [hives], "its own alone");
    assert_eq!(caller_of(&w, &stranger, false).claimed_items, [strangers], "another thread's claim is its own alone");
}

/// The project's repositories by their names: `pill-tech/pill` and its
/// router beside it.
#[test]
fn a_repository_is_named_by_its_address_or_path_and_never_guessed() {
    let urls = vec!["https://github.com/pill-tech/pill.git".to_owned(), "https://github.com/pill-tech/pill-router".to_owned()];
    let (pill, router) = ("https://github.com/pill-tech/pill", "https://github.com/pill-tech/pill-router");
    // None named: the only one, or refused naming them.
    assert_eq!(pick_repo(&urls[..1], None).as_deref(), Ok(pill));
    assert_eq!(pick_repo(&urls[..1], Some("  ")).as_deref(), Ok(pill));
    let why = pick_repo(&urls, None).unwrap_err();
    assert!(why.contains("2 repositories") && why.contains("pill-router") && why.contains("`repo`"), "{why}");
    assert!(pick_repo(&[], None).unwrap_err().contains("no repository"));
    // By address, any form; by path; by a part of it held alone.
    for (named, want) in [
        ("https://github.com/Pill-Tech/Pill.git", pill),
        ("git@github.com:pill-tech/pill-router.git", router),
        ("pill-tech/pill", pill),
        ("pill", pill),
        ("PILL-ROUTER", router),
        ("pill-tech/pill-router/", router),
        ("router", router),
    ] {
        assert_eq!(pick_repo(&urls, Some(named)).as_deref(), Ok(want), "{named}");
    }
    // More than one, or none: refused.
    let why = pick_repo(&urls, Some("pill-tech")).unwrap_err();
    assert!(why.contains("more than one"), "{why}");
    let why = pick_repo(&urls, Some("juno")).unwrap_err();
    assert!(why.contains("not one of this project's repositories"), "{why}");
}

#[test]
fn a_replace_or_a_deletion_is_never_of_a_protected_branch_whoever_calls() {
    for policy in [PushPolicy::WipOnly, PushPolicy::AnyBranch] {
        for what in ["force_with_lease", DELETE] {
            for branch in ["main", "Main", "master", "trunk", "develop", "gh-pages", "release", "release-1", "release/2.0", "refs/tags/v1", "tags/v1", "refs/heads/main", "+wip/feat-x", "+feat/x", "wip/main", "wip/a/b", "origin/wip/x", "--force"] {
                assert!(rewrite_target(policy, branch, what).is_err(), "{policy:?} {what} {branch}");
            }
            for (named, branch) in [("refs/heads/wip/feat-x", "wip/feat-x"), ("wip/feat-x", "wip/feat-x"), ("feat/x", "feat/x"), ("refs/heads/fix/y", "fix/y"), ("refs/heads/hotfix", "hotfix"), ("chore/z", "chore/z"), ("docs/a", "docs/a")] {
                assert_eq!(rewrite_target(policy, named, what).unwrap().branch, branch, "{policy:?} {what} {named}");
            }
        }
    }
    // A protected branch is refused saying so, the Hive's call too.
    let why = rewrite_target(PushPolicy::AnyBranch, "release/3", "force_with_lease").unwrap_err();
    assert!(why.contains("protected branch") && why.contains("the Hive's call too"), "{why}");
    // A bare name is the branch it says, whoever calls, never read as a
    // slug.
    for policy in [PushPolicy::WipOnly, PushPolicy::AnyBranch] {
        for what in ["force_with_lease", DELETE] {
            for bare in ["feat-x", "hotfix", "native-v1"] {
                assert_eq!(rewrite_target(policy, bare, what).unwrap(), PushTarget { branch: bare.into(), wip: None }, "{policy:?} {what} {bare}");
            }
            // A stray `wip` branch on origin may still be cleaned up (whose
            // it is, `owned_live` decides).
            assert_eq!(rewrite_target(policy, "wip", what).unwrap().branch, "wip", "{policy:?} {what}");
            // A bare slug that reads as a protected branch is refused
            // naming its wip branch, whoever calls...
            let why = rewrite_target(policy, "release-timing-guards", what).unwrap_err();
            assert!(why.contains("protected branch") && why.contains("the Hive's call too; for a wip branch, name `wip/release-timing-guards`"), "{policy:?} {what}: {why}");
            assert_eq!(rewrite_target(policy, "wip/release-timing-guards", what).unwrap().branch, "wip/release-timing-guards", "{policy:?} {what}");
            // ...and one that is no wip slug, or is named outright, without
            // a hint.
            for named in ["main", "release", "release-1", "release_v2", "refs/heads/release-timing-guards"] {
                let why = rewrite_target(policy, named, what).unwrap_err();
                assert!(why.contains("protected branch") && !why.contains("wip/"), "{policy:?} {what} {named}: {why}");
            }
        }
    }
    assert_eq!(rewrite_target(PushPolicy::Denied, "wip/feat-x", DELETE).unwrap_err(), DELETE_REFUSED);
    assert_eq!(rewrite_target(PushPolicy::Denied, "feat/x", "force_with_lease").unwrap_err(), PUSH_REFUSED);
    // A batch: 1 to 50 distinct names, each checked; a protected one
    // refuses it whole; leases per branch, named in the batch.
    let sha = "a".repeat(40);
    let ok = delete_targets(PushPolicy::AnyBranch, &json!({ "remote_branches": ["feat/a", "refs/heads/fix/b", "wip/c"], "expected_shas": { "fix/b": sha } })).unwrap();
    assert_eq!(ok.iter().map(|(t, l)| (t.branch.as_str(), l.as_deref())).collect::<Vec<_>>(), [("feat/a", None), ("fix/b", Some(sha.as_str())), ("wip/c", None)]);
    for bad in [
        json!({ "remote_branches": ["feat/a", "main"] }),
        json!({ "remote_branches": ["feat/a", "release/1"] }),
        json!({ "remote_branches": [] }),
        json!({ "remote_branches": (0..=DELETE_BATCH_MOST).map(|n| format!("feat/n{n}")).collect::<Vec<_>>() }),
        json!({ "remote_branches": ["feat/a", "refs/heads/feat/a"] }),
        json!({ "remote_branches": "feat/a" }),
        json!({ "remote_branches": [7] }),
        json!({ "remote_branches": ["feat/a"], "remote_branch": "feat/b" }),
        json!({ "remote_branches": ["feat/a"], "expected_sha": sha }),
        json!({ "remote_branches": ["feat/a"], "expected_shas": { "feat/b": sha } }),
        json!({ "remote_branches": ["feat/a"], "expected_shas": { "feat/a": ZERO_OID } }),
        json!({ "remote_branches": ["feat/a"], "expected_shas": ["x"] }),
        json!({ "remote_branch": "feat/a", "expected_shas": { "feat/a": sha } }),
        json!({}),
    ] {
        assert!(delete_targets(PushPolicy::AnyBranch, &bad).is_err(), "{bad}");
    }
    assert_eq!(delete_targets(PushPolicy::AnyBranch, &json!({ "remote_branches": (0..DELETE_BATCH_MOST).map(|n| format!("feat/n{n}")).collect::<Vec<_>>() })).unwrap().len(), DELETE_BATCH_MOST);
    // A worker's bare name in a batch is the branch it says; a protected
    // one refuses the batch whole, naming its wip branch.
    let ok = delete_targets(PushPolicy::WipOnly, &json!({ "remote_branches": ["feat/a", "bare"] })).unwrap();
    assert_eq!(ok.iter().map(|(t, _)| t.branch.as_str()).collect::<Vec<_>>(), ["feat/a", "bare"]);
    let why = delete_targets(PushPolicy::WipOnly, &json!({ "remote_branches": ["feat/a", "release-timing-guards"] })).unwrap_err();
    assert!(why.contains("protected branch") && why.contains("`wip/release-timing-guards`"), "{why}");
    // Two leases for one branch, however named: refused, never last-wins.
    let other = "b".repeat(40);
    for (a, b) in [("wip/c", "refs/heads/wip/c"), ("fix/b", "refs/heads/fix/b")] {
        let why = delete_targets(PushPolicy::AnyBranch, &json!({ "remote_branches": ["fix/b", "wip/c"], "expected_shas": { a: sha, b: other } })).unwrap_err();
        assert!(why.contains("twice"), "{a} {b}: {why}");
    }
    // A lease: a full 40-hex commit id, not zero, never a fallback.
    let sha = "a".repeat(40);
    assert_eq!(lease_arg(&json!({}), "expected_sha"), Ok(None));
    assert_eq!(lease_arg(&json!({ "expected_sha": null }), "expected_sha"), Ok(None));
    assert_eq!(lease_arg(&json!({ "expected_sha": format!(" {sha} ") }), "expected_sha"), Ok(Some(sha.clone())));
    for bad in [json!(""), json!("abc1234"), json!(ZERO_OID), json!(sha.to_uppercase()), json!(7), json!(true), json!([sha])] {
        assert!(lease_arg(&json!({ "force_with_lease": bad }), "force_with_lease").is_err(), "{bad}");
    }
}

/// An `expected_shas` key sent with its JSON quotes in it (`"docs/a-b"`, as
/// Antigravity sends one) leases the branch inside them; one that names no
/// branch of the batch, a protected one, no commit, or a branch leased
/// already is refused as the bare key is.
#[test]
fn a_batch_deletions_lease_key_in_json_quotes_names_the_branch_inside_them() {
    let (sha, other) = ("a".repeat(40), "b".repeat(40));
    let quoted = |name: &str| serde_json::to_string(name).unwrap();
    let leases = |branches: &[&str], shas: &[(&str, &str)]| {
        let shas: serde_json::Map<String, Value> = shas.iter().map(|(key, sha)| ((*key).to_owned(), json!(sha))).collect();
        delete_targets(PushPolicy::AnyBranch, &json!({ "remote_branches": branches, "expected_shas": shas })).map(|targets| targets.into_iter().map(|(target, lease)| (target.branch, lease)).collect::<Vec<_>>())
    };
    let leased = |branch: &str, sha: &str| (branch.to_owned(), Some(sha.to_owned()));

    // Every key quoted, as a call came, and the other names a key may be.
    let (main, native) = ("docs/old-outcomes-main", "docs/old-outcomes-native-v1");
    assert_eq!(leases(&[main, native], &[(&quoted(main), &sha), (&quoted(native), &other)]).unwrap(), [leased(main, &sha), leased(native, &other)]);
    for (branch, key) in [("docs/foo-bar", quoted("refs/heads/docs/foo-bar")), ("wip/c", quoted("wip/c")), ("wip/c", quoted("refs/heads/wip/c")), ("bare", quoted("bare")), ("feat/a", format!(" {} ", quoted("feat/a"))), ("feat/a", "\"feat\\/a\"".to_owned())] {
        assert_eq!(leases(&[branch], &[(&key, &sha)]).unwrap(), [leased(branch, &sha)], "{key}");
    }
    // One key quoted, one bare, one branch with no lease.
    assert_eq!(leases(&["feat/a", "feat/b", "feat/c"], &[(&quoted("feat/a"), &sha), ("feat/b", &other)]).unwrap(), [leased("feat/a", &sha), leased("feat/b", &other), ("feat/c".to_owned(), None)]);

    // A branch whose own name has the quotes is matched as written first.
    let literal = quoted("feat/a");
    assert_eq!(leases(&[&literal], &[(&literal, &sha)]).unwrap(), [leased(&literal, &sha)]);
    assert_eq!(leases(&["feat/a", &literal], &[("feat/a", &sha), (&literal, &other)]).unwrap(), [leased("feat/a", &sha), leased(&literal, &other)]);

    // Two leases for one branch, quoted or not: refused, never last-wins.
    for (a, b) in [("feat/a".to_owned(), quoted("feat/a")), ("feat/a".to_owned(), quoted("refs/heads/feat/a")), (quoted("feat/a"), quoted("refs/heads/feat/a"))] {
        let why = leases(&["feat/a"], &[(&a, &sha), (&b, &other)]).unwrap_err();
        assert!(why.contains("names `feat/a` twice"), "{a} {b}: {why}");
    }

    // Still refused: a branch the batch does not name (said without the
    // quotes), a protected one, a lease that is no commit, and quotes that
    // are no JSON string or hold no branch.
    let why = leases(&["feat/a"], &[(&quoted("feat/b"), &sha)]).unwrap_err();
    assert!(why.contains("names `feat/b`, which `remote_branches` does not"), "{why}");
    for name in ["main", "refs/heads/main", "release/1"] {
        let why = leases(&["feat/a"], &[(&quoted(name), &sha)]).unwrap_err();
        assert!(why.contains("protected branch"), "{name}: {why}");
    }
    for bad in [ZERO_OID, "abc1234", ""] {
        let why = leases(&["feat/a"], &[(&quoted("feat/a"), bad)]).unwrap_err();
        assert!(why.starts_with("`expected_shas`"), "{bad}: {why}");
    }
    for key in ["\"feat/a", "feat/a\"", "'feat/a'", "\"", "\"\"", "\"feat/a\"\"", &quoted(&quoted("feat/a"))] {
        assert!(leases(&["feat/a"], &[(key, &sha)]).is_err(), "{key}");
    }
}

/// Where `a` (cloned from `bare`, on `feat/x`) and `dev` (a full clone)
/// are, for the replace and delete tests: origin's main at B0.
fn lease_world(tmp: &Tmp) -> (PathBuf, PathBuf, PathBuf, String) {
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    let b0 = commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let a = work.join("a");
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), a.to_str().unwrap()]);
    sh(&a, &["checkout", "-q", "-b", "feat/x"]);
    (bare, dev, a, b0)
}

fn on_origin(bare: &Path, branch: &str) -> Option<String> {
    let out = std::process::Command::new("git").args(["-C", bare.to_str().unwrap(), "rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).output().unwrap();
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[tokio::test]
async fn a_worker_replaces_and_deletes_its_own_wip_branch_leased_and_no_one_elses() {
    let tmp = Tmp::new();
    let (bare, dev, a, b0) = lease_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let hive = thread_n(40);
    let (worker, stranger, sibling, child) = (thread_n(41), thread_n(42), thread_n(43), thread_n(44));
    let repos: HashMap<ThreadId, PathBuf> = [&hive, &worker, &stranger, &sibling, &child].into_iter().map(|t| (t.clone(), a.clone())).collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let item = "itm_01JD00000000000000000000TM".to_owned();
    let as_of = |thread: &ThreadId, policy: PushPolicy, parent: Option<ThreadId>, claimed: &[String], now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: thread.clone(),
        policy,
        parent,
        claimed_items: claimed.to_vec(),
        own_claimed_items: Vec::new(),
        lineage: Lineage::default(),
        capped: None,
        now,
        node: &node,
        remotes: &origin,
    };
    let holds = std::slice::from_ref(&item);
    let none: &[String] = &[];
    let w = |now: i64| as_of(&worker, PushPolicy::WipOnly, Some(hive.clone()), holds, now);
    let h = |now: i64| as_of(&hive, PushPolicy::AnyBranch, None, none, now);

    // The worker pushes wip/feat-x (C1), then rewrites it (C1').
    publish_with(&w(1), &json!({}), "gho_1".into()).await.unwrap();
    let pushed = push_with(&w(2), &json!({ "handoff": "gho_1", "remote_branch": "wip/feat-x" }), "ghp_1".into()).await.unwrap();
    assert_eq!((pushed["forced"].as_bool(), pushed["pushed"].as_bool()), (Some(false), Some(true)));
    sh(&a, &["commit", "-q", "--amend", "-m", "C1 rewritten"]);
    let c1r = sh(&a, &["rev-parse", "HEAD"]);
    publish_with(&w(3), &json!({}), "gho_2".into()).await.unwrap();
    let to_x = |lease: Value| json!({ "handoff": "gho_2", "remote_branch": "wip/feat-x", "force_with_lease": lease });
    // A fast-forward alone is refused.
    let why = push_with(&w(4), &json!({ "handoff": "gho_2", "remote_branch": "wip/feat-x" }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("not a fast-forward") && why.contains("force_with_lease"), "{why}");
    // A lease that is no commit id: refused, never a fast-forward instead.
    for bad in [json!(""), json!(&c1[..12]), json!(ZERO_OID), json!(1)] {
        assert!(push_with(&w(5), &to_x(bad.clone()), "ghp_n".into()).await.is_err(), "{bad}");
    }
    // A lease at a commit its own last push is not built on (B0, behind
    // it): refused, nothing pushed.
    let why = push_with(&w(6), &to_x(json!(b0)), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("is not built on your line of work's last push"), "{why}");
    // A stranger, or a sibling the same Hive started: another line of work.
    publish_with(&as_of(&stranger, PushPolicy::WipOnly, None, none, 7), &json!({}), "gho_s".into()).await.unwrap();
    for (thread, parent) in [(&stranger, None), (&sibling, Some(hive.clone()))] {
        let why = push_with(&as_of(thread, PushPolicy::WipOnly, parent.clone(), none, 8), &json!({ "handoff": "gho_s", "remote_branch": "wip/feat-x", "force_with_lease": c1 }), "ghp_n".into()).await.unwrap_err();
        assert!(why.contains("another line of work"), "{thread}: {why}");
        let why = delete_with(&as_of(thread, PushPolicy::WipOnly, parent, none, 8), &json!({ "remote_branch": "wip/feat-x" }), "ghd_n".into()).await.unwrap_err();
        assert!(why.contains("another line of work"), "{thread}: {why}");
    }
    // A thread that only reads (or is in no project's work): refused both.
    let why = push_with(&as_of(&worker, PushPolicy::Denied, None, holds, 8), &to_x(json!(c1)), "ghp_n".into()).await.unwrap_err();
    assert_eq!(why, PUSH_REFUSED);
    let why = delete_with(&as_of(&worker, PushPolicy::Denied, None, holds, 8), &json!({ "remote_branch": "wip/feat-x" }), "ghd_n".into()).await.unwrap_err();
    assert_eq!(why, DELETE_REFUSED);
    assert_eq!(on_origin(&bare, "wip/feat-x").as_deref(), Some(c1.as_str()), "origin as it was");

    // Leased at C1: replaced, kept in the ledger as forced from C1.
    let forced = push_with(&w(9), &to_x(json!(c1)), "ghp_2".into()).await.unwrap();
    assert_eq!((forced["forced"].as_bool(), forced["pushed"].as_bool(), forced["old"].as_str(), forced["new"].as_str(), forced["ledger_id"].as_str()), (Some(true), Some(true), Some(c1.as_str()), Some(c1r.as_str()), Some("ghp_2")));
    assert_eq!(on_origin(&bare, "wip/feat-x").as_deref(), Some(c1r.as_str()));
    let repo = store.list(project.as_str(), &Filter { limit: 1, ..Filter::default() }, 100).unwrap()[0].repo.clone();
    let last = store.last_push(project.as_str(), &repo, "refs/heads/wip/feat-x").unwrap().unwrap();
    assert_eq!((last.id.as_str(), last.old.as_deref(), last.new.as_str(), last.item.as_deref()), ("ghp_2", Some(c1.as_str()), c1r.as_str(), Some(item.as_str())));
    // Again at where it is: nothing to do, nothing kept.
    let again = push_with(&w(10), &to_x(json!(c1r)), "ghp_n".into()).await.unwrap();
    assert_eq!((again["pushed"].as_bool(), again["ledger_id"].as_str()), (Some(false), None));
    // A thread the worker started moves it on too.
    sh(&a, &["commit", "-q", "--amend", "-m", "C1 rewritten again"]);
    let c1rr = sh(&a, &["rev-parse", "HEAD"]);
    publish_with(&as_of(&child, PushPolicy::WipOnly, Some(worker.clone()), none, 11), &json!({}), "gho_c".into()).await.unwrap();
    push_with(&as_of(&child, PushPolicy::WipOnly, Some(worker.clone()), none, 12), &json!({ "handoff": "gho_c", "remote_branch": "wip/feat-x", "force_with_lease": c1r }), "ghp_3".into()).await.unwrap();
    assert_eq!(on_origin(&bare, "wip/feat-x").as_deref(), Some(c1rr.as_str()));

    // Never main or another protected branch, the Hive's own call too.
    for branch in ["main", "refs/heads/main", "master", "release-1", "release/2", "trunk"] {
        let why = push_with(&h(13), &json!({ "handoff": "gho_c", "remote_branch": branch, "force_with_lease": b0 }), "ghp_n".into()).await.unwrap_err();
        assert!(why.contains("protected branch"), "{branch}: {why}");
        let why = delete_with(&h(13), &json!({ "remote_branch": branch }), "ghd_n".into()).await.unwrap_err();
        assert!(why.contains("protected branch"), "{branch}: {why}");
        assert!(push_with(&w(13), &json!({ "handoff": "gho_c", "remote_branch": branch, "force_with_lease": b0 }), "ghp_n".into()).await.is_err(), "{branch}");
        assert!(delete_with(&w(13), &json!({ "remote_branch": branch }), "ghd_n".into()).await.is_err(), "{branch}");
    }
    assert_eq!(on_origin(&bare, "main").as_deref(), Some(b0.as_str()), "main untouched");
    // An unprotected branch that is no wip/<slug>: the Hive's to replace
    // or delete when origin has it (here it has none); a worker's only as
    // its own line of work's.
    let why = push_with(&h(13), &json!({ "handoff": "gho_c", "remote_branch": "feat/x", "force_with_lease": b0 }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("lease mismatch") && why.contains("no branch"), "{why}");
    let gone = delete_with(&h(13), &json!({ "remote_branch": "feat/x" }), "ghd_n".into()).await.unwrap();
    assert_eq!(gone["deleted"].as_bool(), Some(false));
    for (what, why) in [
        ("push", push_with(&w(13), &json!({ "handoff": "gho_c", "remote_branch": "feat/x", "force_with_lease": b0 }), "ghp_n".into()).await.unwrap_err()),
        ("delete", delete_with(&w(13), &json!({ "remote_branch": "feat/x" }), "ghd_n".into()).await.unwrap_err()),
    ] {
        assert!(why.contains("not pushed through Pill"), "{what}: {why}");
    }
    // A worker's bare name is the branch it says, never its wip/<slug>: a
    // replace of `feat-x`, never pushed through Pill, is refused, and
    // wip/feat-x is left as it is.
    let why = push_with(&w(13), &json!({ "handoff": "gho_c", "remote_branch": "feat-x", "force_with_lease": c1rr }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("feat-x was not pushed through Pill"), "{why}");
    assert_eq!((on_origin(&bare, "feat-x"), on_origin(&bare, "wip/feat-x").as_deref()), (None, Some(c1rr.as_str())));

    // Moved outside Pill since its last push: the worker's deletion, leased
    // to that push, is refused; named at origin's commit, it is refused too
    // (not built on that push), and goes only once origin is back on it.
    sh(&bare, &["update-ref", "refs/heads/wip/feat-x", &c1]);
    let why = delete_with(&w(14), &json!({ "remote_branch": "wip/feat-x" }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("lease mismatch"), "{why}");
    assert_eq!(on_origin(&bare, "wip/feat-x").as_deref(), Some(c1.as_str()));
    // Named at a commit its last push is not built on (an older one, or
    // origin's own moved there outside Pill): refused before origin is asked.
    for named in [&c1r, &c1] {
        let why = delete_with(&w(14), &json!({ "remote_branch": "wip/feat-x", "expected_sha": named }), "ghd_n".into()).await.unwrap_err();
        assert!(why.contains("is not built on your line of work's last push"), "{why}");
        let why = push_with(&w(14), &json!({ "handoff": "gho_c", "remote_branch": "wip/feat-x", "force_with_lease": named }), "ghp_n".into()).await.unwrap_err();
        assert!(why.contains("is not built on your line of work's last push"), "{why}");
    }
    assert_eq!(on_origin(&bare, "wip/feat-x").as_deref(), Some(c1.as_str()), "origin as moved outside Pill");
    sh(&bare, &["update-ref", "refs/heads/wip/feat-x", &c1rr]);
    let deleted = delete_with(&w(15), &json!({ "remote_branch": "refs/heads/wip/feat-x" }), "ghd_1".into()).await.unwrap();
    assert_eq!(deleted, json!({ "repo": repo, "remote_branch": "wip/feat-x", "remote_ref": "refs/heads/wip/feat-x", "old": c1rr, "deleted": true, "ledger_id": "ghd_1" }));
    assert_eq!(on_origin(&bare, "wip/feat-x"), None);
    let last = store.last_push(project.as_str(), &repo, "refs/heads/wip/feat-x").unwrap().unwrap();
    assert_eq!((last.id.as_str(), last.handoff.as_str(), last.old.as_deref(), last.new.as_str(), last.thread.as_str()), ("ghd_1", "", Some(c1rr.as_str()), ZERO_OID, worker.as_str()));
    // Gone: the worker's own is no longer live, so neither replaced nor
    // deleted again by it...
    let why = delete_with(&w(16), &json!({ "remote_branch": "wip/feat-x" }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("not pushed through Pill"), "{why}");
    // ...and the slug is free: a stranger's fresh push makes it.
    let fresh = push_with(&as_of(&stranger, PushPolicy::WipOnly, None, none, 17), &json!({ "handoff": "gho_s", "remote_branch": "wip/feat-x" }), "ghp_4".into()).await.unwrap();
    assert_eq!((fresh["pushed"].as_bool(), fresh["old"].as_str()), (Some(true), None));
    // Recreated outside Pill after its deletion through Pill: never a
    // worker's to replace or delete (the Hive's).
    let gone = delete_with(&as_of(&stranger, PushPolicy::WipOnly, None, none, 18), &json!({ "remote_branch": "wip/feat-x" }), "ghd_2".into()).await.unwrap();
    assert_eq!(gone["deleted"].as_bool(), Some(true));
    let ext = sh(&dev, &["rev-parse", "HEAD"]);
    sh(&dev, &["push", "-q", "origin", "HEAD:refs/heads/wip/feat-x"]);
    let why = push_with(&as_of(&stranger, PushPolicy::WipOnly, None, none, 19), &json!({ "handoff": "gho_s", "remote_branch": "wip/feat-x", "force_with_lease": ext }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("not pushed through Pill"), "{why}");
    let why = delete_with(&as_of(&stranger, PushPolicy::WipOnly, None, none, 19), &json!({ "remote_branch": "wip/feat-x", "expected_sha": ext }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("not pushed through Pill"), "{why}");
    assert_eq!(on_origin(&bare, "wip/feat-x").as_deref(), Some(ext.as_str()));
    assert_eq!(ext, b0);
}

#[tokio::test]
async fn the_hive_replaces_and_deletes_any_wip_branch_pushed_from_anywhere() {
    let tmp = Tmp::new();
    let (bare, dev, a, b0) = lease_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let hive = thread_n(50);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(hive.clone(), a.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let h = |now: i64| flow_of(&store, &project, &origin, &node, &hive, true, now);
    // A wip branch a Mac pushed (wip-push.sh), never through Pill.
    sh(&dev, &["push", "-q", "origin", "main:refs/heads/wip/from-mac"]);
    publish_with(&h(1), &json!({}), "gho_1".into()).await.unwrap();
    // A stale lease: refused.
    let why = push_with(&h(2), &json!({ "handoff": "gho_1", "remote_branch": "wip/from-mac", "force_with_lease": c1 }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("lease mismatch"), "{why}");
    // Leased at where it is: replaced (C1 is built on B0, but leased all the same).
    let forced = push_with(&h(3), &json!({ "handoff": "gho_1", "remote_branch": "wip/from-mac", "force_with_lease": b0 }), "ghp_1".into()).await.unwrap();
    assert_eq!((forced["forced"].as_bool(), forced["pushed"].as_bool()), (Some(true), Some(true)));
    assert_eq!(on_origin(&bare, "wip/from-mac").as_deref(), Some(c1.as_str()));
    // Deleted: named at a stale commit, refused; unleased, leased to where
    // it is, gone; gone already, nothing to do and nothing kept.
    let why = delete_with(&h(4), &json!({ "remote_branch": "wip/from-mac", "expected_sha": b0 }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("lease mismatch"), "{why}");
    sh(&dev, &["push", "-q", "origin", "main:refs/heads/wip/other-mac"]);
    let gone = delete_with(&h(5), &json!({ "remote_branch": "wip/other-mac" }), "ghd_1".into()).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["old"].as_str(), gone["ledger_id"].as_str()), (Some(true), Some(b0.as_str()), Some("ghd_1")));
    let gone = delete_with(&h(6), &json!({ "remote_branch": "wip/from-mac", "expected_sha": c1 }), "ghd_2".into()).await.unwrap();
    assert_eq!(gone["deleted"].as_bool(), Some(true));
    let again = delete_with(&h(7), &json!({ "remote_branch": "wip/from-mac" }), "ghd_n".into()).await.unwrap();
    assert_eq!((again["deleted"].as_bool(), again["old"].clone(), again["ledger_id"].clone()), (Some(false), Value::Null, Value::Null));
    let why = delete_with(&h(7), &json!({ "remote_branch": "wip/from-mac", "expected_sha": c1 }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("lease mismatch") && why.contains("no branch"), "a lease it named: {why}");
    assert_eq!((on_origin(&bare, "wip/from-mac"), on_origin(&bare, "wip/other-mac"), on_origin(&bare, "main").as_deref()), (None, None, Some(b0.as_str())));
    // A repository named that is not the project's: refused.
    let why = delete_with(&h(8), &json!({ "remote_branch": "wip/x", "repo": "pill-router" }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("not one of this project's repositories"), "{why}");
}

#[tokio::test]
async fn a_step_four_or_a_closed_items_follow_up_replaces_or_deletes_step_ones_wip_branch_only_as_its_line() {
    let tmp = Tmp::new();
    let (bare, _dev, a, b0) = lease_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let (step1, step4, follow, other) = (thread_n(61), thread_n(62), thread_n(63), thread_n(64));
    let repos: HashMap<ThreadId, PathBuf> = [&step1, &step4, &follow, &other].into_iter().map(|t| (t.clone(), a.clone())).collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let (i1, i4, i9) = ("itm_01JD00000000000000000000S1".to_owned(), "itm_01JD00000000000000000000S4".to_owned(), "itm_01JD00000000000000000000S9".to_owned());
    let flow = |thread: &ThreadId, claimed: &[String], lineage: Lineage, now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: thread.clone(),
        policy: PushPolicy::WipOnly,
        parent: None,
        claimed_items: claimed.to_vec(),
        own_claimed_items: Vec::new(),
        lineage,
        capped: None,
        now,
        node: &node,
        remotes: &origin,
    };
    let waits_on_step1 = Lineage { waited_on: vec![i1.clone()], ..Lineage::default() };
    let closed_kin = Lineage { closed_kin: vec![i1.clone()], ..Lineage::default() };
    // Step 1 pushes wip/feat-x for its item, then rewrites it.
    let s1 = [i1.clone()];
    publish_with(&flow(&step1, &s1, Lineage::default(), 1), &json!({}), "gho_1".into()).await.unwrap();
    push_with(&flow(&step1, &s1, Lineage::default(), 2), &json!({ "handoff": "gho_1", "remote_branch": "wip/feat-x" }), "ghp_1".into()).await.unwrap();
    sh(&a, &["commit", "-q", "--amend", "-m", "C1 for Step 4"]);
    let c1r = sh(&a, &["rev-parse", "HEAD"]);
    let s4 = [i4.clone()];
    publish_with(&flow(&step4, &s4, Lineage::default(), 3), &json!({}), "gho_4".into()).await.unwrap();
    let replace = |lease: &str| json!({ "handoff": "gho_4", "remote_branch": "wip/feat-x", "force_with_lease": lease });
    // An open item of the same outcome (nothing ties it), or one under
    // another outcome: another line of work.
    let why = push_with(&flow(&other, std::slice::from_ref(&i9), Lineage::default(), 4), &replace(&c1), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "{why}");
    // Step 4, whose item waits on Step 1's: replaced.
    let forced = push_with(&flow(&step4, &s4, waits_on_step1.clone(), 5), &replace(&c1), "ghp_4".into()).await.unwrap();
    assert_eq!((forced["forced"].as_bool(), forced["new"].as_str()), (Some(true), Some(c1r.as_str())));
    // The follow-up of a closed Step 1 under its outcome: only leased at
    // the last push through Pill (C1' now, as the ledger has it).
    sh(&a, &["commit", "-q", "--amend", "-m", "C1 for the follow-up"]);
    let c1rr = sh(&a, &["rev-parse", "HEAD"]);
    let f = [i9.clone()];
    publish_with(&flow(&follow, &f, Lineage::default(), 6), &json!({}), "gho_f".into()).await.unwrap();
    let follow_up = |lease: &str| json!({ "handoff": "gho_f", "remote_branch": "wip/feat-x", "force_with_lease": lease });
    // Step 4's push is ghp_4 for i4; the follow-up is tied to i4 closed.
    let closed_step4 = Lineage { closed_kin: vec![i4.clone()], ..Lineage::default() };
    let why = push_with(&flow(&follow, &f, closed_step4.clone(), 7), &follow_up(&b0), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work") && why.contains(&c1r[..12]) && !why.contains(c1r.as_str()), "not at the last push: {why}");
    let why = push_with(&flow(&follow, &f, closed_kin.clone(), 7), &follow_up(&c1r), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "Step 1's item is not the last push's: {why}");
    let forced = push_with(&flow(&follow, &f, closed_step4.clone(), 8), &follow_up(&c1r), "ghp_f".into()).await.unwrap();
    assert_eq!(forced["new"].as_str(), Some(c1rr.as_str()));
    // Its deletion names the commit, or is refused.
    let closed_follow = Lineage { closed_kin: vec![i9.clone()], ..Lineage::default() };
    let s5 = [i1.clone()];
    let why = delete_with(&flow(&step1, &s5, closed_follow.clone(), 9), &json!({ "remote_branch": "wip/feat-x" }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "{why}");
    let why = delete_with(&flow(&step1, &s5, closed_follow.clone(), 9), &json!({ "remote_branch": "wip/feat-x", "expected_sha": c1r }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "{why}");
    let gone = delete_with(&flow(&step1, &s5, closed_follow, 10), &json!({ "remote_branch": "wip/feat-x", "expected_sha": c1rr }), "ghd_1".into()).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["old"].as_str()), (Some(true), Some(c1rr.as_str())));
    assert_eq!(on_origin(&bare, "wip/feat-x"), None);

    // Step 1 makes it again; Step 4, its item waiting on Step 1's (closed),
    // replaces or deletes it only named at Step 1's last push: never by a
    // lease it leaves out, nor at another commit.
    publish_with(&flow(&step1, &s1, Lineage::default(), 11), &json!({}), "gho_1b".into()).await.unwrap();
    push_with(&flow(&step1, &s1, Lineage::default(), 12), &json!({ "handoff": "gho_1b", "remote_branch": "wip/feat-x" }), "ghp_1b".into()).await.unwrap();
    assert_eq!(on_origin(&bare, "wip/feat-x").as_deref(), Some(c1rr.as_str()));
    for lease in [&b0, &c1r] {
        let why = push_with(&flow(&step4, &s4, waits_on_step1.clone(), 13), &replace(lease), "ghp_n".into()).await.unwrap_err();
        assert!(why.contains("another line of work") && why.contains(&c1rr[..12]) && !why.contains(c1rr.as_str()), "{why}");
        let why = delete_with(&flow(&step4, &s4, waits_on_step1.clone(), 13), &json!({ "remote_branch": "wip/feat-x", "expected_sha": lease }), "ghd_n".into()).await.unwrap_err();
        assert!(why.contains("another line of work") && why.contains(&c1rr[..12]) && !why.contains(c1rr.as_str()), "{why}");
    }
    let why = delete_with(&flow(&step4, &s4, waits_on_step1.clone(), 13), &json!({ "remote_branch": "wip/feat-x" }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work") && why.contains(&c1rr[..12]) && !why.contains(c1rr.as_str()), "no lease of its own is taken for it: {why}");
    assert_eq!(on_origin(&bare, "wip/feat-x").as_deref(), Some(c1rr.as_str()));
    let gone = delete_with(&flow(&step4, &s4, waits_on_step1, 14), &json!({ "remote_branch": "wip/feat-x", "expected_sha": c1rr }), "ghd_4".into()).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["old"].as_str(), gone["ledger_id"].as_str()), (Some(true), Some(c1rr.as_str()), Some("ghd_4")));
    assert_eq!(on_origin(&bare, "wip/feat-x"), None);
}

#[tokio::test]
async fn a_worker_replaces_or_deletes_only_what_stands_on_its_own_last_push() {
    let tmp = Tmp::new();
    let (bare, dev, a, b0) = lease_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let worker = thread_n(71);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(worker.clone(), a.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let item = ["itm_01JD00000000000000000000W1".to_owned()];
    let w = |now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: worker.clone(),
        policy: PushPolicy::WipOnly,
        parent: None,
        claimed_items: item.to_vec(),
        own_claimed_items: Vec::new(),
        lineage: Lineage::default(),
        capped: None,
        now,
        node: &node,
        remotes: &origin,
    };
    let at = || on_origin(&bare, "wip/feat-x");
    // The worker pushes wip/feat-x (C1) through Pill, and rewrites it (C1').
    publish_with(&w(1), &json!({}), "gho_1".into()).await.unwrap();
    push_with(&w(2), &json!({ "handoff": "gho_1", "remote_branch": "wip/feat-x" }), "ghp_1".into()).await.unwrap();
    sh(&a, &["commit", "-q", "--amend", "-m", "C1 rewritten"]);
    let c1r = sh(&a, &["rev-parse", "HEAD"]);
    publish_with(&w(3), &json!({}), "gho_2".into()).await.unwrap();
    let replace = |lease: &str| json!({ "handoff": "gho_2", "remote_branch": "wip/feat-x", "force_with_lease": lease });

    // Pruned outside Pill (the ledger's row stays live) and made again at
    // a foreign commit X: its fast-forward refusal names X, yet neither a
    // replace nor a deletion named at X passes, nor one leased to its own
    // last push.
    let x = commit(&dev, "y.txt", "y\n", "X");
    sh(&dev, &["push", "-q", "origin", ":refs/heads/wip/feat-x"]);
    sh(&dev, &["push", "-q", "origin", "HEAD:refs/heads/wip/feat-x"]);
    let why = push_with(&w(4), &json!({ "handoff": "gho_2", "remote_branch": "wip/feat-x" }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains(&format!("force_with_lease {x}")), "{why}");
    let why = push_with(&w(5), &replace(&x), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("is not built on your line of work's last push") && why.contains(&c1[..12]) && why.contains("only the Hive"), "{why}");
    let why = delete_with(&w(5), &json!({ "remote_branch": "wip/feat-x", "expected_sha": x }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("is not built on your line of work's last push"), "{why}");
    let why = delete_with(&w(5), &json!({ "remote_branch": "wip/feat-x" }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("lease mismatch"), "leased to its own last push: {why}");
    let why = push_with(&w(5), &replace(&c1), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("lease mismatch"), "leased to its own last push: {why}");
    assert_eq!(at().as_deref(), Some(x.as_str()), "the foreign branch stays");
    assert_ne!(x, b0);

    // Moved on outside Pill with a commit D built on C1: a replace named at
    // D passes, kept as forced from D.
    sh(&a, &["checkout", "-q", "-b", "on-c1", &c1]);
    let d = commit(&a, "d.txt", "d\n", "D");
    sh(&a, &["push", "-q", "-f", "origin", "HEAD:refs/heads/wip/feat-x"]);
    let forced = push_with(&w(6), &replace(&d), "ghp_2".into()).await.unwrap();
    assert_eq!((forced["forced"].as_bool(), forced["pushed"].as_bool(), forced["old"].as_str(), forced["new"].as_str()), (Some(true), Some(true), Some(d.as_str()), Some(c1r.as_str())));
    assert_eq!(at().as_deref(), Some(c1r.as_str()));

    // Moved on outside Pill again, with E built on C1': a deletion named at
    // E passes; one named at D (not built on C1'), never.
    sh(&a, &["checkout", "-q", "-b", "on-c1r", &c1r]);
    let e = commit(&a, "e.txt", "e\n", "E");
    sh(&a, &["push", "-q", "-f", "origin", "HEAD:refs/heads/wip/feat-x"]);
    let why = delete_with(&w(7), &json!({ "remote_branch": "wip/feat-x", "expected_sha": d }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("is not built on your line of work's last push"), "{why}");
    let gone = delete_with(&w(8), &json!({ "remote_branch": "wip/feat-x", "expected_sha": e }), "ghd_1".into()).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["old"].as_str(), gone["ledger_id"].as_str()), (Some(true), Some(e.as_str()), Some("ghd_1")));
    assert_eq!(at(), None);
}

#[tokio::test]
async fn a_branch_pill_sees_gone_from_origin_is_kept_as_deleted_so_its_old_line_never_takes_one_made_again() {
    let tmp = Tmp::new();
    let (bare, dev, a, _b0) = lease_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let worker = thread_n(72);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(worker.clone(), a.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let item = ["itm_01JD00000000000000000000W2".to_owned()];
    let w = |now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: worker.clone(),
        policy: PushPolicy::WipOnly,
        parent: None,
        claimed_items: item.to_vec(),
        own_claimed_items: Vec::new(),
        lineage: Lineage::default(),
        capped: None,
        now,
        node: &node,
        remotes: &origin,
    };
    let prune = |branch: &str| sh(&dev, &["push", "-q", "origin", &format!(":refs/heads/{branch}")]);
    publish_with(&w(1), &json!({}), "gho_1".into()).await.unwrap();
    let mut repo = String::new();
    for (n, branch) in ["wip/feat-x", "wip/feat-y", "wip/feat-z", "wip/feat-b"].into_iter().enumerate() {
        let pushed = push_with(&w(2), &json!({ "handoff": "gho_1", "remote_branch": branch }), format!("ghp_{n}")).await.unwrap();
        repo = pushed["repo"].as_str().unwrap().to_owned();
    }
    let last = |branch: &str| store.last_push(project.as_str(), &repo, &format!("refs/heads/{branch}")).unwrap().unwrap();
    assert_eq!(store.live_branches(project.as_str(), &repo).unwrap().len(), 4);

    // Pruned outside Pill (the merge train's wip-prune), then origin's
    // branches listed (any prefix shown, all read): kept as deleted, once.
    prune("wip/feat-x");
    remote_refs_with(&w(3), &json!({ "kind": "heads", "prefix": "main" }), "ghd_r").await.unwrap();
    let row = last("wip/feat-x");
    assert_eq!((row.id.as_str(), row.new.as_str(), row.old.as_deref(), row.thread.as_str(), row.handoff.as_str()), ("ghd_r_00", ZERO_OID, None, worker.as_str(), ""));
    assert_eq!(last("wip/feat-y").id, "ghp_1", "a branch origin still has stays live");
    remote_refs_with(&w(4), &json!({}), "ghd_r2").await.unwrap();
    assert_eq!(last("wip/feat-x").id, "ghd_r_00", "nothing kept twice");
    // Tags alone read no branch: nothing taken for gone.
    prune("wip/feat-y");
    remote_refs_with(&w(4), &json!({ "kind": "tags" }), "ghd_t").await.unwrap();
    assert_eq!(last("wip/feat-y").id, "ghp_1");

    // Made again outside Pill on a commit built on C1: its old line of
    // work neither replaces nor deletes it, whatever it names.
    sh(&a, &["checkout", "-q", "-b", "on-c1", &c1]);
    let d = commit(&a, "d.txt", "d\n", "D");
    sh(&a, &["push", "-q", "-f", "origin", "HEAD:refs/heads/wip/feat-x"]);
    let why = push_with(&w(5), &json!({ "handoff": "gho_1", "remote_branch": "wip/feat-x", "force_with_lease": d }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("not pushed through Pill by your line of work"), "{why}");
    for args in [json!({ "remote_branch": "wip/feat-x", "expected_sha": d }), json!({ "remote_branch": "wip/feat-x" })] {
        let why = delete_with(&w(5), &args, "ghd_n".into()).await.unwrap_err();
        assert!(why.contains("not pushed through Pill by your line of work"), "{why}");
    }
    assert_eq!(on_origin(&bare, "wip/feat-x").as_deref(), Some(d.as_str()), "the branch made again stays");

    // A deletion finding its branch gone: kept as deleted, whether it named
    // the commit (refused, its lease did not hold) or not (nothing to do).
    let why = delete_with(&w(6), &json!({ "remote_branch": "wip/feat-y", "expected_sha": c1 }), "ghd_y".into()).await.unwrap_err();
    assert!(why.contains("lease mismatch") && why.contains("no branch") && why.contains(&c1[..12]), "{why}");
    assert_eq!((last("wip/feat-y").id.as_str(), last("wip/feat-y").new.as_str()), ("ghd_y_00", ZERO_OID));
    prune("wip/feat-z");
    let gone = delete_with(&w(7), &json!({ "remote_branch": "wip/feat-z" }), "ghd_z".into()).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["old"].clone(), gone["ledger_id"].clone()), (Some(false), Value::Null, Value::Null));
    assert_eq!((last("wip/feat-z").id.as_str(), last("wip/feat-z").new.as_str()), ("ghd_z_00", ZERO_OID));
    // A batch's branch already absent, too.
    prune("wip/feat-b");
    let done = delete_with(&w(8), &json!({ "remote_branches": ["wip/feat-b"] }), "ghd_b".into()).await.unwrap();
    assert_eq!(done["already_absent"], json!(["wip/feat-b"]), "{done}");
    assert_eq!((last("wip/feat-b").id.as_str(), last("wip/feat-b").new.as_str()), ("ghd_b_gone_00", ZERO_OID));
    assert!(store.live_branches(project.as_str(), &repo).unwrap().is_empty());

    // A push kept after the branch was seen gone stands: never written over.
    push_with(&w(9), &json!({ "handoff": "gho_1", "remote_branch": "wip/feat-z" }), "ghp_z2".into()).await.unwrap();
    let stale = PushRecord { id: "ghd_late_00".into(), ..last("wip/feat-y") };
    let stale = PushRecord { remote_ref: "refs/heads/wip/feat-z".into(), ..stale };
    assert!(!store.record_gone(&stale, "ghd_z_00").unwrap());
    assert_eq!(last("wip/feat-z").id, "ghp_z2");
    assert!(store.record_gone(&stale, "ghp_z2").unwrap());
    assert_eq!(last("wip/feat-z").id, "ghd_late_00");
}

/// A worker that pushed `branches` through Pill into `lease_world`'s
/// origin, for the gone-branch tests below: the store, the project, the
/// repository as the ledger keys it, and the node the flows run on.
struct GoneWorld {
    bare: PathBuf,
    dev: PathBuf,
    store: Arc<Store>,
    project: ProjectId,
    worker: ThreadId,
    node: EngineNode,
    origin: LocalOrigin,
    item: [String; 1],
    repo: String,
    _tmp: Tmp,
}

impl GoneWorld {
    async fn new(branches: &[&str]) -> Self {
        let tmp = Tmp::new();
        let (bare, dev, a, _b0) = lease_world(&tmp);
        commit(&a, "x.txt", "x\n", "C1");
        let worker = thread_n(73);
        let scratch = tmp.0.join("node");
        std::fs::create_dir_all(&scratch).unwrap();
        let node = EngineNode { repos: HashMap::from([(worker.clone(), a.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
        let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
        let origin = LocalOrigin(bare.clone());
        let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
        let mut world = GoneWorld { bare, dev, store, project, worker, node, origin, item: ["itm_01JD00000000000000000000W3".to_owned()], repo: String::new(), _tmp: tmp };
        publish_with(&world.flow(1), &json!({}), "gho_1".into()).await.unwrap();
        for (n, branch) in branches.iter().enumerate() {
            let pushed = push_with(&world.flow(2), &json!({ "handoff": "gho_1", "remote_branch": branch }), format!("ghp_{n}")).await.unwrap();
            world.repo = pushed["repo"].as_str().unwrap().to_owned();
        }
        world
    }

    fn flow(&self, now: i64) -> Flow<'_> {
        Flow {
            takes_bridge_multipack: true,
            store: self.store.clone(),
            project: self.project.clone(),
            thread: self.worker.clone(),
            policy: PushPolicy::WipOnly,
            parent: None,
            claimed_items: self.item.to_vec(),
            own_claimed_items: Vec::new(),
            lineage: Lineage::default(),
            capped: None,
            now,
            node: &self.node,
            remotes: &self.origin,
        }
    }

    fn live(&self) -> Vec<String> {
        self.store.live_branches(self.project.as_str(), &self.repo).unwrap().into_iter().map(|row| row.remote_ref).collect()
    }

    fn last(&self, branch: &str) -> PushRecord {
        self.store.last_push(self.project.as_str(), &self.repo, &format!("refs/heads/{branch}")).unwrap().unwrap()
    }

    fn prune(&self, branch: &str) {
        sh(&self.dev, &["push", "-q", "origin", &format!(":refs/heads/{branch}")]);
    }
}

#[tokio::test]
async fn a_listing_with_no_branch_at_all_never_takes_every_branch_pill_pushed_for_gone() {
    let w = GoneWorld::new(&["wip/feat-x", "wip/feat-y"]).await;
    let both = vec!["refs/heads/wip/feat-x".to_owned(), "refs/heads/wip/feat-y".to_owned()];
    assert_eq!(w.live(), both);
    // Origin keeps a tag and no branch at all (each head dropped in the
    // bare repository itself, its default branch too).
    sh(&w.dev, &["tag", "keep"]);
    sh(&w.dev, &["push", "-q", "origin", "refs/tags/keep"]);
    for head in ["main", "wip/feat-x", "wip/feat-y"] {
        sh(&w.bare, &["update-ref", "-d", &format!("refs/heads/{head}")]);
    }
    // Branches read, every way: none listed, none taken for gone.
    let heads = remote_refs_with(&w.flow(3), &json!({ "kind": "heads" }), "ghd_h").await.unwrap();
    assert_eq!((heads["refs"].clone(), heads["total"].as_u64()), (json!([]), Some(0)), "{heads}");
    assert_eq!(w.live(), both, "an empty branch listing keeps every live push");
    let all = remote_refs_with(&w.flow(4), &json!({ "kind": "all" }), "ghd_a").await.unwrap();
    assert_eq!(all["refs"].as_array().map(|refs| refs.iter().map(|r| r["kind"].as_str().unwrap().to_owned()).collect::<Vec<_>>()), Some(vec!["tag".to_owned()]), "{all}");
    assert_eq!(w.live(), both, "tags alone on `kind: all` keep every live push");
    remote_refs_with(&w.flow(5), &json!({ "prefix": "wip/" }), "ghd_p").await.unwrap();
    assert_eq!(w.live(), both);
    assert_eq!((w.last("wip/feat-x").id.as_str(), w.last("wip/feat-y").id.as_str()), ("ghp_0", "ghp_1"));

    // A listing with any branch again reads the rest as gone.
    sh(&w.dev, &["push", "-q", "origin", "main"]);
    remote_refs_with(&w.flow(6), &json!({ "kind": "heads" }), "ghd_r").await.unwrap();
    assert!(w.live().is_empty());
    assert_eq!((w.last("wip/feat-x").id.as_str(), w.last("wip/feat-x").new.as_str()), ("ghd_r_00", ZERO_OID));
    assert_eq!((w.last("wip/feat-y").id.as_str(), w.last("wip/feat-y").new.as_str()), ("ghd_r_01", ZERO_OID));
}

#[tokio::test]
async fn a_ledger_that_cannot_keep_a_branch_gone_never_fails_a_listing_or_a_deletion() {
    let w = GoneWorld::new(&["wip/feat-x", "wip/feat-y", "wip/feat-z"]).await;
    // The ledger takes no write (as a busy or locked one): its reads stand.
    w.store.db().execute_batch("CREATE TRIGGER no_push BEFORE INSERT ON git_handoff_pushes BEGIN SELECT RAISE(ABORT, 'database is locked (test)'); END;").unwrap();
    for branch in ["wip/feat-x", "wip/feat-y", "wip/feat-z"] {
        w.prune(branch);
    }
    let listed = remote_refs_with(&w.flow(3), &json!({ "kind": "heads" }), "ghd_r").await.unwrap();
    assert_eq!(listed["refs"].as_array().map(|refs| refs.iter().map(|r| r["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>()), Some(vec!["main".to_owned()]), "{listed}");
    let gone = delete_with(&w.flow(4), &json!({ "remote_branch": "wip/feat-y" }), "ghd_y".into()).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["old"].clone()), (Some(false), Value::Null), "{gone}");
    let done = delete_with(&w.flow(5), &json!({ "remote_branches": ["wip/feat-z"] }), "ghd_b".into()).await.unwrap();
    assert_eq!(done["already_absent"], json!(["wip/feat-z"]), "{done}");
    // A lease named on a branch gone still says its lease did not hold.
    let why = delete_with(&w.flow(6), &json!({ "remote_branch": "wip/feat-y", "expected_sha": w.last("wip/feat-y").new }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("lease mismatch") && why.contains("no branch"), "{why}");
    assert_eq!(w.live().len(), 3, "nothing kept while the ledger takes no write");

    // The ledger cannot be read at all: the listing still answers.
    w.store.db().execute_batch("DROP TRIGGER no_push; ALTER TABLE git_handoff_pushes RENAME TO git_handoff_pushes_away;").unwrap();
    let listed = remote_refs_with(&w.flow(7), &json!({}), "ghd_r2").await.unwrap();
    assert_eq!(listed["total"].as_u64(), Some(1), "{listed}");

    // Once it takes writes again, the next listing keeps them as deleted.
    w.store.db().execute_batch("ALTER TABLE git_handoff_pushes_away RENAME TO git_handoff_pushes;").unwrap();
    remote_refs_with(&w.flow(8), &json!({ "kind": "heads", "prefix": "wip/" }), "ghd_r3").await.unwrap();
    assert!(w.live().is_empty());
    assert_eq!((w.last("wip/feat-x").id.as_str(), w.last("wip/feat-z").new.as_str()), ("ghd_r3_00", ZERO_OID));
}

/// How often a write found the ledger busy, under [`busy_never_waits`]: for
/// the test below alone.
static BUSY_WRITES: AtomicUsize = AtomicUsize::new(0);

/// A busy handler that counts each write finding the ledger busy and never
/// waits (`busy_timeout`'s wait, one per call, made countable).
fn busy_never_waits(_: i32) -> bool {
    BUSY_WRITES.fetch_add(1, Ordering::SeqCst);
    false
}

/// A busy handler that never waits.
fn never_wait(_: i32) -> bool {
    false
}

/// Another process's write lock on `w`'s ledger (its reads still stand),
/// held until dropped.
fn hold_ledger(w: &GoneWorld) -> Connection {
    let other = Connection::open(w._tmp.0.join("hub").join(DB_FILE)).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    other
}

#[tokio::test]
async fn a_busy_ledger_is_waited_on_once_for_all_the_branches_seen_gone_never_once_a_branch() {
    let branches = ["wip/feat-a", "wip/feat-b", "wip/feat-c", "wip/feat-d"];
    let w = GoneWorld::new(&branches).await;
    for branch in branches {
        w.prune(branch);
    }
    let held = hold_ledger(&w);
    w.store.db().busy_handler(Some(busy_never_waits)).unwrap();
    BUSY_WRITES.store(0, Ordering::SeqCst);
    let listed = remote_refs_with(&w.flow(3), &json!({ "kind": "heads" }), "ghd_r").await.unwrap();
    assert_eq!(listed["total"].as_u64(), Some(1), "{listed}");
    assert_eq!(BUSY_WRITES.load(Ordering::SeqCst), 1, "four branches gone, the busy ledger met once");
    assert_eq!(w.live().len(), 4, "nothing kept while the ledger is busy");

    // Free again: the next listing keeps every one.
    drop(held);
    w.store.db().busy_timeout(Duration::from_secs(5)).unwrap();
    remote_refs_with(&w.flow(4), &json!({ "kind": "heads" }), "ghd_r2").await.unwrap();
    assert!(w.live().is_empty());
    assert_eq!((w.last("wip/feat-d").id.as_str(), w.last("wip/feat-d").new.as_str()), ("ghd_r2_03", ZERO_OID));
}

#[tokio::test]
async fn a_deletion_origin_made_stands_when_the_ledger_cannot_keep_it() {
    let w = GoneWorld::new(&["wip/feat-x", "wip/feat-y", "wip/feat-z"]).await;
    let held = hold_ledger(&w);
    w.store.db().busy_handler(Some(never_wait)).unwrap();
    // Deleted on origin, the ledger busy: said as deleted, with no ledger id.
    let gone = delete_with(&w.flow(3), &json!({ "remote_branch": "wip/feat-x" }), "ghd_x".into()).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["ledger_id"].clone()), (Some(true), Value::Null), "{gone}");
    assert_eq!(gone["old"].as_str(), Some(w.last("wip/feat-x").new.as_str()), "{gone}");
    assert_eq!(on_origin(&w.bare, "wip/feat-x"), None);
    // A batch says every branch it deleted, each with no ledger id.
    let done = delete_with(&w.flow(4), &json!({ "remote_branches": ["wip/feat-y", "wip/feat-z"] }), "ghd_b".into()).await.unwrap();
    let mut said: Vec<(String, Value)> = done["deleted"].as_array().unwrap().iter().map(|row| (row["remote_branch"].as_str().unwrap().to_owned(), row["ledger_id"].clone())).collect();
    said.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(said, vec![("wip/feat-y".to_owned(), Value::Null), ("wip/feat-z".to_owned(), Value::Null)], "{done}");
    assert_eq!((done["failed"].clone(), done["already_absent"].clone()), (json!([]), json!([])), "{done}");
    assert_eq!((on_origin(&w.bare, "wip/feat-y"), on_origin(&w.bare, "wip/feat-z")), (None, None));
    assert_eq!(w.live().len(), 3, "the ledger kept none of them yet");

    // Free again: a listing sees them gone and keeps them as deleted.
    drop(held);
    w.store.db().busy_timeout(Duration::from_secs(5)).unwrap();
    remote_refs_with(&w.flow(5), &json!({ "kind": "heads", "prefix": "wip/" }), "ghd_r").await.unwrap();
    assert!(w.live().is_empty());
    assert_eq!((w.last("wip/feat-x").id.as_str(), w.last("wip/feat-x").new.as_str()), ("ghd_r_00", ZERO_OID));
    // And once kept, a deletion's ledger id is said again.
    push_with(&w.flow(6), &json!({ "handoff": "gho_1", "remote_branch": "wip/feat-x" }), "ghp_x2".into()).await.unwrap();
    let gone = delete_with(&w.flow(7), &json!({ "remote_branch": "wip/feat-x" }), "ghd_x2".into()).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["ledger_id"].as_str()), (Some(true), Some("ghd_x2")), "{gone}");
}

/// How often a write found the ledger busy in the batch test below: its
/// own, so tests run side by side never count each other's.
static BATCH_BUSY_WRITES: AtomicUsize = AtomicUsize::new(0);

/// [`busy_never_waits`], counted in [`BATCH_BUSY_WRITES`].
fn batch_busy_never_waits(_: i32) -> bool {
    BATCH_BUSY_WRITES.fetch_add(1, Ordering::SeqCst);
    false
}

#[tokio::test]
async fn a_batch_deletion_meets_a_busy_ledger_once_for_its_deleted_and_absent_branches_alike() {
    let w = GoneWorld::new(&["wip/feat-x", "wip/feat-y", "wip/feat-z", "wip/feat-p"]).await;
    w.prune("wip/feat-p");
    let held = hold_ledger(&w);
    w.store.db().busy_handler(Some(batch_busy_never_waits)).unwrap();
    BATCH_BUSY_WRITES.store(0, Ordering::SeqCst);
    let done = delete_with(&w.flow(3), &json!({ "remote_branches": ["wip/feat-x", "wip/feat-y", "wip/feat-z", "wip/feat-p"] }), "ghd_b".into()).await.unwrap();
    assert_eq!(BATCH_BUSY_WRITES.load(Ordering::SeqCst), 1, "three deleted and one absent, the busy ledger met once: {done}");
    let mut said: Vec<(String, Value)> = done["deleted"].as_array().unwrap().iter().map(|row| (row["remote_branch"].as_str().unwrap().to_owned(), row["ledger_id"].clone())).collect();
    said.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(said, ["wip/feat-x", "wip/feat-y", "wip/feat-z"].map(|branch| (branch.to_owned(), Value::Null)).to_vec(), "{done}");
    assert_eq!((done["already_absent"].clone(), done["failed"].clone()), (json!(["wip/feat-p"]), json!([])), "{done}");
    for branch in ["wip/feat-x", "wip/feat-y", "wip/feat-z"] {
        assert_eq!(on_origin(&w.bare, branch), None, "{branch} deleted on origin");
    }
    assert_eq!(w.live().len(), 4, "the ledger kept none of them yet");

    // Free again: a listing sees all four gone and keeps them as deleted.
    drop(held);
    w.store.db().busy_timeout(Duration::from_secs(5)).unwrap();
    remote_refs_with(&w.flow(4), &json!({ "kind": "heads" }), "ghd_r").await.unwrap();
    assert!(w.live().is_empty());
    for branch in ["wip/feat-p", "wip/feat-x", "wip/feat-y", "wip/feat-z"] {
        let row = w.last(branch);
        assert!(row.id.starts_with("ghd_r_") && row.new == ZERO_OID, "{branch}: {} {}", row.id, row.new);
    }
}

#[test]
fn the_last_push_is_the_one_kept_last_whatever_its_clock_says() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0.join("hub")).unwrap();
    let row = |id: &str, new: &str, at: i64| PushRecord {
        id: id.into(),
        project: "prj_01JD0000000000000000000001".into(),
        thread: "thr_1".into(),
        parent: None,
        item: None,
        handoff: String::new(),
        repo: "https://github.com/o/r".into(),
        remote_ref: "refs/heads/wip/feat-x".into(),
        old: None,
        new: new.into(),
        at,
        any_branch: Some(false),
        pusher_seen: true,
        item_seen: true,
    };
    let last = |store: &Store| store.last_push("prj_01JD0000000000000000000001", "https://github.com/o/r", "refs/heads/wip/feat-x").unwrap().unwrap().id;
    // A push, then a deletion kept in the same millisecond: the deletion
    // (`ghd_` sorts below `ghp_`).
    store.record_push(&row("ghp_1", &"1".repeat(40), 5)).unwrap();
    store.record_push(&row("ghd_1", ZERO_OID, 5)).unwrap();
    assert_eq!(last(&store), "ghd_1");
    // A push that began earlier but took the cache after: the push.
    store.record_push(&row("ghp_2", &"2".repeat(40), 3)).unwrap();
    assert_eq!(last(&store), "ghp_2");
}

// ------------------------------------------ origin itself, expanded access

/// [`lease_world`], with a branch a person pushed (`fix/ext`, E1 on B0), a
/// lightweight tag `v1` at B0 and an annotated `v2` at E1: `(bare, dev, a,
/// b0, e1)`.
fn origin_world(tmp: &Tmp) -> (PathBuf, PathBuf, PathBuf, String, String) {
    let (bare, dev, a, b0) = lease_world(tmp);
    sh(&dev, &["checkout", "-q", "-b", "fix/ext"]);
    let e1 = commit(&dev, "e.txt", "e\n", "E1");
    sh(&dev, &["tag", "v1", &b0]);
    sh(&dev, &["tag", "-a", "-m", "two", "v2", &e1]);
    sh(&dev, &["push", "-q", "origin", "fix/ext", "v1", "v2"]);
    sh(&dev, &["checkout", "-q", "main"]);
    (bare, dev, a, b0, e1)
}

fn tag_on(bare: &Path, tag: &str) -> Option<String> {
    let out = std::process::Command::new("git").args(["-C", bare.to_str().unwrap(), "rev-parse", "--verify", "--quiet", &format!("refs/tags/{tag}^{{commit}}")]).output().unwrap();
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[tokio::test]
async fn a_worker_pushes_unprotected_branches_it_makes_or_owns_and_never_one_from_elsewhere_nor_the_default() {
    let tmp = Tmp::new();
    let (bare, dev, a, b0, e1) = origin_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let (hive, worker, stranger) = (thread_n(60), thread_n(61), thread_n(62));
    let repos: HashMap<ThreadId, PathBuf> = [&hive, &worker, &stranger].into_iter().map(|t| (t.clone(), a.clone())).collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let none: &[String] = &[];
    let as_of = |thread: &ThreadId, policy: PushPolicy, now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: thread.clone(), policy, parent: None, claimed_items: none.to_vec(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &origin };
    let w = |now: i64| as_of(&worker, PushPolicy::WipOnly, now);
    let s = |now: i64| as_of(&stranger, PushPolicy::WipOnly, now);
    let h = |now: i64| as_of(&hive, PushPolicy::AnyBranch, now);

    // A fresh unprotected branch: the worker makes it, its push kept.
    publish_with(&w(1), &json!({}), "gho_1".into()).await.unwrap();
    let made = push_with(&w(2), &json!({ "handoff": "gho_1", "remote_branch": "feat/x" }), "ghp_1".into()).await.unwrap();
    assert_eq!((made["pushed"].as_bool(), made["remote_ref"].as_str(), made["forced"].as_bool()), (Some(true), Some("refs/heads/feat/x"), Some(false)));
    assert_eq!(on_origin(&bare, "feat/x").as_deref(), Some(c1.as_str()));
    // Another line of work never moves it on; its own does.
    let c2 = commit(&a, "y.txt", "y\n", "C2");
    publish_with(&s(3), &json!({}), "gho_2".into()).await.unwrap();
    let why = push_with(&s(4), &json!({ "handoff": "gho_2", "remote_branch": "feat/x" }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "{why}");
    push_with(&w(5), &json!({ "handoff": "gho_2", "remote_branch": "refs/heads/feat/x" }), "ghp_2".into()).await.unwrap();
    assert_eq!(on_origin(&bare, "feat/x").as_deref(), Some(c2.as_str()));

    // A branch a person pushed (a pull request's): never a worker's to move
    // on or replace; the Hive replaces it, leased.
    let why = push_with(&w(6), &json!({ "handoff": "gho_2", "remote_branch": "fix/ext" }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("on origin already") && why.contains(&e1[..12]), "{why}");
    let why = push_with(&w(6), &json!({ "handoff": "gho_2", "remote_branch": "fix/ext", "force_with_lease": e1 }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("not pushed through Pill"), "{why}");
    assert_eq!(on_origin(&bare, "fix/ext").as_deref(), Some(e1.as_str()));
    let replaced = push_with(&h(7), &json!({ "handoff": "gho_2", "remote_branch": "fix/ext", "force_with_lease": e1 }), "ghp_h1".into()).await.unwrap();
    assert_eq!((replaced["forced"].as_bool(), replaced["old"].as_str(), replaced["new"].as_str()), (Some(true), Some(e1.as_str()), Some(c2.as_str())));

    // Origin's default branch, whatever it is called: never a worker's to
    // push, never anyone's to replace or delete; the Hive fast-forwards it.
    sh(&dev, &["push", "-q", "origin", "main:dev"]);
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/dev"]);
    let why = push_with(&w(8), &json!({ "handoff": "gho_2", "remote_branch": "refs/heads/dev" }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("origin's default branch"), "{why}");
    let why = push_with(&h(9), &json!({ "handoff": "gho_2", "remote_branch": "dev", "force_with_lease": b0 }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("origin's default branch"), "{why}");
    let why = delete_with(&h(9), &json!({ "remote_branch": "dev" }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("origin's default branch"), "{why}");
    assert_eq!(on_origin(&bare, "dev").as_deref(), Some(b0.as_str()));
    let ff = push_with(&h(10), &json!({ "handoff": "gho_2", "remote_branch": "dev" }), "ghp_h2".into()).await.unwrap();
    assert_eq!((ff["pushed"].as_bool(), ff["forced"].as_bool()), (Some(true), Some(false)));
    assert_eq!(on_origin(&bare, "dev").as_deref(), Some(c2.as_str()));

    // Its own branch rewritten: the worker replaces it, leased at its push.
    sh(&a, &["commit", "-q", "--amend", "-m", "C2 rewritten"]);
    let c2r = sh(&a, &["rev-parse", "HEAD"]);
    publish_with(&w(11), &json!({}), "gho_3".into()).await.unwrap();
    let replaced = push_with(&w(12), &json!({ "handoff": "gho_3", "remote_branch": "feat/x", "force_with_lease": c2 }), "ghp_3".into()).await.unwrap();
    assert_eq!((replaced["forced"].as_bool(), replaced["new"].as_str()), (Some(true), Some(c2r.as_str())));
    // And deletes it, kept in the ledger as the all-zero commit.
    let gone = delete_with(&w(13), &json!({ "remote_branch": "feat/x" }), "ghd_1".into()).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["old"].as_str()), (Some(true), Some(c2r.as_str())));
    assert_eq!(on_origin(&bare, "feat/x"), None);
    let repo = store.list(project.as_str(), &Filter { limit: 1, ..Filter::default() }, 100).unwrap()[0].repo.clone();
    assert_eq!(store.last_push(project.as_str(), &repo, "refs/heads/feat/x").unwrap().unwrap().new, ZERO_OID);
    // An origin the hub cannot read: a worker's push refused, fail-closed.
    let lost = LocalOrigin(tmp.0.join("nowhere.git"));
    let blind = Flow { remotes: &lost, ..w(14) };
    let why = push_with(&blind, &json!({ "handoff": "gho_3", "remote_branch": "feat/y" }), "ghp_n".into()).await.unwrap_err();
    assert!(!why.is_empty() && on_origin(&bare, "feat/y").is_none(), "{why}");
}

/// A worker's new branch that landed though its push was told it may have
/// (so the ledger has no push of it), pushed again: origin is at the
/// handoff's commit, and that is said, never refused as someone else's. The
/// branch is not made its own by it: a person's may be at that commit too.
#[tokio::test]
async fn a_worker_pushing_what_origin_is_already_at_is_told_so_and_gains_no_right_to_the_branch() {
    let tmp = Tmp::new();
    let (bare, _dev, a, _b0, _e1) = origin_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let worker = thread_n(67);
    let repos: HashMap<ThreadId, PathBuf> = [(worker.clone(), a.clone())].into_iter().collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let w = |now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: worker.clone(), policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &origin };
    publish_with(&w(1), &json!({}), "gho_1".into()).await.unwrap();
    let repo = store.list(project.as_str(), &Filter { limit: 1, ..Filter::default() }, 100).unwrap()[0].repo.clone();
    let on_record = || store.last_push(project.as_str(), &repo, "refs/heads/feat/cut").unwrap().is_some();

    // The push that landed unrecorded.
    sh(&a, &["push", "-q", bare.to_str().unwrap(), &format!("{c1}:refs/heads/feat/cut")]);
    let again = push_with(&w(2), &json!({ "handoff": "gho_1", "remote_branch": "feat/cut" }), "ghp_1".into()).await.unwrap();
    assert_eq!((again["pushed"].as_bool(), again["old"].as_str(), again["new"].as_str()), (Some(false), Some(c1.as_str()), Some(c1.as_str())));
    let said = again["warning"].as_str().unwrap();
    assert!(said.contains("`feat/cut` is at this commit already") && said.contains("not yours to move on"), "{said}");
    assert!(again["ledger_id"].is_null() && !on_record(), "{again}");

    // So it is no more its to move on, replace or delete than before.
    let c2 = commit(&a, "y.txt", "y\n", "C2");
    publish_with(&w(3), &json!({}), "gho_2".into()).await.unwrap();
    let why = push_with(&w(4), &json!({ "handoff": "gho_2", "remote_branch": "feat/cut" }), "ghp_n".into()).await.unwrap_err();
    // Nor told that no push of its own made it: one did, unrecorded.
    assert_eq!(why, format!("`feat/cut` is on origin already (at {}) and no push of it by your line of work is on record: only the Hive moves it; push to a branch of your own (a new name, or a wip/<slug>)", &c1[..12]));
    push_with(&w(5), &json!({ "handoff": "gho_2", "remote_branch": "feat/cut", "force_with_lease": c1 }), "ghp_n".into()).await.unwrap_err();
    delete_with(&w(6), &json!({ "remote_branch": "feat/cut" }), "ghd_n".into()).await.unwrap_err();
    assert_eq!(on_origin(&bare, "feat/cut").as_deref(), Some(c1.as_str()));
    assert!(!on_record());

    // A push that is made, and one of its own branch again, say nothing of it.
    let made = push_with(&w(7), &json!({ "handoff": "gho_2", "remote_branch": "feat/own" }), "ghp_2".into()).await.unwrap();
    assert!(made["pushed"] == json!(true) && made["warning"].is_null(), "{made}");
    let own = push_with(&w(8), &json!({ "handoff": "gho_2", "remote_branch": "feat/own" }), "ghp_3".into()).await.unwrap();
    assert!(own["pushed"] == json!(false) && own["warning"].is_null(), "{own}");
    assert_eq!(on_origin(&bare, "feat/own").as_deref(), Some(c2.as_str()));
}

/// P2-2: a branch other than a `wip/<slug>` is one thread's or one item's
/// work alone. What the Hive pushed (a person's branch it replaced) never
/// passes to a thread it started, even one holding the item the Hive
/// pushed it for; a worker's own branch moves on for itself and for a
/// worker on the same item.
#[tokio::test]
async fn a_hive_started_worker_never_inherits_a_branch_the_hive_pushed_but_its_own_line_moves_on() {
    let tmp = Tmp::new();
    let (bare, _dev, a, _b0, e1) = origin_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let (hive, worker, sibling, stranger) = (thread_n(63), thread_n(64), thread_n(65), thread_n(66));
    let repos: HashMap<ThreadId, PathBuf> = [&hive, &worker, &sibling, &stranger].into_iter().map(|t| (t.clone(), a.clone())).collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let item = "itm_01JD0000000000000000000063".to_owned();
    let held = vec![item.clone()];
    // The Hive holds the item; the threads it started inherit the claim
    // (the record's `claimed_items`) and their parent's lineage.
    let h = |now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: hive.clone(), policy: PushPolicy::AnyBranch, parent: None, claimed_items: held.clone(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &origin };
    let started = |thread: &ThreadId, now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: thread.clone(),
        policy: PushPolicy::WipOnly,
        parent: Some(hive.clone()),
        claimed_items: held.clone(),
        own_claimed_items: Vec::new(),
        lineage: Lineage { parents: vec![hive.to_string()], ..Lineage::default() },
        capped: None,
        now,
        node: &node,
        remotes: &origin,
    };
    let s = |now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: stranger.clone(), policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &origin };

    // The Hive replaces a person's fix/ext (its ledger row is the Hive's,
    // for the item it holds).
    publish_with(&h(1), &json!({}), "gho_1".into()).await.unwrap();
    push_with(&h(2), &json!({ "handoff": "gho_1", "remote_branch": "fix/ext", "force_with_lease": e1 }), "ghp_h".into()).await.unwrap();
    let repo = store.list(project.as_str(), &Filter { limit: 1, ..Filter::default() }, 100).unwrap()[0].repo.clone();
    let row = store.last_push(project.as_str(), &repo, "refs/heads/fix/ext").unwrap().unwrap();
    assert_eq!((row.thread.as_str(), row.item.as_deref(), row.any_branch), (hive.as_str(), Some(item.as_str()), Some(true)));
    // A thread it started, holding the same item: never replaces, deletes
    // or moves it on, leased at the Hive's push or not.
    let c2 = commit(&a, "y.txt", "y\n", "C2");
    publish_with(&started(&worker, 3), &json!({}), "gho_2".into()).await.unwrap();
    for (what, why) in [
        ("force_with_lease", push_with(&started(&worker, 4), &json!({ "handoff": "gho_2", "remote_branch": "fix/ext", "force_with_lease": c1 }), "ghp_n".into()).await.unwrap_err()),
        ("push", push_with(&started(&worker, 4), &json!({ "handoff": "gho_2", "remote_branch": "fix/ext" }), "ghp_n".into()).await.unwrap_err()),
        ("delete", delete_with(&started(&worker, 4), &json!({ "remote_branch": "fix/ext" }), "ghd_n".into()).await.unwrap_err()),
        ("delete leased", delete_with(&started(&worker, 4), &json!({ "remote_branch": "fix/ext", "expected_sha": c1 }), "ghd_n".into()).await.unwrap_err()),
        ("batch", delete_with(&started(&worker, 4), &json!({ "remote_branches": ["fix/ext"] }), "ghd_n".into()).await.unwrap_err()),
    ] {
        assert!(why.contains("as the Hive") && why.contains("only the Hive"), "{what}: {why}");
    }
    assert_eq!(on_origin(&bare, "fix/ext").as_deref(), Some(c1.as_str()));

    // Its own branch: made, moved on and replaced by itself; a sibling on
    // the same item continues it; a stranger never.
    push_with(&started(&worker, 5), &json!({ "handoff": "gho_2", "remote_branch": "feat/own" }), "ghp_1".into()).await.unwrap();
    let own = store.last_push(project.as_str(), &repo, "refs/heads/feat/own").unwrap().unwrap();
    assert_eq!((own.item.as_deref(), own.any_branch), (Some(item.as_str()), Some(false)));
    sh(&a, &["commit", "-q", "--amend", "-m", "C2 rewritten"]);
    let c2r = sh(&a, &["rev-parse", "HEAD"]);
    publish_with(&started(&sibling, 6), &json!({}), "gho_3".into()).await.unwrap();
    let why = push_with(&s(7), &json!({ "handoff": "gho_3", "remote_branch": "feat/own", "force_with_lease": c2 }), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "{why}");
    let replaced = push_with(&started(&sibling, 8), &json!({ "handoff": "gho_3", "remote_branch": "feat/own", "force_with_lease": c2 }), "ghp_2".into()).await.unwrap();
    assert_eq!((replaced["forced"].as_bool(), replaced["new"].as_str()), (Some(true), Some(c2r.as_str())));
    let gone = delete_with(&started(&worker, 9), &json!({ "remote_branch": "feat/own" }), "ghd_1".into()).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["old"].as_str()), (Some(true), Some(c2r.as_str())));

    // A row from before the ledger kept who pushed: its own thread's alone.
    let legacy = PushRecord {
        id: "ghp_old".into(),
        project: project.to_string(),
        thread: sibling.to_string(),
        parent: Some(hive.to_string()),
        item: Some(item.clone()),
        handoff: "gho_3".into(),
        repo: repo.clone(),
        remote_ref: "refs/heads/feat/legacy".into(),
        old: None,
        new: c2r.clone(),
        at: 10,
        any_branch: None,
        pusher_seen: true,
        item_seen: true,
    };
    store.record_push(&legacy).unwrap();
    let why = delete_with(&started(&worker, 11), &json!({ "remote_branch": "feat/legacy" }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "{why}");
    let mine = PushRecord { thread: worker.to_string(), remote_ref: "refs/heads/feat/legacy2".into(), id: "ghp_old2".into(), ..legacy };
    store.record_push(&mine).unwrap();
    assert!(owned_live(&started(&worker, 12), &repo, &PushTarget { branch: "feat/legacy2".into(), wip: None }, None).await.unwrap().is_some());
    // The Hive itself still replaces and deletes fix/ext.
    assert_eq!(delete_with(&h(13), &json!({ "remote_branch": "fix/ext" }), "ghd_h".into()).await.unwrap()["deleted"].as_bool(), Some(true));
}

#[tokio::test]
async fn a_batch_deletion_is_checked_whole_before_any_branch_goes_and_kept_in_the_ledger() {
    let tmp = Tmp::new();
    let (bare, dev, a, _b0, e1) = origin_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let (hive, worker) = (thread_n(70), thread_n(71));
    let repos: HashMap<ThreadId, PathBuf> = [&hive, &worker].into_iter().map(|t| (t.clone(), a.clone())).collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let none: &[String] = &[];
    let as_of = |thread: &ThreadId, policy: PushPolicy, now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: thread.clone(), policy, parent: None, claimed_items: none.to_vec(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &origin };
    let w = |now: i64| as_of(&worker, PushPolicy::WipOnly, now);
    let h = |now: i64| as_of(&hive, PushPolicy::AnyBranch, now);
    publish_with(&w(1), &json!({}), "gho_1".into()).await.unwrap();
    push_with(&w(2), &json!({ "handoff": "gho_1", "remote_branch": "feat/x" }), "ghp_1".into()).await.unwrap();
    push_with(&w(2), &json!({ "handoff": "gho_1", "remote_branch": "wip/feat-x" }), "ghp_2".into()).await.unwrap();
    sh(&dev, &["push", "-q", "origin", "main:feat/old", "fix/ext:chore/old", "main:dev"]);
    let there = |branch: &str| on_origin(&bare, branch).is_some();

    // A protected branch, or origin's default one: nothing deleted.
    for bad in ["main", "release/9"] {
        let why = delete_with(&h(3), &json!({ "remote_branches": ["feat/old", bad] }), "ghd_b".into()).await.unwrap_err();
        assert!(why.contains("protected branch"), "{bad}: {why}");
    }
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/dev"]);
    let why = delete_with(&h(3), &json!({ "remote_branches": ["feat/old", "dev"] }), "ghd_b".into()).await.unwrap_err();
    assert!(why.contains("nothing was deleted") && why.contains("origin's default branch"), "{why}");
    assert!(there("feat/old") && there("dev") && there("main"));
    // A worker's batch with a branch not its own: nothing deleted.
    let why = delete_with(&w(4), &json!({ "remote_branches": ["feat/x", "feat/old"] }), "ghd_b".into()).await.unwrap_err();
    assert!(why.contains("not pushed through Pill"), "{why}");
    assert!(there("feat/x") && there("feat/old"));
    // Its own two: deleted, each a ledger row of its own.
    let done = delete_with(&w(5), &json!({ "remote_branches": ["feat/x", "wip/feat-x"] }), "ghd_w".into()).await.unwrap();
    assert_eq!(done["deleted"].as_array().unwrap().len(), 2, "{done}");
    assert_eq!(done["deleted"][0], json!({ "remote_branch": "feat/x", "remote_ref": "refs/heads/feat/x", "previous_sha": c1, "ledger_id": "ghd_w_00" }));
    assert_eq!(done["deleted"][1]["ledger_id"], "ghd_w_01");
    assert!(!there("feat/x") && !there("wip/feat-x"));
    let repo = done["repo"].as_str().unwrap().to_owned();
    for at in ["refs/heads/feat/x", "refs/heads/wip/feat-x"] {
        assert_eq!(store.last_push(project.as_str(), &repo, at).unwrap().unwrap().new, ZERO_OID, "{at}");
    }
    // The Hive: branches pushed from anywhere, one absent, one leased stale.
    let done = delete_with(&h(6), &json!({ "remote_branches": ["feat/old", "chore/old", "feat/none"], "expected_shas": { "chore/old": c1 } }), "ghd_h".into()).await.unwrap();
    assert_eq!(done["deleted"].as_array().unwrap().iter().map(|d| d["remote_branch"].as_str().unwrap()).collect::<Vec<_>>(), ["feat/old"]);
    assert_eq!(done["already_absent"], json!(["feat/none"]));
    assert_eq!(done["failed"][0]["remote_branch"], "chore/old");
    assert!(done["failed"][0]["error"].as_str().unwrap().contains("lease mismatch"), "{done}");
    assert_eq!(on_origin(&bare, "chore/old").as_deref(), Some(e1.as_str()));
    // A branch whose commit it named, gone: failed, never "absent".
    let done = delete_with(&h(7), &json!({ "remote_branches": ["feat/old"], "expected_shas": { "feat/old": e1 } }), "ghd_h2".into()).await.unwrap();
    assert_eq!((done["deleted"].as_array().unwrap().len(), done["already_absent"].as_array().unwrap().len(), done["failed"].as_array().unwrap().len()), (0, 0, 1), "{done}");
    // Leases whose keys came with their JSON quotes in them are held to: a
    // stale one fails, one origin is at deletes its branch.
    sh(&dev, &["push", "-q", "origin", "fix/ext:docs/old-main", "fix/ext:docs/old-native-v1"]);
    let done = delete_with(&h(8), &json!({ "remote_branches": ["docs/old-main", "docs/old-native-v1"], "expected_shas": { "\"docs/old-main\"": e1, "\"refs/heads/docs/old-native-v1\"": c1 } }), "ghd_q".into()).await.unwrap();
    assert_eq!(done["deleted"].as_array().unwrap().iter().map(|d| (d["remote_branch"].as_str().unwrap(), d["previous_sha"].as_str().unwrap())).collect::<Vec<_>>(), [("docs/old-main", e1.as_str())], "{done}");
    assert_eq!(done["failed"][0]["remote_branch"], "docs/old-native-v1");
    assert!(done["failed"][0]["error"].as_str().unwrap().contains("lease mismatch"), "{done}");
    assert!(!there("docs/old-main") && there("docs/old-native-v1"));
    // One that names a branch the batch does not: nothing deleted.
    let why = delete_with(&h(9), &json!({ "remote_branches": ["docs/old-native-v1"], "expected_shas": { "\"docs/old-other\"": e1 } }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("names `docs/old-other`, which `remote_branches` does not"), "{why}");
    assert!(there("docs/old-native-v1"));
}

#[tokio::test]
async fn origins_refs_are_read_and_its_branches_and_tags_fetched_into_a_shallow_checkout() {
    let tmp = Tmp::new();
    let (bare, dev, _a, b0, e1) = origin_world(&tmp);
    let c = tmp.0.join("work").join("c");
    sh(&tmp.0, &["clone", "-q", "--depth=1", &file_url(&bare), c.to_str().unwrap()]);
    let worker = thread_n(80);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(worker.clone(), c.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let w = |now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: worker.clone(), policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &origin };

    // Origin's refs: its default branch, tips and peeled tags.
    let refs = remote_refs_with(&w(1), &json!({}), "ghd_r").await.unwrap();
    assert_eq!((refs["default_branch"].as_str(), refs["head_sha"].as_str(), refs["total"].as_u64(), refs["truncated"].as_bool()), (Some("main"), Some(b0.as_str()), Some(4), Some(false)), "{refs}");
    let v2 = refs["refs"].as_array().unwrap().iter().find(|r| r["name"] == "v2").unwrap();
    assert_eq!((v2["kind"].as_str(), v2["ref"].as_str(), v2["peeled_sha"].as_str()), (Some("tag"), Some("refs/tags/v2"), Some(e1.as_str())));
    assert!(!refs.to_string().contains("pull"));
    let heads = remote_refs_with(&w(1), &json!({ "kind": "heads", "prefix": "fix/" }), "ghd_r").await.unwrap();
    assert_eq!((heads["total"].as_u64(), heads["refs"][0]["name"].as_str(), heads["refs"][0]["kind"].as_str()), (Some(1), Some("fix/ext"), Some("branch")));
    let one = remote_refs_with(&w(1), &json!({ "limit": 1 }), "ghd_r").await.unwrap();
    assert_eq!((one["refs"].as_array().unwrap().len(), one["total"].as_u64(), one["truncated"].as_bool()), (1, Some(4), Some(true)));
    assert!(remote_refs_with(&w(1), &json!({ "kind": "pulls" }), "ghd_r").await.is_err());

    // A branch of origin's into the depth-1 checkout, on its tracking ref.
    let got = git_fetch_with(&w(2), &json!({ "branch": "fix/ext" }), false, true).await.unwrap();
    assert_eq!((got["target_ref"].as_str(), got["remote_ref"].as_str(), got["commit"].as_str(), got["checked_out"].as_bool()), (Some("refs/remotes/origin/fix/ext"), Some("refs/heads/fix/ext"), Some(e1.as_str()), Some(false)), "{got}");
    assert_eq!(sh(&c, &["rev-parse", "refs/remotes/origin/fix/ext"]), e1);
    // Two commits past what the checkout holds: the one between bridged.
    sh(&dev, &["checkout", "-q", "-b", "feat/deep", "main"]);
    commit(&dev, "d1.txt", "d1\n", "D1");
    let d2 = commit(&dev, "d2.txt", "d2\n", "D2");
    sh(&dev, &["push", "-q", "origin", "feat/deep"]);
    let deep = git_fetch_with(&w(3), &json!({ "branch": "feat/deep" }), false, true).await.unwrap();
    assert_eq!((deep["bridged"].as_bool(), deep["bridged_commits"].as_u64(), deep["commit"].as_str()), (Some(true), Some(1), Some(d2.as_str())), "{deep}");
    assert_eq!(sh(&c, &["merge-base", &d2, &b0]), b0);
    assert_eq!(sh(&c, &["diff", "--name-only", &format!("{b0}..refs/remotes/origin/feat/deep")]), "d1.txt\nd2.txt");
    // An annotated tag, at its commit; origin's default branch unnamed.
    let tag = git_fetch_with(&w(4), &json!({ "tag": "v2" }), false, true).await.unwrap();
    assert_eq!((tag["target_ref"].as_str(), tag["commit"].as_str()), (Some("refs/tags/v2"), Some(e1.as_str())));
    assert_eq!(sh(&c, &["rev-parse", "refs/tags/v2^{commit}"]), e1);
    let main = git_fetch_with(&w(5), &json!({}), false, true).await.unwrap();
    assert_eq!((main["remote_ref"].as_str(), main["target_ref"].as_str()), (Some("refs/heads/main"), Some("refs/remotes/origin/main")));
    // A node from before `git_fetch_refs`: a branch on its handoff ref, never a tag.
    let old = git_fetch_with(&w(6), &json!({ "branch": "fix/ext" }), false, false).await.unwrap();
    assert_eq!(old["target_ref"].as_str(), Some("refs/pill/handoffs/origin/fix/ext"));
    assert_eq!(sh(&c, &["rev-parse", "refs/pill/handoffs/origin/fix/ext"]), e1);
    for args in [json!({ "tag": "v1" }), json!({ "branch": "fix/ext", "target_ref": "refs/remotes/origin/x" }), json!({ "branch": "fix/ext", "target_ref": "refs/tags/x" })] {
        assert!(git_fetch_with(&w(6), &args, false, false).await.unwrap_err().contains("update it"), "{args}");
    }
    // A reader: fetched, never checked out.
    assert_eq!(git_fetch_with(&w(7), &json!({ "branch": "fix/ext", "checkout": true }), true, true).await.unwrap_err(), READER_CHECKOUT);
    assert!(git_fetch_with(&w(7), &json!({ "branch": "fix/ext" }), true, true).await.is_ok());
    assert_eq!(sh(&c, &["rev-parse", "HEAD"]), b0, "nothing checked out");
    // Checked out when asked (a writer), detached at origin's commit.
    let out = git_fetch_with(&w(8), &json!({ "branch": "fix/ext", "checkout": true }), false, true).await.unwrap();
    assert_eq!(out["checked_out"].as_bool(), Some(true));
    assert_eq!(sh(&c, &["rev-parse", "HEAD"]), e1);
    // Names: both, none on origin, an option, a ref no fetch lands on.
    for (args, said) in [
        (json!({ "branch": "fix/ext", "tag": "v1" }), "not both"),
        (json!({ "branch": "feat/none" }), "origin has no branch"),
        (json!({ "tag": "v9" }), "origin has no tag"),
        (json!({ "branch": "--upload-pack=x" }), ""),
        (json!({ "branch": "fix/ext", "target_ref": "refs/notes/x" }), "not a ref a handoff lands on"),
    ] {
        let why = git_fetch_with(&w(9), &args, false, true).await.unwrap_err();
        assert!(why.contains(said), "{args}: {why}");
    }
    // A read takes any branch origin lists, though no write may name it.
    sh(&dev, &["push", "-q", "origin", "fix/ext:refs/heads/wip/Feat", "fix/ext:refs/heads/wip/v1", "fix/ext:refs/heads/origin/x"]);
    for (branch, landed) in [("wip/Feat", "refs/remotes/origin/wip/Feat"), ("refs/heads/wip/v1", "refs/remotes/origin/wip/v1"), ("origin/x", "refs/remotes/origin/origin/x")] {
        let got = git_fetch_with(&w(10), &json!({ "branch": branch }), false, true).await.unwrap();
        assert_eq!((got["target_ref"].as_str(), got["commit"].as_str()), (Some(landed), Some(e1.as_str())), "{branch}: {got}");
    }
    for branch in ["refs/tags/v1", "+fix/ext", "a..b"] {
        assert!(git_fetch_with(&w(10), &json!({ "branch": branch }), false, true).await.is_err(), "{branch}");
    }
    // A handoff never lands on origin's own refs.
    assert!(fetch_with(&w(9), &json!({ "branch": "fix/ext", "ref_name": "refs/tags/v1" })).await.is_err());
    // Nothing a fetch made is left in the hub's scratch.
    let left = std::fs::read_dir(store.scratch().unwrap()).unwrap().filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().starts_with("fetch-")).count();
    assert_eq!(left, 0);
}

/// `git_fetch` of a commit by its full id: what a shallow checkout lacks
/// under it bridged, onto a ref of its own any node takes (or the one
/// named), with no ref of origin's said; one name alone, and a full id.
#[tokio::test]
async fn a_commit_of_origins_is_fetched_by_its_id_into_a_shallow_checkout() {
    let tmp = Tmp::new();
    let (bare, dev, _a, b0, e1) = origin_world(&tmp);
    let c = tmp.0.join("work").join("c");
    sh(&tmp.0, &["clone", "-q", "--depth=1", &file_url(&bare), c.to_str().unwrap()]);
    // D2 is on no branch's tip, two commits past what the checkout holds.
    sh(&dev, &["checkout", "-q", "-b", "feat/deep", "main"]);
    let d1 = commit(&dev, "d1.txt", "d1\n", "D1");
    let d2 = commit(&dev, "d2.txt", "d2\n", "D2");
    commit(&dev, "d3.txt", "d3\n", "D3");
    sh(&dev, &["push", "-q", "origin", "feat/deep"]);
    let worker = thread_n(81);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(worker.clone(), c.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let w = |now: i64| flow_of(&store, &project, &origin, &node, &worker, false, now);
    let refs = || sh(&c, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/remotes/", "refs/tags/"]);
    let before = refs();

    let lands = format!("refs/pill/handoffs/commits/{}", &d2[..12]);
    let got = git_fetch_with(&w(1), &json!({ "commit": d2 }), false, true).await.unwrap();
    assert_eq!((got["target_ref"].as_str(), got["commit"].as_str(), got["checked_out"].as_bool()), (Some(lands.as_str()), Some(d2.as_str()), Some(false)), "{got}");
    assert_eq!((got["bridged"].as_bool(), got["bridged_commits"].as_u64(), got.get("remote_ref"), got.get("stale_cache"), got.get("warning")), (Some(true), Some(1), None, None, None), "{got}");
    assert_eq!(sh(&c, &["rev-parse", &lands]), d2);
    assert_eq!((sh(&c, &["merge-base", &d2, &b0]), sh(&c, &["rev-parse", &format!("{d2}~1")])), (b0.clone(), d1.clone()));
    assert_eq!(refs(), before, "no branch or tag of origin's moved");

    // Onto the ref named; and a node from before `git_fetch_refs`.
    for (n, target) in ["refs/pill/handoffs/blind-audit-341", "refs/heads/audit", "refs/remotes/origin/audit", "refs/tags/audit"].into_iter().enumerate() {
        let got = git_fetch_with(&w(2 + n as i64), &json!({ "commit": e1, "target_ref": target }), false, true).await.unwrap();
        assert_eq!((got["target_ref"].as_str(), got["commit"].as_str(), got.get("remote_ref")), (Some(target), Some(e1.as_str()), None), "{got}");
        assert_eq!(sh(&c, &["rev-parse", target]), e1);
    }
    let old = git_fetch_with(&w(7), &json!({ "commit": d1 }), false, false).await.unwrap();
    assert_eq!(old["target_ref"], json!(format!("refs/pill/handoffs/commits/{}", &d1[..12])));
    for target in ["refs/remotes/origin/x", "refs/tags/x"] {
        assert!(git_fetch_with(&w(8), &json!({ "commit": d1, "target_ref": target }), false, false).await.unwrap_err().contains("update it"), "{target}");
    }
    // A reader: fetched, never checked out; a writer's, detached at it.
    assert_eq!(git_fetch_with(&w(9), &json!({ "commit": d2, "checkout": true }), true, true).await.unwrap_err(), READER_CHECKOUT);
    assert!(git_fetch_with(&w(9), &json!({ "commit": d2 }), true, true).await.is_ok());
    assert_eq!(sh(&c, &["rev-parse", "HEAD"]), b0, "nothing checked out");
    let out = git_fetch_with(&w(10), &json!({ "commit": d2, "checkout": true }), false, true).await.unwrap();
    assert_eq!((out["checked_out"].as_bool(), sh(&c, &["rev-parse", "HEAD"])), (Some(true), d2.clone()));
    assert_eq!(sh(&c, &["rev-parse", "--abbrev-ref", "HEAD"]), "HEAD", "detached");

    let tag = sh(&dev, &["rev-parse", "v2"]);
    let none = "d".repeat(40);
    for (args, said) in [
        (json!({ "branch": "main", "tag": "v1" }), "name `branch` or `tag`, not both"),
        (json!({ "branch": "main", "commit": e1 }), "name `branch` or `commit`, not both"),
        (json!({ "tag": "v1", "commit": e1 }), "name `tag` or `commit`, not both"),
        (json!({ "branch": "main", "tag": "v1", "commit": e1 }), "name only one of `branch`, `tag` or `commit`"),
        (json!({ "commit": &e1[..12] }), "`commit` is a full 40-hex commit id"),
        (json!({ "commit": "A".repeat(40) }), "`commit` is a full 40-hex commit id"),
        (json!({ "commit": "--upload-pack=x" }), "`commit` is a full 40-hex commit id"),
        (json!({ "commit": ZERO_OID }), "the all-zero commit id names no commit"),
        (json!({ "commit": e1, "target_ref": "refs/notes/x" }), "not a ref a handoff lands on"),
        (json!({ "commit": tag }), "is a tag, not a commit"),
        (json!({ "commit": none }), "origin has no commit"),
        (json!({ "branch": e1 }), "pass `commit` instead of `branch`"),
    ] {
        let why = git_fetch_with(&w(11), &args, false, true).await.unwrap_err();
        assert!(why.contains(said), "{args}: {why}");
    }
}

/// A commit is never served from the hub's cache, which holds it here:
/// origin away (its CLI, or for a while) says so, and nothing lands.
#[tokio::test]
async fn git_fetch_of_a_commit_never_comes_from_the_cache_while_origin_is_away() {
    let tmp = Tmp::new();
    let w = away_world(&tmp, 1, true).await;
    let repo = &w.at_b2[0];
    let thread = thread_n(82);
    let node = EngineNode { repos: HashMap::from([(thread.clone(), repo.clone())]), dir: tmp.0.join("node"), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let get = |remotes: WarmOrigin| {
        let (node, thread, args) = (&node, thread.clone(), json!({ "commit": w.b1 }));
        let (store, project) = (w.store.clone(), w.project.clone());
        async move {
            let flow = Flow { takes_bridge_multipack: true, store, project, thread, policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 10, node, remotes: &remotes };
            git_fetch_with(&flow, &args, false, true).await
        }
    };
    assert!(hub_git().has_connected_commit(&w.store.cache_path(w.project.as_str(), &w.url), &w.b1));
    let why = get(WarmOrigin::cli_offline(&w.url)).await.unwrap_err();
    assert!(why.contains(&format!("could not fetch commit `{}`", w.b1)) && why.contains(OFFLINE), "{why}");
    origin_failing(&w.url, &tmp.0.join("failing"), "fatal: unable to access 'https://forge.invalid/a.git/': The requested URL returned error: 502");
    let why = get(WarmOrigin::public(&w.url)).await.unwrap_err();
    assert!(why.contains("502"), "{why}");
    assert!(!holds_handoff(repo));
}

#[tokio::test]
async fn tags_are_listed_by_a_projects_threads_and_pushed_or_deleted_by_the_hive_alone() {
    let tmp = Tmp::new();
    let (bare, _dev, a, b0, e1) = origin_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let (hive, worker) = (thread_n(90), thread_n(91));
    let repos: HashMap<ThreadId, PathBuf> = [&hive, &worker].into_iter().map(|t| (t.clone(), a.clone())).collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let as_of = |thread: &ThreadId, policy: PushPolicy, now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: thread.clone(), policy, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &origin };
    let w = |now: i64| as_of(&worker, PushPolicy::WipOnly, now);
    let h = |now: i64| as_of(&hive, PushPolicy::AnyBranch, now);

    // Listed by a worker; never pushed or deleted by one, nor listed by a
    // thread that may push nothing.
    let listed = tag_with(&w(1), &json!({})).await.unwrap();
    assert_eq!(listed["total"].as_u64(), Some(2), "{listed}");
    assert_eq!((listed["tags"][1]["tag"].as_str(), listed["tags"][1]["commit"].as_str(), listed["tags"][1]["annotated"].as_bool()), (Some("v2"), Some(e1.as_str()), Some(true)));
    for args in [json!({ "action": "push", "tag": "snap-3", "commit": b0 }), json!({ "action": "delete", "tag": "v1" })] {
        assert_eq!(tag_with(&w(2), &args).await.unwrap_err(), TAG_REFUSED, "{args}");
    }
    assert_eq!(tag_with(&as_of(&worker, PushPolicy::Denied, 2), &json!({})).await.unwrap_err(), TAG_LIST_REFUSED);
    assert!(tag_with(&h(2), &json!({ "action": "rename" })).await.is_err());
    assert_eq!(tag_on(&bare, "v1").as_deref(), Some(b0.as_str()));

    // The Hive: an annotated tag at a published handoff's commit.
    publish_with(&h(3), &json!({}), "gho_t".into()).await.unwrap();
    let pushed = tag_with(&h(4), &json!({ "action": "push", "tag": "snap-3", "handoff_id": "gho_t", "message": "Release three" })).await.unwrap();
    assert_eq!((pushed["commit"].as_str(), pushed["annotated"].as_bool(), pushed["ref"].as_str()), (Some(c1.as_str()), Some(true), Some("refs/tags/snap-3")), "{pushed}");
    assert_eq!(tag_on(&bare, "snap-3").as_deref(), Some(c1.as_str()));
    // Its bundle let go, a tag, a push and a fetch each say so alike, and
    // never where the hub keeps it.
    publish_with(&h(3), &json!({}), "gho_gone".into()).await.unwrap();
    std::fs::remove_file(store.bundle_path(project.as_str(), "gho_gone")).unwrap();
    for why in [
        tag_with(&h(4), &json!({ "action": "push", "tag": "snap-5", "handoff_id": "gho_gone" })).await.unwrap_err(),
        push_with(&h(4), &json!({ "handoff": "gho_gone", "remote_branch": "feat/gone" }), "ghp_gone".into()).await.unwrap_err(),
        fetch_with(&h(4), &json!({ "handoff": "gho_gone" })).await.unwrap_err(),
    ] {
        assert_eq!(why, "handoff gho_gone's bundle is gone from the hub: publish it again");
    }
    assert_eq!((tag_on(&bare, "snap-5"), on_origin(&bare, "feat/gone")), (None, None));
    let why = fetch_with(&h(4), &json!({ "handoff": "gho_never" })).await.unwrap_err();
    assert!(why.contains("14 days") && why.contains("for space"), "{why}");
    // A lightweight one at a commit origin holds; never over an existing tag.
    let light = tag_with(&h(5), &json!({ "action": "push", "tag": "snap-4", "commit": e1 })).await.unwrap();
    assert_eq!((light["annotated"].as_bool(), light["object"].as_str()), (Some(false), Some(e1.as_str())));
    let why = tag_with(&h(6), &json!({ "action": "push", "tag": "snap-3", "commit": e1 })).await.unwrap_err();
    assert!(why.contains("never overwritten"), "{why}");
    // A release tag: never pushed nor deleted, the Hive's call too; a
    // Redpill build's is.
    for args in [
        json!({ "action": "push", "tag": "v1.4.0", "commit": e1 }),
        json!({ "action": "push", "tag": "V2.0.0", "commit": e1 }),
        json!({ "action": "push", "tag": "v1", "commit": e1 }),
        json!({ "action": "delete", "tag": "v1" }),
        json!({ "action": "delete", "tag": "refs/tags/v2", "expected_sha": e1 }),
    ] {
        let why = tag_with(&h(6), &args).await.unwrap_err();
        assert!(why.contains("release tag") && why.contains("the Hive's call too"), "{args}: {why}");
    }
    assert_eq!((tag_on(&bare, "v1").as_deref(), tag_on(&bare, "v2").as_deref(), tag_on(&bare, "v1.4.0")), (Some(b0.as_str()), Some(e1.as_str()), None));
    tag_with(&h(6), &json!({ "action": "push", "tag": "v1.4.0-redpill.1", "commit": e1 })).await.unwrap();
    assert_eq!(tag_on(&bare, "v1.4.0-redpill.1").as_deref(), Some(e1.as_str()));
    assert_eq!(tag_with(&h(6), &json!({ "action": "delete", "tag": "v1.4.0-redpill.1" })).await.unwrap()["deleted"].as_bool(), Some(true));
    // A tag never takes a branch's name: a protected one, or one origin has.
    for (tag, said) in [("main", "protected branch"), ("Release/2", "protected branch"), ("fix/ext", "names a branch on origin")] {
        let why = tag_with(&h(6), &json!({ "action": "push", "tag": tag, "commit": e1 })).await.unwrap_err();
        assert!(why.contains(said), "{tag}: {why}");
        assert_eq!(tag_on(&bare, tag), None, "{tag}");
    }
    for (args, said) in [
        (json!({ "action": "push", "tag": "snap-5", "commit": "d".repeat(40) }), "origin holds no commit"),
        (json!({ "action": "push", "tag": "snap-5", "commit": e1, "handoff_id": "gho_t" }), "not both"),
        (json!({ "action": "push", "tag": "snap-5" }), "name what the tag points at"),
        (json!({ "action": "push", "tag": "snap-5", "commit": &e1[..12] }), "full 40-hex"),
        (json!({ "action": "push", "tag": "a..b", "commit": e1 }), ""),
        (json!({ "action": "push" }), "name the tag"),
    ] {
        let why = tag_with(&h(7), &args).await.unwrap_err();
        assert!(why.contains(said), "{args}: {why}");
    }
    // Deleted, leased: refused off its commit, gone at it.
    let why = tag_with(&h(8), &json!({ "action": "delete", "tag": "snap-4", "expected_sha": b0 })).await.unwrap_err();
    assert!(why.contains("lease mismatch"), "{why}");
    let gone = tag_with(&h(9), &json!({ "action": "delete", "tag": "snap-4", "expected_sha": e1 })).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["old"].as_str()), (Some(true), Some(e1.as_str())));
    assert_eq!(tag_on(&bare, "snap-4"), None);
    let again = tag_with(&h(10), &json!({ "action": "delete", "tag": "snap-4" })).await.unwrap();
    assert_eq!(again["deleted"].as_bool(), Some(false));
    // The cache keeps no ref a tag push took a handoff in under.
    let cache = store.cache_path(project.as_str(), &file_url(&bare));
    let kept = std::process::Command::new("git").args(["--git-dir", cache.to_str().unwrap(), "for-each-ref", "refs/pill/handoffs/"]).output().unwrap();
    assert!(String::from_utf8_lossy(&kept.stdout).trim().is_empty());
}

#[tokio::test]
async fn a_repository_with_no_ai_attribution_takes_no_tag_at_an_ai_commit_or_with_an_ai_message() {
    let tmp = Tmp::new();
    let (bare, _dev, a, _b0, e1) = origin_world(&tmp);
    let ai = {
        std::fs::write(a.join("ai.txt"), "ai\n").unwrap();
        sh(&a, &["add", "--", "ai.txt"]);
        sh(&a, &["commit", "-q", "-m", "feat: ai\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"]);
        sh(&a, &["rev-parse", "HEAD"])
    };
    let hive = thread_n(95);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(hive.clone(), a.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let strict = StrictOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let h = |now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: hive.clone(), policy: PushPolicy::AnyBranch, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &strict };
    publish_with(&h(1), &json!({}), "gho_ai".into()).await.unwrap();
    let why = tag_with(&h(2), &json!({ "action": "push", "tag": "snap-9", "handoff_id": "gho_ai" })).await.unwrap_err();
    assert!(why.contains(&ai[..12]) && why.contains("`no_ai_attribution` enabled"), "{why}");
    let why = tag_with(&h(3), &json!({ "action": "push", "tag": "snap-9", "commit": e1, "message": "Nine\n\nGenerated-by: Gemini" })).await.unwrap_err();
    assert!(why.contains("message carries AI attribution"), "{why}");
    assert_eq!(tag_on(&bare, "snap-9"), None);
    // A clean commit and message go up.
    tag_with(&h(4), &json!({ "action": "push", "tag": "snap-9", "commit": e1, "message": "Nine" })).await.unwrap();
    assert_eq!(tag_on(&bare, "snap-9").as_deref(), Some(e1.as_str()));
}

#[test]
fn the_origin_tools_are_held_as_each_reads_or_writes() {
    for (tool, reads) in [(REMOTE_REFS, true), (GIT_FETCH, true), (GIT_TAG, false)] {
        let spec = specs().into_iter().find(|s| s.name == tool).unwrap();
        assert_eq!(spec.reads, reads, "{tool}");
        assert!(is_tool(tool) && crate::tools::long_poll(tool, &json!({})), "{tool}");
        assert!(pill_proto::tool_run::HUB_OWN_TOOLS.contains(&tool) && crate::tools::WORKER_TOOLS.contains(&tool), "{tool}");
    }
    // A contact's conversation never reads origin; a reader does.
    assert_eq!(may_read(Some(CONTACT_DENIAL)).unwrap_err(), READ_REFUSED);
    assert_eq!(CONTACT_DENIAL, "contact conversation");
    assert!(may_read(Some("read-only role")).is_ok() && may_read(None).is_ok());
    // A tag's push or deletion is the Hive's alone; a list any pusher's.
    assert_eq!(tag_gate(PushPolicy::WipOnly, &json!({})), Ok(TagAction::List));
    assert_eq!(tag_gate(PushPolicy::AnyBranch, &json!({ "action": "push", "tag": "snap-1" })), Ok(TagAction::Push));
    assert_eq!(tag_gate(PushPolicy::AnyBranch, &json!({ "action": "push", "tag": "v1.4.0-redpill.1" })), Ok(TagAction::Push));
    assert_eq!(tag_gate(PushPolicy::AnyBranch, &json!({ "action": "delete", "tag": "nightly-1" })), Ok(TagAction::Delete));
    // A release tag, for the Hive too; a protected branch's name, never a tag's.
    for args in [json!({ "action": "push", "tag": "v1.4.0" }), json!({ "action": "push", "tag": "V2.0.0" }), json!({ "action": "delete", "tag": "v1.4.0" }), json!({ "action": "delete", "tag": "refs/tags/V2.0.0" })] {
        assert!(tag_gate(PushPolicy::AnyBranch, &args).unwrap_err().contains("release tag"), "{args}");
    }
    for tag in ["main", "MASTER", "release/1"] {
        assert!(tag_gate(PushPolicy::AnyBranch, &json!({ "action": "push", "tag": tag })).unwrap_err().contains("protected branch"), "{tag}");
    }
    assert_eq!(tag_gate(PushPolicy::WipOnly, &json!({ "action": "delete", "tag": "v1" })).unwrap_err(), TAG_REFUSED);
    assert_eq!(tag_gate(PushPolicy::Denied, &json!({ "action": "push", "tag": "v1" })).unwrap_err(), TAG_REFUSED);
    assert!(tag_gate(PushPolicy::AnyBranch, &json!({ "action": "push", "tag": "--x" })).is_err());
    assert!(tag_gate(PushPolicy::AnyBranch, &json!({ "action": "delete" })).is_err());
}

// ------------------------------------------------- a sleep's checkpoint

#[test]
fn a_threads_kept_handoff_of_a_commit_is_found_only_while_live_on_disk_and_its_own() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let (p1, p2) = ("prj_01JD0000000000000000000001", "prj_01JD0000000000000000000002");
    let thread = "thr_01JD0000000000000000000009";
    let (repo, sha) = ("https://github.com/o/r", "a".repeat(40));
    keep(&store, &tmp, &handoff("gho_old", p1, "feat/x", &sha, 1_000));
    keep(&store, &tmp, &handoff("gho_new", p1, "feat/x", &sha, 2_000));
    let base = "b".repeat(40);
    let found = |project: &str, thread: &str, branch: &str, commit: &str, now: i64| store.find_for_thread_commit(project, thread, repo, branch, commit, &base, now).unwrap().map(|h| h.id);
    // The newest of that thread's, of that branch at that commit.
    assert_eq!(found(p1, thread, "feat/x", &sha, 3_000).as_deref(), Some("gho_new"));
    // Another project's, thread's, branch's or commit's: none.
    assert_eq!(found(p2, thread, "feat/x", &sha, 3_000), None);
    assert_eq!(found(p1, "thr_01JD0000000000000000000008", "feat/x", &sha, 3_000), None);
    assert_eq!(found(p1, thread, "feat/y", &sha, 3_000), None);
    assert_eq!(found(p1, thread, "feat/x", &"b".repeat(40), 3_000), None);
    assert_eq!(store.find_for_thread_commit(p1, thread, "https://github.com/o/other", "feat/x", &sha, &base, 3_000).unwrap(), None);
    // The same commit on another base (a stacked publish): never the same.
    assert_eq!(store.find_for_thread_commit(p1, thread, repo, "feat/x", &sha, &"d".repeat(40), 3_000).unwrap(), None);
    // A publish of it beside an older checkpoint's: the publish first.
    let mut auto = handoff("gho_auto", p1, "feat/x", &sha, 2_200);
    auto.auto = true;
    keep(&store, &tmp, &auto);
    assert_eq!(found(p1, thread, "feat/x", &sha, 3_000).as_deref(), Some("gho_new"), "a published one is reused before the hub's own");
    // Its bundle gone from disk: the older one, still there.
    std::fs::remove_file(store.bundle_path(p1, "gho_new")).unwrap();
    assert_eq!(found(p1, thread, "feat/x", &sha, 3_000).as_deref(), None, "the newest row's bundle is gone: none is offered in its place");
    keep(&store, &tmp, &handoff("gho_newer", p1, "feat/x", &sha, 2_500));
    assert_eq!(found(p1, thread, "feat/x", &sha, 3_000).as_deref(), Some("gho_newer"));
    // Past its fourteen days: none.
    assert_eq!(found(p1, thread, "feat/x", &sha, 2_500 + TTL_MS), None);
}

/// Never answers: a sandbox that hangs.
struct SilentNode;

/// What a machine lists for a checkpoint, held to what the hub takes: a
/// name or commit Git must never be handed fails the list whole (so
/// nothing is let go for it), one listed twice is kept once, and more than
/// the most is taken for a list cut short.
#[tokio::test]
async fn a_checkpoints_list_of_branches_is_held_to_what_the_hub_takes() {
    struct Says(pill_proto::wire::GitCheckpointBranchesResult);
    impl NodeLink for Says {
        fn ask<'a>(&'a self, _order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
            Box::pin(std::future::ready(Ok(NodeFrame::GitCheckpointBranchesResult(self.0.clone()))))
        }
    }
    use pill_proto::wire::GitCheckpointBranchesResult;
    let tmp = Tmp::new();
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let thread = thread_n(1);
    let at = checkpoint_of(&store, &project, &thread, "gho_l", 1_000, CHECKPOINT_BUNDLE_MOST, Duration::from_secs(5));
    let branch = |name: &str| GitCheckpointBranch { branch: name.into(), commit: "a".repeat(40), base_commit: "b".repeat(40), detached: false, dirty: false };
    let said = |branches: Vec<GitCheckpointBranch>| GitCheckpointBranchesResult { branches, origin_url: Some("https://x:KEY@github.com/o/r.git".into()), ..Default::default() };

    let good = checkpoint_branches_with(&Says(said(vec![branch("x"), branch("x"), branch("y")])), &at).await.unwrap().unwrap();
    assert_eq!((good.repo.as_str(), good.branches.len(), good.partial), ("https://github.com/o/r", 2, false));
    for bad in [branch("--output=/tmp/x"), GitCheckpointBranch { commit: "--all".into(), ..branch("x") }, GitCheckpointBranch { base_commit: "HEAD".into(), ..branch("x") }] {
        assert!(checkpoint_branches_with(&Says(said(vec![branch("y"), bad])), &at).await.is_err());
    }
    let many = checkpoint_branches_with(&Says(said((0..20).map(|n| branch(&format!("b{n}"))).collect())), &at).await.unwrap().unwrap();
    assert_eq!((many.branches.len(), many.partial), (GIT_CHECKPOINT_BRANCHES_MOST, true));
    // A name left out is kept as it is said, one past any branch's length
    // not at all: the list is then one cut short.
    let left = |omitted: Vec<String>| GitCheckpointBranchesResult { omitted, ..said(vec![branch("x")]) };
    let named = checkpoint_branches_with(&Says(left(vec!["old".into(), "n".repeat(256)])), &at).await.unwrap().unwrap();
    assert_eq!((named.omitted.len(), named.partial), (2, false));
    let long = checkpoint_branches_with(&Says(left(vec!["old".into(), "n".repeat(257)])), &at).await.unwrap().unwrap();
    assert_eq!((long.omitted, long.partial), (vec!["old".to_owned()], true));
    let none = GitCheckpointBranchesResult { error: Some("/w is in no Git working tree".into()), ..Default::default() };
    assert_eq!(checkpoint_branches_with(&Says(none), &at).await, Ok(None));
    let failed = GitCheckpointBranchesResult { error: Some("git rev-list failed: x".into()), ..Default::default() };
    assert!(checkpoint_branches_with(&Says(failed), &at).await.is_err());

    // Too large, as the machine and the hub say it: never tried again for
    // the same commits. No other refusal is.
    assert!(checkpoint_too_large("the bundle of `x` is 17 MiB, past the 16 MiB a handoff carries: publish fewer or smaller commits"));
    assert!(checkpoint_too_large("the bundle of `x` is 17 MiB, past the 16 MiB a checkpoint keeps"));
    assert!(!checkpoint_too_large("the machine did not answer in time") && !checkpoint_too_large("the bundle's digest does not match"));
}

/// A listed branch the thread's handoff already holds at that commit is
/// kept by it with nothing asked of the machine; a detached commit is
/// bundled and kept under its made name.
#[tokio::test]
async fn a_listed_branch_kept_already_asks_nothing_of_the_machine() {
    let tmp = Tmp::new();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let work = tmp.0.join("work");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), work.to_str().unwrap()]);
    sh(&work, &["checkout", "-q", "-b", "main"]);
    commit(&work, "README.md", "hi\n", "B0");
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["checkout", "-q", "--detach"]);
    let head = commit(&work, "x.txt", "x\n", "X");
    let thread = thread_n(1);
    let node = EngineNode { repos: HashMap::from([(thread.clone(), work.clone())]), dir: tmp.0.clone(), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let at = |id: &str, now: i64| checkpoint_of(&store, &project, &thread, id, now, CHECKPOINT_BUNDLE_MOST, Duration::from_secs(30));
    let listed = Git::default().list_checkpoint_candidates(&work, &tmp.0).unwrap();
    let repo = normal_url(listed.origin_url.as_deref().unwrap());
    let [branch] = listed.branches.as_slice() else { panic!("{listed:?}") };

    let CheckpointOutcome::Saved { handoff, reused } = checkpoint_branch_with(&node, &at("gho_1", 1_000), &repo, branch).await else { panic!("not kept") };
    assert_eq!((handoff.id.as_str(), handoff.branch.as_str(), handoff.commit.as_str(), handoff.dirty, reused), ("gho_1", format!("detached-{}", &head[..12]).as_str(), head.as_str(), false, false));
    // The same again of a machine that answers nothing: kept, its changes
    // as they were listed.
    let edited = GitCheckpointBranch { dirty: true, ..branch.clone() };
    let CheckpointOutcome::Saved { handoff, reused } = checkpoint_branch_with(&SilentNode, &at("gho_2", 2_000), &repo, &edited).await else { panic!("not kept") };
    assert_eq!((handoff.id.as_str(), handoff.dirty, reused), ("gho_1", true, true));
    assert_eq!(handoff_rows(&store, &project).len(), 1);
}

/// Polls `keeping` once, no one waiting on it: whether it is done.
fn polled<T>(keeping: &mut Pin<Box<dyn Future<Output = T> + '_>>) -> Option<T> {
    match keeping.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
        std::task::Poll::Ready(done) => Some(done),
        std::task::Poll::Pending => None,
    }
}

/// A checkpoint whose caller is dropped as it is kept (a refresh a sleep
/// cuts short) leaves no row and no bundle: before its insert begins, once
/// its bundle is in place and its row is not, in the middle of the row
/// going in, or once it is in and before the caller hears. The first two
/// never put a row in at all, so no pass after can find one to reuse; the
/// others have it out before the caller lets go of what it holds (its
/// thread's pass). One its caller hears of stays.
#[test]
fn a_checkpoint_given_up_as_it_is_kept_leaves_nothing_behind() {
    let tmp = Tmp::new();
    let store = Arc::new(Store::open(&tmp.0).unwrap());
    let p = "prj_01JD0000000000000000000001";
    // Every row ever put in, whatever became of it.
    store.db().execute_batch("CREATE TABLE ever (id TEXT); CREATE TRIGGER noted AFTER INSERT ON git_handoffs BEGIN INSERT INTO ever VALUES (NEW.id); END;").unwrap();
    let ever = |id: &str| store.db().query_row("SELECT COUNT(*) FROM ever WHERE id = ?1", [id], |row| row.get::<_, i64>(0)).unwrap() > 0;
    // One thread for what blocks, so what is given it runs in order.
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().max_blocking_threads(1).build().unwrap();
    let _in = rt.enter();
    let settled = || rt.block_on(tokio::task::spawn_blocking(|| ())).unwrap();
    let new = |id: &str| {
        let mut h = handoff(id, p, "feat/x", &"a".repeat(40), 1_000);
        h.auto = true;
        let incoming = tmp.0.join(format!("in-{id}"));
        std::fs::write(&incoming, b"abc").unwrap();
        (h, incoming)
    };
    // As a pass looks for one to reuse.
    let found = || store.find_for_thread_commit(p, "thr_01JD0000000000000000000009", "https://github.com/o/r", "feat/x", &"a".repeat(40), &"b".repeat(40), 2_000).unwrap().map(|h| h.id);
    let gone = |id: &str| store.get(p, id, 2_000).unwrap().is_none() && !store.bundle_path(p, id).exists();
    let until = |what: &str, look: &dyn Fn() -> bool| {
        let until = std::time::Instant::now() + Duration::from_secs(20);
        while !look() {
            assert!(std::time::Instant::now() < until, "waited for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    let (h, incoming) = new("gho_before");
    let (free, held) = std::sync::mpsc::channel::<()>();
    tokio::task::spawn_blocking(move || held.recv());
    let mut keeping: Pin<Box<dyn Future<Output = _> + '_>> = Box::pin(insert_or_undo(&store, &h, &incoming));
    assert!(polled(&mut keeping).is_none());
    drop(keeping);
    free.send(()).unwrap();
    settled();
    assert!(gone("gho_before") && !ever("gho_before"));

    let (h, incoming) = new("gho_placed");
    let mut keeping: Pin<Box<dyn Future<Output = _> + '_>> = Box::pin(insert_or_undo(&store, &h, &incoming));
    let db = store.db();
    assert!(polled(&mut keeping).is_none());
    until("its bundle to be in place", &|| store.bundle_path(p, "gho_placed").exists());
    // Given up at once, though the store is held.
    drop(keeping);
    drop(db);
    assert_eq!(found(), None, "none to reuse from the moment it is given up");
    settled();
    assert!(gone("gho_placed") && !ever("gho_placed"), "no row was ever put in");

    // Another holds the file: the row's insert waits for it, begun.
    let (h, incoming) = new("gho_during");
    let other = Connection::open(tmp.0.join(DB_FILE)).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let mut keeping: Pin<Box<dyn Future<Output = _> + '_>> = Box::pin(insert_or_undo(&store, &h, &incoming));
    assert!(polled(&mut keeping).is_none());
    until("its insert to begin", &|| store.bundle_path(p, "gho_during").exists() && store.db.try_lock().is_err());
    let let_go = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        other.execute_batch("ROLLBACK").unwrap();
    });
    drop(keeping);
    assert_eq!(found(), None, "none to reuse once its caller is gone");
    let_go.join().unwrap();
    settled();
    assert!(gone("gho_during"));

    /// Looks as it is let go.
    struct Pass<F: Fn()>(F);
    impl<F: Fn()> Drop for Pass<F> {
        fn drop(&mut self) {
            (self.0)();
        }
    }
    let (h, incoming) = new("gho_after");
    let looked = std::cell::Cell::new(false);
    let mut keeping: Pin<Box<dyn Future<Output = _> + '_>> = Box::pin(async {
        let _pass = Pass(|| looked.set(gone("gho_after") && found().is_none()));
        insert_or_undo(&store, &h, &incoming).await
    });
    assert!(polled(&mut keeping).is_none());
    settled();
    assert_eq!(found().as_deref(), Some("gho_after"), "in, its caller not told");
    drop(keeping);
    assert!(looked.get(), "out before what its caller holds is let go of");

    let (h, incoming) = new("gho_kept");
    rt.block_on(insert_or_undo(&store, &h, &incoming)).unwrap();
    settled();
    assert!(!gone("gho_kept") && ever("gho_kept"));
}

/// [`EngineNode`], noting whether each export was told to leave the working
/// tree be.
struct SkipsNode {
    inner: EngineNode,
    skips: Mutex<Vec<bool>>,
}

impl NodeLink for SkipsNode {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        if let HubFrame::GitBundleExport(o) = &order {
            self.skips.lock().unwrap().push(o.skip_dirty);
        }
        Box::pin(std::future::ready(self.inner.answer(order)))
    }
}

/// A whole checkpoint dropped once its handoff is in the store, before it
/// says so, leaves none; run again it is kept. A listed branch's export
/// leaves the working tree be, its changes said as they were listed; the
/// one checked out's looks.
#[test]
fn a_whole_checkpoint_given_up_leaves_no_handoff_and_a_listed_one_skips_the_working_tree() {
    let tmp = Tmp::new();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let work = tmp.0.join("work");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), work.to_str().unwrap()]);
    sh(&work, &["checkout", "-q", "-b", "main"]);
    commit(&work, "README.md", "hi\n", "B0");
    sh(&work, &["push", "-q", "origin", "main"]);
    sh(&work, &["checkout", "-q", "-b", "feat/x"]);
    commit(&work, "x.txt", "x\n", "X");
    std::fs::write(work.join("README.md"), "changed\n").unwrap();
    let thread = thread_n(1);
    let inner = EngineNode { repos: HashMap::from([(thread.clone(), work.clone())]), dir: tmp.0.clone(), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let node = SkipsNode { inner, skips: Mutex::default() };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().max_blocking_threads(1).build().unwrap();
    let _in = rt.enter();
    let at = |id: &str| checkpoint_of(&store, &project, &thread, id, 1_000, CHECKPOINT_BUNDLE_MOST, Duration::from_secs(30));
    let listed = Git::default().list_checkpoint_candidates(&work, &tmp.0).unwrap();
    let repo = normal_url(listed.origin_url.as_deref().unwrap());
    let [branch] = listed.branches.as_slice() else { panic!("{listed:?}") };
    assert!(branch.dirty);

    let first = at("gho_1");
    let mut keeping: Pin<Box<dyn Future<Output = _> + '_>> = Box::pin(checkpoint_branch_with(&node, &first, &repo, branch));
    for _ in 0..20 {
        if !handoff_rows(&store, &project).is_empty() {
            break;
        }
        assert!(polled(&mut keeping).is_none(), "its handoff is seen in the store before it is told of");
        rt.block_on(tokio::task::spawn_blocking(|| ())).unwrap();
    }
    assert_eq!(handoff_rows(&store, &project).len(), 1);
    drop(keeping);
    assert!(handoff_rows(&store, &project).is_empty() && !store.bundle_path(project.as_str(), "gho_1").exists());

    let kept = rt.block_on(checkpoint_branch_with(&node, &at("gho_2"), &repo, branch));
    assert!(matches!(&kept, CheckpointOutcome::Saved { handoff, reused: false } if handoff.id == "gho_2" && handoff.dirty), "{kept:?}");
    let alone = rt.block_on(checkpoint_with(&node, &at("gho_3")));
    assert!(matches!(&alone, CheckpointOutcome::Saved { handoff, reused: true } if handoff.dirty), "{alone:?}");
    assert_eq!(*node.skips.lock().unwrap(), [true, true, false]);
}

/// A thread's own unpushed checkpoints all go at once, whatever project
/// each is in, bundles and all: never what it published, one ever pushed,
/// or another thread's. Only the hub's own are counted, each once.
#[test]
fn a_threads_unpushed_checkpoints_all_go_and_only_the_hubs_own_are_counted() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let (p1, p2) = ("prj_01JD0000000000000000000001", "prj_01JD0000000000000000000002");
    let (thread, other) = ("thr_01JD0000000000000000000009", "thr_01JD0000000000000000000008");
    for (id, project, by, auto) in [("gho_a", p1, thread, true), ("gho_b", p2, thread, true), ("gho_pub", p1, thread, false), ("gho_pushed", p1, thread, true), ("gho_theirs", p1, other, true)] {
        let mut h = handoff(id, project, "feat/x", &"a".repeat(40), 1_000);
        (h.source_thread, h.auto, h.bundle_bytes) = (by.into(), auto, 100);
        keep(&store, &tmp, &h);
    }
    let ids = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect();
    assert_eq!(store.auto_bytes_of(&ids(&["gho_a", "gho_b", "gho_pub", "gho_none"])).unwrap(), 200);
    store
        .record_push(&PushRecord { id: "ghp_1".into(), project: p1.into(), thread: thread.into(), parent: None, item: None, handoff: "gho_pushed".into(), repo: "https://github.com/o/r".into(), remote_ref: "refs/heads/wip/x".into(), old: None, new: "a".repeat(40), at: 1_000, any_branch: Some(false), pusher_seen: true, item_seen: true })
        .unwrap();
    assert_eq!(store.delete_auto_for_thread_unpushed(thread).unwrap(), 2);
    for (id, project, left) in [("gho_a", p1, false), ("gho_b", p2, false), ("gho_pub", p1, true), ("gho_pushed", p1, true), ("gho_theirs", p1, true)] {
        assert_eq!((store.get(project, id, 2_000).unwrap().is_some(), store.bundle_path(project, id).is_file()), (left, left), "{id}");
    }
    assert_eq!(store.delete_auto_for_thread_unpushed(thread).unwrap(), 0);
}

impl NodeLink for SilentNode {
    fn ask<'a>(&'a self, _order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        Box::pin(std::future::pending())
    }
}

/// A checkpoint of `thread`'s folder, by `id`, at `now`, within `wait`.
fn checkpoint_of<'a>(store: &Arc<Store>, project: &'a ProjectId, thread: &'a ThreadId, id: &str, now: i64, max_bytes: u64, wait: Duration) -> Checkpoint<'a> {
    Checkpoint {
        store: store.clone(),
        project,
        thread,
        folder: None,
        item: None,
        note: "auto-checkpoint before sandbox sleep",
        max_bytes,
        deadline: tokio::time::Instant::now() + wait,
        step_wait: wait,
        now,
        id: id.into(),
    }
}

fn handoff_rows(store: &Store, project: &ProjectId) -> Vec<Handoff> {
    store.list(project.as_str(), &Filter { limit: 100, include_auto: true, ..Default::default() }, 0).unwrap()
}

#[tokio::test]
async fn a_sleeps_checkpoint_keeps_committed_work_once_and_says_when_there_is_none() {
    let tmp = Tmp::new();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    let b0 = commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let a = work.join("a");
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), a.to_str().unwrap()]);
    let plain_dir = work.join("plain");
    std::fs::create_dir_all(&plain_dir).unwrap();
    let c = work.join("c");
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), c.to_str().unwrap()]);

    let (ta, tp, tc) = (thread_n(1), thread_n(2), thread_n(3));
    let mut repos = HashMap::new();
    repos.insert(ta.clone(), a.clone());
    repos.insert(tp.clone(), plain_dir.clone());
    repos.insert(tc.clone(), c.clone());
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let wait = Duration::from_secs(30);

    // Nothing past its base yet: clean, nothing kept. No repository: no repo.
    let clean = checkpoint_with(&node, &checkpoint_of(&store, &project, &ta, "gho_c0", 1_000, CHECKPOINT_BUNDLE_MOST, wait)).await;
    assert_eq!(clean, CheckpointOutcome::Clean { branch: Some("main".into()) });
    let none = checkpoint_with(&node, &checkpoint_of(&store, &project, &tp, "gho_c1", 1_000, CHECKPOINT_BUNDLE_MOST, wait)).await;
    assert_eq!(none, CheckpointOutcome::NoRepo);
    assert!(handoff_rows(&store, &project).is_empty());

    // Two commits past it (one large enough to be read in pieces), an
    // untracked file and an uncommitted edit beside them.
    sh(&a, &["checkout", "-q", "-b", "feat/sleepy"]);
    commit(&a, "lib.txt", "one\n", "C1");
    std::fs::write(a.join("blob.bin"), noise(700 << 10)).unwrap();
    sh(&a, &["add", "--", "blob.bin"]);
    sh(&a, &["commit", "-q", "-m", "C2"]);
    let c2 = sh(&a, &["rev-parse", "HEAD"]);
    std::fs::write(a.join("untracked.txt"), "never bundled\n").unwrap();
    std::fs::write(a.join("README.md"), "hi\nedited, never committed\n").unwrap();

    let saved = checkpoint_with(&node, &checkpoint_of(&store, &project, &ta, "gho_s1", 2_000, CHECKPOINT_BUNDLE_MOST, wait)).await;
    let CheckpointOutcome::Saved { handoff, reused } = saved else { panic!("{saved:?}") };
    assert!(!reused);
    assert_eq!((handoff.id.as_str(), handoff.branch.as_str(), handoff.commit.as_str(), handoff.base_commit.as_str()), ("gho_s1", "feat/sleepy", c2.as_str(), b0.as_str()));
    assert_eq!((handoff.commit_count, handoff.dirty, handoff.item.as_deref(), handoff.auto), (2, true, None, true), "a backup: the hub's own, for no item");
    assert_eq!(handoff.source_thread, ta.to_string());
    assert_eq!(handoff.note.as_deref(), Some("auto-checkpoint before sandbox sleep"));
    assert!(handoff.bundle_bytes > GIT_HANDOFF_INLINE_MOST, "read in pieces through a staged token");
    assert!(node.exports.lock().unwrap().is_empty(), "the staged bundle was let go once read");
    let kept = store.bundle_path(project.as_str(), "gho_s1");
    assert!(kept.is_file());
    // Committed objects alone: the bundle carries neither the untracked
    // file nor the uncommitted edit.
    let check = work.join("check");
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), check.to_str().unwrap()]);
    sh(&check, &["fetch", "-q", kept.to_str().unwrap(), "refs/heads/feat/sleepy:refs/heads/restored"]);
    let tree = sh(&check, &["ls-tree", "-r", "--name-only", "restored"]);
    assert_eq!(tree.lines().collect::<Vec<_>>(), vec!["README.md", "blob.bin", "lib.txt"]);
    assert_eq!(sh(&check, &["show", "restored:README.md"]), "hi");

    // The hub's own: never found by its branch or commit, nor listed unless
    // asked; fetched by its id alone, as the replacement's note says.
    assert!(resolve(&store, project.as_str(), None, Some("feat/sleepy"), None, 2_500).is_err(), "never found by its branch");
    assert!(resolve(&store, project.as_str(), None, None, Some(&c2[..10]), 2_500).is_err(), "nor by its commit");
    assert!(store.list(project.as_str(), &Filter { limit: 100, ..Default::default() }, 2_500).unwrap().is_empty(), "nor listed by default");
    assert!(store.list(project.as_str(), &Filter { branch: Some("feat/sleepy".into()), limit: 100, ..Default::default() }, 2_500).unwrap().is_empty());
    assert!(filter_of(&json!({ "include_auto": true })).unwrap().include_auto);
    assert!(!filter_of(&json!({})).unwrap().include_auto);
    assert_eq!(resolve(&store, project.as_str(), Some("gho_s1"), None, None, 2_500).unwrap().id, "gho_s1");
    let origin = LocalOrigin(bare.clone());
    let fetched = fetch_with(&flow_of(&store, &project, &origin, &node, &tc, false, 2_500), &json!({ "handoff": "gho_s1" })).await.unwrap();
    assert_eq!(fetched["commit"].as_str(), Some(c2.as_str()), "{fetched}");
    assert_eq!(sh(&c, &["rev-parse", "refs/pill/handoffs/feat/sleepy"]), c2);

    // Asleep again, its head unchanged: the same handoff, its staged copy
    // let go, nothing kept twice.
    let again = checkpoint_with(&node, &checkpoint_of(&store, &project, &ta, "gho_s2", 3_000, CHECKPOINT_BUNDLE_MOST, wait)).await;
    assert!(matches!(&again, CheckpointOutcome::Saved { handoff, reused: true } if handoff.id == "gho_s1"), "{again:?}");
    assert!(node.exports.lock().unwrap().is_empty(), "the staged bundle was released, not left on the sandbox");
    assert_eq!(handoff_rows(&store, &project).len(), 1);
    assert!(!store.bundle_path(project.as_str(), "gho_s2").exists());

    // Published since, at the same commit: the publish is what is found by
    // its branch, and what the next checkpoint reuses.
    let published = publish_with(&flow_of(&store, &project, &origin, &node, &ta, false, 3_500), &json!({}), "gho_p".into()).await.unwrap();
    assert_eq!(published["auto"].as_bool(), Some(false));
    assert_eq!(resolve(&store, project.as_str(), None, Some("feat/sleepy"), None, 3_600).unwrap().id, "gho_p");
    let after = checkpoint_with(&node, &checkpoint_of(&store, &project, &ta, "gho_s2b", 3_700, CHECKPOINT_BUNDLE_MOST, wait)).await;
    assert!(matches!(&after, CheckpointOutcome::Saved { handoff, reused: true } if handoff.id == "gho_p" && !handoff.auto), "{after:?}");
    assert_eq!(handoff_rows(&store, &project).len(), 2);

    // Too large for a checkpoint: skipped, nothing staged left, nothing kept.
    commit(&a, "lib.txt", "two\n", "C3");
    let big = checkpoint_with(&node, &checkpoint_of(&store, &project, &ta, "gho_s3", 4_000, 64 << 10, wait)).await;
    assert!(matches!(&big, CheckpointOutcome::Skipped(why) if why.contains("past the")), "{big:?}");
    assert!(node.exports.lock().unwrap().is_empty());
    assert_eq!(handoff_rows(&store, &project).len(), 2);

    // A detached HEAD: skipped, saying why.
    sh(&a, &["checkout", "-q", "--detach"]);
    let detached = checkpoint_with(&node, &checkpoint_of(&store, &project, &ta, "gho_s4", 5_000, CHECKPOINT_BUNDLE_MOST, wait)).await;
    assert!(matches!(&detached, CheckpointOutcome::Skipped(why) if why.contains("detached")), "{detached:?}");

    // Reset back onto its base: clean again.
    sh(&a, &["checkout", "-q", "-B", "feat/sleepy", &b0]);
    let reset = checkpoint_with(&node, &checkpoint_of(&store, &project, &ta, "gho_s5", 6_000, CHECKPOINT_BUNDLE_MOST, wait)).await;
    assert_eq!(reset, CheckpointOutcome::Clean { branch: Some("feat/sleepy".into()) });
}

/// How an [`EngineNode`]'s publish goes wrong, once what it staged is there.
#[derive(Clone, Copy, PartialEq)]
enum Wrong {
    Nothing,
    /// The piece at this offset fails.
    Cut(u64),
    /// The bundle is said to be past what a handoff carries.
    TooLarge,
    /// As [`Wrong::Cut`], and nothing asked after it is ever answered.
    Hangs(u64),
}

/// [`EngineNode`], each piece asked of it kept (offset, length, release).
struct WrongNode<'n> {
    inner: &'n EngineNode,
    wrong: Wrong,
    pieces: Mutex<Vec<(u64, u64, bool)>>,
}

impl NodeLink for WrongNode<'_> {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        if let HubFrame::GitBundleReadPiece(o) = &order {
            self.pieces.lock().unwrap().push((o.offset, o.length, o.release));
            match self.wrong {
                Wrong::Cut(at) | Wrong::Hangs(at) if o.offset == at && o.length > 0 => return Box::pin(async { Err("the machine went away".to_owned()) }),
                Wrong::Hangs(_) if o.length == 0 => return Box::pin(std::future::pending()),
                _ => {}
            }
        }
        let mut answer = self.inner.answer(order);
        if let (Wrong::TooLarge, Ok(NodeFrame::GitBundleExported(said))) = (self.wrong, &mut answer) {
            said.info.as_mut().unwrap().bundle_bytes = GIT_HANDOFF_BUNDLE_MOST + 1;
        }
        Box::pin(async move { answer })
    }

    fn discard(&self, tokens: Vec<String>) {
        for token in &tokens {
            assert!(self.inner.exports.lock().unwrap().remove(token).is_some(), "only what is staged, each once");
        }
    }
}

/// A commit of more than 32 MiB no pack makes smaller: published whole. Cut
/// short on the way, or said to be too large, nothing is kept here and the
/// machine is told to let go of what it staged, never waited on for long. A
/// sleep's checkpoint still keeps no more than its own 16 MiB.
#[tokio::test]
async fn a_large_commit_is_published_and_one_cut_short_is_let_go_on_its_machine() {
    let tmp = Tmp::new();
    let bare = tmp.0.join("origin.git");
    sh(&tmp.0, &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    sh(&dev, &["checkout", "-q", "-b", "feat/big"]);
    std::fs::write(dev.join("frozen.bin"), noise(33 << 20)).unwrap();
    sh(&dev, &["add", "--", "frozen.bin"]);
    sh(&dev, &["commit", "-q", "-m", "A frozen snapshot"]);

    let thread = thread_n(1);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos: HashMap::from([(thread.clone(), dev.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let staged = || engine.exports.lock().unwrap().len();
    let left_here = || std::fs::read_dir(store.scratch().unwrap()).unwrap().count();
    let release = (0, 0, true);

    // Cut short with pieces on the way, and refused before one is read.
    let cut = 3 * ATTACHMENT_PIECE_MOST;
    for (wrong, said, read) in [(Wrong::Cut(cut), "went away", true), (Wrong::TooLarge, "at most 1024 MiB", false)] {
        let node = WrongNode { inner: &engine, wrong, pieces: Mutex::new(Vec::new()) };
        let flow = Flow { node: &node, ..flow_of(&store, &project, &origin, &engine, &thread, false, 1_000) };
        let why = publish_with(&flow, &json!({}), "gho_cut".into()).await.unwrap_err();
        assert!(why.contains(said), "{why}");
        let pieces = node.pieces.lock().unwrap().clone();
        assert_eq!(pieces.last(), Some(&release), "{said}: {pieces:?}");
        assert_eq!(pieces.iter().filter(|piece| piece.2).count(), 1, "{said}: {pieces:?}");
        assert_eq!(pieces.len() > 1, read, "{said}: {pieces:?}");
        assert_eq!((staged(), left_here()), (0, 0), "{said}: let go there, and nothing left here");
        assert!(handoff_rows(&store, &project).is_empty(), "{said}");
    }
    // The machine never answers being told so: what went wrong is still said.
    let node = WrongNode { inner: &engine, wrong: Wrong::Hangs(cut), pieces: Mutex::new(Vec::new()) };
    let flow = Flow { node: &node, ..flow_of(&store, &project, &origin, &engine, &thread, false, 1_000) };
    let why = tokio::time::timeout(RELEASE_WAIT + Duration::from_secs(60), publish_with(&flow, &json!({}), "gho_hung".into())).await.expect("not waited on for long").unwrap_err();
    assert!(why.contains("went away"), "{why}");
    assert_eq!((staged(), left_here()), (0, 0), "discarded, with no answer to wait for");

    // Nothing wrong: kept whole, let go with its last piece and never again.
    let node = WrongNode { inner: &engine, wrong: Wrong::Nothing, pieces: Mutex::new(Vec::new()) };
    let flow = Flow { node: &node, ..flow_of(&store, &project, &origin, &engine, &thread, false, 2_000) };
    let published = publish_with(&flow, &json!({}), "gho_big".into()).await.unwrap();
    let bytes = published["bundle_bytes"].as_u64().unwrap();
    assert!(bytes > 32 << 20, "{bytes}");
    assert_eq!(std::fs::metadata(store.bundle_path(project.as_str(), "gho_big")).unwrap().len(), bytes);
    let pieces = node.pieces.lock().unwrap().clone();
    assert_eq!(pieces.len() as u64, bytes.div_ceil(ATTACHMENT_PIECE_MOST));
    assert_eq!(pieces.iter().filter(|piece| piece.2).collect::<Vec<_>>(), [pieces.last().unwrap()]);
    assert_eq!((staged(), left_here()), (0, 0));

    // A sleep's checkpoint of it: past its own 16 MiB, not kept.
    let other = Arc::new(Store::open(&tmp.0.join("hub2")).unwrap());
    let skipped = checkpoint_with(&engine, &checkpoint_of(&other, &project, &thread, "gho_cp", 3_000, CHECKPOINT_BUNDLE_MOST, Duration::from_secs(60))).await;
    assert!(matches!(&skipped, CheckpointOutcome::Skipped(why) if why.contains("past the 16 MiB")), "{skipped:?}");
    assert!(handoff_rows(&other, &project).is_empty());
}

/// One commit of large binaries goes the whole way: published, fetched into
/// another thread's checkout (staged as what an older machine takes) and
/// pushed to origin, every byte as it was. One file of 34 MiB;
/// `PILL_TEST_HANDOFF_MIB=36x13` makes it 13 of 36 MiB each.
#[tokio::test]
async fn a_commit_of_large_binaries_is_published_fetched_and_pushed_whole() {
    let (mib, files) = std::env::var("PILL_TEST_HANDOFF_MIB").map_or((34, 1), |asked| {
        let (mib, files) = asked.split_once('x').expect("PILL_TEST_HANDOFF_MIB is <MiB>x<files>");
        (mib.parse::<usize>().unwrap(), files.parse::<usize>().unwrap())
    });
    let tmp = Tmp::new();
    let (bare, dev, a, _) = lease_world(&tmp);
    // No two alike, so no pack makes one smaller by another.
    for (n, file) in noise((mib << 20) * files).chunks(mib << 20).enumerate() {
        std::fs::write(a.join(format!("frozen-{n}.bundle")), file).unwrap();
    }
    sh(&a, &["add", "--", "."]);
    sh(&a, &["commit", "-q", "-m", "Frozen snapshots"]);
    let (tip, tree) = (sh(&a, &["rev-parse", "HEAD"]), sh(&a, &["rev-parse", "HEAD^{tree}"]));

    let (publisher, receiver) = (thread_n(1), thread_n(2));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos: HashMap::from([(publisher.clone(), a.clone()), (receiver.clone(), dev.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let node = KindNode { node: &engine, kinds: Mutex::default() };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();

    let began = std::time::Instant::now();
    let published = publish_with(&project_flow(&store, &project, &origin, &node, &publisher, false, 1), &json!({}), "gho_large".into()).await.unwrap();
    let bytes = published["bundle_bytes"].as_u64().unwrap();
    assert!(bytes > (mib * files) as u64 * (1 << 20) * 9 / 10 && bytes > GIT_HANDOFF_LEGACY_BUNDLE_MOST, "{bytes}");
    eprintln!("a handoff of {} MiB, published after {:?}", bytes >> 20, began.elapsed());

    fetch_with(&project_flow(&store, &project, &origin, &node, &receiver, false, 2), &json!({ "handoff": "gho_large", "ref_name": "refs/heads/feat/taken" })).await.unwrap();
    eprintln!("fetched after {:?}", began.elapsed());
    assert_eq!(node.staged(), [handoff_stage(bytes, true)]);
    assert_eq!((sh(&dev, &["rev-parse", "feat/taken"]), sh(&dev, &["rev-parse", "feat/taken^{tree}"])), (tip.clone(), tree));
    sh(&dev, &["fsck", "--connectivity-only", "feat/taken"]);

    push_with(&project_flow(&store, &project, &origin, &node, &publisher, true, 3), &json!({ "handoff": "gho_large", "remote_branch": "wip/large" }), "ghp_large".into()).await.unwrap();
    eprintln!("pushed after {:?}", began.elapsed());
    assert_eq!(on_origin(&bare, "wip/large"), Some(tip));
}

#[tokio::test]
async fn a_sleeps_checkpoint_never_waits_past_its_time_on_a_sandbox_that_hangs() {
    let tmp = Tmp::new();
    let store = Arc::new(Store::open(&tmp.0).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let thread = thread_n(1);
    let began = std::time::Instant::now();
    let hung = checkpoint_with(&SilentNode, &checkpoint_of(&store, &project, &thread, "gho_h1", 1_000, CHECKPOINT_BUNDLE_MOST, Duration::from_millis(100))).await;
    assert!(matches!(&hung, CheckpointOutcome::Skipped(why) if why.contains("in time")), "{hung:?}");
    assert!(began.elapsed() < Duration::from_secs(5));
    // Its deadline passed already: nothing is asked.
    let mut late = checkpoint_of(&store, &project, &thread, "gho_h2", 1_000, CHECKPOINT_BUNDLE_MOST, Duration::from_secs(30));
    late.deadline = tokio::time::Instant::now();
    let out = checkpoint_with(&SilentNode, &late).await;
    assert!(matches!(&out, CheckpointOutcome::Skipped(why) if why.contains("ran out")), "{out:?}");
    assert!(handoff_rows(&store, &project).is_empty());
}

#[test]
fn a_machines_refusal_reads_as_clean_no_repo_or_skipped() {
    assert_eq!(checkpoint_refused("`main` has no commits past its base (origin/main at 0123456789ab): commit first".into()), CheckpointOutcome::Clean { branch: Some("main".into()) });
    assert_eq!(checkpoint_refused("`feat/a` has no commits past its base (origin/HEAD): commit first".into()), CheckpointOutcome::Clean { branch: Some("feat/a".into()) });
    assert_eq!(checkpoint_refused("the branch has no commits past its base".into()), CheckpointOutcome::Clean { branch: None }, "no branch named: the folder's every one");
    for quiet in ["/w is in no Git working tree", "thread thr_x is not on this node", "/w/r is not a folder", "this thread's folder /w: No such file or directory (os error 2)", "there is no branch `main` here"] {
        assert_eq!(checkpoint_refused(quiet.into()), CheckpointOutcome::NoRepo, "{quiet}");
    }
    assert!(matches!(checkpoint_refused("HEAD is detached here: name the `branch` to publish".into()), CheckpointOutcome::Skipped(_)));
}

/// What the engine a node runs really says, read as a checkpoint reads it:
/// its wording drifting is caught here, not by a sleep that warns or
/// forgets.
#[test]
fn the_engines_own_refusals_read_as_a_checkpoint_expects() {
    let tmp = Tmp::new();
    let git = Git::default();
    let out = tmp.0.join("out.bundle");
    let export = |folder: &Path| git.export(&pill_git_handoff::ExportRequest { folder, branch: None, commit: None, base: None, max_bytes: CHECKPOINT_BUNDLE_MOST, skip_dirty: false, out: &out }).unwrap_err();
    // A clone with nothing past origin: clean, its branch named.
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    assert_eq!(checkpoint_refused(export(&dev)), CheckpointOutcome::Clean { branch: Some("main".into()) });
    // No repository, no folder, no commit yet: nothing to say.
    let plain = tmp.0.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    assert_eq!(checkpoint_refused(export(&plain)), CheckpointOutcome::NoRepo);
    assert_eq!(checkpoint_refused(export(&tmp.0.join("missing"))), CheckpointOutcome::NoRepo);
    let unborn = tmp.0.join("unborn");
    std::fs::create_dir_all(&unborn).unwrap();
    sh(&unborn, &["init", "-q", "-b", "main"]);
    assert_eq!(checkpoint_refused(export(&unborn)), CheckpointOutcome::NoRepo);
    // A detached HEAD: skipped, said.
    sh(&dev, &["checkout", "-q", "--detach"]);
    assert!(matches!(checkpoint_refused(export(&dev)), CheckpointOutcome::Skipped(why) if why.contains("detached")));
}

// ---------------------------- origin away: the hub's cache stands in for it

/// The git a test names for one origin's address ([`git_for`]): one that
/// fails as that origin would.
static TEST_GITS: OnceLock<Mutex<HashMap<String, Git>>> = OnceLock::new();

pub(super) fn git_for(url: &str) -> Option<Git> {
    TEST_GITS.get()?.lock().unwrap().get(url).cloned()
}

/// From now on the hub's git for `url` is the `#!/bin/sh` script `script`,
/// kept in `dir`, each of its runs waited on for `wait`. Written again or for
/// the first time, it is ready to run: another test's child may hold a file
/// just written open a moment longer ("text file busy").
fn origin_through(url: &str, dir: &Path, script: &str, wait: Duration) {
    std::fs::create_dir_all(dir).unwrap();
    let bin = dir.join("test-git");
    crate::sandbox_git::tests::exec_ready_script(&bin, script);
    let git = Git::new(bin).with_wait(wait).with_retry_delays([Duration::from_millis(1); 3]);
    TEST_GITS.get_or_init(Default::default).lock().unwrap().insert(url.to_owned(), git);
}

/// From now on the hub's git for `url` fails every `fetch` and
/// `ls-remote` saying `said`, and counts them in `<dir>/tries`.
fn origin_failing(url: &str, dir: &Path, said: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("said"), said).unwrap();
    let script = format!(
        "#!/bin/sh\nfor arg in \"$@\"; do\n  case \"$arg\" in fetch|ls-remote) echo x >> '{dir}/tries'; cat '{dir}/said' >&2; exit 128 ;; esac\ndone\nexec git \"$@\"\n",
        dir = dir.display()
    );
    origin_through(url, dir, &script, HUB_GIT_WAIT);
}

/// From now on the first `times` runs of `ls-remote` by the hub's git for
/// `url` never answer, each waited on for `wait` and counted in
/// `<dir>/tries`; a helper of theirs left running says so in
/// `<dir>/survived`.
fn origin_hanging(url: &str, dir: &Path, times: usize, wait: Duration) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("hang"), times.to_string()).unwrap();
    let _ = std::fs::remove_file(dir.join("tries"));
    let script = format!(
        "#!/bin/sh\nfor arg in \"$@\"; do\n  if [ \"$arg\" = ls-remote ]; then\n    echo x >> '{dir}/tries'\n    left=$(cat '{dir}/hang')\n    if [ \"$left\" -gt 0 ]; then\n      echo $((left - 1)) > '{dir}/hang'\n      (sleep 4; echo x > '{dir}/survived'; sleep 60) &\n      wait\n    fi\n  fi\ndone\nexec git \"$@\"\n",
        dir = dir.display()
    );
    origin_through(url, dir, &script, wait);
}

fn tries(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("tries")).map(|t| t.lines().count()).unwrap_or(0)
}

/// An origin as the hub reaches it: with a key or none, the note of why
/// there is none, and whether its CLI account is away for a while.
struct WarmOrigin {
    url: String,
    keyed: bool,
    note: Option<&'static str>,
    cli_offline: bool,
}

impl WarmOrigin {
    fn keyed(url: &str) -> WarmOrigin {
        WarmOrigin { url: url.to_owned(), keyed: true, note: None, cli_offline: false }
    }

    fn cli_offline(url: &str) -> WarmOrigin {
        WarmOrigin { url: url.to_owned(), keyed: false, note: Some(OFFLINE), cli_offline: true }
    }

    fn refused(url: &str, note: &'static str) -> WarmOrigin {
        WarmOrigin { url: url.to_owned(), keyed: false, note: Some(note), cli_offline: false }
    }

    fn public(url: &str) -> WarmOrigin {
        WarmOrigin { url: url.to_owned(), keyed: false, note: None, cli_offline: false }
    }
}

impl Remotes for WarmOrigin {
    fn remote<'a>(&'a self, _origin_url: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<Origin, String>> + Send + 'a>> {
        // A key over a local address is refused the moment origin is asked:
        // a keyed fetch that works never asked it.
        let auth = self.keyed.then(|| Auth { user: "octo".into(), token: "gho_neverSentAnywhere9".into() });
        let origin = Origin { remote: Remote { url: self.url.clone(), auth, allow_local: true }, push: PushOptions::default(), token_note: self.note.map(str::to_owned), cli_offline: self.cli_offline };
        Box::pin(async move { Ok(origin) })
    }

    fn repo_of<'a>(&'a self, repo: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        let picked = pick_repo(std::slice::from_ref(&self.url), repo);
        Box::pin(async move { picked })
    }

    /// All is seen: what an answer or refusal then names is tested.
    fn named_seen<'a>(&'a self, asked: Named) -> Pin<Box<dyn Future<Output = Result<Named, String>> + Send + 'a>> {
        Box::pin(async { Ok(asked) })
    }
}

const OFFLINE: &str = "gh on the laptop is offline; connect the laptop or switch this Git account to an app/token sign-in";

/// Notes of a key refused for good: the cache never stands in for them.
const REFUSED_NOTES: [&str; 6] = [
    "Git account octo@github.com does not reach this project",
    "the laptop is revoked, so gh there cannot give a token for github.com; pair it again or switch this Git account to an app/token sign-in",
    "the laptop is not a paired machine, so gh there cannot give a token for github.com; switch this Git account to an app/token sign-in",
    "gh on the laptop is signed in to github.com as mallory, not octo",
    "gh on the laptop is not signed in to github.com",
    "no token is kept for Git account octo@github.com; sign it in again in Settings",
];

/// A paired machine whose `gh` is asked for a repository's token.
struct CliMachine {
    keys: Arc<crate::keys::Keys>,
    node: NodeId,
    outbox: crate::outbox::Outbox,
    files: Arc<crate::files::Files>,
    forges: Arc<crate::git::Forges>,
    _tmp: Tmp,
}

impl CliMachine {
    fn new() -> CliMachine {
        use crate::keys::{Kek, Keys};
        let tmp = Tmp::new();
        let keys = Arc::new(Keys::open_with_key(&tmp.0.join("keys.db"), &tmp.0.join("local.key"), Kek::random().unwrap()).unwrap());
        let outbox = crate::outbox::Outbox::default();
        let files = crate::files::Files::new(outbox.clone(), keys.clone());
        let shapes = crate::forges::load(None).unwrap();
        let forges = crate::git::Forges::new(files.clone(), Arc::new(crate::setup::Setup::with_forges(shapes.clone())), keys.clone(), shapes, Vec::new());
        let machine = CliMachine { keys, node: "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(), outbox, files, forges, _tmp: tmp };
        machine.named("the laptop", false);
        machine
    }

    /// Paired under `name`, or revoked since: the one machine paired.
    fn named(&self, name: &str, revoked: bool) {
        self.keys.mirror(&[Self::row(&self.node, name, revoked)], &[]);
    }

    fn row(id: &NodeId, name: &str, revoked: bool) -> pill_proto::Node {
        let mut node: pill_proto::Node = serde_json::from_value(json!({ "id": id, "name": name, "public_key": format!("sha256:{}", "cd".repeat(32)), "rev": 0, "created_rev": 0 })).unwrap();
        node.revoked = revoked;
        node
    }

    /// The machine that keeps the forge profile of [`CliMachine::mixed_seed`].
    fn desktop() -> NodeId {
        "nod_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap()
    }

    /// The laptop paired, and the desktop: paired, or revoked since.
    fn with_desktop(&self, revoked: bool) {
        self.keys.mirror(&[Self::row(&self.node, "the laptop", false), Self::row(&Self::desktop(), "the desktop", revoked)], &[]);
    }

    /// The desktop connected, by a node that hands over a profile's token.
    fn connect_desktop(&self) -> tokio::sync::mpsc::Receiver<crate::outbox::Out> {
        use pill_proto::integrations_exec::{INTEGRATION_EXEC_FEATURE, INTEGRATION_GIT_TOKEN_FEATURE};
        self.files.note_features(&Self::desktop(), &[INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_GIT_TOKEN_FEATURE.to_owned()], false);
        let (line, sent) = self.outbox.line();
        self.outbox.put(&Self::desktop(), 1, line);
        sent
    }

    /// [`CliMachine::seed`], a forge profile the desktop keeps asked before
    /// its CLI account.
    fn mixed_seed(&self) -> crate::sandbox_git::Seed {
        let ask = crate::sandbox_git::ProfileAsk {
            profile: "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(),
            integration_id: "github".into(),
            slug: "personal".into(),
            node: Self::desktop(),
            host: "github.com".into(),
            login: "octo".into(),
        };
        crate::sandbox_git::Seed { profile_ask: Some(ask), ..self.seed() }
    }

    fn connect(&self) -> tokio::sync::mpsc::Receiver<crate::outbox::Out> {
        let (line, sent) = self.outbox.line();
        self.outbox.put(&self.node, 1, line);
        sent
    }

    fn seed(&self) -> crate::sandbox_git::Seed {
        let gh = pill_proto::GitAccount {
            id: "gac_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(),
            forge: pill_proto::Forge::Github,
            host: "github.com".into(),
            base_url: None,
            login: "octo".into(),
            sign_in: pill_proto::GitSignIn::Cli { node: self.node.clone(), program: "gh".into() },
            reach: Default::default(),
            state: pill_proto::GitAccountState::Unchecked,
            reason: None,
            moved_onto: None,
            rev: pill_proto::Revision::ZERO,
            created_rev: pill_proto::Revision::ZERO,
        };
        crate::sandbox_git::Seed {
            url: "https://github.com/acme/site.git".into(),
            dir: ".".into(),
            user: "octo".into(),
            token: None,
            cli_account: Some(gh),
            profile_ask: None,
            asked: Default::default(),
            token_note: None,
            no_ai_attribution: false,
            identity: None,
            required: false,
        }
    }

    /// The origin as asked now, each token ask `sent` to the machine
    /// answered with `items` and what its tool wrote, failing.
    async fn answering(&self, sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>, items: &[Value], error: Option<&str>) -> Origin {
        use pill_proto::wire::{ForgeFrame, HubFrame, NodeFrame};
        let answers = async {
            while let Some(out) = sent.recv().await {
                let crate::outbox::Out::Frame(text) = out else { continue };
                let Ok(HubFrame::ForgeCall(order)) = serde_json::from_str::<HubFrame>(&text) else { continue };
                let items = items.iter().map(|item| serde_json::from_value(item.clone()).unwrap()).collect();
                self.files.answered(&self.node, NodeFrame::Forge(ForgeFrame { id: order.id, items, error: error.map(str::to_owned) }));
            }
            std::future::pending::<()>().await
        };
        tokio::select! {
            origin = origin_asked(&self.keys, Some(&self.forges), self.seed()) => origin,
            () = answers => unreachable!(),
        }
    }
}

/// A repository's CLI account on a paired machine whose token ask is never
/// answered: its CLI away for a while, so the cache may stand in; but its
/// machine revoked while the ask is under way, never (paired before the ask
/// and after it, [`origin_asked`]).
#[tokio::test(start_paused = true)]
async fn a_machine_revoked_while_its_cli_is_asked_never_counts_as_its_cli_away() {
    let machine = Arc::new(CliMachine::new());
    let mut sent = machine.connect();
    // Each token ask the laptop is sent goes unanswered; with `revoke`, the
    // laptop is revoked the moment it is asked.
    let (revoke, asked) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
    {
        let (machine, revoke, asked) = (machine.clone(), revoke.clone(), asked.clone());
        tokio::spawn(async move {
            while let Some(out) = sent.recv().await {
                let crate::outbox::Out::Frame(text) = out else { continue };
                let order: Value = serde_json::from_str(&text).unwrap();
                if order["frame"] == "forge_call" {
                    asked.fetch_add(1, Ordering::SeqCst);
                    if revoke.load(Ordering::SeqCst) {
                        machine.named("the laptop", true);
                    }
                }
            }
        });
    }
    let slow = "gh on the laptop timed out while retrieving a token";

    // Paired throughout, its CLI never answering: away for a while.
    let away = origin_asked(&machine.keys, Some(&machine.forges), machine.seed()).await;
    assert!(asked.load(Ordering::SeqCst) >= 1, "its CLI was asked");
    assert_eq!((away.remote.auth.is_none(), away.token_note.as_deref()), (true, Some(slow)));
    assert!(away.cli_offline, "paired before and after the ask");

    // Revoked while the ask is under way: the same note of a CLI that did
    // not answer in time, yet never its CLI away.
    revoke.store(true, Ordering::SeqCst);
    let before = asked.load(Ordering::SeqCst);
    let revoked = origin_asked(&machine.keys, Some(&machine.forges), machine.seed()).await;
    assert!(asked.load(Ordering::SeqCst) > before, "asked while still paired");
    assert!(machine.keys.nodes().iter().any(|paired| paired.id == machine.node && paired.revoked), "revoked meanwhile");
    assert_eq!(revoked.token_note.as_deref(), Some(slow), "the note alone reads as away");
    assert!(!revoked.cli_offline, "revoked while its CLI was asked");
    assert!(!cache_allowed(&revoked.remote, revoked.token_note.as_deref(), revoked.cli_offline), "the cache never stands in");
}

/// A CLI is away only where its machine could not be reached: never where
/// it answered, whatever its tool or its forge said ("timed out" and "is
/// offline" too), and never for how the machine is named.
#[tokio::test(start_paused = true)]
async fn a_cli_that_answered_is_never_away_whatever_it_said_or_its_machine_is_named() {
    const NAMES: [&str; 8] = ["the laptop", "a", "is", "no", "timed out", "is offline", "is not on", "is revoked"];
    let stands_in = |origin: &Origin| cache_allowed(&origin.remote, origin.token_note.as_deref(), origin.cli_offline);
    let machine = CliMachine::new();
    for name in NAMES {
        machine.named(name, false);
        let away = origin_asked(&machine.keys, Some(&machine.forges), machine.seed()).await;
        assert_eq!(away.token_note, Some(format!("gh on {name} is offline; connect {name} or switch this Git account to an app/token sign-in")));
        assert!(away.cli_offline && stands_in(&away), "{name}");
        // No CLI can be asked here: away too, its machine paired.
        let unasked = origin_asked(&machine.keys, None, machine.seed()).await;
        assert!(unasked.cli_offline && stands_in(&unasked), "{name}");

        machine.named(name, true);
        for forges in [Some(&*machine.forges), None] {
            let revoked = origin_asked(&machine.keys, forges, machine.seed()).await;
            assert!(!revoked.cli_offline && !stands_in(&revoked), "{name}: {:?}", revoked.token_note);
        }
    }

    let mut sent = machine.connect();
    for name in NAMES {
        machine.named(name, false);
        for error in [
            "HTTP 401: Bad credentials; connection timed out",
            "HTTP 403: Forbidden (request timed out)",
            "not logged in: session timed out",
            "gh is offline",
            "there was no time left",
            // Its forge failing for a while: its machine answered all the same.
            "connection timed out",
            "error connecting to api.github.com",
        ] {
            let origin = machine.answering(&mut sent, &[], Some(error)).await;
            assert_eq!(origin.token_note, Some(format!("gh on {name} could not give a token for github.com: {error}")));
            assert!(!origin.cli_offline && !stands_in(&origin), "{name}: {error}");
        }
        for (state, error) in [("error", "The token in keyring is invalid. operation timed out"), ("error", "github.com is offline"), ("timeout", "connection timed out")] {
            let hosts = json!({ "hosts": { "github.com": [{ "state": state, "active": true, "login": "octo", "error": error }] } });
            let origin = machine.answering(&mut sent, &[hosts], None).await;
            let note = origin.token_note.clone().unwrap_or_default();
            assert!(note.starts_with(&format!("gh on {name} cannot sign in to github.com as octo ({state}): {error}")), "{note}");
            assert!(!origin.cli_offline && !stands_in(&origin), "{note}");
        }
        // One that gives its key is asked with it.
        let hosts = json!({ "hosts": { "github.com": [{ "state": "success", "active": true, "login": "octo", "token": "gho_tokenAlpha123" }] } });
        let keyed = machine.answering(&mut sent, &[hosts], None).await;
        assert!(keyed.remote.auth.is_some() && keyed.token_note.is_none() && !keyed.cli_offline, "{name}");
    }
}

/// A repository reached through a forge profile on one machine, then a CLI
/// account on another: away only where both machines are paired and away.
/// The profile's revoked or not paired is a refusal, the same where a CLI
/// can be asked and where none can.
#[tokio::test(start_paused = true)]
async fn a_profiles_machine_revoked_never_counts_as_its_cli_away() {
    let stands_in = |origin: &Origin| cache_allowed(&origin.remote, origin.token_note.as_deref(), origin.cli_offline);
    let machine = CliMachine::new();
    for forges in [Some(&*machine.forges), None] {
        let asked = forges.is_some();
        machine.with_desktop(false);
        let away = origin_asked(&machine.keys, forges, machine.mixed_seed()).await;
        assert!(away.remote.auth.is_none() && away.token_note.is_some(), "asked: {asked}");
        assert!(away.cli_offline && stands_in(&away), "both paired and away, asked: {asked}");

        machine.with_desktop(true);
        let revoked = origin_asked(&machine.keys, forges, machine.mixed_seed()).await;
        assert!(!revoked.cli_offline && !stands_in(&revoked), "revoked, asked: {asked}: {:?}", revoked.token_note);

        // The laptop alone paired.
        machine.named("the laptop", false);
        let unpaired = origin_asked(&machine.keys, forges, machine.mixed_seed()).await;
        assert!(!unpaired.cli_offline && !stands_in(&unpaired), "not paired, asked: {asked}: {:?}", unpaired.token_note);
    }
}

/// A forge profile's machine that answered with no key, whatever it said,
/// or was revoked while it was asked: the CLI account's machine away after
/// it never lets the cache stand in.
#[tokio::test(start_paused = true)]
async fn a_profiles_machine_that_answered_is_never_told_as_its_cli_away() {
    use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationResult};
    use pill_proto::wire::{HubFrame, NodeFrame};
    let machine = CliMachine::new();
    let mut sent = machine.connect_desktop();
    // None: never answered, its machine revoked as it is asked.
    for said in [Some("no token is kept for it"), Some("HTTP 401: Bad credentials; connection timed out"), Some("connection timed out"), Some("gh is offline"), None] {
        machine.with_desktop(false);
        let asks = AtomicUsize::new(0);
        let answers = async {
            while let Some(out) = sent.recv().await {
                let crate::outbox::Out::Frame(text) = out else { continue };
                let Ok(HubFrame::Integration(order)) = serde_json::from_str::<HubFrame>(&text) else { continue };
                asks.fetch_add(1, Ordering::SeqCst);
                match said {
                    Some(reason) => machine.files.answered(&CliMachine::desktop(), NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::Refused { reason: reason.into() } })),
                    None => machine.with_desktop(true),
                }
            }
            std::future::pending::<()>().await
        };
        let origin = tokio::select! {
            origin = origin_asked(&machine.keys, Some(&machine.forges), machine.mixed_seed()) => origin,
            () = answers => unreachable!(),
        };
        assert_eq!(asks.load(Ordering::SeqCst), 1, "its profile's machine was asked: {said:?}");
        assert_eq!(origin.token_note.as_deref(), Some(OFFLINE), "the note alone reads as away: {said:?}");
        assert!(origin.remote.auth.is_none() && !origin.cli_offline, "{said:?}");
        assert!(!cache_allowed(&origin.remote, origin.token_note.as_deref(), origin.cli_offline), "{said:?}");
    }
}

#[test]
fn only_a_cli_away_for_a_while_lets_the_cache_stand_in_for_a_keyless_origin() {
    for refused in ["origin has no branch `gone`", "the hub could not fetch x: fatal: couldn't find remote ref refs/heads/x", "remote: Repository not found. / fatal: repository 'x' not found", "origin has no commit `1`", "origin does not allow fetching raw commit `1`: name a `branch` or `tag` instead", "fatal: remote error: upload-pack: not our ref 1", "error: Server does not allow request for unadvertised object 1"] {
        assert!(is_definitive_refusal(refused), "{refused}");
    }
    for away in ["the hub could not fetch x: fatal: could not read Username for 'https://github.com': terminal prompts disabled", "the hub could not fetch x: Could not resolve host: forge.invalid"] {
        assert!(!is_definitive_refusal(away), "{away}");
    }
    let one = Unreached { why: "away".into(), said: vec!["a".into()] };
    assert_eq!(one.and(Some(Unreached { why: "away".into(), said: vec!["b".into()] })).text(), "origin could not be reached (away): a; b");
    let one = Unreached { why: "away".into(), said: vec!["a".into()] };
    assert_eq!(one.and(Some(Unreached { why: "503".into(), said: vec!["b".into()] })).text(), "origin could not be reached (away): a; b (then: 503)");
    let one = Unreached { why: "away".into(), said: vec!["a".into()] };
    assert_eq!(one.and(Some(Unreached { why: "503".into(), said: vec!["b".into(), "c".into()] })).text(), "origin could not be reached (away): a; b (then: 503); c");
    let one = Unreached { why: "away".into(), said: vec!["a".into()] };
    assert_eq!(one.and(None).text(), "origin could not be reached (away): a");
    let remote = |keyed: bool| Remote { url: "https://github.com/acme/site.git".into(), auth: keyed.then(|| Auth { user: "octo".into(), token: "k".repeat(8) }), allow_local: false };
    assert!(cache_allowed(&remote(true), Some(OFFLINE), false), "a key");
    assert!(cache_allowed(&remote(false), None, false), "none needed");
    assert!(cache_allowed(&remote(false), Some(OFFLINE), true), "its CLI away");
    for note in REFUSED_NOTES {
        assert!(!cache_allowed(&remote(false), Some(note), false), "{note}");
    }
}

/// A listing of origin's refs has its own bounds, whatever the hub's git
/// is given elsewhere, and all of it ends before the node gives it up.
#[test]
fn a_listing_of_origins_refs_ends_before_its_node_gives_up() {
    let git = format!("{:?}", hub_git_remote_refs("https://github.com/acme/unnamed-by-any-test.git", Arc::default()));
    assert!(git.contains(" wait: 20s,") && git.contains("total_wait: Some(45s)") && git.contains("cancel: Some(false)"), "{git}");
    assert!(format!("{:?}", hub_git()).contains(" wait: 600s,"), "a fetch keeps its own");
    // The node's `GIT_REMOTE_REFS_WAIT` and grace; the ledger's
    // `busy_timeout` once as it is read and once as it is written.
    let node = Duration::from_secs(60 + 30);
    assert!(crate::git::TOKEN_WAIT + REMOTE_REFS_TOTAL_WAIT + 2 * Duration::from_secs(5) < node);
    assert!(REMOTE_REFS_ATTEMPT_WAIT * 2 < REMOTE_REFS_TOTAL_WAIT, "a hung try leaves time for another whole one");
}

/// Refs of a local `origin` listed for a thread, no machine asked.
struct RefsWorld {
    url: String,
    cache: PathBuf,
    store: Arc<Store>,
    project: ProjectId,
    origin: WarmOrigin,
    tmp: Tmp,
}

impl RefsWorld {
    fn new() -> RefsWorld {
        let tmp = Tmp::new();
        let (bare, ..) = lease_world(&tmp);
        let url = file_url(&bare);
        let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
        let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
        let cache = store.cache_path(project.as_str(), &url);
        RefsWorld { origin: WarmOrigin::public(&url), url, cache, store, project, tmp }
    }

    async fn list(&self) -> Result<Value, String> {
        let flow = Flow {
            takes_bridge_multipack: true,
            store: self.store.clone(),
            project: self.project.clone(),
            thread: thread_n(74),
            policy: PushPolicy::WipOnly,
            parent: None,
            claimed_items: Vec::new(),
            own_claimed_items: Vec::new(),
            lineage: Lineage::default(),
            capped: None,
            now: 1,
            node: &NoNode,
            remotes: &self.origin,
        };
        remote_refs_with(&flow, &json!({}), "ghd_r").await
    }
}

#[tokio::test]
async fn a_hung_listing_of_origins_refs_is_asked_again_and_one_given_up_ends_its_git() {
    let w = RefsWorld::new();
    let dir = w.tmp.0.join("hanging");
    origin_hanging(&w.url, &dir, 1, Duration::from_millis(1_500));
    let listed = w.list().await.unwrap();
    assert_eq!(listed["default_branch"], json!("main"), "{listed}");
    assert_eq!(tries(&dir), 2, "hung once, answered once");

    // Given up while origin hangs: git is ended with its helper, long
    // before its own wait, and origin is not asked again.
    origin_hanging(&w.url, &dir, 9, HUB_GIT_WAIT);
    let _ = std::fs::remove_file(dir.join("survived"));
    tokio::select! {
        done = w.list() => panic!("origin hangs: {done:?}"),
        () = async {
            while tries(&dir) == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        } => {}
    }
    tokio::time::sleep(Duration::from_millis(5_000)).await;
    assert!(!dir.join("survived").exists(), "its git was left running");
    assert_eq!(tries(&dir), 1);
}

#[tokio::test]
async fn a_listing_of_origins_refs_waits_behind_a_cache_only_until_it_is_made() {
    let within = Duration::from_secs(20);
    let w = RefsWorld::new();
    // No cache yet, and many listings at once: it is made once, whole.
    let (a, b, c, d) = tokio::join!(w.list(), w.list(), w.list(), w.list());
    for listed in [a, b, c, d] {
        assert_eq!(listed.unwrap()["default_branch"], json!("main"));
    }
    assert!(w.cache.join("HEAD").is_file() && w.cache.join("objects").is_dir());

    // Made already, and held by a fetch: waited for by none of them.
    let lock = cache_lock(&w.cache);
    let held = lock.lock().await;
    let (a, b) = tokio::time::timeout(within, async { tokio::join!(w.list(), w.list()) }).await.expect("a fetch under way holds no listing up");
    assert!(a.is_ok() && b.is_ok(), "{a:?} {b:?}");
    drop(held);

    // None yet, and held by its first fetch: waited for until that fetch
    // has made it, never until it is done.
    let w = RefsWorld::new();
    let lock = cache_lock(&w.cache);
    let _held = lock.lock().await;
    let mut listing = Box::pin(w.list());
    assert!(tokio::time::timeout(Duration::from_millis(400), &mut listing).await.is_err(), "never made beside the call that holds it");
    assert!(!w.cache.join("HEAD").exists());
    hub_git().ensure_cache(&w.cache).unwrap();
    let listed = tokio::time::timeout(within, listing).await.expect("listed while the fetch still holds the cache").unwrap();
    assert_eq!(listed["default_branch"], json!("main"));
}

/// origin at B1, a handoff built on B0 (`feat/x` at C1), the hub's cache
/// of origin synced at B1; then origin moves to B2 and goes away. Says
/// origin's address, the handoff's commit and B0, B1, B2.
struct AwayWorld {
    url: String,
    c1: String,
    b0: String,
    b1: String,
    store: Arc<Store>,
    project: ProjectId,
    /// Depth-1 checkouts cloned at B1, B2, and empty ones, as many as asked.
    at_b1: Vec<PathBuf>,
    at_b2: Vec<PathBuf>,
    empty: Vec<PathBuf>,
}

async fn away_world(tmp: &Tmp, each: usize, gone: bool) -> AwayWorld {
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B-root");
    let b0 = commit(&dev, "lib.txt", "one\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let clone = |name: String| {
        let at = work.join(name);
        sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), at.to_str().unwrap()]);
        at
    };
    let a = clone("a".into());
    sh(&a, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit(&a, "lib.txt", "ONE\n", "C1");
    let b1 = commit(&dev, "other.txt", "b1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let at_b1: Vec<PathBuf> = (0..each).map(|n| clone(format!("b1-{n}"))).collect();
    let empty: Vec<PathBuf> = (0..each)
        .map(|n| {
            let at = work.join(format!("empty-{n}"));
            std::fs::create_dir_all(&at).unwrap();
            sh(&at, &["init", "-q"]);
            at
        })
        .collect();

    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let url = file_url(&bare);
    let publisher = thread_n(90);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(publisher.clone(), a.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let origin = LocalOrigin(bare.clone());
    let published = publish_with(&flow_of(&store, &project, &origin, &node, &publisher, false, 1), &json!({}), "gho_away".into()).await.unwrap();
    assert_eq!(published["base_commit"].as_str(), Some(b0.as_str()));
    hub_git().sync_cache(&store.cache_path(project.as_str(), &url), &Remote { url: url.clone(), auth: None, allow_local: true }).unwrap();

    commit(&dev, "other.txt", "b1\nb2\n", "B2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let at_b2: Vec<PathBuf> = (0..each).map(|n| clone(format!("b2-{n}"))).collect();
    if gone {
        std::fs::rename(&bare, tmp.0.join("origin-away.git")).unwrap();
    }
    AwayWorld { url, c1, b0, b1, store, project, at_b1, at_b2, empty }
}

/// `branch_fetch` of the world's handoff into `repo`, origin reached as `remotes` says.
async fn fetch_into(w: &AwayWorld, tmp: &Tmp, repo: &Path, remotes: &WarmOrigin, n: u8) -> Result<Value, String> {
    let thread = thread_n(n);
    let node = EngineNode { repos: HashMap::from([(thread.clone(), repo.to_path_buf())]), dir: tmp.0.join("node"), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let flow = Flow { takes_bridge_multipack: true, store: w.store.clone(), project: w.project.clone(), thread, policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 10, node: &node, remotes };
    fetch_with(&flow, &json!({ "branch": "feat/x" })).await
}

fn holds_handoff(repo: &Path) -> bool {
    !sh(repo, &["for-each-ref", "refs/pill/handoffs/"]).is_empty()
}

/// The cache holds what a bridge is cut from: with a key, or its CLI
/// away, origin is never asked (here it is gone). A boundary the cache
/// never held, origin away, is bridged past from the cache all the same,
/// said so; never with a key whose origin refused, nor masked as a
/// checkout sharing nothing.
#[tokio::test]
async fn a_warm_cache_bridges_for_a_keyed_or_offline_cli_origin_without_asking_it() {
    let tmp = Tmp::new();
    let w = away_world(&tmp, 2, true).await;
    for (n, (what, remotes)) in [("keyed", WarmOrigin::keyed(&w.url)), ("cli away", WarmOrigin::cli_offline(&w.url))].into_iter().enumerate() {
        for repo in [&w.at_b1[n], &w.empty[n]] {
            let fetched = fetch_into(&w, &tmp, repo, &remotes, 10 + n as u8).await.unwrap_or_else(|why| panic!("{what} {}: {why}", repo.display()));
            assert_eq!((fetched["bridged"].as_bool(), fetched["commit"].as_str()), (Some(true), Some(w.c1.as_str())), "{what}: {fetched}");
            assert!(fetched.get("warning").is_none(), "warm: nothing stale to say ({what}): {fetched}");
            assert_eq!(sh(repo, &["diff", "--name-only", &format!("{}..{}", w.b0, w.c1)]), "lib.txt");
        }
        assert_eq!(sh(&w.at_b1[n], &["merge-base", &w.b1, &w.c1]), w.b0, "{what}: joined to its own history");
    }

    // B2, a boundary the cache never held; origin away, its CLI too: the
    // base bridged from the cache as a root of its own, and said so.
    let late = &w.at_b2[0];
    let fetched = fetch_into(&w, &tmp, late, &WarmOrigin::cli_offline(&w.url), 20).await.unwrap();
    assert_eq!((fetched["bridged"].as_bool(), fetched["commit"].as_str()), (Some(true), Some(w.c1.as_str())), "{fetched}");
    let warning = fetched["warning"].as_str().unwrap_or_else(|| panic!("said: {fetched}"));
    assert!(warning.contains(OFFLINE) && warning.contains("hub's cache"), "{warning}");
    assert!(warning.contains(&format!("`git diff {}..{}`", &w.b0[..12], &w.c1[..12])) && warning.contains(&format!("`git rebase --onto HEAD {} refs/pill/handoffs/feat/x`", &w.b0[..12])), "{warning}");
    assert_eq!(sh(late, &["diff", "--name-only", &format!("{}..{}", w.b0, w.c1)]), "lib.txt");

    // With a key, origin's own failure is said: never served stale, never
    // said as a checkout that shares nothing.
    let why = fetch_into(&w, &tmp, &w.at_b2[1], &WarmOrigin::keyed(&w.url), 21).await.unwrap_err();
    assert!(why.contains("https://") && !why.contains(pill_git_handoff::FULL_UNKNOWN), "{why}");
    // Its CLI away, with an empty cache: origin's failure, as it was.
    let other = format!("{}-elsewhere.git", w.url.trim_end_matches(".git"));
    let why = fetch_into(&w, &tmp, &w.at_b2[1], &WarmOrigin::cli_offline(&other), 22).await.unwrap_err();
    assert!(why.contains("could not fetch") && why.contains(OFFLINE) && !why.contains(pill_git_handoff::FULL_UNKNOWN), "{why}");
    // No key needed, origin gone for good: said as it is.
    let why = fetch_into(&w, &tmp, &w.at_b2[1], &WarmOrigin::public(&w.url), 23).await.unwrap_err();
    assert!(why.contains("could not fetch"), "{why}");
    assert!(!holds_handoff(&w.at_b2[1]), "nothing applied");
}

/// A key refused for good (out of reach, a machine revoked or unpaired,
/// a CLI signed in as someone else or not at all, no key kept): the
/// cache never stands in, warm or not; origin's failure and why are said,
/// and nothing lands.
#[tokio::test]
async fn a_key_refused_for_good_never_takes_the_cache_warm_or_stale() {
    let tmp = Tmp::new();
    let w = away_world(&tmp, REFUSED_NOTES.len(), true).await;
    for (n, note) in REFUSED_NOTES.into_iter().enumerate() {
        for (what, repo) in [("warm", &w.at_b1[n]), ("stale", &w.at_b2[n]), ("empty", &w.empty[n])] {
            let why = fetch_into(&w, &tmp, repo, &WarmOrigin::refused(&w.url, note), 30 + n as u8).await.unwrap_err();
            assert!(why.contains("could not fetch") && why.contains(note), "{what}, {note}: {why}");
            assert!(!holds_handoff(repo), "{what}, {note}: nothing applied");
        }
    }
}

/// origin failing for a while (a 503, tried again first): the bridge is
/// cut from the cache and said so; a 403 is origin's refusal, said as it.
#[tokio::test]
async fn origin_failing_for_a_while_bridges_from_the_cache_and_a_refusal_never() {
    let tmp = Tmp::new();
    let w = away_world(&tmp, 3, false).await;
    let failing = tmp.0.join("failing");
    origin_failing(&w.url, &failing, "error: RPC failed; HTTP 503 curl 22 The requested URL returned error: 503\nfatal: expected flush after ref listing");
    let fetched = fetch_into(&w, &tmp, &w.at_b2[0], &WarmOrigin::public(&w.url), 40).await.unwrap();
    assert_eq!(fetched["bridged"].as_bool(), Some(true), "{fetched}");
    let warning = fetched["warning"].as_str().unwrap_or_else(|| panic!("said: {fetched}"));
    assert!(warning.contains("503") && warning.contains("hub's cache"), "{warning}");
    assert_eq!(tries(&failing), 4, "tried again three times first");

    origin_failing(&w.url, &failing, "fatal: unable to access 'https://forge.invalid/a.git/': The requested URL returned error: 403");
    let why = fetch_into(&w, &tmp, &w.at_b2[1], &WarmOrigin::public(&w.url), 41).await.unwrap_err();
    assert!(why.contains("403") && !why.contains(pill_git_handoff::FULL_UNKNOWN), "{why}");
    assert_eq!(tries(&failing), 5, "a refusal is not asked again");
    assert!(!holds_handoff(&w.at_b2[1]));
    // Origin saying the repository is not there stands, its CLI away too.
    origin_failing(&w.url, &failing, "remote: Repository not found.\nfatal: repository 'https://forge.invalid/a.git/' not found");
    let why = fetch_into(&w, &tmp, &w.at_b2[2], &WarmOrigin::cli_offline(&w.url), 42).await.unwrap_err();
    assert!(why.contains("not found") && why.contains(OFFLINE), "{why}");
    assert!(!holds_handoff(&w.at_b2[2]));
}

/// `git_fetch` of a branch origin cannot give just now (its CLI away, or
/// failing a while): the commit the cache last held of it, named or
/// origin's default as last heard, said stale. Never a tag, never a
/// branch the cache never held, never for a key refused for good.
#[tokio::test]
async fn git_fetch_serves_a_cached_branch_while_origin_is_away_and_never_a_tag() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B-root");
    commit(&dev, "lib.txt", "one\n", "B0");
    sh(&dev, &["tag", "v1"]);
    sh(&dev, &["push", "-q", "origin", "main", "v1"]);
    let mut clones: Vec<PathBuf> = (0..8)
        .map(|n| {
            let at = work.join(format!("r{n}"));
            sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), at.to_str().unwrap()]);
            at
        })
        .collect();
    // Cloned once origin is past what the cache holds.
    let newer = work.join("r8");
    clones.push(newer.clone());
    let newer_502 = work.join("r9");
    clones.push(newer_502.clone());
    let b1 = commit(&dev, "other.txt", "b1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let url = file_url(&bare);
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let get = |n: usize, remotes: WarmOrigin, args: Value| {
        let (store, project, repo, dir) = (store.clone(), project.clone(), clones[n].clone(), tmp.0.join("node"));
        async move {
            let thread = thread_n(50 + n as u8);
            let node = EngineNode { repos: HashMap::from([(thread.clone(), repo)]), dir, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
            let flow = Flow { takes_bridge_multipack: true, store, project, thread, policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 10, node: &node, remotes: &remotes };
            git_fetch_with(&flow, &args, false, true).await
        }
    };
    std::fs::create_dir_all(tmp.0.join("node")).unwrap();

    // Origin there: its default branch read (and kept), B1 fetched.
    let fetched = get(0, WarmOrigin::public(&url), json!({})).await.unwrap();
    assert_eq!((fetched["commit"].as_str(), fetched.get("stale_cache")), (Some(b1.as_str()), None), "{fetched}");
    // origin moves on, and goes away.
    let b2 = commit(&dev, "other.txt", "b1\nb2\n", "B2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), newer.to_str().unwrap()]);
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), newer_502.to_str().unwrap()]);
    std::fs::rename(&bare, tmp.0.join("away.git")).unwrap();

    // Its CLI away: main as the cache last held it, named or the default.
    for (n, args) in [(1, json!({ "branch": "main" })), (2, json!({}))] {
        let fetched = get(n, WarmOrigin::cli_offline(&url), args.clone()).await.unwrap_or_else(|why| panic!("{args}: {why}"));
        assert_eq!((fetched["commit"].as_str(), fetched["stale_cache"].as_bool(), fetched["target_ref"].as_str()), (Some(b1.as_str()), Some(true), Some("refs/pill/handoffs/origin/main")), "{args}: {fetched}");
        let warning = fetched["warning"].as_str().unwrap();
        assert!(warning.contains("cached origin/main") && warning.contains(&b1[..12]) && warning.contains(OFFLINE) && warning.contains("landed on `refs/pill/handoffs/origin/main`"), "{warning}");
        assert_eq!(sh(&clones[n], &["rev-parse", "refs/pill/handoffs/origin/main"]), b1);
        assert_ne!(sh(&clones[n], &["rev-parse", "refs/remotes/origin/main"]), b1, "its tracking ref is never moved by a stale fetch");
    }
    // A checkout whose tracking ref is newer than the cache (B2 over B1):
    // B1 lands beside it, never rewinding it; the reason said once.
    let fetched = get(8, WarmOrigin::cli_offline(&url), json!({ "branch": "main" })).await.unwrap();
    assert_eq!((fetched["commit"].as_str(), fetched["stale_cache"].as_bool(), fetched["target_ref"].as_str()), (Some(b1.as_str()), Some(true), Some("refs/pill/handoffs/origin/main")), "{fetched}");
    assert_eq!(sh(&newer, &["rev-parse", "refs/remotes/origin/main"]), b2, "never rewound");
    assert_eq!(sh(&newer, &["rev-parse", "refs/pill/handoffs/origin/main"]), b1);
    let warning = fetched["warning"].as_str().unwrap();
    assert_eq!(warning.matches("origin could not be reached").count(), 1, "{warning}");
    assert!(warning.contains("refs/remotes/origin/main left as it was") && warning.contains("bridged from the hub's cache"), "{warning}");
    assert!(!warning.contains("(then: "), "the bridge's reason is the fetch's, said once: {warning}");
    // Never a tag, nor a branch it never held: origin's failure said.
    for args in [json!({ "tag": "v1" }), json!({ "branch": "feat/never" })] {
        let why = get(3, WarmOrigin::cli_offline(&url), args.clone()).await.unwrap_err();
        assert!(why.contains("could not fetch") && why.contains(OFFLINE), "{args}: {why}");
    }
    // A tracking ref named as its `target_ref`: never rewound to the
    // cache, named or origin's default; origin's failure said.
    for args in [json!({ "branch": "main", "target_ref": "refs/remotes/origin/main" }), json!({ "target_ref": "refs/remotes/origin/main" })] {
        let why = get(3, WarmOrigin::cli_offline(&url), args.clone()).await.unwrap_err();
        let named = args["target_ref"].as_str().unwrap();
        assert!(why.contains(OFFLINE) && why.contains(&format!("never landed on `{named}`")) && why.contains("refs/pill/handoffs/origin/main"), "{args}: {why}");
        assert!(!why.contains(") ("), "one parenthetical, the hint after its note: {args}: {why}");
    }
    // A tag named as its `target_ref`: never landed on what the cache
    // held, for a tag never moves again once a node holds it.
    // Absent only: `rev-parse --verify --quiet` exits 1 with nothing said,
    // never a clone git could not read.
    let stale_tag = |n: usize| {
        let out = std::process::Command::new("git").args(["-C", clones[n].to_str().unwrap(), "rev-parse", "--verify", "--quiet", "refs/tags/stale-tag"]).output().unwrap();
        assert!(out.status.code() == Some(1) || out.status.success(), "rev-parse in clone {n}: {out:?}");
        out.stdout
    };
    for args in [json!({ "branch": "main", "target_ref": "refs/tags/stale-tag" }), json!({ "target_ref": "refs/tags/stale-tag" })] {
        let why = get(3, WarmOrigin::cli_offline(&url), args.clone()).await.unwrap_err();
        assert!(why.contains(OFFLINE) && why.contains("never landed on `refs/tags/stale-tag`") && why.contains("refs/pill/handoffs/origin/main"), "{args}: {why}");
        assert!(stale_tag(3).is_empty(), "no tag made: {args}");
    }
    // A key refused for good: never.
    for note in REFUSED_NOTES {
        for args in [json!({ "branch": "main" }), json!({})] {
            let why = get(4, WarmOrigin::refused(&url, note), args.clone()).await.unwrap_err();
            assert!(why.contains(note) && why.contains("could not"), "{note} {args}: {why}");
        }
    }
    assert_eq!(sh(&clones[3], &["rev-parse", "refs/remotes/origin/main"]), sh(&clones[3], &["rev-parse", "HEAD"]), "nothing landed");

    // origin back, failing a while: served stale too; a 403 never.
    std::fs::rename(tmp.0.join("away.git"), &bare).unwrap();
    let failing = tmp.0.join("failing");
    origin_failing(&url, &failing, "fatal: unable to access 'https://forge.invalid/a.git/': The requested URL returned error: 502");
    for (n, args) in [(5, json!({ "branch": "main" })), (6, json!({}))] {
        let fetched = get(n, WarmOrigin::public(&url), args.clone()).await.unwrap_or_else(|why| panic!("{args}: {why}"));
        assert_eq!((fetched["commit"].as_str(), fetched["stale_cache"].as_bool()), (Some(b1.as_str()), Some(true)), "{args}: {fetched}");
        assert!(fetched["warning"].as_str().unwrap().contains("502"), "{fetched}");
    }
    // A checkout newer than the cache, bridged from it too: the fetch's
    // and the bridge's failures said as one warning, "could not be
    // reached" once.
    let fetched = get(9, WarmOrigin::public(&url), json!({ "branch": "main" })).await.unwrap();
    assert_eq!((fetched["commit"].as_str(), fetched["stale_cache"].as_bool()), (Some(b1.as_str()), Some(true)), "{fetched}");
    let warning = fetched["warning"].as_str().unwrap();
    assert!(warning.contains("502") && warning.contains("bridged from the hub's cache"), "{warning}");
    assert_eq!(warning.matches("origin could not be reached").count(), 1, "{warning}");
    // The bridge's own failure (a sync, not the branch's fetch) said right
    // after what it took, before the rebase hint said after it.
    let (then, hint) = (warning.find("which may be behind it (then: ").unwrap_or_else(|| panic!("{warning}")), warning.find("git rebase --onto").unwrap_or_else(|| panic!("{warning}")));
    // "error: 502", never a bare "502" the window's short SHAs may hold.
    assert!(then < hint && warning[then..hint].contains("error: 502"), "{warning}");
    let why = get(7, WarmOrigin::public(&url), json!({ "branch": "main", "target_ref": "refs/remotes/origin/main" })).await.unwrap_err();
    assert!(why.contains("502") && why.contains("never landed on `refs/remotes/origin/main`"), "{why}");
    let why = get(7, WarmOrigin::public(&url), json!({ "branch": "main", "target_ref": "refs/tags/stale-tag" })).await.unwrap_err();
    assert!(why.contains("502") && why.contains("never landed on `refs/tags/stale-tag`"), "{why}");
    assert!(stale_tag(7).is_empty(), "no tag made");
    let why = get(7, WarmOrigin::public(&url), json!({ "tag": "v1" })).await.unwrap_err();
    assert!(why.contains("502"), "{why}");
    origin_failing(&url, &failing, "fatal: unable to access 'https://forge.invalid/a.git/': The requested URL returned error: 403");
    let why = get(7, WarmOrigin::public(&url), json!({ "branch": "main" })).await.unwrap_err();
    assert!(why.contains("403"), "{why}");
    // Origin's own answer that it is not there stands, its CLI away or not.
    origin_failing(&url, &failing, "fatal: couldn't find remote ref refs/heads/main");
    let why = get(7, WarmOrigin::cli_offline(&url), json!({ "branch": "main" })).await.unwrap_err();
    assert!(why.contains("origin has no branch `main`"), "{why}");
    origin_failing(&url, &failing, "remote: Repository not found.\nfatal: repository 'https://forge.invalid/a.git/' not found");
    let why = get(7, WarmOrigin::cli_offline(&url), json!({})).await.unwrap_err();
    assert!(why.contains("not found"), "{why}");
}

/// Several repositories cloned side by side, and no `folder` named: the
/// handoff lands in the one its repository is cloned into, only when that
/// checkout is of it; a `folder` named is never second-guessed.
#[tokio::test]
async fn with_several_repositories_side_by_side_a_fetch_finds_its_own_checkout() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let repo = |at: &Path| {
        init_bare(at);
        let dev = tmp.0.join(unique_name("dev-"));
        sh(&tmp.0, &["clone", "-q", &file_url(at), dev.to_str().unwrap()]);
        sh(&dev, &["checkout", "-q", "-b", "main"]);
        let b0 = commit(&dev, "README.md", &format!("{}\n", at.display()), "B0");
        sh(&dev, &["push", "-q", "origin", "main"]);
        b0
    };
    let bare = tmp.0.join("origin.git");
    let b0 = repo(&bare);
    let other = tmp.0.join("api.git");
    repo(&other);
    let twin = tmp.0.join("elsewhere").join("origin.git");
    std::fs::create_dir_all(twin.parent().unwrap()).unwrap();
    repo(&twin);
    let a = work.join("a");
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), a.to_str().unwrap()]);
    sh(&a, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    // Side by side: `origin` (as its repository's name says) and `api`.
    let side_by_side = |name: &str, origin_of: &Path| {
        let ws = work.join(name);
        std::fs::create_dir_all(&ws).unwrap();
        sh(&ws, &["clone", "-q", "--depth=1", &file_url(origin_of), "origin"]);
        sh(&ws, &["clone", "-q", "--depth=1", &file_url(&other), "api"]);
        ws
    };
    let ws = side_by_side("ws", &bare);
    let wrong = side_by_side("wrong", &twin);
    let originless = work.join("originless");
    std::fs::create_dir_all(originless.join("origin")).unwrap();
    sh(&originless.join("origin"), &["init", "-q"]);
    // Its own repository not cloned there (`api` alone), and one whose
    // folder for it is there but empty: as a node says, a folder a
    // repository would be made in, with no `origin` of its own.
    let missing = work.join("missing");
    std::fs::create_dir_all(&missing).unwrap();
    sh(&missing, &["clone", "-q", "--depth=1", &file_url(&other), "api"]);
    let hollow = work.join("hollow");
    std::fs::create_dir_all(hollow.join("origin")).unwrap();
    sh(&hollow, &["clone", "-q", "--depth=1", &file_url(&other), "api"]);
    std::fs::write(ws.join("notes.txt"), "not a folder\n").unwrap();

    let (tp, tw, tx, ty, tz) = (thread_n(60), thread_n(61), thread_n(62), thread_n(63), thread_n(64));
    let (tm, th, tg) = (thread_n(65), thread_n(66), thread_n(67));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode {
        repos: HashMap::from([(tp.clone(), a.clone()), (tw.clone(), ws.clone()), (tx.clone(), wrong.clone()), (ty.clone(), originless.clone()), (tz.clone(), ws.clone()), (tm.clone(), missing.clone()), (th.clone(), hollow.clone()), (tg.clone(), work.join("gone"))]),
        dir: scratch,
        exports: Mutex::new(HashMap::new()),
        staged: Mutex::new(HashMap::new()),
    };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    publish_with(&flow_of(&store, &project, &origin, &node, &tp, false, 1), &json!({}), "gho_side".into()).await.unwrap();

    let fetched = fetch_with(&flow_of(&store, &project, &origin, &node, &tw, false, 2), &json!({ "branch": "feat/x" })).await.unwrap();
    assert!(fetched["root_dir"].as_str().unwrap().ends_with("/ws/origin"), "{fetched}");
    assert_eq!(sh(&ws.join("origin"), &["rev-parse", "refs/pill/handoffs/feat/x"]), c1);
    assert!(sh(&ws.join("api"), &["for-each-ref", "refs/pill/"]).is_empty());
    // Origin's own branch, the same way.
    let fetched = git_fetch_with(&flow_of(&store, &project, &origin, &node, &tw, false, 3), &json!({ "branch": "main" }), false, true).await.unwrap();
    assert_eq!((fetched["commit"].as_str(), fetched["root_dir"].as_str().map(|d| d.ends_with("/ws/origin"))), (Some(b0.as_str()), Some(true)), "{fetched}");

    // A checkout there of another repository, or of none: refused, saying
    // where it looked.
    for (thread, ws, n) in [(&tx, &wrong, 4), (&ty, &originless, 5)] {
        let why = fetch_with(&flow_of(&store, &project, &origin, &node, thread, false, n), &json!({ "branch": "feat/x" })).await.unwrap_err();
        assert!(why.contains("is in no Git working tree") && why.contains("`origin`") && why.contains("name `folder`"), "{why}");
        assert!(sh(&ws.join("origin"), &["for-each-ref", "refs/pill/"]).is_empty(), "nothing applied");
    }
    // Its folder not there, or there and empty: the node would make a new
    // repository with no `origin` there, so it is refused, never made.
    for (thread, ws, n) in [(&tm, &missing, 6), (&th, &hollow, 7)] {
        let why = fetch_with(&flow_of(&store, &project, &origin, &node, thread, false, n), &json!({ "branch": "feat/x" })).await.unwrap_err();
        assert!(why.contains("is in no Git working tree") && why.contains("its folder `origin` holds no checkout of") && why.contains("name `folder`"), "{why}");
        assert!(std::fs::read_dir(ws.join("origin")).map_or(true, |mut entries| entries.next().is_none()), "nothing made: {}", ws.display());
        assert!(sh(&ws.join("api"), &["for-each-ref", "refs/pill/"]).is_empty(), "nothing applied");
    }
    // The thread's own folder gone: refused, never looked for beside it.
    // A node says so from `own_of` ("this thread's folder <f>: No such
    // file or directory"), or, gone between its two looks, from
    // `within_for_fetch` ("is gone", as the stand-in says): either way
    // "this thread's folder".
    let why = fetch_with(&flow_of(&store, &project, &origin, &node, &tg, false, 8), &json!({ "branch": "feat/x" })).await.unwrap_err();
    assert!(why.contains("this thread's folder") && !why.contains("`origin`"), "{why}");
    // A folder named is taken as it is: never another, `.` (the thread's
    // own, in no working tree) too.
    let why = fetch_with(&flow_of(&store, &project, &origin, &node, &tz, false, 9), &json!({ "branch": "feat/x", "folder": "notes.txt", "ref_name": "refs/pill/handoffs/named" })).await.unwrap_err();
    assert!(why.contains("not a folder") && !why.contains("`origin`"), "{why}");
    let why = fetch_with(&flow_of(&store, &project, &origin, &node, &tz, false, 10), &json!({ "branch": "feat/x", "folder": ".", "ref_name": "refs/pill/handoffs/named" })).await.unwrap_err();
    assert!(why.contains("is in no Git working tree") && !why.contains("`origin`"), "{why}");
    assert!(sh(&ws.join("origin"), &["for-each-ref", "refs/pill/handoffs/named"]).is_empty(), "nothing applied");
    let fetched = fetch_with(&flow_of(&store, &project, &origin, &node, &tz, false, 11), &json!({ "branch": "feat/x", "folder": "origin", "ref_name": "refs/pill/handoffs/named" })).await.unwrap();
    assert!(fetched["root_dir"].as_str().unwrap().ends_with("/ws/origin"), "{fetched}");
    assert_eq!(sh(&ws.join("origin"), &["rev-parse", "refs/pill/handoffs/named"]), c1);
}

// ------------------------------------------- a local `origin` (a clone)

/// A project's configured repositories (`repos`, by their network
/// addresses), each reached at the test's local `origin` (`bare`), as
/// [`remote_for`] holds them: a local path is never one, nor an address
/// not among them.
struct ProjectOrigin {
    bare: PathBuf,
    repos: Vec<String>,
}

impl Remotes for ProjectOrigin {
    fn remote<'a>(&'a self, origin_url: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<Origin, String>> + Send + 'a>> {
        let found = (|| -> Result<Origin, String> {
            let origin_url = origin_url.ok_or("the handoff's repository has no `origin`, so the hub cannot reach it")?;
            if is_local_origin_url(origin_url) {
                return Err(local_origin_unreachable(origin_url));
            }
            if !self.repos.iter().any(|url| normal_url(url) == normal_url(origin_url)) {
                return Err(format!("{} is not one of this project's repositories: add it in the project's settings, with a Git account that reaches it", git_url_without_credentials(origin_url)));
            }
            Ok(Origin { remote: Remote { url: file_url(&self.bare), auth: None, allow_local: true }, push: PushOptions::default(), token_note: None, cli_offline: false })
        })();
        Box::pin(async move { found })
    }

    fn repo_of<'a>(&'a self, repo: Option<&'a str>) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        let picked = pick_repo(&self.repos, repo);
        Box::pin(async move { picked })
    }

    fn project_repos<'a>(&'a self) -> Pin<Box<dyn Future<Output = Result<Vec<String>, String>> + Send + 'a>> {
        let repos = self.repos.clone();
        Box::pin(async move { Ok(repos) })
    }

    /// All is seen: what an answer or refusal then names is tested.
    fn named_seen<'a>(&'a self, asked: Named) -> Pin<Box<dyn Future<Output = Result<Named, String>> + Send + 'a>> {
        Box::pin(async { Ok(asked) })
    }
}

/// [`EngineNode`], with the folder each export was asked for kept.
struct RecordingNode<'n> {
    inner: &'n EngineNode,
    folders: Mutex<Vec<Option<String>>>,
}

impl RecordingNode<'_> {
    /// The folder the last export was asked for.
    fn last_folder(&self) -> Option<String> {
        self.folders.lock().unwrap().last().cloned().flatten()
    }
}

impl NodeLink for RecordingNode<'_> {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        if let HubFrame::GitBundleExport(o) = &order {
            self.folders.lock().unwrap().push(o.folder.clone());
        }
        let answer = self.inner.answer(order);
        Box::pin(async move { answer })
    }
}

fn project_flow<'a>(store: &Arc<Store>, project: &ProjectId, remotes: &'a dyn Remotes, node: &'a dyn NodeLink, thread: &ThreadId, hive: bool, now: i64) -> Flow<'a> {
    let policy = if hive { PushPolicy::AnyBranch } else { PushPolicy::WipOnly };
    Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: thread.clone(), policy, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node, remotes }
}

/// Keeps a copy of the handoff `id` (its very bundle) as `as_id`, saying
/// `origin_url`: as a handoff published before the hub resolved or
/// refused a local `origin` was kept.
fn kept_as(store: &Store, tmp: &Tmp, project: &ProjectId, id: &str, as_id: &str, origin_url: Option<&str>) {
    let original = resolve(store, project.as_str(), Some(id), None, None, 1).unwrap();
    let incoming = tmp.0.join(unique_name("copy-"));
    std::fs::copy(store.bundle_path(project.as_str(), id), &incoming).unwrap();
    let repo = origin_url.map(normal_url).unwrap_or_else(|| "local".into());
    store.insert(&Handoff { id: as_id.into(), origin_url: origin_url.map(str::to_owned), repo, ..original }, &incoming).unwrap();
}

/// The `origin` the handoff `id` was kept with.
fn kept_origin(store: &Store, project: &ProjectId, id: &str) -> Option<String> {
    resolve(store, project.as_str(), Some(id), None, None, 1).unwrap().origin_url
}

#[tokio::test]
async fn a_local_clones_origin_is_refused_resolved_by_repo_or_warned_of_and_bridged_from_the_receivers_origin() {
    let tmp = Tmp::new();
    let net = "https://github.com/org/proj.git";
    // origin at B0; a depth-1 checkout taken then (it lacks what follows);
    // origin moves on to B1.
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let own = tmp.0.join("own");
    std::fs::create_dir_all(&own).unwrap();
    // Receivers whose own `origin` is the project's, each bridged once.
    let receivers: Vec<PathBuf> = (1..=3)
        .map(|n| {
            let at = own.join(format!("receiver-{n}"));
            sh(&own, &["clone", "-q", "--depth=1", &file_url(&bare), at.to_str().unwrap()]);
            sh(&at, &["remote", "set-url", "origin", net]);
            at
        })
        .collect();
    let local_receiver = own.join("local-receiver");
    sh(&own, &["clone", "-q", "--depth=1", &file_url(&bare), local_receiver.to_str().unwrap()]);
    let b1 = commit(&dev, "lib.txt", "one\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    // The project's checkout (its origin the network one), and a thread's
    // local clone of it: its origin a local path.
    let proj = own.join("proj");
    sh(&own, &["clone", "-q", &file_url(&bare), proj.to_str().unwrap()]);
    sh(&proj, &["remote", "set-url", "origin", net]);
    let wt = own.join("wt-1512");
    sh(&own, &["clone", "-q", proj.to_str().unwrap(), wt.to_str().unwrap()]);
    sh(&wt, &["checkout", "-q", "-b", "feat/local"]);
    let c1 = commit(&wt, "x.txt", "x\n", "C1");
    sh(&proj, &["checkout", "-q", "-b", "feat/p"]);
    commit(&proj, "p.txt", "p\n", "P1");

    let (tw, tp, tl, th) = (thread_n(31), thread_n(32), thread_n(34), thread_n(35));
    let tr: Vec<ThreadId> = (0..3).map(|n| thread_n(40 + n)).collect();
    let mut repos: HashMap<ThreadId, PathBuf> = [(tw.clone(), wt.clone()), (tp.clone(), proj.clone()), (tl.clone(), local_receiver.clone()), (th.clone(), proj.clone())].into_iter().collect();
    repos.extend(tr.iter().cloned().zip(receivers.iter().cloned()));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let node = RecordingNode { inner: &engine, folders: Mutex::new(Vec::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000031".parse().unwrap();
    let configured = ProjectOrigin { bare: bare.clone(), repos: vec![net.into(), "https://github.com/org/other.git".into()] };

    // 1. A project with repositories: a local `origin` is refused before
    //    anything is kept, saying how to point it at the one its name picks.
    let why = publish_with(&project_flow(&store, &project, &configured, &node, &tw, false, 1), &json!({}), "gho_l0".into()).await.unwrap_err();
    assert!(why.contains("local path") && why.contains(proj.to_str().unwrap()), "{why}");
    assert!(why.contains("git remote set-url origin https://github.com/org/proj") && why.contains("passing `folder: \".\"` and `repo: \"proj\"`"), "the one its name picks, with the folder this publish used: {why}");
    assert!(store.list(project.as_str(), &Filter { limit: 10, ..Filter::default() }, 2).unwrap().is_empty(), "nothing kept");
    assert!(!store.bundle_path(project.as_str(), "gho_l0").exists());
    // None its name picks: the project's repositories are listed.
    let unnamed = ProjectOrigin { bare: bare.clone(), repos: vec!["https://github.com/org/alpha.git".into(), "https://github.com/org/beta.git".into()] };
    let why = publish_with(&project_flow(&store, &project, &unnamed, &node, &tw, false, 1), &json!({}), "gho_l0".into()).await.unwrap_err();
    assert!(why.contains("https://github.com/org/alpha.git") && why.contains("https://github.com/org/beta.git") && why.contains("git worktree") && why.contains("passing `folder: \".\"` and `repo`"), "{why}");
    assert!(store.list(project.as_str(), &Filter { limit: 10, ..Filter::default() }, 2).unwrap().is_empty(), "nothing kept");
    // A publish that named its folder is told to keep it.
    let why = publish_with(&project_flow(&store, &project, &configured, &node, &tw, false, 1), &json!({ "folder": "." }), "gho_l0".into()).await.unwrap_err();
    assert!(why.contains("keeping `folder` and passing `repo: \"proj\"`") && !why.contains("`folder: \".\"`"), "{why}");
    let why = publish_with(&project_flow(&store, &project, &unnamed, &node, &tw, false, 1), &json!({ "folder": "." }), "gho_l0".into()).await.unwrap_err();
    assert!(why.contains("keeping `folder` and passing `repo`"), "{why}");
    assert!(store.list(project.as_str(), &Filter { limit: 10, ..Filter::default() }, 2).unwrap().is_empty(), "nothing kept");

    // 2. An explicit `repo` puts the project's address in its place, the
    //    folder the hint said (`.`, the thread's own) sent as it is.
    let published = publish_with(&project_flow(&store, &project, &configured, &node, &tw, false, 3), &json!({ "folder": ".", "repo": "proj" }), "gho_l1".into()).await.unwrap();
    assert_eq!(node.last_folder().as_deref(), Some("."), "`folder` is sent, never the folder `repo` alone would name");
    assert_eq!((published["branch"].as_str(), published["commit"].as_str(), published["base_commit"].as_str()), (Some("feat/local"), Some(c1.as_str()), Some(b1.as_str())));
    assert_eq!(kept_origin(&store, &project, "gho_l1").as_deref(), Some("https://github.com/org/proj"));
    assert_eq!(published["repo"].as_str(), Some("https://github.com/org/proj"), "{published}");
    assert!(published.get("warning").is_none(), "{published}");
    let why = publish_with(&project_flow(&store, &project, &configured, &node, &tw, false, 3), &json!({ "folder": ".", "repo": "nope" }), "gho_lx".into()).await.unwrap_err();
    assert!(why.contains("not one of this project's repositories"), "{why}");

    // 3. A network `origin` with both `folder` and `repo` named is checked.
    let why = publish_with(&project_flow(&store, &project, &configured, &node, &tp, false, 4), &json!({ "folder": "proj", "repo": "other" }), "gho_p0".into()).await.unwrap_err();
    assert!(why.contains("https://github.com/org/proj.git") && why.contains("https://github.com/org/other"), "{why}");
    let published = publish_with(&project_flow(&store, &project, &configured, &node, &tp, false, 4), &json!({ "folder": "proj", "repo": "org/proj" }), "gho_p1".into()).await.unwrap();
    assert!(published.get("warning").is_none(), "{published}");
    assert_eq!(kept_origin(&store, &project, "gho_p1").as_deref(), Some(net));
    publish_with(&project_flow(&store, &project, &configured, &node, &tp, false, 5), &json!({ "repo": "other" }), "gho_p2".into()).await.unwrap();
    assert_eq!(kept_origin(&store, &project, "gho_p2").as_deref(), Some(net), "`repo` alone picks the folder, never checked against the address said");
    // The same repository in another case: kept as the project names it.
    let cased = ProjectOrigin { bare: bare.clone(), repos: vec!["https://github.com/Org/Proj.git".into()] };
    publish_with(&project_flow(&store, &project, &cased, &node, &tp, false, 5), &json!({ "folder": "proj", "repo": "proj" }), "gho_p3".into()).await.unwrap();
    assert_eq!(kept_origin(&store, &project, "gho_p3").as_deref(), Some("https://github.com/Org/Proj"));

    // 4. A project with no repositories: kept, with a warning, and with
    //    the uncommitted-changes one too when both are due.
    let bare_project = ProjectOrigin { bare: bare.clone(), repos: Vec::new() };
    let published = publish_with(&project_flow(&store, &project, &bare_project, &node, &tw, false, 6), &json!({}), "gho_l2".into()).await.unwrap();
    assert_eq!(kept_origin(&store, &project, "gho_l2").as_deref(), proj.to_str());
    assert_eq!(published["repo"].as_str(), proj.to_str(), "{published}");
    let warning = published["warning"].as_str().unwrap_or_default();
    assert!(warning.contains("is a local path") && warning.contains("already hold its base commit"), "{published}");
    std::fs::write(wt.join("x.txt"), "changed\n").unwrap();
    let published = publish_with(&project_flow(&store, &project, &bare_project, &node, &tw, false, 7), &json!({}), "gho_l3".into()).await.unwrap();
    let warning = published["warning"].as_str().unwrap_or_default();
    assert!(warning.contains("uncommitted changes") && warning.contains("; ") && warning.contains("is a local path"), "both said: {published}");
    sh(&wt, &["checkout", "--", "x.txt"]);
    // `repo` in a project with none: kept, warned of, never refused.
    let published = publish_with(&project_flow(&store, &project, &bare_project, &node, &tw, false, 7), &json!({ "folder": ".", "repo": "proj" }), "gho_l4".into()).await.unwrap();
    assert_eq!(kept_origin(&store, &project, "gho_l4").as_deref(), proj.to_str());
    assert!(published["warning"].as_str().unwrap_or_default().contains("is a local path"), "{published}");
    // No `origin` at all: kept, warned of; or put in place by `repo`.
    sh(&wt, &["remote", "remove", "origin"]);
    let published = publish_with(&project_flow(&store, &project, &bare_project, &node, &tw, false, 8), &json!({}), "gho_n1".into()).await.unwrap();
    assert_eq!(kept_origin(&store, &project, "gho_n1"), None);
    assert_eq!(published["repo"].as_str(), Some("local"), "{published}");
    assert!(published["warning"].as_str().unwrap_or_default().contains("no `origin` remote"), "{published}");
    publish_with(&project_flow(&store, &project, &configured, &node, &tw, false, 9), &json!({ "folder": ".", "repo": "proj" }), "gho_n2".into()).await.unwrap();
    assert_eq!(kept_origin(&store, &project, "gho_n2").as_deref(), Some("https://github.com/org/proj"));
    let published = publish_with(&project_flow(&store, &project, &bare_project, &node, &tw, false, 9), &json!({ "folder": ".", "repo": "proj" }), "gho_n3".into()).await.unwrap();
    assert_eq!(kept_origin(&store, &project, "gho_n3"), None, "a project with no repository: `repo` names none");
    assert!(published["warning"].as_str().unwrap_or_default().contains("no `origin` remote"), "{published}");
    sh(&wt, &["remote", "add", "origin", proj.to_str().unwrap()]);

    // 5. A handoff kept with a local `origin` (gho_l2) or none (gho_n1)
    //    is bridged from the receiver's own `origin`, one of the project's.
    for (n, id) in [(0, "gho_l2"), (1, "gho_n1")] {
        let fetched = fetch_with(&project_flow(&store, &project, &configured, &node, &tr[n], false, 10), &json!({ "handoff": id })).await.unwrap_or_else(|why| panic!("{id}: {why}"));
        assert_eq!(fetched["bridged"].as_bool(), Some(true), "{id}: {fetched}");
        assert_eq!(sh(&receivers[n], &["rev-parse", "refs/pill/handoffs/feat/local"]), c1);
    }
    // A receiver whose own `origin` is a local path too: told plainly.
    let why = fetch_with(&project_flow(&store, &project, &configured, &node, &tl, false, 11), &json!({ "handoff": "gho_l2" })).await.unwrap_err();
    assert!(why.contains("is a local path, not a repository URL the hub can reach"), "{why}");
    assert!(!why.contains("add it in the project's settings"), "{why}");
    // A handoff with a network `origin` not the project's is never bridged
    // from the receiver's instead.
    kept_as(&store, &tmp, &project, "gho_l1", "gho_u1", Some("https://github.com/other/unlinked"));
    let why = fetch_with(&project_flow(&store, &project, &configured, &node, &tr[2], false, 12), &json!({ "handoff": "gho_u1" })).await.unwrap_err();
    assert!(why.contains("https://github.com/other/unlinked") && why.contains("not one of this project's repositories"), "{why}");
    // And one with the project's own address bridges as ever.
    let fetched = fetch_with(&project_flow(&store, &project, &configured, &node, &tr[2], false, 13), &json!({ "handoff": "gho_l1" })).await.unwrap();
    assert_eq!(fetched["bridged"].as_bool(), Some(true), "{fetched}");
    assert_eq!(sh(&receivers[2], &["rev-parse", "refs/pill/handoffs/feat/local"]), c1);

    // 6. A push of a handoff with a local `origin` is told so, plainly.
    let why = push_with(&project_flow(&store, &project, &configured, &node, &th, true, 14), &json!({ "handoff": "gho_l2", "remote_branch": "feat/local" }), "ghp_l".into()).await.unwrap_err();
    assert!(why.contains("is a local path, not a repository URL the hub can reach"), "{why}");
    assert_eq!(local_origin_unreachable("file:///own/wt"), "`file:///own/wt` is a local path, not a repository URL the hub can reach: fetch into an existing checkout of the project's repository, or point `origin` at the repository URL and publish the handoff again");

    // 7. A sleep's checkpoint of a local clone is kept whatever its
    //    `origin`: never refused.
    let at = Checkpoint {
        store: store.clone(),
        project: &project,
        thread: &tw,
        folder: None,
        item: None,
        note: "before sleep",
        max_bytes: CHECKPOINT_BUNDLE_MOST,
        deadline: tokio::time::Instant::now() + Duration::from_secs(30),
        step_wait: Duration::from_secs(30),
        now: 15,
        id: "gho_cp".into(),
    };
    match checkpoint_with(&node, &at).await {
        CheckpointOutcome::Saved { handoff, .. } => assert_eq!(handoff.origin_url.as_deref(), proj.to_str()),
        other => panic!("a local clone's checkpoint is kept: {other:?}"),
    }
}

/// A refusal names a repository only when the folder's name is its
/// address or the end of its path, never a part of it: otherwise it lists
/// them all.
#[test]
fn a_refused_local_origin_names_a_repository_only_by_its_whole_name() {
    let configured = vec!["https://github.com/org/proj.git".to_owned(), "https://github.com/org/other.git".to_owned()];
    let picked = local_origin_refused("/own/proj/", &configured, false);
    assert!(picked.contains("git remote set-url origin https://github.com/org/proj`") && picked.contains("passing `folder: \".\"` and `repo: \"proj\"`"), "{picked}");
    let picked = local_origin_refused("file:///own/Proj.git", &configured, true);
    assert!(picked.contains("set-url origin https://github.com/org/proj`") && picked.contains("keeping `folder` and passing `repo: \"Proj\"`"), "{picked}");
    for part in ["/own/pr", "/own/oj", "/own/org"] {
        let listed = local_origin_refused(part, &configured, false);
        assert!(listed.contains("This project's repositories: https://github.com/org/proj.git, https://github.com/org/other.git") && !listed.contains("set-url origin https://"), "{part}: {listed}");
    }
}

/// A network `origin` that is not one of the project's repositories (its
/// project has others, or none) is published with a warning saying so,
/// never silently: a checkout holding its base fetches it as it is, one
/// lacking it is told what it lacks and why the hub cannot bridge it. The
/// same repository in another case is kept as the project names it.
#[tokio::test]
async fn an_unregistered_network_origin_is_warned_of_at_publish_and_a_fetch_needing_a_bridge_says_what_it_lacks() {
    let tmp = Tmp::new();
    let net = "https://github.com/org/proj.git";
    let unlinked = "https://github.com/org/unlinked.git";
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    // A receiver taken at B0 (it lacks B1, the handoff's base).
    let lacking = tmp.0.join("lacking");
    sh(&tmp.0, &["clone", "-q", "--depth=1", &file_url(&bare), lacking.to_str().unwrap()]);
    sh(&lacking, &["remote", "set-url", "origin", net]);
    let b1 = commit(&dev, "lib.txt", "one\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    // One that holds B1, and the worker's checkout: its `origin` a
    // network address the project never added.
    let holder = tmp.0.join("holder");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), holder.to_str().unwrap()]);
    let wt = tmp.0.join("wt");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), wt.to_str().unwrap()]);
    sh(&wt, &["remote", "set-url", "origin", unlinked]);
    sh(&wt, &["checkout", "-q", "-b", "feat/u"]);
    let u1 = commit(&wt, "u.txt", "u\n", "U1");

    let (tw, tl, th) = (thread_n(61), thread_n(62), thread_n(63));
    let repos: HashMap<ThreadId, PathBuf> = [(tw.clone(), wt.clone()), (tl.clone(), lacking.clone()), (th.clone(), holder.clone())].into_iter().collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000061".parse().unwrap();
    let configured = ProjectOrigin { bare: bare.clone(), repos: vec![net.into()] };
    let none = ProjectOrigin { bare: bare.clone(), repos: Vec::new() };

    // 1. Published, kept as it is, and warned of: in a project with other
    //    repositories, and in one with none.
    for (n, remotes) in [(1, &configured), (2, &none)] {
        let id = format!("gho_u{n}");
        let published = publish_with(&project_flow(&store, &project, remotes, &node, &tw, false, n), &json!({}), id.clone()).await.unwrap();
        assert_eq!((published["commit"].as_str(), published["base_commit"].as_str()), (Some(u1.as_str()), Some(b1.as_str())), "{published}");
        assert_eq!(kept_origin(&store, &project, &id).as_deref(), Some(unlinked));
        let warning = published["warning"].as_str().unwrap_or_default();
        assert!(warning.contains(unlinked) && warning.contains("is not one of this project's repositories") && warning.contains("already holds its base commit"), "{n}: {published}");
        assert!(warning.contains("added in the project's settings"), "{n}: {published}");
    }

    // 2. A checkout holding the base fetches it as it is: nothing bridged,
    //    origin never asked.
    let fetched = fetch_with(&project_flow(&store, &project, &configured, &node, &th, false, 3), &json!({ "handoff": "gho_u1" })).await.unwrap();
    assert_eq!(fetched["bridged"].as_bool(), Some(false), "{fetched}");
    assert_eq!(sh(&holder, &["rev-parse", "refs/pill/handoffs/feat/u"]), u1);

    // 3. One lacking it is told what it lacks, and why it is not bridged.
    let why = fetch_with(&project_flow(&store, &project, &configured, &node, &tl, false, 4), &json!({ "handoff": "gho_u1" })).await.unwrap_err();
    assert!(why.contains("github.com/org/unlinked") && why.contains("not one of this project's repositories"), "{why}");
    assert!(why.contains(&format!("this checkout lacks the base commit {} it is built on", &b1[..12])) && why.contains("already holds it fetches this as it is"), "{why}");
    assert!(sh(&lacking, &["for-each-ref", "refs/pill/"]).is_empty(), "nothing applied");

    // 4. The same repository in another case: kept as the project names
    //    it, unwarned, so a bridge and a push find it.
    let cased = ProjectOrigin { bare: bare.clone(), repos: vec!["https://github.com/Org/Unlinked.git".into()] };
    let published = publish_with(&project_flow(&store, &project, &cased, &node, &tw, false, 5), &json!({}), "gho_u3".into()).await.unwrap();
    assert!(published.get("warning").is_none(), "{published}");
    assert_eq!(kept_origin(&store, &project, "gho_u3").as_deref(), Some("https://github.com/Org/Unlinked"));
    let fetched = fetch_with(&project_flow(&store, &project, &cased, &node, &tl, false, 6), &json!({ "handoff": "gho_u3" })).await.unwrap();
    assert_eq!(fetched["bridged"].as_bool(), Some(true), "{fetched}");
    assert_eq!(sh(&lacking, &["rev-parse", "refs/pill/handoffs/feat/u"]), u1);
    // And one the project names exactly: unwarned, kept as said.
    let exact = ProjectOrigin { bare, repos: vec![unlinked.into()] };
    let published = publish_with(&project_flow(&store, &project, &exact, &node, &tw, false, 7), &json!({}), "gho_u4".into()).await.unwrap();
    assert!(published.get("warning").is_none(), "{published}");
    assert_eq!(kept_origin(&store, &project, "gho_u4").as_deref(), Some(unlinked));
}

#[test]
fn a_refused_bridge_says_what_the_checkout_lacks() {
    let (base, other) = ("a".repeat(40), "b".repeat(40));
    let said = |missing: Option<&[String]>, has_base: bool, unshallow: bool| bridge_refused("no way".into(), &base, has_base, missing, unshallow);
    assert_eq!(said(Some(std::slice::from_ref(&base)), false, false), "no way (this checkout lacks the base commit aaaaaaaaaaaa it is built on, which the hub bridges from that repository: a checkout that already holds it fetches this as it is)");
    assert!(said(Some(&[base.clone(), other.clone()]), false, false).contains("lacks the base commit aaaaaaaaaaaa it is built on and 1 more it needs"));
    assert!(said(Some(std::slice::from_ref(&other)), true, false).contains("lacks 1 commit it is built on (first bbbbbbbbbbbb)"));
    assert!(said(Some(&[other.clone(), "c".repeat(40)]), true, false).contains("lacks 2 commits it is built on (first bbbbbbbbbbbb)"));
    assert!(said(None, false, false).contains("lacks the base commit aaaaaaaaaaaa"));
    assert!(said(None, true, false).contains("lacks history it is built on"));
    assert!(said(Some(&[]), true, true).contains("lacks the history under its shallow boundary"));
}

fn shallow_lines(repo: &Path) -> Vec<String> {
    std::fs::read_to_string(repo.join(".git/shallow")).unwrap_or_default().lines().map(str::to_owned).collect()
}

fn is_shallow_repo(repo: &Path) -> bool {
    sh(repo, &["rev-parse", "--is-shallow-repository"]) == "true"
}

/// `git_fetch` with `unshallow`: a shallow checkout (even one at origin's
/// tip, lacking nothing the fetched commit needs) is given its whole
/// history and left with no `.git/shallow`, for origin's default branch, a
/// branch or a tag; a full checkout, or one unshallowed already, is
/// fetched as ever. A reader may unshallow, never check out; a non-boolean
/// is refused.
#[tokio::test]
async fn git_fetch_unshallows_a_shallow_checkout_even_at_its_tip_and_leaves_a_full_one_alone() {
    let tmp = Tmp::new();
    let (bare, dev, _a, b0, e1) = origin_world(&tmp);
    let b1 = commit(&dev, "b1.txt", "b1\n", "B1");
    let b2 = commit(&dev, "b2.txt", "b2\n", "B2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let work = tmp.0.join("work");
    let url = file_url(&bare);
    let clone = |name: &str, depth: &[&str]| {
        let at = work.join(name);
        let mut args = vec!["clone", "-q"];
        args.extend_from_slice(depth);
        args.extend([url.as_str(), at.to_str().unwrap()]);
        sh(&tmp.0, &args);
        at
    };
    let (tip, branch, tag, reader, full) = (clone("tip", &["--depth=2"]), clone("branch", &["--depth=1"]), clone("tag", &["--depth=1"]), clone("reader", &["--depth=1"]), clone("full", &[]));
    assert_eq!(shallow_lines(&tip), vec![b1.clone()]);
    let threads: Vec<ThreadId> = (90..95).map(thread_n).collect();
    let repos: HashMap<ThreadId, PathBuf> = threads.iter().cloned().zip([tip.clone(), branch.clone(), tag.clone(), reader.clone(), full.clone()]).collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let at = |n: usize, now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: threads[n].clone(), policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &origin };

    // At origin's tip: B2's parent held, only B0 below the boundary.
    let got = git_fetch_with(&at(0, 1), &json!({ "unshallow": true }), false, true).await.unwrap();
    assert_eq!((got["unshallowed"].as_bool(), got["bridged"].as_bool(), got["bridged_commits"].as_u64(), got["commit"].as_str()), (Some(true), Some(true), Some(1), Some(b2.as_str())), "{got}");
    assert!(!is_shallow_repo(&tip) && !tip.join(".git/shallow").exists());
    assert_eq!(sh(&tip, &["rev-list", "--count", "refs/remotes/origin/main"]), "3");
    assert!(got.get("warning").is_none(), "{got}");
    // Again: nothing left to unshallow, fetched as ever.
    let again = git_fetch_with(&at(0, 2), &json!({ "unshallow": true }), false, true).await.unwrap();
    assert_eq!((again.get("unshallowed"), again["bridged"].as_bool()), (None, Some(false)), "{again}");
    assert!(!is_shallow_repo(&tip));

    // A branch: what it lacks and everything under the boundary.
    let got = git_fetch_with(&at(1, 3), &json!({ "branch": "fix/ext", "unshallow": true }), false, true).await.unwrap();
    assert_eq!((got["unshallowed"].as_bool(), got["bridged"].as_bool(), got["bridged_commits"].as_u64(), got["commit"].as_str()), (Some(true), Some(true), Some(2), Some(e1.as_str())), "{got}");
    assert!(!is_shallow_repo(&branch) && !branch.join(".git/shallow").exists());
    assert_eq!((sh(&branch, &["rev-list", "--count", "HEAD"]), sh(&branch, &["rev-list", "--count", "refs/remotes/origin/fix/ext"])), ("3".to_owned(), "2".to_owned()));
    assert_eq!(sh(&branch, &["merge-base", &e1, &b2]), b0);
    // A tag.
    let got = git_fetch_with(&at(2, 4), &json!({ "tag": "v2", "unshallow": true }), false, true).await.unwrap();
    assert_eq!((got["unshallowed"].as_bool(), got["target_ref"].as_str()), (Some(true), Some("refs/tags/v2")), "{got}");
    assert!(!is_shallow_repo(&tag));
    assert_eq!(sh(&tag, &["rev-parse", "refs/tags/v2^{commit}"]), e1);

    // A reader: unshallowed, never checked out.
    assert_eq!(git_fetch_with(&at(3, 5), &json!({ "unshallow": true, "checkout": true }), true, true).await.unwrap_err(), READER_CHECKOUT);
    assert_eq!(shallow_lines(&reader), vec![b2.clone()], "nothing moved");
    let got = git_fetch_with(&at(3, 6), &json!({ "unshallow": true }), true, true).await.unwrap();
    assert_eq!(got["unshallowed"].as_bool(), Some(true), "{got}");
    assert!(!is_shallow_repo(&reader));
    assert_eq!(sh(&reader, &["rev-parse", "HEAD"]), b2);

    // A full checkout: fetched as ever, never made shallow.
    for args in [json!({ "unshallow": true }), json!({ "unshallow": null }), json!({ "unshallow": false })] {
        let got = git_fetch_with(&at(4, 7), &args, false, true).await.unwrap();
        assert_eq!((got.get("unshallowed"), got["commit"].as_str()), (None, Some(b2.as_str())), "{args}: {got}");
        assert!(!is_shallow_repo(&full) && !full.join(".git/shallow").exists());
    }
    // Only a boolean.
    for args in [json!({ "unshallow": "yes" }), json!({ "unshallow": 1 })] {
        assert_eq!(git_fetch_with(&at(4, 8), &args, false, true).await.unwrap_err(), "`unshallow` must be a boolean", "{args}");
    }
}

/// `git_fetch` with `unshallow` on a checkout with more boundary commits
/// than a machine names ([`GIT_HANDOFF_SHALLOW_ROOTS_MOST`]): the first
/// drops those it named, says to fetch again and never that it is
/// unshallowed; the second drops the rest.
#[tokio::test]
async fn git_fetch_unshallows_past_the_most_shallow_roots_in_two_fetches() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    let root = commit(&dev, "README.md", "hi\n", "B-root");
    let tree = sh(&dev, &["rev-parse", "HEAD^{tree}"]);
    // An octopus of two more parents than a machine names, each on the root,
    // and a commit on it (a bundle of the octopus itself would need more
    // commits than a handoff carries): a clone three deep holds every one of
    // its parents as a boundary commit.
    let wide = GIT_HANDOFF_SHALLOW_ROOTS_MOST + 2;
    let parents: Vec<String> = (0..wide).map(|i| sh(&dev, &["commit-tree", &tree, "-p", &root, "-m", &format!("P{i}")])).collect();
    let mut args = vec!["commit-tree".to_owned(), tree.clone()];
    for p in &parents {
        args.extend(["-p".to_owned(), p.clone()]);
    }
    args.extend(["-m".to_owned(), "M".to_owned()]);
    let merge = sh(&dev, &args.iter().map(String::as_str).collect::<Vec<_>>());
    sh(&dev, &["reset", "-q", "--hard", &merge]);
    let top = commit(&dev, "top.txt", "top\n", "T");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let repo = work.join("wide");
    sh(&work, &["clone", "-q", "--depth=3", &file_url(&bare), repo.to_str().unwrap()]);
    assert_eq!(shallow_lines(&repo).len(), wide);

    let thread = thread_n(96);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(thread.clone(), repo.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let at = |now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: thread.clone(), policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &origin };

    let got = git_fetch_with(&at(1), &json!({ "unshallow": true }), false, true).await.unwrap();
    assert_eq!((got.get("unshallowed"), got["bridged"].as_bool(), got["commit"].as_str()), (None, Some(true), Some(top.as_str())), "{got}");
    let warning = got["warning"].as_str().unwrap_or_default();
    assert!(warning.contains(&format!("dropped {GIT_HANDOFF_SHALLOW_ROOTS_MOST} shallow roots")) && warning.contains("run git_fetch with unshallow: true again"), "{got}");
    assert_eq!(shallow_lines(&repo).len(), wide - GIT_HANDOFF_SHALLOW_ROOTS_MOST, "the rest are left");
    assert!(is_shallow_repo(&repo));

    let again = git_fetch_with(&at(2), &json!({ "unshallow": true }), false, true).await.unwrap();
    assert_eq!(again["unshallowed"].as_bool(), Some(true), "{again}");
    assert!(again.get("warning").is_none(), "{again}");
    assert!(!is_shallow_repo(&repo) && !repo.join(".git/shallow").exists());
    assert_eq!(sh(&repo, &["rev-list", "--count", "HEAD"]), (wide + 3).to_string());
}

/// `git_fetch` with `unshallow` while origin is away (its CLI offline):
/// cut from the hub's cache when it holds every boundary commit of the
/// checkout and all it lacks, said stale; refused, the checkout untouched,
/// when the cache lacks one of its boundary commits.
#[tokio::test]
async fn git_fetch_unshallows_from_the_cache_while_origin_is_away_only_when_it_holds_every_root() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B-root");
    commit(&dev, "lib.txt", "one\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let url = file_url(&bare);
    let clone = |name: &str| {
        let at = work.join(name);
        sh(&work, &["clone", "-q", "--depth=1", &url, at.to_str().unwrap()]);
        at
    };
    let warm = clone("warm");
    let b1 = commit(&dev, "other.txt", "b1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let held = clone("held");
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    std::fs::create_dir_all(tmp.0.join("node")).unwrap();
    let get = |n: u8, repo: PathBuf, remotes: WarmOrigin, args: Value| {
        let (store, project, dir) = (store.clone(), project.clone(), tmp.0.join("node"));
        async move {
            let thread = thread_n(n);
            let node = EngineNode { repos: HashMap::from([(thread.clone(), repo)]), dir, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
            let flow = Flow { takes_bridge_multipack: true, store, project, thread, policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 10, node: &node, remotes: &remotes };
            git_fetch_with(&flow, &args, false, true).await
        }
    };
    // Origin there: the hub's cache holds main at B1.
    let fetched = get(70, warm, WarmOrigin::public(&url), json!({})).await.unwrap();
    assert_eq!(fetched["commit"].as_str(), Some(b1.as_str()), "{fetched}");
    // Origin moves on past the cache, a checkout cloned there, and it goes away.
    let b2 = commit(&dev, "other.txt", "b1\nb2\n", "B2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let stranger = clone("stranger");
    std::fs::rename(&bare, tmp.0.join("away.git")).unwrap();

    // Every boundary commit in the cache: unshallowed from it, said stale.
    let got = get(71, held.clone(), WarmOrigin::cli_offline(&url), json!({ "branch": "main", "unshallow": true })).await.unwrap();
    assert_eq!((got["unshallowed"].as_bool(), got["stale_cache"].as_bool(), got["commit"].as_str()), (Some(true), Some(true), Some(b1.as_str())), "{got}");
    assert!(got["warning"].as_str().unwrap().contains("cached origin/main"), "{got}");
    assert!(!is_shallow_repo(&held) && !held.join(".git/shallow").exists());
    assert_eq!(sh(&held, &["rev-list", "--count", "HEAD"]), "3");
    // A boundary commit the cache never held (B2): never dropped blind.
    let why = get(72, stranger.clone(), WarmOrigin::cli_offline(&url), json!({ "branch": "main", "unshallow": true })).await.unwrap_err();
    assert!(why.contains(OFFLINE), "{why}");
    assert_eq!(shallow_lines(&stranger), vec![b2.clone()], "untouched");
    assert!(is_shallow_repo(&stranger));
}

// ------------------------------------------- unshallow, a window at a time

/// The most an unshallowing bridge from an origin carries, where a test
/// sets it ([`unshallow_most`]).
static TEST_UNSHALLOW_MOST: OnceLock<Mutex<HashMap<String, (usize, u64)>>> = OnceLock::new();

pub(super) fn unshallow_most(url: &str) -> Option<(usize, u64)> {
    TEST_UNSHALLOW_MOST.get()?.lock().unwrap().get(url).copied()
}

/// From now on an unshallowing bridge from `url` carries at most `commits`
/// commits and `bytes` bytes.
fn unshallow_at_most(url: &str, commits: usize, bytes: u64) {
    TEST_UNSHALLOW_MOST.get_or_init(Default::default).lock().unwrap().insert(url.to_owned(), (commits, bytes));
}

fn rev_count(repo: &Path, rev: &str) -> usize {
    sh(repo, &["rev-list", "--count", rev]).parse().unwrap()
}

/// `git_fetch` with `unshallow` on a history past what one bridge carries
/// (here two commits): each fetch deepens it by a window, says how far and
/// to fetch again, and never that it is unshallowed; the last leaves no
/// `.git/shallow`, says it is, and warns of nothing.
#[tokio::test]
async fn git_fetch_unshallows_a_history_past_one_bridge_a_window_at_a_time() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    for n in 0..6 {
        commit(&dev, "lib.txt", &format!("{n}\n"), &format!("C{n}"));
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let url = file_url(&bare);
    unshallow_at_most(&url, 2, GIT_HANDOFF_BRIDGE_MOST);
    let repo = work.join("deep");
    sh(&work, &["clone", "-q", "--depth=1", &url, repo.to_str().unwrap()]);
    assert_eq!(rev_count(&repo, "HEAD"), 1);

    let thread = thread_n(97);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(thread.clone(), repo.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let at = |now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: thread.clone(), policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &origin };

    let mut depth = 1;
    let mut calls = 0;
    loop {
        calls += 1;
        assert!(calls <= 6, "never done");
        let got = git_fetch_with(&at(calls), &json!({ "unshallow": true }), false, true).await.unwrap();
        let deeper = rev_count(&repo, "HEAD");
        assert!(deeper > depth, "each fetch deepens it: {depth} then {deeper}: {got}");
        depth = deeper;
        sh(&repo, &["fsck", "--full", "--no-progress"]);
        if !is_shallow_repo(&repo) {
            assert_eq!((got["unshallowed"].as_bool(), got["bridged"].as_bool()), (Some(true), Some(true)), "{got}");
            assert!(got.get("warning").is_none(), "{got}");
            break;
        }
        assert_eq!((got.get("unshallowed"), got["bridged"].as_bool(), got["bridged_commits"].as_u64()), (None, Some(true), Some(2)), "{got}");
        let warning = got["warning"].as_str().unwrap_or_default();
        assert!(warning.contains("deepened the shallow history by 2 commits") && warning.contains("run git_fetch with unshallow: true again until .git/shallow is removed"), "{got}");
        assert!(!warning.contains("dropped"), "{got}");
    }
    assert_eq!(calls, 3, "C4 and C3, C2 and C1, then C0");
    assert!(!repo.join(".git/shallow").exists());
    assert_eq!(rev_count(&repo, "HEAD"), 6);
    assert_eq!(rev_count(&repo, "refs/remotes/origin/main"), 6);
}

/// `git_fetch` with `unshallow` whose window's new root (C3) the machine
/// leaves out, a branch of its own holding C2 whole: no boundary is left
/// after one fetch, so it says it is unshallowed and never to fetch again,
/// though the hub's plan was a window.
#[tokio::test]
async fn git_fetch_unshallow_says_what_the_machine_left_not_the_plan() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    let line: Vec<String> = (0..6).map(|n| commit(&dev, "lib.txt", &format!("{n}\n"), &format!("C{n}"))).collect();
    sh(&dev, &["push", "-q", "origin", "main", &format!("{}:refs/heads/old", line[2])]);
    let url = file_url(&bare);
    unshallow_at_most(&url, 2, GIT_HANDOFF_BRIDGE_MOST);
    let repo = work.join("held");
    sh(&work, &["clone", "-q", "--depth=1", &url, repo.to_str().unwrap()]);
    // `old` fetched whole beside the one-deep main: C2, C1 and C0.
    sh(&repo, &["fetch", "-q", "origin", "old:refs/heads/old"]);
    assert_eq!((shallow_lines(&repo), rev_count(&repo, "old")), (vec![line[5].clone()], 3));

    let thread = thread_n(98);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: HashMap::from([(thread.clone(), repo.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let flow = Flow { takes_bridge_multipack: true, store: store.clone(), project, thread, policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 1, node: &node, remotes: &origin };

    let got = git_fetch_with(&flow, &json!({ "unshallow": true }), false, true).await.unwrap();
    assert_eq!((got["unshallowed"].as_bool(), got["bridged"].as_bool(), got["bridged_commits"].as_u64()), (Some(true), Some(true), Some(2)), "a window of C4 and C3: {got}");
    assert!(got.get("warning").is_none(), "never told to fetch again: {got}");
    assert!(!is_shallow_repo(&repo) && !repo.join(".git/shallow").exists());
    assert_eq!(rev_count(&repo, "HEAD"), 6);
    sh(&repo, &["fsck", "--full", "--no-progress"]);
}

/// A node that says a shallow boundary is left after every apply, whatever
/// its repository holds: one keeping roots the hub's plan never named.
struct KeepsBoundary<'n>(&'n EngineNode);

impl NodeLink for KeepsBoundary<'_> {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        let answer = self.0.answer(order).map(|frame| match frame {
            NodeFrame::GitBundleApplied(a) if a.error.is_none() => NodeFrame::GitBundleApplied(pill_proto::wire::GitBundleApplied { shallow: Some(true), ..a }),
            other => other,
        });
        Box::pin(async move { answer })
    }
}

/// `git_fetch` with `unshallow` whose plan was whole (every root dropped,
/// none put in) but whose machine says a boundary is left: never said to
/// be unshallowed, and said that `.git/shallow` remains, not left silent.
#[tokio::test]
async fn git_fetch_unshallow_says_a_boundary_the_plan_never_left_remains() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    for n in 0..3 {
        commit(&dev, "lib.txt", &format!("{n}\n"), &format!("C{n}"));
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let repo = work.join("kept");
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), repo.to_str().unwrap()]);

    let thread = thread_n(99);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos: HashMap::from([(thread.clone(), repo.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let node = KeepsBoundary(&engine);
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let flow = Flow { takes_bridge_multipack: true, store: store.clone(), project, thread, policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 1, node: &node, remotes: &origin };

    let got = git_fetch_with(&flow, &json!({ "unshallow": true }), false, true).await.unwrap();
    assert_eq!((got.get("unshallowed"), got["bridged"].as_bool()), (None, Some(true)), "{got}");
    let warning = got["warning"].as_str().unwrap_or_default();
    assert!(warning.contains("a shallow boundary is left that this fetch could not deepen: .git/shallow remains"), "{got}");
    assert!(!warning.contains("run git_fetch with unshallow: true again"), "the plan was whole: {got}");
}

/// A bare `origin` whose `main` ends in a merge (B-root, A1, S1 off A1, A2
/// on main, then M of A2 and S1), so a bundle of its tip needs two
/// commits; and a branch `other` off A1 (O1) never merged. Returns origin,
/// M and O1.
fn merge_tip_origin(tmp: &Tmp) -> (PathBuf, String, String) {
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B-root");
    commit(&dev, "lib.txt", "one\n", "A1");
    sh(&dev, &["checkout", "-q", "-b", "other"]);
    let o1 = commit(&dev, "other.txt", "o1\n", "O1");
    sh(&dev, &["checkout", "-q", "-b", "side", "main"]);
    commit(&dev, "side.txt", "s1\n", "S1");
    sh(&dev, &["checkout", "-q", "main"]);
    commit(&dev, "lib.txt", "one\ntwo\n", "A2");
    sh(&dev, &["merge", "-q", "--no-ff", "-m", "M", "side"]);
    let m = sh(&dev, &["rev-parse", "HEAD"]);
    sh(&dev, &["push", "-q", "origin", "main", "other"]);
    assert_eq!(sh(&dev, &["rev-list", "--parents", "-n", "1", &m]).split_whitespace().count(), 3, "M has two parents");
    (bare, m, o1)
}

/// A node from before `prerequisites_checked` ([`LegacyNode`]) asking to
/// unshallow a checkout cut at a merge (the bundle needs both its parents,
/// so what it lacks is never taken as said): the hub's warm cache judges it
/// ([`Git::infer_missing_prerequisites`]) and cuts the bridge from itself,
/// origin never synced (here it fails, its CLI away), and the checkout ends
/// whole.
#[tokio::test]
async fn a_legacy_node_is_unshallowed_from_a_warm_cache_without_a_sync() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (bare, m, _o1) = merge_tip_origin(&tmp);
    let url = file_url(&bare);
    let repo = work.join("cut");
    sh(&work, &["clone", "-q", "--depth=1", &url, repo.to_str().unwrap()]);
    assert_eq!(shallow_lines(&repo), vec![m.clone()]);
    let warmer = work.join("warmer");
    sh(&work, &["clone", "-q", &url, warmer.to_str().unwrap()]);
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let (warm_thread, thread) = (thread_n(98), thread_n(99));
    let node = EngineNode { repos: HashMap::from([(warm_thread.clone(), warmer), (thread.clone(), repo.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    // Origin there: the hub's cache holds main at M.
    let public = WarmOrigin::public(&url);
    let warmed = git_fetch_with(&Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: warm_thread, policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 1, node: &node, remotes: &public }, &json!({ "branch": "main" }), false, true).await.unwrap();
    assert_eq!(warmed["commit"].as_str(), Some(m.as_str()), "{warmed}");
    // Then origin fails for a while, its CLI away.
    let failing = tmp.0.join("failing");
    origin_failing(&url, &failing, "fatal: unable to access 'https://forge.invalid/a.git/': The requested URL returned error: 502");

    let legacy = LegacyNode(&node);
    let away = WarmOrigin::cli_offline(&url);
    // What a fetch of main alone asks of origin while it fails.
    let alone = git_fetch_with(&Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: thread_n(98), policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 2, node: &node, remotes: &away }, &json!({ "branch": "main" }), false, true).await.unwrap();
    assert_eq!(alone["stale_cache"].as_bool(), Some(true), "{alone}");
    let asked = tries(&failing);
    assert!(asked > 0);
    let got = git_fetch_with(&Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread, policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 3, node: &legacy, remotes: &away }, &json!({ "branch": "main", "unshallow": true }), false, true).await.unwrap();
    assert_eq!((got["unshallowed"].as_bool(), got["bridged"].as_bool(), got["stale_cache"].as_bool(), got["commit"].as_str()), (Some(true), Some(true), Some(true), Some(m.as_str())), "{got}");
    assert_eq!(tries(&failing), asked * 2, "origin asked for the branch alone, never synced: {got}");
    assert!(!is_shallow_repo(&repo) && !repo.join(".git/shallow").exists());
    assert_eq!(rev_count(&repo, "HEAD"), 5);
    sh(&repo, &["fsck", "--full", "--no-progress"]);
}

/// A [`LegacyNode`] whose boundary commit the hub's cache never held (a
/// branch origin's tip never merged, its cache holding main alone): the
/// cache is synced, what it lacks judged after, and it is unshallowed,
/// its own branch and origin's main both whole.
#[tokio::test]
async fn a_legacy_node_is_unshallowed_after_a_cold_cache_is_synced() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (bare, m, o1) = merge_tip_origin(&tmp);
    let url = file_url(&bare);
    let repo = work.join("other");
    sh(&work, &["clone", "-q", "--depth=1", "--branch", "other", &url, repo.to_str().unwrap()]);
    assert_eq!(shallow_lines(&repo), vec![o1.clone()]);
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let thread = thread_n(96);
    let node = EngineNode { repos: HashMap::from([(thread.clone(), repo.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let legacy = LegacyNode(&node);
    let origin = LocalOrigin(bare.clone());
    let cache = store.cache_path(project.as_str(), &url);
    assert!(!cache.join("HEAD").exists(), "cold");

    let got = git_fetch_with(&Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread, policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 1, node: &legacy, remotes: &origin }, &json!({ "branch": "main", "unshallow": true }), false, true).await.unwrap();
    assert_eq!((got["unshallowed"].as_bool(), got["bridged"].as_bool(), got["commit"].as_str()), (Some(true), Some(true), Some(m.as_str())), "{got}");
    assert!(got.get("warning").is_none(), "{got}");
    // Synced: the cache holds `other` too, which fetching main never brings.
    sh(&cache, &["cat-file", "-e", &format!("{o1}^{{commit}}")]);
    assert!(!is_shallow_repo(&repo) && !repo.join(".git/shallow").exists());
    assert_eq!((rev_count(&repo, "HEAD"), rev_count(&repo, "refs/remotes/origin/main")), (3, 5));
    sh(&repo, &["fsck", "--full", "--no-progress"]);
}

/// [`unshallow_bridge`] for a node from before (`missing` none) whose lack
/// the warm cache cannot judge (here the bundle needs more commits than a
/// handoff bridges): the warm judgement's refusal is never what is said; the
/// cache is synced, and that sync's own failure (origin gone) is.
#[test]
fn a_legacy_unshallow_the_warm_cache_cannot_judge_falls_through_to_a_sync() {
    let tmp = Tmp::new();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B-root");
    let tree = sh(&dev, &["rev-parse", "HEAD^{tree}"]);
    let mut chain = vec![sh(&dev, &["rev-parse", "HEAD"])];
    for n in 0..=GIT_HANDOFF_PREREQUISITES_MOST {
        let next = sh(&dev, &["commit-tree", &tree, "-p", chain.last().unwrap(), "-m", &format!("C{n}")]);
        chain.push(next);
    }
    let tip = chain.last().unwrap().clone();
    sh(&dev, &["reset", "-q", "--hard", &tip]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    let git = hub_git();
    let cache = tmp.0.join("cache.git");
    git.sync_cache(&cache, &Remote { url: file_url(&bare), auth: None, allow_local: true }).unwrap();

    let needs: Vec<String> = chain[..=GIT_HANDOFF_PREREQUISITES_MOST].to_vec();
    assert!(needs.len() > GIT_HANDOFF_PREREQUISITES_MOST);
    let receiver = BaseCheck { has_base: false, head_commit: Some(tip.clone()), is_shallow: true, shallow_roots: vec![tip.clone()], known_commits: Vec::new(), missing_prerequisites: Vec::new(), origin_url: None, root_dir: String::new() };
    assert!(git.cache_holds_unshallow_inputs(&cache, &needs, &receiver), "warm");
    let judged = git.infer_missing_prerequisites(&cache, &needs, &needs[0], false, &receiver).unwrap_err();
    assert!(judged.contains("past the"), "{judged}");

    let gone = Remote { url: file_url(&tmp.0.join("gone.git")), auth: None, allow_local: true };
    let out = tmp.0.join("bridge.pack");
    let why = unshallow_bridge(&git, &cache, &gone, &receiver, None, &needs, &needs[0], unshallow_limits(&gone.url, false), &out, &tmp.0.join("packs"), true, None).unwrap_err();
    assert!(why.starts_with("the hub could not fetch") && why.contains("gone.git"), "the sync's failure: {why}");
    assert!(!why.contains("past the"), "never the warm judgement's: {why}");
    assert!(!out.exists());
}

/// A window-at-a-time unshallow served from the hub's cache while origin
/// is away: the stale cache said first, then how far it deepened and to
/// fetch again, joined by "; ".
#[tokio::test]
async fn a_window_at_a_time_from_a_stale_cache_says_both() {
    let tmp = Tmp::new();
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let bare = tmp.0.join("origin.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    for n in 0..6 {
        commit(&dev, "lib.txt", &format!("{n}\n"), &format!("C{n}"));
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let url = file_url(&bare);
    unshallow_at_most(&url, 2, GIT_HANDOFF_BRIDGE_MOST);
    let warmer = work.join("warmer");
    sh(&work, &["clone", "-q", &url, warmer.to_str().unwrap()]);
    let repo = work.join("cut");
    sh(&work, &["clone", "-q", "--depth=1", &url, repo.to_str().unwrap()]);
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let (warm_thread, thread) = (thread_n(98), thread_n(99));
    let node = EngineNode { repos: HashMap::from([(warm_thread.clone(), warmer), (thread.clone(), repo.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let public = WarmOrigin::public(&url);
    git_fetch_with(&Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: warm_thread, policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 1, node: &node, remotes: &public }, &json!({ "branch": "main" }), false, true).await.unwrap();
    origin_failing(&url, &tmp.0.join("failing"), "fatal: unable to access 'https://forge.invalid/a.git/': The requested URL returned error: 502");

    let away = WarmOrigin::cli_offline(&url);
    let got = git_fetch_with(&Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread, policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 2, node: &node, remotes: &away }, &json!({ "branch": "main", "unshallow": true }), false, true).await.unwrap();
    assert_eq!((got.get("unshallowed"), got["stale_cache"].as_bool(), got["bridged_commits"].as_u64()), (None, Some(true), Some(2)), "{got}");
    let warning = got["warning"].as_str().unwrap_or_default();
    let (stale, partial) = warning.split_once("; deepened the shallow history by 2 commits").unwrap_or_else(|| panic!("both, joined by \"; \": {got}"));
    assert!(stale.contains("cached origin/main"), "{got}");
    assert!(partial.ends_with("run git_fetch with unshallow: true again until .git/shallow is removed"), "{got}");
    assert!(is_shallow_repo(&repo));
    sh(&repo, &["fsck", "--full", "--no-progress"]);
}

// ----------------------- a base too far beside the checkout to be joined

/// The most commits a bridge from an origin carries, where a test sets it
/// ([`bridge_commits_most`]).
static TEST_BRIDGE_COMMITS_MOST: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();

pub(super) fn bridge_commits_most(url: &str) -> Option<usize> {
    TEST_BRIDGE_COMMITS_MOST.get()?.lock().unwrap().get(url).copied()
}

/// From now on a bridge from `url` carries at most `commits` commits.
fn bridge_at_most(url: &str, commits: usize) {
    TEST_BRIDGE_COMMITS_MOST.get_or_init(Default::default).lock().unwrap().insert(url.to_owned(), commits);
}

/// The most one pack of a bridge from an origin takes, where a test sets it
/// ([`super::bridge_pack_most`]).
static TEST_BRIDGE_PACK_MOST: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();

pub(super) fn bridge_pack_most(url: &str) -> Option<u64> {
    TEST_BRIDGE_PACK_MOST.get()?.lock().unwrap().get(url).copied()
}

/// From now on a bridge from `url` is split past `bytes` a pack.
fn bridge_split_at(url: &str, bytes: u64) {
    TEST_BRIDGE_PACK_MOST.get_or_init(Default::default).lock().unwrap().insert(url.to_owned(), bytes);
}

/// The most all the packs of a bridge from an origin take together, where a
/// test sets it ([`super::bridge_total_most`]).
static TEST_BRIDGE_TOTAL_MOST: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();

pub(super) fn bridge_total_most(url: &str) -> Option<u64> {
    TEST_BRIDGE_TOTAL_MOST.get()?.lock().unwrap().get(url).copied()
}

/// From now on the packs of a bridge from `url` take at most `bytes`
/// together.
fn bridge_total_at(url: &str, bytes: u64) {
    TEST_BRIDGE_TOTAL_MOST.get_or_init(Default::default).lock().unwrap().insert(url.to_owned(), bytes);
}

/// origin's `main` (B0 to B3) and `dev` (D1 to D3 off B0), and a handoff
/// `feat/far` (F) published on `main`: its base B3 is seven commits from
/// `dev`'s tip through B0.
struct FarWorld {
    tmp: Tmp,
    bare: PathBuf,
    dev: PathBuf,
    url: String,
    b0: String,
    b3: String,
    d3: String,
    f: String,
    store: Arc<Store>,
    project: ProjectId,
}

impl FarWorld {
    async fn new() -> FarWorld {
        let tmp = Tmp::new();
        let bare = tmp.0.join("origin.git");
        init_bare(&bare);
        let url = file_url(&bare);
        let dev = tmp.0.join("dev");
        sh(&tmp.0, &["clone", "-q", &url, dev.to_str().unwrap()]);
        sh(&dev, &["checkout", "-q", "-b", "main"]);
        commit(&dev, "README.md", "hi\n", "B-root");
        let b0 = commit(&dev, "lib.txt", "one\n", "B0");
        sh(&dev, &["checkout", "-q", "-b", "dev"]);
        let d3 = ["D1", "D2", "D3"].map(|n| commit(&dev, "dev.txt", &format!("{n}\n"), n))[2].clone();
        sh(&dev, &["checkout", "-q", "main"]);
        let b3 = ["B1", "B2", "B3"].map(|n| commit(&dev, "main.txt", &format!("{n}\n"), n))[2].clone();
        sh(&dev, &["push", "-q", "origin", "main", "dev"]);
        let publisher = tmp.0.join("publisher");
        sh(&tmp.0, &["clone", "-q", "--depth=1", &url, publisher.to_str().unwrap()]);
        sh(&publisher, &["checkout", "-q", "-b", "feat/far"]);
        let f = commit(&publisher, "far.txt", "f\n", "F");
        std::fs::create_dir_all(tmp.0.join("node")).unwrap();
        let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
        let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
        let w = FarWorld { tmp, bare, dev, url, b0, b3, d3, f, store, project };
        let thread = thread_n(70);
        let (node, origin) = (w.node(&thread, &publisher), LocalOrigin(w.bare.clone()));
        let published = publish_with(&flow_of(&w.store, &w.project, &origin, &node, &thread, false, 1), &json!({}), "gho_far".into()).await.unwrap();
        assert_eq!((published["base_commit"].as_str(), published["commit"].as_str()), (Some(w.b3.as_str()), Some(w.f.as_str())));
        w
    }

    fn node(&self, thread: &ThreadId, repo: &Path) -> EngineNode {
        EngineNode { repos: HashMap::from([(thread.clone(), repo.to_path_buf())]), dir: self.tmp.0.join("node"), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) }
    }

    /// A sandbox's checkout, one deep on `dev`.
    fn on_dev(&self, name: &str) -> PathBuf {
        self.on(name, "dev")
    }

    /// The same on `branch`.
    fn on(&self, name: &str, branch: &str) -> PathBuf {
        let at = self.tmp.0.join(name);
        sh(&self.tmp.0, &["clone", "-q", "--depth=1", "--branch", branch, &self.url, at.to_str().unwrap()]);
        at
    }

    /// `git_fetch` into `repo` when `git`, else `branch_fetch`.
    async fn fetch(&self, repo: &Path, remotes: &dyn Remotes, git: bool, args: Value) -> Result<Value, String> {
        let thread = thread_n(71);
        let node = self.node(&thread, repo);
        let flow = Flow { takes_bridge_multipack: true, store: self.store.clone(), project: self.project.clone(), thread, policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now: 10, node: &node, remotes };
        if git {
            git_fetch_with(&flow, &args, false, true).await
        } else {
            fetch_with(&flow, &args).await
        }
    }
}

fn joined(repo: &Path, a: &str, b: &str) -> bool {
    std::process::Command::new("git").args(["merge-base", a, b]).current_dir(repo).output().unwrap().status.success()
}

/// `branch_fetch` of a handoff whose base is past what a bridge carries
/// from the checkout's own branch: it lands, its base a shallow root, and
/// the warning says the two are not joined (never that origin was away) and
/// what joins them. Within the most it is joined, and warns of nothing.
#[tokio::test]
async fn branch_fetch_of_a_base_too_far_beside_the_checkout_lands_and_says_it_is_not_joined() {
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    let args = json!({ "branch": "feat/far" });

    bridge_at_most(&w.url, 6);
    let far = w.on_dev("far");
    let got = w.fetch(&far, &origin, false, args.clone()).await.unwrap();
    assert_eq!((got["bridged"].as_bool(), got["bridged_commits"].as_u64()), (Some(true), Some(1)), "{got}");
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    let (from, to) = (&w.b3[..12], &w.f[..12]);
    assert!(warning.contains(&format!("base {from} is on a branch beside this checkout's history")) && warning.contains("more than 6 commits"), "{warning}");
    assert!(warning.contains(&format!("`git diff {from}..{to}` works")) && warning.contains("git_fetch with unshallow: true") && warning.contains(&format!("`git rebase --onto HEAD {from} refs/pill/handoffs/feat/far`")), "{warning}");
    assert!(!warning.contains("origin could not be reached"), "{warning}");
    assert_eq!(sh(&far, &["rev-parse", "refs/pill/handoffs/feat/far"]), w.f);
    assert_eq!(sh(&far, &["diff", "--name-only", &format!("{from}..{to}")]), "far.txt");
    let mut roots = vec![w.b3.clone(), w.d3.clone()];
    roots.sort();
    assert_eq!(shallow_lines(&far), roots);
    assert!(!joined(&far, "HEAD", &w.f));
    // Fetched again: nothing is lacking, and nothing said.
    let again = w.fetch(&far, &origin, false, args.clone()).await.unwrap();
    assert_eq!((again["bridged"].as_bool(), again.get("warning")), (Some(false), None), "{again}");
    // What it advises joins them.
    let whole = w.fetch(&far, &origin, true, json!({ "branch": "main", "unshallow": true })).await.unwrap();
    assert_eq!((whole["unshallowed"].as_bool(), whole.get("warning")), (Some(true), None), "{whole}");
    assert_eq!(sh(&far, &["merge-base", "HEAD", &w.f]), w.b0);

    // Seven, exactly within seven: joined, and nothing said.
    bridge_at_most(&w.url, 7);
    let near = w.on_dev("near");
    let got = w.fetch(&near, &origin, false, args).await.unwrap();
    assert_eq!((got["bridged_commits"].as_u64(), got.get("warning")), (Some(7), None), "{got}");
    assert_eq!(sh(&near, &["merge-base", "HEAD", &w.f]), w.b0);
}

/// `git_fetch` of a branch as far beside the checkout's own: it lands on
/// its tracking ref with the same said of it; within the most, nothing.
#[tokio::test]
async fn git_fetch_of_a_branch_too_far_beside_the_checkout_lands_and_says_it_is_not_joined() {
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    let args = json!({ "branch": "main", "unshallow": false });

    // B3 is bundled alone, on B2: six commits from D3 through B0.
    bridge_at_most(&w.url, 5);
    let far = w.on_dev("far");
    let got = w.fetch(&far, &origin, true, args.clone()).await.unwrap();
    assert_eq!((got["commit"].as_str(), got["target_ref"].as_str(), got["bridged_commits"].as_u64()), (Some(w.b3.as_str()), Some("refs/remotes/origin/main"), Some(1)), "{got}");
    assert_eq!((got.get("stale_cache"), got.get("unshallowed")), (None, None), "{got}");
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    let b2 = sh(&w.dev, &["rev-parse", "main~1"]);
    assert!(warning.contains(&format!("`refs/heads/main` ({})'s first parent {} is on a branch beside this checkout's history", &w.b3[..12], &b2[..12])) && warning.contains("more than 5 commits") && warning.contains("git_fetch with unshallow: true"), "{warning}");
    assert!(!warning.contains("origin could not be reached"), "{warning}");
    assert_eq!(sh(&far, &["rev-parse", "refs/remotes/origin/main"]), w.b3);
    sh(&far, &["fsck", "--full", "--no-progress"]);
    assert!(!joined(&far, "HEAD", &w.b3));

    bridge_at_most(&w.url, 6);
    let near = w.on_dev("near");
    let got = w.fetch(&near, &origin, true, args).await.unwrap();
    assert_eq!((got["bridged_commits"].as_u64(), got.get("warning")), (Some(6), None), "{got}");
    assert_eq!(sh(&near, &["merge-base", "HEAD", &w.b3]), w.b0);
}

impl FarWorld {
    /// `names`, a commit each, pushed to origin's `branch`, begun at `from`
    /// when origin has none: their ids.
    fn push(&self, branch: &str, from: &str, names: &[&str]) -> Vec<String> {
        if !joined(&self.dev, branch, branch) {
            sh(&self.dev, &["branch", "-q", branch, from]);
        }
        sh(&self.dev, &["checkout", "-q", branch]);
        let made = names.iter().map(|n| commit(&self.dev, &format!("{branch}.txt"), &format!("{n}\n"), n)).collect();
        sh(&self.dev, &["push", "-q", "origin", branch]);
        made
    }
}

/// A sandbox's checkout unshallowed by `git_fetch` is a full one, and takes
/// as many commits as unshallowing does, not the fewer a shallow one is
/// bridged: a branch, a commit (asked to unshallow again, which it has no
/// need of) and a handoff, each further off than those fewer.
#[tokio::test]
async fn a_checkout_once_unshallowed_fetches_past_what_a_shallow_one_is_bridged() {
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    bridge_at_most(&w.url, 5);
    unshallow_at_most(&w.url, 20, GIT_HANDOFF_BRIDGE_MOST);
    let tip = w.push("main-dev", "main", &["M1", "M2", "M3", "M4", "M5"]).pop().unwrap();
    let side = w.push("side", &w.b0, &["S1", "S2", "S3", "S4", "S5", "S6", "S7"]).pop().unwrap();
    let repo = w.on_dev("sandbox");
    let full = |what: &str| {
        assert!(!is_shallow_repo(&repo) && !repo.join(".git/shallow").exists(), "{what}");
        sh(&repo, &["fsck", "--full", "--no-progress"]);
    };

    let got = w.fetch(&repo, &origin, true, json!({ "branch": "dev", "unshallow": true })).await.unwrap();
    assert_eq!(got["unshallowed"].as_bool(), Some(true), "{got}");
    full("unshallowed");
    // Seven commits under its tip (B1 to B3, M1 to M4).
    let got = w.fetch(&repo, &origin, true, json!({ "branch": "main-dev" })).await.unwrap();
    assert_eq!((got["target_ref"].as_str(), got["bridged_commits"].as_u64(), got.get("warning")), (Some("refs/remotes/origin/main-dev"), Some(7), None), "{got}");
    assert_eq!((sh(&repo, &["rev-parse", "origin/main-dev"]), sh(&repo, &["merge-base", "HEAD", "origin/main-dev"])), (tip.clone(), w.b0.clone()));
    full("a branch");
    let got = w.fetch(&repo, &origin, true, json!({ "commit": side, "unshallow": true })).await.unwrap();
    assert_eq!((got.get("unshallowed"), got["bridged_commits"].as_u64(), got.get("warning")), (None, Some(6), None), "{got}");
    assert_eq!(sh(&repo, &["merge-base", "HEAD", &side]), w.b0);
    full("a commit");

    // A handoff built six commits further on.
    let base = w.push("main-dev", "main", &["N1", "N2", "N3", "N4", "N5", "N6"]).pop().unwrap();
    let publisher = w.tmp.0.join("late");
    sh(&w.tmp.0, &["clone", "-q", "--depth=1", "--branch", "main-dev", &w.url, publisher.to_str().unwrap()]);
    sh(&publisher, &["checkout", "-q", "-b", "feat/late"]);
    let late = commit(&publisher, "late.txt", "l\n", "L");
    let thread = thread_n(73);
    let node = w.node(&thread, &publisher);
    let published = publish_with(&flow_of(&w.store, &w.project, &origin, &node, &thread, false, 2), &json!({}), "gho_late".into()).await.unwrap();
    assert_eq!(published["base_commit"].as_str(), Some(base.as_str()), "{published}");
    let got = w.fetch(&repo, &origin, false, json!({ "branch": "feat/late" })).await.unwrap();
    assert_eq!((got["commit"].as_str(), got["bridged_commits"].as_u64(), got.get("warning")), (Some(late.as_str()), Some(6), None), "{got}");
    assert_eq!(sh(&repo, &["merge-base", "origin/main-dev", &late]), tip);
    full("a handoff");
}

/// A full checkout too far behind a commit is told so in `git_fetch`'s own
/// words, and gets there in steps: a commit landed on its default ref is
/// where the next bridge starts.
#[tokio::test]
async fn git_fetch_reaches_a_commit_too_far_ahead_in_steps() {
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    unshallow_at_most(&w.url, 4, GIT_HANDOFF_BRIDGE_MOST);
    let repo = w.tmp.0.join("full");
    sh(&w.tmp.0, &["clone", "-q", &w.url, repo.to_str().unwrap()]);
    let made = w.push("ahead", "main", &["C1", "C2", "C3", "C4", "C5", "C6"]);
    let (c3, c6) = (&made[2], &made[5]);

    let why = w.fetch(&repo, &origin, true, json!({ "commit": c6 })).await.unwrap_err();
    assert!(why.contains("more than 4 commits from the fetched commit's base") && why.contains("git fetch origin") && why.contains("origin credentials"), "{why}");
    assert!(!why.contains("handoff") && !why.contains("branch_fetch"), "{why}");
    assert!(sh(&repo, &["for-each-ref", "refs/pill/"]).is_empty(), "nothing landed");

    // Each comes with the commits under it (C1 and C2, then C4 and C5).
    for sha in [c3, c6] {
        let got = w.fetch(&repo, &origin, true, json!({ "commit": sha })).await.unwrap();
        let lands = format!("refs/pill/handoffs/commits/{}", &sha[..12]);
        assert_eq!((got["target_ref"].as_str(), got["bridged_commits"].as_u64(), got.get("warning")), (Some(lands.as_str()), Some(2), None), "{got}");
        assert_eq!(sh(&repo, &["rev-parse", &lands]), *sha);
    }
    assert_eq!(sh(&repo, &["merge-base", "HEAD", c6]), w.b3);
    assert!(!is_shallow_repo(&repo));
    sh(&repo, &["fsck", "--full", "--no-progress"]);
}

/// The same of a commit named by its id, said by it once: it is on no ref
/// of origin's the call named.
#[tokio::test]
async fn git_fetch_of_a_commit_too_far_beside_the_checkout_says_it_by_its_id() {
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    bridge_at_most(&w.url, 5);
    let far = w.on_dev("far");
    let got = w.fetch(&far, &origin, true, json!({ "commit": w.b3 })).await.unwrap();
    let b2 = sh(&w.dev, &["rev-parse", "main~1"]);
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    assert!(warning.starts_with(&format!("commit `{}`'s first parent {} is on a branch beside this checkout's history", &w.b3[..12], &b2[..12])), "{warning}");
    assert_eq!(warning.matches(&w.b3[..12]).count(), 1, "{warning}");
}

/// A feature forked before main's tip that merged it in: its base and the
/// base's own parent both come alone, and it is still said unjoined.
#[tokio::test]
async fn branch_fetch_says_a_base_is_not_joined_when_its_parent_came_alone_too() {
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    let publisher = w.tmp.0.join("merger");
    sh(&w.tmp.0, &["clone", "-q", &w.url, publisher.to_str().unwrap()]);
    sh(&publisher, &["checkout", "-q", "-b", "feat/merged", "origin/main~1"]);
    commit(&publisher, "side.txt", "s\n", "S");
    sh(&publisher, &["merge", "-q", "--no-ff", "-m", "M", "origin/main"]);
    let tip = sh(&publisher, &["rev-parse", "HEAD"]);
    let thread = thread_n(72);
    let node = w.node(&thread, &publisher);
    let published = publish_with(&flow_of(&w.store, &w.project, &origin, &node, &thread, false, 2), &json!({}), "gho_merged".into()).await.unwrap();
    assert_eq!((published["base_commit"].as_str(), published["commit"].as_str()), (Some(w.b3.as_str()), Some(tip.as_str())));

    bridge_at_most(&w.url, 6);
    let far = w.on_dev("far");
    let got = w.fetch(&far, &origin, false, json!({ "branch": "feat/merged" })).await.unwrap();
    assert_eq!(got["bridged_commits"].as_u64(), Some(2), "{got}");
    assert!(!joined(&far, "HEAD", &w.b3) && !joined(&far, "HEAD", &tip));
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    assert!(warning.contains(&format!("base {} is on a branch beside this checkout's history", &w.b3[..12])) && warning.contains("the two histories not joined"), "{warning}");
    assert!(!warning.contains("reachable"), "{warning}");
}

/// `git_fetch` of a merge whose other parent is the checkout's own tip: the
/// tip shares its history, and the warning is of its first parent alone.
#[tokio::test]
async fn git_fetch_of_a_merge_says_its_first_parent_is_not_joined_never_the_merge() {
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    sh(&w.dev, &["checkout", "-q", "-b", "rel", "main"]);
    sh(&w.dev, &["merge", "-q", "--no-ff", "-m", "R", "dev"]);
    let tip = sh(&w.dev, &["rev-parse", "HEAD"]);
    sh(&w.dev, &["push", "-q", "origin", "rel"]);
    bridge_at_most(&w.url, 6);
    let far = w.on_dev("far");
    let got = w.fetch(&far, &origin, true, json!({ "branch": "rel" })).await.unwrap();
    assert_eq!((got["commit"].as_str(), got["bridged_commits"].as_u64()), (Some(tip.as_str()), Some(1)), "{got}");
    assert_eq!(sh(&far, &["merge-base", "HEAD", &tip]), w.d3, "the merge itself is joined");
    assert!(!joined(&far, "HEAD", &w.b3));
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    assert!(warning.contains(&format!("`refs/heads/rel` ({})'s first parent {} is on a branch beside", &tip[..12], &w.b3[..12])), "{warning}");
}

/// The same from the hub's cache while origin is away: both said, joined by
/// "; ", and that the histories are not joined said once, even where the
/// checkout also has a boundary commit the cache never held.
#[tokio::test]
async fn a_base_too_far_beside_from_a_stale_cache_says_both_and_not_joined_once() {
    let w = FarWorld::new().await;
    bridge_at_most(&w.url, 5);
    hub_git().sync_cache(&w.store.cache_path(w.project.as_str(), &w.url), &Remote { url: w.url.clone(), auth: None, allow_local: true }).unwrap();
    let (cached, unknown) = (w.on_dev("cached"), w.on_dev("unknown"));
    // A root the cache never held, beside `dev`'s.
    sh(&w.dev, &["checkout", "-q", "-b", "later", "dev"]);
    commit(&w.dev, "later.txt", "l\n", "L");
    sh(&w.dev, &["push", "-q", "origin", "later"]);
    sh(&unknown, &["fetch", "-q", "--depth=1", "origin", "later:refs/remotes/origin/later"]);
    assert_eq!(shallow_lines(&unknown).len(), 2);
    std::fs::rename(&w.bare, w.tmp.0.join("away.git")).unwrap();
    let away = WarmOrigin::cli_offline(&w.url);

    let got = w.fetch(&cached, &away, true, json!({ "branch": "main" })).await.unwrap();
    assert_eq!(got["stale_cache"].as_bool(), Some(true), "{got}");
    let warning = got["warning"].as_str().unwrap_or_default();
    let (stale, beside) = warning.split_once("; `refs/heads/main` (").unwrap_or_else(|| panic!("both, joined by \"; \": {got}"));
    assert!(stale.starts_with("origin could not be reached (") && stale.contains("cached origin/main"), "{warning}");
    assert!(beside.contains("more than 5 commits") && beside.ends_with("once origin is reachable, run git_fetch with unshallow: true"), "{warning}");

    let got = w.fetch(&unknown, &away, false, json!({ "branch": "feat/far" })).await.unwrap();
    let warning = got["warning"].as_str().unwrap_or_default();
    let (stale, beside) = warning.split_once("; the handoff's base ").unwrap_or_else(|| panic!("both, joined by \"; \": {got}"));
    assert!(stale.starts_with("origin could not be reached (") && stale.ends_with("which may be behind it"), "{warning}");
    assert!(beside.contains("the two histories not joined") && beside.contains("once origin is reachable, run git_fetch with unshallow: true first"), "{warning}");
    assert_eq!((warning.matches("not joined").count(), warning.matches("git rebase --onto").count()), (1, 1), "{warning}");
    assert_eq!(sh(&unknown, &["rev-parse", "refs/pill/handoffs/feat/far"]), w.f);
}

/// A sandbox on `dev` that also holds a side root on `main`'s line: what it
/// fetches is joined to that root and not to its HEAD, and both tools say so
/// and what joins them, with no claim that nothing is joined. Where HEAD's
/// way is taken, nothing is said.
#[tokio::test]
async fn a_base_joined_only_to_a_side_root_is_said_not_joined_to_head() {
    const SIDE: &str = "and the bridge joined it only to a side shallow root, not to HEAD";
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    let b2 = sh(&w.dev, &["rev-parse", "main~1"]);
    let side = w.push("side", &b2, &["S1"]).pop().unwrap();
    let on_both = |name: &str| {
        let repo = w.on_dev(name);
        sh(&repo, &["fetch", "-q", "--depth=1", "origin", "side:refs/remotes/origin/side"]);
        let mut roots = vec![w.d3.clone(), side.clone()];
        roots.sort();
        assert_eq!(shallow_lines(&repo), roots);
        repo
    };
    let (from, to) = (&w.b3[..12], &w.f[..12]);

    // B3, S1 and B2; seven to HEAD.
    bridge_at_most(&w.url, 3);
    let repo = on_both("handed");
    let got = w.fetch(&repo, &origin, false, json!({ "branch": "feat/far" })).await.unwrap();
    assert_eq!(got["bridged_commits"].as_u64(), Some(3), "{got}");
    assert_eq!(sh(&repo, &["merge-base", &side, &w.f]), b2);
    assert!(!joined(&repo, "HEAD", &w.f));
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    assert!(warning.starts_with(&format!("the handoff's base {from} is on a branch beside this checkout's history, {SIDE}; `git diff {from}..{to}` works")), "{warning}");
    assert!(warning.contains("run git_fetch with unshallow: true first") && warning.contains(&format!("`git rebase --onto HEAD {from} refs/pill/handoffs/feat/far`")), "{warning}");
    assert!(!warning.contains("not joined") && !warning.contains("more than") && !warning.contains("reachable"), "{warning}");
    let whole = w.fetch(&repo, &origin, true, json!({ "branch": "main", "unshallow": true })).await.unwrap();
    assert_eq!((whole["unshallowed"].as_bool(), whole.get("warning")), (Some(true), None), "{whole}");
    assert_eq!(sh(&repo, &["merge-base", "HEAD", &w.f]), w.b0);

    // `git_fetch` of B3: its first parent B2 is under S1.
    let repo = on_both("fetched");
    let got = w.fetch(&repo, &origin, true, json!({ "branch": "main" })).await.unwrap();
    assert_eq!(got["bridged_commits"].as_u64(), Some(2), "{got}");
    assert!(joined(&repo, "origin/side", "origin/main") && !joined(&repo, "HEAD", "origin/main"));
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    assert_eq!(warning, format!("`refs/heads/main` ({from})'s first parent {} {OLDER}, {SIDE}; if `git merge-base HEAD` with it is needed, run git_fetch with unshallow: true", &b2[..12]));

    // HEAD's way fits: taken before the side root's.
    bridge_at_most(&w.url, 7);
    let repo = on_both("near");
    let got = w.fetch(&repo, &origin, false, json!({ "branch": "feat/far" })).await.unwrap();
    assert_eq!((got["bridged_commits"].as_u64(), got.get("warning")), (Some(7), None), "{got}");
    assert_eq!(sh(&repo, &["merge-base", "HEAD", &w.f]), w.b0);

    // From the cache while origin is away, with a boundary commit it never
    // held too: said once, and that origin must be back first.
    bridge_at_most(&w.url, 3);
    let repo = on_both("stale");
    hub_git().sync_cache(&w.store.cache_path(w.project.as_str(), &w.url), &Remote { url: w.url.clone(), auth: None, allow_local: true }).unwrap();
    w.push("later", "dev", &["L"]);
    sh(&repo, &["fetch", "-q", "--depth=1", "origin", "later:refs/remotes/origin/later"]);
    assert_eq!(shallow_lines(&repo).len(), 3);
    std::fs::rename(&w.bare, w.tmp.0.join("away.git")).unwrap();
    let got = w.fetch(&repo, &WarmOrigin::cli_offline(&w.url), false, json!({ "branch": "feat/far" })).await.unwrap();
    let warning = got["warning"].as_str().unwrap_or_default();
    assert!(warning.starts_with("origin could not be reached (") && warning.contains(SIDE) && warning.contains("once origin is reachable, run git_fetch with unshallow: true first"), "{warning}");
    assert_eq!((warning.matches("not joined").count(), warning.matches("git rebase --onto").count()), (0, 1), "{warning}");
}

/// A thread on a local commit it never pushed, which the hub's cache does not
/// know: a base joined to a side root and not to `dev`'s, which the commit
/// may be on, is said as a doubt, with what settles it and what joins them.
/// With the base joined to all the checkout's roots, nothing is said.
#[tokio::test]
async fn a_base_that_may_be_off_an_unpushed_head_is_said_as_a_doubt() {
    const MAYBE: &str = "is on a branch beside this checkout's history, and the bridge joined it to only some of this checkout's shallow roots, maybe not to HEAD, a commit the hub does not have from origin";
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    let b2 = sh(&w.dev, &["rev-parse", "main~1"]);
    let side = w.push("side", &b2, &["S1"]).pop().unwrap();
    let on_both = |name: &str| {
        let repo = w.on_dev(name);
        sh(&repo, &["fetch", "-q", "--depth=1", "origin", "side:refs/remotes/origin/side"]);
        repo
    };
    let (from, to) = (&w.b3[..12], &w.f[..12]);
    let args = json!({ "branch": "feat/far" });

    bridge_at_most(&w.url, 3);
    let repo = on_both("local");
    let local = commit(&repo, "mine.txt", "w\n", "W");
    let got = w.fetch(&repo, &origin, false, args.clone()).await.unwrap();
    assert_eq!(got["bridged_commits"].as_u64(), Some(3), "{got}");
    assert!(joined(&repo, &side, &w.f) && !joined(&repo, "HEAD", &w.f));
    assert_eq!(got["warning"].as_str(), Some(format!("the handoff's base {from} {MAYBE}; `git diff {from}..{to}` works; if `git merge-base HEAD {from}` finds nothing, then before a rebase onto this checkout, run git_fetch with unshallow: true (or `git rebase --onto HEAD {from} refs/pill/handoffs/feat/far`)").as_str()), "{got}");
    // What it advises joins them, the local commit kept.
    let whole = w.fetch(&repo, &origin, true, json!({ "branch": "main", "unshallow": true })).await.unwrap();
    assert_eq!((whole["unshallowed"].as_bool(), whole.get("warning")), (Some(true), None), "{whole}");
    assert_eq!((sh(&repo, &["rev-parse", "HEAD"]), sh(&repo, &["merge-base", "HEAD", &w.f])), (local, w.b0.clone()));

    // The same of `git_fetch`, and, checked out, of the commit left.
    for checkout in [false, true] {
        let repo = on_both(&format!("fetched-{checkout}"));
        let local = commit(&repo, "mine.txt", "w\n", "W");
        let got = w.fetch(&repo, &origin, true, json!({ "branch": "main", "checkout": checkout })).await.unwrap();
        assert_eq!(got["checked_out"].as_bool(), Some(checkout), "{got}");
        let head = if checkout { &local[..12] } else { "HEAD" };
        assert!(!joined(&repo, head, "origin/main") && joined(&repo, "origin/side", "origin/main"));
        let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
        assert!(warning.contains(&format!("maybe not to {head}, a commit the hub does not have")), "{warning}");
        assert!(warning.ends_with(&format!("; if `git merge-base {head}` with it finds nothing and one is needed, run git_fetch with unshallow: true")), "{warning}");
        assert_eq!(warning.contains("HEAD"), !checkout, "{warning}");
    }

    // On the side root instead, the hub cannot tell: a doubt the command it
    // names settles.
    let repo = on_both("on-side");
    sh(&repo, &["checkout", "-q", "--detach", "origin/side"]);
    commit(&repo, "mine.txt", "w\n", "W");
    let got = w.fetch(&repo, &origin, false, args.clone()).await.unwrap();
    assert!(got["warning"].as_str().is_some_and(|warning| warning.contains(MAYBE)), "{got}");
    assert_eq!(sh(&repo, &["merge-base", "HEAD", from]), b2);

    // Joined to the one root there is.
    bridge_at_most(&w.url, 7);
    let repo = w.on_dev("joined");
    commit(&repo, "mine.txt", "w\n", "W");
    let got = w.fetch(&repo, &origin, false, args).await.unwrap();
    assert_eq!((got["bridged_commits"].as_u64(), got.get("warning")), (Some(7), None), "{got}");
    assert_eq!(sh(&repo, &["merge-base", "HEAD", &w.f]), w.b0);
}

/// With `checkout: true` HEAD is the fetched commit by the time a warning is
/// read: what it says is not joined, and what its commands name, is the
/// commit HEAD was at.
#[tokio::test]
async fn a_warning_after_a_checkout_names_the_commit_head_was_at() {
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    let b2 = sh(&w.dev, &["rev-parse", "main~1"]);
    w.push("side", &b2, &["S1"]);
    let on_both = |name: &str| {
        let repo = w.on_dev(name);
        sh(&repo, &["fetch", "-q", "--depth=1", "origin", "side:refs/remotes/origin/side"]);
        repo
    };
    let (was, from, to) = (&w.d3[..12], &w.b3[..12], &w.f[..12]);
    let args = json!({ "branch": "feat/far", "checkout": true });
    // The rebase it advises puts F alone on what the checkout was on.
    let rebased = |repo: &Path, warning: &str| {
        let onto = format!("git rebase --onto {was} {from} refs/pill/handoffs/feat/far");
        assert!(warning.contains(&format!("`{onto}`")) && warning.contains(&format!("a rebase onto {was}")) && !warning.contains("HEAD"), "{warning}");
        sh(repo, &onto.split(' ').skip(1).collect::<Vec<_>>());
        assert_eq!(sh(repo, &["rev-parse", "HEAD~1"]), w.d3);
        assert_eq!(sh(repo, &["diff", "--name-only", "HEAD~1..HEAD"]), "far.txt");
    };

    // Joined to the side root alone.
    bridge_at_most(&w.url, 3);
    let repo = on_both("side-root");
    let got = w.fetch(&repo, &origin, false, args.clone()).await.unwrap();
    assert_eq!((got["checked_out"].as_bool(), sh(&repo, &["rev-parse", "HEAD"])), (Some(true), w.f.clone()), "{got}");
    assert!(joined(&repo, "HEAD", from) && !joined(&repo, was, from));
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    assert!(warning.contains(&format!("joined it only to a side shallow root, not to {was}; `git diff {from}..{to}` works; for `git merge-base {was} {from}`")), "{warning}");
    rebased(&repo, warning);

    // Joined to nothing.
    let repo = w.on_dev("alone");
    let got = w.fetch(&repo, &origin, false, args.clone()).await.unwrap();
    assert_eq!((got["checked_out"].as_bool(), got["bridged_commits"].as_u64()), (Some(true), Some(1)), "{got}");
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    assert!(warning.contains("the two histories not joined"), "{warning}");
    rebased(&repo, warning);

    // `git_fetch`.
    let repo = on_both("fetched");
    let got = w.fetch(&repo, &origin, true, json!({ "branch": "main", "checkout": true })).await.unwrap();
    assert_eq!((got["checked_out"].as_bool(), sh(&repo, &["rev-parse", "HEAD"])), (Some(true), w.b3.clone()), "{got}");
    assert!(!joined(&repo, was, &w.b3));
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    assert!(warning.ends_with(&format!("not to {was}; if `git merge-base {was}` with it is needed, run git_fetch with unshallow: true")) && !warning.contains("HEAD"), "{warning}");

    // From the cache while origin is away, on a commit it never held.
    hub_git().sync_cache(&w.store.cache_path(w.project.as_str(), &w.url), &Remote { url: w.url.clone(), auth: None, allow_local: true }).unwrap();
    let late = w.push("late", "dev", &["L"]).pop().unwrap();
    let repo = w.on("stale", "late");
    std::fs::rename(&w.bare, w.tmp.0.join("away.git")).unwrap();
    let got = w.fetch(&repo, &WarmOrigin::cli_offline(&w.url), false, args).await.unwrap();
    assert_eq!(got["checked_out"].as_bool(), Some(true), "{got}");
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    let was = &late[..12];
    assert!(warning.contains(&format!("the history this checkout was on is not joined to it: `git diff {from}..{to}` works; to rebase it onto {was}, `git rebase --onto {was} {from} refs/pill/handoffs/feat/far`")) && !warning.contains("HEAD"), "{warning}");
}

/// A checkout with boundary commits on both sides of what it fetches, HEAD on
/// the newer one: joined up from the older alone, it is said older, and not
/// joined to HEAD. With room for HEAD's way, that is taken and nothing is said.
#[tokio::test]
async fn a_base_ahead_of_a_side_root_and_under_heads_is_said_not_joined_to_head() {
    const SIDE: &str = "and the bridge joined it only to a side shallow root, not to HEAD";
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    w.push("old", &w.b0, &[]);
    w.push("new", "main", &["M1", "M2", "M3", "M4", "M5"]);
    let (b1, b2) = (sh(&w.dev, &["rev-parse", "main~2"]), sh(&w.dev, &["rev-parse", "main~1"]));
    let on_both = |name: &str| {
        let repo = w.on(name, "new");
        sh(&repo, &["fetch", "-q", "--depth=1", "origin", "old:refs/remotes/origin/old"]);
        assert_eq!(shallow_lines(&repo).len(), 2);
        repo
    };

    // B1, over B0; eight down from HEAD's M5.
    bridge_at_most(&w.url, 3);
    let repo = on_both("far");
    let got = w.fetch(&repo, &origin, true, json!({ "commit": b2 })).await.unwrap();
    assert_eq!(got["bridged_commits"].as_u64(), Some(1), "{got}");
    assert_eq!(sh(&repo, &["merge-base", "origin/old", &b2]), w.b0);
    assert!(!joined(&repo, "HEAD", &b2));
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    assert_eq!(warning, format!("commit `{}`'s first parent {} {OLDER}, {SIDE}; if `git merge-base HEAD` with it is needed, run git_fetch with unshallow: true", &b2[..12], &b1[..12]));
    // What it advises joins them.
    let whole = w.fetch(&repo, &origin, true, json!({ "branch": "new", "unshallow": true })).await.unwrap();
    assert_eq!((whole["unshallowed"].as_bool(), whole.get("warning")), (Some(true), None), "{whole}");
    assert_eq!(sh(&repo, &["merge-base", "HEAD", &b2]), b2);

    bridge_at_most(&w.url, 8);
    let repo = on_both("near");
    let got = w.fetch(&repo, &origin, true, json!({ "commit": b2 })).await.unwrap();
    assert_eq!((got["bridged_commits"].as_u64(), got.get("warning")), (Some(8), None), "{got}");
    assert_eq!(sh(&repo, &["merge-base", "HEAD", &b2]), b2);
}

/// What a fetch whose base came alone warns, checked for what every such
/// warning says: never of origin being away.
fn said_unjoined(got: &Value, lies: &str, most: usize) -> String {
    assert_eq!((got["bridged"].as_bool(), got["bridged_commits"].as_u64()), (Some(true), Some(1)), "{got}");
    let warning = got["warning"].as_str().unwrap_or_else(|| panic!("said: {got}"));
    assert!(warning.contains(lies) && warning.contains(&format!("more than {most} commits")) && warning.contains("the two histories not joined"), "{warning}");
    assert!(warning.contains("run git_fetch with unshallow: true"), "{warning}");
    assert!(!warning.contains("reachable") && !warning.contains("could not be reached") && !warning.contains("beside"), "{warning}");
    warning.to_owned()
}

const OLDER: &str = "is older than this checkout's shallow boundary";
const AHEAD: &str = "is ahead of this checkout's shallow boundary";

/// A commit pinned further under a sandbox's checkout than a bridge carries
/// lands by its id, readable, and is said older; what the warning advises
/// joins it. So does a handoff built that far back.
#[tokio::test]
async fn a_commit_or_handoff_far_under_the_checkout_lands_and_is_said_older() {
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    w.push("main", "main", &["M1", "M2", "M3", "M4", "M5"]);
    bridge_at_most(&w.url, 3);
    let b1 = sh(&w.dev, &["rev-parse", "main~7"]);
    assert_eq!(sh(&w.dev, &["rev-parse", &format!("{b1}~1")]), w.b0);

    let repo = w.on("pinned", "main");
    let got = w.fetch(&repo, &origin, true, json!({ "commit": b1, "checkout": false })).await.unwrap();
    let lands = format!("refs/pill/handoffs/commits/{}", &b1[..12]);
    assert_eq!((got["commit"].as_str(), got["target_ref"].as_str(), got["checked_out"].as_bool()), (Some(b1.as_str()), Some(lands.as_str()), Some(false)), "{got}");
    let warning = said_unjoined(&got, OLDER, 3);
    assert!(warning.starts_with(&format!("commit `{}`'s first parent {} {OLDER}", &b1[..12], &w.b0[..12])) && !warning.contains("handoff"), "{warning}");
    assert_eq!(sh(&repo, &["show", "--format=%s", "--name-only", &b1]), "B1\n\nmain.txt");
    sh(&repo, &["fsck", "--full", "--no-progress"]);
    assert!(!joined(&repo, "HEAD", &b1));
    let whole = w.fetch(&repo, &origin, true, json!({ "branch": "main", "unshallow": true })).await.unwrap();
    assert_eq!((whole["unshallowed"].as_bool(), whole.get("warning")), (Some(true), None), "{whole}");
    assert_eq!(sh(&repo, &["merge-base", "HEAD", &b1]), b1);

    let repo = w.on("handed", "main");
    let got = w.fetch(&repo, &origin, false, json!({ "branch": "feat/far" })).await.unwrap();
    let (from, to) = (&w.b3[..12], &w.f[..12]);
    let warning = said_unjoined(&got, OLDER, 3);
    assert!(warning.starts_with(&format!("the handoff's base {from} {OLDER}")) && warning.contains(&format!("`git diff {from}..{to}` works")), "{warning}");
    assert_eq!(sh(&repo, &["diff", "--name-only", &format!("{}..{}", w.b3, w.f)]), "far.txt");

    // B3 to M5: six, exactly within six.
    bridge_at_most(&w.url, 6);
    let got = w.fetch(&w.on("near", "main"), &origin, false, json!({ "branch": "feat/far" })).await.unwrap();
    assert_eq!((got["bridged_commits"].as_u64(), got.get("warning")), (Some(6), None), "{got}");
}

/// A sandbox from a snapshot further behind than a bridge carries: origin's
/// branch lands on its tracking ref, moved there from the old tip it is no
/// longer joined to, a commit by its id and a handoff on theirs, each said
/// ahead.
#[tokio::test]
async fn a_branch_commit_or_handoff_far_ahead_of_the_checkout_lands_and_is_said_ahead() {
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    let (stale, pinned) = (w.on("stale", "main"), w.on("pinned", "main"));
    let made = w.push("main", "main", &["M1", "M2", "M3", "M4", "M5"]);
    let (m4, m5) = (&made[3], &made[4]);
    bridge_at_most(&w.url, 3);

    assert_eq!(sh(&stale, &["rev-parse", "refs/remotes/origin/main"]), w.b3);
    let got = w.fetch(&stale, &origin, true, json!({ "branch": "main" })).await.unwrap();
    let warning = said_unjoined(&got, AHEAD, 3);
    assert!(warning.starts_with(&format!("`refs/heads/main` ({})'s first parent {} {AHEAD}", &m5[..12], &m4[..12])) && !warning.contains("handoff"), "{warning}");
    assert_eq!(sh(&stale, &["rev-parse", "refs/remotes/origin/main"]), *m5);
    sh(&stale, &["fsck", "--full", "--no-progress"]);
    assert!(!joined(&stale, "HEAD", m5));
    // The next one goes on from it, and says nothing.
    let next = w.push("main", "main", &["M6", "M7"]).pop().unwrap();
    let got = w.fetch(&stale, &origin, true, json!({ "branch": "main" })).await.unwrap();
    assert_eq!((got["commit"].as_str(), got["bridged_commits"].as_u64(), got.get("warning")), (Some(next.as_str()), Some(1), None), "{got}");

    let got = w.fetch(&pinned, &origin, true, json!({ "commit": m5, "checkout": false })).await.unwrap();
    let warning = said_unjoined(&got, AHEAD, 3);
    assert!(warning.starts_with(&format!("commit `{}`'s first parent {} {AHEAD}", &m5[..12], &m4[..12])), "{warning}");
    assert_eq!(sh(&pinned, &["show", "--format=%s", "--name-only", m5]), "M5\n\nmain.txt");

    // B1 to B3 over B0: three, past two.
    w.push("old", &w.b0, &[]);
    bridge_at_most(&w.url, 2);
    let old = w.on("old", "old");
    let got = w.fetch(&old, &origin, false, json!({ "branch": "feat/far" })).await.unwrap();
    let (from, to) = (&w.b3[..12], &w.f[..12]);
    let warning = said_unjoined(&got, AHEAD, 2);
    assert!(warning.starts_with(&format!("the handoff's base {from} {AHEAD}")) && warning.contains(&format!("`git diff {from}..{to}` works")), "{warning}");
    assert_eq!(sh(&old, &["diff", "--name-only", &format!("{}..{}", w.b3, w.f)]), "far.txt");
}

/// A checkout that holds most of the way, known only by a branch the hub's
/// cache has not seen: origin is asked before the base is given alone, and
/// the two are joined.
#[tokio::test]
async fn a_base_ahead_is_not_cut_off_for_a_cache_behind_on_what_the_checkout_holds() {
    let w = FarWorld::new().await;
    let origin = LocalOrigin(w.bare.clone());
    let made = w.push("line", "main", &["L1", "L2", "L3", "L4", "L5", "L6", "L7", "L8"]);
    bridge_at_most(&w.url, 3);
    hub_git().sync_cache(&w.store.cache_path(w.project.as_str(), &w.url), &Remote { url: w.url.clone(), auth: None, allow_local: true }).unwrap();
    let twig = w.push("twig", &made[4], &["T1"]).pop().unwrap();
    let repo = w.on("sandbox", "main");
    sh(&repo, &["fetch", "-q", "origin", "twig:refs/remotes/origin/twig"]);
    assert_eq!((shallow_lines(&repo), sh(&repo, &["rev-parse", "origin/twig~1"])), (vec![w.b3.clone()], made[4].clone()));

    // L6 and L7 past L5, which only T1 says it holds; seven past B3.
    let got = w.fetch(&repo, &origin, true, json!({ "commit": made[7] })).await.unwrap();
    assert_eq!((got["bridged_commits"].as_u64(), got.get("warning")), (Some(2), None), "{got}");
    assert_eq!((sh(&repo, &["merge-base", "HEAD", &made[7]]), sh(&repo, &["merge-base", &twig, &made[7]])), (w.b3.clone(), made[4].clone()));
}

/// The same with no room on the hub for two such bridges at once: the packs
/// of the one not taken are gone before the second is cut. The first is one
/// pack and the second cut in several at once, so nothing but the hub itself
/// removes the first.
#[tokio::test]
async fn a_bridge_cut_again_after_a_sync_has_the_room_the_first_one_took() {
    let mut w = FarWorld::new().await;
    w.store = Arc::new(Store { room: ScratchRoom::of(5 << 19, Duration::ZERO), ..Store::open(&w.tmp.0.join("small-hub")).unwrap() });
    let origin = LocalOrigin(w.bare.clone());
    let mut made = w.push("line", "main", &["L1", "L2", "L3", "L4", "L5"]);
    // L6 and L7: 2.1 MiB between them, a third of it in L7's tree. The hub
    // has room for 2.5 MiB, not for both bridges.
    let clips = noise(3 * (700 << 10));
    for (name, files) in [("L6", 0..2), ("L7", 2..3)] {
        if name == "L7" {
            sh(&w.dev, &["rm", "-q", "clip0.bin", "clip1.bin"]);
        }
        for n in files {
            std::fs::write(w.dev.join(format!("clip{n}.bin")), &clips[n * (700 << 10)..(n + 1) * (700 << 10)]).unwrap();
        }
        sh(&w.dev, &["add", "."]);
        sh(&w.dev, &["commit", "-q", "-m", name]);
        made.push(sh(&w.dev, &["rev-parse", "HEAD"]));
    }
    made.extend(w.push("line", "main", &["L8"]));
    bridge_at_most(&w.url, 3);
    bridge_split_at(&w.url, 1 << 20);
    hub_git().sync_cache(&w.store.cache_path(w.project.as_str(), &w.url), &Remote { url: w.url.clone(), auth: None, allow_local: true }).unwrap();
    w.push("twig", &made[4], &["T1"]);
    let repo = w.on("sandbox", "main");
    sh(&repo, &["fetch", "-q", "origin", "twig:refs/remotes/origin/twig"]);

    // L7 alone first, one pack of 0.7 MiB; then, T1 known, L6 and L7 past L5,
    // 2.1 MiB: past twice what one pack takes, so never tried as one.
    let got = w.fetch(&repo, &origin, true, json!({ "commit": made[7] })).await.unwrap();
    assert_eq!((got["bridged_commits"].as_u64(), got["bridged_packs"].as_u64(), got.get("warning")), (Some(2), Some(3), None), "{got}");
    assert_eq!(sh(&repo, &["merge-base", "HEAD", &made[7]]), w.b3);
    assert_eq!(std::fs::read_dir(w.store.scratch().unwrap()).unwrap().count(), 0);
}

// ------------------------------- a pull request's follow-up (PrTie)

fn thing_id(n: u32) -> pill_proto::ThingId {
    pill_proto::ThingId::parse(&format!("thg_01JD{n:022}")).unwrap()
}

/// A `Thing` as a connection reports one.
fn thing_of(n: u32, kind: &str, key: &str, url: Option<&str>, state: Option<&str>) -> pill_proto::Thing {
    serde_json::from_value(json!({ "id": thing_id(n), "kind": kind, "source": "test", "key": key, "url": url, "state": state, "rev": 1, "created_rev": 1 })).unwrap()
}

fn item_thing(item: u32, thing: u32) -> pill_proto::ItemThing {
    serde_json::from_value(json!({ "item": item_id(item), "thing": thing_id(thing), "rev": 1, "created_rev": 1 })).unwrap()
}

/// A pull request tied to `item` (and `thread`) of `project`, as the forge
/// last said it: `state`, and its head `branch` once read (in `repo`
/// itself, no fork's), read with [`test_account`].
#[allow(clippy::too_many_arguments)]
fn pr_link_of(n: u32, project: &ProjectId, repo: &str, number: u64, item: Option<u32>, thread: Option<&ThreadId>, branch: Option<&str>, state: &str) -> pill_proto::PrLink {
    serde_json::from_value(json!({
        "id": format!("prl_01JD{n:022}"),
        "git_account": "gac_01JD0000000000000000000001",
        "repo": repo,
        "number": number,
        "item": item.map(item_id),
        "thread": thread,
        "project": project,
        "branch": branch,
        "fork": branch.map(|_| false),
        "state": state,
        "rev": 1,
        "created_rev": 1,
    }))
    .unwrap()
}

/// The Git account [`pr_link_of`]'s links are read with, on `host`.
fn test_account(host: &str) -> pill_proto::GitAccount {
    account_on("gac_01JD0000000000000000000001", host)
}

fn account_on(id: &str, host: &str) -> pill_proto::GitAccount {
    pill_proto::GitAccount {
        id: id.parse().unwrap(),
        forge: pill_proto::Forge::Github,
        host: host.into(),
        base_url: None,
        login: "octo".into(),
        sign_in: pill_proto::GitSignIn::App { secret_ref: "git/octo".into(), how: pill_proto::GitAuth::Token },
        reach: Default::default(),
        state: pill_proto::GitAccountState::Ok,
        reason: None,
        moved_onto: None,
        rev: pill_proto::Revision::ZERO,
        created_rev: pill_proto::Revision::ZERO,
    }
}

fn tie(repo: Option<&str>, branch: Option<&str>, items: &[u32]) -> PrTie {
    let mut items: Vec<String> = items.iter().map(|n| item_id(*n).to_string()).collect();
    items.sort();
    // A head is read with an account, [`test_account`]; a PR thing's tie is
    // of its address: github.com's either way.
    PrTie { host: repo.map(|_| "github.com".to_owned()), repo: repo.map(str::to_owned), branch: branch.map(str::to_owned), items }
}

fn tied_by(ties: Vec<PrTie>) -> Lineage {
    Lineage { pr_ties: ties, ..Lineage::default() }
}

#[test]
fn a_pull_requests_address_or_key_is_read_exactly_and_an_issue_never() {
    // Its web address on each forge: the repository's whole path, lowercase.
    let cases: &[(&str, Option<(&str, u64)>)] = &[
        ("https://github.com/Acme/Site/pull/12", Some(("acme/site", 12))),
        ("http://github.com/acme/site/pull/12/files", Some(("acme/site", 12))),
        ("github.com/acme/site/pull/12?w=1", Some(("acme/site", 12))),
        ("https://github.com/acme/site/pull/12#discussion_r1", Some(("acme/site", 12))),
        ("https://gitea.example.com/acme/site/pulls/3", Some(("acme/site", 3))),
        ("https://gitlab.com/group/sub/site/-/merge_requests/7", Some(("group/sub/site", 7))),
        ("https://gitlab.example/group/site/merge_requests/8", Some(("group/site", 8))),
        // Never an issue, a ticket, a number of zero or one that is not a
        // number, nor a path with no owner or no host.
        ("https://github.com/acme/site/issues/12", None),
        ("https://github.com/acme/site/pull/0", None),
        ("https://github.com/acme/site/pull/12abc", None),
        ("https://github.com/acme/site/pull/", None),
        ("https://github.com/site/pull/12", None),
        ("acme/site/pull/12", None),
        ("https://linear.app/acme/issue/CRP-123", None),
        ("crp-123", None),
        ("acme/site#12", None),
        ("https://github.com/acme/si te/pull/12", None),
        ("ssh://github.com/acme/site/pull/12", None),
    ];
    for (s, want) in cases {
        assert_eq!(parse_pr_url(s).map(|(_, repo, n)| (repo, n)), want.map(|(repo, n)| (repo.to_owned(), n)), "{s}");
    }
    // Each with its host, as an account's host is compared (P2-1).
    for (s, host) in [
        ("https://GitHub.com/acme/site/pull/12", "github.com"),
        ("github.com/acme/site/pull/12?w=1", "github.com"),
        ("https://octo@gitlab.example.com:8443/group/site/-/merge_requests/1", "gitlab.example.com"),
        ("https://gitea.example.com./acme/site/pulls/3", "gitea.example.com"),
    ] {
        assert_eq!(parse_pr_url(s).and_then(|(host, _, _)| host).as_deref(), Some(host), "{s}");
    }
    for kind in ["pr", "PR", " pull_request ", "pull-request", "mr", "merge_request", "merge-request"] {
        assert!(is_pr_kind(kind), "{kind}");
    }
    for kind in ["issue", "ticket", "linear", "", "prs", "pull"] {
        assert!(!is_pr_kind(kind), "{kind}");
    }

    // A thing is an open pull request by its kind or by a pull request's
    // address; never once closed or merged; an issue never.
    let open = thing_of(1, "pr", "github.com/acme/site/pull/12", None, Some("open"));
    assert!(is_pr_thing(&open) && parse_pr_ref(&open) == Some((Some("github.com".into()), "acme/site".into(), 12)));
    let by_url = thing_of(2, "", "anything", Some("https://github.com/acme/site/pull/13"), None);
    assert!(is_pr_thing(&by_url) && parse_pr_ref(&by_url) == Some((Some("github.com".into()), "acme/site".into(), 13)));
    for state in ["closed", "MERGED", " merged ", "locked", " Declined "] {
        let done = thing_of(3, "pr", "github.com/acme/site/pull/12", None, Some(state));
        assert!(!is_pr_thing(&done), "{state}");
    }
    for key in ["gh:acme/site#14", "github:acme/site#14", "acme/site#14", "gitlab:acme/site!14", "pr:Acme/Site#14"] {
        let short = thing_of(4, "pull_request", key, None, None);
        assert_eq!(parse_pr_ref(&short), Some((None, "acme/site".into(), 14)), "{key}: a key names no host");
    }
    let nested = thing_of(5, "mr", "gl:group/sub/site!9", None, None);
    assert_eq!(parse_pr_ref(&nested), Some((None, "group/sub/site".into(), 9)));
    // A pull request named by no repository and number: a PR thing all the
    // same (its items tied by it alone), with no reference of its own.
    let bare = thing_of(6, "pr", "crp-123", None, None);
    assert!(is_pr_thing(&bare) && parse_pr_ref(&bare).is_none());
    for key in ["acme/site#0", "acme#14", "acme/site#x", "https://x/acme/site#4", "acme//site#4", "a cme/site#4"] {
        assert_eq!(parse_pr_ref(&thing_of(7, "pr", key, None, None)), None, "{key}");
    }
    // An issue (GitHub's, a Linear one) is never a pull request, whatever
    // its key looks like.
    for (kind, key) in [("issue", "acme/site#12"), ("issue", "gh:acme/site#12"), ("linear", "crp-123"), ("issue", "github.com/acme/site/issues/12")] {
        let issue = thing_of(8, kind, key, None, Some("open"));
        assert!(!is_pr_thing(&issue) && parse_pr_ref(&issue).is_none(), "{kind} {key}");
    }

    // A repository matches by its whole path, never a part of it.
    assert_eq!(normalize_repo_slug(" /Acme/Site.git/ "), "acme/site");
    // `.git` in any case, read once lowercase.
    assert_eq!(normalize_repo_slug("Acme/Site.GIT"), "acme/site");
    assert!(repo_matches("https://github.com/acme/site", "Acme/Site.GIT"));
    assert!(repo_matches("https://github.com/acme/site", "acme/site"));
    assert!(repo_matches("https://github.com/Acme/Site.git", "ACME/site"));
    assert!(repo_matches("git@github.com:acme/site.git", "acme/site"));
    assert!(repo_matches("https://gitlab.com/group/sub/site", "group/sub/site"));
    for (url, slug) in [
        ("https://github.com/evil/acme/site", "acme/site"),
        ("https://github.com/acme/site-evil", "acme/site"),
        ("https://github.com/acme/site", "evil/site"),
        ("https://github.com/acme/site", "site"),
        ("https://github.com/acme/site", ""),
        ("https://github.com/org/repo", "evil/repo"),
        ("https://gitlab.com/group/sub/site", "sub/site"),
    ] {
        assert!(!repo_matches(url, slug), "{url} {slug}");
    }
    // A test's bare origin, a local path: by its last segments.
    assert!(repo_matches("file:///tmp/x/acme/site", "acme/site"));
    assert!(!repo_matches("file:///tmp/x/acme/site", "other/site"));
}

#[test]
fn a_callers_pr_ties_are_the_forges_head_or_the_hives_finished_peers_alone() {
    let mut w = world();
    let project = world_project(&w);
    let other: ProjectId = "prj_01JD0000000000000000000099".parse().unwrap();
    let base_id = file_for_agents(&mut w, None, "A stand-in", &[]);
    let base = w.store.find::<pill_proto::Item>(&base_id).unwrap().unwrap();
    use pill_proto::ItemState::{Closed, Open};
    // Step 1 (1, open), Step 1 once closed (2), Step 4 (4), an unrelated
    // open item (7) and a closed one (9) of the project; one of another
    // project (90, closed).
    let mut items = vec![kin_item(&base, 1, None, Open, &[]), kin_item(&base, 2, None, Closed, &[]), kin_item(&base, 4, None, Open, &[]), kin_item(&base, 7, None, Open, &[]), kin_item(&base, 9, None, Closed, &[])];
    let mut theirs = kin_item(&base, 90, None, Closed, &[]);
    theirs.project = Some(other.clone());
    items.push(theirs);
    let (step1, victim) = (thread_n(81), thread_n(85));
    let s4 = [item_id(4).to_string()];
    let accounts = [test_account("github.com")];
    let ties = |own: &[String], links: &[pill_proto::PrLink], links_to: &[pill_proto::ItemThing], things: &[pill_proto::Thing]| pr_ties_of(&items, &project, own, &[], links, links_to, things, &accounts);
    let pr_thing = thing_of(1, "pr", "github.com/acme/site/pull/1", Some("https://github.com/acme/site/pull/1"), Some("open"));
    let none: Vec<PrTie> = Vec::new();

    // The exact repro: Step 1's item holds the open PrLink (its head read),
    // Step 4's item a PR thing of the same pull request: that head alone,
    // tying no items.
    let step1_link = pr_link_of(1, &project, "acme/site", 1, Some(1), Some(&step1), Some("refs/heads/feat/pr-1"), "open");
    assert_eq!(ties(&s4, std::slice::from_ref(&step1_link), &[item_thing(4, 1)], std::slice::from_ref(&pr_thing)), vec![tie(Some("acme/site"), Some("feat/pr-1"), &[])], "the forge's head branch alone");
    // A PrLink on Step 4's own item, its head read: that head.
    let direct = pr_link_of(2, &project, "acme/site", 1, Some(4), None, Some("feat/pr-1"), "open");
    assert_eq!(ties(&s4, std::slice::from_ref(&direct), &[], &[]), vec![tie(Some("acme/site"), Some("feat/pr-1"), &[])]);
    // Two heads said for one pull request: one tie each.
    let other_head = pr_link_of(3, &project, "acme/site", 1, Some(1), None, Some("feat/pr-1b"), "open");
    assert_eq!(ties(&s4, &[direct.clone(), other_head], &[], &[]).iter().map(|t| t.branch.clone().unwrap()).collect::<Vec<_>>(), ["feat/pr-1", "feat/pr-1b"]);

    // A PrLink whose head the forge never read is a worker's own say (any
    // number, any item or thread it sees): it ties nothing, its items never
    // (P1-1). Its own and another live line's item, its own and another
    // line's thread, its own and an unrelated finished item: nothing.
    let unread = |n: u32, item: u32, thread: Option<&ThreadId>| pr_link_of(n, &project, "acme/site", 999_999, Some(item), thread, None, "open");
    for (what, links) in [
        ("its own item and the victim's", vec![unread(10, 4, None), unread(11, 1, None)]),
        ("its own item and the victim's thread", vec![unread(10, 4, Some(&victim))]),
        ("its own item and an unrelated closed one", vec![unread(10, 4, None), unread(11, 9, None)]),
        ("its own item and Step 1's, once closed", vec![unread(10, 4, None), unread(11, 2, None)]),
    ] {
        assert_eq!(ties(&s4, &links, &[], &[]), none, "{what}");
        assert_eq!(ties(&s4, &links, &[item_thing(4, 1)], std::slice::from_ref(&pr_thing)), none, "{what}, a PR thing on its own item of another PR");
    }
    // Step 1's own link not read yet, Step 4's PR thing of it: nothing, its
    // item never a peer (a PrLink's), even once closed.
    let fresh = pr_link_of(1, &project, "Acme/Site", 1, Some(2), None, None, "draft");
    assert_eq!(ties(&s4, std::slice::from_ref(&fresh), &[item_thing(4, 1)], std::slice::from_ref(&pr_thing)), none);

    // The Hive's PR thing on both, no head read: tied by Step 1's item once
    // it no longer is owed alone; while it is open, nothing; the thing on
    // its own item alone, nothing (no bare tie: M6).
    assert_eq!(ties(&s4, &[], &[item_thing(1, 1), item_thing(4, 1), item_thing(7, 2)], std::slice::from_ref(&pr_thing)), none, "Step 1 open");
    assert_eq!(ties(&s4, &[], &[item_thing(2, 1), item_thing(4, 1)], std::slice::from_ref(&pr_thing)), vec![tie(Some("acme/site"), None, &[2])], "Step 1 closed");
    assert_eq!(ties(&s4, &[], &[item_thing(1, 1), item_thing(2, 1), item_thing(4, 1)], std::slice::from_ref(&pr_thing)), vec![tie(Some("acme/site"), None, &[2])], "its finished items alone");
    assert_eq!(ties(&s4, &[], &[item_thing(4, 1)], std::slice::from_ref(&pr_thing)), none, "its own item alone");
    // A worker's unread PrLink on its own item adds nothing to it either.
    assert_eq!(ties(&s4, &[unread(10, 4, None), pr_link_of(11, &project, "acme/site", 1, Some(9), None, None, "open")], &[item_thing(2, 1), item_thing(4, 1)], std::slice::from_ref(&pr_thing)), vec![tie(Some("acme/site"), None, &[2])]);
    // Its own tie by an unread PrLink alone, the Hive's thing on Step 1's:
    // never (the Hive linked no item of its own to the PR).
    assert_eq!(ties(&s4, &[pr_link_of(10, &project, "acme/site", 1, Some(4), None, None, "open")], &[item_thing(2, 1)], std::slice::from_ref(&pr_thing)), none);
    // The forge read its head: that head alone, whatever the things say.
    assert_eq!(ties(&s4, std::slice::from_ref(&step1_link), &[item_thing(2, 1), item_thing(4, 1)], std::slice::from_ref(&pr_thing)), vec![tie(Some("acme/site"), Some("feat/pr-1"), &[])]);
    // A PR thing naming no repository and number: its finished items.
    let bare = thing_of(3, "pr", "crp-9", None, None);
    assert_eq!(ties(&s4, &[], &[item_thing(1, 3), item_thing(4, 3), item_thing(90, 3)], std::slice::from_ref(&bare)), none, "Step 1 open; another project's never");
    assert_eq!(ties(&s4, &[], &[item_thing(2, 3), item_thing(4, 3), item_thing(90, 3)], std::slice::from_ref(&bare)), vec![tie(None, None, &[2])]);
    assert_eq!(ties(&s4, &[], &[item_thing(4, 3)], std::slice::from_ref(&bare)), none, "its own item alone");

    // Closed or merged, by the forge or by the thing: nothing.
    for state in ["closed", "merged"] {
        let done = pr_link_of(4, &project, "acme/site", 1, Some(1), Some(&step1), Some("feat/pr-1"), state);
        assert_eq!(ties(&s4, &[done], &[item_thing(2, 1), item_thing(4, 1)], std::slice::from_ref(&pr_thing)), none, "PrLink {state}");
    }
    for state in ["closed", "merged", "locked", "declined"] {
        let done = thing_of(1, "pr", "github.com/acme/site/pull/1", None, Some(state));
        assert_eq!(ties(&s4, &[], &[item_thing(2, 1), item_thing(4, 1)], &[done]), none, "thing {state}");
    }
    // An issue (GitHub's, Linear's) never.
    for issue in [thing_of(1, "issue", "acme/site#1", None, Some("open")), thing_of(1, "issue", "crp-123", None, None)] {
        assert_eq!(ties(&s4, &[], &[item_thing(2, 1), item_thing(4, 1)], &[issue]), none);
    }
    // Another project's PrLink (its head too), or an item of another
    // project: never.
    let their_link = pr_link_of(5, &other, "acme/site", 1, Some(90), None, Some("feat/evil"), "open");
    assert_eq!(ties(&s4, &[their_link], &[item_thing(2, 1), item_thing(4, 1), item_thing(90, 1)], std::slice::from_ref(&pr_thing)), vec![tie(Some("acme/site"), None, &[2])]);
    assert_eq!(pr_ties_of(&items, &project, &[item_id(90).to_string()], &[], std::slice::from_ref(&step1_link), &[item_thing(90, 1)], std::slice::from_ref(&pr_thing), &accounts), none);
    // Holding nothing, or an item tied to no pull request: nothing; a PR
    // another item of the project is tied to is never the caller's.
    assert_eq!(ties(&[], std::slice::from_ref(&step1_link), &[item_thing(4, 1)], std::slice::from_ref(&pr_thing)), none);
    assert_eq!(ties(&[item_id(7).to_string()], std::slice::from_ref(&step1_link), &[item_thing(4, 1)], std::slice::from_ref(&pr_thing)), none);
}

#[test]
fn a_pr_tie_covers_its_repository_and_head_branch_exactly() {
    let step1 = thread_n(81);
    let prior = |item: Option<u32>, thread: &ThreadId| PushRecord {
        id: "ghp_1".into(),
        project: "prj_a".into(),
        thread: thread.to_string(),
        parent: None,
        item: item.map(|n| item_id(n).to_string()),
        handoff: "gho_1".into(),
        repo: "https://github.com/acme/site".into(),
        remote_ref: "refs/heads/feat/pr-1".into(),
        old: None,
        new: "1".repeat(40),
        at: 1,
        any_branch: Some(false),
        pusher_seen: true,
        item_seen: true,
    };
    let repo = "https://github.com/acme/site";
    let headed = tie(Some("acme/site"), Some("feat/pr-1"), &[]);
    // Its head branch, by whomever and for whatever it was pushed.
    assert!(pr_tie_matches(&headed, repo, "feat/pr-1", &prior(None, &thread_n(99))));
    assert!(pr_tie_matches(&headed, repo, "feat/pr-1", &prior(Some(1), &step1)));
    // Never another branch, even one the same item or thread pushed.
    assert!(!pr_tie_matches(&headed, repo, "feat/other", &prior(Some(1), &step1)));
    // Never another repository, nor one whose path only holds its own.
    for other in ["https://github.com/acme/other-repo", "https://github.com/evil/acme/site", "https://github.com/acme/site-evil"] {
        assert!(!pr_tie_matches(&headed, other, "feat/pr-1", &prior(Some(1), &step1)), "{other}");
    }
    // No head read yet (the Hive's PR thing): a push for a finished item
    // tied to it alone; never by the thread that pushed it.
    let fresh = tie(Some("acme/site"), None, &[1, 4]);
    assert!(pr_tie_matches(&fresh, repo, "feat/anything", &prior(Some(1), &thread_n(99))));
    assert!(!pr_tie_matches(&fresh, repo, "feat/anything", &prior(None, &step1)), "by its thread: never");
    assert!(!pr_tie_matches(&fresh, repo, "feat/anything", &prior(Some(7), &thread_n(99))));
    assert!(!pr_tie_matches(&fresh, repo, "feat/anything", &prior(None, &thread_n(99))));
    assert!(!pr_tie_matches(&fresh, "https://github.com/acme/other-repo", "feat/anything", &prior(Some(1), &step1)));
    // A PR thing with no repository: its items alone.
    let bare = tie(None, None, &[1, 4]);
    assert!(pr_tie_matches(&bare, repo, "feat/pr-1", &prior(Some(1), &step1)));
    assert!(!pr_tie_matches(&bare, repo, "feat/pr-1", &prior(None, &step1)));

    // A head is of its account's host (M3): the same path on another host
    // is another repository; the host however the origin is written.
    for same in ["https://GitHub.com/acme/site.git", "git@github.com:acme/site.git", "ssh://git@github.com:22/acme/site", "https://octo@github.com:443/acme/site/"] {
        assert!(pr_tie_matches(&headed, same, "feat/pr-1", &prior(None, &step1)), "{same}");
    }
    for elsewhere in ["https://gitlab.example.com/acme/site", "git@github.com.evil.example:acme/site.git", "https://github.co/acme/site"] {
        assert!(!pr_tie_matches(&headed, elsewhere, "feat/pr-1", &prior(None, &step1)), "{elsewhere}");
    }
    let on_gitlab = PrTie { host: Some("gitlab.example.com".into()), ..headed.clone() };
    assert!(!pr_tie_matches(&on_gitlab, repo, "feat/pr-1", &prior(None, &step1)));
    assert!(pr_tie_matches(&on_gitlab, "https://gitlab.example.com/acme/site", "feat/pr-1", &prior(None, &step1)));
    // A test's bare origin has no host to compare.
    assert!(pr_tie_matches(&on_gitlab, "/tmp/origins/acme/site.git", "feat/pr-1", &prior(None, &step1)));
}

#[test]
fn forge_hosts_compare_without_scheme_sign_in_or_port() {
    assert_eq!(forge_host("github.com").as_deref(), Some("github.com"));
    assert_eq!(forge_host(" https://Octo@Git.Example.com:8443/api/ ").as_deref(), Some("git.example.com"));
    assert_eq!(forge_host("github.com.").as_deref(), Some("github.com"));
    assert_eq!(forge_host("  "), None);
    assert_eq!(forge_host("https://"), None);
    assert!(host_matches("https://github.com/acme/site", "github.com"));
    assert!(!host_matches("https://github.com.evil.example/acme/site", "github.com"));
    assert!(!host_matches("https://evil.example/github.com/acme/site", "github.com"));
}

/// A fork's pull request (#44278 P2-3) ties no branch of the repository it
/// merges into, whatever its head is named; nor does one the forge has not
/// said of yet, or one read with an account unknown. Each head is of the
/// host its account is on (M3).
#[test]
fn a_fork_pull_request_ties_no_branch_of_the_base_repository_of_the_same_name() {
    let mut w = world();
    let project = world_project(&w);
    let base_id = file_for_agents(&mut w, None, "A stand-in", &[]);
    let base = w.store.find::<pill_proto::Item>(&base_id).unwrap().unwrap();
    use pill_proto::ItemState::Open;
    let items = vec![kin_item(&base, 1, None, Open, &[]), kin_item(&base, 4, None, Open, &[])];
    let s4 = [item_id(4).to_string()];
    let accounts = [test_account("github.com"), account_on("gac_01JD0000000000000000000002", "https://GitLab.Example.com:8443")];
    let ties = |links: &[pill_proto::PrLink]| pr_ties_of(&items, &project, &s4, &[], links, &[], &[], &accounts);
    let link = |n: u32, fork: Option<bool>| {
        let mut link = pr_link_of(n, &project, "acme/site", 1, Some(4), None, Some("feat/pr-1"), "open");
        link.fork = fork;
        link
    };
    assert_eq!(ties(&[link(1, Some(false))]), vec![tie(Some("acme/site"), Some("feat/pr-1"), &[])], "the base repository's own head");
    // An outside fork's head named as an internal branch: nothing, also
    // beside a link the forge has not said of.
    assert_eq!(ties(&[link(1, Some(true))]), Vec::new(), "a fork's head");
    assert_eq!(ties(&[link(1, None)]), Vec::new(), "not said yet");
    assert_eq!(ties(&[link(1, Some(true)), link(2, None)]), Vec::new());
    // Read with an account no longer known: nothing.
    let mut stranger = link(1, Some(false));
    stranger.git_account = "gac_01JD0000000000000000000099".parse().unwrap();
    assert_eq!(ties(&[stranger]), Vec::new(), "an account unknown");
    // The same `owner/name` and number on two hosts: a head each, of its
    // own host alone.
    let mut on_gitlab = link(2, Some(false));
    on_gitlab.git_account = "gac_01JD0000000000000000000002".parse().unwrap();
    on_gitlab.branch = Some("feat/lab".into());
    let both = ties(&[link(1, Some(false)), on_gitlab]);
    let hosted: Vec<(Option<&str>, Option<&str>)> = both.iter().map(|t| (t.host.as_deref(), t.branch.as_deref())).collect();
    assert_eq!(hosted, [(Some("github.com"), Some("feat/pr-1")), (Some("gitlab.example.com"), Some("feat/lab"))]);
    let prior = PushRecord {
        id: "ghp_1".into(),
        project: project.to_string(),
        thread: thread_n(81).to_string(),
        parent: None,
        item: None,
        handoff: "gho_1".into(),
        repo: "https://github.com/acme/site".into(),
        remote_ref: "refs/heads/feat/lab".into(),
        old: None,
        new: "1".repeat(40),
        at: 1,
        any_branch: Some(false),
        pusher_seen: true,
        item_seen: true,
    };
    assert!(!both.iter().any(|t| pr_tie_matches(t, "https://github.com/acme/site", "feat/lab", &prior)), "GitLab's head never GitHub's branch");
    assert!(both.iter().any(|t| pr_tie_matches(t, "https://gitlab.example.com/acme/site", "feat/lab", &prior)));
}

/// A pull request is its host, repository and number (#44278 M3, Review 1
/// P2-1): the same `owner/name` and number on two forges never join, by a
/// link or by a PR thing; one closed on one host never closes the other's,
/// while a closed link of an account unknown closes it on every host. A PR
/// thing keyed with no host (`owner/repo#1`) never joins a forge's head.
#[test]
fn the_same_path_and_number_on_two_forges_are_two_pull_requests() {
    let mut w = world();
    let project = world_project(&w);
    let base_id = file_for_agents(&mut w, None, "A stand-in", &[]);
    let base = w.store.find::<pill_proto::Item>(&base_id).unwrap().unwrap();
    use pill_proto::ItemState::{Closed, Open};
    // The caller's item (4), another line's open item (1), finished items
    // (2, 3).
    let items = vec![kin_item(&base, 1, None, Open, &[]), kin_item(&base, 2, None, Closed, &[]), kin_item(&base, 3, None, Closed, &[]), kin_item(&base, 4, None, Open, &[])];
    let s4 = [item_id(4).to_string()];
    let lab = "gac_01JD0000000000000000000002";
    let accounts = [test_account("github.com"), account_on(lab, "gitlab.example.com")];
    let ties = |links: &[pill_proto::PrLink], links_to: &[pill_proto::ItemThing], things: &[pill_proto::Thing]| pr_ties_of(&items, &project, &s4, &[], links, links_to, things, &accounts);
    let github = |n: u32, item: Option<u32>, state: &str| pr_link_of(n, &project, "acme/site", 1, item, None, Some("feat/pr-1"), state);
    let gitlab = |n: u32, item: Option<u32>, state: &str| {
        let mut link = pr_link_of(n, &project, "acme/site", 1, item, None, Some("feat/lab"), state);
        link.git_account = lab.parse().unwrap();
        link
    };
    let on = |host: &str, branch: Option<&str>, items: &[u32]| PrTie { host: Some(host.into()), ..tie(Some("acme/site"), branch, items) };
    let none: Vec<PrTie> = Vec::new();

    // Its own GitHub `#1`, another line's GitLab `!1` (thread-only too),
    // both read: GitHub's head alone.
    assert_eq!(ties(&[github(1, Some(4), "open"), gitlab(2, Some(1), "open")], &[], &[]), vec![on("github.com", Some("feat/pr-1"), &[])]);
    assert_eq!(ties(&[github(1, Some(4), "open"), gitlab(2, None, "open")], &[], &[]), vec![on("github.com", Some("feat/pr-1"), &[])]);
    assert_eq!(ties(&[gitlab(1, Some(4), "open"), github(2, Some(1), "open")], &[], &[]), vec![on("gitlab.example.com", Some("feat/lab"), &[])]);
    // Closed on one host: the other's stays open, both ways.
    assert_eq!(ties(&[github(1, Some(4), "open"), gitlab(2, Some(1), "closed")], &[], &[]), vec![on("github.com", Some("feat/pr-1"), &[])]);
    assert_eq!(ties(&[gitlab(1, Some(4), "open"), github(2, Some(1), "merged")], &[], &[]), vec![on("gitlab.example.com", Some("feat/lab"), &[])]);
    // A closed link of an account unknown: closed on every host.
    let mut unknown = github(3, Some(1), "closed");
    unknown.git_account = "gac_01JD0000000000000000000099".parse().unwrap();
    assert_eq!(ties(&[github(1, Some(4), "open"), unknown.clone()], &[], &[]), none, "an account unknown fails closed");
    // An open one of an account unknown: its head ties nothing.
    let mut unknown_open = github(4, Some(4), "open");
    unknown_open.git_account = "gac_01JD0000000000000000000099".parse().unwrap();
    assert_eq!(ties(&[unknown_open], &[], &[]), none);

    // A GitLab MR thing on its own item joins GitLab's head alone, never
    // GitHub's `#1`; a GitHub PR thing GitHub's alone.
    let lab_mr = thing_of(1, "mr", "gitlab.example.com/acme/site/-/merge_requests/1", Some("https://gitlab.example.com/acme/site/-/merge_requests/1"), Some("opened"));
    let hub_pr = thing_of(2, "pr", "github.com/acme/site/pull/1", Some("https://github.com/acme/site/pull/1"), Some("open"));
    let both = [github(1, Some(1), "open"), gitlab(2, Some(1), "open")];
    assert_eq!(ties(&both, &[item_thing(4, 1)], std::slice::from_ref(&lab_mr)), vec![on("gitlab.example.com", Some("feat/lab"), &[])]);
    assert_eq!(ties(&both, &[item_thing(4, 2)], std::slice::from_ref(&hub_pr)), vec![on("github.com", Some("feat/pr-1"), &[])]);
    // Its host's pull request closed: nothing, the other host's open one
    // never standing in; with no head read, the finished peers of its own
    // host's thing alone.
    assert_eq!(ties(&[github(1, Some(1), "open"), gitlab(2, Some(1), "closed")], &[item_thing(4, 1)], std::slice::from_ref(&lab_mr)), none);
    let peers = ties(&[], &[item_thing(4, 1), item_thing(2, 1), item_thing(3, 2)], &[lab_mr.clone(), hub_pr.clone()]);
    assert_eq!(peers, vec![on("gitlab.example.com", None, &[2])]);
    assert!(!pr_tie_matches(&peers[0], "https://github.com/acme/site", "feat/any", &push_for(2)), "a GitLab MR's peers never on GitHub");
    assert!(pr_tie_matches(&peers[0], "https://gitlab.example.com/acme/site", "feat/any", &push_for(2)));

    // A thing keyed with no host never joins a forge's head, read or not:
    // its finished peers alone, of a thing of the same key.
    for key in ["acme/site#1", "gl:acme/site!1", "gh:acme/site#1"] {
        let keyed = thing_of(5, "pr", key, None, Some("open"));
        assert_eq!(ties(&both, &[item_thing(4, 5)], std::slice::from_ref(&keyed)), none, "{key}: no head");
        let keyed_peers = ties(&both, &[item_thing(4, 5), item_thing(2, 5), item_thing(3, 2)], &[keyed.clone(), hub_pr.clone()]);
        assert_eq!(keyed_peers, vec![PrTie { host: None, ..tie(Some("acme/site"), None, &[2]) }], "{key}: its own peers, never the URL thing's");
        // Closed on any host: closed for it.
        assert_eq!(ties(&[gitlab(2, Some(1), "closed")], &[item_thing(4, 5), item_thing(2, 5)], std::slice::from_ref(&keyed)), none, "{key}: closed on GitLab");
    }
}

/// A fork's pull request the Hive linked to finished items (Review 1 m3):
/// their peer tie alone, never its head.
#[test]
fn a_fork_pull_request_with_a_hive_thing_ties_its_finished_peers_alone() {
    let mut w = world();
    let project = world_project(&w);
    let base_id = file_for_agents(&mut w, None, "A stand-in", &[]);
    let base = w.store.find::<pill_proto::Item>(&base_id).unwrap().unwrap();
    use pill_proto::ItemState::{Closed, Open};
    let items = vec![kin_item(&base, 2, None, Closed, &[]), kin_item(&base, 4, None, Open, &[])];
    let s4 = [item_id(4).to_string()];
    let accounts = [test_account("github.com")];
    let mut fork = pr_link_of(1, &project, "acme/site", 1, Some(2), None, Some("feat/pr-1"), "open");
    fork.fork = Some(true);
    let pr_thing = thing_of(1, "pr", "github.com/acme/site/pull/1", Some("https://github.com/acme/site/pull/1"), Some("open"));
    let ties = pr_ties_of(&items, &project, &s4, &[], std::slice::from_ref(&fork), &[item_thing(4, 1), item_thing(2, 1)], std::slice::from_ref(&pr_thing), &accounts);
    assert_eq!(ties, vec![tie(Some("acme/site"), None, &[2])]);
    assert!(ties.iter().all(|t| t.branch.is_none()), "never the fork's head");
    assert!(!pr_tie_matches(&ties[0], "https://github.com/acme/site", "feat/pr-1", &push_for(9)), "a push for another item on the fork's head name");
    assert!(pr_tie_matches(&ties[0], "https://github.com/acme/site", "feat/pr-1", &push_for(2)));
}

/// A push of `feat/x` to GitHub's `acme/site` for `item`.
fn push_for(item: u32) -> PushRecord {
    PushRecord {
        id: "ghp_1".into(),
        project: "prj_a".into(),
        thread: thread_n(81).to_string(),
        parent: None,
        item: Some(item_id(item).to_string()),
        handoff: "gho_1".into(),
        repo: "https://github.com/acme/site".into(),
        remote_ref: "refs/heads/feat/x".into(),
        old: None,
        new: "1".repeat(40),
        at: 1,
        any_branch: Some(false),
        pusher_seen: true,
        item_seen: true,
    }
}

#[test]
fn a_follow_up_moves_a_workers_branch_on_by_its_line_or_its_pull_request_and_never_past_a_wall() {
    let tmp = Tmp::new();
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let node = EngineNode { repos: HashMap::new(), dir: tmp.0.join("node"), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let origin = LocalOrigin(tmp.0.join("origin.git"));
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let (hive, step1, step4) = (thread_n(80), thread_n(81), thread_n(84));
    let (i1, i4) = (item_id(1).to_string(), item_id(4).to_string());
    let repo = "https://github.com/acme/site";
    let flow = |parent: Option<&ThreadId>, claimed: &[String], lineage: Lineage, capped: Option<&'static str>| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: step4.clone(),
        policy: PushPolicy::WipOnly,
        parent: parent.cloned(),
        claimed_items: claimed.to_vec(),
        own_claimed_items: Vec::new(),
        lineage,
        capped,
        now: 1,
        node: &node,
        remotes: &origin,
    };
    let prior = |branch: &str, thread: &ThreadId, item: Option<&str>, any_branch: Option<bool>| PushRecord {
        id: "ghp_1".into(),
        project: project.to_string(),
        thread: thread.to_string(),
        parent: Some(hive.to_string()),
        item: item.map(str::to_owned),
        handoff: "gho_1".into(),
        repo: repo.into(),
        remote_ref: format!("refs/heads/{branch}"),
        old: None,
        new: "1".repeat(40),
        at: 1,
        any_branch,
        pusher_seen: true,
        item_seen: true,
    };
    let at = |branch: &str| push_target(PushPolicy::WipOnly, branch).unwrap();
    let s4 = [i4.clone()];
    let pr = tie(Some("acme/site"), Some("feat/pr-1"), &[]);
    let line = |f: &Flow<'_>, branch: &str, prior: &PushRecord| line_of(f, repo, &at(branch), prior);
    let worker = |branch: &str| prior(branch, &step1, Some(&i1), Some(false));

    // A worker's PR branch: its pull request's follow-up, built on it alone.
    assert_eq!(line(&flow(None, &s4, tied_by(vec![pr.clone()]), None), "feat/pr-1", &worker("feat/pr-1")), Ok(Continuation::IfBuiltOn));
    assert_eq!(line(&flow(None, &s4, tied_by(vec![pr.clone()]), None), "feat/pr-1", &prior("feat/pr-1", &step1, None, Some(false))), Ok(Continuation::IfBuiltOn), "a push for no item");
    // A chain's follow-up: Step 1's item closed, waited on or of its outcome.
    let waits = Lineage { waited_on: vec![i1.clone()], ..Lineage::default() };
    let kin = Lineage { closed_kin: vec![i1.clone()], ..Lineage::default() };
    assert_eq!(line(&flow(None, &s4, waits.clone(), None), "feat/pr-1", &worker("feat/pr-1")), Ok(Continuation::IfBuiltOn));
    assert_eq!(line(&flow(None, &s4, kin, None), "feat/pr-1", &worker("feat/pr-1")), Ok(Continuation::IfBuiltOn));
    // Its own line: the thread that started it, a helper or handoff of the
    // pusher, its item held.
    assert_eq!(line(&flow(Some(&step1), &s4, Lineage::default(), None), "feat/pr-1", &worker("feat/pr-1")), Ok(Continuation::Yes));
    assert_eq!(line(&flow(None, &[], Lineage { parents: vec![step1.to_string()], ..Lineage::default() }, None), "feat/pr-1", &worker("feat/pr-1")), Ok(Continuation::Yes));
    assert_eq!(line(&flow(None, std::slice::from_ref(&i1), Lineage::default(), None), "feat/pr-1", &worker("feat/pr-1")), Ok(Continuation::Yes));
    // A wip/<slug> a worker pushed: its pull request's follow-up too.
    let wip_pr = tie(Some("acme/site"), Some("wip/pr-1"), &[]);
    assert_eq!(line(&flow(None, &s4, tied_by(vec![wip_pr.clone()]), None), "wip/pr-1", &worker("wip/pr-1")), Ok(Continuation::IfBuiltOn));
    // The Hive's PR thing, no head read: a push for a finished item it
    // ties, built on it; one for no item (its thread's) never.
    let thing_tie = tied_by(vec![tie(Some("acme/site"), None, &[1])]);
    assert_eq!(line(&flow(None, &s4, thing_tie.clone(), None), "feat/pr-1", &worker("feat/pr-1")), Ok(Continuation::IfBuiltOn));
    assert!(line(&flow(None, &s4, thing_tie, None), "feat/pr-1", &prior("feat/pr-1", &step1, None, Some(false))).unwrap_err().contains("another line of work"));

    // Never while the item that push was for is still owed by another line
    // (P2-1): the forge-read head neither, a wip/<slug> neither...
    let at_work = Lineage { pr_ties: vec![pr.clone(), wip_pr.clone(), tie(Some("acme/site"), None, &[1])], owed_other_items: vec![i1.clone()], ..Lineage::default() };
    let why = line(&flow(None, &s4, at_work.clone(), None), "feat/pr-1", &worker("feat/pr-1")).unwrap_err();
    assert!(why.contains("another line of work"), "Step 1's item owed: {why}");
    assert!(!why.contains("tie your item"), "a tie opens nothing while it is owed: {why}");
    assert_eq!(line(&flow(None, &s4, at_work.clone(), None), "wip/pr-1", &worker("wip/pr-1")), Ok(Continuation::No));
    // ...but its own line as ever: its item held, the thread that started it.
    assert_eq!(line(&flow(None, std::slice::from_ref(&i1), at_work.clone(), None), "feat/pr-1", &worker("feat/pr-1")), Ok(Continuation::Yes));
    assert_eq!(line(&flow(Some(&step1), &s4, at_work.clone(), None), "feat/pr-1", &worker("feat/pr-1")), Ok(Continuation::Yes));
    // Once it no longer is: built on it.
    let done = Lineage { owed_other_items: vec![item_id(7).to_string()], ..at_work.clone() };
    assert_eq!(line(&flow(None, &s4, done, None), "feat/pr-1", &worker("feat/pr-1")), Ok(Continuation::IfBuiltOn));
    // A push for no item: never while its thread holds other live work; a
    // push for a finished item, by its item alone, whatever its thread does
    // since.
    let busy = Lineage { active_other_threads: vec![step1.to_string()], ..tied_by(vec![pr.clone()]) };
    let why = line(&flow(None, &s4, busy.clone(), None), "feat/pr-1", &prior("feat/pr-1", &step1, None, Some(false))).unwrap_err();
    assert!(why.contains("another line of work"), "its thread at work: {why}");
    assert!(!why.contains("tie your item"), "a tie opens nothing while its thread is at work: {why}");
    assert_eq!(line(&flow(None, &s4, busy.clone(), None), "feat/pr-1", &worker("feat/pr-1")), Ok(Continuation::IfBuiltOn));
    // An empty item reads as none: by its thread alone (N4).
    let blank = prior("feat/pr-1", &step1, Some(""), Some(false));
    assert!(line(&flow(None, &s4, busy, None), "feat/pr-1", &blank).unwrap_err().contains("another line of work"), "an empty item, its thread at work");
    assert_eq!(line(&flow(None, &s4, tied_by(vec![pr.clone()]), None), "feat/pr-1", &blank), Ok(Continuation::IfBuiltOn), "an empty item, its thread idle");
    // A helper or handoff holding no claim, pushing for no item: never
    // while the worker that started it is at other work (N1)...
    let helper = thread_n(86);
    let helpers = PushRecord { thread: helper.to_string(), parent: Some(step1.to_string()), ..prior("feat/pr-1", &step1, None, Some(false)) };
    let starter_busy = Lineage { active_other_threads: vec![step1.to_string()], active_other_workers: vec![step1.to_string()], ..tied_by(vec![pr.clone()]) };
    let why = line(&flow(None, &s4, starter_busy.clone(), None), "feat/pr-1", &helpers).unwrap_err();
    assert!(why.contains("another line of work"), "its starter at work: {why}");
    // ...nor for a sibling: a handoff of that same busy worker, tied to the
    // pull request by an item of its own (R2-N1, kept tight)...
    let handoff_of_busy = Lineage { parents: vec![step1.to_string()], ..starter_busy.clone() };
    let why = line(&flow(None, &s4, handoff_of_busy, None), "feat/pr-1", &helpers).unwrap_err();
    assert!(why.contains("another line of work"), "a sibling, their starter at work: {why}");
    // ...by its direct starter alone: a helper's helper (its parent the
    // helper, holding no claim) is never walked up to the busy worker (M1).
    let grand = PushRecord { thread: thread_n(87).to_string(), parent: Some(helper.to_string()), ..helpers.clone() };
    assert_eq!(line(&flow(None, &s4, starter_busy, None), "feat/pr-1", &grand), Ok(Continuation::IfBuiltOn), "its direct starter idle");
    assert_eq!(line(&flow(None, &s4, tied_by(vec![pr.clone()]), None), "feat/pr-1", &helpers), Ok(Continuation::IfBuiltOn), "its starter idle");
    // ...nor a wip/<slug> of it...
    let helpers_wip = PushRecord { remote_ref: "refs/heads/wip/pr-1".into(), ..helpers.clone() };
    let starter_busy_wip = Lineage { active_other_threads: vec![step1.to_string()], active_other_workers: vec![step1.to_string()], ..tied_by(vec![wip_pr.clone()]) };
    assert_eq!(line(&flow(None, &s4, starter_busy_wip, None), "wip/pr-1", &helpers_wip), Ok(Continuation::No));
    // ...but a Hive that started it (at work, never a worker) never holds it so.
    let hive_helpers = PushRecord { parent: Some(hive.to_string()), ..helpers.clone() };
    let hive_busy = Lineage { active_other_threads: vec![hive.to_string()], ..tied_by(vec![pr.clone()]) };
    assert_eq!(line(&flow(None, &s4, hive_busy, None), "feat/pr-1", &hive_helpers), Ok(Continuation::IfBuiltOn), "a busy Hive started it");

    // An open sibling of its outcome, as the record reads it (M5): Step 1's
    // item (1) and Step 4's (4) under one outcome, Step 1's still open.
    let mut w = world();
    let world_prj = world_project(&w);
    let base_id = file_for_agents(&mut w, None, "A stand-in", &[]);
    let base = w.store.find::<pill_proto::Item>(&base_id).unwrap().unwrap();
    let siblings = |state: pill_proto::ItemState| vec![kin_item(&base, 1, Some(5), state, &[]), kin_item(&base, 4, Some(5), pill_proto::ItemState::Open, &[])];
    let open_sibling = lineage_of(&siblings(pill_proto::ItemState::Open), &world_prj, &s4, Vec::new());
    assert!(open_sibling.closed_kin.is_empty() && open_sibling.waited_on.is_empty(), "{open_sibling:?}");
    // Nothing ties it, or its tie is another branch's or repository's.
    for (what, lineage) in [
        ("nothing", Lineage::default()),
        ("another branch", tied_by(vec![tie(Some("acme/site"), Some("feat/other"), &[])])),
        ("another repository", tied_by(vec![tie(Some("acme/other-repo"), Some("feat/pr-1"), &[])])),
        ("the same path on another host", tied_by(vec![PrTie { host: Some("gitlab.example.com".into()), ..tie(Some("acme/site"), Some("feat/pr-1"), &[]) }])),
        ("an unrelated item", tied_by(vec![tie(Some("acme/site"), None, &[4, 7])])),
        ("an open sibling of its outcome", open_sibling),
    ] {
        let why = line(&flow(None, &s4, lineage.clone(), None), "feat/pr-1", &worker("feat/pr-1")).unwrap_err();
        assert!(why.contains("another line of work"), "{what}: {why}");
        assert!(why.ends_with("or have the Hive push it (or tie your item to its pull request)"), "{what}: a tie would open it: {why}");
        assert_eq!(line(&flow(None, &s4, lineage, None), "wip/pr-1", &worker("wip/pr-1")), Ok(Continuation::No), "{what} on a wip/<slug>");
    }
    // That sibling closed: its follow-up under the outcome, built on it.
    let closed_sibling = lineage_of(&siblings(pill_proto::ItemState::Closed), &world_prj, &s4, Vec::new());
    assert_eq!(closed_sibling.closed_kin, std::slice::from_ref(&i1));
    assert_eq!(line(&flow(None, &s4, closed_sibling, None), "feat/pr-1", &worker("feat/pr-1")), Ok(Continuation::IfBuiltOn));

    // Every wall holds, whatever ties the caller: the Hive's push...
    let everything = Lineage { parents: vec![hive.to_string(), step1.to_string()], waited_on: vec![i1.clone()], closed_kin: vec![i1.clone()], pr_ties: vec![pr.clone(), wip_pr.clone()], ..Lineage::default() };
    let hives = prior("feat/pr-1", &hive, Some(&i1), Some(true));
    for parent in [None, Some(&hive)] {
        let why = line(&flow(parent, &s4, everything.clone(), None), "feat/pr-1", &hives).unwrap_err();
        assert!(why.contains("as the Hive") && why.contains("only the Hive"), "{why}");
    }
    let why = line(&flow(None, &s4, everything.clone(), Some(ROUTINE_CAP)), "feat/pr-1", &hives).unwrap_err();
    assert!(why.contains("as the Hive") && why.contains(ROUTINE_CAP), "a capped Hive's refusal says why: {why}");
    // ...a Hive's wip/<slug> is never a PR tie's (its own line's alone)...
    let hive_wip = prior("wip/pr-1", &hive, Some(&i1), Some(true));
    assert_eq!(line(&flow(None, &s4, tied_by(vec![wip_pr]), None), "wip/pr-1", &hive_wip), Ok(Continuation::No));
    // ...and a push from before the ledger kept who pushed: its own thread's alone.
    let legacy = prior("feat/pr-1", &step1, Some(&i1), None);
    let why = line(&flow(None, &s4, everything.clone(), None), "feat/pr-1", &legacy).unwrap_err();
    assert!(why.contains("another line of work"), "{why}");
    assert!(why.ends_with("or have the Hive push it"), "no tie opens it, so none is named: {why}");
    // A wip/<slug> refused outright names the tie on the same terms: a
    // worker's push alone.
    for (pushed_by, tie_named) in [(Some(false), true), (Some(true), false), (None, false)] {
        let why = owned(&flow(None, &s4, Lineage::default(), None), repo, &at("wip/pr-1"), Some(&prior("wip/pr-1", &step1, Some(&i1), pushed_by))).unwrap_err();
        assert!(why.contains("another line of work"), "{pushed_by:?}: {why}");
        assert_eq!(why.contains("tie your item"), tie_named, "{pushed_by:?}: {why}");
    }
    let mine = prior("feat/pr-1", &step4, None, None);
    assert_eq!(line(&flow(None, &s4, Lineage::default(), None), "feat/pr-1", &mine), Ok(Continuation::Yes));
}

/// P2-2: a Hive capped by a routine to wip and its own branches never gains
/// a worker's non-wip branch for having started it (`prior.parent`), while
/// its own ties and a `wip/<slug>` are as they were; a push it made capped
/// (`Some(false)`, never a person's branch replaced) is followed by the
/// threads it started, as a worker's is, while an uncapped one
/// (`Some(true)`) never is.
#[test]
fn a_routine_capped_hive_never_gains_a_workers_branch_for_starting_it_and_its_own_capped_push_is_its_starteds() {
    let tmp = Tmp::new();
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let node = EngineNode { repos: HashMap::new(), dir: tmp.0.join("node"), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let origin = LocalOrigin(tmp.0.join("origin.git"));
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let (hive, step1, helper, stranger) = (thread_n(80), thread_n(81), thread_n(86), thread_n(87));
    let i1 = item_id(1).to_string();
    let repo = "https://github.com/acme/site";
    let flow = |thread: &ThreadId, parent: Option<&ThreadId>, claimed: &[String], lineage: Lineage, capped: Option<&'static str>| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: thread.clone(),
        policy: PushPolicy::WipOnly,
        parent: parent.cloned(),
        claimed_items: claimed.to_vec(),
        own_claimed_items: Vec::new(),
        lineage,
        capped,
        now: 1,
        node: &node,
        remotes: &origin,
    };
    let prior = |branch: &str, thread: &ThreadId, parent: Option<&ThreadId>, item: Option<&str>| PushRecord {
        id: "ghp_1".into(),
        project: project.to_string(),
        thread: thread.to_string(),
        parent: parent.map(ThreadId::to_string),
        item: item.map(str::to_owned),
        handoff: "gho_1".into(),
        repo: repo.into(),
        remote_ref: format!("refs/heads/{branch}"),
        old: None,
        new: "1".repeat(40),
        at: 1,
        any_branch: Some(false),
        pusher_seen: true,
        item_seen: true,
    };
    let line = |f: &Flow<'_>, branch: &str, prior: &PushRecord| line_of(f, repo, &push_target(PushPolicy::WipOnly, branch).unwrap(), prior);
    let capped = Some(ROUTINE_CAP);

    // (a) Step 1's push, the Hive having started it: a capped Hive is
    // refused its feat/* (a push, a replace and a deletion all stand on
    // this), and told why.
    let step1s = |branch: &str| prior(branch, &step1, Some(&hive), Some(&i1));
    let why = line(&flow(&hive, None, &[], Lineage::default(), capped), "feat/x", &step1s("feat/x")).unwrap_err();
    assert!(why.contains("another line of work") && why.contains(ROUTINE_CAP), "{why}");
    // Its own ties count as ever: Step 1's item held, or a helper of it.
    assert_eq!(line(&flow(&hive, None, std::slice::from_ref(&i1), Lineage::default(), capped), "feat/x", &step1s("feat/x")), Ok(Continuation::Yes));
    assert_eq!(line(&flow(&hive, None, &[], Lineage { parents: vec![step1.to_string()], ..Lineage::default() }, capped), "feat/x", &step1s("feat/x")), Ok(Continuation::Yes));
    // A wip/<slug>: as before, the thread that started it.
    assert_eq!(line(&flow(&hive, None, &[], Lineage::default(), capped), "wip/x", &step1s("wip/x")), Ok(Continuation::Yes));
    // A worker (never capped) that started a helper: its line, as before.
    assert_eq!(line(&flow(&hive, None, &[], Lineage::default(), None), "feat/x", &step1s("feat/x")), Ok(Continuation::Yes));

    // (b) A push the capped Hive made itself, recorded Some(false): the
    // threads it started follow it (by origin, or as its helper or
    // handoff), and it its own; a thread it did not start never.
    let hives = prior("feat/h", &hive, None, None);
    assert_eq!(line(&flow(&helper, Some(&hive), &[], Lineage::default(), None), "feat/h", &hives), Ok(Continuation::Yes), "started by it");
    assert_eq!(line(&flow(&helper, None, &[], Lineage { parents: vec![hive.to_string()], ..Lineage::default() }, None), "feat/h", &hives), Ok(Continuation::Yes), "its helper");
    assert_eq!(line(&flow(&hive, None, &[], Lineage::default(), capped), "feat/h", &hives), Ok(Continuation::Yes), "its own");
    assert!(line(&flow(&stranger, None, &[], Lineage::default(), None), "feat/h", &hives).unwrap_err().contains("another line of work"));
    // The same push made uncapped (Some(true)): never, the threads it started neither.
    let uncapped = PushRecord { any_branch: Some(true), ..hives.clone() };
    for (what, f) in [("started by it", flow(&helper, Some(&hive), &[], Lineage::default(), None)), ("its helper", flow(&helper, None, &[], Lineage { parents: vec![hive.to_string()], ..Lineage::default() }, None))] {
        assert!(line(&f, "feat/h", &uncapped).unwrap_err().contains("as the Hive"), "{what}");
    }
}

/// The record's ties of a fix round to Step 1's pull request: its own
/// claimed item's PR thing to Step 1's PrLink, its forge-read head branch
/// alone; nothing once merged; never another project's link, nor one the
/// thread may not see (its Git account kept from its project).
#[test]
fn the_record_ties_a_fix_rounds_item_to_step_ones_open_pull_request_as_its_thread_sees_it() {
    use pill_proto::command::{GitAccountAdd, PrChecked, ReachSet};
    let mut w = world();
    let step1 = w.workhorse.clone();
    let step4 = hub_started(&mut w, "Step 4", None);
    let s1 = file_for_agents(&mut w, None, "Step 1: build it", &[]);
    let s4 = file_for_agents(&mut w, None, "Step 4: fix it", &[]);
    record_command(&mut w, "item.claim", json!({ "item": s1, "thread": step1, "lease": 3_600_000 }));
    record_command(&mut w, "item.claim", json!({ "item": s4, "thread": step4, "lease": 3_600_000 }));
    let me = w.me.clone();
    let add = GitAccountAdd {
        id: None,
        forge: pill_proto::Forge::Github,
        host: String::new(),
        base_url: None,
        login: "acme".into(),
        sign_in: pill_proto::GitSignIn::App { secret_ref: "git/acme".into(), how: pill_proto::GitAuth::Token },
        token: None,
    };
    let account = match w.apply(me.clone(), pill_proto::Command::GitAccountAdd(add)) {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let link = match record_command(&mut w, "pr.link", json!({ "repo": "acme/site", "number": 7, "git_account": account, "item": s1 })) {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let checked = |w: &mut World, state: pill_proto::PrState, branch: Option<&str>| {
        let checked = PrChecked { pr_link: link.parse().unwrap(), state, title: None, url: None, branch: branch.map(str::to_owned), fork: Some(false), checks: Vec::new(), reviews: Vec::new() };
        w.apply(Actor::Hub, pill_proto::Command::HubPrChecked(checked));
    };
    let thing = match record_command(&mut w, "thing.upsert", json!({ "key": "https://github.com/acme/site/pull/7", "kind": "pr", "url": "https://github.com/acme/site/pull/7", "state": "open" })) {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    record_command(&mut w, "thing.link", json!({ "item": s4, "thing": thing }));
    let ties = |w: &World| caller_of(w, &step4, true).lineage.pr_ties;
    let headed = || vec![PrTie { host: Some("github.com".into()), repo: Some("acme/site".into()), branch: Some("feat/pr-7".into()), items: Vec::new() }];

    // Its head not read yet (a PrLink's say alone): nothing (P1-1).
    assert_eq!(ties(&w), Vec::new());
    // Step 1's open item, its live claim: another line's work.
    let step4s = caller_of(&w, &step4, true).lineage;
    assert_eq!((step4s.owed_other_items, step4s.active_other_threads), (vec![s1.clone()], vec![step1.to_string()]));
    // Read for a push or a deletion alone.
    assert_eq!(caller_of(&w, &step4, false).lineage, Lineage::default());
    // The forge reads its head as a fork's (an outside fork whose branch
    // is named as an internal one): nothing (#44278 P2-3); then as the
    // base repository's own: that branch alone.
    let said_fork = |w: &mut World, fork: bool| {
        let checked = PrChecked { pr_link: link.parse().unwrap(), state: pill_proto::PrState::Open, title: None, url: None, branch: Some("feat/pr-7".into()), fork: Some(fork), checks: Vec::new(), reviews: Vec::new() };
        w.apply(Actor::Hub, pill_proto::Command::HubPrChecked(checked));
    };
    said_fork(&mut w, true);
    assert_eq!(ties(&w), Vec::new(), "a fork's head");
    let held = w.store.find::<pill_proto::PrLink>(&link).unwrap().unwrap();
    assert_eq!((held.branch.as_deref(), held.fork), (Some("feat/pr-7"), Some(true)));
    said_fork(&mut w, false);
    assert_eq!(ties(&w), headed());
    checked(&mut w, pill_proto::PrState::Open, Some("feat/pr-7"));
    assert_eq!(ties(&w), headed());
    // Step 1 is tied back to Step 4's PR the same way (its own PrLink),
    // Step 4's item another line's work to it.
    let back = caller_of(&w, &step1, true).lineage;
    assert_eq!((back.pr_ties, back.owed_other_items, back.active_other_threads), (headed(), vec![s4.clone()], vec![step4.to_string()]));
    // A helper of Step 4 holding nothing: no tie of its own (Step 4's
    // starter lineage covers it as its line instead).
    let helper = hub_started(&mut w, "Step 4's helper", Some((&step4, pill_proto::ParentAs::Helper)));
    assert!(caller_of(&w, &helper, true).lineage.pr_ties.is_empty());
    // Merged, or closed: nothing, the PR thing on Step 4's item too.
    for state in [pill_proto::PrState::Merged, pill_proto::PrState::Closed] {
        checked(&mut w, state, Some("feat/pr-7"));
        assert_eq!(ties(&w), Vec::new(), "{state:?}");
    }
    checked(&mut w, pill_proto::PrState::Open, Some("feat/pr-7"));
    assert_eq!(ties(&w).len(), 1);

    // Another project's link to the same pull request, its head another
    // branch: never Step 4's.
    let elsewhere = match record_command(&mut w, "project.create", json!({ "name": "Elsewhere" })) {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let theirs = filed(&mut w, json!({ "title": "Their work", "project": elsewhere, "holder": { "kind": "agent" }, "auto_dispatch": false }));
    let their_link = match record_command(&mut w, "pr.link", json!({ "repo": "acme/site", "number": 7, "git_account": account, "item": theirs })) {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let checked_theirs = PrChecked { pr_link: their_link.parse().unwrap(), state: pill_proto::PrState::Open, title: None, url: None, branch: Some("feat/evil".into()), fork: Some(false), checks: Vec::new(), reviews: Vec::new() };
    w.apply(Actor::Hub, pill_proto::Command::HubPrChecked(checked_theirs));
    let now = ties(&w);
    assert_eq!(now.iter().map(|t| t.branch.clone()).collect::<Vec<_>>(), [Some("feat/pr-7".to_owned())], "{now:?}");
    assert!(!now[0].items.contains(&theirs));

    // Its Git account kept to a sealed compartment (the other project's):
    // Step 1's link is no longer one Step 4 sees (`pr_links_seen_by`), so
    // its head ties nothing; the PR thing on its own item alone ties
    // nothing either.
    let sealed = match record_command(&mut w, "compartment.create", json!({ "name": "A client", "sealed": true })) {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let moved = record_command(&mut w, "project.set_compartment", json!({ "project": elsewhere, "compartment": sealed }));
    let reach = pill_proto::Reach { projects: pill_proto::ProjectReach::Compartments { compartments: vec![sealed.parse().unwrap()] }, ..pill_proto::Reach::nowhere() };
    let narrowed = w.apply(me, pill_proto::Command::ReachSet(ReachSet { inherit: false, target: pill_proto::ReachTarget::GitAccount { git_account: account.parse().unwrap() }, reach: Some(reach), force: true }));
    let seen = w.store.pr_links_seen_by(&step4, w.store.all::<pill_proto::PrLink>().unwrap(), w.now).unwrap();
    assert!(seen.is_empty(), "kept behind the wall: {seen:?} ({moved:?}, {narrowed:?})");
    assert_eq!(ties(&w), Vec::new());
    // The Hive links Step 1's item to the same PR thing: nothing while it
    // is open; once closed, it alone (the Hive's PR thing, no head read).
    record_command(&mut w, "thing.link", json!({ "item": s1, "thing": thing }));
    assert_eq!(ties(&w), Vec::new(), "Step 1 open");
    close(&mut w, &s1);
    assert_eq!(ties(&w), vec![PrTie { host: Some("github.com".into()), repo: Some("acme/site".into()), branch: None, items: vec![s1.clone()] }]);
    let step4s = caller_of(&w, &step4, true).lineage;
    assert!(step4s.owed_other_items.is_empty() && step4s.active_other_threads.is_empty(), "{step4s:?}");

    // At other work again: Step 1 (a worker) and the Hive each hold a live
    // claim. Both are at work; Step 1 alone is a worker whose helpers'
    // pushes for no item stay walled (N1), never the Hive's.
    let (hive, s7, s8) = (w.hive.clone(), file_for_agents(&mut w, None, "Step 1's next", &[]), file_for_agents(&mut w, None, "The Hive's own", &[]));
    record_command(&mut w, "item.claim", json!({ "item": s7, "thread": step1, "lease": 3_600_000 }));
    record_command(&mut w, "item.claim", json!({ "item": s8, "thread": hive, "lease": 3_600_000 }));
    let step4s = caller_of(&w, &step4, true).lineage;
    let mut at_work = vec![step1.to_string(), hive.to_string()];
    at_work.sort();
    assert_eq!((step4s.active_other_threads, step4s.active_other_workers), (at_work, vec![step1.to_string()]));

    // A hub-started handoff of Step 1, tied to the same PR thing by an item
    // of its own: Step 1 is its starter (`parents`) and still at other
    // work, so it reads Step 1 as a busy worker too (R2-N1, kept tight).
    let handoff = hub_started(&mut w, "Step 1's handoff", Some((&step1, pill_proto::ParentAs::Handoff)));
    let s9 = file_for_agents(&mut w, None, "The handoff's own", &[]);
    record_command(&mut w, "item.claim", json!({ "item": s9, "thread": handoff, "lease": 3_600_000 }));
    record_command(&mut w, "thing.link", json!({ "item": s9, "thing": thing }));
    let handoffs = caller_of(&w, &handoff, true).lineage;
    assert!(!handoffs.pr_ties.is_empty(), "{handoffs:?}");
    assert!(handoffs.parents.contains(&step1.to_string()), "{handoffs:?}");
    assert!(handoffs.active_other_workers.contains(&step1.to_string()), "{handoffs:?}");
}

/// The other work a worker has no say over, as the record has it: items
/// still owed it (or the thread that started it) does not hold, closed
/// ones never; the threads holding another's live claim, its lease run
/// out never, itself never. A caller that may push any branch reads no
/// line of work (M4), only the threads that started it.
#[test]
fn the_record_reads_the_other_work_a_worker_has_no_say_over_and_none_for_any_branch() {
    let mut w = world();
    let project = world_project(&w);
    let outcome = match record_command(&mut w, "outcome.create", json!({ "project": project, "title": "Search route" })) {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let (step4, other_worker, workhorse_role) = (w.workhorse.clone(), hub_started(&mut w, "Another worker", None), w.workhorse_role.clone());
    let mine = file_for_agents(&mut w, Some(&outcome), "Step 4", &[]);
    let theirs = file_for_agents(&mut w, Some(&outcome), "Another line's", &[]);
    let lapsed = file_for_agents(&mut w, Some(&outcome), "Its lease run out", &[]);
    let unclaimed = file_for_agents(&mut w, Some(&outcome), "No one's yet", &[]);
    let done = file_for_agents(&mut w, Some(&outcome), "Done", &[]);
    record_command(&mut w, "item.claim", json!({ "item": mine, "thread": step4, "lease": 3_600_000 }));
    record_command(&mut w, "item.claim", json!({ "item": theirs, "thread": other_worker, "lease": 3_600_000 }));
    record_command(&mut w, "item.claim", json!({ "item": lapsed, "thread": other_worker, "lease": 60_000 }));
    close(&mut w, &done);
    let later = w.now + 120_000;
    let lineage_at = |w: &World, thread: &ThreadId, now: i64| caller_from_store(&w.store, thread, now, true).unwrap().unwrap();

    let step4s = lineage_at(&w, &step4, later);
    assert_eq!(step4s.policy, PushPolicy::WipOnly);
    let mut owed = vec![theirs.clone(), lapsed.clone(), unclaimed.clone()];
    owed.sort();
    assert_eq!(step4s.lineage.owed_other_items, owed, "still owed, held, lapsed or no one's; never its own, never closed");
    assert_eq!(step4s.lineage.active_other_threads, [other_worker.to_string()]);
    assert_eq!(step4s.lineage.closed_kin, std::slice::from_ref(&done));
    // Its lease not run out yet: the same thread, once.
    assert_eq!(lineage_at(&w, &step4, w.now).lineage.active_other_threads, [other_worker.to_string()]);
    // A helper it started: its starter's items are its own to say, never
    // another's work.
    let child = w.helper_of(&step4, &workhorse_role);
    let childs = lineage_at(&w, &child, later).lineage;
    assert!(!childs.owed_other_items.contains(&mine), "{childs:?}");
    assert!(!childs.active_other_threads.contains(&step4.to_string()), "{childs:?}");
    // The other worker: Step 4's item, Step 4's thread; never itself.
    let others = lineage_at(&w, &other_worker, w.now).lineage;
    assert!(others.owed_other_items.contains(&mine) && !others.owed_other_items.contains(&theirs), "{others:?}");
    assert_eq!(others.active_other_threads, [step4.to_string()]);

    // The Hive (any branch) holding an item of the outcome: none of it read.
    let (hive, hive_role) = (w.hive.clone(), w.hive_role.clone());
    record_command(&mut w, "item.claim", json!({ "item": unclaimed, "thread": hive, "lease": 3_600_000 }));
    let hives = caller_of(&w, &hive, true);
    assert_eq!(hives.policy, PushPolicy::AnyBranch);
    assert_eq!(hives.lineage, Lineage { parents: hives.lineage.parents.clone(), ..Lineage::default() }, "no line of work read");
    // A Hive's helper: the thread that started it kept, as its pushes record it.
    let hive_helper = w.helper_of(&hive, &hive_role);
    let helpers = caller_of(&w, &hive_helper, true);
    assert_eq!(helpers.policy, PushPolicy::AnyBranch);
    assert_eq!(helpers.lineage, Lineage { parents: vec![hive.to_string()], ..Lineage::default() });

    // A thread whose only claim lapsed: at other work while its lease runs,
    // never once it ran out (N4), though its item is still owed.
    let idle = hub_started(&mut w, "A worker gone quiet", None);
    let quiet = file_for_agents(&mut w, Some(&outcome), "Its only claim lapses", &[]);
    record_command(&mut w, "item.claim", json!({ "item": quiet, "thread": idle, "lease": 60_000 }));
    assert!(lineage_at(&w, &step4, w.now).lineage.active_other_threads.contains(&idle.to_string()), "its lease not run out yet");
    let step4s = lineage_at(&w, &step4, later).lineage;
    assert!(!step4s.active_other_threads.contains(&idle.to_string()), "{step4s:?}");
    assert!(step4s.owed_other_items.contains(&quiet), "{step4s:?}");
}

/// origin at B0 as `<tmp>/acme/site.git` (so a handoff of it is of
/// `acme/site`), a person's `fix/ext` on it, and a depth-1 checkout on
/// `feat/pr-1`: (bare, dev, checkout, B0, E1).
fn pr_world(tmp: &Tmp) -> (PathBuf, PathBuf, PathBuf, String, String) {
    let work = tmp.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(tmp.0.join("acme")).unwrap();
    let bare = tmp.0.join("acme").join("site.git");
    init_bare(&bare);
    let dev = tmp.0.join("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    let b0 = commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    sh(&dev, &["checkout", "-q", "-b", "fix/ext"]);
    let e1 = commit(&dev, "e.txt", "e\n", "E1");
    sh(&dev, &["push", "-q", "origin", "fix/ext"]);
    sh(&dev, &["checkout", "-q", "main"]);
    let a = work.join("a");
    sh(&work, &["clone", "-q", "--depth=1", &file_url(&bare), a.to_str().unwrap()]);
    sh(&a, &["checkout", "-q", "-b", "feat/pr-1"]);
    (bare, dev, a, b0, e1)
}

/// Step 1 pushes `feat/pr-1` for its item; Step 4, holding a separate item
/// tied to the same open pull request, moves it on with a commit built on
/// it and replaces it leased at Step 1's push in full; Step 1 (tied back)
/// moves Step 4's push on; and a deletion by a follow-up names the last
/// push's commit. Nothing tied, another branch's or repository's tie, or a
/// commit not built on the last push: refused, origin and the ledger as
/// they were.
#[tokio::test]
async fn a_fix_round_tied_to_step_ones_pull_request_moves_its_branch_on_built_on_it_and_replaces_it_leased_at_it() {
    let tmp = Tmp::new();
    let (bare, _dev, a, b0, _e1) = pr_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let forked_repo = tmp.0.join("work").join("b");
    sh(&tmp.0.join("work"), &["clone", "-q", "--depth=1", &file_url(&bare), forked_repo.to_str().unwrap()]);
    sh(&forked_repo, &["checkout", "-q", "-b", "feat/pr-1"]);
    let d1 = commit(&forked_repo, "y.txt", "y\n", "D1");
    let (step1, step4, stranger, forked) = (thread_n(81), thread_n(84), thread_n(87), thread_n(88));
    let mut repos: HashMap<ThreadId, PathBuf> = [&step1, &step4, &stranger].into_iter().map(|t| (t.clone(), a.clone())).collect();
    repos.insert(forked.clone(), forked_repo.clone());
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let (i1, i4, i6) = (item_id(1).to_string(), item_id(4).to_string(), item_id(6).to_string());
    let flow = |thread: &ThreadId, claimed: &[String], lineage: Lineage, now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: thread.clone(),
        policy: PushPolicy::WipOnly,
        parent: None,
        claimed_items: claimed.to_vec(),
        own_claimed_items: Vec::new(),
        lineage,
        capped: None,
        now,
        node: &node,
        remotes: &origin,
    };
    let pr = tied_by(vec![tie(Some("acme/site"), Some("feat/pr-1"), &[])]);
    let (s1, s4, s6) = ([i1.clone()], [i4.clone()], [i6.clone()]);
    let to = |handoff: &str| json!({ "handoff": handoff, "remote_branch": "feat/pr-1" });
    let leased = |handoff: &str, lease: &str| json!({ "handoff": handoff, "remote_branch": "feat/pr-1", "force_with_lease": lease });
    let tip = || on_origin(&bare, "feat/pr-1");

    // Step 1 makes feat/pr-1 for its item.
    publish_with(&flow(&step1, &s1, Lineage::default(), 1), &json!({}), "gho_1".into()).await.unwrap();
    push_with(&flow(&step1, &s1, Lineage::default(), 2), &to("gho_1"), "ghp_1".into()).await.unwrap();
    assert_eq!(tip().as_deref(), Some(c1.as_str()));
    let repo = store.list(project.as_str(), &Filter { limit: 1, ..Filter::default() }, 100).unwrap()[0].repo.clone();
    assert!(repo.ends_with("/acme/site"), "{repo}");
    let ledger = || store.last_push(project.as_str(), &repo, "refs/heads/feat/pr-1").unwrap().unwrap();
    assert_eq!((ledger().item.as_deref(), ledger().any_branch), (Some(i1.as_str()), Some(false)));

    // Step 4 builds C2 on it, for its own item.
    let c2 = commit(&a, "x.txt", "x\ny\n", "C2");
    publish_with(&flow(&step4, &s4, Lineage::default(), 3), &json!({}), "gho_2".into()).await.unwrap();
    // Untied, or tied to another branch or repository: refused.
    for (what, lineage) in [
        ("untied", Lineage::default()),
        ("another branch", tied_by(vec![tie(Some("acme/site"), Some("feat/other"), &[])])),
        ("another repository", tied_by(vec![tie(Some("acme/other-repo"), Some("feat/pr-1"), &[])])),
    ] {
        let why = push_with(&flow(&step4, &s4, lineage.clone(), 4), &to("gho_2"), "ghp_n".into()).await.unwrap_err();
        assert!(why.contains("another line of work"), "{what}: {why}");
        let why = push_with(&flow(&step4, &s4, lineage, 4), &leased("gho_2", &c1), "ghp_n".into()).await.unwrap_err();
        assert!(why.contains("another line of work"), "{what}, replaced: {why}");
    }
    let why = push_with(&flow(&stranger, &[], Lineage::default(), 4), &to("gho_2"), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "{why}");
    assert_eq!(tip().as_deref(), Some(c1.as_str()), "origin as it was");

    // While Step 1's item is open and its claim live, as the record reads
    // it: Step 4's own unread `pr_link`s naming Step 1's item or thread tie
    // nothing (P1-1), and the forge-read head is walled off by Step 1's
    // owed item (P2-1). A fast-forward, a replace at Step 1's push and a
    // deletion leased at it: all refused, origin and the ledger as they were.
    let (owed, threads, self_said, headed) = {
        let mut w = world();
        let wp = world_project(&w);
        let base_id = file_for_agents(&mut w, None, "A stand-in", &[]);
        let base = w.store.find::<pill_proto::Item>(&base_id).unwrap().unwrap();
        let held = |n: u32, thread: &ThreadId| {
            let mut item = kin_item(&base, n, None, pill_proto::ItemState::Open, &[]);
            item.claim = Some(pill_proto::Claim::new(thread.clone(), 100, 1, 1));
            item
        };
        let items = vec![held(1, &step1), held(4, &step4)];
        let (owed, threads) = other_work(&items, &wp, &step4, &s4, 4);
        let unread = |n: u32, item: u32, thread: Option<&ThreadId>| pr_link_of(n, &wp, "acme/site", 999_999, Some(item), thread, None, "open");
        let accounts = [test_account("github.com")];
        let self_said = pr_ties_of(&items, &wp, &s4, &[], &[unread(10, 4, None), unread(11, 1, Some(&step1))], &[], &[], &accounts);
        let headed = pr_ties_of(&items, &wp, &s4, &[], &[pr_link_of(12, &wp, "acme/site", 1, Some(1), Some(&step1), Some("feat/pr-1"), "open"), pr_link_of(13, &wp, "acme/site", 1, Some(4), None, None, "open")], &[], &[], &accounts);
        (owed, threads, self_said, headed)
    };
    assert_eq!((owed.as_slice(), threads.as_slice()), (std::slice::from_ref(&i1), [step1.to_string()].as_slice()));
    assert_eq!(self_said, Vec::new(), "a worker's own say ties nothing");
    assert_eq!(headed, vec![tie(Some("acme/site"), Some("feat/pr-1"), &[])]);
    for (what, pr_ties) in [("its own pr_link", self_said), ("the forge-read head", headed)] {
        let lineage = Lineage { pr_ties, owed_other_items: owed.clone(), active_other_threads: threads.clone(), ..Lineage::default() };
        let why = push_with(&flow(&step4, &s4, lineage.clone(), 4), &to("gho_2"), "ghp_n".into()).await.unwrap_err();
        assert!(why.contains("another line of work"), "{what}, a fast-forward: {why}");
        let why = push_with(&flow(&step4, &s4, lineage.clone(), 4), &leased("gho_2", &c1), "ghp_n".into()).await.unwrap_err();
        assert!(why.contains("another line of work"), "{what}, replaced at Step 1's push: {why}");
        let why = delete_with(&flow(&step4, &s4, lineage, 4), &json!({ "remote_branch": "feat/pr-1", "expected_sha": c1 }), "ghd_n".into()).await.unwrap_err();
        assert!(why.contains("another line of work"), "{what}, deleted at Step 1's push: {why}");
    }
    assert_eq!((tip().as_deref(), ledger().id.as_str()), (Some(c1.as_str()), "ghp_1"), "origin and the ledger as they were");

    // Step 1's item closed (no longer owed): tied to its pull request, moved
    // on, a fast-forward built on Step 1's push.
    let moved = push_with(&flow(&step4, &s4, pr.clone(), 5), &to("gho_2"), "ghp_2".into()).await.unwrap();
    assert_eq!((moved["old"].as_str(), moved["new"].as_str(), moved["forced"].as_bool()), (Some(c1.as_str()), Some(c2.as_str()), Some(false)));
    assert_eq!((ledger().thread.as_str(), ledger().item.as_deref(), ledger().any_branch), (step4.as_str(), Some(i4.as_str()), Some(false)), "stamped with its own item");

    // Step 1, tied back to the same pull request, moves Step 4's push on.
    // (`pr` here names no other work: with the real record, Step 4's item
    // must be no longer owed too, its push being for it, so Step 1's tie
    // opens it only once Step 4's item closed: `owed_other_items`.)
    let c3 = commit(&a, "x.txt", "x\ny\nz\n", "C3");
    publish_with(&flow(&step1, &s1, Lineage::default(), 6), &json!({}), "gho_3".into()).await.unwrap();
    let why = push_with(&flow(&step1, &s1, Lineage::default(), 7), &to("gho_3"), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "untied: {why}");
    push_with(&flow(&step1, &s1, pr.clone(), 8), &to("gho_3"), "ghp_3".into()).await.unwrap();
    assert_eq!(tip().as_deref(), Some(c3.as_str()));

    // A commit not built on the last push (forked from main): refused in
    // the cache, though tied, nothing pushed, the ledger as it was.
    publish_with(&flow(&forked, &s6, Lineage::default(), 9), &json!({}), "gho_d".into()).await.unwrap();
    let why = push_with(&flow(&forked, &s6, pr.clone(), 10), &to("gho_d"), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work") && why.contains(&format!("(not built on {})", &c3[..12])), "not built on it: {why}");
    assert_eq!((tip().as_deref(), ledger().id.as_str()), (Some(c3.as_str()), "ghp_3"));
    assert_ne!(d1, c3);

    // Step 4 rebases and replaces it: only leased at Step 1's last push in
    // full, never at another commit (the refusal names it by a prefix alone).
    sh(&a, &["commit", "-q", "--amend", "-m", "C3 rebased"]);
    let c3r = sh(&a, &["rev-parse", "HEAD"]);
    publish_with(&flow(&step4, &s4, Lineage::default(), 11), &json!({}), "gho_4".into()).await.unwrap();
    for lease in [&b0, &c1, &c2] {
        let why = push_with(&flow(&step4, &s4, pr.clone(), 12), &leased("gho_4", lease), "ghp_n".into()).await.unwrap_err();
        assert!(why.contains("a follow-up replaces or deletes it only leased at its last push through Pill") && why.contains(&c3[..12]) && !why.contains(c3.as_str()), "{why}");
    }
    // Its fast-forward of a rewritten commit: never built on the last push.
    let why = push_with(&flow(&step4, &s4, pr.clone(), 12), &to("gho_4"), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains(&format!("(not built on {})", &c3[..12])), "{why}");
    assert_eq!(tip().as_deref(), Some(c3.as_str()));
    let forced = push_with(&flow(&step4, &s4, pr.clone(), 13), &leased("gho_4", &c3), "ghp_4".into()).await.unwrap();
    assert_eq!((forced["forced"].as_bool(), forced["old"].as_str(), forced["new"].as_str()), (Some(true), Some(c3.as_str()), Some(c3r.as_str())));
    assert_eq!((ledger().id.as_str(), ledger().thread.as_str(), ledger().item.as_deref()), ("ghp_4", step4.as_str(), Some(i4.as_str())));

    // A follow-up's deletion names the last push's commit in full, or is
    // refused; one untied never.
    let why = delete_with(&flow(&stranger, &[], Lineage::default(), 14), &json!({ "remote_branch": "feat/pr-1", "expected_sha": c3r }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("another line of work"), "{why}");
    let why = delete_with(&flow(&step1, &s1, pr.clone(), 14), &json!({ "remote_branch": "feat/pr-1" }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("leased at its last push through Pill"), "no lease taken for it: {why}");
    let why = delete_with(&flow(&step1, &s1, pr.clone(), 14), &json!({ "remote_branch": "feat/pr-1", "expected_sha": c3 }), "ghd_n".into()).await.unwrap_err();
    assert!(why.contains("leased at its last push through Pill"), "{why}");
    assert_eq!(tip().as_deref(), Some(c3r.as_str()));
    let gone = delete_with(&flow(&step1, &s1, pr, 15), &json!({ "remote_branch": "feat/pr-1", "expected_sha": c3r }), "ghd_1".into()).await.unwrap();
    assert_eq!((gone["deleted"].as_bool(), gone["old"].as_str()), (Some(true), Some(c3r.as_str())));
    assert_eq!(tip(), None);
    assert_eq!(ledger().new, ZERO_OID);
}

/// A tie to an open pull request never opens what the Hive pushed, a push
/// from before the ledger kept who pushed, or a person's branch Pill never
/// pushed: FF, replaced or deleted, whatever else ties the caller.
#[tokio::test]
async fn a_pr_tie_never_opens_a_branch_the_hive_pushed_one_from_before_the_ledger_or_one_from_elsewhere() {
    let tmp = Tmp::new();
    let (bare, _dev, a, _b0, e1) = pr_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let (hive, step1, step4) = (thread_n(80), thread_n(81), thread_n(84));
    let repos: HashMap<ThreadId, PathBuf> = [&hive, &step1, &step4].into_iter().map(|t| (t.clone(), a.clone())).collect();
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let (i1, i4) = (item_id(1).to_string(), item_id(4).to_string());
    let s4 = [i4.clone()];
    let every = |branch: &str| Lineage {
        parents: vec![hive.to_string(), step1.to_string()],
        waited_on: vec![i1.clone()],
        closed_kin: vec![i1.clone()],
        pr_ties: vec![tie(Some("acme/site"), Some(branch), &[]), tie(Some("acme/site"), None, &[1, 4])],
        ..Lineage::default()
    };
    let w = |branch: &str, capped: Option<&'static str>, now: i64| Flow {
        takes_bridge_multipack: true,
        store: store.clone(),
        project: project.clone(),
        thread: step4.clone(),
        policy: PushPolicy::WipOnly,
        parent: Some(hive.clone()),
        claimed_items: s4.to_vec(),
        own_claimed_items: Vec::new(),
        lineage: every(branch),
        capped,
        now,
        node: &node,
        remotes: &origin,
    };
    let h = |now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: hive.clone(), policy: PushPolicy::AnyBranch, parent: None, claimed_items: vec![i1.clone()], own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &origin };

    // The Hive pushes feat/hive for Step 1's item.
    publish_with(&h(1), &json!({}), "gho_1".into()).await.unwrap();
    push_with(&h(2), &json!({ "handoff": "gho_1", "remote_branch": "feat/hive" }), "ghp_h".into()).await.unwrap();
    let repo = store.list(project.as_str(), &Filter { limit: 1, ..Filter::default() }, 100).unwrap()[0].repo.clone();
    let c2 = commit(&a, "y.txt", "y\n", "C2");
    publish_with(&w("feat/hive", None, 3), &json!({}), "gho_2".into()).await.unwrap();
    for capped in [None, Some(ROUTINE_CAP)] {
        for (what, why) in [
            ("push", push_with(&w("feat/hive", capped, 4), &json!({ "handoff": "gho_2", "remote_branch": "feat/hive" }), "ghp_n".into()).await.unwrap_err()),
            ("replace", push_with(&w("feat/hive", capped, 4), &json!({ "handoff": "gho_2", "remote_branch": "feat/hive", "force_with_lease": c1 }), "ghp_n".into()).await.unwrap_err()),
            ("delete", delete_with(&w("feat/hive", capped, 4), &json!({ "remote_branch": "feat/hive", "expected_sha": c1 }), "ghd_n".into()).await.unwrap_err()),
        ] {
            assert!(why.contains("as the Hive"), "{what}: {why}");
            if let Some(cap) = capped {
                assert!(why.contains(cap), "{what}: a capped caller is told why: {why}");
            }
        }
    }
    assert_eq!(on_origin(&bare, "feat/hive").as_deref(), Some(c1.as_str()));

    // A push from before the ledger kept who pushed, by Step 1 for its item.
    let legacy = PushRecord {
        id: "ghp_old".into(),
        project: project.to_string(),
        thread: step1.to_string(),
        parent: Some(hive.to_string()),
        item: Some(i1.clone()),
        handoff: "gho_1".into(),
        repo: repo.clone(),
        remote_ref: "refs/heads/feat/legacy".into(),
        old: None,
        new: c1.clone(),
        at: 5,
        any_branch: None,
        pusher_seen: true,
        item_seen: true,
    };
    store.record_push(&legacy).unwrap();
    sh(&bare, &["update-ref", "refs/heads/feat/legacy", &c1]);
    for (what, why) in [
        ("push", push_with(&w("feat/legacy", None, 6), &json!({ "handoff": "gho_2", "remote_branch": "feat/legacy" }), "ghp_n".into()).await.unwrap_err()),
        ("replace", push_with(&w("feat/legacy", None, 6), &json!({ "handoff": "gho_2", "remote_branch": "feat/legacy", "force_with_lease": c1 }), "ghp_n".into()).await.unwrap_err()),
        ("delete", delete_with(&w("feat/legacy", None, 6), &json!({ "remote_branch": "feat/legacy", "expected_sha": c1 }), "ghd_n".into()).await.unwrap_err()),
    ] {
        assert!(why.contains("another line of work"), "{what}: {why}");
    }
    assert_eq!(on_origin(&bare, "feat/legacy").as_deref(), Some(c1.as_str()));

    // A person's branch Pill never pushed (the pull request's own head).
    for (what, why) in [
        ("push", push_with(&w("fix/ext", None, 7), &json!({ "handoff": "gho_2", "remote_branch": "fix/ext" }), "ghp_n".into()).await.unwrap_err()),
        ("replace", push_with(&w("fix/ext", None, 7), &json!({ "handoff": "gho_2", "remote_branch": "fix/ext", "force_with_lease": e1 }), "ghp_n".into()).await.unwrap_err()),
        ("delete", delete_with(&w("fix/ext", None, 7), &json!({ "remote_branch": "fix/ext", "expected_sha": e1 }), "ghd_n".into()).await.unwrap_err()),
    ] {
        assert!(why.contains("on origin already") || why.contains("not pushed through Pill"), "{what}: {why}");
    }
    assert_eq!(on_origin(&bare, "fix/ext").as_deref(), Some(e1.as_str()));
    assert_ne!(c2, c1);
}

/// [`EngineNode`], with the folder each base check was asked for kept.
struct CheckedNode<'n> {
    inner: &'n EngineNode,
    checks: Mutex<Vec<Option<String>>>,
}

impl NodeLink for CheckedNode<'_> {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        if let HubFrame::GitBundleCheckBase(o) = &order {
            self.checks.lock().unwrap().push(o.folder.clone());
        }
        let answer = self.inner.answer(order);
        Box::pin(async move { answer })
    }
}

/// A project of several repositories, a thread's folder with checkouts of
/// them side by side: `git_fetch` with no `repo` takes the one whose
/// checkout `folder` is, by its `origin`, and never guesses past that.
#[tokio::test]
async fn a_fetch_with_no_repo_is_of_the_repository_its_folder_is_a_checkout_of() {
    let tmp = Tmp::new();
    let (bare, _dev, _a, _b0, e1) = origin_world(&tmp);
    let own = tmp.0.join("side-by-side");
    std::fs::create_dir_all(&own).unwrap();
    let checkout = |name: &str, origin: Option<&str>| {
        let at = own.join(name);
        sh(&own, &["clone", "-q", "--depth=1", &file_url(&bare), at.to_str().unwrap()]);
        match origin {
            Some(url) => sh(&at, &["remote", "set-url", "origin", url]),
            None => sh(&at, &["remote", "remove", "origin"]),
        };
        at
    };
    let https = checkout("https", Some("https://github.com/org/proj.git"));
    let ssh = checkout("ssh", Some("git@github.com:Org/Proj.git"));
    checkout("fork", Some("https://github.com/someone/proj.git"));
    checkout("longer", Some("https://github.com/org/proj-web"));
    checkout("bare-of-origin", None);

    let (beside, inside) = (thread_n(81), thread_n(82));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos: HashMap::from([(beside.clone(), own.clone()), (inside.clone(), https.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let node = CheckedNode { inner: &engine, checks: Mutex::new(Vec::new()) };
    let asked = || std::mem::take(&mut *node.checks.lock().unwrap());
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let proj = "https://github.com/org/proj";
    let several = ProjectOrigin { bare: bare.clone(), repos: vec!["https://github.com/org/other".into(), format!("{proj}.git"), "https://github.com/org/proj-ios".into()] };
    let at = |thread: &ThreadId, now: i64| project_flow(&store, &project, &several, &node, thread, false, now);

    // By its folder's `origin`, over HTTPS or SSH, in any case: the
    // project's own spelling of it.
    for (n, (folder, checkout)) in [("https", &https), ("ssh", &ssh)].into_iter().enumerate() {
        let got = git_fetch_with(&at(&beside, n as i64), &json!({ "branch": "fix/ext", "folder": folder }), false, true).await.unwrap();
        assert_eq!((got["repo"].as_str(), got["commit"].as_str()), (Some(proj), Some(e1.as_str())), "{got}");
        assert_eq!(sh(checkout, &["rev-parse", "refs/remotes/origin/fix/ext"]), e1);
        assert_eq!(asked(), [Some(folder.to_owned()), Some(folder.to_owned())], "its origin, then its base");
    }
    // No `folder`: the thread's own, when that is a checkout.
    let got = git_fetch_with(&at(&inside, 3), &json!({ "branch": "main" }), false, true).await.unwrap();
    assert_eq!(got["repo"].as_str(), Some(proj), "{got}");
    asked();

    // None of the project's (a fork, a longer name), no `origin`, no
    // checkout there, or outside the thread's folder: refused as ever.
    let unnamed = pick_repo(&several.repos, None).unwrap_err();
    for args in [json!({}), json!({ "folder": "fork" }), json!({ "folder": "longer" }), json!({ "folder": "bare-of-origin" }), json!({ "folder": "not-there" }), json!({ "folder": "../work" })] {
        assert_eq!(git_fetch_with(&at(&beside, 4), &args, false, true).await.unwrap_err(), unnamed, "{args}");
        assert_eq!(asked().len(), 1, "{args}: only its origin asked");
    }
    // Configured twice in two cases: more than one, never guessed.
    let twice = ProjectOrigin { bare: bare.clone(), repos: vec![proj.into(), "https://github.com/Org/Proj".into()] };
    let why = git_fetch_with(&project_flow(&store, &project, &twice, &node, &beside, false, 5), &json!({ "folder": "https" }), false, true).await.unwrap_err();
    assert!(why.contains("2 repositories") && why.contains("name one as `repo`"), "{why}");
    asked();

    // A `repo` named is the one fetched, right or wrong, and a project's
    // only one is taken: neither asks the machine whose checkout it is.
    let why = git_fetch_with(&at(&beside, 6), &json!({ "repo": "nowhere", "folder": "https" }), false, true).await.unwrap_err();
    assert!(why.contains("`nowhere` is not one of this project's repositories") && asked().is_empty(), "{why}");
    let got = git_fetch_with(&at(&beside, 7), &json!({ "repo": "org/proj", "branch": "main", "folder": "fork" }), false, true).await.unwrap();
    assert_eq!((got["repo"].as_str(), asked().len()), (Some(proj), 1), "{got}");
    let only = ProjectOrigin { bare: bare.clone(), repos: vec![proj.into()] };
    let got = git_fetch_with(&project_flow(&store, &project, &only, &node, &beside, false, 8), &json!({ "branch": "main", "folder": "https" }), false, true).await.unwrap();
    assert_eq!((got["repo"].as_str(), asked().len()), (Some(proj), 1), "{got}");
}

// ------------------------------------------- an origin whose history is replaced

/// The most a `git_fetch` from an origin carries, and the bytes past which
/// it is staged as a bridge's pack, where a test sets them
/// ([`fetch_bundle_most`], [`bundle_stage_threshold`]).
static TEST_FETCH_LIMITS: OnceLock<Mutex<HashMap<String, (u64, u64)>>> = OnceLock::new();

pub(super) fn fetch_limits(url: &str) -> Option<(u64, u64)> {
    TEST_FETCH_LIMITS.get()?.lock().unwrap().get(url).copied()
}

/// More than that, for a machine that takes several packs.
static TEST_FETCH_MULTIPACK_MOST: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();

pub(super) fn fetch_most(url: &str, takes_multipack: bool) -> Option<u64> {
    let more = TEST_FETCH_MULTIPACK_MOST.get().filter(|_| takes_multipack).and_then(|most| most.lock().unwrap().get(url).copied());
    more.or(fetch_limits(url).map(|(most, _)| most))
}

/// From now on a `git_fetch` from `url` carries at most `most` bytes,
/// staged as a bridge's pack past `threshold`.
fn fetch_at_most(url: &str, most: u64, threshold: u64) {
    TEST_FETCH_LIMITS.get_or_init(Default::default).lock().unwrap().insert(url.to_owned(), (most, threshold));
}

/// The most a machine takes as a bridge's pack, where a test sets it for what
/// `git_fetch` brings from an origin ([`super::fetch_pack_most`]).
static TEST_FETCH_PACK_MOST: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();

pub(super) fn fetch_pack_most(url: &str) -> Option<u64> {
    TEST_FETCH_PACK_MOST.get()?.lock().unwrap().get(url).copied()
}

/// From now on what a `git_fetch` from `url` brings past `bytes` is staged
/// as a bundle again, not as a bridge's pack.
fn fetch_pack_at_most(url: &str, bytes: u64) {
    TEST_FETCH_PACK_MOST.get_or_init(Default::default).lock().unwrap().insert(url.to_owned(), bytes);
}

/// An [`EngineNode`] that keeps the kind each piece was staged as.
struct KindNode<'n> {
    node: &'n EngineNode,
    kinds: Mutex<Vec<GitStageKind>>,
}

impl KindNode<'_> {
    /// The kinds staged since last asked, each once.
    fn staged(&self) -> Vec<GitStageKind> {
        let mut kinds = std::mem::take(&mut *self.kinds.lock().unwrap());
        kinds.dedup();
        kinds
    }
}

impl NodeLink for KindNode<'_> {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        if let HubFrame::GitBundleStagePiece(piece) = &order {
            self.kinds.lock().unwrap().push(piece.kind);
        }
        self.node.ask(order)
    }
}

/// Origin's `main` replaced by one new root commit of the same files (and
/// whatever `dev` has staged), as a repository begun afresh is: that
/// commit.
fn cut_over(dev: &Path) -> String {
    sh(dev, &["checkout", "-q", "--orphan", "fresh"]);
    sh(dev, &["commit", "-q", "-m", "v1.0.0"]);
    sh(dev, &["push", "-q", "--force", "origin", "fresh:main"]);
    sh(dev, &["rev-parse", "HEAD"])
}

/// What a cache holds under `refs/pill/handoffs/`: nothing, once a push or
/// a tag is done with.
fn taken_in(cache: &Path) -> String {
    sh(cache, &["for-each-ref", "refs/pill/handoffs/"])
}

/// A handoff past the 32 MiB an older machine takes staged as a bundle is
/// staged as a bridge's pack, up to the most that machine takes of one; past
/// that, as the bundle only a newer machine takes.
#[test]
fn a_large_handoff_is_staged_as_what_an_older_machine_takes() {
    let mib = |n: u64| n << 20;
    for takes in [false, true] {
        for fits in [0, 1, mib(32)] {
            assert_eq!(handoff_stage(fits, takes), GitStageKind::Bundle, "{fits} {takes}");
        }
        for packed in [mib(32) + 1, mib(69), mib(128)] {
            assert_eq!(handoff_stage(packed, takes), GitStageKind::BridgePack, "{packed} {takes}");
        }
        for newer in [mib(512) + 1, GIT_HANDOFF_BUNDLE_MOST] {
            assert_eq!(handoff_stage(newer, takes), GitStageKind::Bundle, "{newer} {takes}");
        }
    }
    for between in [mib(128) + 1, mib(452), mib(512)] {
        assert_eq!((handoff_stage(between, true), handoff_stage(between, false)), (GitStageKind::BridgePack, GitStageKind::Bundle), "{between}");
    }
}

/// A checkpoint is kept by the same insert a caller may give up on, which
/// makes room once it has let go of the store: never stuck on itself.
#[tokio::test]
async fn a_checkpoint_kept_past_the_budget_makes_room_and_never_waits_on_itself() {
    let tmp = Tmp::new();
    let store = Arc::new(Store::open(&tmp.0).unwrap());
    let made = |id: &str, bytes: u64, at: i64| Handoff { bundle_bytes: bytes, auto: true, ..handoff(id, "prj_a", "feat/x", &"1".repeat(40), at) };
    keep(&store, &tmp, &made("gho_old", CHECKPOINT_BUDGET_BYTES, 1_000));
    let bundle = tmp.0.join("new.bundle");
    std::fs::write(&bundle, b"abc").unwrap();
    tokio::time::timeout(Duration::from_secs(20), insert_or_undo(&store, &made("gho_new", 3, 2_000), &bundle)).await.expect("stuck on its own lock").unwrap();
    assert_eq!(kept_ids(&store), ["gho_new"]);
    assert!(!store.bundle_path("prj_a", "gho_old").exists());
}

/// A `main` begun afresh from one commit larger than a handoff may be is
/// still fetched into a checkout of the old history, staged as a bridge's
/// pack (which a machine takes larger), and work rebased onto it; a handoff
/// is staged as ever; and past what a fetch carries it is refused, saying
/// how much that is.
#[tokio::test]
async fn git_fetch_brings_a_large_new_root_into_a_checkout_of_the_replaced_history() {
    assert_eq!((fetch_bundle_most("https://example.com/a.git", true), fetch_bundle_most("https://example.com/a.git", false)), (GIT_HANDOFF_BUNDLE_MOST, GIT_HANDOFF_BRIDGE_MOST));
    // Past what a machine takes as a pack, as the bundle it takes larger.
    assert_eq!([GIT_HANDOFF_BRIDGE_SINGLE_MOST, GIT_HANDOFF_BRIDGE_SINGLE_MOST + 1, GIT_HANDOFF_BUNDLE_MOST].map(|bytes| stage_past(bundle_stage_threshold("https://example.com/a.git"), super::fetch_pack_most("https://example.com/a.git", true), bytes)), [GitStageKind::BridgePack, GitStageKind::Bundle, GitStageKind::Bundle]);
    assert_eq!((fetch_bundle_most("https://example.com/a.git", false), bundle_stage_threshold("https://example.com/a.git")), (GIT_HANDOFF_BRIDGE_MOST, GIT_HANDOFF_LEGACY_BUNDLE_MOST));
    let tmp = Tmp::new();
    let (bare, dev, a, b0) = lease_world(&tmp);
    commit(&a, "x.txt", "x\n", "C1");
    // Past what rides inline, so it is staged.
    std::fs::write(dev.join("large.bin"), noise(700 << 10)).unwrap();
    sh(&dev, &["add", "--", "large.bin"]);
    let new0 = cut_over(&dev);
    let url = file_url(&bare);
    fetch_at_most(&url, 1 << 20, 1 << 10);

    let thread = thread_n(60);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos: HashMap::from([(thread.clone(), a.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let node = KindNode { node: &engine, kinds: Mutex::default() };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let w = |now: i64| Flow { takes_bridge_multipack: true, store: store.clone(), project: project.clone(), thread: thread.clone(), policy: PushPolicy::WipOnly, parent: None, claimed_items: Vec::new(), own_claimed_items: Vec::new(), lineage: Lineage::default(), capped: None, now, node: &node, remotes: &origin };

    let got = git_fetch_with(&w(1), &json!({}), false, true).await.unwrap();
    assert_eq!((got["target_ref"].as_str(), got["commit"].as_str(), got["bridged"].as_bool()), (Some("refs/remotes/origin/main"), Some(new0.as_str()), Some(false)), "{got}");
    assert_eq!(node.staged(), [GitStageKind::BridgePack]);
    assert_eq!(sh(&a, &["rev-parse", "refs/remotes/origin/main"]), new0);
    sh(&a, &["rebase", "-q", "--onto", "refs/remotes/origin/main", &b0, "feat/x"]);
    assert_eq!(sh(&a, &["rev-parse", "feat/x~1"]), new0);
    assert_eq!(sh(&a, &["diff", "--name-only", "refs/remotes/origin/main..feat/x"]), "x.txt");

    // Within what a machine takes as a bundle: staged as one.
    fetch_at_most(&url, 1 << 20, 1 << 20);
    git_fetch_with(&w(2), &json!({}), false, true).await.unwrap();
    assert_eq!(node.staged(), [GitStageKind::Bundle]);

    // A handoff, whatever a fetch may carry: as a bundle.
    fetch_at_most(&url, 1 << 20, 1 << 10);
    std::fs::write(a.join("mine.bin"), noise(600 << 10)).unwrap();
    sh(&a, &["add", "--", "mine.bin"]);
    sh(&a, &["commit", "-q", "-m", "C2"]);
    publish_with(&w(3), &json!({}), "gho_l".into()).await.unwrap();
    fetch_with(&w(4), &json!({ "handoff": "gho_l" })).await.unwrap();
    assert_eq!(node.staged(), [GitStageKind::Bundle]);

    // Past what a fetch carries: nothing sent.
    std::fs::write(dev.join("larger.bin"), noise(3 << 20)).unwrap();
    sh(&dev, &["add", "--", "larger.bin"]);
    sh(&dev, &["commit", "-q", "-m", "too large"]);
    sh(&dev, &["push", "-q", "origin", "fresh:main"]);
    let why = git_fetch_with(&w(5), &json!({}), false, true).await.unwrap_err();
    assert!(why.contains("origin's refs/heads/main is one commit of") && why.contains("over the 1 MiB a fetch carries"), "{why}");
    // Rounded up: a little past the most never reads as the most.
    fetch_at_most(&url, 2 << 20, 1 << 10);
    std::fs::write(dev.join("just-over.bin"), noise((2 << 20) + 1024)).unwrap();
    sh(&dev, &["checkout", "-q", "--orphan", "just-over"]);
    sh(&dev, &["rm", "-q", "-rf", "--cached", "."]);
    sh(&dev, &["add", "--", "just-over.bin"]);
    sh(&dev, &["commit", "-q", "-m", "just over"]);
    sh(&dev, &["push", "-q", "origin", "just-over"]);
    let why = git_fetch_with(&w(6), &json!({ "branch": "just-over" }), false, true).await.unwrap_err();
    assert!(why.contains("one commit of 3 MiB, over the 2 MiB a fetch carries"), "{why}");
    assert!(node.staged().is_empty());
    assert_eq!(sh(&a, &["rev-parse", "refs/remotes/origin/main"]), new0);
}

/// An [`EngineNode`] that keeps how many packs each bridge it was sent had.
struct PacksNode<'n> {
    node: &'n EngineNode,
    packs: Mutex<Vec<usize>>,
}

impl NodeLink for PacksNode<'_> {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        if let HubFrame::GitBundleApply(GitBundleApply { bridge: Some(bridge), .. }) = &order {
            self.packs.lock().unwrap().push(1 + bridge.extra_packs.len());
        }
        self.node.ask(order)
    }
}

/// Origin's `main` moved past what one pack of a bridge carries since a
/// sandbox's shallow checkout: `git_fetch` and `branch_fetch` bring it in
/// several to a machine that takes them, its history joined; one that does
/// not is told to update, and is never sent more than one. Nothing cut on the
/// way is left on the hub.
#[tokio::test]
async fn a_bridge_past_one_pack_is_sent_in_several_to_a_machine_that_takes_them() {
    let tmp = Tmp::new();
    let (bare, dev, a, b0) = lease_world(&tmp);
    let b = tmp.0.join("work/b");
    sh(&tmp.0, &["clone", "-q", "--depth=1", &file_url(&bare), b.to_str().unwrap()]);
    let publisher = tmp.0.join("work/publisher");
    bridge_split_at(&file_url(&bare), 1 << 20);

    let (ta, tb, tp) = (thread_n(63), thread_n(64), thread_n(65));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos: HashMap::from([(ta.clone(), a.clone()), (tb.clone(), b.clone()), (tp.clone(), publisher.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let node = PacksNode { node: &engine, packs: Mutex::default() };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let flow = |thread: &ThreadId, takes: bool, now: i64| Flow { takes_bridge_multipack: takes, ..project_flow(&store, &project, &origin, &node, thread, false, now) };
    let sent = || std::mem::take(&mut *node.packs.lock().unwrap());
    let left = || std::fs::read_dir(store.scratch().unwrap()).unwrap().count();

    // Within one pack: one, to either, and no count said.
    commit(&dev, "small.txt", "1\n", "S1");
    commit(&dev, "small.txt", "2\n", "S2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    for (thread, takes) in [(&ta, false), (&tb, true)] {
        let got = git_fetch_with(&flow(thread, takes, 1), &json!({}), false, true).await.unwrap();
        assert!(got["bridged"] == true && got.get("bridged_packs").is_none(), "{got}");
    }
    assert_eq!(sent(), [1, 1]);

    // Then a file in each of four commits, two of which pass one pack.
    for n in 0..4usize {
        std::fs::write(dev.join(format!("clip{n}.bin")), &noise((n + 1) * (700 << 10))[n * (700 << 10)..]).unwrap();
        sh(&dev, &["add", "."]);
        sh(&dev, &["commit", "-q", "-m", &format!("M{n}")]);
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let tip = sh(&dev, &["rev-parse", "HEAD"]);
    sh(&tmp.0, &["clone", "-q", "--depth=1", &file_url(&bare), publisher.to_str().unwrap()]);
    sh(&publisher, &["checkout", "-q", "-b", "feat/late"]);
    let late = commit(&publisher, "late.txt", "late\n", "late");
    publish_with(&flow(&tp, true, 1), &json!({}), "gho_late".into()).await.unwrap();

    // A machine from before: refused as it was, told what to do about it.
    let hint = "past the 1 MiB the hub sends; this machine runs a pill.dev from before git_bridge_multipack: update it to take up to 1024 MiB of missing history, or start a fresh cloud sandbox thread, which begins with the latest commit of each project repository's default branch (up to 1024 MiB each), then fetch again there, or fetch it with git where origin's key is";
    let why = git_fetch_with(&flow(&ta, false, 2), &json!({}), false, true).await.unwrap_err();
    assert!(why.contains(hint), "{why}");
    let why = fetch_with(&flow(&tb, false, 3), &json!({ "handoff": "gho_late" })).await.unwrap_err();
    assert!(why.contains(hint), "{why}");
    // One that takes several, past what they take together: updating it
    // brings nothing, so what does is said instead.
    bridge_total_at(&file_url(&bare), 2 << 20);
    let past = "past the 2 MiB the hub sends: fetch it with git where origin's key is, or keep large files in Git LFS or in smaller commits";
    let why = git_fetch_with(&flow(&ta, true, 2), &json!({}), false, true).await.unwrap_err();
    assert!(why.ends_with(past) && !why.contains("update it"), "{why}");
    let why = fetch_with(&flow(&tb, true, 3), &json!({ "handoff": "gho_late" })).await.unwrap_err();
    assert!(why.ends_with(past) && !why.contains("update it"), "{why}");
    // Nor is one from before told to update for what an updated one is
    // refused the same: past twice that on the hub's disk.
    bridge_total_at(&file_url(&bare), 1 << 20);
    let past = "\u{2248}3 MiB, past the 1 MiB the hub sends: fetch it with git where origin's key is, or keep large files in Git LFS or in smaller commits";
    for takes in [false, true] {
        let why = git_fetch_with(&flow(&ta, takes, 2), &json!({}), false, true).await.unwrap_err();
        assert!(why.ends_with(past) && !why.contains("update it"), "{takes}: {why}");
        let why = fetch_with(&flow(&tb, takes, 3), &json!({ "handoff": "gho_late" })).await.unwrap_err();
        assert!(why.ends_with(past) && !why.contains("update it"), "{takes}: {why}");
    }
    bridge_total_at(&file_url(&bare), GIT_HANDOFF_BRIDGE_TOTAL_MOST);
    assert!(sent().is_empty() && engine.staged.lock().unwrap().is_empty(), "nothing sent");
    assert_eq!(left(), 0);

    // S1 and S2, which each took above, are not sent again.
    let got = git_fetch_with(&flow(&ta, true, 4), &json!({}), false, true).await.unwrap();
    // M0, M1 and M2 alone: S1 and S2 came with its first fetch, and are not sent again.
    assert_eq!((got["commit"].as_str(), got["bridged_commits"].as_u64(), got["bridged_packs"].as_u64()), (Some(tip.as_str()), Some(3), Some(3)), "{got}");
    assert!(got.get("warning").is_none(), "{got}");
    assert_eq!(sh(&a, &["merge-base", "HEAD", "refs/remotes/origin/main"]), b0);
    let got = fetch_with(&flow(&tb, true, 5), &json!({ "handoff": "gho_late" })).await.unwrap();
    assert_eq!((got["commit"].as_str(), got["bridged_commits"].as_u64(), got["bridged_packs"].as_u64()), (Some(late.as_str()), Some(4), Some(4)), "M0 to M3: {got}");
    assert_eq!(sh(&b, &["merge-base", "HEAD", &late]), b0);
    assert_eq!(sent(), [3, 4]);
    for repo in [&a, &b] {
        sh(repo, &["fsck", "--full", "--no-progress"]);
    }
    assert_eq!(left(), 0);
}

/// The pieces a file of `size` is sent in, each answered as a line of
/// `rate` bytes a second would carry it, and `delay_ms` more whatever its
/// size.
async fn pieces_at(size: usize, rate: u64, delay_ms: u64) -> Vec<u64> {
    let tmp = Tmp::new();
    let (path, body) = (tmp.0.join("sent.bundle"), noise(size));
    std::fs::write(&path, &body).unwrap();
    let node = FakeNode { export: Vec::new(), staged: Mutex::new(Vec::new()), asked: AtomicUsize::new(0), lie_size: false };
    let sizes = Mutex::new(Vec::new());
    let (node, sizes_of) = (&node, &sizes);
    let ask = |order: HubFrame| async move {
        let before = node.staged.lock().unwrap().len();
        let answer = node.answer(order).await;
        let n = (node.staged.lock().unwrap().len() - before) as u64;
        sizes_of.lock().unwrap().push(n);
        tokio::time::sleep(Duration::from_millis(delay_ms + n * 1000 / rate)).await;
        answer
    };
    send_file(ask, &thread_n(1), GitStageKind::Bundle, &path, "digest", &Mutex::default(), &alone()).await.unwrap();
    assert_eq!(*node.staged.lock().unwrap(), body);
    let sizes = sizes.lock().unwrap().clone();
    sizes
}

/// A file is sent in pieces a line carries in a second or two: a tool's
/// answer behind one on a slow line is never held up as long as its caller
/// waits (30 s), and a quick line is soon sent whole mebibytes, however long
/// each takes to be answered for other reasons than its size.
#[tokio::test(start_paused = true)]
async fn a_file_is_sent_in_pieces_sized_to_its_line() {
    const K: u64 = 1 << 10;
    assert_eq!(pieces_at(320 << 10, 50_000, 0).await, [128 * K, 64 * K, 64 * K, 64 * K], "a slow line");
    assert_eq!(pieces_at(4 << 20, 50_000_000, 0).await, [128 * K, 256 * K, 512 * K, 1024 * K, 1024 * K, 1024 * K, 128 * K], "a quick one");
    assert_eq!(pieces_at(4 << 20, 50_000_000, 3_000).await, [128 * K, 64 * K, 128 * K, 256 * K, 512 * K, 1024 * K, 1024 * K, 960 * K], "a quick one a long way off");
    assert_eq!(pieces_at(320 << 10, 50_000, 3_000).await, [128 * K, 64 * K, 64 * K, 64 * K], "a slow one a long way off");
    assert_eq!(next_piece(SEND_PIECE_LEAST, Duration::from_secs(60), None), SEND_PIECE_LEAST);
    assert_eq!(next_piece(SEND_PIECE_FIRST, Duration::from_millis(1500), None), SEND_PIECE_FIRST, "as it should be");
}

/// A call not done by the time its node gives up on the hub (630 s) is
/// answered before that, as going on in the background, and where to look
/// for what it is for; an answer that comes in time is said as it is.
#[tokio::test(start_paused = true)]
async fn a_call_past_its_limit_is_answered_in_time_as_still_going_on() {
    for (tool, args, look) in [
        (FETCH, json!({ "handoff": "gho_1", "branch": "feat/x" }), "on `refs/pill/handoffs/feat/x`"),
        (GIT_FETCH, json!({ "branch": "main" }), "on `refs/remotes/origin/main`"),
        (PUBLISH, json!({}), "branch_list will list the branch"),
    ] {
        let began = tokio::time::Instant::now();
        // What came before it (its caller looked up) counts too.
        tokio::time::sleep(Duration::from_secs(5)).await;
        let done = Arc::new(AtomicBool::new(false));
        let flow = {
            let done = done.clone();
            async move {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                done.store(true, Ordering::SeqCst);
                Ok(json!({}))
            }
        };
        let why = machine_flow(tool, &thread_n(1), &look_for(tool, &args, true), began, Arc::default(), flow).await.unwrap_err();
        assert_eq!(began.elapsed().as_secs(), 570, "{tool}");
        assert!(why.starts_with("not done within 570 s") && why.contains("goes on in the background") && why.contains(look) && why.contains("before calling again"), "{tool}: {why}");
        assert!(!done.load(Ordering::SeqCst));
        tokio::time::sleep(Duration::from_secs(3600)).await;
        assert!(done.load(Ordering::SeqCst), "{tool}: it went on to its end");
    }
    for done in [Ok(json!({ "commit": "c" })), Err("no such handoff".to_owned())] {
        let flow = std::future::ready(done.clone());
        assert_eq!(machine_flow(FETCH, &thread_n(1), "", tokio::time::Instant::now(), Arc::default(), flow).await, done);
    }
}

/// A call whose machine went away or never answered says what became of it
/// and that it can be called again, however its flow words that; the same
/// words with every order answered are somebody else's, and said as they are.
#[tokio::test]
async fn a_call_its_machine_leaves_unanswered_says_what_became_of_it() {
    let asked = |unanswered: bool, landing: bool| Arc::new(MachineAsked { landing: AtomicBool::new(landing), unanswered: AtomicBool::new(unanswered) });
    for machine in [crate::files::MACHINE_WENT_AWAY, crate::files::MACHINE_DID_NOT_ANSWER] {
        for why in [machine.to_owned(), format!("the bridge from main: {machine} (piece 3)")] {
            let ended = |tool: &'static str, asked: Arc<MachineAsked>| {
                let flow = std::future::ready(Err(why.clone()));
                async move { machine_flow(tool, &thread_n(1), "", tokio::time::Instant::now(), asked, flow).await.unwrap_err() }
            };
            assert_eq!(ended(FETCH, asked(true, false)).await, format!("{why}: nothing was landed, and it is safe to call again"));
            assert!(ended(GIT_FETCH, asked(true, true)).await.ends_with("may have, so look at the ref it lands on; it is safe to call again"));
            assert_eq!(ended(PUBLISH, asked(true, false)).await, format!("{why}: nothing was published, and it is safe to publish again"));
            assert_eq!(ended(FETCH, asked(false, false)).await, why);
        }
    }
    let other = machine_flow(FETCH, &thread_n(1), "", tokio::time::Instant::now(), asked(true, false), std::future::ready(Err("its digest is another".to_owned()))).await;
    assert_eq!(other, Err("its digest is another".to_owned()));
}

/// An [`EngineNode`] over a slow line: each order answered `each` after it
/// was sent. What it is told to discard it removes, staged for a fetch or
/// bundled for a publish.
struct SlowEngine {
    engine: EngineNode,
    each: Duration,
    discarded: Mutex<Vec<String>>,
}

impl SlowEngine {
    fn new(tmp: &Tmp, repos: HashMap<ThreadId, PathBuf>, each: Duration) -> Arc<SlowEngine> {
        let dir = tmp.0.join("node");
        std::fs::create_dir_all(&dir).unwrap();
        Arc::new(SlowEngine { engine: EngineNode { repos, dir, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) }, each, discarded: Mutex::default() })
    }

    /// How many bundles it has staged for the hub, and how many files the
    /// hub staged on it.
    fn holds(&self) -> (usize, usize) {
        (self.engine.exports.lock().unwrap().len(), self.engine.staged.lock().unwrap().len())
    }

    /// A bundle of its own is staged, and a piece of it being read.
    async fn read_from(&self) {
        while self.holds().0 == 0 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

impl NodeLink for SlowEngine {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        Box::pin(async move {
            tokio::time::sleep(self.each).await;
            self.engine.answer(order)
        })
    }

    fn discard(&self, tokens: Vec<String>) {
        for token in &tokens {
            let (bundle, file) = (self.engine.exports.lock().unwrap().remove(token), self.engine.staged.lock().unwrap().remove(token));
            assert!(bundle.is_some() || file.is_some(), "only what is staged, each once");
        }
        self.discarded.lock().unwrap().extend(tokens);
    }
}

/// A commit of 3 MiB on `feat/x` of [`lease_world`]'s checkout, whose bundle
/// goes in pieces, and a second checkout to fetch it into: origin, the two
/// and the commit.
fn slow_world(tmp: &Tmp) -> (PathBuf, PathBuf, PathBuf, String) {
    let (bare, _, a, _) = lease_world(tmp);
    std::fs::write(a.join("big.bin"), noise(3 << 20)).unwrap();
    sh(&a, &["add", "--", "big.bin"]);
    sh(&a, &["commit", "-q", "-m", "A large one"]);
    let tip = sh(&a, &["rev-parse", "HEAD"]);
    let b = tmp.0.join("work/slow-b");
    sh(&tmp.0, &["clone", "-q", "--depth=1", &file_url(&bare), b.to_str().unwrap()]);
    (bare, a, b, tip)
}

/// A publish by `thread` of its checked out branch as the handoff `id`, all
/// it uses its own.
fn slow_publish(store: &Arc<Store>, project: &ProjectId, bare: &Path, node: &Arc<SlowEngine>, thread: &ThreadId, id: &str) -> impl Future<Output = Result<Value, String>> + Send + 'static {
    let (store, project, origin, node, thread, id) = (store.clone(), project.clone(), LocalOrigin(bare.to_path_buf()), node.clone(), thread.clone(), id.to_owned());
    async move { publish_with(&project_flow(&store, &project, &origin, &*node, &thread, false, 1_000), &json!({}), id).await }
}

/// A publish, then a fetch of it, over a line so slow that each takes longer
/// than its call may be held: each is answered at 570 s as going on, and
/// then does go on. The branch is kept, its commit lands on the ref the
/// answer named, and nothing is left staged on the machine or the hub.
#[tokio::test(start_paused = true)]
async fn a_publish_and_a_fetch_past_their_limit_are_answered_and_still_land() {
    let tmp = Tmp::new();
    let (bare, a, b, tip) = slow_world(&tmp);
    let (ta, tb) = (thread_n(71), thread_n(72));
    let node = SlowEngine::new(&tmp, HashMap::from([(ta.clone(), a), (tb.clone(), b.clone())]), Duration::from_secs(200));
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let nothing_left = || {
        assert_eq!(node.holds(), (0, 0), "nothing staged on the machine");
        assert!(node.discarded.lock().unwrap().is_empty(), "nor given up");
        assert_eq!(std::fs::read_dir(store.scratch().unwrap()).unwrap().count(), 0, "nor here");
    };

    let began = tokio::time::Instant::now();
    let flow = slow_publish(&store, &project, &bare, &node, &ta, "gho_slow");
    let why = machine_flow(PUBLISH, &ta, &look_for(PUBLISH, &json!({}), true), began, Arc::default(), flow).await.unwrap_err();
    assert_eq!(began.elapsed().as_secs(), 570);
    assert!(why.contains("goes on in the background. branch_list will list the branch"), "{why}");
    assert!(handoff_rows(&store, &project).is_empty(), "not yet");
    while handoff_rows(&store, &project).is_empty() {
        assert!(began.elapsed() < Duration::from_secs(36_000), "it never was published");
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
    let kept = handoff_rows(&store, &project);
    assert_eq!((kept.len(), kept[0].id.as_str(), kept[0].commit.as_str()), (1, "gho_slow", tip.as_str()));
    tokio::time::sleep(Duration::from_secs(1_000)).await;
    nothing_left();

    let args = json!({ "handoff": "gho_slow", "branch": "feat/x" });
    let began = tokio::time::Instant::now();
    let flow = {
        let (store, project, origin, node, thread, args) = (store.clone(), project.clone(), LocalOrigin(bare.clone()), node.clone(), tb.clone(), args.clone());
        async move { fetch_with(&project_flow(&store, &project, &origin, &*node, &thread, false, 2_000), &args).await }
    };
    let why = machine_flow(FETCH, &tb, &look_for(FETCH, &args, true), began, Arc::default(), flow).await.unwrap_err();
    assert_eq!(began.elapsed().as_secs(), 570);
    assert!(why.contains("`refs/pill/handoffs/feat/x`"), "{why}");
    let landed = || sh(&b, &["for-each-ref", "--format=%(objectname)", "refs/pill/handoffs/feat/x"]);
    assert_eq!(landed(), "", "not yet");
    while landed().is_empty() {
        assert!(began.elapsed() < Duration::from_secs(360_000), "it never landed");
        tokio::time::sleep(Duration::from_secs(100)).await;
    }
    assert_eq!(landed(), tip);
    tokio::time::sleep(Duration::from_secs(1_000)).await;
    nothing_left();
}

/// A publish whose caller is gone before it is answered (its turn stopped)
/// is stopped, and the bundle its machine staged for it discarded; so is one
/// a checkpoint gives up on, or has no time left to let go of.
#[tokio::test(start_paused = true)]
async fn what_a_publish_or_checkpoint_given_up_on_bundled_is_discarded() {
    let tmp = Tmp::new();
    let (bare, a, _, _) = slow_world(&tmp);
    let thread = thread_n(73);
    let node = SlowEngine::new(&tmp, HashMap::from([(thread.clone(), a)]), Duration::from_secs(100));
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let given_up = |n: usize| {
        assert_eq!(node.holds(), (0, 0), "nothing staged on the machine");
        assert_eq!(node.discarded.lock().unwrap().len(), n);
        assert!(handoff_rows(&store, &project).is_empty());
        assert_eq!(std::fs::read_dir(store.scratch().unwrap()).unwrap().count(), 0, "nor here");
    };

    let flow = slow_publish(&store, &project, &bare, &node, &thread, "gho_stopped");
    tokio::select! {
        done = machine_flow(PUBLISH, &thread, "", tokio::time::Instant::now(), Arc::default(), flow) => panic!("it ended: {done:?}"),
        () = node.read_from() => {}
    }
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    given_up(1);

    // A checkpoint dropped as it reads, then one whose time runs out.
    let checkpoint = |wait: u64| checkpoint_of(&store, &project, &thread, "gho_cp", 3_000, CHECKPOINT_BUNDLE_MOST, Duration::from_secs(wait));
    let dropped = checkpoint(3_600);
    tokio::select! {
        done = checkpoint_with(&*node, &dropped) => panic!("it ended: {done:?}"),
        () = node.read_from() => {}
    }
    given_up(2);
    let late = checkpoint_with(&*node, &checkpoint(250)).await;
    assert!(matches!(late, CheckpointOutcome::Skipped(_)), "{late:?}");
    given_up(3);
}

/// The line of a file sent with no other beside it.
fn alone() -> Semaphore {
    Semaphore::new(SEND_FILES_AT_ONCE as usize)
}

/// An [`EngineNode`] whose line carries `rate` bytes a second, one piece
/// after another, and what was on its way to it.
struct SharedLineNode<'n> {
    node: &'n EngineNode,
    rate: u64,
    line: tokio::sync::Mutex<()>,
    /// The pieces on their way now, each as long as it is.
    on_its_way: Mutex<Vec<usize>>,
    /// The most pieces, and the most bytes, on their way at once.
    most: Mutex<(usize, usize)>,
    /// The largest piece.
    largest: AtomicUsize,
}

impl<'n> SharedLineNode<'n> {
    fn new(node: &'n EngineNode, rate: u64) -> SharedLineNode<'n> {
        SharedLineNode { node, rate, line: tokio::sync::Mutex::default(), on_its_way: Mutex::default(), most: Mutex::default(), largest: AtomicUsize::new(0) }
    }
}

impl NodeLink for SharedLineNode<'_> {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        Box::pin(async move {
            let HubFrame::GitBundleStagePiece(piece) = &order else { panic!("only pieces are sent") };
            let n = piece.base64.len();
            self.largest.fetch_max(n, Ordering::SeqCst);
            {
                let mut on_its_way = self.on_its_way.lock().unwrap();
                on_its_way.push(n);
                let mut most = self.most.lock().unwrap();
                *most = (most.0.max(on_its_way.len()), most.1.max(on_its_way.iter().sum()));
            }
            let carried = self.line.lock().await;
            tokio::time::sleep(Duration::from_millis(n as u64 * 1000 / self.rate)).await;
            drop(carried);
            {
                let mut on_its_way = self.on_its_way.lock().unwrap();
                let at = on_its_way.iter().position(|len| *len == n).unwrap();
                on_its_way.swap_remove(at);
            }
            self.node.answer(order)
        })
    }
}

/// The files of one delivery are staged a few at once on a quick line, so
/// none waits for every piece of those before it: never more than that few,
/// each whole, and named in their own order whichever was there first.
#[tokio::test(start_paused = true)]
async fn the_files_of_a_delivery_are_staged_a_few_at_once_and_named_in_order() {
    let tmp = Tmp::new();
    let engine = EngineNode { repos: HashMap::new(), dir: tmp.0.clone(), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let node = SharedLineNode::new(&engine, 50_000_000);
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(tmp.0.join("none.git"));
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let flow = project_flow(&store, &project, &origin, &node, &thread_n(68), false, 1);
    // The first is the last to be there; one goes inline among them.
    let bytes = noise(13 << 20);
    let made: Vec<(PathBuf, String, &[u8])> = [12_500_000, 8_000_000, 7_000_000, 7_500_000, 10, 1_000_000, 200_000]
        .iter()
        .enumerate()
        .map(|(n, len)| {
            let path = tmp.0.join(format!("file{n}"));
            std::fs::write(&path, &bytes[n..n + len]).unwrap();
            let sha256 = sha256_file(&path).unwrap();
            (path, sha256, &bytes[n..n + len])
        })
        .collect();
    let files: Vec<(GitStageKind, &Path, &str)> = made.iter().map(|(path, sha256, _)| (GitStageKind::BridgePack, path.as_path(), sha256.as_str())).collect();
    let tokens = Mutex::default();
    let sent = send_files(&flow, &files, &tokens).await.unwrap();
    assert_eq!(sent.len(), made.len());
    for (payload, (path, sha256, body)) in sent.iter().zip(&made) {
        assert_eq!(&payload.sha256, sha256, "{}", path.display());
        match &payload.token {
            Some(token) => assert!(engine.staged.lock().unwrap()[token] == *body, "{}", path.display()),
            None => assert_eq!(body.len(), 10, "{}", path.display()),
        }
    }
    assert_eq!(tokens.lock().unwrap().len(), made.len() - 1);
    assert_eq!(node.most.lock().unwrap().0, SEND_FILES_AT_ONCE as usize);
}

/// Files sent together never take a slow line for a quick one: there, one
/// piece is on its way at a time, as small as of a file sent alone, so a
/// tool's answer behind it is not held up as long as its caller waits. A
/// quick line soon carries whole mebibytes of several.
#[tokio::test(start_paused = true)]
async fn files_sent_together_go_one_small_piece_at_a_time_on_a_slow_line() {
    let tmp = Tmp::new();
    let engine = EngineNode { repos: HashMap::new(), dir: tmp.0.clone(), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(tmp.0.join("none.git"));
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let path = tmp.0.join("sent.pack");
    std::fs::write(&path, noise(6 << 20)).unwrap();
    let sha256 = sha256_file(&path).unwrap();
    let files = [(GitStageKind::BridgePack, path.as_path(), sha256.as_str()); SEND_FILES_AT_ONCE as usize + 1];
    let base64_of = |bytes: u64| bytes.div_ceil(3) as usize * 4;
    for (rate, at_once, largest) in [(50_000, 1, SEND_PIECE_FIRST), (50_000_000, SEND_FILES_AT_ONCE as usize, ATTACHMENT_PIECE_MOST)] {
        let node = SharedLineNode::new(&engine, rate);
        let sent = send_files(&project_flow(&store, &project, &origin, &node, &thread_n(69), false, 1), &files, &Mutex::default()).await.unwrap();
        assert_eq!(sent.len(), files.len());
        assert_eq!(node.largest.load(Ordering::SeqCst), base64_of(largest), "{rate} bytes a second");
        let (pieces, bytes) = *node.most.lock().unwrap();
        assert_eq!(pieces, at_once, "{rate} bytes a second");
        assert!((bytes as u64) < 30 * rate, "{rate} bytes a second: {bytes} ahead of an answer");
    }
}

/// An [`EngineNode`] that stops answering at the first piece of the `left`th
/// file staged from now (`hangs`: it never says so), and removes what it is
/// told to discard.
struct CutShortNode<'n> {
    node: &'n EngineNode,
    left: AtomicUsize,
    hangs: bool,
    hung: tokio::sync::Notify,
    discarded: Mutex<Vec<String>>,
}

impl NodeLink for CutShortNode<'_> {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        if matches!(&order, HubFrame::GitBundleStagePiece(piece) if piece.token.is_none()) && self.left.fetch_sub(1, Ordering::Relaxed) == 1 {
            return Box::pin(async move {
                if self.hangs {
                    self.hung.notify_one();
                    std::future::pending::<()>().await;
                }
                Err("the machine did not answer in time".to_owned())
            });
        }
        self.node.ask(order)
    }

    fn discard(&self, tokens: Vec<String>) {
        let mut staged = self.node.staged.lock().unwrap();
        for token in &tokens {
            assert!(staged.remove(token).is_some(), "only what was staged, each once");
        }
        self.discarded.lock().unwrap().extend(tokens);
    }
}

/// A fetch that ends before the machine is told to take what was staged for
/// it (refused midway, or its caller gone) has the machine remove it all;
/// one that lands discards nothing.
#[tokio::test]
async fn what_a_fetch_given_up_on_staged_is_discarded() {
    let tmp = Tmp::new();
    let (bare, dev, a, _) = lease_world(&tmp);
    bridge_split_at(&file_url(&bare), 1 << 20);
    for n in 0..4usize {
        std::fs::write(dev.join(format!("clip{n}.bin")), &noise((n + 1) * (700 << 10))[n * (700 << 10)..]).unwrap();
        sh(&dev, &["add", "."]);
        sh(&dev, &["commit", "-q", "-m", &format!("M{n}")]);
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let tip = sh(&dev, &["rev-parse", "HEAD"]);

    let thread = thread_n(67);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos: HashMap::from([(thread.clone(), a.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let cut_short = |left: usize, hangs: bool| CutShortNode { node: &engine, left: AtomicUsize::new(left), hangs, hung: tokio::sync::Notify::new(), discarded: Mutex::default() };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let args = json!({});
    let left = || std::fs::read_dir(store.scratch().unwrap()).unwrap().count();

    // Three packs and the commit itself: failed at the last of the four, and
    // at the first, which staged nothing. Nothing of the checkout moves.
    let was = || [&["for-each-ref"][..], &["rev-parse", "HEAD"], &["status", "--porcelain"]].map(|args| sh(&a, args));
    let before = was();
    for (at, staged) in [(4, 3), (2, 1), (1, 0)] {
        let node = cut_short(at, false);
        let why = git_fetch_with(&project_flow(&store, &project, &origin, &node, &thread, false, 1), &args, false, true).await.unwrap_err();
        assert!(why.contains("did not answer"), "{why}");
        assert_eq!(node.discarded.lock().unwrap().len(), staged, "failed at file {at}");
        assert!(engine.staged.lock().unwrap().is_empty());
        assert_eq!(left(), 0);
        assert_eq!(was(), before);
    }
    // Its caller gone while a piece was on its way: the two answered before
    // it, and the fourth not sent beside it.
    let node = cut_short(3, true);
    {
        let flow = project_flow(&store, &project, &origin, &node, &thread, false, 1);
        tokio::select! {
            done = git_fetch_with(&flow, &args, false, true) => panic!("it ended: {done:?}"),
            () = node.hung.notified() => {}
        }
    }
    assert_eq!(node.discarded.lock().unwrap().len(), 2);
    assert!(engine.staged.lock().unwrap().is_empty());
    assert_eq!(was(), before);
    // And one that lands.
    let node = cut_short(usize::MAX, false);
    let got = git_fetch_with(&project_flow(&store, &project, &origin, &node, &thread, false, 1), &args, false, true).await.unwrap();
    assert_eq!((got["commit"].as_str(), got["bridged_packs"].as_u64()), (Some(tip.as_str()), Some(3)), "{got}");
    assert!(node.discarded.lock().unwrap().is_empty() && engine.staged.lock().unwrap().is_empty());

    // No room on the hub to split one in: refused saying so, each time, with
    // nothing sent or left.
    let b = tmp.0.join("work/b");
    sh(&tmp.0, &["clone", "-q", "--depth=1", &file_url(&bare), b.to_str().unwrap()]);
    std::fs::write(dev.join("big.bin"), noise(3 << 20)).unwrap();
    sh(&dev, &["add", "."]);
    sh(&dev, &["commit", "-q", "-m", "big"]);
    commit(&dev, "after.txt", "after\n", "after");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let engine = EngineNode { repos: HashMap::from([(thread.clone(), b)]), dir: tmp.0.join("node"), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store { room: ScratchRoom::of(2 << 20, Duration::ZERO), ..Store::open(&tmp.0.join("small-hub")).unwrap() });
    for _ in 0..2 {
        let why = git_fetch_with(&project_flow(&store, &project, &origin, &engine, &thread, false, 1), &args, false, true).await.unwrap_err();
        assert!(why.starts_with(NO_SCRATCH_ROOM) && why.contains("fetch again in a few minutes"), "{why}");
        assert!(engine.staged.lock().unwrap().is_empty());
        assert_eq!(std::fs::read_dir(store.scratch().unwrap()).unwrap().count(), 0);
    }
}

/// Room for a bridge being split is what the hub's copies leave of the most
/// they may take, and what others being split asked for; one waits for it,
/// for a while.
#[test]
fn bridges_being_split_are_held_to_what_the_hubs_copies_leave() {
    let (tmp, on) = (Tmp::new(), AtomicBool::new(false));
    let dir = tmp.0.join("tmp");
    std::fs::create_dir_all(dir.join("bridge-packs-x/split")).unwrap();
    std::fs::write(dir.join("fetch-x"), vec![0u8; 300]).unwrap();
    std::fs::write(dir.join("bridge-packs-x/split/p-1.pack"), vec![0u8; 300]).unwrap();
    assert_eq!(bytes_in(&dir), 600);
    let room = ScratchRoom::of(1000, Duration::ZERO);
    let held = room.take(&dir, 300, &on).unwrap();
    assert!(room.take(&dir, 101, &on).err().unwrap().starts_with(NO_SCRATCH_ROOM));
    drop(room.take(&dir, 100, &on).unwrap());
    drop(held);
    drop(room.take(&dir, 400, &on).unwrap());
    // One that may take more than there ever is has all of it, alone.
    assert!(room.take(&dir, 5000, &on).is_err());
    std::fs::remove_dir_all(dir.join("bridge-packs-x")).unwrap();
    std::fs::remove_file(dir.join("fetch-x")).unwrap();
    drop(room.take(&dir, 5000, &on).unwrap());

    // Waited for: another split done, or a file gone.
    let room = ScratchRoom::of(1000, Duration::from_secs(30));
    std::fs::write(dir.join("fetch-y"), vec![0u8; 500]).unwrap();
    let held = room.take(&dir, 500, &on).unwrap();
    let waits = {
        let (room, dir) = (room.clone(), dir.clone());
        std::thread::spawn(move || room.take(&dir, 1000, &AtomicBool::new(false)).map(drop))
    };
    drop(held);
    std::fs::remove_file(dir.join("fetch-y")).unwrap();
    waits.join().unwrap().unwrap();
}

/// A fetch given up while its bridge waits for room is over at once: nothing
/// is written for it, and nothing is left. Work that goes on past whoever
/// asked for it keeps its lock and its folder until it ends.
#[tokio::test]
async fn a_bridge_given_up_ends_its_wait_and_keeps_its_lock_until_its_work_is_over() {
    let tmp = Tmp::new();
    let (bare, dev, a, _) = lease_world(&tmp);
    bridge_split_at(&file_url(&bare), 1 << 20);
    for n in 0..4usize {
        std::fs::write(dev.join(format!("clip{n}.bin")), &noise((n + 1) * (700 << 10))[n * (700 << 10)..]).unwrap();
        sh(&dev, &["add", "."]);
        sh(&dev, &["commit", "-q", "-m", &format!("M{n}")]);
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let thread = thread_n(69);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos: HashMap::from([(thread.clone(), a)]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let room = ScratchRoom::of(2 << 20, Duration::from_secs(600));
    let store = Arc::new(Store { room: room.clone(), ..Store::open(&tmp.0.join("hub")).unwrap() });
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let lock = cache_lock(&store.cache_path(project.as_str(), &file_url(&bare)));
    {
        let (flow, args) = (project_flow(&store, &project, &origin, &engine, &thread, false, 1), json!({}));
        tokio::select! {
            done = git_fetch_with(&flow, &args, false, true) => panic!("it ended: {done:?}"),
            // Looked at before the fetch is given up, which lets it go.
            () = async {
                room.waits.notified().await;
                assert!(lock.try_lock().is_err(), "held while it waits");
            } => {}
        }
    }
    drop(tokio::time::timeout(Duration::from_secs(20), lock.lock()).await.expect("its wait is over with it"));
    assert_eq!(std::fs::read_dir(store.scratch().unwrap()).unwrap().count(), 0);
    // One look: a second while the first is held would wait for ever.
    let (bytes, done) = {
        let asked = room.asked();
        (asked.bytes, asked.done)
    };
    assert_eq!((bytes, done), (0, 0));

    let packs = tmp.0.join("packs");
    let (go, told) = std::sync::mpsc::channel::<()>();
    let work = {
        let packs = packs.clone();
        move || {
            told.recv().unwrap();
            std::fs::create_dir_all(packs.join("split")).map_err(|e| e.to_string())
        }
    };
    let held = (RemovedDir(packs.clone()), lock.clone().lock_owned().await);
    assert!(tokio::time::timeout(Duration::from_millis(50), blocking_with(held, work)).await.is_err(), "given up midway");
    assert!(lock.try_lock().is_err(), "its work goes on");
    go.send(()).unwrap();
    drop(tokio::time::timeout(Duration::from_secs(20), lock.lock()).await.expect("let go as its work ends"));
    assert!(!packs.exists(), "what it wrote goes with it");
}

/// Gives `call` up once origin's git is at work for it, which answers nothing
/// while its HEAD is a pipe no one has written to: the cache's `lock` stays
/// held until origin has answered after all and git is done in the cache.
#[cfg(unix)]
async fn given_up_as_origin_is_read(bare: &Path, lock: &tokio::sync::Mutex<()>, what: &str, call: impl Future<Output = Result<Value, String>>) {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let head = bare.join("HEAD");
    let real = std::fs::read(&head).unwrap();
    std::fs::remove_file(&head).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&head).status().unwrap().success());
    let asked = async {
        loop {
            // Opened only once git reads the other end.
            match std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(&head) {
                Ok(pipe) => break pipe,
                Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        }
    };
    let mut origin_reads = tokio::select! {
        done = call => panic!("{what} ended: {done:?}"),
        asked = tokio::time::timeout(Duration::from_secs(20), asked) => asked.unwrap_or_else(|_| panic!("{what} never asked origin")),
    };
    // Looked at now, judged once origin has answered: git is never left
    // waiting on a pipe by a test that failed.
    let held = lock.try_lock().is_err();
    std::fs::remove_file(&head).unwrap();
    std::fs::write(&head, &real).unwrap();
    origin_reads.write_all(&real).unwrap();
    drop(origin_reads);
    assert!(held, "{what}: git is still at work in the cache");
    drop(tokio::time::timeout(Duration::from_secs(20), lock.lock()).await.unwrap_or_else(|_| panic!("{what}: let go as its work ends")));
}

/// Nor does a fetch given up while its commit is brought from origin: the
/// cache stays locked until git is done in it, and the bundle git made goes
/// with the work, with no one left to send it.
#[cfg(unix)]
#[tokio::test]
async fn a_fetch_given_up_keeps_its_lock_until_origin_has_answered_and_leaves_no_bundle() {
    let tmp = Tmp::new();
    let (bare, _, a, _) = lease_world(&tmp);
    let thread = thread_n(70);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos: HashMap::from([(thread.clone(), a)]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let cache = store.cache_path(project.as_str(), &file_url(&bare));
    let lock = cache_lock(&cache);
    let (flow, args) = (project_flow(&store, &project, &origin, &engine, &thread, false, 1), json!({ "branch": "main" }));
    given_up_as_origin_is_read(&bare, &lock, "a fetch", git_fetch_with(&flow, &args, false, true)).await;
    let main = sh(&bare, &["rev-parse", "refs/heads/main"]);
    assert_eq!(sh(&cache, &["cat-file", "-t", &main]), "commit", "its work went on to the end");
    assert_eq!(std::fs::read_dir(store.scratch().unwrap()).unwrap().count(), 0, "its bundle went with it");
    assert!(engine.staged.lock().unwrap().is_empty());
}

/// Nor does a push, a deletion, a batch of them, or a tag pushed or deleted:
/// each keeps the cache locked until its git is done, on origin too.
#[cfg(unix)]
#[tokio::test]
async fn a_push_or_deletion_given_up_keeps_its_lock_until_its_git_is_done() {
    let w = GoneWorld::new(&["wip/feat-x", "wip/feat-y", "wip/feat-z"]).await;
    sh(&w.dev, &["tag", "snap-1"]);
    sh(&w.dev, &["push", "-q", "origin", "refs/tags/snap-1"]);
    let (main, c1) = (sh(&w.bare, &["rev-parse", "refs/heads/main"]), w.last("wip/feat-x").new);
    let lock = cache_lock(&w.store.cache_path(w.project.as_str(), &file_url(&w.bare)));
    let hive = |now: i64| Flow { policy: PushPolicy::AnyBranch, ..w.flow(now) };

    // As the lock is let go, origin has what each was asked for.
    let (flow, args) = (w.flow(3), json!({ "handoff": "gho_1", "remote_branch": "wip/feat-new" }));
    given_up_as_origin_is_read(&w.bare, &lock, "a push", push_with(&flow, &args, "ghp_up".into())).await;
    assert_eq!(on_origin(&w.bare, "wip/feat-new"), Some(c1));

    let (flow, args) = (w.flow(4), json!({ "remote_branch": "wip/feat-x" }));
    given_up_as_origin_is_read(&w.bare, &lock, "a deletion", delete_with(&flow, &args, "ghd_x".into())).await;
    assert_eq!(on_origin(&w.bare, "wip/feat-x"), None);

    let (flow, args) = (w.flow(5), json!({ "remote_branches": ["wip/feat-y", "wip/feat-z"] }));
    given_up_as_origin_is_read(&w.bare, &lock, "a batch deletion", delete_with(&flow, &args, "ghd_b".into())).await;
    assert_eq!((on_origin(&w.bare, "wip/feat-y"), on_origin(&w.bare, "wip/feat-z")), (None, None));

    let (flow, args) = (hive(6), json!({ "action": "push", "tag": "snap-2", "commit": main }));
    given_up_as_origin_is_read(&w.bare, &lock, "a tag's push", tag_with(&flow, &args)).await;
    assert_eq!(tag_on(&w.bare, "snap-2"), Some(main));

    let (flow, args) = (hive(7), json!({ "action": "delete", "tag": "snap-1" }));
    given_up_as_origin_is_read(&w.bare, &lock, "a tag's deletion", tag_with(&flow, &args)).await;
    assert_eq!(tag_on(&w.bare, "snap-1"), None);
}

/// An [`EngineNode`] whose every base check ends with the hub's bundle at
/// `bundle` let go, as the hub's budget may take one at any time.
struct EvictingNode<'n> {
    node: &'n EngineNode,
    bundle: PathBuf,
}

impl NodeLink for EvictingNode<'_> {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        let checked = matches!(order, HubFrame::GitBundleCheckBase(_));
        let answer = self.node.answer(order);
        if checked {
            std::fs::remove_file(&self.bundle).unwrap();
        }
        Box::pin(async move { answer })
    }
}

/// A bundle let go for space once its fetch had checked it, before it is
/// sent (as its bridge is cut, or with none to cut): said as one gone before,
/// never as the file the hub could not open. Whatever else went wrong with
/// a bundle still there is said as it is.
#[tokio::test]
async fn a_bundle_let_go_midway_through_its_fetch_is_said_to_be_gone() {
    let tmp = Tmp::new();
    let (bare, dev, a, _) = lease_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    // One checkout holds the handoff's base; one, cut shallow past it, does
    // not, and is bridged.
    let (holds, lacks) = (tmp.0.join("holds"), tmp.0.join("lacks"));
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), holds.to_str().unwrap()]);
    for n in 1..=2 {
        commit(&dev, "other.txt", &format!("{n}\n"), &format!("B{n}"));
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    sh(&tmp.0, &["clone", "-q", "--depth=1", &file_url(&bare), lacks.to_str().unwrap()]);
    let (from, full, shallow) = (thread_n(71), thread_n(72), thread_n(74));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let repos = HashMap::from([(from.clone(), a), (full.clone(), holds), (shallow.clone(), lacks)]);
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare);
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    publish_with(&project_flow(&store, &project, &origin, &node, &from, false, 1), &json!({}), "gho_1".into()).await.unwrap();
    let kept = store.bundle_path(project.as_str(), "gho_1");
    let bytes = std::fs::read(&kept).unwrap();
    let evicting = EvictingNode { node: &node, bundle: kept.clone() };
    for (thread, bridged) in [(&full, false), (&shallow, true)] {
        let why = fetch_with(&project_flow(&store, &project, &origin, &evicting, thread, false, 2), &json!({ "handoff": "gho_1" })).await.unwrap_err();
        assert_eq!(why, "handoff gho_1's bundle is gone from the hub: publish it again", "bridged: {bridged}");
        assert!(node.staged.lock().unwrap().is_empty());
        // Kept again, the same fetch lands.
        std::fs::write(&kept, &bytes).unwrap();
        let fetched = fetch_with(&project_flow(&store, &project, &origin, &node, thread, false, 3), &json!({ "handoff": "gho_1" })).await.unwrap();
        assert_eq!((fetched["commit"].as_str(), fetched["bridged"].as_bool()), (Some(c1.as_str()), Some(bridged)), "{fetched}");
    }
    let handoff = resolve(&store, project.as_str(), Some("gho_1"), None, None, 4).unwrap();
    assert_eq!(gone_or(&kept, &handoff, "the machine is offline".into()), "the machine is offline");
}

/// What a hub that stopped midway left goes as the next one starts, however
/// new it is, before that one takes any call: a key's folder above all. The
/// caches and the kept bundles stay.
#[test]
fn what_the_last_hub_left_on_the_way_goes_as_the_hub_starts() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let cache = store.cache_path("prj_a", "https://github.com/o/r");
    let beside = cache.parent().unwrap().to_path_buf();
    let scratch = store.scratch().unwrap();
    let left = [beside.join(".pill-askpass-x"), beside.join(format!("{JOINED_PREFIX}x")), scratch.join("bridge-packs-x")];
    for dir in left.iter().chain([&cache]) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("key"), "k").unwrap();
    }
    let (file, bundle) = (scratch.join("fetch-x"), store.bundle_path("prj_a", "gho_1"));
    std::fs::create_dir_all(bundle.parent().unwrap()).unwrap();
    for file in [&file, &bundle] {
        std::fs::write(file, "x").unwrap();
    }
    // On an hour's round it is too new to go.
    store.sweep(1).unwrap();
    assert!(left.iter().all(|dir| dir.exists()) && file.exists());
    clear_left_at_start(&tmp.0);
    assert!(!left.iter().any(|dir| dir.exists()) && !file.exists());
    assert!(cache.join("key").exists() && bundle.exists());
}

/// One commit past what a machine from before takes staged is fetched by one
/// that takes more, and refused to the other with what would bring it.
#[tokio::test]
async fn git_fetch_of_one_large_commit_goes_to_a_machine_that_takes_a_larger_file() {
    let tmp = Tmp::new();
    let (bare, dev, a, _) = lease_world(&tmp);
    std::fs::write(dev.join("film.bin"), noise(2 << 20)).unwrap();
    sh(&dev, &["add", "."]);
    sh(&dev, &["commit", "-q", "-m", "film"]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    let tip = sh(&dev, &["rev-parse", "HEAD"]);
    let url = file_url(&bare);
    fetch_at_most(&url, 1 << 20, 1 << 10);
    TEST_FETCH_MULTIPACK_MOST.get_or_init(Default::default).lock().unwrap().insert(url.clone(), 4 << 20);

    let thread = thread_n(66);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos: HashMap::from([(thread.clone(), a.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let node = KindNode { node: &engine, kinds: Mutex::default() };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let flow = |takes: bool| Flow { takes_bridge_multipack: takes, ..project_flow(&store, &project, &origin, &node, &thread, false, 1) };
    let why = git_fetch_with(&flow(false), &json!({}), false, true).await.unwrap_err();
    assert!(why.contains("one commit of 3 MiB, over the 1 MiB a fetch carries") && why.contains("from before git_bridge_multipack: update it to take one commit of up to 1024 MiB, or start a fresh cloud sandbox thread"), "{why}");
    assert!(node.staged().is_empty());
    let got = git_fetch_with(&flow(true), &json!({}), false, true).await.unwrap();
    assert_eq!(got["commit"].as_str(), Some(tip.as_str()), "{got}");
    assert_eq!(node.staged(), [GitStageKind::BridgePack]);
    // Past even that, updating brings nothing: not said.
    TEST_FETCH_MULTIPACK_MOST.get().unwrap().lock().unwrap().insert(url, 1 << 20);
    let why = git_fetch_with(&flow(false), &json!({}), false, true).await.unwrap_err();
    assert!(why.ends_with("a fetch carries: fetch it with git where origin's key is, or keep large files in Git LFS or in smaller commits"), "{why}");
    // Nor to one updated already.
    let why = git_fetch_with(&flow(true), &json!({}), false, true).await.unwrap_err();
    assert!(why.ends_with("a fetch carries: fetch it with git where origin's key is, or keep large files in Git LFS or in smaller commits"), "{why}");
    assert!(node.staged().is_empty());
}

/// One commit past what a machine takes as a bridge's pack is staged as the
/// bundle it takes larger, and lands.
#[tokio::test]
async fn git_fetch_of_one_commit_past_a_pack_is_staged_as_a_bundle_and_lands() {
    let tmp = Tmp::new();
    let (bare, dev, a, _) = lease_world(&tmp);
    std::fs::write(dev.join("film.bin"), noise(2 << 20)).unwrap();
    sh(&dev, &["add", "."]);
    sh(&dev, &["commit", "-q", "-m", "film"]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    let tip = sh(&dev, &["rev-parse", "HEAD"]);
    let url = file_url(&bare);
    fetch_at_most(&url, 4 << 20, 1 << 10);
    fetch_pack_at_most(&url, 1 << 20);

    let thread = thread_n(84);
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos: HashMap::from([(thread.clone(), a.clone())]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let node = KindNode { node: &engine, kinds: Mutex::default() };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let got = git_fetch_with(&project_flow(&store, &project, &origin, &node, &thread, false, 1), &json!({}), false, true).await.unwrap();
    assert_eq!((got["commit"].as_str(), got["target_ref"].as_str()), (Some(tip.as_str()), Some("refs/remotes/origin/main")), "{got}");
    assert_eq!(node.staged(), [GitStageKind::Bundle]);
    assert_eq!(sh(&a, &["rev-parse", "refs/remotes/origin/main"]), tip);
    assert_eq!(sh(&a, &["cat-file", "-s", "refs/remotes/origin/main:film.bin"]), (2 << 20).to_string());
    sh(&a, &["fsck", "--full", "--no-progress"]);
    assert!(engine.staged.lock().unwrap().is_empty());
    assert_eq!(std::fs::read_dir(store.scratch().unwrap()).unwrap().count(), 0);
}

/// An [`EngineNode`] from before bundles were taken larger: one staged past
/// `most` bytes is removed and refused, in a node's own words, and what it is
/// told to discard is removed too.
struct SmallBundleNode<'n> {
    node: &'n EngineNode,
    most: usize,
    /// The bundles it refused, by their tokens.
    refused: Mutex<Vec<String>>,
    discarded: Mutex<Vec<String>>,
}

impl NodeLink for SmallBundleNode<'_> {
    fn ask<'a>(&'a self, order: HubFrame) -> Pin<Box<dyn Future<Output = Result<NodeFrame, String>> + Send + 'a>> {
        let (bundle, id) = match &order {
            HubFrame::GitBundleStagePiece(piece) => (piece.kind == GitStageKind::Bundle, piece.id.clone()),
            _ => (false, String::new()),
        };
        let answer = self.node.answer(order);
        if let (true, Ok(NodeFrame::GitBundleStaged(GitBundleStaged { token: Some(token), received, .. }))) = (bundle, &answer) {
            if *received > self.most as u64 {
                self.node.staged.lock().unwrap().remove(token);
                self.refused.lock().unwrap().push(token.clone());
                let error = Some(format!("{}{} MiB", pill_proto::wire::GIT_STAGED_MOST_REFUSAL, self.most >> 20));
                return Box::pin(async move { Ok(NodeFrame::GitBundleStaged(GitBundleStaged { id, error, ..Default::default() })) });
            }
        }
        Box::pin(async move { answer })
    }

    fn discard(&self, tokens: Vec<String>) {
        let mut staged = self.node.staged.lock().unwrap();
        for token in &tokens {
            assert!(staged.remove(token).is_some() || self.refused.lock().unwrap().contains(token), "only what was staged, each once");
        }
        self.discarded.lock().unwrap().extend(tokens);
    }
}

/// A machine that takes several packs yet a smaller bundle refuses one
/// midway: a `git_fetch` and a `branch_fetch` both say what to do about it,
/// what was staged beside it is discarded, and nothing moves or is left.
#[tokio::test]
async fn a_bundle_refused_for_its_size_midway_says_what_to_do_and_leaves_nothing_staged() {
    let tmp = Tmp::new();
    let (bare, dev, a, _) = lease_world(&tmp);
    let url = file_url(&bare);
    // The history under the tip, a bridge of its own, and a tip whose bundle
    // is past what the machine takes of one.
    std::fs::write(dev.join("clip.bin"), noise(700 << 10)).unwrap();
    sh(&dev, &["add", "."]);
    sh(&dev, &["commit", "-q", "-m", "clip"]);
    std::fs::write(dev.join("film.bin"), &noise(4 << 20)[1 << 20..]).unwrap();
    sh(&dev, &["add", "."]);
    sh(&dev, &["commit", "-q", "-m", "film"]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    fetch_at_most(&url, 8 << 20, 1 << 10);
    fetch_pack_at_most(&url, 1 << 20);
    // And a handoff as large, on history the checkout lacks too.
    let publisher = tmp.0.join("work/publisher");
    sh(&tmp.0, &["clone", "-q", "--depth=1", &url, publisher.to_str().unwrap()]);
    sh(&publisher, &["checkout", "-q", "-b", "feat/large"]);
    std::fs::write(publisher.join("mine.bin"), &noise(8 << 20)[5 << 20..]).unwrap();
    sh(&publisher, &["add", "."]);
    sh(&publisher, &["commit", "-q", "-m", "mine"]);

    let (thread, from) = (thread_n(85), thread_n(86));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let engine = EngineNode { repos: HashMap::from([(thread.clone(), a.clone()), (from.clone(), publisher)]), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    publish_with(&project_flow(&store, &project, &origin, &engine, &from, false, 1), &json!({}), "gho_large".into()).await.unwrap();

    let was = || [&["for-each-ref"][..], &["rev-parse", "HEAD"], &["status", "--porcelain"]].map(|args| sh(&a, args));
    let before = was();
    for handoff in [false, true] {
        let node = SmallBundleNode { node: &engine, most: 1 << 20, refused: Mutex::default(), discarded: Mutex::default() };
        let flow = project_flow(&store, &project, &origin, &node, &thread, false, 2);
        let why = if handoff { fetch_with(&flow, &json!({ "handoff": "gho_large" })).await } else { git_fetch_with(&flow, &json!({}), false, true).await }.unwrap_err();
        assert_eq!(why, "a staged file holds at most 1 MiB; this machine runs an older pill.dev: update it to take up to 1024 MiB, or start a fresh cloud sandbox thread, which begins with the latest commit of each project repository's default branch (up to 1024 MiB each), then fetch again there", "handoff: {handoff}");
        let (refused, discarded) = (node.refused.lock().unwrap().clone(), node.discarded.lock().unwrap().clone());
        assert_eq!(refused.len(), 1, "sent no further once refused");
        // Its own, and the bridge's pack if that was under way by then.
        assert!(discarded.contains(&refused[0]), "handoff: {handoff}: {refused:?} {discarded:?}");
        assert!(engine.staged.lock().unwrap().is_empty());
        assert_eq!(std::fs::read_dir(store.scratch().unwrap()).unwrap().count(), 0);
        assert_eq!(was(), before);
    }
}

/// Each refusal for size says what to do next, once: what one of
/// unshallowing says already is not said again, and any other failure is
/// left as it is.
#[test]
fn a_refusal_for_size_says_what_to_do_next() {
    let unshallow = "unshallowing this repository would exceed the 128 MiB the hub carries: unshallow where origin's key is (e.g., CI fetch-depth: 0)";
    let most = GIT_HANDOFF_BRIDGE_TOTAL_MOST;
    assert_eq!(past_bridge_bytes(unshallow, true, most), unshallow);
    let why = past_bridge_bytes(unshallow, false, most);
    assert!(why.contains("update it to take up to 1024 MiB") && why.contains("fresh cloud sandbox thread") && why.matches("where origin's key is").count() == 1, "{why}");
    let file = "one file in the bridge packs to 600 MiB, past the 512 MiB the hub sends in one pack";
    assert_eq!(past_bridge_bytes(file, true, most), format!("{file}: {PAST_ANY_MACHINE}"));

    // Updating is said up to twice what an updated machine takes (git may
    // pack it smaller), and no further.
    let bridge = |mib: u64| format!("the bridge would be \u{2248}{mib} MiB, past the 128 MiB the hub sends");
    let why = past_bridge_bytes(&bridge(2048), false, most);
    assert!(why.contains("update it to take up to 1024 MiB") && why.ends_with("then fetch again there, or fetch it with git where origin's key is"), "{why}");
    assert_eq!(past_bridge_bytes(&bridge(2049), false, most), format!("{}: {PAST_ANY_MACHINE}", bridge(2049)));
    let unshallow = |mib: u64| format!("unshallowing this repository would exceed the 128 MiB the hub carries (\u{2248}{mib} MiB on disk): unshallow where origin's key is (e.g., CI fetch-depth: 0)");
    assert!(past_bridge_bytes(&unshallow(2048), false, most).contains("update it to take up to 1024 MiB"));
    assert_eq!(past_bridge_bytes(&unshallow(2049), false, most), unshallow(2049));

    // A machine that takes several packs, yet a bundle of 32 MiB alone. Its
    // words are those of nodes already out there: written out, never taken
    // from the constant, which must stay as they say it.
    let why = past_staged_bundle("a staged file holds at most 32 MiB".into());
    assert!(why.starts_with("a staged file holds at most 32 MiB; this machine runs an older pill.dev: update it to take up to 1024 MiB, or start a fresh cloud sandbox thread"), "{why}");
    assert_eq!(past_staged_bundle("the staged file is gone (it waited too long): fetch again".into()), "the staged file is gone (it waited too long): fetch again");
}

/// A folder of packs a hub that stopped midway left is swept once stale,
/// as any file is.
#[test]
fn a_stale_folder_of_packs_is_swept() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0.join("hub")).unwrap();
    let (old, new) = (store.scratch().unwrap().join("bridge-packs-old"), store.scratch().unwrap().join("bridge-packs-new"));
    for dir in [&old, &new] {
        std::fs::create_dir_all(dir.join("split")).unwrap();
        std::fs::write(dir.join("split/p-1.pack"), "x").unwrap();
    }
    std::fs::File::open(&old).unwrap().set_modified(std::time::SystemTime::now() - STALE * 2).unwrap();
    store.sweep(1).unwrap();
    assert!(!old.exists() && new.exists());
}

/// A bundle no handoff is kept for is swept once stale: one whose hub
/// stopped before its row was in, or before it was removed with its row. One
/// that is kept stays however old, as does one too new, and nothing else of
/// the store's is taken for one.
#[test]
fn a_stale_bundle_no_handoff_is_kept_for_is_swept() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0.join("hub")).unwrap();
    for (id, project) in [("gho_kept", "prj_a"), ("gho_expired", "prj_a"), ("gho_lost", "prj_b")] {
        keep(&store, &tmp, &Handoff { bundle_bytes: 3, ..handoff(id, project, "feat/x", &"1".repeat(40), 1) });
    }
    let (kept, lost) = (store.bundle_path("prj_a", "gho_kept"), store.bundle_path("prj_b", "gho_lost"));
    store.db().execute("DELETE FROM git_handoffs WHERE id = 'gho_lost'", []).unwrap();
    // Of a kept handoff's id, in another project's folder.
    let (never, astray, new) = (store.bundle_path("prj_a", "gho_never"), store.bundle_path("prj_b", "gho_kept"), store.bundle_path("prj_b", "gho_new"));
    let others = [store.cache_path("prj_a", "https://github.com/o/r").join("x.bundle"), store.root.join("cache/x.bundle"), store.bundle_path("prj_a", "gho_note").with_extension("txt"), store.root.join("x.bundle")];
    for file in others.iter().chain([&never, &astray, &new]) {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "x").unwrap();
    }
    let long_ago = std::time::SystemTime::now() - STALE * 2;
    for file in others.iter().chain([&kept, &lost, &never, &astray]) {
        std::fs::File::options().write(true).open(file).unwrap().set_modified(long_ago).unwrap();
    }
    #[cfg(unix)]
    let linked = {
        let (outside, link) = (tmp.0.join("outside"), store.root.join("prj_link"));
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("gho_1.bundle"), "x").unwrap();
        std::fs::File::options().write(true).open(outside.join("gho_1.bundle")).unwrap().set_modified(long_ago).unwrap();
        std::os::unix::fs::symlink(&outside, link).unwrap();
        outside.join("gho_1.bundle")
    };
    store.db().execute("UPDATE git_handoffs SET expires_at = 2 WHERE id = 'gho_expired'", []).unwrap();
    assert_eq!(store.sweep(3).unwrap(), 1, "the expired one alone is counted");
    for gone in [&lost, &never, &astray, &store.bundle_path("prj_a", "gho_expired")] {
        assert!(!gone.exists(), "{}", gone.display());
    }
    for stays in others.iter().chain([&kept, &new]) {
        assert!(stays.exists(), "{}", stays.display());
    }
    #[cfg(unix)]
    assert!(linked.exists(), "no link is followed");
    assert_eq!(kept_ids(&store), ["gho_kept"]);
}

/// Work built on a history origin has since replaced never goes up from the
/// hub's cache, which still holds that history: not as a new branch, a
/// replace or a tag, a worker's or the Hive's, nor once a stray branch puts
/// the old history back on origin. Rebased onto the new `main`, it does.
#[tokio::test]
async fn work_on_a_replaced_history_is_never_pushed_or_tagged_until_it_is_rebased() {
    let tmp = Tmp::new();
    let (bare, dev, a, b0) = lease_world(&tmp);
    let (worker, hive) = (thread_n(61), thread_n(62));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let repos = [&worker, &hive].into_iter().map(|t| (t.clone(), a.clone())).collect();
    let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let w = |now: i64| flow_of(&store, &project, &origin, &node, &worker, false, now);
    let h = |now: i64| flow_of(&store, &project, &origin, &node, &hive, true, now);
    let cache = store.cache_path(project.as_str(), &file_url(&bare));
    let git = Git::default();

    // Before: a push and a tag at an old commit both go up, the cache warm.
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    publish_with(&w(1), &json!({}), "gho_before".into()).await.unwrap();
    push_with(&w(2), &json!({ "handoff": "gho_before", "remote_branch": "wip/before" }), "ghp_0".into()).await.unwrap();
    tag_with(&h(2), &json!({ "action": "push", "tag": "snap-before", "commit": c1 })).await.unwrap();
    let c2 = commit(&a, "x.txt", "x\ny\n", "C2");
    publish_with(&w(3), &json!({}), "gho_old".into()).await.unwrap();

    let new0 = cut_over(&dev);
    sh(&dev, &["push", "-q", "origin", "--delete", "wip/before", "snap-before"]);

    // Fast-forwards of branches yet to be made.
    let why = push_with(&w(4), &json!({ "handoff": "gho_old", "remote_branch": "wip/w" }), "ghp_no".into()).await.unwrap_err();
    assert!(why.contains("not on origin"), "{why}");
    let why = push_with(&h(4), &json!({ "handoff": "gho_old", "remote_branch": "wip/h" }), "ghp_no".into()).await.unwrap_err();
    assert!(why.contains("not on origin"), "{why}");
    assert!(git.has_commit(&cache, &b0) && git.has_commit(&cache, &c1), "the cache still holds the old history");
    // Tags: at an old commit, and at the old handoff.
    for commit in [&b0, &c1] {
        let why = tag_with(&h(5), &json!({ "action": "push", "tag": "snap-old", "commit": commit })).await.unwrap_err();
        assert!(why.contains("origin holds no commit"), "{why}");
    }
    let why = tag_with(&h(5), &json!({ "action": "push", "tag": "snap-old", "handoff_id": "gho_old" })).await.unwrap_err();
    assert!(why.contains("not on origin"), "{why}");
    assert_eq!(taken_in(&cache), "");
    assert_eq!(sh(&bare, &["for-each-ref", "--format=%(refname)"]), "refs/heads/main");

    // Fetched, rebased, published again: pushed, and tagged.
    git_fetch_with(&w(6), &json!({}), false, true).await.unwrap();
    sh(&a, &["rebase", "-q", "--onto", "refs/remotes/origin/main", &b0, "feat/x"]);
    let clean = sh(&a, &["rev-parse", "HEAD"]);
    publish_with(&w(7), &json!({}), "gho_new".into()).await.unwrap();
    push_with(&w(8), &json!({ "handoff": "gho_new", "remote_branch": "wip/w" }), "ghp_1".into()).await.unwrap();
    push_with(&h(8), &json!({ "handoff": "gho_new", "remote_branch": "wip/h" }), "ghp_2".into()).await.unwrap();
    tag_with(&h(8), &json!({ "action": "push", "tag": "snap-new", "handoff_id": "gho_new" })).await.unwrap();
    tag_with(&h(8), &json!({ "action": "push", "tag": "snap-root", "commit": new0 })).await.unwrap();
    assert_eq!((on_origin(&bare, "wip/w"), on_origin(&bare, "wip/h")), (Some(clean.clone()), Some(clean.clone())));
    assert_eq!((tag_on(&bare, "snap-new"), tag_on(&bare, "snap-root")), (Some(clean.clone()), Some(new0)));

    // Replaces of them, leased right; then all of it again with the old
    // history on origin under a stray branch, which `main` never shared.
    for (now, stray, said) in [(9, false, "not on origin"), (10, true, "shares no history with origin's default branch `main`")] {
        if stray {
            sh(&dev, &["push", "-q", "origin", &format!("{b0}:refs/heads/wip/stray")]);
            for (flow, branch) in [(w(now), "wip/w2"), (h(now), "wip/h2")] {
                let why = push_with(&flow, &json!({ "handoff": "gho_old", "remote_branch": branch }), "ghp_no".into()).await.unwrap_err();
                assert!(why.contains(said), "{branch}: {why}");
                assert_eq!(on_origin(&bare, branch), None);
            }
            let why = tag_with(&h(now), &json!({ "action": "push", "tag": "snap-old", "handoff_id": "gho_old" })).await.unwrap_err();
            assert!(why.contains(said), "{why}");
        }
        for (flow, branch) in [(w(now), "wip/w"), (h(now), "wip/h")] {
            let why = push_with(&flow, &json!({ "handoff": "gho_old", "remote_branch": branch, "force_with_lease": clean }), "ghp_no".into()).await.unwrap_err();
            assert!(why.contains(said), "{branch}: {why}");
            assert_eq!(on_origin(&bare, branch).as_deref(), Some(clean.as_str()), "left as it was");
        }
    }
    assert_eq!(tag_on(&bare, "snap-old"), None);
    assert!(!git.has_commit(&bare, &c2), "origin was never sent the old work");
    assert_eq!(taken_in(&cache), "", "nothing taken in is left");

    // Origin's `HEAD` at a branch it does not have, as an empty origin's is:
    // it is not empty, so nothing goes up unchecked.
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/unborn"]);
    for flow in [w(11), h(11)] {
        let why = push_with(&flow, &json!({ "handoff": "gho_new", "remote_branch": "wip/unborn" }), "ghp_no".into()).await.unwrap_err();
        assert!(why.contains("names no default branch"), "{why}");
    }
    let why = tag_with(&h(11), &json!({ "action": "push", "tag": "snap-unborn", "handoff_id": "gho_new" })).await.unwrap_err();
    assert!(why.contains("names no default branch"), "{why}");
    assert_eq!((on_origin(&bare, "wip/unborn"), tag_on(&bare, "snap-unborn"), taken_in(&cache)), (None, None, String::new()));

    // Origin's `HEAD` naming no branch: no telling what a push must share,
    // so the Hive's is refused as a worker's is.
    sh(&bare, &["update-ref", "--no-deref", "HEAD", &clean]);
    for flow in [w(11), h(11)] {
        let why = push_with(&flow, &json!({ "handoff": "gho_new", "remote_branch": "wip/detached" }), "ghp_no".into()).await.unwrap_err();
        assert!(why.contains("could not be determined"), "{why}");
    }
    assert_eq!(on_origin(&bare, "wip/detached"), None);
}

/// Old work with origin's new `main` merged into it, fetched, merged and
/// published as an agent would, puts none of the old history on origin: not
/// what only the hub's cache still holds (a shallow checkout's), nor what
/// the handoff carries itself (a full one's); and by no way up. The work
/// alone, replayed onto the new `main`, goes.
///
/// A `main` rewritten above a root it keeps is told apart only while the
/// checkout lacks what was dropped: fetched with git itself here, as
/// `git_fetch` bridges a shallow checkout with it from the hub's cache, and
/// a handoff that carries it reads as new work
/// ([`pill_git_handoff::Git::import_bundle`]).
#[tokio::test]
async fn old_work_merged_with_the_new_main_never_brings_the_old_history_up() {
    for afresh in [true, false] {
        let tmp = Tmp::new();
        let (bare, dev, _, b0) = lease_world(&tmp);
        // A secret put in and taken out again, before origin is replaced.
        let secret = commit(&dev, "secret.txt", "hunter2\n", "secret in");
        sh(&dev, &["rm", "-q", "secret.txt"]);
        sh(&dev, &["commit", "-q", "-m", "secret out"]);
        sh(&dev, &["push", "-q", "origin", "main"]);
        let work = tmp.0.join("work");
        let clone = |name: &str, depth: &[&str]| {
            let (at, url) = (work.join(name), file_url(&bare));
            let mut args = vec!["clone", "-q"];
            args.extend(depth);
            args.extend([url.as_str(), at.to_str().unwrap()]);
            sh(&work, &args);
            at
        };
        let mut checkouts = vec![(thread_n(63), clone("shallow", &["--depth=1"]), "not on origin")];
        if afresh {
            checkouts.push((thread_n(64), clone("full", &[]), "joins an unrelated history"));
        }
        let hive = thread_n(65);
        let scratch = tmp.0.join("node");
        std::fs::create_dir_all(&scratch).unwrap();
        let repos = checkouts.iter().map(|(thread, at, _)| (thread.clone(), at.clone())).chain([(hive.clone(), dev.clone())]).collect();
        let node = EngineNode { repos, dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
        let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
        let origin = LocalOrigin(bare.clone());
        let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
        let cache = store.cache_path(project.as_str(), &file_url(&bare));
        let git = Git::default();
        let h = |now: i64| flow_of(&store, &project, &origin, &node, &hive, true, now);

        // The cache warm on the old history; then origin forgets it.
        git_fetch_with(&h(1), &json!({}), false, true).await.unwrap();
        let new = if afresh {
            cut_over(&dev)
        } else {
            sh(&dev, &["checkout", "-q", "-b", "fresh", &b0]);
            let new = commit(&dev, "new.txt", "new\n", "N");
            sh(&dev, &["push", "-q", "--force", "origin", "fresh:main"]);
            new
        };
        sh(&dev, &["push", "-q", "origin", "fresh:wip/lease"]);
        sh(&bare, &["gc", "-q", "--prune=now"]);
        assert!(git.has_commit(&cache, &secret) && !git.has_commit(&bare, &secret));

        for (nth, (thread, at, said)) in checkouts.iter().enumerate() {
            let w = |now: i64| flow_of(&store, &project, &origin, &node, thread, false, now);
            sh(at, &["checkout", "-q", "-b", "feat/m"]);
            let mine = commit(at, "work.txt", "work\n", "work");
            if afresh {
                git_fetch_with(&w(2), &json!({}), false, true).await.unwrap();
            } else {
                sh(at, &["fetch", "-q", "origin"]);
                assert!(!git.has_commit(at, &secret));
            }
            sh(at, &["merge", "-q", "--allow-unrelated-histories", "-m", "merge main", "refs/remotes/origin/main"]);
            let id = format!("gho_m{thread}");
            let published = publish_with(&w(3), &json!({}), id.clone()).await.unwrap();
            assert_eq!(published["base_commit"].as_str(), Some(new.as_str()), "{published}");

            let ways = [
                push_with(&w(4), &json!({ "handoff": id, "remote_branch": "wip/w" }), "ghp_no".into()).await,
                push_with(&h(4), &json!({ "handoff": id, "remote_branch": "wip/h" }), "ghp_no".into()).await,
                push_with(&h(4), &json!({ "handoff": id, "remote_branch": "wip/lease", "force_with_lease": new }), "ghp_no".into()).await,
                tag_with(&h(4), &json!({ "action": "push", "tag": "snap-m", "handoff_id": id })).await,
            ];
            for (way, done) in ["a worker's push", "the Hive's", "a replace", "a tag"].into_iter().zip(ways) {
                let why = done.unwrap_err();
                assert!(why.contains(said), "afresh {afresh}, {way}: {why}");
            }
            assert_eq!(taken_in(&cache), "", "nothing taken in is left");
            assert_eq!(sh(&bare, &["for-each-ref", "--format=%(refname) %(objectname)"]), format!("refs/heads/main {new}\nrefs/heads/wip/lease {new}"));
            assert!(!git.has_commit(&bare, &secret) && !git.has_commit(&bare, &mine), "origin was sent none of it");

            // Its own change alone, on the new main.
            sh(at, &["checkout", "-q", "-B", "feat/m", "refs/remotes/origin/main"]);
            sh(at, &["cherry-pick", &mine]);
            let (clean, branch) = (format!("gho_c{thread}"), format!("wip/clean-{nth}"));
            publish_with(&w(5), &json!({}), clean.clone()).await.unwrap();
            push_with(&w(6), &json!({ "handoff": clean, "remote_branch": branch }), format!("ghp_c{nth}")).await.unwrap();
            assert_eq!(on_origin(&bare, &branch), Some(sh(at, &["rev-parse", "HEAD"])));
            sh(&dev, &["push", "-q", "origin", "--delete", &branch]);
        }
        assert!(!git.has_commit(&bare, &secret));
    }
}

// ------------------- a Step 1 kept open, waiting on its fix round's item

/// An open item of `base`'s project waiting (its waits open) on `waits`.
fn waiting_item(base: &pill_proto::Item, n: u32, waits: &[u32]) -> pill_proto::Item {
    let mut item = kin_item(base, n, None, pill_proto::ItemState::Open, waits);
    for wait in &mut item.waits_on {
        wait.resolved = None;
    }
    item
}

#[test]
fn an_open_item_no_one_holds_waiting_on_the_callers_own_is_suspended_on_it_and_no_other_is() {
    let mut w = world();
    let project = world_project(&w);
    let base_id = file_for_agents(&mut w, None, "A stand-in", &[]);
    let base = w.store.find::<pill_proto::Item>(&base_id).unwrap().unwrap();
    let (me, other) = (thread_n(84), thread_n(81));
    let own = [item_id(4).to_string()];
    let ids = |of: &[u32]| of.iter().map(|n| item_id(*n).to_string()).collect::<Vec<_>>();
    let waiting = |items: &[pill_proto::Item]| waiting_on_own(items, &project, &own, &me, 1_000);
    let held = |mut item: pill_proto::Item, by: &ThreadId, until: i64| {
        item.claim = Some(pill_proto::Claim::new(by.clone(), until, 1, 1));
        item
    };
    let mine = || held(waiting_item(&base, 4, &[]), &me, 5_000);

    // Directly; through another open item no one holds; its lease run out,
    // or a claim of the caller's own thread.
    assert_eq!(waiting(&[mine(), waiting_item(&base, 1, &[4])]), ids(&[1]));
    assert_eq!(waiting(&[waiting_item(&base, 1, &[2]), waiting_item(&base, 2, &[4]), mine()]), ids(&[1, 2]), "transitively");
    assert_eq!(waiting(&[mine(), held(waiting_item(&base, 1, &[4]), &other, 1_000)]), ids(&[1]), "a claim run out");
    assert_eq!(waiting(&[mine(), held(waiting_item(&base, 1, &[4]), &me, 5_000)]), ids(&[1]), "its own claim");

    // Never one another thread holds now, nor through it; parked or
    // closed; its wait resolved; waiting on something else, or nothing.
    assert!(waiting(&[mine(), held(waiting_item(&base, 1, &[4]), &other, 1_001)]).is_empty(), "held by another");
    assert!(waiting(&[mine(), waiting_item(&base, 1, &[2]), held(waiting_item(&base, 2, &[4]), &other, 5_000)]).is_empty(), "through one held by another");
    for state in [pill_proto::ItemState::Later, pill_proto::ItemState::Closed, pill_proto::ItemState::Dropped] {
        let mut item = waiting_item(&base, 1, &[4]);
        item.state = state;
        assert!(waiting(&[mine(), item.clone()]).is_empty(), "{state:?}");
        assert!(waiting(&[mine(), waiting_item(&base, 3, &[1]), item]).is_empty(), "through one {state:?}");
    }
    assert!(waiting(&[mine(), kin_item(&base, 1, None, pill_proto::ItemState::Open, &[4])]).is_empty(), "its wait resolved");
    assert!(waiting(&[mine(), waiting_item(&base, 1, &[7]), waiting_item(&base, 7, &[])]).is_empty(), "unrelated");
    // Another project's, or holding nothing.
    let mut theirs = waiting_item(&base, 1, &[4]);
    theirs.project = Some("prj_01JD0000000000000000000099".parse().unwrap());
    assert!(waiting(&[mine(), theirs]).is_empty(), "another project's");
    assert!(waiting_on_own(&[mine(), waiting_item(&base, 1, &[4])], &project, &[], &me, 1_000).is_empty(), "nothing of its own");

    // A ring ends, the caller's own never in it; a chain and a crowd are
    // walked so far alone, the rest as walled as ever.
    assert_eq!(waiting(&[waiting_item(&base, 4, &[1]), waiting_item(&base, 1, &[2, 4]), waiting_item(&base, 2, &[1, 2])]), ids(&[1, 2]));
    let chain: Vec<_> = std::iter::once(waiting_item(&base, 100, &[4])).chain((101..130).map(|n| waiting_item(&base, n, &[n - 1]))).chain([mine()]).collect();
    assert_eq!(waiting(&chain).len(), WAITS_DEPTH_MOST);
    let crowd: Vec<_> = (200..300).map(|n| waiting_item(&base, n, &[4])).chain([mine()]).collect();
    assert_eq!(waiting(&crowd).len(), WAITS_ITEMS_MOST);
}

/// A world with Step 1's item (claimed, then let go by [`TiedWorld::free`])
/// and Step 4's (claimed by its own thread), and a Git account.
struct TiedWorld {
    w: World,
    step1: ThreadId,
    step4: ThreadId,
    s1: String,
    s4: String,
    account: String,
}

const FAR: i64 = 9_999_999_999_999;

impl TiedWorld {
    fn new() -> TiedWorld {
        let mut w = world();
        let step1 = w.workhorse.clone();
        let step4 = hub_started(&mut w, "Step 4", None);
        let s1 = file_for_agents(&mut w, None, "Step 1: build it", &[]);
        let s4 = file_for_agents(&mut w, None, "Step 4: fix it", &[]);
        for (item, thread) in [(&s1, &step1), (&s4, &step4)] {
            record_command(&mut w, "item.claim", json!({ "item": item, "thread": thread, "lease": 3_600_000 }));
        }
        let account = made(&mut w, "git_account.add", json!({ "forge": "github", "login": "acme", "sign_in": { "kind": "app", "secret_ref": "git:acme" } }));
        TiedWorld { w, step1, step4, s1, s4, account }
    }

    /// A pull request of `acme/site` tied to `item`, never read.
    fn link(&mut self, item: &str, number: u64) -> String {
        let account = self.account.clone();
        made(&mut self.w, "pr.link", json!({ "repo": "acme/site", "number": number, "git_account": account, "item": item }))
    }

    /// The forge says of `link`: its state, head branch and whether that is
    /// a fork's.
    fn said(&mut self, link: &str, state: pill_proto::PrState, branch: &str, fork: bool) {
        let checked = pill_proto::command::PrChecked { pr_link: link.parse().unwrap(), state, title: None, url: None, branch: Some(branch.into()), fork: Some(fork), checks: Vec::new(), reviews: Vec::new() };
        self.w.apply(Actor::Hub, pill_proto::Command::HubPrChecked(checked));
    }

    /// `item` waits on `on` and nothing else, as the member says.
    fn waits(&mut self, item: &str, on: &[&str]) {
        let on: Vec<Value> = on.iter().map(|on| json!({ "on": { "kind": "item", "item": on } })).collect();
        record_command(&mut self.w, "item.wait", json!({ "item": item, "on": on, "replace": true }));
    }

    /// Step 1's item let go: open, no one's.
    fn free(&mut self) {
        let s1 = self.s1.clone();
        record_command(&mut self.w, "item.release", json!({ "item": s1 }));
        let row = self.w.store.find::<pill_proto::Item>(&s1).unwrap().unwrap();
        assert!(row.state == pill_proto::ItemState::Open && row.claim.is_none(), "{row:?}");
    }

    fn lineage(&self) -> Lineage {
        caller_of(&self.w, &self.step4, true).lineage
    }
}

fn made(w: &mut World, name: &str, args: Value) -> String {
    match record_command(w, name, args) {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{name}: {other:?}"),
    }
}

/// How `thread` of `w`'s record stands to the push of `branch` of
/// `acme/site` by `by` for `item`.
fn stands(w: &World, thread: &ThreadId, branch: &str, by: &ThreadId, item: &str) -> Result<Continuation, String> {
    let tmp = Tmp::new();
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let node = EngineNode { repos: HashMap::new(), dir: tmp.0.join("node"), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let origin = LocalOrigin(tmp.0.join("origin.git"));
    let who = caller_of(w, thread, true);
    let flow = Flow { takes_bridge_multipack: true, store, project: who.project, thread: thread.clone(), policy: who.policy, parent: who.parent, claimed_items: who.claimed_items, own_claimed_items: who.own_claimed_items, lineage: who.lineage, capped: who.capped, now: w.now, node: &node, remotes: &origin };
    let prior = PushRecord { thread: by.to_string(), parent: Some(w.hive.to_string()), item: Some(item.to_owned()), remote_ref: format!("refs/heads/{branch}"), ..push_for(1) };
    line_of(&flow, "https://github.com/acme/site", &push_target(PushPolicy::WipOnly, branch).unwrap(), &prior)
}

/// Step 1's item kept open for its merge, no one's, waiting on the fix
/// round's: the fix round's own tie to the pull request (its head read, or
/// the Hive's PR thing on both) opens its branch, built on its last push;
/// never while a thread holds it, parked, not waiting, or with no tie.
#[test]
fn a_fix_round_moves_the_branch_of_a_step_one_kept_open_waiting_on_it_by_its_pull_request_alone() {
    let mut t = TiedWorld::new();
    let (step1, step4, s1, s4) = (t.step1.clone(), t.step4.clone(), t.s1.clone(), t.s4.clone());
    let now = |t: &TiedWorld| stands(&t.w, &step4, "feat/pr-7", &step1, &s1);
    let refused = |t: &TiedWorld| now(t).unwrap_err();
    let link = t.link(&s4, 7);
    t.said(&link, pill_proto::PrState::Open, "feat/pr-7", false);

    // Step 1 at work: refused, though its item waits on the fix round's.
    assert!(refused(&t).contains("still owed"));
    t.waits(&s1, &[&s4]);
    assert_eq!(t.lineage().owed_other_items, std::slice::from_ref(&s1), "held by Step 1");
    assert!(refused(&t).contains(&format!("`{s1}`, which its last push was for, is still owed")));
    // Let go: suspended on the fix round, moved on built on its push.
    t.free();
    assert!(t.lineage().owed_other_items.is_empty());
    assert_eq!(now(&t), Ok(Continuation::IfBuiltOn));
    assert!(stands(&t.w, &step4, "feat/other", &step1, &s1).unwrap_err().contains("not feat/other"), "that branch alone");
    // Not waiting on it any more, or on something else: walled again.
    let unrelated = file_for_agents(&mut t.w, None, "Something else", &[]);
    for on in [vec![], vec![unrelated.as_str()]] {
        t.waits(&s1, &on);
        assert!(refused(&t).contains("still owed"), "{on:?}");
    }
    // Through an open item no one holds.
    t.waits(&unrelated, &[&s4]);
    assert_eq!(now(&t), Ok(Continuation::IfBuiltOn), "transitively");
    t.waits(&s1, &[&s4]);
    // Parked, it is walled; brought back, not.
    record_command(&mut t.w, "item.park", json!({ "item": s1, "until": FAR }));
    assert!(refused(&t).contains("still owed"), "parked");
    record_command(&mut t.w, "item.resume", json!({ "item": s1 }));
    assert_eq!(now(&t), Ok(Continuation::IfBuiltOn));

    // An item Step 1's only depends on, tied to no pull request: never.
    let dep = hub_started(&mut t.w, "A prerequisite", None);
    let dep_item = file_for_agents(&mut t.w, None, "What Step 1 needs first", &[]);
    record_command(&mut t.w, "item.claim", json!({ "item": dep_item, "thread": dep, "lease": 3_600_000 }));
    t.waits(&s1, &[&s4, &dep_item]);
    assert!(!caller_of(&t.w, &dep, true).lineage.owed_other_items.contains(&s1), "the premise: suspended on it too");
    let why = stands(&t.w, &dep, "feat/pr-7", &step1, &s1).unwrap_err();
    assert!(why.ends_with(&format!("{WAY_ON} (or tie your item to its pull request)")), "{why}");

    // A fork's head, or closed or merged: no tie, though it waits.
    t.said(&link, pill_proto::PrState::Open, "feat/pr-7", true);
    assert!(refused(&t).contains("pull request #7, but it is from a fork"));
    for (state, said) in [(pill_proto::PrState::Merged, "it is merged"), (pill_proto::PrState::Closed, "it is closed")] {
        t.said(&link, state, "feat/pr-7", false);
        assert!(refused(&t).contains(said), "{state:?}");
    }

    // No PrLink, the Hive's PR thing on both: Step 1's open item a peer
    // while it waits on the fix round's, and never otherwise.
    record_command(&mut t.w, "pr.unlink", json!({ "pr_link": link }));
    let pr = "https://github.com/acme/site/pull/7";
    let thing = made(&mut t.w, "thing.upsert", json!({ "key": pr, "kind": "pr", "url": pr, "state": "open" }));
    record_command(&mut t.w, "thing.link", json!({ "item": s4, "thing": thing }));
    assert!(now(&t).is_err(), "the thing on its own item alone");
    record_command(&mut t.w, "thing.link", json!({ "item": s1, "thing": thing }));
    assert_eq!(t.lineage().pr_ties, vec![PrTie { host: Some("github.com".into()), repo: Some("acme/site".into()), branch: None, items: vec![s1.clone()] }]);
    assert_eq!(now(&t), Ok(Continuation::IfBuiltOn));
    t.waits(&s1, &[]);
    assert!(t.lineage().pr_ties.is_empty());
    assert!(now(&t).is_err());
}

/// The same, pushed: refused while Step 1's item waits on nothing, then a
/// fast-forward built on Step 1's push, and a replace leased at the last
/// push alone.
#[tokio::test]
async fn a_fix_rounds_push_moves_a_waiting_step_ones_branch_on_built_on_it_or_leased_at_it() {
    let tmp = Tmp::new();
    let (bare, _dev, a, b0, _e1) = pr_world(&tmp);
    let c1 = commit(&a, "x.txt", "x\n", "C1");
    let mut t = TiedWorld::new();
    let (step1, step4, s1, s4) = (t.step1.clone(), t.step4.clone(), t.s1.clone(), t.s4.clone());
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: [&step1, &step4].into_iter().map(|t| (t.clone(), a.clone())).collect(), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let flow = |t: &TiedWorld, thread: &ThreadId, now: i64| {
        let who = caller_of(&t.w, thread, true);
        Flow { takes_bridge_multipack: true, store: store.clone(), project: who.project, thread: thread.clone(), policy: who.policy, parent: None, claimed_items: who.claimed_items, own_claimed_items: who.own_claimed_items, lineage: who.lineage, capped: None, now, node: &node, remotes: &origin }
    };
    let to = |handoff: &str| json!({ "handoff": handoff, "remote_branch": "feat/pr-1" });
    let leased = |handoff: &str, lease: &str| json!({ "handoff": handoff, "remote_branch": "feat/pr-1", "force_with_lease": lease });
    let tip = || on_origin(&bare, "feat/pr-1");

    publish_with(&flow(&t, &step1, 1), &json!({}), "gho_1".into()).await.unwrap();
    push_with(&flow(&t, &step1, 2), &to("gho_1"), "ghp_1".into()).await.unwrap();
    let link = t.link(&s4, 1);
    t.said(&link, pill_proto::PrState::Open, "feat/pr-1", false);
    t.free();
    let c2 = commit(&a, "x.txt", "x\ny\n", "C2");
    publish_with(&flow(&t, &step4, 3), &json!({}), "gho_2".into()).await.unwrap();
    for args in [to("gho_2"), leased("gho_2", &c1)] {
        let why = push_with(&flow(&t, &step4, 4), &args, "ghp_n".into()).await.unwrap_err();
        assert!(why.contains("another line of work") && why.contains(&s1), "{why}");
    }
    assert_eq!(tip().as_deref(), Some(c1.as_str()));

    t.waits(&s1, &[&s4]);
    let why = push_with(&flow(&t, &step4, 5), &leased("gho_2", &b0), "ghp_n".into()).await.unwrap_err();
    assert!(why.contains("only leased at its last push through Pill"), "{why}");
    let moved = push_with(&flow(&t, &step4, 6), &to("gho_2"), "ghp_2".into()).await.unwrap();
    assert_eq!((moved["old"].as_str(), moved["new"].as_str()), (Some(c1.as_str()), Some(c2.as_str())));
    assert_eq!(tip().as_deref(), Some(c2.as_str()));
}

/// Every reason a branch is another line's, said as it stands, after the
/// same first words; a capped Hive told it is capped alone.
#[test]
fn a_refusal_of_another_lines_branch_says_which_pull_request_tie_is_missing_and_why() {
    let (i1, i4) = (item_id(1).to_string(), item_id(4).to_string());
    let repo = "https://github.com/acme/site";
    let prior = PushRecord { item: Some(i1.clone()), ..push_for(1) };
    let said = |lineage: &Lineage, prior: &PushRecord| not_its_line(lineage, repo, "feat/x", prior);
    let pr = |number: u64, state: pill_proto::PrState, read: bool, branch: Option<&str>, fork: Option<bool>| OwnPr {
        link: format!("prl_01JD{number:022}").parse().unwrap(),
        host: "github.com".into(),
        repo: "acme/site".into(),
        number,
        state,
        read,
        branch: branch.map(str::to_owned),
        fork,
    };
    use pill_proto::PrState::{Closed, Draft, Merged, Open};
    let own = |prs: Vec<OwnPr>| Lineage { own_prs: prs, ..Lineage::default() };
    let head = || tie(Some("acme/site"), Some("feat/x"), &[]);

    // Tied, its line still at work.
    let owed = Lineage { owed_other_items: vec![i1.clone()], ..tied_by(vec![head()]) };
    let why = said(&owed, &prior);
    assert!(why.contains(&format!("Close `{i1}`")) && why.contains("not waiting on your item") && why.contains("have the Hive push it"), "{why}");
    let none = PushRecord { item: None, ..prior.clone() };
    for busy in [Lineage { active_other_threads: vec![prior.thread.clone()], ..tied_by(vec![head()]) }, Lineage { active_other_workers: vec!["thr_starter".into()], ..tied_by(vec![head()]) }] {
        let why = said(&busy, &PushRecord { parent: Some("thr_starter".into()), ..none.clone() });
        assert!(why.contains(&format!("thread {} (or the thread that started it) still holds live work", prior.thread)), "{why}");
    }
    // Tied, its last push never a pull request's to open.
    for (any_branch, whose) in [(Some(true), "was the Hive's"), (None, "made before Pill kept who pushed")] {
        let why = said(&tied_by(vec![head()]), &PushRecord { any_branch, ..prior.clone() });
        assert!(why.contains(whose) && !why.contains("tie your item"), "{why}");
    }

    // Its own pull request ties nothing: not read, half read, a fork's,
    // another head, closed or merged.
    for state in [Open, Draft] {
        assert!(said(&own(vec![pr(7, state, false, None, None)]), &prior).contains("pull request #7, but its head branch was not read from the forge yet"));
    }
    // Read, but the forge left out its head, or whether that is a fork's:
    // never said to be unread.
    for (branch, fork, what) in [
        (None, None, "the forge named no head branch for it"),
        (None, Some(false), "the forge named no head branch for it"),
        (None, Some(true), "it is from a fork"),
        (Some("feat/x"), None, "the forge did not say whether its head is in this repository or a fork"),
        (Some("feat/y"), None, "its head branch is feat/y, not feat/x"),
    ] {
        let why = said(&own(vec![pr(7, Open, true, branch, fork)]), &prior);
        assert!(why.contains(&format!("pull request #7, but {what}")) && !why.contains("not read from the forge yet"), "{why}");
    }
    assert!(said(&own(vec![pr(7, Open, true, Some("feat/x"), Some(true))]), &prior).contains("pull request #7, but it is from a fork"));
    assert!(said(&own(vec![pr(7, Open, true, Some("feat/y"), Some(false))]), &prior).contains("pull request #7, but its head branch is feat/y, not feat/x"));
    assert!(said(&own(vec![pr(7, Merged, true, Some("feat/x"), Some(false))]), &prior).contains("pull request #7, but it is merged (only an open pull request continues another line's branch)"));
    assert!(said(&own(vec![pr(7, Closed, true, Some("feat/x"), Some(false))]), &prior).contains("it is closed"));
    // Of several, the one nearest to tying it; an open one before a closed.
    assert!(said(&own(vec![pr(6, Merged, true, Some("feat/x"), Some(false)), pr(8, Open, true, Some("feat/y"), Some(false)), pr(7, Open, false, None, None)]), &prior).contains("#7"));

    let (half, other) = (pr(9, Open, true, None, None), pr(8, Open, true, Some("feat/y"), Some(false)));
    assert!(said(&own(vec![other.clone(), half.clone(), pr(7, Open, false, None, None)]), &prior).contains("#7"), "one not read before one half read");
    assert!(said(&own(vec![other, half]), &prior).contains("#9"), "one half read before another head");
    // As near, or none open: the newest tied, as they come.
    assert!(said(&own(vec![pr(5, Open, false, None, None), pr(7, Open, false, None, None)]), &prior).contains("#5"));
    assert!(said(&own(vec![pr(5, Closed, true, None, None), pr(7, Merged, true, None, None)]), &prior).contains("#5, but it is closed"));

    // None of this repository: how to tie one, only where that opens it;
    // holding nothing, claim one first.
    for (lineage, prior) in [
        (Lineage { owed_other_items: vec![i1.clone()], ..Lineage::default() }, prior.clone()),
        (Lineage::default(), PushRecord { any_branch: Some(true), ..prior.clone() }),
        (Lineage::default(), PushRecord { any_branch: None, ..prior.clone() }),
    ] {
        assert_eq!(said(&lineage, &prior), WAY_ON);
    }
    let generic = format!("{WAY_ON} (or tie your item to its pull request)");
    assert_eq!(said(&Lineage::default(), &prior), generic);
    let elsewhere = [OwnPr { repo: "acme/other".into(), ..pr(7, Open, false, None, None) }, OwnPr { host: "gitlab.example.com".into(), ..pr(7, Open, false, None, None) }];
    assert_eq!(said(&own(elsewhere.to_vec()), &prior), generic);
    let why = said(&Lineage { holds_nothing: true, ..Lineage::default() }, &prior);
    assert!(why.contains("item_claim") && why.contains("pr_link"), "{why}");

    // The first words, and a capped Hive's.
    let first = format!("feat/x was pushed by thread {}, another line of work: ", prior.thread);
    assert_eq!(another_line("feat/x", &prior, None), format!("{first}{WAY_ON}"));
    let tmp = Tmp::new();
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let node = EngineNode { repos: HashMap::new(), dir: tmp.0.join("node"), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let origin = LocalOrigin(tmp.0.join("origin.git"));
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let flow = |lineage: &Lineage, capped| Flow { lineage: lineage.clone(), capped, ..flow_of(&store, &project, &origin, &node, &thread_n(84), false, 1) };
    assert_eq!(no_line(&flow(&owed, None), repo, "feat/x", &prior), format!("{first}{}", said(&owed, &prior)));
    let capped = no_line(&flow(&owed, Some(ROUTINE_CAP)), repo, "feat/x", &prior);
    assert!(capped.contains(ROUTINE_CAP) && !capped.contains(&i1) && !capped.contains(&i4), "{capped}");
}

/// A pull request whose account is kept behind a sealed wall is never named
/// in a refusal, nor read for a push, though the caller's own item has it.
#[test]
fn a_pull_request_across_a_sealed_wall_is_never_named_in_a_refusal() {
    let mut t = TiedWorld::new();
    let (step1, step4, s1, s4) = (t.step1.clone(), t.step4.clone(), t.s1.clone(), t.s4.clone());
    let link = t.link(&s4, 4_242);
    assert_eq!(t.lineage().own_prs.iter().map(|pr| (pr.number, pr.read)).collect::<Vec<_>>(), [(4_242, false)], "the premise: seen, not read");
    assert!(stands(&t.w, &step4, "feat/pr-7", &step1, &s1).unwrap_err().contains("#4242"));
    let elsewhere = made(&mut t.w, "project.create", json!({ "name": "Elsewhere" }));
    let sealed = made(&mut t.w, "compartment.create", json!({ "name": "A client", "sealed": true }));
    record_command(&mut t.w, "project.set_compartment", json!({ "project": elsewhere, "compartment": sealed }));
    let reach = pill_proto::Reach { projects: pill_proto::ProjectReach::Compartments { compartments: vec![sealed.parse().unwrap()] }, ..pill_proto::Reach::nowhere() };
    let (me, account) = (t.w.me.clone(), t.account.parse().unwrap());
    t.w.apply(me, pill_proto::Command::ReachSet(pill_proto::command::ReachSet { inherit: false, target: pill_proto::ReachTarget::GitAccount { git_account: account }, reach: Some(reach), force: true }));
    for said in [None, Some("feat/secret")] {
        if let Some(branch) = said {
            t.said(&link, pill_proto::PrState::Open, branch, false);
        }
        assert!(t.lineage().own_prs.is_empty() && t.lineage().pr_ties.is_empty(), "{said:?}");
        let why = stands(&t.w, &step4, "feat/pr-7", &step1, &s1).unwrap_err();
        assert!(!why.contains("4242") && !why.contains("feat/secret") && why.ends_with(&format!("another line of work: {WAY_ON}")), "{why}");
    }
}

/// A push reads the caller's own unread pull requests of its repository
/// only where it would be refused as another line's, at most four.
#[tokio::test]
async fn a_refused_push_names_its_own_unread_pull_requests_to_read_at_most_four() {
    let tmp = Tmp::new();
    let (bare, _dev, a, _b0, _e1) = pr_world(&tmp);
    commit(&a, "x.txt", "x\n", "C1");
    let (step1, step4) = (thread_n(81), thread_n(84));
    let scratch = tmp.0.join("node");
    std::fs::create_dir_all(&scratch).unwrap();
    let node = EngineNode { repos: [&step1, &step4].into_iter().map(|t| (t.clone(), a.clone())).collect(), dir: scratch, exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) };
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let origin = LocalOrigin(bare.clone());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let flow = |thread: &ThreadId, item: u32, lineage: Lineage| Flow { claimed_items: vec![item_id(item).to_string()], lineage, ..flow_of(&store, &project, &origin, &node, thread, false, 2) };
    let id = |n: u32| -> pill_proto::PrLinkId { format!("prl_01JD{n:022}").parse().unwrap() };
    let own = |n: u32, repo: &str, state, read| OwnPr { link: id(n), host: "github.com".into(), repo: repo.into(), number: n.into(), state, read, branch: None, fork: None };
    use pill_proto::PrState::{Merged, Open};
    let mut prs = vec![own(1, "acme/other", Open, false), own(2, "acme/site", Merged, false), own(3, "acme/site", Open, true)];
    prs.extend((10..20).map(|n| own(n, "acme/site", Open, false)));
    let unread = Lineage { own_prs: prs, ..Lineage::default() };
    let to = |branch: &str| json!({ "handoff": "gho_1", "remote_branch": branch });

    publish_with(&flow(&step1, 1, Lineage::default()), &json!({}), "gho_1".into()).await.unwrap();
    assert!(unread_ties(&flow(&step4, 4, unread.clone()), &to("feat/pr-1")).await.is_empty(), "no push of it yet: no one's");
    push_with(&flow(&step1, 1, Lineage::default()), &to("feat/pr-1"), "ghp_1".into()).await.unwrap();
    assert_eq!(unread_ties(&flow(&step4, 4, unread.clone()), &to("feat/pr-1")).await, [id(10), id(11), id(12), id(13)]);
    // Its own branch, tied already, or any branch its to push: none.
    assert!(unread_ties(&flow(&step1, 1, unread.clone()), &to("feat/pr-1")).await.is_empty());
    let tied = Lineage { pr_ties: vec![tie(Some("acme/site"), Some("feat/pr-1"), &[])], ..unread.clone() };
    assert!(unread_ties(&flow(&step4, 4, tied), &to("feat/pr-1")).await.is_empty());
    let hive = Flow { policy: PushPolicy::AnyBranch, ..flow(&step4, 4, unread.clone()) };
    assert!(unread_ties(&hive, &to("feat/pr-1")).await.is_empty());
    for args in [json!({}), to("main"), json!({ "handoff": "gho_none", "remote_branch": "feat/pr-1" })] {
        assert!(unread_ties(&flow(&step4, 4, unread.clone()), &args).await.is_empty(), "{args}");
    }
}

/// The caller's own pull requests, as the record has them, come newest tied
/// first: the four a push reads are never the oldest, whatever their ids or
/// numbers.
#[test]
fn a_callers_own_pull_requests_come_the_newest_tied_first() {
    let mut t = TiedWorld::new();
    let s4 = t.s4.clone();
    for number in [30, 12, 77, 5, 41, 9] {
        t.link(&s4, number);
    }
    let order = |t: &TiedWorld| t.lineage().own_prs.iter().map(|pr| pr.number).collect::<Vec<_>>();
    assert_eq!(order(&t), [9, 41, 5, 77, 12, 30]);
    // Read since, an old one stays old.
    let old = t.w.store.all::<pill_proto::PrLink>().unwrap().into_iter().find(|link| link.number == 30).unwrap();
    t.said(old.id.as_str(), pill_proto::PrState::Open, "feat/old", false);
    assert_eq!(order(&t), [9, 41, 5, 77, 12, 30]);
}

/// A `pr.link` skipped as made already stands on the tie the record skipped
/// it for, one its thread sees: a duplicate through an account kept behind a
/// sealed wall, made first and never read, is none to it, so a thread that
/// has its own read already waits on nothing.
#[test]
fn a_pull_request_tied_again_is_the_one_its_thread_sees_and_never_one_across_a_sealed_wall() {
    use pill_proto::Output::{Created, Skipped};
    let mut t = TiedWorld::new();
    let (step4, s4, me) = (t.step4.clone(), t.s4.clone(), t.w.me.clone());
    let kept = made(&mut t.w, "git_account.add", json!({ "forge": "github", "login": "client", "sign_in": { "kind": "app", "secret_ref": "git:client" } }));
    let tie = |account: Option<&str>| -> pill_proto::command::PrLinkAdd { serde_json::from_value(json!({ "repo": "Acme/Site", "number": 7, "git_account": account, "item": s4 })).unwrap() };
    let hidden = made(&mut t.w, "pr.link", json!(tie(Some(&kept))));
    let elsewhere = made(&mut t.w, "project.create", json!({ "name": "Elsewhere" }));
    let sealed = made(&mut t.w, "compartment.create", json!({ "name": "A client", "sealed": true }));
    record_command(&mut t.w, "project.set_compartment", json!({ "project": elsewhere, "compartment": sealed }));
    let reach = pill_proto::Reach { projects: pill_proto::ProjectReach::Compartments { compartments: vec![sealed.parse().unwrap()] }, ..pill_proto::Reach::nowhere() };
    t.w.apply(me.clone(), pill_proto::Command::ReachSet(pill_proto::command::ReachSet { inherit: false, target: pill_proto::ReachTarget::GitAccount { git_account: kept.parse().unwrap() }, reach: Some(reach), force: true }));

    let by = Actor::Thread { thread: step4.clone() };
    let own = t.account.clone();
    let again = |t: &TiedWorld, actor: &Actor, account: Option<&str>| crate::way_in::tied_already(&t.w.store, actor, &tie(account), t.w.now).unwrap().map(|link| link.to_string());
    assert_eq!(again(&t, &by, None), None, "the hidden one alone: nothing to read or wait on");
    // Its own is made beside the hidden one, then skipped as made already:
    // its own is the one to read, never the hidden one made before it.
    let Created { row } = t.w.apply(by.clone(), pill_proto::Command::PrLink(tie(Some(&own)))) else { panic!("told of a tie it does not see") };
    assert!(matches!(t.w.apply(by.clone(), pill_proto::Command::PrLink(tie(Some(&own)))), Skipped { .. }));
    let visible = row.id;
    assert_ne!(visible, hidden);
    for account in [None, Some(own.as_str())] {
        assert_eq!(again(&t, &by, account), Some(visible.clone()), "{account:?}");
    }
    assert_eq!(again(&t, &by, Some(&kept)), None, "nor by naming its account");
    // The member sees both, and an account named picks its own.
    assert_eq!((again(&t, &me, Some(&kept)), again(&t, &me, Some(&own))), (Some(hidden.clone()), Some(visible.clone())));
    // Its own read: nothing, though the hidden one never was.
    t.said(&visible, pill_proto::PrState::Open, "feat/pr-7", false);
    assert!(matches!(t.w.apply(by.clone(), pill_proto::Command::PrLink(tie(Some(&own)))), Skipped { .. }));
    for account in [None, Some(own.as_str()), Some(kept.as_str())] {
        assert_eq!(again(&t, &by, account), None, "{account:?}");
    }
    assert_eq!(again(&t, &me, None), Some(hidden), "the premise: still unread");

    // Tied to the caller alone, neither an item nor a thread named.
    let bare: pill_proto::command::PrLinkAdd = serde_json::from_value(json!({ "repo": "acme/site", "number": 8, "git_account": own })).unwrap();
    let Created { row } = t.w.apply(by.clone(), pill_proto::Command::PrLink(bare.clone())) else { panic!() };
    let found = |actor: &Actor| crate::way_in::tied_already(&t.w.store, actor, &bare, t.w.now).unwrap().map(|link| link.to_string());
    assert_eq!(found(&by), Some(row.id));
    assert_eq!(found(&Actor::Thread { thread: t.step1.clone() }), None, "another thread's");
}

/// Who says what an item waits on: the thread owing or holding it, a helper
/// of its holder, the project's Hive; never another worker, a sibling or a
/// handoff. What the record answers itself is left to it.
#[test]
fn only_an_items_own_line_or_the_hive_says_what_it_waits_on() {
    let mut t = TiedWorld::new();
    let (step1, step4, s1, s4, hive, home) = (t.step1.clone(), t.step4.clone(), t.s1.clone(), t.s4.clone(), t.w.hive.clone(), t.w.home.clone());
    let helper = hub_started(&mut t.w, "A helper", Some((&step1, pill_proto::ParentAs::Helper)));
    let helpers = hub_started(&mut t.w, "Its helper", Some((&helper, pill_proto::ParentAs::Helper)));
    let handoff = hub_started(&mut t.w, "A handoff", Some((&step1, pill_proto::ParentAs::Handoff)));
    let may = |t: &TiedWorld, thread: &ThreadId, item: &str| crate::way_in::may_set_item_waits(&t.w.store, thread, &item.parse().unwrap()).unwrap();
    for (what, thread, yes) in [("its holder", &step1, true), ("a helper", &helper, true), ("a helper's helper", &helpers, true), ("the Hive", &hive, true), ("Home", &home, true), ("another worker", &step4, false), ("a handoff", &handoff, false)] {
        assert_eq!(may(&t, thread, &s1), yes, "{what}");
    }
    // No one's: the Hive's alone to say, whoever held it.
    t.free();
    for (what, thread, yes) in [("its last holder", &step1, false), ("its helper", &helper, false), ("another worker", &step4, false), ("the Hive", &hive, true)] {
        assert_eq!(may(&t, thread, &s1), yes, "{what}, once let go");
    }
    // A helper in no project of its own is its starter's project's work, as
    // the record has it: held as any worker; Home's helper is not.
    let project = world_project(&t.w);
    for (what, under, yes) in [("a worker's", &step4, false), ("Home's", &home, true)] {
        let create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "In no project", "origin": { "kind": "hub", "why": "dispatched" }, "parent": { "thread": under, "as": "helper" } })).unwrap();
        let pill_proto::Output::Created { row } = t.w.apply(Actor::Hub, pill_proto::Command::ThreadCreate(create)) else { panic!("{what}") };
        let loose: ThreadId = row.id.parse().unwrap();
        assert_eq!(t.w.row(&loose).project, None, "the premise, {what}");
        assert_eq!(may(&t, &loose, &s1), yes, "{what} helper in no project");
        assert!(may(&t, &loose, &s4), "{what}: its starter's claim, or Home's to say");
    }
    // Owed by a thread: that thread's.
    let owed = filed(&mut t.w, json!({ "project": project, "title": "Owed by Step 1", "thread": step1 }));
    assert!(may(&t, &step1, &owed) && !may(&t, &step4, &owed));

    // The record's to answer: no such item, another project's, one closed,
    // and one the thread does not see (its owing thread moved behind a
    // sealed wall), said by the record as one that is not there.
    let elsewhere = made(&mut t.w, "project.create", json!({ "name": "Elsewhere" }));
    let theirs = filed(&mut t.w, json!({ "project": elsewhere, "title": "Theirs" }));
    assert!(may(&t, &step4, item_id(77).as_str()) && may(&t, &step4, &theirs));
    let sealed = made(&mut t.w, "compartment.create", json!({ "name": "A client", "sealed": true }));
    record_command(&mut t.w, "project.set_compartment", json!({ "project": elsewhere, "compartment": sealed }));
    let talk: ThreadId = made(&mut t.w, "thread.create", json!({ "project": project, "title": "A discussion" })).parse().unwrap();
    let kept = filed(&mut t.w, json!({ "project": project, "title": "Owed by the discussion", "thread": talk }));
    assert!(!may(&t, &step4, &kept), "seen: refused as any other line's");
    record_command(&mut t.w, "thread.move", json!({ "thread": talk, "project": elsewhere }));
    let row = t.w.store.find::<pill_proto::Item>(&kept).unwrap().unwrap();
    assert_eq!((row.project.as_ref(), row.thread.as_ref()), (Some(&project), Some(&talk)), "the premise: the project's still, its owing thread behind the wall");
    assert!(may(&t, &step4, &kept), "kept from the thread: the record's to answer");
    let command: pill_proto::Command = serde_json::from_value(json!({ "name": "item.wait", "args": { "item": kept, "on": [{ "on": { "kind": "item", "item": s4 } }] } })).unwrap();
    let said = pill_record::RecordStore::apply(&mut t.w.store, &pill_proto::Envelope::new("hidden", Actor::Thread { thread: step4.clone() }, command), t.w.now).unwrap_err();
    assert!(matches!(said, pill_proto::Rejected::NotFound { .. }), "{said:?}");
    close(&mut t.w, &s1);
    assert!(may(&t, &step4, &s1), "closed");
}

// --------------------------------------- handoffs stacked on unpushed ones

/// [`lease_world`], with the store, and one thread (`a`'s) publishing
/// handoffs never pushed.
struct StackWorld {
    bare: PathBuf,
    dev: PathBuf,
    a: PathBuf,
    b0: String,
    store: Arc<Store>,
    project: ProjectId,
    origin: LocalOrigin,
    node: PathBuf,
    /// Declared last: the folder goes once nothing else is in it.
    tmp: Tmp,
}

impl StackWorld {
    fn new() -> StackWorld {
        let tmp = Tmp::new();
        let (bare, dev, a, b0) = lease_world(&tmp);
        let node = tmp.0.join("node");
        std::fs::create_dir_all(&node).unwrap();
        let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
        StackWorld { origin: LocalOrigin(bare.clone()), project: "prj_01JD0000000000000000000001".parse().unwrap(), bare, dev, a, b0, store, node, tmp }
    }

    fn engine(&self, repo: &Path) -> EngineNode {
        EngineNode { repos: HashMap::from([(thread_n(70), repo.to_path_buf())]), dir: self.node.clone(), exports: Mutex::new(HashMap::new()), staged: Mutex::new(HashMap::new()) }
    }

    /// `a`'s branch as it is, past `base`, kept as `id`.
    async fn publish(&self, id: &str, base: &str) {
        self.publish_in(&self.project, id, base).await;
    }

    async fn publish_in(&self, project: &ProjectId, id: &str, base: &str) {
        let node = self.engine(&self.a);
        let published = publish_with(&project_flow(&self.store, project, &self.origin, &node, &thread_n(70), false, 1), &json!({ "base": base }), id.into()).await.unwrap();
        assert_eq!(published["base_commit"].as_str(), Some(base), "{published}");
    }

    async fn fetch(&self, id: &str, repo: &Path) -> Result<Value, String> {
        self.fetch_through(id, repo, &self.origin).await
    }

    async fn fetch_through(&self, id: &str, repo: &Path, remotes: &dyn Remotes) -> Result<Value, String> {
        let node = self.engine(repo);
        fetch_with(&project_flow(&self.store, &self.project, remotes, &node, &thread_n(70), false, 2), &json!({ "handoff": id })).await
    }

    fn clone(&self, name: &str, depth: &[&str]) -> PathBuf {
        let (at, url) = (self.tmp.0.join("work").join(name), file_url(&self.bare));
        let mut args = vec!["clone", "-q"];
        args.extend(depth);
        args.extend([url.as_str(), at.to_str().unwrap()]);
        sh(&self.tmp.0, &args);
        at
    }

    /// Origin's main moved on by one commit.
    fn drift(&self, name: &str) -> String {
        let moved = commit(&self.dev, name, "moved\n", name);
        sh(&self.dev, &["push", "-q", "origin", "main"]);
        moved
    }

    fn cache(&self) -> PathBuf {
        self.store.cache_path(self.project.as_str(), &file_url(&self.bare))
    }

    /// The cache brought up to origin, as any fetch or push of the hub's
    /// brings it.
    fn sync(&self) {
        hub_git().sync_cache(&self.cache(), &Remote { url: file_url(&self.bare), auth: None, allow_local: true }).unwrap();
    }

    /// The cache holds none of `commits`, no handoff's ref, and no joined
    /// repository is left beside it.
    fn cache_is_clean(&self, commits: &[&str]) {
        let cache = self.cache();
        assert!(commits.iter().all(|sha| !Git::default().has_commit(&cache, sha)), "the cache was given an unpushed commit");
        assert_eq!(sh(&cache, &["for-each-ref", "refs/pill/"]), "");
        let beside: Vec<_> = std::fs::read_dir(cache.parent().unwrap()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(beside, [cache.file_name().unwrap()], "nothing left beside the cache");
    }

    /// Sets a column of a kept handoff.
    fn set(&self, id: &str, column: &str, value: impl rusqlite::ToSql) {
        assert_eq!(self.store.db().execute(&format!("UPDATE git_handoffs SET {column} = ?1 WHERE id = ?2"), params![value, id]).unwrap(), 1);
    }
}

/// A branch of 450 MiB nothing can compress, as no other test here carries:
/// published, fetched into another machine's shallow checkout and pushed,
/// each order of it answered within what a node and the hub wait, its very
/// files there at the end, and nothing of it left on the way. Says how long
/// each took.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "moves 450 MiB, some 5 GiB of disk: cargo test -p pill-hub --lib a_branch_of_450_mib -- --ignored --nocapture"]
async fn a_branch_of_450_mib_is_published_fetched_and_pushed() {
    const MIB: usize = 1 << 20;
    let w = StackWorld::new();
    let bytes = noise(450 * MIB);
    // (None past the 100 MiB GitHub takes a file of.)
    for (n, part) in bytes.chunks(50 * MIB).enumerate() {
        std::fs::write(w.a.join(format!("film-{n}.bin")), part).unwrap();
    }
    sh(&w.a, &["add", "."]);
    sh(&w.a, &["commit", "-q", "-m", "films"]);
    let tip = sh(&w.a, &["rev-parse", "HEAD"]);

    let began = Instant::now();
    w.publish("gho_large", &w.b0).await;
    let published = began.elapsed();
    let handoff = w.store.get(w.project.as_str(), "gho_large", 1).unwrap().unwrap();
    assert!(handoff.bundle_bytes > 450 << 20 && handoff.bundle_bytes < 460 << 20, "{}", handoff.bundle_bytes);
    assert_eq!(handoff.commit, tip);

    let repo = w.clone("receiver", &["--depth=1"]);
    let began = Instant::now();
    let fetched = w.fetch("gho_large", &repo).await.unwrap();
    let took = began.elapsed();
    assert_eq!(fetched["commit"].as_str(), Some(tip.as_str()), "{fetched}");

    let node = w.engine(&w.a);
    let began = Instant::now();
    let pushed = push_with(&project_flow(&w.store, &w.project, &w.origin, &node, &thread_n(70), false, 3), &json!({ "handoff": "gho_large", "remote_branch": "wip/films" }), "ghp_large".into()).await.unwrap();
    eprintln!("{} MiB: published in {published:?}, fetched in {took:?}, pushed in {:?}", handoff.bundle_bytes >> 20, began.elapsed());
    assert_eq!(on_origin(&w.bare, "wip/films").as_deref(), Some(tip.as_str()), "{pushed}");

    // In the receiver's own history, file for file.
    sh(&repo, &["checkout", "-q", &tip]);
    for (n, part) in bytes.chunks(50 * MIB).enumerate() {
        assert!(std::fs::read(repo.join(format!("film-{n}.bin"))).unwrap() == part, "film-{n}.bin");
    }
    assert_eq!(std::fs::read_dir(w.store.scratch().unwrap()).unwrap().count(), 0, "nothing of it is left on the way");
}

/// The report: `H1` (main..c1) and `H2` (c1..c2), neither on origin. `H2`
/// lands in a fresh checkout at H1's base, in one origin moved past, in a
/// full one, and from a node that checks its base alone; the cache is given
/// neither commit.
#[tokio::test]
async fn a_handoff_on_an_unpushed_handoff_is_bridged_and_the_cache_never_given_it() {
    let w = StackWorld::new();
    let c1 = commit(&w.a, "one.txt", "1\n", "C1");
    w.publish("gho_1", &w.b0).await;
    let c2 = commit(&w.a, "two.txt", "2\n", "C2");
    w.publish("gho_2", &c1).await;
    let at_base = w.clone("at-base", &["--depth=1"]);
    let b1 = w.drift("B1");
    let (drifted, full, legacy) = (w.clone("drifted", &["--depth=1"]), w.clone("full", &[]), w.clone("legacy", &["--depth=1"]));

    for (repo, head) in [(&at_base, &w.b0), (&drifted, &b1), (&full, &b1), (&legacy, &b1)] {
        let got = if repo == &legacy {
            let node = w.engine(repo);
            fetch_with(&project_flow(&w.store, &w.project, &w.origin, &LegacyNode(&node), &thread_n(70), false, 2), &json!({ "handoff": "gho_2" })).await
        } else {
            w.fetch("gho_2", repo).await
        };
        let got = got.unwrap_or_else(|why| panic!("{}: {why}", repo.display()));
        assert_eq!((got["bridged"].as_bool(), got["commit"].as_str()), (Some(true), Some(c2.as_str())), "{got}");
        assert!(got.get("warning").is_none(), "{got}");
        assert_eq!(sh(repo, &["rev-parse", "HEAD"]), *head);
        assert_eq!(sh(repo, &["merge-base", "HEAD", "refs/pill/handoffs/feat/x"]), w.b0, "{}", repo.display());
        assert_eq!(sh(repo, &["diff", "--name-only", &format!("{c1}..{c2}")]), "two.txt");
        sh(repo, &["fsck", "--connectivity-only", "--no-progress"]);
        w.cache_is_clean(&[&c1, &c2]);
    }
    assert_eq!(sh(&full, &["rev-parse", "--is-shallow-repository"]), "false");
    assert_eq!(sh(&w.bare, &["for-each-ref", "--format=%(refname)"]), "refs/heads/main", "origin was sent nothing");
}

/// With the cache warm on all the stack stands on, origin is not asked for
/// it; with its CLI away and a boundary the cache lacks, it is bridged from
/// the cache all the same, and said so.
#[tokio::test]
async fn a_stack_is_bridged_while_origin_is_away_as_any_handoff_is() {
    let w = StackWorld::new();
    let c1 = commit(&w.a, "one.txt", "1\n", "C1");
    w.publish("gho_1", &w.b0).await;
    let c2 = commit(&w.a, "two.txt", "2\n", "C2");
    w.publish("gho_2", &c1).await;
    let warm = w.clone("warm", &["--depth=1"]);
    let url = file_url(&w.bare);
    hub_git().sync_cache(&w.cache(), &Remote { url: url.clone(), auth: None, allow_local: true }).unwrap();
    w.drift("B1");
    let late = w.clone("late", &["--depth=1"]);
    std::fs::rename(&w.bare, w.tmp.0.join("away.git")).unwrap();

    let got = w.fetch_through("gho_2", &warm, &WarmOrigin::keyed(&url)).await.unwrap();
    assert_eq!((got["bridged"].as_bool(), got.get("warning")), (Some(true), None), "{got}");
    let got = w.fetch_through("gho_2", &late, &WarmOrigin::cli_offline(&url)).await.unwrap();
    assert!(got["warning"].as_str().is_some_and(|said| said.contains("hub's cache")), "{got}");
    assert_eq!(sh(&late, &["diff", "--name-only", &format!("{c1}..{c2}")]), "two.txt");
    w.cache_is_clean(&[&c1, &c2]);
}

/// Three handoffs, each on the last and on a branch of its own: one bridge
/// carries all that is under the third.
#[tokio::test]
async fn a_stack_of_three_comes_in_one_bridge() {
    let w = StackWorld::new();
    let c1 = commit(&w.a, "one.txt", "1\n", "C1");
    w.publish("gho_1", &w.b0).await;
    sh(&w.a, &["checkout", "-q", "-b", "feat/y"]);
    commit(&w.a, "two.txt", "2\n", "C2");
    let c3 = commit(&w.a, "three.txt", "3\n", "C3");
    w.publish("gho_2", &c1).await;
    sh(&w.a, &["checkout", "-q", "-b", "feat/z"]);
    let c4 = commit(&w.a, "four.txt", "4\n", "C4");
    w.publish("gho_3", &c3).await;
    let repo = w.clone("r", &["--depth=1"]);
    let got = w.fetch("gho_3", &repo).await.unwrap();
    assert_eq!((got["commit"].as_str(), got["bridged_commits"].as_u64()), (Some(c4.as_str()), Some(3)), "{got}");
    assert_eq!(sh(&repo, &["rev-list", "--count", &format!("{}..refs/pill/handoffs/feat/z", w.b0)]), "4");
    w.cache_is_clean(&[&c1, &c3, &c4]);
}

/// A base under a handoff's tip is found in those of the same branch alone,
/// one itself on an unpushed handoff too.
#[tokio::test]
async fn a_base_under_an_unpushed_handoffs_tip_is_found_on_the_same_branch() {
    let w = StackWorld::new();
    let c1 = commit(&w.a, "one.txt", "1\n", "C1");
    let c2 = commit(&w.a, "one.txt", "1\n2\n", "C2");
    w.publish("gho_1", &w.b0).await;
    // A delta on C2, whose pack is thin against what origin lacks.
    let c3 = commit(&w.a, "one.txt", "1\n2\n3\n", "C3");
    commit(&w.a, "one.txt", "1\n2\n3\n4\n", "C4");
    w.publish("gho_2", &c2).await;

    for (n, base) in [&c1, &c3].into_iter().enumerate() {
        sh(&w.a, &["checkout", "-q", "-B", "feat/x", base]);
        let tip = commit(&w.a, "mine.txt", base, "mine");
        let id = format!("gho_on{n}");
        w.publish(&id, base).await;
        let repo = w.clone(&format!("r{n}"), &["--depth=1"]);
        let got = w.fetch(&id, &repo).await.unwrap();
        assert_eq!((got["bridged"].as_bool(), got["commit"].as_str()), (Some(true), Some(tip.as_str())), "{got}");
        assert_eq!(sh(&repo, &["merge-base", "HEAD", "refs/pill/handoffs/feat/x"]), w.b0);

        // The same from a branch of another name.
        sh(&w.a, &["checkout", "-q", "-B", "feat/other"]);
        w.publish(&format!("{id}-other"), base).await;
        let why = w.fetch(&format!("{id}-other"), &w.clone(&format!("o{n}"), &["--depth=1"])).await.unwrap_err();
        assert!(why.contains("not on origin") && why.contains("cannot bridge") && why.contains(&base[..12]), "{why}");
    }
    w.cache_is_clean(&[&c1, &c2, &c3]);
}

/// A handoff of another project or another repository never stands under
/// one, to fetch or to push; its own repository's does, its case aside.
#[tokio::test]
async fn a_stack_never_crosses_a_project_or_a_repository() {
    let w = StackWorld::new();
    let other: ProjectId = "prj_01JD0000000000000000000002".parse().unwrap();
    let c1 = commit(&w.a, "one.txt", "1\n", "C1");
    w.publish_in(&other, "gho_theirs", &w.b0).await;
    commit(&w.a, "one.txt", "1\n2\n", "C2");
    w.publish_in(&other, "gho_theirs2", &w.b0).await;
    w.publish("gho_2", &c1).await;
    let repo = w.clone("r", &["--depth=1"]);
    let refused = async || {
        let why = w.fetch("gho_2", &repo).await.unwrap_err();
        assert!(why.contains("not on origin") && why.contains("cannot bridge"), "{why}");
        let node = w.engine(&w.a);
        let why = push_with(&project_flow(&w.store, &w.project, &w.origin, &node, &thread_n(70), false, 3), &json!({ "handoff": "gho_2", "remote_branch": "wip/s" }), "ghp_no".into()).await.unwrap_err();
        assert!(why.contains("not on origin"), "{why}");
        assert_eq!(on_origin(&w.bare, "wip/s"), None);
    };
    refused().await;

    sh(&w.a, &["checkout", "-q", "-B", "feat/x", &c1]);
    w.publish("gho_1", &w.b0).await;
    let own = w.store.get(w.project.as_str(), "gho_1", 1).unwrap().unwrap().repo;
    w.set("gho_1", "repo", "https://github.com/o/another");
    refused().await;
    w.set("gho_1", "repo", own.to_uppercase());
    assert_eq!(w.fetch("gho_2", &repo).await.unwrap()["bridged"].as_bool(), Some(true));
}

/// A handoff under another counts only while live and still the bundle
/// published: the next at the same commit is taken instead, the hub's own
/// checkpoint last; with none, the fetch is refused as before.
#[tokio::test]
async fn an_expired_changed_or_missing_handoff_is_never_stacked_on() {
    let w = StackWorld::new();
    let c1 = commit(&w.a, "one.txt", "1\n", "C1");
    for id in ["gho_a", "gho_b", "gho_c", "gho_d"] {
        w.publish(id, &w.b0).await;
    }
    w.set("gho_d", "auto", 1);
    commit(&w.a, "two.txt", "2\n", "C2");
    w.publish("gho_2", &c1).await;
    let handoff = w.store.get(w.project.as_str(), "gho_2", 1).unwrap().unwrap();
    let under = || {
        let stack = w.store.stack_under(&handoff, std::slice::from_ref(&c1), 2, Look { held: &|sha| Ok(sha == w.b0), carried: None, limits: StackLimits::HUB }).unwrap();
        assert_eq!(stack.unresolved.is_empty(), !stack.handoffs.is_empty());
        stack.handoffs.into_iter().map(|s| s.handoff.id).collect::<Vec<_>>()
    };
    assert_eq!(under(), ["gho_c"], "the newest published");
    let at = w.store.bundle_path(w.project.as_str(), "gho_c");
    let mut bytes = std::fs::read(&at).unwrap();
    *bytes.last_mut().unwrap() ^= 0xff;
    std::fs::write(&at, bytes).unwrap();
    assert_eq!(under(), ["gho_b"], "one changed is passed over");
    std::fs::remove_file(w.store.bundle_path(w.project.as_str(), "gho_b")).unwrap();
    assert_eq!(under(), ["gho_a"], "one gone is passed over");
    w.set("gho_a", "expires_at", 2);
    assert_eq!(under(), ["gho_d"], "one expired is passed over; a checkpoint comes last");
    let repo = w.clone("r", &["--depth=1"]);
    assert_eq!(w.fetch("gho_2", &repo).await.unwrap()["bridged"].as_bool(), Some(true));

    w.set("gho_d", "expires_at", 2);
    assert!(under().is_empty());
    let why = w.fetch("gho_2", &w.clone("r2", &["--depth=1"])).await.unwrap_err();
    assert!(why.contains(&format!("the handoff's base {} is not on origin", &c1[..12])) && why.contains("no live handoff of this project carries it") && why.contains("cannot bridge"), "{why}");

    // One there, its own base gone: that is the commit said to be missing.
    let c2 = commit(&w.a, "two.txt", "2\n2\n", "C2 again");
    w.publish("gho_3", &sh(&w.a, &["rev-parse", "HEAD~1"])).await;
    commit(&w.a, "three.txt", "3\n", "C3");
    w.publish("gho_4", &c2).await;
    w.set("gho_2", "expires_at", 2);
    let lacks = sh(&w.a, &["rev-parse", "HEAD~2"]);
    let why = w.fetch("gho_4", &w.clone("r3", &["--depth=1"])).await.unwrap_err();
    assert!(why.contains(&format!("base {} is not on origin", &c2[..12])) && why.contains(&format!("needs {}, which is neither on origin", &lacks[..12])), "{why}");
}

/// Handoffs that are bundles' headers alone, commits said by number: 1 is
/// held, and what each carries beside its tip is said to the search.
struct Headers {
    store: Store,
    carries: HashMap<String, BTreeSet<String>>,
    /// How many bundles were looked into.
    looked: std::cell::Cell<usize>,
    tmp: Tmp,
}

fn nth(n: usize) -> String {
    format!("{n:040x}")
}

fn nths(ns: &[usize]) -> Vec<String> {
    ns.iter().map(|n| nth(*n)).collect()
}

impl Headers {
    fn new() -> Headers {
        let tmp = Tmp::new();
        Headers { store: Store::open(&tmp.0).unwrap(), carries: HashMap::new(), looked: std::cell::Cell::new(0), tmp }
    }

    /// Keeps `id`, of `branch` at `tip`, built on `needs` and carrying
    /// `below` under its tip: the later kept, the newer.
    fn keep(&mut self, id: &str, branch: &str, tip: usize, needs: &[usize], below: &[usize]) {
        let header = needs.iter().map(|need| format!("-{}\n", nth(*need))).collect::<String>();
        let path = self.tmp.0.join(unique_name("in-"));
        std::fs::write(&path, format!("# v2 git bundle\n{header}{} refs/heads/{branch}\n\n", nth(tip))).unwrap();
        let bundle_bytes = std::fs::metadata(&path).unwrap().len();
        let at = self.carries.len() as i64;
        let kept = Handoff { bundle_bytes, bundle_sha256: sha256_file(&path).unwrap(), commit_count: 1 + below.len() as u64, ..handoff(id, "prj_a", branch, &nth(tip), at) };
        self.store.insert(&kept, &path).unwrap();
        self.carries.insert(nth(tip), nths(below).into_iter().chain([nth(tip)]).collect());
    }

    /// What a handoff of `feat/top` needing `wanted` is stacked on, and what
    /// nothing supplies (each with what it comes down to).
    fn under(&self, wanted: &[usize], limits: StackLimits) -> Result<(Vec<String>, Vec<Unresolved>), String> {
        let top = handoff("gho_top", "prj_a", "feat/top", &nth(900), 1);
        let carried: Carried<'_> = &|_, part| {
            self.looked.set(self.looked.get() + 1);
            Ok(self.carries[part.commit].clone())
        };
        let stack = self.store.stack_under(&top, &nths(wanted), 100, Look { held: &|commit| Ok(commit == nth(1)), carried: Some(carried), limits })?;
        Ok((stack.handoffs.into_iter().map(|s| s.handoff.id).collect(), stack.unresolved))
    }

    fn stacked(&self, wanted: &[usize]) -> Vec<String> {
        let (stack, unresolved) = self.under(wanted, StackLimits::HUB).unwrap();
        assert_eq!(unresolved, [], "{wanted:?}");
        stack
    }

    fn unresolved(&self, wanted: usize) -> Unresolved {
        let (stack, mut unresolved) = self.under(&[wanted], StackLimits::HUB).unwrap();
        assert_eq!((stack.len(), unresolved.len()), (0, 1), "{wanted}");
        unresolved.remove(0)
    }
}

/// Handoffs that need one another end the search, however many ways round
/// there are, and a stack past the most is refused, each read as no more
/// than headers.
#[test]
fn a_ring_of_handoffs_ends_and_a_stack_past_the_most_is_refused() {
    let mut w = Headers::new();
    // 101 and 102 need each other; 103 is on itself.
    w.keep("gho_101", "feat/x", 101, &[102], &[]);
    w.keep("gho_102", "feat/x", 102, &[101], &[]);
    w.keep("gho_103", "feat/x", 103, &[103], &[]);
    for wanted in [101, 102, 103] {
        assert_eq!(w.unresolved(wanted).commit, nth(wanted));
    }
    // 1 is held; 2, 3, ... each on the one before.
    for n in 2..=HANDOFF_CHAIN_MOST + 2 {
        w.keep(&format!("gho_{n}"), "feat/x", n, &[n - 1], &[]);
    }
    assert_eq!(w.stacked(&[HANDOFF_CHAIN_MOST + 1]), (2..=HANDOFF_CHAIN_MOST + 1).map(|n| format!("gho_{n}")).collect::<Vec<_>>(), "each after what it is built on");
    let why = w.under(&[HANDOFF_CHAIN_MOST + 2], StackLimits::HUB).unwrap_err();
    assert!(why.contains("not on origin") && why.contains("more than 16 handoffs"), "{why}");

    // Twelve, each needing every other: more ways round than are tried.
    for n in 201..213 {
        let others: Vec<usize> = (201..213).filter(|other| *other != n).collect();
        w.keep(&format!("gho_{n}"), "feat/x", n, &others, &[]);
    }
    let why = w.under(&[201], StackLimits::HUB).unwrap_err();
    assert!(why.contains("not on origin") && why.contains("commits the hub looks for"), "{why}");
}

/// Each bound on a search refuses it, said as origin lacking the base.
#[test]
fn a_search_for_a_stack_is_held_to_its_bytes_bundles_and_time() {
    let mut w = Headers::new();
    for n in 2..=5 {
        w.keep(&format!("gho_{n}"), "feat/x", n, &[n - 1], &[]);
    }
    let one = w.store.get("prj_a", "gho_2", 1).unwrap().unwrap().bundle_bytes;
    let hub = StackLimits::HUB;
    assert_eq!((hub.handoffs, hub.bytes, hub.read), (16, 128 << 20, 64));
    // Four are read for 5, each as large as the first.
    assert_eq!(w.under(&[5], StackLimits { bytes: one * 4, read: 4, ..hub }).unwrap().0.len(), 4);
    for (limits, said) in [
        (StackLimits { bytes: one * 4 - 1, ..hub }, "past the 1 MiB the hub joins"),
        (StackLimits { read: 3, ..hub }, "more than the 3 bundles the hub reads"),
        (StackLimits { handoffs: 3, ..hub }, "more than 3 handoffs never pushed"),
        (StackLimits { sought: 3, ..hub }, "more than the 3 commits the hub looks for"),
        (StackLimits { wait: Duration::ZERO, ..hub }, "took longer than the 0 s"),
    ] {
        let why = w.under(&[5], limits).unwrap_err();
        assert!(why.contains("not on origin") && why.contains(said), "{limits:?}: {why}");
    }
    // One whose size is not what was published is never read further.
    std::fs::OpenOptions::new().append(true).open(w.store.bundle_path("prj_a", "gho_2")).unwrap().set_len(one + 1).unwrap();
    assert_eq!(w.unresolved(5), Unresolved { commit: nth(5), lacks: nth(2) });
}

/// A handoff larger alone than a stack may be is passed over, its bundle
/// never read, for an older one that fits; where none does, it is named with
/// its size, never said to be no handoff at all.
#[test]
fn a_handoff_past_what_a_stack_may_be_is_passed_over_for_one_that_fits() {
    let mut w = Headers::new();
    w.keep("gho_2", "feat/x", 2, &[1], &[]);
    w.keep("gho_2_large", "feat/x", 2, &[1], &[]);
    // 40 is under the tip of both.
    w.keep("gho_30", "feat/top", 30, &[1], &[40]);
    w.keep("gho_31_large", "feat/top", 31, &[1], &[40]);
    w.keep("gho_5_large", "feat/x", 5, &[1], &[]);
    w.keep("gho_6", "feat/x", 6, &[5], &[]);
    let large = StackLimits::HUB.bytes + 1;
    assert_eq!(w.store.db().execute("UPDATE git_handoffs SET bundle_bytes = ?1 WHERE id LIKE '%large'", [large as i64]).unwrap(), 3);
    // One read each: those passed over are not among them.
    let once = StackLimits { read: 1, ..StackLimits::HUB };
    assert_eq!(w.under(&[2], once).unwrap(), (vec!["gho_2".into()], vec![]), "at the tip");
    assert_eq!(w.under(&[40], once).unwrap(), (vec!["gho_30".into()], vec![]), "below it");
    for wanted in [5, 6] {
        let why = w.under(&[wanted], StackLimits::HUB).unwrap_err();
        assert!(why.contains("not on origin") && why.contains("handoff gho_5_large") && why.contains("is 129 MiB, past the 128 MiB the hub joins") && why.contains("branch_push"), "{wanted}: {why}");
    }
    // Nothing at 7, but what the large one of the branch carries below its
    // tip was never looked into: it may be there.
    let why = w.under(&[7], StackLimits::HUB).unwrap_err();
    assert!(why.contains("handoff gho_31_large, never pushed, which it may be stacked on"), "{why}");
    // At the most exactly, they are looked at (and are not what was published).
    w.store.db().execute("UPDATE git_handoffs SET bundle_bytes = ?1 WHERE id LIKE '%large'", [(large - 1) as i64]).unwrap();
    assert_eq!(w.unresolved(5), Unresolved { commit: nth(5), lacks: nth(5) });
}

/// What was found on the way to a handoff not taken is let go of: neither
/// in the stack nor counted towards its bounds.
#[test]
fn a_dead_ends_ancestors_are_not_kept_in_the_stack() {
    let mut w = Headers::new();
    // At 10, the older roots; the newer needs 2 (found) and 999 (not).
    w.keep("gho_2", "feat/a", 2, &[1], &[]);
    w.keep("gho_10", "feat/x", 10, &[1], &[]);
    w.keep("gho_10_dead", "feat/x", 10, &[2, 999], &[]);
    assert_eq!(w.stacked(&[10]), ["gho_10"]);
    // 40 is under 30's tip; the newer of the branch roots on 3, and
    // carries another.
    w.keep("gho_3", "feat/a", 3, &[1], &[]);
    w.keep("gho_30", "feat/top", 30, &[1], &[40]);
    w.keep("gho_20", "feat/top", 20, &[3], &[21]);
    assert_eq!(w.stacked(&[40]), ["gho_30"]);
    // Room for the two and one on the way: none for those let go of.
    let three = StackLimits { handoffs: 3, ..StackLimits::HUB };
    assert_eq!(w.under(&[10, 40], three).unwrap(), (vec!["gho_10".into(), "gho_30".into()], vec![]));
}

/// A commit missed only for a ring, or for the branch that asked, is found
/// for the next that needs it.
#[test]
fn a_miss_in_a_ring_or_for_one_branch_is_never_held_against_another() {
    // The newer at 10 needs 11, which needs 10; the older at 10 roots it.
    let mut w = Headers::new();
    w.keep("gho_10", "feat/x", 10, &[1], &[]);
    w.keep("gho_11", "feat/x", 11, &[10], &[]);
    w.keep("gho_10_ring", "feat/x", 10, &[11], &[]);
    assert_eq!(w.stacked(&[10, 11]), ["gho_10", "gho_11"]);
    assert_eq!(w.stacked(&[11, 10]), ["gho_10", "gho_11"]);
    // The same met under one handoff that needs both.
    w.keep("gho_12", "feat/x", 12, &[10, 11], &[]);
    assert_eq!(w.stacked(&[12]), ["gho_10", "gho_11", "gho_12"]);

    // 50 is under the tip of one on `feat/y`: 60 (on `feat/x`) misses it,
    // 70 (on `feat/y`) finds it, and 60 then stands on it too.
    let mut w = Headers::new();
    w.keep("gho_60", "feat/x", 60, &[50], &[]);
    assert_eq!(w.unresolved(60), Unresolved { commit: nth(60), lacks: nth(50) }, "what it comes down to is said");
    w.keep("gho_80", "feat/y", 80, &[1], &[50]);
    w.keep("gho_70", "feat/y", 70, &[50], &[]);
    assert_eq!(w.unresolved(60), Unresolved { commit: nth(60), lacks: nth(50) });
    assert_eq!(w.stacked(&[60, 70]), ["gho_80", "gho_70", "gho_60"]);
    assert_eq!(w.stacked(&[70, 60]), ["gho_80", "gho_70", "gho_60"]);
}

/// Rounds of one branch, two commits each, the lowest on one nothing
/// supplies: whichever round is asked for, the newest or one with others
/// above it, each is given up once, the missing commit said, never the
/// search's own bound; and an older handoff of it all at the same tip is
/// then taken.
#[test]
fn a_deep_stack_on_a_lost_base_says_which_or_falls_back_to_a_whole_one() {
    const ROUNDS: usize = 8;
    let (tip, lost) = (|round: usize| 10 * round + 2, 999);
    let rounds = |w: &mut Headers| {
        for round in 1..=ROUNDS {
            let base = if round == 1 { lost } else { tip(round - 1) };
            w.keep(&format!("gho_{round}"), "feat/top", tip(round), &[base], &[tip(round) - 1]);
        }
    };
    // Every commit looked for once: each round's tip, and the lost one.
    let once = StackLimits { sought: ROUNDS + 1, ..StackLimits::HUB };
    let mut w = Headers::new();
    rounds(&mut w);
    for asked in 1..=ROUNDS {
        assert_eq!(w.under(&[tip(asked)], once).unwrap(), (vec![], vec![Unresolved { commit: nth(tip(asked)), lacks: nth(lost) }]), "round {asked}");
    }
    for asked in [3, ROUNDS] {
        let mut w = Headers::new();
        let below: Vec<usize> = (1..=asked).flat_map(|round| [tip(round) - 1, tip(round)]).filter(|n| *n != tip(asked)).collect();
        w.keep("gho_whole", "feat/top", tip(asked), &[1], &below);
        rounds(&mut w);
        assert_eq!(w.under(&[tip(asked)], once).unwrap(), (vec!["gho_whole".into()], vec![]), "round {asked}");
    }
}

/// A handoff of one commit carries nothing below its tip: stacked, it is
/// never looked into for another; one of more is.
#[test]
fn a_stacked_handoff_of_one_commit_is_never_looked_into() {
    let mut w = Headers::new();
    w.keep("gho_2", "feat/x", 2, &[1], &[]);
    w.keep("gho_3", "feat/x", 3, &[2], &[]);
    let missing = Unresolved { commit: nth(999), lacks: nth(999) };
    assert_eq!(w.under(&[3, 999], StackLimits::HUB).unwrap(), (vec!["gho_2".into(), "gho_3".into()], vec![missing]));
    assert_eq!(w.looked.get(), 0);
    w.keep("gho_5", "feat/x", 5, &[3], &[4]);
    assert_eq!(w.stacked(&[5, 4]), ["gho_2", "gho_3", "gho_5"]);
    assert_eq!(w.looked.get(), 1);
}

/// A branch begun under another's tip that merges that tip needs both: one
/// handoff, of another branch, carries them, whichever is asked for first.
#[tokio::test]
async fn a_merge_of_an_unpushed_tip_finds_what_that_handoff_carries_below_it() {
    let mut h = Headers::new();
    h.keep("gho_1", "feat/x", 3, &[1], &[2]);
    for wanted in [[2, 3], [3, 2]] {
        assert_eq!(h.stacked(&wanted), ["gho_1"]);
    }

    let w = StackWorld::new();
    let c1 = commit(&w.a, "one.txt", "1\n", "C1");
    let c2 = commit(&w.a, "one.txt", "1\n2\n", "C2");
    w.publish("gho_1", &w.b0).await;
    sh(&w.a, &["checkout", "-q", "-b", "feat/y", &c1]);
    commit(&w.a, "mine.txt", "mine\n", "mine");
    sh(&w.a, &["merge", "-q", "--no-ff", "-m", "M", &c2]);
    let tip = sh(&w.a, &["rev-parse", "HEAD"]);
    w.publish("gho_2", &c2).await;
    let mut needs = prerequisites_of(&w.store.bundle_path(w.project.as_str(), "gho_2")).unwrap();
    let mut both = vec![c1.clone(), c2.clone()];
    needs.sort();
    both.sort();
    assert_eq!(needs, both);

    let repo = w.clone("r", &["--depth=1"]);
    let got = w.fetch("gho_2", &repo).await.unwrap();
    assert_eq!((got["bridged"].as_bool(), got["commit"].as_str()), (Some(true), Some(tip.as_str())), "{got}");
    assert_eq!(sh(&repo, &["merge-base", "HEAD", "refs/pill/handoffs/feat/y"]), w.b0);
    w.cache_is_clean(&[&c1, &c2, &tip]);
    let node = w.engine(&w.a);
    let pushed = push_with(&project_flow(&w.store, &w.project, &w.origin, &node, &thread_n(70), false, 3), &json!({ "handoff": "gho_2", "remote_branch": "wip/y" }), "ghp_1".into()).await.unwrap();
    assert_eq!(pushed["stacked_on"].as_array().map(Vec::len), Some(1), "{pushed}");
    assert_eq!(on_origin(&w.bare, "wip/y"), Some(tip));
}

/// A repository handoffs were joined in, left by a hub that stopped, is
/// swept once stale; the cache beside it, and one in use, never.
#[test]
fn a_joined_repository_left_behind_is_swept_once_stale() {
    let tmp = Tmp::new();
    let store = Store::open(&tmp.0).unwrap();
    let cache = store.cache_path("prj_a", "https://github.com/o/r");
    let beside = cache.parent().unwrap().to_path_buf();
    let (stale, fresh) = (beside.join(format!("{JOINED_PREFIX}stale")), beside.join(format!("{JOINED_PREFIX}fresh")));
    for dir in [&cache, &stale, &fresh] {
        std::fs::create_dir_all(dir.join("objects/pack")).unwrap();
        std::fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    }
    let long_ago = std::time::SystemTime::now() - STALE - Duration::from_secs(60);
    for dir in [&cache, &stale] {
        std::fs::File::open(dir).unwrap().set_modified(long_ago).unwrap();
    }
    assert_eq!(store.sweep(1).unwrap(), 0);
    assert_eq!((cache.exists(), stale.exists(), fresh.exists()), (true, false, true));
}

#[cfg(unix)]
fn packs_in(cache: &Path) -> usize {
    std::fs::read_dir(cache.join("objects/pack")).unwrap().filter(|entry| entry.as_ref().unwrap().path().extension().is_some_and(|ext| ext == "pack")).count()
}

/// A cache of origin due to be cleaned up is left so by `git_fetch`, whose
/// caller waits for it, and is cleaned up by the sweep: never while a call
/// holds it, and no longer than until one wants it: left to its work while
/// none does. A `git_fetch` asked for with a clean-up well under way has that
/// ended at once, the cache whole.
#[cfg(unix)]
#[tokio::test]
async fn a_sweep_cleans_up_a_cache_of_origin_and_lets_go_of_it_for_a_git_fetch() {
    use std::os::unix::fs::PermissionsExt;
    let w = StackWorld::new();
    let (cache, root) = (w.cache(), w.tmp.0.join("hub/git-handoffs"));
    w.sync();
    sh(&cache, &["config", "gc.autoPackLimit", "1"]);
    let repo = w.clone("caller", &[]);
    let node = w.engine(&repo);
    let flow = project_flow(&w.store, &w.project, &w.origin, &node, &thread_n(70), false, 2);
    let args = json!({ "branch": "main" });
    let moved = w.drift("one.txt");
    let got = git_fetch_with(&flow, &args, false, true).await.unwrap();
    assert_eq!(got["commit"].as_str(), Some(moved.as_str()), "{got}");
    assert_eq!(packs_in(&cache), 2, "due, and left to the sweep");

    // Held by a call: left alone.
    let lock = cache_lock(&cache);
    let held = lock.lock().await;
    clean_caches_up(&root).await;
    assert_eq!(packs_in(&cache), 2);
    drop(held);
    drop(lock);

    // Git stops partway, where it asks this hook of an old object no ref has,
    // until it is ended.
    std::fs::write(w.tmp.0.join("old"), "old").unwrap();
    let old = sh(&cache, &["hash-object", "-w", w.tmp.0.join("old").to_str().unwrap()]);
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(60 * 24 * 60 * 60);
    std::fs::File::open(cache.join("objects").join(&old[..2]).join(&old[2..])).unwrap().set_modified(long_ago).unwrap();
    let (hook, stalled) = (w.tmp.0.join("stall"), w.tmp.0.join("stalled"));
    std::fs::write(&hook, format!("#!/bin/sh\n: > '{}'\nsleep 600\n", stalled.display())).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o700)).unwrap();
    sh(&cache, &["config", "gc.recentObjectsHook", hook.to_str().unwrap()]);
    let moved = w.drift("two.txt");
    let fetching = async {
        while !stalled.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // Nobody wants the cache: looked for many times over, and git let be.
        // (The lock is asked for last, for that alone may end it.)
        tokio::time::sleep(CLEAN_UP_YIELDS * 40).await;
        assert!(cache.join("gc.pid").exists() && cache_lock(&cache).try_lock().is_err(), "a clean-up is under way");
        git_fetch_with(&flow, &args, false, true).await.unwrap()
    };
    // (Far less than the clean-up would take, or may.)
    let ((), got) = tokio::time::timeout(Duration::from_secs(60), async { tokio::join!(clean_caches_up(&root), fetching) }).await.expect("the fetch never waits for the clean-up");
    assert_eq!(got["commit"].as_str(), Some(moved.as_str()), "{got}");
    assert!(!cache.join("gc.pid").exists() && !cache.join("gc.log").exists(), "ended, and not held back from the next");
    assert_eq!(packs_in(&cache), 3);
    sh(&cache, &["fsck", "--strict", "--no-progress"]);

    sh(&cache, &["config", "--unset", "gc.recentObjectsHook"]);
    clean_caches_up(&root).await;
    assert!(packs_in(&cache) < 3, "done by the next sweep");
    assert!(Git::default().has_commit(&cache, &moved));
}

/// `main` was B0, S (a secret in), T (taken out), of handoffs still kept;
/// then origin is rewritten to B0, N. Work still on T resolves to them, down
/// to a base origin has: no way up puts S back, whether it reached origin
/// through Pill or outside it. The work alone, replayed onto N, goes.
#[tokio::test]
async fn a_stack_never_puts_back_what_origin_purged_above_a_base_it_kept() {
    for through_pill in [true, false] {
        let w = StackWorld::new();
        let secret = commit(&w.a, "secret.txt", "hunter2\n", "secret in");
        w.publish("gho_S", &w.b0).await;
        sh(&w.a, &["rm", "-q", "secret.txt"]);
        sh(&w.a, &["commit", "-q", "-m", "secret out"]);
        let out = sh(&w.a, &["rev-parse", "HEAD"]);
        w.publish("gho_T", &secret).await;
        let node = w.engine(&w.a);
        let flow = |hive, now| project_flow(&w.store, &w.project, &w.origin, &node, &thread_n(70), hive, now);
        if through_pill {
            push_with(&flow(true, 3), &json!({ "handoff": "gho_S", "remote_branch": "main" }), "ghp_1".into()).await.unwrap();
            push_with(&flow(true, 4), &json!({ "handoff": "gho_T", "remote_branch": "main" }), "ghp_2".into()).await.unwrap();
        } else {
            sh(&w.a, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
            hub_git().sync_cache(&w.cache(), &Remote { url: file_url(&w.bare), auth: None, allow_local: true }).unwrap();
        }
        assert_eq!(on_origin(&w.bare, "main"), Some(out.clone()));
        let work = commit(&w.a, "work.txt", "work\n", "W");
        w.publish("gho_W", &out).await;

        sh(&w.dev, &["checkout", "-q", "-b", "fresh", &w.b0]);
        let new = commit(&w.dev, "new.txt", "new\n", "N");
        sh(&w.dev, &["push", "-q", "--force", "origin", "fresh:main", "fresh:wip/lease"]);
        sh(&w.bare, &["gc", "-q", "--prune=now"]);
        let git = Git::default();
        assert!(!git.has_commit(&w.bare, &secret) && git.has_commit(&w.cache(), &secret));

        let ways = [
            push_with(&flow(false, 5), &json!({ "handoff": "gho_W", "remote_branch": "wip/w" }), "ghp_no".into()).await,
            push_with(&flow(true, 5), &json!({ "handoff": "gho_W", "remote_branch": "wip/h" }), "ghp_no".into()).await,
            push_with(&flow(true, 5), &json!({ "handoff": "gho_W", "remote_branch": "wip/lease", "force_with_lease": new }), "ghp_no".into()).await,
            tag_with(&flow(true, 5), &json!({ "action": "push", "tag": "snap", "handoff_id": "gho_W" })).await,
        ];
        for (way, done) in ["a worker's push", "the Hive's", "a replace", "a tag"].into_iter().zip(ways) {
            let why = done.unwrap_err();
            assert!(why.contains("not on origin") && why.contains("dropped or rewritten there"), "through Pill {through_pill}, {way}: {why}");
        }
        assert_eq!(sh(&w.bare, &["for-each-ref", "--format=%(refname) %(objectname)"]), format!("refs/heads/main {new}\nrefs/heads/wip/lease {new}"));
        assert!([&secret, &out, &work].iter().all(|sha| !git.has_commit(&w.bare, sha)), "origin was sent none of it");
        assert_eq!(sh(&w.bare, &["log", "--all", "--format=%H", "--", "secret.txt"]), "");
        assert_eq!(taken_in(&w.cache()), "");

        sh(&w.a, &["fetch", "-q", "origin", "main"]);
        sh(&w.a, &["rebase", "-q", "--onto", "FETCH_HEAD", &out]);
        w.publish("gho_clean", &new).await;
        push_with(&flow(false, 6), &json!({ "handoff": "gho_clean", "remote_branch": "wip/w" }), "ghp_3".into()).await.unwrap();
        assert!(!git.has_commit(&w.bare, &secret));
    }
}

/// A stacked push or tag refused for what its caller got wrong (a tag's name
/// taken, a branch that is no fast-forward, a lease at another commit, an AI
/// trailer) leaves the cache none of the stack: put right, it goes up, the
/// lower handoff never pushed by itself.
#[tokio::test]
async fn a_stacked_push_or_tag_got_wrong_goes_up_once_put_right() {
    let stacked = async || {
        let w = StackWorld::new();
        let c1 = commit(&w.a, "one.txt", "1\n", "C1");
        w.publish("gho_1", &w.b0).await;
        let c2 = commit(&w.a, "two.txt", "2\n", "C2");
        w.publish("gho_2", &c1).await;
        (w, c1, c2)
    };

    let (w, c1, c2) = stacked().await;
    sh(&w.dev, &["push", "-q", "origin", "main:refs/tags/taken", "main:refs/heads/dev"]);
    let node = w.engine(&w.a);
    let tag = async |name: &str, message: Option<&str>| tag_with(&project_flow(&w.store, &w.project, &w.origin, &node, &thread_n(70), true, 3), &json!({ "action": "push", "tag": name, "handoff_id": "gho_2", "message": message })).await;
    for (name, said) in [("taken", "never overwritten"), ("dev", "names a branch")] {
        let why = tag(name, None).await.unwrap_err();
        assert!(why.contains(said), "{why}");
        w.cache_is_clean(&[&c1, &c2]);
    }
    let tagged = tag("free", Some("Said")).await.unwrap();
    assert_eq!((tagged["annotated"].as_bool(), tagged["stacked_on"].as_array().map(Vec::len)), (Some(true), Some(1)), "{tagged}");
    assert_eq!((tag_on(&w.bare, "free"), tag_on(&w.bare, "taken")), (Some(c2), Some(w.b0.clone())));

    // `wip/x` was pushed from work since begun again: a worker's own, and
    // whoever's for the Hive.
    for hive in [false, true] {
        let (w, c1, c2) = stacked().await;
        sh(&w.a, &["checkout", "-q", "-b", "feat/before", &w.b0]);
        let before = commit(&w.a, "before.txt", "before\n", "before");
        w.publish("gho_before", &w.b0).await;
        let node = w.engine(&w.a);
        let push = async |id: &str, lease: Option<&str>, now: i64| push_with(&project_flow(&w.store, &w.project, &w.origin, &node, &thread_n(70), hive, now), &json!({ "handoff": id, "remote_branch": "wip/x", "force_with_lease": lease }), format!("ghp_{now}")).await;
        push("gho_before", None, 3).await.unwrap();
        for (lease, said) in [(None, if hive { "not a fast-forward" } else { "not built on" }), (Some(w.b0.as_str()), if hive { "lease mismatch" } else { "not built on" })] {
            let why = push("gho_2", lease, 4).await.unwrap_err();
            assert!(why.contains(said), "hive {hive}, {lease:?}: {why}");
            w.cache_is_clean(&[&c1, &c2]);
        }
        let pushed = push("gho_2", Some(&before), 5).await.unwrap();
        assert_eq!((pushed["forced"].as_bool(), pushed["stacked_on"].as_array().map(Vec::len)), (Some(true), Some(1)), "{pushed}");
        assert_eq!(on_origin(&w.bare, "wip/x"), Some(c2));
    }

    let (w, c1, c2) = stacked().await;
    let ai = commit(&w.a, "ai.txt", "ai\n", "C3\n\nCo-Authored-By: Claude <noreply@anthropic.com>");
    w.publish("gho_ai", &c2).await;
    let (node, strict) = (w.engine(&w.a), StrictOrigin(w.bare.clone()));
    let push = async |id: &str, now: i64| push_with(&project_flow(&w.store, &w.project, &strict, &node, &thread_n(70), false, now), &json!({ "handoff": id, "remote_branch": "wip/s" }), format!("ghp_{now}")).await;
    assert!(push("gho_ai", 3).await.unwrap_err().contains("AI attribution"));
    w.cache_is_clean(&[&c1, &c2, &ai]);
    push("gho_2", 4).await.unwrap();
    assert_eq!(on_origin(&w.bare, "wip/s"), Some(c2));
}

/// A stacked push origin itself refused, its stack taken in by then, leaves
/// the lower commits in the cache, where they read as any origin dropped:
/// the next is refused until the lower handoff is pushed by name, as it
/// says.
#[cfg(unix)]
#[tokio::test]
async fn a_stack_whose_push_failed_goes_up_once_its_lower_handoff_is_pushed() {
    use std::os::unix::fs::PermissionsExt;
    let w = StackWorld::new();
    let c1 = commit(&w.a, "one.txt", "1\n", "C1");
    w.publish("gho_1", &w.b0).await;
    let c2 = commit(&w.a, "two.txt", "2\n", "C2");
    w.publish("gho_2", &c1).await;

    let hook = w.bare.join("hooks/pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let node = w.engine(&w.a);
    let push = async |id: &str, to: &str, now: i64| push_with(&project_flow(&w.store, &w.project, &w.origin, &node, &thread_n(70), false, now), &json!({ "handoff": id, "remote_branch": to }), format!("ghp_{now}")).await;
    let why = push("gho_2", "wip/s", 3).await.unwrap_err();
    assert!(why.contains("origin refused the push"), "{why}");
    std::fs::remove_file(&hook).unwrap();
    let why = push("gho_2", "wip/s", 4).await.unwrap_err();
    assert!(why.contains("an earlier push of it failed") && why.contains("push the handoff that carries it first") && why.contains(&c1[..12]), "{why}");
    push("gho_1", "wip/one", 5).await.unwrap();
    let pushed = push("gho_2", "wip/s", 6).await.unwrap();
    assert!(pushed.get("stacked_on").is_none(), "on origin now, it is stacked on nothing: {pushed}");
    assert_eq!(on_origin(&w.bare, "wip/s"), Some(c2));
}

/// `H1` carries C1, P (a branch of its own, off the same base) and their
/// merge; `H2` is built on C1 alone. P dropped by origin is no part of what
/// `H2` puts up, and does not keep it back; C1 dropped is, and does,
/// whichever way it goes up.
#[tokio::test]
async fn only_what_a_stacked_handoff_would_put_up_is_held_to_what_origin_dropped() {
    let ways = ["a worker's push", "the Hive's", "a replace", "a tag"];
    for (way, name) in ways.into_iter().enumerate() {
        for dropped_under in [false, true] {
            let w = StackWorld::new();
            let c1 = commit(&w.a, "one.txt", "1\n", "C1");
            sh(&w.a, &["checkout", "-q", "-b", "side", &w.b0]);
            let beside = commit(&w.a, "secret.txt", "hunter2\n", "P");
            sh(&w.a, &["checkout", "-q", "feat/x"]);
            sh(&w.a, &["merge", "-q", "--no-ff", "-m", "M", &beside]);
            w.publish("gho_1", &w.b0).await;
            sh(&w.a, &["reset", "-q", "--hard", &c1]);
            let c3 = commit(&w.a, "three.txt", "3\n", "C3");
            w.publish("gho_2", &c1).await;

            let dropped = if dropped_under { &c1 } else { &beside };
            sh(&w.a, &["push", "-q", "origin", &format!("{dropped}:refs/heads/gone"), &format!("{}:refs/heads/wip/lease", w.b0)]);
            w.sync();
            sh(&w.dev, &["push", "-q", "origin", "--delete", "gone"]);
            w.sync();
            assert!(Git::default().has_commit(&w.cache(), dropped));

            let node = w.engine(&w.a);
            let flow = |hive| project_flow(&w.store, &w.project, &w.origin, &node, &thread_n(70), hive, 3);
            let (done, up) = match way {
                0 => (push_with(&flow(false), &json!({ "handoff": "gho_2", "remote_branch": "wip/w" }), "ghp_1".into()).await, "refs/heads/wip/w"),
                1 => (push_with(&flow(true), &json!({ "handoff": "gho_2", "remote_branch": "wip/h" }), "ghp_1".into()).await, "refs/heads/wip/h"),
                2 => (push_with(&flow(true), &json!({ "handoff": "gho_2", "remote_branch": "wip/lease", "force_with_lease": w.b0 }), "ghp_1".into()).await, "refs/heads/wip/lease"),
                _ => (tag_with(&flow(true), &json!({ "action": "push", "tag": "snap", "handoff_id": "gho_2" })).await, "refs/tags/snap"),
            };
            if dropped_under {
                let why = done.unwrap_err();
                assert!(why.contains("dropped or rewritten there") && why.contains(&c1[..12]), "{name}: {why}");
                assert_eq!(sh(&w.bare, &["for-each-ref", "--format=%(refname) %(objectname)"]), format!("refs/heads/main {b0}\nrefs/heads/wip/lease {b0}", b0 = w.b0), "{name}");
            } else {
                let done = done.unwrap_or_else(|why| panic!("{name}: {why}"));
                assert_eq!(done["stacked_on"].as_array().map(Vec::len), Some(1), "{name}: {done}");
                assert_eq!(sh(&w.bare, &["rev-list", &format!("{}..{up}", w.b0)]), format!("{c3}\n{c1}"), "{name}");
            }
            assert_eq!(taken_in(&w.cache()), "", "{name}");
        }
    }
}

/// A stacked handoff is pushed or tagged with what it is built on, which is
/// said, every commit of it held to the repository's `no_ai_attribution`;
/// once origin drops the lower one, or the base of the lowest, it is
/// refused, whoever asks.
#[tokio::test]
async fn a_stacked_handoff_is_pushed_and_tagged_whole_only_while_its_lowest_base_is_on_origin() {
    let w = StackWorld::new();
    let c1 = commit(&w.a, "one.txt", "1\n", "C1");
    w.publish("gho_1", &w.b0).await;
    let c2 = commit(&w.a, "two.txt", "2\n", "C2");
    w.publish("gho_2", &c1).await;
    // Another pair, for the tag: neither ever near origin.
    sh(&w.a, &["checkout", "-q", "-b", "feat/t", &w.b0]);
    let t1 = commit(&w.a, "t1.txt", "1\n", "T1");
    w.publish("gho_t1", &w.b0).await;
    let t2 = commit(&w.a, "t2.txt", "2\n", "T2");
    w.publish("gho_t2", &t1).await;

    let node = w.engine(&w.a);
    let strict = StrictOrigin(w.bare.clone());
    let flow = |remotes, hive, now| project_flow(&w.store, &w.project, remotes, &node, &thread_n(70), hive, now);
    // A commit at fault in the lower handoff alone: a pair for each way.
    for way in ["push", "tag"] {
        sh(&w.a, &["checkout", "-q", "-b", &format!("feat/ai-{way}"), &w.b0]);
        let ai = commit(&w.a, "ai.txt", way, "AI\n\nCo-Authored-By: Claude <noreply@anthropic.com>");
        w.publish(&format!("gho_{way}1"), &w.b0).await;
        commit(&w.a, "ai2.txt", "2\n", "clean");
        let id = format!("gho_{way}2");
        w.publish(&id, &ai).await;
        let why = match way {
            "push" => push_with(&flow(&strict, false, 3), &json!({ "handoff": id, "remote_branch": "wip/ai" }), "ghp_no".into()).await,
            _ => tag_with(&flow(&strict, true, 3), &json!({ "action": "push", "tag": "snap-ai", "handoff_id": id })).await,
        }
        .unwrap_err();
        assert!(why.contains("AI attribution") && why.contains(&ai[..12]), "{why}");
    }
    assert_eq!((on_origin(&w.bare, "wip/ai"), tag_on(&w.bare, "snap-ai")), (None, None));

    let on = |id: &str, commit: &str, branch: &str| json!([{ "handoff": id, "commit": commit, "branch": branch, "source_thread": thread_n(70), "auto": false }]);
    let pushed = push_with(&flow(&strict, false, 4), &json!({ "handoff": "gho_2", "remote_branch": "wip/stacked" }), "ghp_1".into()).await.unwrap();
    assert_eq!((&pushed["handoff"], &pushed["stacked_on"]), (&json!("gho_2"), &on("gho_1", &c1, "feat/x")), "{pushed}");
    assert_eq!(on_origin(&w.bare, "wip/stacked"), Some(c2.clone()));
    assert_eq!(sh(&w.bare, &["rev-list", &format!("{}..wip/stacked", w.b0)]), format!("{c2}\n{c1}"));
    let tagged = tag_with(&flow(&strict, true, 5), &json!({ "action": "push", "tag": "snap", "handoff_id": "gho_t2" })).await.unwrap();
    assert_eq!(tagged["stacked_on"], on("gho_t1", &t1, "feat/t"), "{tagged}");
    assert_eq!(tag_on(&w.bare, "snap"), Some(t2));
    // Built on origin alone: nothing more is said.
    let alone = push_with(&flow(&strict, false, 5), &json!({ "handoff": "gho_1", "remote_branch": "wip/one" }), "ghp_2".into()).await.unwrap();
    assert!(alone.get("stacked_on").is_none(), "{alone}");

    // Gone from origin, its lowest base still there: never put back.
    sh(&w.dev, &["push", "-q", "origin", "--delete", "wip/stacked", "wip/one"]);
    for why in [
        tag_with(&flow(&strict, true, 5), &json!({ "action": "push", "tag": "snap-gone", "handoff_id": "gho_2" })).await.unwrap_err(),
        push_with(&flow(&strict, true, 5), &json!({ "handoff": "gho_2", "remote_branch": "wip/gone" }), "ghp_no".into()).await.unwrap_err(),
    ] {
        assert!(why.contains("not on origin") && why.contains(&c1[..12]), "{why}");
    }
    assert_eq!((tag_on(&w.bare, "snap-gone"), on_origin(&w.bare, "wip/gone")), (None, None));
    assert_eq!(taken_in(&w.cache()), "", "nothing taken in is left");

    // Origin begun afresh: the cache still holds all of it, origin none.
    let new = cut_over(&w.dev);
    sh(&w.dev, &["push", "-q", "origin", "--delete", "snap"]);
    sh(&w.dev, &["push", "-q", "origin", "fresh:wip/lease"]);
    for (hive, args) in [(false, json!({ "handoff": "gho_2", "remote_branch": "wip/w" })), (true, json!({ "handoff": "gho_2", "remote_branch": "wip/h" })), (true, json!({ "handoff": "gho_2", "remote_branch": "wip/lease", "force_with_lease": new }))] {
        let why = push_with(&flow(&w.origin, hive, 6), &args, "ghp_no".into()).await.unwrap_err();
        assert!(why.contains("not on origin"), "{why}");
    }
    let why = tag_with(&flow(&w.origin, true, 6), &json!({ "action": "push", "tag": "snap", "handoff_id": "gho_2" })).await.unwrap_err();
    assert!(why.contains("not on origin"), "{why}");
    assert_eq!(sh(&w.bare, &["for-each-ref", "--format=%(refname) %(objectname)"]), format!("refs/heads/main {new}\nrefs/heads/wip/lease {new}"));
    assert_eq!(taken_in(&w.cache()), "");
}

/// A bridge past what is sent, cut from a cache that knows all the checkout
/// shares with origin, is refused as that at once, never as origin's failure
/// (it is away here). So for a handoff on origin's history and for one
/// stacked on another never pushed. A cache behind on what a full checkout
/// shares asks origin first, whose answer may leave out what is too much.
#[tokio::test]
async fn a_warm_caches_refusal_of_a_bridge_past_what_is_sent_stands_unless_a_sync_could_change_it() {
    /// To a machine that takes one pack alone.
    async fn fetch(w: &StackWorld, id: &str, repo: &Path) -> Result<Value, String> {
        let node = w.engine(repo);
        let flow = Flow { takes_bridge_multipack: false, ..project_flow(&w.store, &w.project, &w.origin, &node, &thread_n(70), false, 2) };
        fetch_with(&flow, &json!({ "handoff": id })).await
    }
    let mut w = StackWorld::new();
    sh(&w.dev, &["push", "-q", "origin", "main:old"]);
    for n in 0..3usize {
        std::fs::write(w.dev.join(format!("clip{n}.bin")), &noise((n + 1) * (700 << 10))[n * (700 << 10)..]).unwrap();
        sh(&w.dev, &["add", "."]);
        sh(&w.dev, &["commit", "-q", "-m", &format!("M{n}")]);
    }
    sh(&w.dev, &["push", "-q", "origin", "main"]);
    sh(&w.dev, &["checkout", "-q", "-b", "side"]);
    let side = commit(&w.dev, "side.txt", "s\n", "S");
    sh(&w.dev, &["push", "-q", "origin", "side"]);
    sh(&w.dev, &["checkout", "-q", "main"]);
    // `late` on origin's `side`, and `top` on `late`, neither pushed.
    let publisher = w.clone("publisher", &["--depth=1", "--branch=side"]);
    let at_b0 = std::mem::replace(&mut w.a, publisher);
    sh(&w.a, &["checkout", "-q", "-b", "feat/late"]);
    let late = commit(&w.a, "late.txt", "late\n", "late");
    w.publish("gho_late", &side).await;
    sh(&w.a, &["checkout", "-q", "-b", "feat/top"]);
    commit(&w.a, "top.txt", "top\n", "top");
    w.publish("gho_top", &late).await;
    w.sync();
    bridge_split_at(&file_url(&w.bare), 1 << 20);

    let away = w.tmp.0.join("origin-away.git");
    std::fs::rename(&w.bare, &away).unwrap();
    for id in ["gho_late", "gho_top"] {
        let why = fetch(&w, id, &at_b0).await.unwrap_err();
        assert!(why.starts_with("the bridge would be \u{2248}3 MiB, past the 1 MiB the hub sends; this machine runs"), "{id}: {why}");
    }
    std::fs::rename(&away, &w.bare).unwrap();

    // A full checkout at a commit the cache is behind on: by `old` alone the
    // bridge is all of `side`, past what is sent; by what it is at, S alone.
    let at = w.drift("small.txt");
    let full = w.clone("full", &["--single-branch", "--branch=main"]);
    sh(&full, &["fetch", "-q", "origin", "old:refs/remotes/origin/old"]);
    assert!(!Git::default().has_commit(&w.cache(), &at), "the premise: behind");
    let got = fetch(&w, "gho_late", &full).await.unwrap();
    assert_eq!((got["bridged_commits"].as_u64(), got["commit"].as_str()), (Some(1), Some(late.as_str())), "{got}");
}

/// `git_fetch` with no `repo`, of several, on a machine that is connected
/// but does not answer: `repo` is asked for within [`ORIGIN_WAIT`], never
/// after the wait a bundle is given ([`NODE_WAIT`]).
#[tokio::test(start_paused = true)]
async fn a_machine_that_does_not_say_its_origin_never_holds_up_the_refusal_to_guess() {
    let tmp = Tmp::new();
    let store = Arc::new(Store::open(&tmp.0.join("hub")).unwrap());
    let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
    let several = ProjectOrigin { bare: tmp.0.join("never-reached.git"), repos: vec!["https://github.com/org/other".into(), "https://github.com/org/proj".into()] };
    let began = tokio::time::Instant::now();
    let why = git_fetch_with(&project_flow(&store, &project, &several, &SilentNode, &thread_n(83), false, 1), &json!({ "branch": "main" }), false, true).await.unwrap_err();
    assert_eq!(why, pick_repo(&several.repos, None).unwrap_err());
    let waited = began.elapsed();
    assert!(waited >= ORIGIN_WAIT && waited < ORIGIN_WAIT * 2 && ORIGIN_WAIT < NODE_WAIT, "{waited:?}");
}
