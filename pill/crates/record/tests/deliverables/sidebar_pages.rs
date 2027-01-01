//! Sidebar Pages in the record (`sidebar_page.*`, S1): a page published
//! and published again, its slug unique on its sidebar, moved and
//! reordered, hidden and brought back, reverted (history append-only),
//! said ready, its errors kept, its store set compare-and-set, its datasets
//! filled, deleted with its entries; a new page's id a member's alone to
//! choose; and every page fenced as its sidebar is: a project's thread its
//! own project's (and Home's), never another project's, nothing across a
//! sealed compartment, each refused as not there. A deliverable pinned
//! (S7): its defaults, once per sidebar, seen only by who sees the
//! deliverable, never across a sealed wall, refusing every HTML verb, and
//! unpinned leaving the deliverable whole.
//!
//! Run with `cargo test -p pill-record --test deliverables sidebar_pages::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, CHOSEN_ID_REFUSED};
use serde_json::json;

fn blob(n: u64) -> String {
    format!("sha256:{n:064x}")
}

fn publish(project: Option<&ProjectId>, slug: &str, bundle: u64) -> SidebarPageUpsert {
    SidebarPageUpsert {
        project: project.cloned(),
        home: project.is_none(),
        slug: Some(slug.into()),
        title: Some("Release board".into()),
        icon: Some("kanban".into()),
        bundle_sha256: blob(bundle),
        ..Default::default()
    }
}

fn page_of(applied: &Applied) -> (SidebarPageId, u32, bool) {
    match &applied.output {
        Output::SidebarPage { id, version, created, .. } => (id.clone(), *version, *created),
        other => panic!("not a page: {other:?}"),
    }
}

fn page(w: &World, id: &SidebarPageId) -> SidebarPage {
    w.store.find::<SidebarPage>(id.as_str()).unwrap().expect("the page is there")
}

fn not_found(rejected: &Rejected, kind: RowKind) -> bool {
    matches!(rejected, Rejected::NotFound { row } if row.kind == kind)
}

/// The refusal of a project's thread naming another project, word for word:
/// the same whether that project is open, sealed or not there.
fn other_project(rejected: &Rejected) -> bool {
    matches!(rejected, Rejected::NotAllowed { reason } if reason == "a project's thread reaches the Views of its own project and Home alone, never another project's: leave out `project`, or name `home`")
}

fn listed(w: &World, actor: &Actor, args: SidebarPageListArgs) -> Vec<String> {
    let answer = w.store.sidebar_page_list(actor, &args).unwrap();
    answer["pages"].as_array().unwrap().iter().map(|p| p["slug"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn a_thread_publishes_its_projects_page_and_publishes_it_again() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds the board");
    let me = World::agent(&worker);

    // Left out, the project is its own.
    let first = w.ok(me.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { project: None, home: false, ..publish(None, "release-board", 1) }));
    let (id, version, created) = page_of(&first);
    assert_eq!((version, created), (1, true));
    let made = page(&w, &id);
    assert_eq!(made.project.as_ref(), Some(&launch));
    assert_eq!((made.status, made.layout, made.kit_version), (SidebarPageStatus::Pinned, SidebarPageLayout::Wide, SIDEBAR_PAGE_KIT_LEAST));
    assert_eq!(made.created_by_thread.as_ref(), Some(&worker));
    assert_eq!(made.versions.len(), 1);
    assert!(events_of(&first.events, EventKind::SidebarPagePublished).len() == 1);

    // The same slug publishes a new version.
    let again = w.ok(me.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { note: Some("Adds the burn-down".into()), ..publish(Some(&launch), "release-board", 2) }));
    assert_eq!(page_of(&again), (id.clone(), 2, false));
    let now = page(&w, &id);
    assert_eq!(now.bundle_sha256, blob(2));
    assert_eq!(now.versions.iter().map(|v| v.version).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(now.versions[1].note.as_deref(), Some("Adds the burn-down"));

    // The same bundle again: nothing written, nobody told.
    let same = w.ok(me.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "release-board", 2)));
    assert!(same.events.is_empty(), "{:?}", same.events);
    assert_eq!(page(&w, &id).rev, now.rev);

    // A publish that names the version it read: refused on any but the live
    // one, and nothing written.
    let at = |version: u32, bundle: u64| Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(id.clone()), expected_version: Some(version), ..publish(Some(&launch), "release-board", bundle) });
    let late = w.refused(me.clone(), at(1, 3));
    assert!(matches!(&late, Rejected::Conflict { reason } if reason.contains("at version 2")), "{late:?}");
    assert_eq!(page(&w, &id), now);
    assert!(w.ok(me.clone(), at(2, 2)).events.is_empty());

    // A new title alone is no new version.
    let renamed = w.ok(me.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { title: Some("Releases".into()), bundle_sha256: String::new(), ..publish(Some(&launch), "release-board", 2) }));
    assert_eq!(page_of(&renamed).1, 2);
    assert_eq!(page(&w, &id).title, "Releases");

    // A new page needs its bundle and its title; bytes never reach the record.
    let bare = w.refused(me.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { bundle_sha256: String::new(), ..publish(Some(&launch), "other", 0) }));
    assert!(matches!(&bare, Rejected::Invalid { reason } if reason.contains("needs its `html`")), "{bare:?}");
    let bytes = w.refused(me.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { html: Some("<main></main>".into()), ..publish(Some(&launch), "other", 3) }));
    assert!(matches!(&bytes, Rejected::Invalid { reason } if reason.contains("kept by the hub")), "{bytes:?}");
    // Nor a file's path or the hash it must have: the hub reads and checks
    // them and takes them off first; never kept in the log or ignored.
    for unread in [
        SidebarPageUpsert { path: Some("dist/index.html".into()), ..publish(Some(&launch), "other", 3) },
        SidebarPageUpsert { expected_sha256: Some(format!("sha256:{:064x}", 3)), ..publish(Some(&launch), "other", 3) },
    ] {
        let why = w.refused(me.clone(), Command::SidebarPageUpsert(unread));
        assert!(matches!(&why, Rejected::Invalid { reason } if reason.contains("read and checked by the hub")), "{why:?}");
    }
    // An icon off the list, an emoji title, a bad slug.
    for bad in [
        SidebarPageUpsert { icon: Some("\u{1F680}".into()), ..publish(Some(&launch), "other", 3) },
        SidebarPageUpsert { title: Some("Ships \u{1F680}".into()), ..publish(Some(&launch), "other", 3) },
        SidebarPageUpsert { slug: Some("Other Page".into()), ..publish(Some(&launch), "other", 3) },
        SidebarPageUpsert { status: Some(SidebarPageStatus::Archived), ..publish(Some(&launch), "other", 3) },
    ] {
        assert!(matches!(w.refused(me.clone(), Command::SidebarPageUpsert(bad.clone())), Rejected::Invalid { .. }), "{bad:?}");
    }
}

/// A View is stamped with the kit it needs, never the newest: each version
/// keeps its own, and a revert takes the version's back.
#[test]
fn a_sidebar_page_version_keeps_the_kit_it_needs_and_a_revert_takes_its_own() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds the board");
    let me = World::agent(&worker);
    let up = |bundle: u64, kit: Option<u32>| Command::SidebarPageUpsert(SidebarPageUpsert { kit, ..publish(Some(&launch), "board", bundle) });
    let id = page_of(&w.ok(me.clone(), up(1, None))).0;
    let kits = |w: &World| {
        let now = page(w, &id);
        (now.kit_version, now.versions.iter().map(|v| v.kit_version).collect::<Vec<_>>())
    };
    assert_eq!(kits(&w), (2, vec![Some(2)]), "nobody said: the least");
    w.ok(me.clone(), up(2, Some(3)));
    assert_eq!(kits(&w), (3, vec![Some(2), Some(3)]));
    w.ok(me.clone(), up(3, Some(2)));
    assert_eq!(kits(&w), (2, vec![Some(2), Some(3), Some(2)]));
    // Back to each: its own kit, whatever the live one's.
    let back = |version: u32| Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: Some(version) });
    w.ok(me.clone(), back(2));
    assert_eq!(kits(&w), (3, vec![Some(2), Some(3), Some(2), Some(3)]));
    w.ok(me.clone(), back(1));
    assert_eq!(kits(&w), (2, vec![Some(2), Some(3), Some(2), Some(3), Some(2)]));
    // The bundle it has, with other slots: a kit read before the live
    // version was published never lowers the live one's.
    w.ok(me.clone(), back(2));
    let slot = ViewContractSlot { slot: "rows".into(), contract: "finance.transactions@1".into(), mode: Default::default(), optional: false, fallback: None };
    w.ok(me.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { kit: Some(2), bundle_sha256: String::new(), contracts: Some(vec![slot]), ..publish(Some(&launch), "board", 2) }));
    let now = page(&w, &id);
    assert_eq!((now.version, now.bundle_sha256.clone(), now.kit_version), (7, blob(2), 3));
    // Told again under its id, with the kit the hub reads by then: the first
    // answer, and nothing written.
    let told = |kit| Envelope::new("told-again", me.clone(), up(8, kit));
    let first = w.store.apply(&told(None), w.now).unwrap();
    let again = w.store.apply(&told(Some(3)), w.now).unwrap();
    assert_eq!((again.replayed, page_of(&again)), (true, page_of(&first)));
    let now = page(&w, &id);
    assert_eq!((now.version, now.kit_version), (8, 2));
    // A kit this build does not know is no kit.
    for bad in [0, 1, 4] {
        let why = w.refused(me.clone(), up(9, Some(bad)));
        assert!(matches!(&why, Rejected::Invalid { reason } if reason.contains("`kit` is 2 to 3")), "{why:?}");
    }
    assert_eq!(page(&w, &id), now);
}

/// A version kept before versions said their kit reads as it was, and
/// brought back is kit 2's.
#[test]
fn a_sidebar_page_version_from_before_kits_were_kept_is_brought_back_at_the_least() {
    let (mut w, path) = on_disk("page-kits");
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds the board");
    let me = World::agent(&worker);
    let id = page_of(&w.ok(me.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "board", 1)))).0;
    w.ok(me.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { kit: Some(3), ..publish(Some(&launch), "board", 2) }));
    // The row as a build from before wrote it: kit 1, its versions saying none.
    let mut row = serde_json::to_value(page(&w, &id)).unwrap();
    row["kit_version"] = json!(1);
    for version in row["versions"].as_array_mut().unwrap() {
        version.as_object_mut().unwrap().remove("kit_version");
    }
    let before: SidebarPage = serde_json::from_value(row.clone()).unwrap();
    assert_eq!((before.kit_version, before.versions.iter().map(|v| v.kit_version).collect::<Vec<_>>()), (1, vec![None, None]));
    assert_eq!(serde_json::to_value(&before).unwrap(), row, "written again as it was");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("UPDATE r_sidebar_page SET body = ?1 WHERE id = ?2", rusqlite::params![row.to_string(), id.as_str()]).unwrap();
    drop(conn);
    assert_eq!(page(&w, &id), before);

    w.ok(me.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: Some(1) }));
    let now = page(&w, &id);
    assert_eq!((now.kit_version, now.versions.iter().map(|v| v.kit_version).collect::<Vec<_>>()), (2, vec![None, None, Some(2)]));
}

/// `expected_version` is compared with the View `page` names, or the publish
/// is refused: never passed over on a new View, one found by its slug, or a
/// pin.
/// Who publishes a page, and since which version: the same thread goes on, any
/// other caller starts a run of its own, and a version brought back from
/// before the run starts one too, whoever brings it back. What changes no
/// version changes no author.
#[test]
fn a_sidebar_page_keeps_who_has_published_it_without_a_break() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let (one, two) = (w.thread(Some(&launch), "Builds the board"), w.thread(Some(&launch), "Helps"));
    let (one, two, me) = (World::agent(&one), World::agent(&two), w.member());
    let mut bundle = 0;
    let mut put = |w: &mut World, by: &Actor| {
        bundle += 1;
        page_of(&w.ok(by.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "board", bundle)))).0
    };
    let back = |w: &mut World, by: &Actor, page: &SidebarPageId, version: u32| {
        w.ok(by.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: page.clone(), version: Some(version) }));
    };
    let author = |w: &World, id: &SidebarPageId| page(w, id).author.map(|a| (a.by, a.since));

    let id = put(&mut w, &one);
    assert_eq!(author(&w, &id), Some((one.clone(), 1)));
    put(&mut w, &one);
    assert_eq!(author(&w, &id), Some((one.clone(), 1)), "v2, by the same thread");
    // Its name alone, by another: no version, so the author stands.
    w.ok(two.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { title: Some("Board".into()), ..meta(&id) }));
    assert_eq!((page(&w, &id).version, author(&w, &id)), (2, Some((one.clone(), 1))));
    put(&mut w, &two);
    assert_eq!(author(&w, &id), Some((two.clone(), 3)), "v3, by another thread");
    // The first one again is not who it was: what was allowed then is gone.
    put(&mut w, &one);
    assert_eq!(author(&w, &id), Some((one.clone(), 4)));
    put(&mut w, &one);
    back(&mut w, &one, &id, 4);
    assert_eq!((page(&w, &id).version, author(&w, &id)), (6, Some((one.clone(), 4))), "its own version, from within the run");
    back(&mut w, &one, &id, 3);
    assert_eq!(author(&w, &id), Some((one.clone(), 7)), "the other thread's version, brought back");
    // The member brings a version back, then another's: each a run of its own.
    back(&mut w, &me, &id, 6);
    assert_eq!(author(&w, &id), Some((me.clone(), 8)));
    back(&mut w, &me, &id, 3);
    assert_eq!(author(&w, &id), Some((me, 9)));

    // One last published before this was kept names nobody, until it is again.
    let row = |w: &World| serde_json::to_value(page(w, &id)).unwrap();
    let mut old = row(&w);
    old.as_object_mut().unwrap().remove("author");
    assert_eq!(serde_json::from_value::<SidebarPage>(old).unwrap().author, None);
}

#[test]
fn an_expected_version_with_no_view_to_compare_is_refused() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let (id, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "release-board", 1))));
    let doc = wiki_doc(&mut w, &launch, "plan", "Plan");
    let pin = wiki_pin(&doc);
    let (pinned, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin.clone())));
    let (view, pin_row) = (page(&w, &id), page(&w, &pinned));

    for (what, up) in [
        ("a new View", publish(Some(&launch), "other", 2)),
        ("a View found by its slug", publish(Some(&launch), "release-board", 2)),
        ("a pin made or found", pin.clone()),
        ("a pin by its target", SidebarPageUpsert { page: Some(pinned.clone()), ..pin }),
        ("a pin by its `page`", SidebarPageUpsert { page: Some(pinned.clone()), title: Some("Our plan".into()), ..Default::default() }),
    ] {
        let refused = w.refused(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { expected_version: Some(1), ..up }));
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("`expected_version`")), "{what}: {refused:?}");
    }
    assert_eq!((page(&w, &id), page(&w, &pinned)), (view, pin_row), "nothing written");
    assert_eq!(listed(&w, &member, SidebarPageListArgs { project: Some(launch), ..Default::default() }).len(), 2, "and nothing made");
}

#[test]
fn a_new_pages_id_is_a_members_alone_to_choose() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds the board");
    let chosen: SidebarPageId = "spg_01M9A5T4XQ0S44Q5BAK8ENDVZC".parse().unwrap();
    let refused = w.refused(World::agent(&worker), Command::SidebarPageUpsert(SidebarPageUpsert { id: Some(chosen.clone()), ..publish(Some(&launch), "release-board", 1) }));
    assert_eq!(refused, Rejected::invalid(CHOSEN_ID_REFUSED));
    assert!(w.store.find::<SidebarPage>(chosen.as_str()).unwrap().is_none());
    let member = w.member();
    let made = w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { id: Some(chosen.clone()), ..publish(Some(&launch), "release-board", 1) }));
    assert_eq!(page_of(&made).0, chosen);
    // Taken: told so.
    let other = w.refused(member, Command::SidebarPageUpsert(SidebarPageUpsert { id: Some(chosen), ..publish(Some(&launch), "release-board-2", 1) }));
    assert!(matches!(other, Rejected::Exists { .. }), "{other:?}");
}

/// Where a publish lands, as the hub reads it before preflighting its
/// actions: nothing for a publish the record refuses, so no node is asked
/// ahead of a refusal. A chosen `id` is refused to every caller but a
/// member or the hub, a new slug as much as one there already.
#[test]
fn a_publish_with_an_id_only_a_member_chooses_lands_nowhere_ahead() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds the board");
    let outside = w.thread(None, "Plans the week");
    let me = World::agent(&worker);
    let away = World::agent(&outside);
    let member = w.member();
    let chosen: SidebarPageId = "spg_01M9A5T4XQ0S44Q5BAK8ENDVZC".parse().unwrap();
    let target = |w: &World, actor: &Actor, up: &SidebarPageUpsert| w.store.sidebar_page_publish_target(actor, up).unwrap();
    let with_id = |up: SidebarPageUpsert| SidebarPageUpsert { id: Some(chosen.clone()), ..up };

    // A new slug, a thread's chosen id: nowhere, as the record refuses it.
    let fresh = with_id(publish(Some(&launch), "release-board", 1));
    assert_eq!(target(&w, &me, &fresh), None);
    assert_eq!(w.refused(me.clone(), Command::SidebarPageUpsert(fresh.clone())), Rejected::invalid(CHOSEN_ID_REFUSED));
    // The project left out (its own), or Home's from outside projects: alike.
    assert_eq!(target(&w, &me, &SidebarPageUpsert { project: None, home: false, ..fresh.clone() }), None);
    let home = with_id(publish(None, "week", 1));
    assert_eq!(target(&w, &away, &home), None);
    assert_eq!(w.refused(away.clone(), Command::SidebarPageUpsert(home.clone())), Rejected::invalid(CHOSEN_ID_REFUSED));

    // Without an id, the same publish lands on its project, with no actions yet.
    let plain = publish(Some(&launch), "release-board", 1);
    assert_eq!(target(&w, &me, &plain), Some((Some(launch.clone()), Vec::new())));
    assert_eq!(target(&w, &away, &publish(None, "week", 1)), Some((None, Vec::new())));

    // The member's and the hub's chosen id: where the new page goes.
    assert_eq!(target(&w, &member, &fresh), Some((Some(launch.clone()), Vec::new())));
    assert_eq!(target(&w, &Actor::Hub, &fresh), Some((Some(launch.clone()), Vec::new())));
    let made = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(fresh.clone()))).0;
    assert_eq!(made, chosen);

    // The page there now: a thread's chosen id is refused by slug or by
    // `page` alike; without one, it lands on the page's project.
    assert_eq!(target(&w, &me, &fresh), None);
    assert!(w.store.sidebar_page_publish_target(&me, &SidebarPageUpsert { id: Some(chosen.clone()), page: Some(made.clone()), ..publish(Some(&launch), "release-board", 2) }).unwrap().is_none());
    assert_eq!(w.refused(me.clone(), Command::SidebarPageUpsert(with_id(publish(Some(&launch), "release-board", 2)))), Rejected::invalid(CHOSEN_ID_REFUSED));
    assert_eq!(target(&w, &me, &publish(Some(&launch), "release-board", 2)), Some((Some(launch.clone()), Vec::new())));
    // A member's id on a slug taken is refused as taken: nowhere either.
    assert_eq!(target(&w, &member, &fresh), None);
    assert!(matches!(w.refused(member.clone(), Command::SidebarPageUpsert(fresh.clone())), Rejected::Exists { .. }));

    // A publish never renames a page: a slug not its own is nowhere.
    let by_page = SidebarPageUpsert { page: Some(made.clone()), project: None, home: false, ..publish(None, "release-board", 2) };
    assert_eq!(target(&w, &me, &by_page), Some((Some(launch.clone()), Vec::new())));
    for slug in ["other-board", "Not A Slug"] {
        let renamed = SidebarPageUpsert { slug: Some(slug.into()), ..by_page.clone() };
        assert_eq!(target(&w, &me, &renamed), None, "{slug}");
        assert_eq!(target(&w, &member, &renamed), None, "{slug}");
        assert!(matches!(w.refused(me.clone(), Command::SidebarPageUpsert(renamed)), Rejected::Invalid { .. }), "{slug}");
    }
    assert_eq!(target(&w, &me, &SidebarPageUpsert { slug: None, ..by_page.clone() }), Some((Some(launch.clone()), Vec::new())));
    w.ok(me, Command::SidebarPageUpsert(by_page));

    // A page named and an id chosen, by the member or the hub: refused as
    // naming both, so nowhere ahead either.
    let both = SidebarPageUpsert { id: Some(chosen.clone()), page: Some(made.clone()), ..publish(Some(&launch), "release-board", 3) };
    for actor in [member.clone(), Actor::Hub] {
        assert_eq!(target(&w, &actor, &both), None, "{actor:?}");
        assert!(matches!(w.refused(actor.clone(), Command::SidebarPageUpsert(both.clone())), Rejected::Invalid { .. }), "{actor:?}");
    }

    // A chosen id already taken, on a new slug: nowhere ahead, as the record
    // refuses it as taken. Taken by a page on the same sidebar, by one on
    // another sidebar, or by a removed page's marker alike.
    let gone: SidebarPageId = "spg_01M9A5T4XQ0S44Q5BAK8ENDVZD".parse().unwrap();
    let removed = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { id: Some(gone.clone()), ..publish(Some(&launch), "old-board", 4) }))).0;
    assert_eq!(removed, gone);
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: removed }));
    assert!(w.store.find::<SidebarPage>(gone.as_str()).unwrap().is_none());
    let taken = |id: &SidebarPageId, project: Option<&ProjectId>, slug: &str| SidebarPageUpsert { id: Some(id.clone()), ..publish(project, slug, 5) };
    for (case, up) in [
        ("same sidebar", taken(&chosen, Some(&launch), "new-board")),
        ("another sidebar", taken(&chosen, None, "new-board")),
        ("a removed page's marker", taken(&gone, Some(&launch), "new-board")),
        ("a removed page's marker, on another sidebar", taken(&gone, None, "new-board")),
    ] {
        for actor in [member.clone(), Actor::Hub] {
            assert_eq!(target(&w, &actor, &up), None, "{case}: {actor:?}");
            let refused = w.refused(actor.clone(), Command::SidebarPageUpsert(up.clone()));
            assert!(matches!(refused, Rejected::Exists { .. }), "{case}: {actor:?}: {refused:?}");
        }
        // Without the id, the same publish lands as a new page there.
        let plain = SidebarPageUpsert { id: None, ..up.clone() };
        assert_eq!(target(&w, &member, &plain), Some((up.project.clone(), Vec::new())), "{case}");
    }
    // An id nobody has used, on the same new slug: where the new page goes.
    let unused: SidebarPageId = "spg_01M9A5T4XQ0S44Q5BAK8ENDVZE".parse().unwrap();
    for actor in [member.clone(), Actor::Hub] {
        assert_eq!(target(&w, &actor, &taken(&unused, None, "new-board")), Some((None, Vec::new())), "{actor:?}");
    }
}

#[test]
fn pages_are_fenced_as_their_sidebars_are() {
    let mut w = World::new();
    let open = w.project("Spring launch");
    let other = w.project("Autumn launch");
    let vaulted = w.project("Client A");
    let member = w.member();
    let vault: CompartmentId = made(&w.ok(member.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: false })));
    w.ok(member.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vaulted.clone(), compartment: Some(vault.clone()) }));
    w.ok(member.clone(), Command::CompartmentUpdate(CompartmentUpdate { compartment: vault, name: None, sealed: Some(true) }));

    let open_page = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&open), "release-board", 1)))).0;
    let other_page = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&other), "release-board", 2)))).0;
    let sealed_page = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&vaulted), "client-board", 3)))).0;
    let home_page = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(None, "portfolio", 4)))).0;

    let here = World::agent(&w.thread(Some(&open), "Spring work"));
    let inside = World::agent(&w.thread(Some(&vaulted), "Client work"));
    let home = World::agent(&w.thread(None, "Home work"));

    // A project's thread: its own project's pages and Home's, never another's.
    assert_eq!(listed(&w, &here, SidebarPageListArgs::default()), vec!["release-board"]);
    // Every sidebar it sees: Home's (`home` sorts first), then its own.
    assert_eq!(listed(&w, &here, SidebarPageListArgs { all: true, ..Default::default() }), vec!["portfolio", "release-board"]);
    // Another project named, open, sealed or missing: the same words for
    // each, which say what the thread reaches and never that an open project
    // "does not exist".
    let elsewhere = [other.clone(), vaulted.clone(), "prj_01M9A5T4XQ0S44Q5BAK8ENDVZC".parse().unwrap()];
    for project in &elsewhere {
        let list = w.store.sidebar_page_list(&here, &SidebarPageListArgs { project: Some(project.clone()), ..Default::default() }).map(|_| ());
        let read = w.store.sidebar_page_read(&here, &SidebarPageReadArgs { slug: Some("release-board".into()), project: Some(project.clone()), ..Default::default() }, 0).map(|_| ());
        for refused in [list, read] {
            assert!(matches!(refused, Err(pill_record::StoreError::Refused(ref r)) if other_project(r)), "{project}: {refused:?}");
        }
    }
    for page in [&other_page, &sealed_page] {
        let read = w.store.sidebar_page_read(&here, &SidebarPageReadArgs { page: Some(page.clone()), ..Default::default() }, 0);
        assert!(matches!(read, Err(pill_record::StoreError::Refused(ref r)) if not_found(r, RowKind::SidebarPage)), "{page}: {read:?}");
        let set = w.refused(here.clone(), Command::SidebarPageStoreSet(SidebarPageStoreSet { page: page.clone(), key: "k".into(), value: json!(1), expected_rev: None, scope: SidebarPageStoreScope::Page }));
        assert!(not_found(&set, RowKind::SidebarPage), "{set:?}");
        let gone = w.refused(here.clone(), Command::SidebarPageArchive(SidebarPageOn { page: page.clone() }));
        assert!(not_found(&gone, RowKind::SidebarPage), "{gone:?}");
    }
    // Publishing or moving a page to another project: the same words again.
    for project in &elsewhere {
        let publishing = w.refused(here.clone(), Command::SidebarPageUpsert(publish(Some(project), "x", 9)));
        let moving = w.refused(here.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { project: Some(project.clone()), ..meta(&open_page) }));
        assert!(other_project(&publishing) && other_project(&moving), "{project}: {publishing:?} {moving:?}");
    }
    // A thread outside projects may name any project it sees: a sealed one
    // still reads as one not there, exactly as a missing one does.
    assert_eq!(listed(&w, &home, SidebarPageListArgs { project: Some(other.clone()), ..Default::default() }), vec!["release-board"]);
    for project in &elsewhere[1..] {
        let refused = w.store.sidebar_page_list(&home, &SidebarPageListArgs { project: Some(project.clone()), ..Default::default() });
        assert!(matches!(refused, Err(pill_record::StoreError::Refused(ref r)) if not_found(r, RowKind::Project)), "{project}: {refused:?}");
    }
    // Home's page: seen and written from an open project, never from a sealed one.
    assert!(w.store.sidebar_page_read(&here, &SidebarPageReadArgs { page: Some(home_page.clone()), ..Default::default() }, 0).is_ok());
    let sealed_home = w.store.sidebar_page_read(&inside, &SidebarPageReadArgs { page: Some(home_page.clone()), ..Default::default() }, 0);
    assert!(matches!(sealed_home, Err(pill_record::StoreError::Refused(ref r)) if not_found(r, RowKind::SidebarPage)), "{sealed_home:?}");
    assert!(w.send(inside.clone(), Command::SidebarPageUpsert(publish(None, "sealed-home", 5))).is_err());
    // A sealed project's own thread sees its own page alone.
    assert_eq!(listed(&w, &inside, SidebarPageListArgs::default()), vec!["client-board"]);
    assert_eq!(listed(&w, &inside, SidebarPageListArgs { all: true, ..Default::default() }), vec!["client-board"]);
    // A thread outside projects: every open project's and Home's, never the sealed one.
    let mut seen = listed(&w, &home, SidebarPageListArgs::default());
    seen.sort();
    assert_eq!(seen, vec!["portfolio", "release-board", "release-board"]);
    let sealed_read = w.store.sidebar_page_read(&home, &SidebarPageReadArgs { page: Some(sealed_page.clone()), ..Default::default() }, 0);
    assert!(sealed_read.is_err(), "{sealed_read:?}");
    // The member sees every page.
    assert_eq!(listed(&w, &member, SidebarPageListArgs::default()).len(), 4);
}

#[test]
fn a_pages_slug_is_unique_on_its_sidebar_and_it_moves_and_reorders() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let a = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "alpha", 1)))).0;
    let b = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "beta", 2)))).0;
    let c = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "gamma", 3)))).0;
    // The same slug on Home's sidebar is another page.
    let home_alpha = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(None, "alpha", 4))));
    assert!(home_alpha.2 && home_alpha.0 != a);
    let order = |w: &World| listed(w, &member, SidebarPageListArgs { project: Some(launch.clone()), ..Default::default() });
    assert_eq!(order(&w), vec!["alpha", "beta", "gamma"]);

    // Reordered: gamma before alpha, then alpha after beta.
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { before: Some(a.clone()), ..meta(&c) }));
    assert_eq!(order(&w), vec!["gamma", "alpha", "beta"]);
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { after: Some(b.clone()), ..meta(&a) }));
    assert_eq!(order(&w), vec!["gamma", "beta", "alpha"]);

    // A slug another page has is refused; a free one is taken.
    let taken = w.refused(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { slug: Some("gamma".into()), ..meta(&b) }));
    assert!(matches!(&taken, Rejected::Invalid { reason } if reason.contains("another page there has the slug")), "{taken:?}");
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { slug: Some("delta".into()), title: Some("Deltas".into()), icon: Some("table".into()), ..meta(&b) }));
    assert_eq!((page(&w, &b).slug.as_str(), page(&w, &b).icon.as_str()), ("delta", "table"));

    // Moved to Home, with its store: its slug must be free there.
    w.ok(member.clone(), Command::SidebarPageStoreSet(SidebarPageStoreSet { page: a.clone(), key: "k".into(), value: json!(1), expected_rev: None, scope: SidebarPageStoreScope::Page }));
    let clash = w.refused(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { home: true, ..meta(&a) }));
    assert!(matches!(clash, Rejected::Invalid { .. }), "{clash:?}");
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { home: true, slug: Some("alpha-launch".into()), ..meta(&a) }));
    assert_eq!(page(&w, &a).project, None);
    assert_eq!(order(&w), vec!["gamma", "delta"]);
    let moved = w.store.all::<SidebarPageEntry>().unwrap();
    assert!(moved.iter().all(|e| e.page != a || e.project.is_none()), "its entries go with it");
}

#[test]
fn a_page_is_hidden_reverted_said_ready_and_its_errors_kept() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = World::agent(&w.thread(Some(&launch), "Builds the board"));
    let member = w.member();
    let id = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(publish(None, "release-board", 1).with_project(&launch)))).0;
    for n in 2..=3 {
        w.ok(worker.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "release-board", n)));
    }
    // No last good version yet: a revert names one.
    let none = w.refused(worker.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: None }));
    assert!(matches!(none, Rejected::Invalid { .. }), "{none:?}");
    // Ready is the member's client's to say, and only ever moves forward.
    let not_theirs = w.refused(worker.clone(), Command::SidebarPageReadyAck(SidebarPageReadyAck { page: id.clone(), version: 2 }));
    assert!(matches!(not_theirs, Rejected::MembersOnly { .. }), "{not_theirs:?}");
    w.ok(member.clone(), Command::SidebarPageReadyAck(SidebarPageReadyAck { page: id.clone(), version: 2 }));
    w.ok(member.clone(), Command::SidebarPageReadyAck(SidebarPageReadyAck { page: id.clone(), version: 1 }));
    assert_eq!(page(&w, &id).last_good_version, Some(2));
    assert!(matches!(w.refused(member.clone(), Command::SidebarPageReadyAck(SidebarPageReadyAck { page: id.clone(), version: 9 })), Rejected::Invalid { .. }));

    // Version 3 fails as it runs: the same error twice is counted once.
    for _ in 0..2 {
        w.ok(
            member.clone(),
            Command::SidebarPageReportError(SidebarPageReportError {
                page: id.clone(),
                version: 3,
                source: SidebarPageErrorSource::Runtime,
                message: "TypeError: rows is undefined".into(),
                stack: Some("at draw (index.html:40)".into()),
                console: (0..80).map(|n| format!("line {n}")).collect(),
                action: None,
            }),
        );
    }
    let diagnostics = w.store.sidebar_page_diagnostics(&worker, &id, 0).unwrap();
    let errors = diagnostics["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["count"], 2);
    assert_eq!(errors[0]["console"].as_array().unwrap().len(), SIDEBAR_PAGE_CONSOLE_MOST, "the console's tail");
    assert_eq!(errors[0]["console"][SIDEBAR_PAGE_CONSOLE_MOST - 1], "line 79");
    assert_eq!(diagnostics["last_good_version"], 2);
    assert_eq!(diagnostics["untrusted"], true, "what a page wrote is told as untrusted");
    // Held by bytes, not characters, and the whole row held small.
    for n in 0..30 {
        w.ok(
            member.clone(),
            Command::SidebarPageReportError(SidebarPageReportError {
                page: id.clone(),
                version: 3,
                source: SidebarPageErrorSource::Runtime,
                message: format!("{n} {}", "\u{1F600}".repeat(5_000)),
                stack: Some("\u{00e9}".repeat(10_000)),
                console: (0..80).map(|_| "\u{00e9}".repeat(1_000)).collect(),
                action: None,
            }),
        );
    }
    let entry = w.store.all::<SidebarPageEntry>().unwrap().into_iter().find(|e| e.page == id && e.kind == SidebarPageEntryKind::Diagnostics).unwrap();
    assert!(entry.errors.iter().all(|e| e.message.len() <= SIDEBAR_PAGE_ERROR_MOST && e.stack.as_ref().is_some_and(|s| s.len() <= SIDEBAR_PAGE_ERROR_MOST)));
    assert!(entry.errors.iter().all(|e| e.console.iter().all(|line| line.len() <= SIDEBAR_PAGE_CONSOLE_LINE_MOST)));
    assert!(serde_json::to_string(&entry.errors).unwrap().len() <= SIDEBAR_PAGE_DIAGNOSTICS_BYTES_MOST);

    // Brought back: version 2's bundle, as version 4; history kept.
    let back = w.ok(worker.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: None }));
    assert_eq!(page_of(&back).1, 4);
    let now = page(&w, &id);
    assert_eq!(now.bundle_sha256, blob(2));
    assert_eq!(now.versions.last().unwrap().reverted_from, Some(2));
    assert_eq!(now.versions.len(), 4);
    assert!(matches!(w.refused(worker.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: Some(4) })), Rejected::Invalid { .. }), "live already");

    // History keeps the newest twenty.
    for n in 10..40 {
        w.ok(worker.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "release-board", n)));
    }
    let long = page(&w, &id);
    assert_eq!(long.versions.len(), SIDEBAR_PAGE_VERSIONS_KEPT);
    assert_eq!(long.versions.last().unwrap().version, long.version);
    // The last good version stays in the history it falls back to, and so
    // does where its one thread's run of them began: what is between goes.
    assert!(long.kept(1).is_some());
    assert!(long.kept(2).is_some(), "{:?}", long.versions.iter().map(|v| v.version).collect::<Vec<_>>());
    // Ready names a version the page still keeps.
    assert!(matches!(w.refused(member.clone(), Command::SidebarPageReadyAck(SidebarPageReadyAck { page: id.clone(), version: 5 })), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(worker.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: Some(3) })), Rejected::Invalid { .. }));

    // A page an agent suggests stays a draft until the member pins it.
    let idea = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { status: Some(SidebarPageStatus::Draft), ..publish(Some(&launch), "idea", 70) }))).0;
    assert_eq!(page(&w, &idea).status, SidebarPageStatus::Draft);
    for pin in [
        Command::SidebarPageUnarchive(SidebarPageOn { page: idea.clone() }),
        Command::SidebarPageUpsert(SidebarPageUpsert { status: Some(SidebarPageStatus::Pinned), ..publish(Some(&launch), "idea", 71) }),
    ] {
        let why = w.refused(worker.clone(), pin);
        assert!(matches!(&why, Rejected::Invalid { reason } if reason.contains("when the member pins it")), "{why:?}");
    }
    assert_eq!(page(&w, &idea).status, SidebarPageStatus::Draft);
    assert!(!page(&w, &idea).ever_pinned);
    // Nor by hiding it first and bringing it back: it was never pinned.
    w.ok(worker.clone(), Command::SidebarPageArchive(SidebarPageOn { page: idea.clone() }));
    assert_eq!(page(&w, &idea).status, SidebarPageStatus::Archived);
    for pin in [
        Command::SidebarPageUnarchive(SidebarPageOn { page: idea.clone() }),
        Command::SidebarPageUpsert(SidebarPageUpsert { status: Some(SidebarPageStatus::Pinned), ..publish(Some(&launch), "idea", 72) }),
    ] {
        let why = w.refused(worker.clone(), pin);
        assert!(matches!(&why, Rejected::Invalid { reason } if reason.contains("when the member pins it")), "{why:?}");
    }
    assert_eq!(page(&w, &idea).status, SidebarPageStatus::Archived);
    w.ok(member.clone(), Command::SidebarPageUnarchive(SidebarPageOn { page: idea.clone() }));
    assert_eq!(page(&w, &idea).status, SidebarPageStatus::Pinned);
    assert!(page(&w, &idea).ever_pinned, "pinned by the member");
    // Once the member pinned it, its agent hides and brings it back as any page.
    w.ok(worker.clone(), Command::SidebarPageArchive(SidebarPageOn { page: idea.clone() }));
    w.ok(worker.clone(), Command::SidebarPageUnarchive(SidebarPageOn { page: idea.clone() }));
    assert_eq!(page(&w, &idea).status, SidebarPageStatus::Pinned);

    // Hidden and brought back.
    w.ok(worker.clone(), Command::SidebarPageArchive(SidebarPageOn { page: id.clone() }));
    assert_eq!(page(&w, &id).status, SidebarPageStatus::Archived);
    w.ok(worker.clone(), Command::SidebarPageUnarchive(SidebarPageOn { page: id.clone() }));
    assert_eq!(page(&w, &id).status, SidebarPageStatus::Pinned);

    // Deleted by the member alone, with its entries.
    w.ok(worker.clone(), Command::SidebarPageStoreSet(SidebarPageStoreSet { page: id.clone(), key: "k".into(), value: json!(1), expected_rev: None, scope: SidebarPageStoreScope::Page }));
    // A thread's call is asked of the member, his alone to answer (TP-3).
    let asked = w.ok(worker.clone(), Command::SidebarPageDelete(SidebarPageOn { page: id.clone() }));
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    assert!(w.store.find::<SidebarPage>(id.as_str()).unwrap().is_some(), "deleted on a thread's call alone");
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: id.clone() }));
    assert!(w.store.find::<SidebarPage>(id.as_str()).unwrap().is_none());
    assert!(w.store.all::<SidebarPageEntry>().unwrap().iter().all(|e| e.page != id));
    // Its slug is free again.
    w.ok(worker, Command::SidebarPageUpsert(publish(Some(&launch), "release-board", 99)));
}

#[test]
fn a_pages_store_is_compare_and_set_and_its_datasets_keep_their_last_good() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = World::agent(&w.thread(Some(&launch), "Builds the board"));
    let id = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "release-board", 1)))).0;
    let set = |value: serde_json::Value, expected_rev: Option<u64>| Command::SidebarPageStoreSet(SidebarPageStoreSet { page: id.clone(), key: "columns".into(), value, expected_rev, scope: SidebarPageStoreScope::Page });
    let rev_of = |applied: &Applied| match &applied.output {
        Output::SidebarPageStore { entry_rev, .. } => *entry_rev,
        other => panic!("{other:?}"),
    };
    // `0`: only while the key is not there.
    assert_eq!(rev_of(&w.ok(worker.clone(), set(json!(["Ready"]), Some(0)))), 1);
    let stale = w.refused(worker.clone(), set(json!(["Doing"]), Some(0)));
    assert!(matches!(&stale, Rejected::Conflict { reason } if reason.contains("revision 1, not 0")), "{stale:?}");
    assert_eq!(rev_of(&w.ok(worker.clone(), set(json!(["Ready", "Doing"]), Some(1)))), 2);
    // Last write wins without one; the same value writes nothing.
    assert_eq!(rev_of(&w.ok(worker.clone(), set(json!(["Done"]), None))), 3);
    assert!(w.ok(worker.clone(), set(json!(["Done"]), None)).events.is_empty());
    let read = w.store.sidebar_page_store_get(&worker, &SidebarPageStoreGetArgs { page: id.clone(), key: Some("columns".into()), scope: SidebarPageStoreScope::Page, prefix: None, max_bytes: None }).unwrap();
    assert_eq!((read["value"].clone(), read["entry_rev"].clone()), (json!(["Done"]), json!(3)));
    // Too large, and removed.
    let big = w.refused(worker.clone(), set(json!("x".repeat(SIDEBAR_PAGE_VALUE_MOST + 1)), None));
    assert!(matches!(big, Rejected::Invalid { .. }));
    assert_eq!(rev_of(&w.ok(worker.clone(), set(serde_json::Value::Null, Some(3)))), 0);
    let gone = w.store.sidebar_page_store_get(&worker, &SidebarPageStoreGetArgs { page: id.clone(), key: Some("columns".into()), scope: SidebarPageStoreScope::Page, prefix: None, max_bytes: None }).unwrap();
    assert_eq!(gone["entry_rev"], 0);

    // A dataset filled, then an attempt that failed: its last good stays.
    let put = |sha: Option<u64>, error: Option<&str>| {
        Command::SidebarPageDatasetPut(SidebarPageDatasetPut {
            page: id.clone(),
            name: "prs".into(),
            data: None,
            path: None,
            attachment: None,
            data_sha256: sha.map(blob).unwrap_or_default(),
            data_bytes: if sha.is_some() { 120 } else { 0 },
            error: error.map(String::from),
            stale_after_ms: Some(60_000),
        })
    };
    let filled = w.ok(worker.clone(), put(Some(7), None));
    assert!(matches!(filled.output, Output::SidebarPageDataset { state: SidebarPageDatasetState::Fresh, .. }), "{:?}", filled.output);
    w.ok(worker.clone(), put(None, Some("gh: not signed in")));
    let view = w.store.sidebar_page_read(&worker, &SidebarPageReadArgs { page: Some(id.clone()), ..Default::default() }, 0).unwrap().0;
    let dataset = &view["datasets"][0];
    assert_eq!(dataset["state"], "failed");
    assert_eq!(dataset["last_good"]["sha256"], blob(7));
    assert_eq!(dataset["last_attempt"]["error"], "gh: not signed in");
    // Neither data nor an error, or both: refused; and the bytes are the hub's.
    assert!(matches!(w.refused(worker.clone(), put(None, None)), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(worker.clone(), put(Some(8), Some("x"))), Rejected::Invalid { .. }));
    let with_bytes = Command::SidebarPageDatasetPut(SidebarPageDatasetPut { page: id.clone(), name: "prs".into(), data: Some(json!([1])), path: None, attachment: None, data_sha256: String::new(), data_bytes: 0, error: None, stale_after_ms: None });
    assert!(matches!(w.refused(worker.clone(), with_bytes), Rejected::Invalid { .. }));
    // A file or a kept one to read it from is the hub's to read, never the
    // record's to keep, whatever else is said beside it.
    for (path, attachment) in [(Some("out/prs.json"), None), (None, Some("att_01JD0000000000000000000001"))] {
        for (data_sha256, error) in [(blob(8), None), (String::new(), Some("x".to_owned()))] {
            let named = SidebarPageDatasetPut { page: id.clone(), name: "prs".into(), data: None, path: path.map(String::from), attachment: attachment.map(|id| id.parse().unwrap()), data_sha256, data_bytes: 0, error, stale_after_ms: None };
            let why = w.refused(worker.clone(), Command::SidebarPageDatasetPut(named));
            assert!(matches!(&why, Rejected::Invalid { reason } if reason.contains("`path` and `attachment` are read by the hub")), "{why:?}");
        }
    }
    // Filled again, then stale once its time is past.
    w.ok(worker.clone(), put(Some(9), None));
    let at = w.store.all::<SidebarPageEntry>().unwrap().into_iter().find(|e| e.key == "prs").unwrap();
    let good_at = at.dataset.as_ref().unwrap().last_good.as_ref().unwrap().at;
    let later = w.store.sidebar_page_read(&worker, &SidebarPageReadArgs { page: Some(id.clone()), ..Default::default() }, good_at + 120_000).unwrap().0;
    assert_eq!(later["datasets"][0]["state"], "stale");
}

/// What the hub asks before it reads a file for a dataset
/// (`sidebar_page_dataset_target`): the page's project (none: Home's) to one
/// who may fill it, and to any other the very refusal the put itself gets.
#[test]
fn a_datasets_target_is_told_only_to_who_may_fill_it() {
    let mut w = World::new();
    let (open, other, vaulted) = (w.project("Spring launch"), w.project("Autumn launch"), w.project("Client A"));
    let member = w.member();
    let vault: CompartmentId = made(&w.ok(member.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(member.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vaulted.clone(), compartment: Some(vault) }));
    let mut publish_on = |project: Option<&ProjectId>, slug: &str, n: u64| page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(project, slug, n)))).0;
    let (open_page, sealed_page, home_page) = (publish_on(Some(&open), "board", 1), publish_on(Some(&vaulted), "client", 2), publish_on(None, "portfolio", 3));
    let forecast = deliverable(&mut w, Some(&open), "Forecast.xlsx", SHEET);
    let pinned = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin(Some(&open), &forecast)))).0;
    let missing: SidebarPageId = "spg_01M9A5T4XQ0S44Q5BAK8ENDVZC".parse().unwrap();
    let [worker, stranger, insider] = [&open, &other, &vaulted].map(|project| World::agent(&w.thread(Some(project), "Fills it")));

    for (actor, page, project) in [
        (&worker, &open_page, Some(&open)),
        (&worker, &home_page, None),
        (&insider, &sealed_page, Some(&vaulted)),
        (&member, &open_page, Some(&open)),
        (&member, &sealed_page, Some(&vaulted)),
        (&member, &home_page, None),
        (&Actor::Hub, &open_page, Some(&open)),
    ] {
        assert_eq!(w.store.sidebar_page_dataset_target(actor, page).unwrap().as_ref(), project, "{actor:?} on {page}");
    }
    let put = |page: &SidebarPageId| Command::SidebarPageDatasetPut(SidebarPageDatasetPut { page: page.clone(), name: "prs".into(), data: None, path: None, attachment: None, data_sha256: blob(7), data_bytes: 2, error: None, stale_after_ms: None });
    for (actor, page, there) in [(&stranger, &open_page, false), (&worker, &sealed_page, false), (&insider, &open_page, false), (&insider, &home_page, false), (&worker, &missing, false), (&member, &missing, false), (&worker, &pinned, true), (&member, &pinned, true)] {
        let asked = match w.store.sidebar_page_dataset_target(actor, page) {
            Err(pill_record::StoreError::Refused(why)) => *why,
            other => panic!("{actor:?} on {page}: {other:?}"),
        };
        assert_eq!(asked, w.refused(actor.clone(), put(page)), "{actor:?} on {page}: as the put itself");
        assert_eq!(not_found(&asked, RowKind::SidebarPage), !there, "{asked:?}");
    }
}

#[test]
fn a_bridge_call_is_noted_on_the_page_with_its_provenance() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let id = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "release-board", 1)))).0;
    let Actor::Member { member: who } = member.clone() else { unreachable!() };
    let noted = SidebarPageCallNoted { page: id.clone(), version: 1, tool: "item.file".into(), command: "spg:x:1".into(), member: Some(who) };
    // The hub's alone.
    assert!(matches!(w.refused(member, Command::HubSidebarPageCalled(noted.clone())), Rejected::HubOnly { .. }));
    let done = w.hub(Command::HubSidebarPageCalled(noted)).unwrap();
    let called = events_of(&done.events, EventKind::SidebarPageCalled);
    assert_eq!(called.len(), 1);
    assert_eq!(called[0].detail["via"], "via page \"Release board\" v1");
    assert_eq!(called[0].detail["tool"], "item.file");
}

/// A page's metadata left as it is.
fn meta(page: &SidebarPageId) -> SidebarPageUpdateMeta {
    SidebarPageUpdateMeta { page: page.clone(), title: None, icon: None, custom_icon: None, layout: None, slug: None, project: None, home: false, before: None, after: None }
}

/// A command's arguments with its project named.
trait WithProject {
    fn with_project(self, project: &ProjectId) -> Self;
}

impl WithProject for SidebarPageUpsert {
    fn with_project(mut self, project: &ProjectId) -> Self {
        self.project = Some(project.clone());
        self.home = false;
        self
    }
}

// ---- S2: actions' approvals, refreshes, and what a page sends itself ----

/// A store on disk, so a second member can be written into it straight
/// (no command makes a second member yet), as other tests do.
fn on_disk(name: &str) -> (World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-sidebar-s2-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(pill_record::SqliteStore::open(&path).unwrap()), path)
}

fn another_member(path: &std::path::Path, id: &MemberId) {
    let row = Member { id: id.clone(), name: "Bea".into(), role: MemberRole::Member, revoked: false, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![id.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
}

fn pair(w: &mut World, by: Actor, name: &str, key: u64) -> NodeId {
    made(&w.ok(by, Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{key:064x}") })))
}

/// A turn of `thread` runs on `node`: where a plain action of a View it
/// publishes needs nobody's yes.
fn runs_on(w: &mut World, thread: &ThreadId, node: &NodeId) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().turn.expect("a turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(node.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
}

fn action(name: &str, node: &NodeId, closure: u64) -> SidebarPageAction {
    SidebarPageAction { name: name.into(), script_sha256: blob(900 + closure), closure_sha256: blob(closure), target_node: Some(node.clone()), dataset: Some(name.into()), ..Default::default() }
}

fn with_actions(project: &ProjectId, bundle: u64, actions: Vec<SidebarPageAction>) -> Command {
    Command::SidebarPageUpsert(SidebarPageUpsert { actions: Some(actions), ..publish(Some(project), "prs", bundle) })
}

/// A yes to the View's live action `name`, as it is shown now.
fn yes_to(w: &World, id: &SidebarPageId, name: &str) -> Command {
    Command::SidebarPageActionApprove(SidebarPageActionApprove::of(id.clone(), page(w, id).action(name).expect("a live action")))
}

/// A yes is to the action its owner was shown. One pressed before the View
/// was published again (kept while the device was offline, or crossing the
/// publish) is refused, whether its script or only its schedule changed, and
/// approves nothing; a fresh look and a fresh yes do.
#[test]
fn a_yes_to_an_action_published_again_since_is_refused() {
    let mut w = World::new();
    let owner = w.member();
    let node = pair(&mut w, owner.clone(), "Studio", 1);
    w.ok(owner.clone(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    let launch = w.project("Spring launch");
    let every = |closure: u64, schedule_ms: Option<u64>| SidebarPageAction { schedule_ms, ..action("prs", &node, closure) };
    let changed = "this action changed since you were shown it";
    let stale = |w: &mut World, yes: Command| {
        let refused = w.refused(w.member(), yes);
        assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains(changed)), "{refused:?}");
    };

    // Its script (its closure) is another by the time the yes arrives.
    let (id, ..) = page_of(&w.ok(owner.clone(), with_actions(&launch, 1, vec![every(1, None)])));
    assert!(!page(&w, &id).approves(&every(1, None)), "the premise: it waits");
    let pressed = yes_to(&w, &id, "prs");
    w.ok(owner.clone(), with_actions(&launch, 2, vec![every(2, None)]));
    stale(&mut w, pressed);
    assert!(page(&w, &id).approved.is_empty(), "nothing approved");

    // The same closure, put on a schedule, then on a shorter one, then off it.
    for (n, (shown, live)) in [(None, Some(3_600_000)), (Some(3_600_000), Some(60_000)), (Some(60_000), None)].into_iter().enumerate() {
        let n = n as u64 * 2 + 3;
        w.ok(owner.clone(), with_actions(&launch, n, vec![every(2, shown)]));
        let pressed = yes_to(&w, &id, "prs");
        w.ok(owner.clone(), with_actions(&launch, n + 1, vec![every(2, live)]));
        stale(&mut w, pressed);
        assert!(page(&w, &id).approved.is_empty(), "{shown:?} -> {live:?}: nothing approved");
    }

    // One that says no version, as an app from before sends it.
    let unsaid = Command::SidebarPageActionApprove(serde_json::from_value(json!({ "page": id, "action": "prs" })).unwrap());
    let refused = w.refused(owner.clone(), unsaid);
    assert!(says(&refused, "does not say which version"), "{refused:?}");
    assert!(page(&w, &id).approved.is_empty());

    // Shown as it is, its script and its schedule: approved.
    w.ok(owner.clone(), with_actions(&launch, 9, vec![every(2, Some(3_600_000))]));
    let yes = yes_to(&w, &id, "prs");
    assert_eq!(events_of(&w.ok(owner.clone(), yes.clone()).events, EventKind::SidebarPageActionApproved).len(), 1);
    assert!(page(&w, &id).approves(&every(2, Some(3_600_000))));

    // Nor does one approved already let a stale yes through.
    w.ok(owner, with_actions(&launch, 10, vec![every(3, Some(3_600_000))]));
    stale(&mut w, yes);
    assert!(!page(&w, &id).approves(&every(3, Some(3_600_000))));
}

#[test]
fn only_a_nodes_owner_approves_what_runs_there_and_a_revert_asks_nothing_again() {
    let (mut w, path) = on_disk("approve");
    let bea: MemberId = "mem_01JD00000000000000000000BE".parse().unwrap();
    another_member(&path, &bea);
    let owner = w.member();
    let theirs = Actor::Member { member: bea.clone() };
    let mine = pair(&mut w, owner.clone(), "Studio", 1);
    let beas = pair(&mut w, theirs.clone(), "Bea's laptop", 2);
    assert_eq!(w.store.find::<Node>(mine.as_str()).unwrap().unwrap().paired_by.as_ref(), Some(&w.owner));
    assert_eq!(w.store.node_owners(&beas).unwrap(), vec![bea.clone()]);
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds the board");
    runs_on(&mut w, &worker, &mine);

    // The owner's thread publishes for the owner's node it runs on: approved
    // as it is published, with nothing asked. For Bea's node: not approved.
    let first = w.ok(World::agent(&worker), with_actions(&launch, 1, vec![action("prs", &mine, 1), action("hers", &beas, 2)]));
    let (id, ..) = page_of(&first);
    let row = page(&w, &id);
    assert!(row.approves(&action("prs", &mine, 1)));
    assert!(!row.approves(&action("prs", &beas, 2)), "another member's node is never approved by the publish");

    // Only Bea approves what runs on her node; the owner cannot, nor can a thread.
    let refused = w.refused(owner.clone(), yes_to(&w, &id, "hers"));
    assert!(matches!(&refused, Rejected::NotAllowed { .. }), "{refused:?}");
    let agent = w.refused(World::agent(&worker), yes_to(&w, &id, "hers"));
    assert!(matches!(agent, Rejected::MembersOnly { .. }), "{agent:?}");
    let approved = w.ok(theirs.clone(), yes_to(&w, &id, "hers"));
    assert_eq!(events_of(&approved.events, EventKind::SidebarPageActionApproved).len(), 1);
    assert!(page(&w, &id).approves(&action("prs", &beas, 2)));
    // Once is enough: again changes nothing.
    assert!(w.ok(theirs.clone(), yes_to(&w, &id, "hers")).events.is_empty());

    // A new closure for her node is not approved; bringing the old version
    // back runs the closure she approved, unasked.
    w.ok(World::agent(&worker), with_actions(&launch, 2, vec![action("prs", &mine, 1), action("hers", &beas, 3)]));
    assert!(!page(&w, &id).approves(&action("prs", &beas, 3)));
    w.ok(owner.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: Some(1) }));
    let back = page(&w, &id);
    assert_eq!(back.action("hers").unwrap().closure_sha256, blob(2));
    assert!(back.approves(&action("prs", &beas, 2)), "kept with the page");

    // With the workspace asking before commands, a publish approves nothing.
    w.ok(owner.clone(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    w.ok(World::agent(&worker), with_actions(&launch, 3, vec![action("prs", &mine, 4)]));
    assert!(!page(&w, &id).approves(&action("prs", &mine, 4)));
}

/// A View's action is a program on a machine: a thread inside an Isolated
/// VM on that very machine never approves its own by publishing it, its
/// target its own or its project's; its owner may.
#[test]
fn a_thread_in_an_isolated_vm_approves_no_action_by_publishing_it() {
    let mut w = World::new();
    let owner = w.member();
    let node = pair(&mut w, owner.clone(), "Studio", 1);
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: Default::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report })).unwrap();
    let vm = || Some(format!("vm:{node}").parse().unwrap());
    let launch = w.project("Spring launch");
    let own = w.thread(Some(&launch), "In a VM of its own");
    w.ok(owner.clone(), Command::ThreadSetTarget(ThreadSetTarget { thread: own.clone(), target: vm(), continue_with: None }));
    let (id, ..) = page_of(&w.ok(World::agent(&own), with_actions(&launch, 1, vec![action("prs", &node, 1)])));
    assert!(!page(&w, &id).approves(&action("prs", &node, 1)));

    let inherits = w.thread(Some(&launch), "In its project's VM");
    w.ok(owner.clone(), Command::ProjectSetTarget(ProjectSetTarget { project: launch.clone(), target: vm() }));
    w.ok(World::agent(&inherits), with_actions(&launch, 2, vec![action("prs", &node, 2)]));
    assert!(!page(&w, &id).approves(&action("prs", &node, 2)));

    // Its owner approves it by hand; and out of the VM a publish does again.
    w.ok(owner.clone(), yes_to(&w, &id, "prs"));
    assert!(page(&w, &id).approves(&action("prs", &node, 2)));
    w.ok(owner, Command::ProjectSetTarget(ProjectSetTarget { project: launch.clone(), target: None }));
    runs_on(&mut w, &inherits, &node);
    w.ok(World::agent(&inherits), with_actions(&launch, 3, vec![action("prs", &node, 3)]));
    assert!(page(&w, &id).approves(&action("prs", &node, 3)));
}

fn cloud(w: &mut World) -> SandboxProviderId {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone()
}

/// The thread's turn starts, on `node` or in the provider's sandbox.
fn turn_on(w: &mut World, thread: &ThreadId, node: Option<&NodeId>, sandbox: Option<&SandboxProviderId>) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let turn = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().turn.expect("a turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: node.cloned(), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: sandbox.cloned(), sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
}

/// Nor does a thread in a cloud sandbox, whether or not the machine takes
/// remote commands; its owner may, and out of the sandbox it does again.
#[test]
fn a_thread_in_a_cloud_sandbox_approves_no_action_by_publishing_it() {
    let mut w = World::new();
    let owner = w.member();
    let node = pair(&mut w, owner.clone(), "Studio", 1);
    let provider = cloud(&mut w);
    let launch = w.project("Spring launch");
    let own = w.thread(Some(&launch), "In a sandbox of its own");
    let mut closure = 0;
    let mut publishes = |w: &mut World, thread: &ThreadId| {
        closure += 1;
        let (id, ..) = page_of(&w.ok(World::agent(thread), with_actions(&launch, closure, vec![action("prs", &node, closure)])));
        let approved = page(w, &id).approves(&action("prs", &node, closure));
        assert_eq!(would_approve(w, thread, &node), approved, "the hub's preflight reads it alike");
        (id, action("prs", &node, closure), approved)
    };
    runs_on(&mut w, &own, &node);
    turn_ends(&mut w, &own);
    assert!(publishes(&mut w, &own).2, "the premise: on the machine itself it does");
    for enabled in [false, true] {
        w.ok(owner.clone(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: node.clone(), enabled }));
        for target in [ExecTarget::Sandbox { provider: provider.clone() }, ExecTarget::SandboxAuto] {
            w.ok(owner.clone(), Command::ThreadSetTarget(ThreadSetTarget { thread: own.clone(), target: Some(target.clone()), continue_with: None }));
            assert!(!publishes(&mut w, &own).2, "{target:?}, remote commands {enabled}");
        }
    }

    // Moved to the machine while its turn runs in the sandbox: still there.
    turn_on(&mut w, &own, None, Some(&provider));
    w.ok(owner.clone(), Command::ThreadSetTarget(ThreadSetTarget { thread: own.clone(), target: Some(ExecTarget::Node { node: node.clone() }), continue_with: None }));
    assert!(!publishes(&mut w, &own).2);

    let inherits = w.thread(Some(&launch), "In its project's sandbox");
    w.ok(owner.clone(), Command::ProjectSetTarget(ProjectSetTarget { project: launch.clone(), target: Some(ExecTarget::SandboxAuto) }));
    let (id, last, approved) = publishes(&mut w, &inherits);
    assert!(!approved);
    w.ok(owner.clone(), yes_to(&w, &id, "prs"));
    assert!(page(&w, &id).approves(&last));
    w.ok(owner, Command::ProjectSetTarget(ProjectSetTarget { project: launch.clone(), target: None }));
    runs_on(&mut w, &inherits, &node);
    assert!(publishes(&mut w, &inherits).2);
}

/// A thread living on a sandbox's own node approves what runs in that
/// sandbox, and nothing on the machine.
#[test]
fn a_thread_on_a_sandboxs_node_approves_only_what_runs_in_it() {
    let mut w = World::new();
    let owner = w.member();
    let node = pair(&mut w, owner.clone(), "Studio", 1);
    let provider = cloud(&mut w);
    let boxed = pair(&mut w, owner, "bt-1f2e", 2);
    w.hub(Command::HubNodeReported(NodeReported { node: boxed.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(provider), capacity: None, threads_dir: None, home: None })).unwrap();
    let launch = w.project("Spring launch");
    let thread = w.thread(Some(&launch), "On the sandbox's node");
    turn_on(&mut w, &thread, Some(&boxed), None);
    let (id, ..) = page_of(&w.ok(World::agent(&thread), with_actions(&launch, 1, vec![action("prs", &node, 1), action("inside", &boxed, 2)])));
    let row = page(&w, &id);
    assert!(!row.approves(&action("prs", &node, 1)));
    assert!(row.approves(&action("prs", &boxed, 2)));
}

/// A node a sandbox of `provider` runs, joined as the hub reports it.
fn sandbox_node(w: &mut World, name: &str, key: u64, provider: &SandboxProviderId) -> NodeId {
    let node = pair(w, w.member(), name, key);
    w.hub(Command::HubNodeReported(NodeReported { node: node.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(provider.clone()), capacity: None, threads_dir: None, home: None })).unwrap();
    node
}

fn turn_ends(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

fn lives_on(w: &World, thread: &ThreadId) -> Option<NodeId> {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().node
}

/// Whether a publish by `thread` of a plain action on `node` would approve
/// it, as the hub's preflight asks, the hub saying nothing of a sandbox: the
/// record's own word alone.
fn would_approve(w: &World, thread: &ThreadId, node: &NodeId) -> bool {
    w.store.sidebar_page_publish_approves(&World::agent(thread), &action("prs", node, 999), false, &Shown::Unsaid).unwrap()
}

/// Which of `nodes` a publish by `thread` approves its action on, the hub's
/// preflight reading each alike.
fn approved_on(w: &mut World, project: &ProjectId, thread: &ThreadId, nodes: &[&NodeId], closure: &mut u64) -> Vec<bool> {
    let first = *closure + 1;
    *closure += nodes.len() as u64;
    let actions = nodes.iter().zip(first..).map(|(node, n)| action(&format!("on-{n}"), node, n)).collect();
    let (id, ..) = page_of(&w.ok(World::agent(thread), with_actions(project, first, actions)));
    let row = page(w, &id);
    let approved: Vec<bool> = nodes.iter().zip(first..).map(|(node, n)| row.approves(&action("prs", node, n))).collect();
    let preflight: Vec<bool> = nodes.iter().map(|node| would_approve(w, thread, node)).collect();
    assert_eq!(preflight, approved, "the hub's preflight reads it alike");
    approved
}

/// The sandbox a thread lives on is its own only while it stays there: never
/// another sandbox, of the same provider or not, nor the one its row still
/// names once its target takes it off it, its turn running or over.
#[test]
fn a_thread_on_a_sandboxs_node_approves_nothing_on_another_nor_on_one_it_is_leaving() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner.clone(), "Studio", 1);
    let provider = cloud(&mut w);
    let first = sandbox_node(&mut w, "bt-1f2e", 2, &provider);
    let second = sandbox_node(&mut w, "bt-3a4b", 3, &provider);
    let launch = w.project("Spring launch");
    let thread = w.thread(Some(&launch), "On the first sandbox's node");
    let nodes = [&first, &second, &machine];
    let mut closure = 0;

    turn_on(&mut w, &thread, Some(&first), None);
    assert_eq!(approved_on(&mut w, &launch, &thread, &nodes, &mut closure), [true, false, false]);

    // Set to run elsewhere: its row names the first until a turn of it runs there.
    for target in [ExecTarget::Node { node: machine.clone() }, ExecTarget::SandboxAuto] {
        w.ok(owner.clone(), Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(target.clone()), continue_with: None }));
        assert_eq!(lives_on(&w, &thread).as_ref(), Some(&first), "the premise: {target:?}");
        assert_eq!(approved_on(&mut w, &launch, &thread, &nodes, &mut closure), [false; 3], "{target:?}");
    }
    turn_ends(&mut w, &thread);
    assert_eq!(lives_on(&w, &thread).as_ref(), Some(&first), "the premise: kept between turns");
    assert_eq!(approved_on(&mut w, &launch, &thread, &nodes, &mut closure), [false; 3], "no turn running");

    // Set back before it left: there still.
    w.ok(owner, Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: None, continue_with: None }));
    assert_eq!(approved_on(&mut w, &launch, &thread, &nodes, &mut closure), [true, false, false]);

    // Its next turn on the second: that one alone.
    turn_on(&mut w, &thread, Some(&second), None);
    assert_eq!(approved_on(&mut w, &launch, &thread, &nodes, &mut closure), [false, true, false]);
}

/// Nor once its turn runs in a cloud sandbox of its own: its row names no
/// node then or, its target changed as the hub placed it, still the old one.
#[test]
fn a_thread_moved_into_a_cloud_sandbox_of_its_own_approves_nothing_on_the_node_it_left() {
    for retargeted in [false, true] {
        let mut w = World::new();
        let owner = w.member();
        let machine = pair(&mut w, owner.clone(), "Studio", 1);
        let provider = cloud(&mut w);
        let left = sandbox_node(&mut w, "bt-1f2e", 2, &provider);
        let launch = w.project("Spring launch");
        let thread = w.thread(Some(&launch), "Moves into its own sandbox");
        turn_on(&mut w, &thread, Some(&left), None);
        turn_ends(&mut w, &thread);
        let target = if retargeted { ExecTarget::Node { node: machine.clone() } } else { ExecTarget::SandboxAuto };
        w.ok(owner, Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(target), continue_with: None }));
        // Placed in the provider's sandbox, by the target it has or had.
        turn_on(&mut w, &thread, None, Some(&provider));
        assert_eq!(lives_on(&w, &thread), retargeted.then(|| left.clone()), "the premise");
        assert_eq!(approved_on(&mut w, &launch, &thread, &[&left, &machine], &mut 0), [false; 2], "retargeted {retargeted}");
    }
}

/// What a thread inherits never takes it off the node it lives on (the hub's
/// `targets::place_classified`): it approves there still, but for a VM.
#[test]
fn a_thread_on_a_sandboxs_node_stays_there_whatever_its_project_is_set_to() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner.clone(), "Studio", 1);
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: Default::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: machine.clone(), report })).unwrap();
    let provider = cloud(&mut w);
    let boxed = sandbox_node(&mut w, "bt-1f2e", 2, &provider);
    let launch = w.project("Spring launch");
    let thread = w.thread(Some(&launch), "On the sandbox's node");
    turn_on(&mut w, &thread, Some(&boxed), None);
    let mut closure = 0;
    let vm = ExecTarget::Vm { node: machine.clone() };
    for (target, own) in [(None, true), (Some(ExecTarget::Node { node: machine.clone() }), true), (Some(vm), false), (Some(ExecTarget::SandboxAuto), true)] {
        w.ok(owner.clone(), Command::ProjectSetTarget(ProjectSetTarget { project: launch.clone(), target: target.clone() }));
        let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
        assert_eq!((row.target, row.node.as_ref()), (None, Some(&boxed)), "the premise");
        assert_eq!(approved_on(&mut w, &launch, &thread, &[&boxed, &machine], &mut closure), [own, false], "{target:?}");
    }
    // Nor while a turn of it is said to run in an Isolated VM, whatever it is
    // set to: the same turn said outside one, it is there again.
    let turn = thread_row(&w, &thread).turn.expect("a turn");
    for in_vm in [true, false] {
        w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn: turn.clone(), node: Some(boxed.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm, node_begun: false })).unwrap();
        assert_eq!(approved_on(&mut w, &launch, &thread, &[&boxed, &machine], &mut closure), [!in_vm, false], "in a VM: {in_vm}");
    }
    // The hub says its turn runs in a cloud sandbox of its own, which nothing
    // it is set to allows now: its row names the node still, and it is not
    // there; nor is a helper its harness runs.
    w.ok(owner, Command::ProjectSetTarget(ProjectSetTarget { project: launch.clone(), target: None }));
    let helper = helper_runs(&mut w, &thread, None, None);
    assert_eq!(approved_on(&mut w, &launch, &helper, &[&boxed, &machine], &mut closure), [true, false], "the premise: a helper beside it");
    turn_on(&mut w, &thread, None, Some(&provider));
    let row = thread_row(&w, &thread);
    assert!(row.node.as_ref() == Some(&boxed) && row.turn_off_machines.is_some(), "the premise: {row:?}");
    for of in [&thread, &helper] {
        assert_eq!(approved_on(&mut w, &launch, of, &[&boxed, &machine], &mut closure), [false; 2], "{of}");
    }
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// A helper `parent`'s harness starts in its turn (or, `again`, one it gives
/// a later task), in `role` or its parent's own, its turn running.
fn helper_runs(w: &mut World, parent: &ThreadId, role: Option<&RoleId>, again: Option<&ThreadId>) -> ThreadId {
    let before: Vec<ThreadId> = w.store.all::<Thread>().unwrap().into_iter().map(|t| t.id).collect();
    w.hub(Command::HubHelperWanted(HelperWanted { id: again.cloned(), parent: parent.clone(), title: "Helps".into(), role: role.cloned(), role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })).unwrap();
    let helper = again.cloned().unwrap_or_else(|| w.store.all::<Thread>().unwrap().into_iter().find(|t| !before.contains(&t.id)).expect("a helper").id);
    assert_eq!(thread_row(w, &helper).state, ThreadState::Running, "the premise: it runs");
    helper
}

/// `parent` waits on `helper` by name, as its agent does in its turn.
fn waits_on(w: &mut World, parent: &ThreadId, helper: &ThreadId) {
    w.ok(World::agent(parent), Command::ThreadWaitHelpers(ThreadWaitHelpers { thread: None, mode: None, indefinite: None, helpers: vec![helper.clone()], clear: false, wake_on_blocked: false, timeout_ms: None }));
    let row = thread_row(w, helper);
    assert_eq!((row.state, row.helper_of_turn), (ThreadState::Running, None), "the premise: it runs on, its turn its own to tell of");
}

/// The hub says `thread`'s running turn runs over the provider's sandbox
/// link, as it does of a helper a sandbox's harness runs.
fn said_on_link(w: &mut World, thread: &ThreadId, provider: &SandboxProviderId) {
    let turn = thread_row(w, thread).turn.expect("a turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: Some(provider.clone()), sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
}

fn place_of(w: &World, node: &NodeId) -> PlaceId {
    w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("the machine's place").id
}

/// A helper a sandboxed thread's harness starts runs in that sandbox, though
/// its role names the machine and its own row names neither: it approves
/// nothing there, nor does a helper of its own, whoever's turn is over.
#[test]
fn a_sandboxed_threads_helper_in_a_role_of_the_machines_approves_nothing_on_it() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner.clone(), "Studio", 1);
    let provider = cloud(&mut w);
    let launch = w.project("Spring launch");
    let place = place_of(&w, &machine);
    let builder = w.role("builder", |r| {
        r.scope = Scope::Project { project: launch.clone() };
        r.target = Some(ExecTarget::Node { node: machine.clone() });
    });
    let placed = w.role("placed", |r| {
        r.scope = Scope::Project { project: launch.clone() };
        r.target = Some(ExecTarget::Node { node: machine.clone() });
        r.may_use.places = vec![place];
    });
    let parent = w.thread_in(&launch, &builder, "In a sandbox of its own");
    w.ok(owner, Command::ThreadSetTarget(ThreadSetTarget { thread: parent.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
    turn_on(&mut w, &parent, None, Some(&provider));
    let mut closure = 0;
    assert_eq!(approved_on(&mut w, &launch, &parent, &[&machine], &mut closure), [false], "the parent itself");
    let mut helpers = Vec::new();
    for role in [None, Some(&placed)] {
        let helper = helper_runs(&mut w, &parent, role, None);
        assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [false], "{role:?}, not said where yet");
        said_on_link(&mut w, &helper, &provider);
        let row = thread_row(&w, &helper);
        assert_eq!((row.target, row.node, row.sandbox_provider, row.turn_in_sandbox), (None, None, None, false), "the premise: its row says nowhere");
        assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [false], "{role:?}");
        helpers.push(helper);
    }
    let under = helper_runs(&mut w, &helpers[0], None, None);
    said_on_link(&mut w, &under, &provider);
    helpers.push(under);
    turn_ends(&mut w, &parent);
    for helper in &helpers {
        assert_eq!(approved_on(&mut w, &launch, helper, &[&machine], &mut closure), [false], "its parent's turn over");
    }
}

/// Nor does one started once its parent, in the sandbox still, was set to
/// run on the machine next, its role held to that machine's place or not.
#[test]
fn a_helper_started_as_its_parent_is_set_to_leave_the_sandbox_approves_nothing_on_the_machine() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner.clone(), "Studio", 1);
    let provider = cloud(&mut w);
    let launch = w.project("Spring launch");
    let place = place_of(&w, &machine);
    let placed = w.role("placed", |r| {
        r.scope = Scope::Project { project: launch.clone() };
        r.may_use.places = vec![place.clone()];
    });
    let parent = w.thread(Some(&launch), "Leaving its sandbox");
    w.ok(owner.clone(), Command::ThreadSetTarget(ThreadSetTarget { thread: parent.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
    turn_on(&mut w, &parent, None, Some(&provider));
    w.ok(owner, Command::ThreadSetTarget(ThreadSetTarget { thread: parent.clone(), target: Some(ExecTarget::Node { node: machine.clone() }), continue_with: None }));
    let mut closure = 0;
    for role in [None, Some(&placed)] {
        let helper = helper_runs(&mut w, &parent, role, None);
        said_on_link(&mut w, &helper, &provider);
        let row = thread_row(&w, &helper);
        assert_eq!((row.node, row.sandbox_provider), (None, None), "the premise: its row says nowhere");
        if role.is_some() {
            assert_eq!(row.place.as_ref(), Some(&place), "the premise: at the machine's place, by its role");
        }
        assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [false], "{role:?}");
    }
}

/// A helper that ran on the machine keeps its name on its row: given a later
/// task by its parent, in a sandbox by then, it runs there and approves
/// nothing on the machine. A turn the hub sends to the machine itself does,
/// whoever it helps; as does a helper of a thread on the machine.
#[test]
fn a_helper_approves_on_the_machine_only_while_it_runs_there() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner.clone(), "Studio", 1);
    let provider = cloud(&mut w);
    let launch = w.project("Spring launch");
    let builder = w.role("builder", |r| {
        r.scope = Scope::Project { project: launch.clone() };
        r.target = Some(ExecTarget::Node { node: machine.clone() });
    });
    let parent = w.thread_in(&launch, &builder, "Starts on the machine");
    turn_on(&mut w, &parent, Some(&machine), None);
    let helper = helper_runs(&mut w, &parent, None, None);
    let mut closure = 0;
    assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [true], "both on the machine");
    let under = helper_runs(&mut w, &helper, None, None);
    assert_eq!(approved_on(&mut w, &launch, &under, &[&machine], &mut closure), [true], "a helper's own");
    for thread in [&under, &helper, &parent] {
        turn_ends(&mut w, thread);
    }
    turn_on(&mut w, &helper, Some(&machine), None);
    turn_ends(&mut w, &helper);

    w.ok(owner, Command::ThreadSetTarget(ThreadSetTarget { thread: parent.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
    turn_on(&mut w, &parent, None, Some(&provider));
    helper_runs(&mut w, &parent, None, Some(&helper));
    said_on_link(&mut w, &helper, &provider);
    assert_eq!(lives_on(&w, &helper).as_ref(), Some(&machine), "the premise: its row names the machine still");
    assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [false], "in its parent's sandbox");
    waits_on(&mut w, &parent, &helper);
    assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [false], "waited on by name, there still");

    // Sent to the machine by the hub, its parent in the sandbox still.
    turn_ends(&mut w, &helper);
    turn_on(&mut w, &helper, Some(&machine), None);
    assert!(thread_row(&w, &helper).helper_of_turn.is_none(), "the premise: no run of its parent's harness");
    assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [true], "on the machine itself");
    waits_on(&mut w, &parent, &helper);
    assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [true], "waited on by name, on the machine still");
    let under = helper_runs(&mut w, &helper, None, None);
    assert_eq!(approved_on(&mut w, &launch, &under, &[&machine], &mut closure), [true], "a helper of its own there");
}

/// What the hub said of a helper's turn on the machine holds for that turn
/// alone: not once its sandboxed parent gives it a task as it runs, nor for a
/// turn after, not said of yet or begun by its node.
#[test]
fn a_helpers_turn_the_hub_put_on_the_machine_says_nothing_of_the_next() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner.clone(), "Studio", 1);
    let provider = cloud(&mut w);
    let launch = w.project("Spring launch");
    let builder = w.role("builder", |r| {
        r.scope = Scope::Project { project: launch.clone() };
        r.target = Some(ExecTarget::Node { node: machine.clone() });
    });
    let parent = w.thread_in(&launch, &builder, "Starts on the machine");
    turn_on(&mut w, &parent, Some(&machine), None);
    let helper = helper_runs(&mut w, &parent, None, None);
    for thread in [&helper, &parent] {
        turn_ends(&mut w, thread);
    }
    w.ok(owner, Command::ThreadSetTarget(ThreadSetTarget { thread: parent.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
    turn_on(&mut w, &parent, None, Some(&provider));
    let mut closure = 0;
    for next in ["a task as it runs", "a turn not said of", "a turn its node began"] {
        turn_on(&mut w, &helper, Some(&machine), None);
        assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [true], "the premise, before {next}");
        if next == "a task as it runs" {
            helper_runs(&mut w, &parent, None, Some(&helper));
        } else {
            turn_ends(&mut w, &helper);
            w.hub(match next {
                "a turn not said of" => Command::HubTurnWanted(TurnWanted { thread: helper.clone(), person_waiting: true, move_up_only_if_queued: false }),
                _ => Command::HubTurnBegun(TurnBegun { thread: helper.clone(), person_waiting: false, node: Some(machine.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false }),
            })
            .unwrap();
        }
        let row = thread_row(&w, &helper);
        assert_eq!((row.state, row.node.as_ref()), (ThreadState::Running, Some(&machine)), "the premise: {next}");
        assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [false], "{next}");
        turn_ends(&mut w, &helper);
    }
}

/// Nor when its parent, its turn just over, hands it the task: no turn of its
/// parent's is on its row then.
#[test]
fn a_helper_handed_a_task_as_its_sandboxed_parent_ends_approves_nothing_on_the_machine() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner.clone(), "Studio", 1);
    let provider = cloud(&mut w);
    let launch = w.project("Spring launch");
    let builder = w.role("builder", |r| {
        r.scope = Scope::Project { project: launch.clone() };
        r.target = Some(ExecTarget::Node { node: machine.clone() });
    });
    let parent = w.thread_in(&launch, &builder, "Starts on the machine");
    turn_on(&mut w, &parent, Some(&machine), None);
    let helper = helper_runs(&mut w, &parent, None, None);
    for thread in [&helper, &parent] {
        turn_ends(&mut w, thread);
    }
    turn_on(&mut w, &helper, Some(&machine), None);
    turn_ends(&mut w, &helper);
    w.ok(owner, Command::ThreadSetTarget(ThreadSetTarget { thread: parent.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
    turn_on(&mut w, &parent, None, Some(&provider));
    turn_ends(&mut w, &parent);
    helper_runs(&mut w, &parent, None, Some(&helper));
    said_on_link(&mut w, &helper, &provider);
    let row = thread_row(&w, &helper);
    assert_eq!((row.node.as_ref(), row.helper_of_turn), (Some(&machine), None), "the premise: its row says the machine, and no turn of its parent's");
    assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut 0), [false]);
}

/// Nor one whose parent runs in an Isolated VM on that very machine by then:
/// its row says the machine, and is not wrong, but it runs in the VM.
#[test]
fn a_helper_of_the_machines_given_a_task_from_an_isolated_vm_approves_nothing_on_it() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner.clone(), "Studio", 1);
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: Default::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: machine.clone(), report })).unwrap();
    let launch = w.project("Spring launch");
    let parent = w.thread(Some(&launch), "Starts on the machine");
    turn_on(&mut w, &parent, Some(&machine), None);
    let helper = helper_runs(&mut w, &parent, None, None);
    let mut closure = 0;
    assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [true], "both on the machine");
    for thread in [&helper, &parent] {
        turn_ends(&mut w, thread);
    }
    turn_on(&mut w, &helper, Some(&machine), None);
    turn_ends(&mut w, &helper);
    w.ok(owner, Command::ThreadSetTarget(ThreadSetTarget { thread: parent.clone(), target: Some(ExecTarget::Vm { node: machine.clone() }), continue_with: None }));
    turn_on(&mut w, &parent, Some(&machine), None);
    helper_runs(&mut w, &parent, None, Some(&helper));
    let row = thread_row(&w, &helper);
    assert_eq!((row.node.as_ref(), row.target), (Some(&machine), None), "the premise: its row says nothing of the VM");
    assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [false], "in its parent's VM");
    waits_on(&mut w, &parent, &helper);
    assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [false], "waited on by name, there still");
}

/// A helper in its parent's sandbox approves there; given a task once its
/// parent is in another, it approves in neither.
#[test]
fn a_helper_approves_in_a_sandbox_only_while_its_parent_is_there() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner, "Studio", 1);
    let provider = cloud(&mut w);
    let first = sandbox_node(&mut w, "bt-1f2e", 2, &provider);
    let second = sandbox_node(&mut w, "bt-3a4b", 3, &provider);
    let launch = w.project("Spring launch");
    let parent = w.thread(Some(&launch), "In the first sandbox");
    turn_on(&mut w, &parent, Some(&first), None);
    let helper = helper_runs(&mut w, &parent, None, None);
    let nodes = [&first, &second, &machine];
    let mut closure = 0;
    assert_eq!(approved_on(&mut w, &launch, &helper, &nodes, &mut closure), [true, false, false], "beside its parent");
    for thread in [&helper, &parent] {
        turn_ends(&mut w, thread);
    }
    turn_on(&mut w, &parent, Some(&second), None);
    helper_runs(&mut w, &parent, None, Some(&helper));
    assert_eq!(lives_on(&w, &helper).as_ref(), Some(&first), "the premise: its row names the first still");
    assert_eq!(approved_on(&mut w, &launch, &helper, &nodes, &mut closure), [false; 3], "its parent in the second");
}

/// Nor does one further down: each thread it helps, up to one the hub placed
/// there itself, is to be in that sandbox and to stay there.
#[test]
fn a_helpers_helper_approves_in_a_sandbox_only_while_each_it_helps_is_there() {
    for case in ["there", "in another", "leaving it", "in a sandbox of its own", "in a VM"] {
        let mut w = World::new();
        let owner = w.member();
        let machine = pair(&mut w, owner.clone(), "Studio", 1);
        let provider = cloud(&mut w);
        let first = sandbox_node(&mut w, "bt-1f2e", 2, &provider);
        let second = sandbox_node(&mut w, "bt-3a4b", 3, &provider);
        let launch = w.project("Spring launch");
        let top = w.thread(Some(&launch), "In the first sandbox");
        turn_on(&mut w, &top, Some(&first), None);
        let middle = helper_runs(&mut w, &top, None, None);
        let under = helper_runs(&mut w, &middle, None, None);
        let mut closure = 0;
        for helper in [&middle, &under] {
            assert_eq!(approved_on(&mut w, &launch, helper, &[&first], &mut closure), [true], "the premise, before {case}");
        }
        match case {
            "in another" => {
                turn_ends(&mut w, &top);
                turn_on(&mut w, &top, Some(&second), None);
            }
            "leaving it" => {
                w.ok(owner, Command::ThreadSetTarget(ThreadSetTarget { thread: top.clone(), target: Some(ExecTarget::Node { node: machine.clone() }), continue_with: None }));
            }
            "in a sandbox of its own" => turn_on(&mut w, &top, None, Some(&provider)),
            "in a VM" => {
                let turn = thread_row(&w, &top).turn.expect("a turn");
                w.hub(Command::HubTurnStarted(TurnStart { thread: top.clone(), turn, node: Some(first.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: true, node_begun: false })).unwrap();
            }
            _ => {}
        }
        for helper in [&middle, &under] {
            assert_eq!(thread_row(&w, helper).node.as_ref(), Some(&first), "the premise: its row names the first");
            assert_eq!(approved_on(&mut w, &launch, helper, &[&first, &second, &machine], &mut closure), [case == "there", false, false], "whom they help {case}");
        }
        // The hub placed the one between there itself: no matter whom it helps.
        turn_ends(&mut w, &under);
        turn_ends(&mut w, &middle);
        turn_on(&mut w, &middle, Some(&first), None);
        let under = helper_runs(&mut w, &middle, None, None);
        for helper in [&middle, &under] {
            assert_eq!(approved_on(&mut w, &launch, helper, &[&first, &machine], &mut closure), [true, false], "placed there, whom it helps {case}");
        }
    }
}

/// Placed there by the hub in the very turn it was asked for in, it approves
/// there only where no thread further up is in an Isolated VM: one between that
/// names no VM itself is looked past.
#[test]
fn a_helpers_helper_placed_in_a_sandbox_approves_nothing_there_under_an_isolated_vm() {
    for in_vm in [false, true] {
        let mut w = World::new();
        let owner = w.member();
        let machine = pair(&mut w, owner, "Studio", 1);
        let provider = cloud(&mut w);
        let first = sandbox_node(&mut w, "bt-1f2e", 2, &provider);
        let launch = w.project("Spring launch");
        // Made while none is in a VM, so none is set to run in one.
        let top = w.thread(Some(&launch), "In the sandbox");
        turn_on(&mut w, &top, Some(&first), None);
        let middle = helper_runs(&mut w, &top, None, None);
        let under = helper_runs(&mut w, &middle, None, None);
        for thread in [&under, &middle, &top] {
            turn_ends(&mut w, thread);
        }
        turn_on(&mut w, &top, Some(&first), None);
        if in_vm {
            said_in_vm(&mut w, &top, &first);
        }
        for (up, helper) in [(&top, &middle), (&middle, &under)] {
            helper_runs(&mut w, up, None, Some(helper));
            turn_on(&mut w, helper, Some(&first), None);
        }
        for (helper, up) in [(&middle, &top), (&under, &middle)] {
            let row = thread_row(&w, helper);
            assert!(row.helper_of_turn == thread_row(&w, up).turn && row.turn_node.as_ref() == Some(&first) && row.turn_placed_in_vm.is_none(), "the premise, in a VM {in_vm}: {row:?}");
        }
        let mut closure = 0;
        for helper in [&middle, &under] {
            assert_eq!(approved_on(&mut w, &launch, helper, &[&first, &machine], &mut closure), [!in_vm, false], "the top in a VM {in_vm}");
        }
    }
}

/// A helper left in the sandbox its parent moved out of to the machine
/// approves nothing on the machine: as it runs there, waited on by name or
/// not, and once its turn is over, by what is left of it there. A turn of it
/// on the machine does.
#[test]
fn a_helper_left_in_the_sandbox_its_parent_moved_from_approves_nothing_on_the_machine() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner.clone(), "Studio", 1);
    let provider = cloud(&mut w);
    let launch = w.project("Spring launch");
    let to = |thread: &ThreadId, target: ExecTarget| Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(target), continue_with: None });
    let parent = w.thread(Some(&launch), "Moves to the machine");
    w.ok(owner.clone(), to(&parent, ExecTarget::SandboxAuto));
    turn_on(&mut w, &parent, None, Some(&provider));
    // Set to leave it as it starts them, so nothing but the hub's word says
    // the sandbox of either.
    w.ok(owner.clone(), to(&parent, ExecTarget::Node { node: machine.clone() }));
    let helper = helper_runs(&mut w, &parent, None, None);
    said_on_link(&mut w, &helper, &provider);
    let under = helper_runs(&mut w, &helper, None, None);
    said_on_link(&mut w, &under, &provider);
    turn_ends(&mut w, &parent);
    turn_on(&mut w, &parent, Some(&machine), None);
    let mut closure = 0;
    assert_eq!(approved_on(&mut w, &launch, &parent, &[&machine], &mut closure), [true], "the premise: its parent is on the machine");
    let left = |w: &mut World, closure: &mut u64, when: &str| {
        for thread in [&helper, &under] {
            assert_eq!(approved_on(w, &launch, thread, &[&machine], closure), [false], "{when}");
        }
    };
    left(&mut w, &mut closure, "running there");
    waits_on(&mut w, &parent, &helper);
    left(&mut w, &mut closure, "waited on by name");
    for thread in [&under, &helper] {
        turn_ends(&mut w, thread);
        let row = thread_row(&w, thread);
        assert!(row.node.is_none() && row.target.is_none() && !row.turn_in_sandbox && row.sandbox_provider.is_none() && !row.holds_work, "the premise: its row says nothing of the sandbox: {row:?}");
    }
    left(&mut w, &mut closure, "its turn over");
    // Its next turn, wanted for a message of its own: until the hub places it,
    // the sandbox is what may still call as it, though that turn ends first.
    turn_wanted(&mut w, &helper);
    left(&mut w, &mut closure, "its next not placed yet");
    turn_ends(&mut w, &helper);
    assert_ne!(thread_row(&w, &helper).last_turn.map(|last| last.turn), thread_row(&w, &helper).turn_off_machines, "the premise: another turn ended last");
    left(&mut w, &mut closure, "its next over, placed nowhere");

    turn_on(&mut w, &helper, Some(&machine), None);
    assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [true], "on the machine itself");
    turn_ends(&mut w, &helper);
    assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [true], "and between turns");

    // A thread that helps nobody, set to the machine as its turn ran in the
    // sandbox: held there past that turn, and until its next is placed.
    let own = w.thread(Some(&launch), "Set to the machine");
    w.ok(owner.clone(), to(&own, ExecTarget::SandboxAuto));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: own.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    w.ok(owner, to(&own, ExecTarget::Node { node: machine.clone() }));
    said_on_link(&mut w, &own, &provider);
    turn_ends(&mut w, &own);
    assert_eq!(approved_on(&mut w, &launch, &own, &[&machine], &mut closure), [false], "its turn over");
    turn_wanted(&mut w, &own);
    assert_eq!(approved_on(&mut w, &launch, &own, &[&machine], &mut closure), [false], "its next not placed yet");
    turn_ends(&mut w, &own);
    assert_eq!(approved_on(&mut w, &launch, &own, &[&machine], &mut closure), [false], "its next over, placed nowhere");
    turn_on(&mut w, &own, Some(&machine), None);
    assert_eq!(approved_on(&mut w, &launch, &own, &[&machine], &mut closure), [true], "on the machine");
}

/// A turn of `thread` is let in, which the hub has placed nowhere yet.
fn turn_wanted(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let row = thread_row(w, thread);
    assert!(row.state == ThreadState::Running && row.turn_unsaid, "the premise: running, placed nowhere yet: {row:?}");
}

/// A helper that ran in the sandbox its parent has left, given a later task
/// by its parent's harness on the machine, runs there and approves there:
/// idle, nothing said of that run would let it go. Not while it runs or works
/// on in the sandbox, nor given the task from the sandbox, its parent moving
/// to the machine before that run is placed.
#[test]
fn a_helper_given_a_task_on_the_machine_leaves_the_sandbox_only_once_idle_there() {
    for (case, approves) in [("idle", true), ("running", false), ("at work", false), ("asked from the sandbox", false)] {
        let mut w = World::new();
        let owner = w.member();
        let machine = pair(&mut w, owner.clone(), "Studio", 1);
        let provider = cloud(&mut w);
        let launch = w.project("Spring launch");
        let to = |thread: &ThreadId, target: ExecTarget| Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(target), continue_with: None });
        let parent = w.thread(Some(&launch), "Moves to the machine");
        w.ok(owner.clone(), to(&parent, ExecTarget::SandboxAuto));
        turn_on(&mut w, &parent, None, Some(&provider));
        w.ok(owner, to(&parent, ExecTarget::Node { node: machine.clone() }));
        let helper = helper_runs(&mut w, &parent, None, None);
        said_on_link(&mut w, &helper, &provider);
        if case == "at work" {
            w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: helper.clone(), holds_work: true, drains: false, sandbox_provider: Some(provider.clone()), sandbox_workspace: None })).unwrap();
        }
        if case != "running" {
            turn_ends(&mut w, &helper);
        }
        if case == "asked from the sandbox" {
            helper_runs(&mut w, &parent, None, Some(&helper));
        }
        turn_ends(&mut w, &parent);
        turn_on(&mut w, &parent, Some(&machine), None);
        let mut closure = 0;
        assert_eq!(approved_on(&mut w, &launch, &parent, &[&machine], &mut closure), [true], "the premise: its parent is on the machine");
        assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [false], "{case}: left in the sandbox");
        if case != "asked from the sandbox" {
            assert_eq!(thread_row(&w, &helper).holds_work, case == "at work", "the premise: {case}");
            helper_runs(&mut w, &parent, None, Some(&helper));
        }
        assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [approves], "{case}: given the task");
        turn_ends(&mut w, &helper);
        assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [approves], "{case}: that task over");
    }
}

/// The machine `node` runs Isolated VMs.
fn runs_vms(w: &mut World, node: &NodeId) {
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: Default::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report })).unwrap();
}

/// The hub says `thread`'s running turn is in `node`'s Isolated VM.
fn said_in_vm(w: &mut World, thread: &ThreadId, node: &NodeId) {
    let turn = thread_row(w, thread).turn.expect("a turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(node.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: true, node_begun: false })).unwrap();
}

/// A thread set to run on the machine once its turn in the VM there is over
/// approves nothing on it: what that turn left in the VM may still call as it,
/// until its next is placed on the machine itself.
#[test]
fn a_thread_last_in_an_isolated_vm_approves_nothing_until_its_next_turn_is_placed_outside() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner.clone(), "Studio", 1);
    runs_vms(&mut w, &machine);
    let launch = w.project("Spring launch");
    let to = |thread: &ThreadId, target: ExecTarget| Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(target), continue_with: None });
    let thread = w.thread(Some(&launch), "In a VM");
    w.ok(owner.clone(), to(&thread, ExecTarget::Vm { node: machine.clone() }));
    turn_wanted(&mut w, &thread);
    said_in_vm(&mut w, &thread, &machine);
    turn_ends(&mut w, &thread);
    w.ok(owner, to(&thread, ExecTarget::Node { node: machine.clone() }));
    let row = thread_row(&w, &thread);
    assert!(!row.turn_in_vm && !row.holds_work && row.node.as_ref() == Some(&machine), "the premise: its row says the machine: {row:?}");
    let mut closure = 0;
    assert_eq!(approved_on(&mut w, &launch, &thread, &[&machine], &mut closure), [false], "idle");
    turn_wanted(&mut w, &thread);
    assert_eq!(approved_on(&mut w, &launch, &thread, &[&machine], &mut closure), [false], "its next not placed yet");
    turn_ends(&mut w, &thread);
    turn_on(&mut w, &thread, Some(&machine), None);
    assert_eq!(approved_on(&mut w, &launch, &thread, &[&machine], &mut closure), [true], "on the machine itself");
}

/// A helper left idle in a sandbox, or in a VM, is let go of only as a parent
/// on the bare machine gives it a task: one in an Isolated VM, or on a pool
/// sandbox's node, may move to the machine while what is left of the helper's
/// own turn still calls as it.
#[test]
fn a_helper_given_a_task_by_a_parent_off_the_machine_stays_held_as_that_parent_moves_to_it() {
    for left_in in ["a sandbox", "a VM"] {
        for (parent_in, approves) in [("the machine", true), ("a VM", false), ("a pool sandbox", false)] {
            let mut w = World::new();
            let owner = w.member();
            let machine = pair(&mut w, owner.clone(), "Studio", 1);
            runs_vms(&mut w, &machine);
            let provider = cloud(&mut w);
            let pool = sandbox_node(&mut w, "bt-1f2e", 2, &provider);
            let launch = w.project("Spring launch");
            let to = |thread: &ThreadId, target: ExecTarget| Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(target), continue_with: None });
            let parent = w.thread(Some(&launch), "Moves to the machine");
            turn_on(&mut w, &parent, Some(&machine), None);
            let helper = helper_runs(&mut w, &parent, None, None);
            match left_in {
                "a VM" => said_in_vm(&mut w, &helper, &machine),
                _ => said_on_link(&mut w, &helper, &provider),
            }
            for thread in [&helper, &parent] {
                turn_ends(&mut w, thread);
            }
            let row = thread_row(&w, &helper);
            assert_eq!((row.turn_off_machines.is_some(), row.turn_placed_in_vm.is_some()), (left_in == "a sandbox", left_in == "a VM"), "the premise");

            match parent_in {
                "a VM" => {
                    w.ok(owner.clone(), to(&parent, ExecTarget::Vm { node: machine.clone() }));
                    turn_wanted(&mut w, &parent);
                    said_in_vm(&mut w, &parent, &machine);
                }
                "a pool sandbox" => turn_on(&mut w, &parent, Some(&pool), None),
                _ => turn_on(&mut w, &parent, Some(&machine), None),
            }
            helper_runs(&mut w, &parent, None, Some(&helper));
            turn_ends(&mut w, &helper);
            turn_ends(&mut w, &parent);
            w.ok(owner, to(&parent, ExecTarget::Node { node: machine.clone() }));
            turn_on(&mut w, &parent, Some(&machine), None);
            let mut closure = 0;
            assert_eq!(approved_on(&mut w, &launch, &parent, &[&machine], &mut closure), [true], "the premise: its parent is on the machine");
            assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [approves], "left in {left_in}, given the task from {parent_in}");
            // Given one from the machine, it runs there and is let go.
            helper_runs(&mut w, &parent, None, Some(&helper));
            assert_eq!(approved_on(&mut w, &launch, &helper, &[&machine], &mut closure), [true], "left in {left_in}, then given one from the machine");
        }
    }
}

/// A View the hub took from a thread kept off the machine is held so, though
/// the thread is placed on the machine before the record is told of it: its
/// action waits for that machine's owner. One taken from a thread on a pool
/// sandbox's node approves what runs there while it is there, and nothing
/// else: that sandbox is no other thread's, nor its own once it left.
#[test]
fn a_publish_taken_off_the_machine_approves_nothing_on_it_once_its_thread_is_there() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner.clone(), "Studio", 1);
    let provider = cloud(&mut w);
    let pool = sandbox_node(&mut w, "bt-1f2e", 2, &provider);
    let launch = w.project("Spring launch");
    let to = |thread: &ThreadId, target: Option<ExecTarget>| Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target, continue_with: None });
    let thread = w.thread(Some(&launch), "Moves to the machine");
    let kept_off = |w: &World| w.store.sidebar_page_publisher_kept_off(&thread).unwrap();
    let mut n = 0;
    let mut publish = |w: &mut World, shown: Option<Shown>| {
        n += 2;
        let mut envelope = Envelope::new(format!("publish-{n}"), World::agent(&thread), with_actions(&launch, n, vec![action("prs", &machine, n), action("inside", &pool, n + 1)]));
        envelope.shown = shown.unwrap_or_default();
        let (id, ..) = page_of(&w.store.apply(&envelope, w.now).unwrap());
        let row = page(w, &id);
        (row.approves(&action("prs", &machine, n)), row.approves(&action("inside", &pool, n + 1)))
    };

    w.ok(owner.clone(), to(&thread, Some(ExecTarget::SandboxAuto)));
    turn_on(&mut w, &thread, None, Some(&provider));
    let in_cloud = kept_off(&w);
    assert_eq!(in_cloud, Some(Shown::KeptOff { on: None }));
    turn_ends(&mut w, &thread);
    w.ok(owner.clone(), to(&thread, Some(ExecTarget::Node { node: machine.clone() })));
    turn_on(&mut w, &thread, Some(&machine), None);
    assert_eq!(kept_off(&w), None, "on the machine now");
    assert_eq!(publish(&mut w, in_cloud.clone()), (false, false), "taken in its sandbox");
    assert_eq!(publish(&mut w, None), (true, false), "the premise: taken on the machine, it approves there");
    turn_ends(&mut w, &thread);

    w.ok(owner, to(&thread, None));
    turn_on(&mut w, &thread, Some(&pool), None);
    let on_pool = kept_off(&w);
    assert_eq!(on_pool, Some(Shown::KeptOff { on: Some(pool.clone()) }));
    assert_eq!(publish(&mut w, on_pool.clone()), (false, true), "taken on the pool sandbox, there still");
    assert_eq!(publish(&mut w, in_cloud), (false, false), "taken in another sandbox");
    turn_ends(&mut w, &thread);
    turn_on(&mut w, &thread, Some(&machine), None);
    assert_eq!(publish(&mut w, on_pool), (false, false), "taken on the pool sandbox, on the machine now: on neither");
}

/// More threads helped than are looked at: nothing is approved, as such a
/// thread reads as one that only reads (`reads_only_through_helpers`), however
/// it is kept; and it is held as the strictest, though the last looked at is
/// one the hub placed on its node, as whether that one runs in a VM of the
/// next is not known.
#[test]
fn a_helper_deeper_than_is_looked_at_approves_nothing_though_the_last_was_placed() {
    let most = pill_proto::rows::HELPER_WALK_LIMIT;
    for placed_at in [most - 1, most] {
        let (mut w, path) = on_disk(&format!("helper-deep-{placed_at}"));
        let owner = w.member();
        let machine = pair(&mut w, owner, "Studio", 1);
        let provider = cloud(&mut w);
        let boxed = sandbox_node(&mut w, "bt-1f2e", 2, &provider);
        let launch = w.project("Spring launch");
        let chain: Vec<ThreadId> = (0..most + 2).map(|n| w.thread(Some(&launch), &format!("Helps {n}"))).collect();
        let conn = rusqlite::Connection::open(&path).unwrap();
        let looked_at = placed_at < most;
        for (node, kept) in [(&boxed, Some(pill_record::Kept::Sandbox)), (&machine, None)] {
            for (n, thread) in chain.iter().enumerate() {
                let mut patch = serde_json::json!({ "node": node, "turn_node": (n == placed_at).then_some(node) });
                if let Some(up) = chain.get(n + 1) {
                    patch["parent"] = serde_json::json!({ "thread": up, "as": "helper" });
                }
                assert_eq!(conn.execute("UPDATE r_thread SET body = json_patch(body, ?2) WHERE id = ?1", rusqlite::params![thread.as_str(), patch.to_string()]).unwrap(), 1);
            }
            let row = thread_row(&w, &chain[0]);
            assert!(row.parent.is_some() && row.node.as_ref() == Some(node) && row.turn_node.is_none(), "the premise: read anew: {row:?}");
            assert!(!would_approve(&w, &chain[0], node), "placed at {placed_at}, on {node}");
            assert_eq!(w.store.thread_kept_with_helped(&row).unwrap(), if looked_at { kept } else { Some(pill_record::Kept::Vm) }, "placed at {placed_at}, on {node}");
        }
    }
}

/// Whom a helper helps, not read or going round: nothing is approved.
#[test]
fn a_helper_whose_parent_cannot_be_told_approves_nothing() {
    for (name, up) in [("gone", Some("thr_01JD0000000000000000000009")), ("round", None)] {
        let (mut w, path) = on_disk(&format!("helper-{name}"));
        let owner = w.member();
        let machine = pair(&mut w, owner, "Studio", 1);
        let launch = w.project("Spring launch");
        let parent = w.thread(Some(&launch), "Parent");
        turn_on(&mut w, &parent, Some(&machine), None);
        let helper = helper_runs(&mut w, &parent, None, None);
        let owns = |w: &World| would_approve(w, &helper, &machine);
        assert!(owns(&w), "the premise");
        let conn = rusqlite::Connection::open(&path).unwrap();
        let changed = conn.execute("UPDATE r_thread SET body = json_set(body, '$.parent.thread', ?2) WHERE id = ?1", rusqlite::params![helper.as_str(), up.unwrap_or(helper.as_str())]).unwrap();
        assert_eq!(changed, 1);
        assert_ne!(thread_row(&w, &helper).parent.unwrap().thread, parent, "the premise: read anew");
        assert!(!owns(&w), "{name}");
    }
}

/// A script a sandboxed thread left waiting stays waiting when a thread on
/// the machine, or the owner, publishes the page again with it as it was:
/// what they changed is approved, and nothing else. A script of their own in
/// its place is theirs.
#[test]
fn publishing_a_page_again_approves_no_script_that_was_waiting_on_it() {
    let mut w = World::new();
    let owner = w.member();
    let machine = pair(&mut w, owner.clone(), "Studio", 1);
    let provider = cloud(&mut w);
    let launch = w.project("Spring launch");
    let boxed = w.thread(Some(&launch), "In a sandbox");
    w.ok(owner.clone(), Command::ThreadSetTarget(ThreadSetTarget { thread: boxed.clone(), target: Some(ExecTarget::Sandbox { provider }), continue_with: None }));
    let bare = w.thread(Some(&launch), "On the machine");
    runs_on(&mut w, &bare, &machine);
    let (id, ..) = page_of(&w.ok(World::agent(&boxed), with_actions(&launch, 1, vec![action("waits", &machine, 1), action("other", &machine, 2)])));
    assert!(!page(&w, &id).approves(&action("prs", &machine, 1)) && !page(&w, &id).approves(&action("prs", &machine, 2)));

    for (by, other) in [(World::agent(&bare), 3), (owner.clone(), 4)] {
        w.ok(by.clone(), with_actions(&launch, other, vec![action("waits", &machine, 1), action("other", &machine, other)]));
        assert!(page(&w, &id).approves(&action("prs", &machine, other)), "{by:?}: what it changed");
        assert!(!page(&w, &id).approves(&action("prs", &machine, 1)), "{by:?}: what was waiting");
        // Under another name it is the same script.
        w.ok(by.clone(), with_actions(&launch, other, vec![action("renamed", &machine, 1), action("other", &machine, other)]));
        assert!(!page(&w, &id).approves(&action("prs", &machine, 1)), "{by:?}: renamed");
    }

    w.ok(World::agent(&bare), with_actions(&launch, 5, vec![action("waits", &machine, 5), action("other", &machine, 4)]));
    assert!(page(&w, &id).approves(&action("prs", &machine, 5)), "its own in its place");
    assert!(page(&w, &id).approves(&action("prs", &machine, 4)), "approved before, still");

    // The owner approves what waited by name.
    w.ok(World::agent(&boxed), with_actions(&launch, 6, vec![action("waits", &machine, 6)]));
    w.ok(owner, yes_to(&w, &id, "waits"));
    assert!(page(&w, &id).approves(&action("prs", &machine, 6)));
}

#[test]
fn a_refresh_is_marked_by_the_hub_and_ended_by_its_answer_with_failures_in_diagnostics() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let owner = w.member();
    let node = pair(&mut w, owner, "Studio", 1);
    let (id, ..) = page_of(&w.ok(w.member(), with_actions(&launch, 1, vec![action("prs", &node, 1)])));
    let mark = |waiting: Option<&str>| Command::HubSidebarPageRefresh(SidebarPageRefreshMark { page: id.clone(), name: "prs".into(), waiting: waiting.map(String::from), waiting_for: None, over: false, failed: None, ran: None });
    // The hub's alone.
    assert!(matches!(w.refused(w.member(), mark(None)), Rejected::HubOnly { .. }));
    w.hub(mark(None)).unwrap();
    let dataset = |w: &World| w.store.sidebar_page_dataset_entry(&id, "prs").unwrap().unwrap().dataset.unwrap();
    assert_eq!(dataset(&w).state_at(w.now), SidebarPageDatasetState::Refreshing);
    // A good answer: fresh, and the refresh over.
    let good = SidebarPageDatasetPut { page: id.clone(), name: "prs".into(), data: None, path: None, attachment: None, data_sha256: blob(7), data_bytes: 2, error: None, stale_after_ms: None };
    w.hub(Command::SidebarPageDatasetPut(good)).unwrap();
    let now = dataset(&w);
    assert_eq!((now.state_at(w.now), now.refreshing_since, now.waiting.clone()), (SidebarPageDatasetState::Fresh, None, None));
    // Waiting for its node: the last good content stays, and says why.
    w.hub(mark(Some("Will refresh when Studio is back"))).unwrap();
    let waiting = dataset(&w);
    assert_eq!(waiting.waiting.as_deref(), Some("Will refresh when Studio is back"));
    assert_eq!(waiting.last_good.as_ref().unwrap().sha256, blob(7));
    // With what it waits to run and for whom, kept while it waits: another
    // who asks is kept too, and all of it goes with the mark.
    let of = |asked: Vec<SidebarPageAsked>| SidebarPageWaitingFor { node: node.clone(), closure_sha256: blob(1), asked };
    let bound = |of: Option<SidebarPageWaitingFor>, over: bool| {
        Command::HubSidebarPageRefresh(SidebarPageRefreshMark { page: id.clone(), name: "prs".into(), waiting: of.is_some().then(|| "Will refresh when Studio is back".into()), waiting_for: of, over, failed: None, ran: None })
    };
    let by_key = SidebarPageAsked { local_key: true, ..Default::default() };
    for asked in [vec![SidebarPageAsked::default()], vec![SidebarPageAsked::default(), by_key]] {
        w.hub(bound(Some(of(asked.clone())), false)).unwrap();
        assert_eq!(dataset(&w).waiting_for, Some(of(asked)));
    }
    w.hub(bound(None, true)).unwrap();
    assert_eq!((dataset(&w).waiting, dataset(&w).waiting_for), (None, None), "called off");
    w.hub(bound(Some(of(Vec::new())), false)).unwrap();
    // A failure never replaces the last good content, and its stderr's
    // tail is kept in the page's diagnostics.
    let failed = SidebarPageDatasetPut { page: id.clone(), name: "prs".into(), data: None, path: None, attachment: None, data_sha256: String::new(), data_bytes: 0, error: Some("it exited 3".into()), stale_after_ms: None };
    w.hub(Command::SidebarPageDatasetPut(failed)).unwrap();
    let after = dataset(&w);
    assert_eq!(after.state, SidebarPageDatasetState::Failed);
    assert_eq!((after.waiting.clone(), after.waiting_for.clone()), (None, None), "answered");
    assert_eq!(after.last_good.as_ref().unwrap().sha256, blob(7), "last good kept");
    assert!(!after.last_attempt.as_ref().unwrap().ok);
    let crash = SidebarPageActionFailed { action: "prs".into(), version: 1, message: "it exited 3".into(), stderr: vec!["Traceback".into(), "KeyError: 'repo'".into()] };
    w.hub(Command::HubSidebarPageRefresh(SidebarPageRefreshMark { page: id.clone(), name: String::new(), waiting: None, waiting_for: None, over: false, failed: Some(crash), ran: None })).unwrap();
    let diagnostics = w.store.sidebar_page_diagnostics(&w.member(), &id, w.now).unwrap();
    let kept = &diagnostics["errors"][0];
    assert_eq!((kept["source"].as_str(), kept["action"].as_str()), (Some("action"), Some("prs")), "{diagnostics}");
    assert_eq!(kept["console"][1], "KeyError: 'repo'");
}

const ALL_WELL: &str = "nothing went wrong lately";
const PAUSED: &str = "actions are paused waiting for their machine owner's approval in the View: open the View to approve them";
const BROKEN: &str = "fix it with `sidebar_page_read` (`html: true`) and `sidebar_page_upsert`, or bring back the last good version with `sidebar_page_revert`";

fn diagnosed(w: &World, id: &SidebarPageId) -> serde_json::Value {
    w.store.sidebar_page_diagnostics(&w.member(), id, w.now).unwrap()
}

/// Every action waiting for a yes, as `sidebar_page_read` and
/// `sidebar_page_diagnostics` both tell it: the same list.
fn waiting_for_a_yes(w: &World, id: &SidebarPageId) -> serde_json::Value {
    let read = read_of(w, &w.member(), id).unwrap()["unapproved_actions"].clone();
    assert!(read.is_array(), "always said: {read}");
    assert_eq!(diagnosed(w, id)["unapproved_actions"], read);
    read
}

/// A dataset as `sidebar_page_read` lists it.
fn dataset_read(w: &World, id: &SidebarPageId, name: &str) -> serde_json::Value {
    let read = read_of(w, &w.member(), id).unwrap();
    read["datasets"].as_array().unwrap().iter().find(|d| d["name"] == name).unwrap_or_else(|| panic!("no dataset {name}: {read}")).clone()
}

/// The hub's answer to a run that filled `name`, or failed to.
fn filled(w: &mut World, id: &SidebarPageId, name: &str, error: Option<&str>) {
    let (data_sha256, data_bytes) = if error.is_some() { (String::new(), 0) } else { (blob(7), 2) };
    w.hub(Command::SidebarPageDatasetPut(SidebarPageDatasetPut { page: id.clone(), name: name.into(), data: None, path: None, attachment: None, data_sha256, data_bytes, error: error.map(String::from), stale_after_ms: Some(60_000) })).unwrap();
}

/// Rewrites a page's approvals as a build from before their rules were kept
/// wrote them: neither `policy_version` nor `approved_schedule_ms`.
fn approvals_from_before(path: &std::path::Path, id: &SidebarPageId) {
    let conn = rusqlite::Connection::open(path).unwrap();
    let body: String = conn.query_row("SELECT body FROM r_sidebar_page WHERE id = ?1", [id.as_str()], |row| row.get(0)).unwrap();
    let mut body: serde_json::Value = serde_json::from_str(&body).unwrap();
    for approval in body["approved"].as_array_mut().unwrap() {
        let approval = approval.as_object_mut().unwrap();
        approval.remove("policy_version");
        approval.remove("approved_schedule_ms");
    }
    conn.execute("UPDATE r_sidebar_page SET body = ?1 WHERE id = ?2", rusqlite::params![body.to_string(), id.as_str()]).unwrap();
}

/// A View whose approvals lapsed under newer rules stops refreshing. Its
/// dataset only goes stale, so the read and the diagnostics say what holds
/// it, until its owner approves again.
#[test]
fn a_view_paused_by_newer_approval_rules_says_so_until_it_is_approved_again() {
    let (mut w, path) = on_disk("lapsed");
    let owner = w.member();
    let node = pair(&mut w, owner.clone(), "Studio", 1);
    let launch = w.project("Spring launch");
    let hourly = SidebarPageAction { schedule_ms: Some(3_600_000), ..action("prs", &node, 1) };
    let (id, ..) = page_of(&w.ok(owner.clone(), with_actions(&launch, 1, vec![hourly.clone()])));
    if !page(&w, &id).approves(&hourly) {
        let yes = yes_to(&w, &id, "prs");
        w.ok(owner.clone(), yes);
    }
    filled(&mut w, &id, "prs", None);
    assert_eq!(waiting_for_a_yes(&w, &id), json!([]), "the premise: approved");
    assert_eq!(diagnosed(&w, &id)["next"], ALL_WELL);
    assert!(dataset_read(&w, &id, "prs").get("approval_needed").is_none());

    approvals_from_before(&path, &id);
    w.now += 120_000;
    assert_eq!(page(&w, &id).approved[0].policy_version, 0, "the premise: from before the rules");
    assert_eq!(waiting_for_a_yes(&w, &id), json!([{ "name": "prs", "target_node": node, "dataset": "prs", "schedule_ms": 3_600_000, "reason": "policy_outdated" }]));
    let held = dataset_read(&w, &id, "prs");
    assert_eq!((held["state"].as_str(), held["waiting"].is_null()), (Some("stale"), true), "{held}");
    assert_eq!(held["approval_needed"], json!({ "action": "prs", "reason": "policy_outdated" }));
    let told = diagnosed(&w, &id);
    assert_eq!((told["next"].as_str(), &told["failed_datasets"], &told["errors"]), (Some(PAUSED), &json!([]), &json!([])), "{told}");

    let yes = yes_to(&w, &id, "prs");
    w.ok(owner, yes);
    assert_eq!(waiting_for_a_yes(&w, &id), json!([]));
    assert!(dataset_read(&w, &id, "prs").get("approval_needed").is_none(), "gone, not null");
    assert_eq!(diagnosed(&w, &id)["next"], ALL_WELL);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// Each other reason an action waits: nobody approved it, its schedule is
/// more often than its yes, or it changed since.
#[test]
fn an_action_waiting_for_a_yes_says_whether_it_is_new_changed_or_runs_more_often() {
    let mut w = World::new();
    let owner = w.member();
    let node = pair(&mut w, owner.clone(), "Studio", 1);
    // A publish approves nothing of its own here.
    w.ok(owner.clone(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    let launch = w.project("Spring launch");
    let every = |closure: u64, schedule_ms: Option<u64>| SidebarPageAction { schedule_ms, ..action("prs", &node, closure) };
    let waits = |reason: &str, schedule_ms: Option<u64>| {
        let mut one = json!({ "name": "prs", "target_node": node, "dataset": "prs", "reason": reason });
        if let Some(every) = schedule_ms {
            one["schedule_ms"] = json!(every);
        }
        json!([one])
    };
    let says = |w: &World, id: &SidebarPageId, reason: &str, schedule_ms: Option<u64>| {
        assert_eq!(waiting_for_a_yes(w, id), waits(reason, schedule_ms));
        assert_eq!(dataset_read(w, id, "prs")["approval_needed"], json!({ "action": "prs", "reason": reason }));
        assert_eq!(diagnosed(w, id)["next"], PAUSED, "{reason}");
    };

    let (id, ..) = page_of(&w.ok(owner.clone(), with_actions(&launch, 1, vec![every(1, None)])));
    filled(&mut w, &id, "prs", None);
    says(&w, &id, "never_approved", None);
    // Published again with another script, never approved either.
    w.ok(owner.clone(), with_actions(&launch, 2, vec![every(2, None)]));
    says(&w, &id, "never_approved", None);

    // Approved to run when asked alone, then put on a schedule.
    let yes = yes_to(&w, &id, "prs");
    w.ok(owner.clone(), yes);
    assert_eq!(waiting_for_a_yes(&w, &id), json!([]));
    w.ok(owner.clone(), with_actions(&launch, 3, vec![every(2, Some(3_600_000))]));
    says(&w, &id, "schedule_not_covered", Some(3_600_000));
    // Approved hourly: less often is covered, more often is not.
    let yes = yes_to(&w, &id, "prs");
    w.ok(owner.clone(), yes);
    w.ok(owner.clone(), with_actions(&launch, 4, vec![every(2, Some(7_200_000))]));
    assert_eq!(waiting_for_a_yes(&w, &id), json!([]));
    w.ok(owner.clone(), with_actions(&launch, 5, vec![every(2, Some(60_000))]));
    says(&w, &id, "schedule_not_covered", Some(60_000));

    // Another script under the name one was approved by; an earlier version
    // read back still tells of the live one.
    w.ok(owner.clone(), with_actions(&launch, 6, vec![every(3, None)]));
    says(&w, &id, "changed", None);
    let earlier = w.store.sidebar_page_read(&owner, &SidebarPageReadArgs { page: Some(id.clone()), version: Some(4), ..Default::default() }, w.now).unwrap().0;
    assert_eq!((&earlier["read_version"], &earlier["unapproved_actions"]), (&json!(4), &waits("changed", None)));
    // The same script under a name nothing was approved by is new; one that
    // fills no dataset and has no schedule names neither; one approved, and
    // one on no machine, are not told of.
    let bare = SidebarPageAction { name: "merge".into(), dataset: None, ..every(3, None) };
    let nowhere = SidebarPageAction { name: "nowhere".into(), target_node: None, dataset: None, ..every(4, None) };
    w.ok(owner.clone(), with_actions(&launch, 7, vec![bare, every(2, Some(3_600_000)), nowhere]));
    assert_eq!(waiting_for_a_yes(&w, &id), json!([{ "name": "merge", "target_node": node, "reason": "never_approved" }]));
    assert!(dataset_read(&w, &id, "prs").get("approval_needed").is_none(), "what fills it is approved");
}

/// What to do next names each thing that is wrong: a failure to fix, an
/// action to approve, or both.
#[test]
fn a_views_diagnostics_say_to_fix_what_failed_and_to_approve_what_waits() {
    let mut w = World::new();
    let owner = w.member();
    let node = pair(&mut w, owner.clone(), "Studio", 1);
    w.ok(owner.clone(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    let launch = w.project("Spring launch");
    let both = |next: &serde_json::Value| {
        let next = next.as_str().unwrap();
        for words in ["fix the errors and failed datasets", "sidebar_page_read", "sidebar_page_upsert", "sidebar_page_revert", "open the View", "approve its paused actions"] {
            assert!(next.contains(words), "{words}: {next}");
        }
    };
    let (id, ..) = page_of(&w.ok(owner.clone(), with_actions(&launch, 1, vec![action("prs", &node, 1)])));
    assert_eq!(diagnosed(&w, &id)["next"], PAUSED);

    // A failed dataset beside it, then that alone.
    filled(&mut w, &id, "prs", Some("it exited 3"));
    both(&diagnosed(&w, &id)["next"]);
    let yes = yes_to(&w, &id, "prs");
    w.ok(owner.clone(), yes);
    assert_eq!(diagnosed(&w, &id)["next"], BROKEN);
    filled(&mut w, &id, "prs", None);
    assert_eq!(diagnosed(&w, &id)["next"], ALL_WELL);

    // An error the page reported, the same.
    let error = SidebarPageReportError { page: id.clone(), version: 1, source: SidebarPageErrorSource::Runtime, message: "TypeError: rows is undefined".into(), stack: None, console: Vec::new(), action: None };
    w.ok(owner.clone(), Command::SidebarPageReportError(error));
    assert_eq!(diagnosed(&w, &id)["next"], BROKEN);
    w.ok(owner.clone(), with_actions(&launch, 2, vec![action("prs", &node, 2)]));
    both(&diagnosed(&w, &id)["next"]);

    // A View with no actions waits for nobody.
    let (plain, ..) = page_of(&w.ok(owner, Command::SidebarPageUpsert(publish(Some(&launch), "plain", 3))));
    assert_eq!(waiting_for_a_yes(&w, &plain), json!([]));
    assert_eq!(diagnosed(&w, &plain)["next"], ALL_WELL);
}

#[test]
fn a_page_sends_its_own_few_commands_as_itself_within_its_project() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let other = w.project("Other");
    let ours = w.thread(Some(&launch), "Triage");
    let theirs = w.thread(Some(&other), "Elsewhere");
    let (id, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&launch), "triage", 1))));
    let page_actor = Actor::Page { page: id.clone(), member: w.owner.clone() };

    // A message to a thread of its project: queued as the page's, never the member's.
    let text = |thread: &ThreadId| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "[via page] retry the deploy".into(), mentions: Vec::new(), execution_target: None, draft: None });
    w.ok(page_actor.clone(), text(&ours));
    let row = w.store.find::<Thread>(ours.as_str()).unwrap().unwrap();
    assert!(matches!(&row.queued.last().unwrap().by, Actor::Page { page, .. } if page == &id), "{:?}", row.queued);
    // Another project's thread reads as not there.
    assert!(not_found(&w.refused(page_actor.clone(), text(&theirs)), RowKind::Thread));

    // A discussion it starts comes from the hub, "via page".
    let discussion = DiscussionCreate { project: launch.clone(), title: "Flaky deploy".into(), first_message: "It failed twice".into(), mentions: Vec::new(), from_thread: None };
    let started: ThreadId = made(&w.ok(page_actor.clone(), Command::DiscussionCreate(discussion.clone())));
    let origin = w.store.find::<Thread>(started.as_str()).unwrap().unwrap().origin;
    assert!(matches!(&origin, ThreadOrigin::Page { page } if page == &id), "{origin:?}");
    let from_a_thread = w.refused(page_actor.clone(), Command::DiscussionCreate(DiscussionCreate { from_thread: Some(ours.clone()), ..discussion.clone() }));
    assert!(matches!(from_a_thread, Rejected::Invalid { .. }));
    assert!(not_found(&w.refused(page_actor.clone(), Command::DiscussionCreate(DiscussionCreate { project: other.clone(), ..discussion })), RowKind::Project));

    // A thread it starts never names who it comes from.
    let forged = ThreadCreate { origin: Some(ThreadOrigin::Member { member: w.owner.clone() }), ..new_thread(Some(&launch), "Forged") };
    assert!(matches!(w.refused(page_actor.clone(), Command::ThreadCreate(forged)), Rejected::Invalid { .. }));
    let plain: ThreadId = made(&w.ok(page_actor.clone(), Command::ThreadCreate(new_thread(Some(&launch), "Follow up"))));
    assert!(matches!(w.store.find::<Thread>(plain.as_str()).unwrap().unwrap().origin, ThreadOrigin::Page { .. }));

    // Its board post shows as the page's.
    let post = BoardPostArgs { project: Some(launch.clone()), channel: Some("ops/pages".into()), body: "Deploy retried".into(), ..Default::default() };
    w.ok(page_actor.clone(), Command::BoardPost(post));

    // Anything else is refused, before any row is read: the member's own
    // commands go as the member, never as the page.
    let ship = w.outcome(&launch, "Ship");
    let filed = w.refused(page_actor.clone(), Command::ItemFile(ItemFile { project: Some(launch.clone()), ..item_under(&ship, "x") }));
    assert!(matches!(filed, Rejected::NotAllowed { .. }), "{filed:?}");
    // An outcome of its project is renamed as the page's own verb.
    w.ok(page_actor.clone(), Command::OutcomeRename(OutcomeRename { outcome: ship, title: "Ship it".into() }));
    // A page off the sidebar sends nothing.
    w.ok(w.member(), Command::SidebarPageArchive(SidebarPageOn { page: id.clone() }));
    assert!(not_found(&w.refused(page_actor, text(&ours)), RowKind::SidebarPage));
}

#[test]
fn a_thread_a_view_started_speaks_for_nobody_and_approves_nothing() {
    let (mut w, path) = on_disk("view-thread");
    let bea: MemberId = "mem_01JD00000000000000000000BE".parse().unwrap();
    another_member(&path, &bea);
    let owner = w.member();
    let studio = pair(&mut w, owner.clone(), "Studio", 1);
    let launch = w.project("Spring launch");
    let (view, ..) = page_of(&w.ok(owner.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "triage", 1))));
    // Whoever views it (Bea, or the owner), a thread the view starts is the
    // view's: it speaks for nobody.
    for member in [bea.clone(), w.owner.clone()] {
        let actor = Actor::Page { page: view.clone(), member };
        let started: ThreadId = made(&w.ok(actor, Command::ThreadCreate(new_thread(Some(&launch), "Follow up"))));
        assert!(matches!(w.store.find::<Thread>(started.as_str()).unwrap().unwrap().origin, ThreadOrigin::Page { .. }));
        // Its publish for the owner's machine is approved by nobody.
        let slug = format!("prs-{}", started.as_str()[20..26].to_lowercase());
        let up = SidebarPageUpsert { actions: Some(vec![action("prs", &studio, 7)]), ..publish(Some(&launch), &slug, 2) };
        let (id, ..) = page_of(&w.ok(World::agent(&started), Command::SidebarPageUpsert(up)));
        assert!(page(&w, &id).approved.is_empty(), "a view's thread approved an action on the owner's machine");
    }
    // A view starts no thread in a role, nor with focus paths, nor says
    // whether it gets a worktree.
    let actor = Actor::Page { page: view.clone(), member: w.owner.clone() };
    let hive = w.project_role(&launch, ProjectRole::Hive);
    let roled = ThreadCreate { role: Some(hive), ..new_thread(Some(&launch), "As Hive") };
    assert!(matches!(w.refused(actor.clone(), Command::ThreadCreate(roled)), Rejected::Invalid { .. }));
    let focused = ThreadCreate { focus_paths: vec!["pill/crates/hub/src/runner.rs".into()], ..new_thread(Some(&launch), "Focused") };
    assert!(matches!(w.refused(actor.clone(), Command::ThreadCreate(focused)), Rejected::Invalid { .. }));
    for said in [true, false] {
        let refused = w.refused(actor.clone(), Command::ThreadCreate(ThreadCreate { worktree: Some(said), ..new_thread(Some(&launch), "In place") }));
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("a view starts a thread plainly")), "{said}: {refused:?}");
    }
}

#[test]
fn a_home_view_never_reaches_a_sealed_compartment_or_the_assistant() {
    let mut w = World::new();
    let open = w.project("Spring launch");
    let vault = w.project("Client books");
    let owner = w.member();
    let sealed: CompartmentId = made(&w.ok(owner.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })));
    w.ok(owner.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) }));
    let ours = w.thread(Some(&open), "Triage");
    let theirs = w.thread(Some(&vault), "Books");
    let (home, ..) = page_of(&w.ok(owner.clone(), Command::SidebarPageUpsert(publish(None, "everything", 1))));
    let view = Actor::Page { page: home, member: w.owner.clone() };
    let text = |thread: &ThreadId| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "[via view] hello".into(), mentions: Vec::new(), execution_target: None, draft: None });
    w.ok(view.clone(), text(&ours));
    assert!(not_found(&w.refused(view.clone(), text(&theirs)), RowKind::Thread), "a sealed project's thread reads as not there");
    let post = |project: &ProjectId| Command::BoardPost(BoardPostArgs { project: Some(project.clone()), channel: Some("ops".into()), body: "x".into(), ..Default::default() });
    w.ok(view.clone(), post(&open));
    assert!(not_found(&w.refused(view.clone(), post(&vault)), RowKind::Project));
    let discuss = DiscussionCreate { project: vault.clone(), title: "Books".into(), first_message: "x".into(), mentions: Vec::new(), from_thread: None };
    assert!(not_found(&w.refused(view, Command::DiscussionCreate(discuss)), RowKind::Project));
}

#[test]
fn a_node_from_before_its_owner_was_kept_is_approved_explicitly_alone_with_two_members() {
    let (mut w, path) = on_disk("legacy-node");
    let owner = w.member();
    let studio = pair(&mut w, owner.clone(), "Studio", 1);
    // A node row from before `paired_by` was kept.
    {
        let mut row = w.store.find::<Node>(studio.as_str()).unwrap().unwrap();
        row.paired_by = None;
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute("UPDATE r_node SET body = ?1 WHERE id = ?2", rusqlite::params![serde_json::to_string(&row).unwrap(), studio.as_str()]).unwrap();
    }
    let launch = w.project("Spring launch");
    // With the owner alone, the owner's publish approves it.
    let (one, ..) = page_of(&w.ok(owner.clone(), with_actions(&launch, 1, vec![action("prs", &studio, 1)])));
    assert!(page(&w, &one).approves(&action("prs", &studio, 1)));
    // With a second member, it is approved explicitly alone.
    let bea: MemberId = "mem_01JD00000000000000000000BE".parse().unwrap();
    another_member(&path, &bea);
    let up = SidebarPageUpsert { actions: Some(vec![action("prs", &studio, 2)]), ..publish(Some(&launch), "prs-two", 2) };
    let (two, ..) = page_of(&w.ok(owner.clone(), Command::SidebarPageUpsert(up)));
    assert!(!page(&w, &two).approves(&action("prs", &studio, 2)), "not approved by the publish");
    w.ok(owner, yes_to(&w, &two, "prs"));
    assert!(page(&w, &two).approves(&action("prs", &studio, 2)), "the owner approves it explicitly");
}

/// Rewrites a thread's row as `change` says, straight on disk: a session's
/// tag, a channel's origin or the like, which no plain command makes here.
fn rewrite_thread(w: &World, path: &std::path::Path, thread: &ThreadId, change: impl FnOnce(&mut Thread)) {
    let mut row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    change(&mut row);
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute("UPDATE r_thread SET body = ?1 WHERE id = ?2", rusqlite::params![serde_json::to_string(&row).unwrap(), thread.as_str()]).unwrap();
}

fn session(name: &str) -> AssistantSession {
    AssistantSession {
        session_context: SessionContext::MessageAssistant,
        contact_id: "ctc_01JD0000000000000000000001".parse().unwrap(),
        contact_name: name.into(),
        contact_tier: Tier::Trusted,
        line: "imessage".into(),
        agent: false,
        stored: false,
        reads: false,
    }
}

#[test]
fn no_view_ever_writes_to_the_assistants_threads_whatever_their_project() {
    let (mut w, path) = on_disk("assistant-wall");
    let launch = w.project("Spring launch");
    let plain = w.thread(None, "Errands");
    let ours = w.thread(Some(&launch), "Triage");
    // A contact's session carries its tag.
    let session_home = w.thread(None, "Maya on iMessage");
    rewrite_thread(&w, &path, &session_home, |row| row.assistant = Some(session("Maya")));
    // A contact's conversation a channel opened, with no tag.
    let channel = w.thread(None, "Alex on Telegram");
    rewrite_thread(&w, &path, &channel, |row| row.origin = ThreadOrigin::Channel { channel: "telegram".into(), contact: "ctc_01JD0000000000000000000002".parse().unwrap() });
    // The owner's own assistant thread carries no tag: the workspace names it.
    let mine = w.thread(None, "Assistant");
    let mut workspace = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    workspace.assistant_thread = Some(mine.clone());
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE r_workspace SET body = ?1 WHERE id = ?2", rusqlite::params![serde_json::to_string(&workspace).unwrap(), WORKSPACE_KEY])
        .unwrap();
    // A helper the owner's assistant started, outside any project.
    let helper = w.thread(None, "Looks up a flight");
    rewrite_thread(&w, &path, &helper, |row| row.parent = Some(ThreadParent { thread: mine.clone(), parent_as: ParentAs::Helper }));
    // An assistant thread the owner had before this one.
    let before = w.thread(None, "Assistant, before");
    rewrite_thread(&w, &path, &before, |row| row.follows_assistant = Some(true));
    // A tagged session sitting in the project's own sidebar's project.
    let session_launch = w.thread(Some(&launch), "Maya, in the launch");
    rewrite_thread(&w, &path, &session_launch, |row| row.assistant = Some(session("Maya")));

    let (home, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(None, "everything", 1))));
    let (project, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&launch), "triage", 2))));
    let home_view = Actor::Page { page: home, member: w.owner.clone() };
    let project_view = Actor::Page { page: project, member: w.owner.clone() };
    let text = |thread: &ThreadId| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "[via view] hello".into(), mentions: Vec::new(), execution_target: None, draft: None });
    // Work is the views' to write to: Home's plain thread, the project's own.
    w.ok(home_view.clone(), text(&plain));
    w.ok(project_view.clone(), text(&ours));
    // Every arm of the assistant's reads as not there, and nothing is queued.
    for thread in [&session_home, &channel, &mine, &helper, &before, &session_launch] {
        assert!(not_found(&w.refused(home_view.clone(), text(thread)), RowKind::Thread), "Home view → {thread}");
        assert!(w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().queued.is_empty(), "{thread}");
    }
    // A project's view, even to a session in its own project.
    assert!(not_found(&w.refused(project_view, text(&session_launch)), RowKind::Thread), "project view → its project's session");
    // The member writes to their own assistant thread as themselves.
    w.ok(w.member(), text(&mine));
}

/// A view writes to a thread its scope sees by the thread's project and by
/// its lineage, as the bridge's `thread_seen` holds it (`sees_thread`): a
/// thread under a sealed ancestor is behind that ancestor's wall, whatever
/// its own project, and refused as not there, like one that is not, with
/// nothing queued. A sealed project's view writes to its own project's
/// threads alone, never one of no project nor another project's.
#[test]
fn a_views_message_to_a_thread_is_walled_by_its_lineage() {
    let (mut w, path) = on_disk("view-send-lineage");
    let vault = sealed_project(&mut w, "Client books");
    let open = w.project("Spring launch");
    // Roots: one of no project, the open project's, the vault's.
    let errands = w.thread(None, "Errands");
    let triage = w.thread(Some(&open), "Triage");
    let books = w.thread(Some(&vault), "Books");
    // Under the vault's thread: a helper of no project, one of the open
    // project, and one of the vault itself.
    let under = |w: &mut World, project: Option<&ProjectId>, title: &str| {
        let id = w.thread(project, title);
        rewrite_thread(w, &path, &id, |row| row.parent = Some(ThreadParent { thread: books.clone(), parent_as: ParentAs::Helper }));
        id
    };
    let stray = under(&mut w, None, "Books helper");
    let smuggled = under(&mut w, Some(&open), "Launch helper under the books");
    let ledger = under(&mut w, Some(&vault), "Ledger helper");
    assert_eq!(w.store.find::<Thread>(stray.as_str()).unwrap().unwrap().project, None);
    assert_eq!(w.store.find::<Thread>(smuggled.as_str()).unwrap().unwrap().project.as_ref(), Some(&open));

    let ana = w.owner.clone();
    let (home, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(None, "everything", 1))));
    let (opened, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&open), "triage", 2))));
    let (sealed, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&vault), "books", 3))));
    let view = |page: &SidebarPageId| Actor::Page { page: page.clone(), member: ana.clone() };
    let text = |thread: &ThreadId| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "[via view] hello".into(), mentions: Vec::new(), execution_target: None, draft: None });
    let not_there = |thread: &ThreadId| Rejected::not_found(RowRef::new(RowKind::Thread, thread.to_string()));
    let queued = |w: &World, thread: &ThreadId| w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().queued.len();

    // Home's view: a root of no project is its to write to; a helper of no
    // project under the vault's thread is behind the wall, told as not
    // there, exactly as a thread that is not.
    w.ok(view(&home), text(&errands));
    assert_eq!(queued(&w, &errands), 1);
    assert_eq!(w.refused(view(&home), text(&stray)), not_there(&stray), "Home view → no-project helper under a sealed thread");
    assert_eq!(w.refused(view(&home), text(&smuggled)), not_there(&smuggled), "Home view → open project's helper under a sealed thread");
    let missing: ThreadId = "thr_01JD0000000000000000000000".parse().unwrap();
    assert_eq!(w.refused(view(&home), text(&missing)), not_there(&missing), "a thread that is not reads the same");

    // The open project's view: its own root is its to write to; a thread of
    // its own project under the vault's thread is behind the wall.
    w.ok(view(&opened), text(&triage));
    assert_eq!(queued(&w, &triage), 1);
    assert_eq!(w.refused(view(&opened), text(&smuggled)), not_there(&smuggled), "project view → its own project's thread under a sealed thread");
    assert_eq!(w.refused(view(&opened), text(&stray)), not_there(&stray));
    assert_eq!(w.refused(view(&opened), text(&books)), not_there(&books));

    // The sealed project's view, as `thread_seen`: its own project's root
    // and helper, never a thread of no project (on either side of its
    // wall), nor the open project's (even one under its own thread).
    w.ok(view(&sealed), text(&books));
    w.ok(view(&sealed), text(&ledger));
    assert_eq!((queued(&w, &books), queued(&w, &ledger)), (1, 1));
    for thread in [&stray, &errands, &smuggled, &triage] {
        assert_eq!(w.refused(view(&sealed), text(thread)), not_there(thread), "sealed view → {thread}");
    }
    // A straddler: a thread of the vault's own project under the open
    // project's root reaches across the wall (not wholly in the vault), so
    // the sealed view's own project does not let it through.
    let straddler = w.thread(Some(&vault), "Books helper under the launch");
    rewrite_thread(&w, &path, &straddler, |row| row.parent = Some(ThreadParent { thread: triage.clone(), parent_as: ParentAs::Helper }));
    assert_eq!(w.store.find::<Thread>(straddler.as_str()).unwrap().unwrap().project.as_ref(), Some(&vault));
    assert_eq!(w.refused(view(&sealed), text(&straddler)), not_there(&straddler), "sealed view → its own project's thread under an open one");

    // Nothing refused was queued.
    for thread in [&stray, &smuggled, &straddler] {
        assert_eq!(queued(&w, thread), 0, "{thread}");
    }
}

/// A view's message tags no role or model (`mentions`), as the bridge holds
/// it: refused before the thread is looked for, the same refusal for its
/// own thread, one across a wall and one that is not, so a tag never tells
/// whether a thread is there; nothing is queued. Untagged, it is sent.
#[test]
fn a_views_message_tags_no_role_or_model_and_never_tells_a_thread_is_there() {
    let (mut w, _path) = on_disk("view-send-mentions");
    let vault = sealed_project(&mut w, "Client books");
    let open = w.project("Spring launch");
    let triage = w.thread(Some(&open), "Triage");
    let books = w.thread(Some(&vault), "Books");
    let missing: ThreadId = "thr_01JD0000000000000000000000".parse().unwrap();
    let role: RoleId = "rol_01JD0000000000000000000000".parse().unwrap();

    let ana = w.owner.clone();
    let (opened, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&open), "triage", 1))));
    let view = Actor::Page { page: opened, member: ana };
    let say = |thread: &ThreadId, mentions: Vec<TurnMention>| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "[via view] hello".into(), mentions, execution_target: None, draft: None });
    let queued = |w: &World, thread: &ThreadId| w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().queued.len();
    let tags = [
        vec![TurnMention::Role { role, name: "Review".into() }],
        vec![TurnMention::Model { model: "Opus".into(), harness: None, effort: None, label: None }],
    ];

    for tagged in &tags {
        let refused = w.refused(view.clone(), say(&triage, tagged.clone()));
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("`mentions`")), "{refused:?}");
        // Across the wall, and not there at all: the very same refusal.
        assert_eq!(w.refused(view.clone(), say(&books, tagged.clone())), refused, "a walled thread");
        assert_eq!(w.refused(view.clone(), say(&missing, tagged.clone())), refused, "a thread that is not");
    }
    assert_eq!((queued(&w, &triage), queued(&w, &books)), (0, 0), "nothing tagged was queued");

    // Untagged, its own thread is its to write to.
    w.ok(view.clone(), say(&triage, Vec::new()));
    assert_eq!(queued(&w, &triage), 1);
}

/// A view's discussion tags no role or model (`mentions`) and comes from
/// no thread, as the bridge holds it, word for word: refused before its
/// project is looked at, the same refusal for its own project, another and
/// one behind a sealed wall, so a tag never tells whether a project is
/// there; no discussion is started. Untagged, it starts one.
#[test]
fn a_views_discussion_tags_no_role_or_model_and_never_tells_a_project_is_there() {
    let (mut w, _path) = on_disk("view-discussion-mentions");
    let vault = sealed_project(&mut w, "Client books");
    let open = w.project("Spring launch");
    let other = w.project("Other");
    let role: RoleId = "rol_01JD0000000000000000000000".parse().unwrap();

    let ana = w.owner.clone();
    let (opened, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&open), "triage", 1))));
    let view = Actor::Page { page: opened, member: ana };
    let discuss = |project: &ProjectId, mentions: Vec<TurnMention>| {
        Command::DiscussionCreate(DiscussionCreate { project: project.clone(), title: "Flaky deploy".into(), first_message: "It failed twice".into(), mentions, from_thread: None })
    };
    let threads = |w: &World| w.store.all::<Thread>().unwrap().len();
    let before = threads(&w);
    let tags = [
        vec![TurnMention::Role { role, name: "Review".into() }],
        vec![TurnMention::Model { model: "Opus".into(), harness: None, effort: None, label: None }],
    ];

    for tagged in &tags {
        let refused = w.refused(view.clone(), discuss(&open, tagged.clone()));
        assert!(
            matches!(&refused, Rejected::Invalid { reason } if reason == "a page starts a discussion from itself, tagging no role or model: leave out `from_thread` and `mentions`"),
            "{refused:?}"
        );
        // Another project, and one behind a sealed wall: the very same refusal.
        assert_eq!(w.refused(view.clone(), discuss(&other, tagged.clone())), refused, "another project");
        assert_eq!(w.refused(view.clone(), discuss(&vault, tagged.clone())), refused, "a sealed project");
    }
    assert_eq!(threads(&w), before, "no tagged discussion was started");

    // Untagged, in its own project, it starts one.
    let _: ThreadId = made(&w.ok(view.clone(), discuss(&open, Vec::new())));
    assert_eq!(threads(&w), before + 1);
}

/// A member's own store of a View (S5a): each member's keys are his alone,
/// set and read by that member (never an agent, the hub or the View as
/// itself), compare-and-set per key, 500 keys apart from the shared store
/// and every other member's, its `window.localStorage` held to 256 KiB;
/// the event log never keeps a value, the View's read and diagnostics never
/// show one, and the keys move and go with their View.
#[test]
fn a_members_own_store_is_his_alone_held_to_its_limits_and_goes_with_its_view() {
    let (mut w, path) = on_disk("member-store");
    let bea_id: MemberId = IdGen::new().id(2);
    another_member(&path, &bea_id);
    let launch = w.project("Spring launch");
    let books = w.project("Client books");
    let worker = World::agent(&w.thread(Some(&launch), "Builds the board"));
    let ana = w.member();
    let ana_id = w.owner.clone();
    assert_ne!(ana_id, bea_id);
    let bea = Actor::Member { member: bea_id.clone() };
    let id = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "release-board", 1)))).0;
    let set = |key: &str, value: serde_json::Value, expected_rev: Option<u64>| {
        Command::SidebarPageStoreSet(SidebarPageStoreSet { page: id.clone(), key: key.into(), value, expected_rev, scope: SidebarPageStoreScope::Member })
    };
    let get = |w: &World, actor: &Actor, key: Option<&str>| w.store.sidebar_page_store_get(actor, &SidebarPageStoreGetArgs { page: id.clone(), key: key.map(String::from), scope: SidebarPageStoreScope::Member, prefix: None, max_bytes: None });
    let rev_of = |applied: &Applied| match &applied.output {
        Output::SidebarPageStore { entry_rev, scope, .. } => {
            assert_eq!(*scope, SidebarPageStoreScope::Member);
            *entry_rev
        }
        other => panic!("{other:?}"),
    };

    // Ana's own key: set, and the event says whose, never the value.
    let first = w.ok(ana.clone(), set("filters", json!({ "owner": "ana-secret-filter" }), Some(0)));
    assert_eq!(rev_of(&first), 1);
    let said = events_of(&first.events, EventKind::SidebarPageStoreSet);
    assert_eq!(said.len(), 1);
    assert_eq!((said[0].detail["scope"].clone(), said[0].detail["member"].clone(), said[0].detail["key"].clone()), (json!("member"), json!(ana_id), json!("filters")));
    assert!(!serde_json::to_string(&first.events).unwrap().contains("ana-secret-filter"), "no value in the event log");
    let row = w.store.all::<SidebarPageEntry>().unwrap().into_iter().find(|e| e.kind == SidebarPageEntryKind::MemberStore).unwrap();
    assert_eq!((row.key.as_str(), row.member.as_ref(), row.storage_key()), ("filters", Some(&ana_id), format!("{ana_id}:filters")));

    // Bea's key of the same name is her own: the same index, no clash.
    assert_eq!(rev_of(&w.ok(bea.clone(), set("filters", json!({ "owner": "bea" }), Some(0)))), 1);
    assert_eq!(get(&w, &ana, Some("filters")).unwrap()["value"], json!({ "owner": "ana-secret-filter" }));
    assert_eq!(get(&w, &bea, Some("filters")).unwrap()["value"], json!({ "owner": "bea" }));
    assert_eq!(get(&w, &ana, Some("filters")).unwrap()["scope"], "member");
    // Compare-and-set per member and key.
    let stale = w.refused(ana.clone(), set("filters", json!(1), Some(0)));
    assert!(matches!(&stale, Rejected::Conflict { reason } if reason.contains("revision 1, not 0")), "{stale:?}");
    assert_eq!(rev_of(&w.ok(ana.clone(), set("filters", json!({ "owner": "ana-secret-filter", "open": true }), Some(1)))), 2);
    assert_eq!(get(&w, &bea, Some("filters")).unwrap()["entry_rev"], 1, "Bea's is untouched");
    // The same value again writes nothing; a removal says so.
    assert!(w.ok(ana.clone(), set("filters", json!({ "owner": "ana-secret-filter", "open": true }), None)).events.is_empty());

    // Never the View's shared store, nor its count.
    let shared = w.store.sidebar_page_store_get(&ana, &SidebarPageStoreGetArgs { page: id.clone(), key: Some("filters".into()), scope: SidebarPageStoreScope::Page, prefix: None, max_bytes: None }).unwrap();
    assert_eq!(shared["entry_rev"], 0, "{shared}");
    let read = w.store.sidebar_page_read(&worker, &SidebarPageReadArgs { page: Some(id.clone()), ..Default::default() }, 0).unwrap().0;
    assert_eq!(read["store_keys"], 0, "{read}");
    let diagnostics = w.store.sidebar_page_diagnostics(&ana, &id, 0).unwrap();
    for view in [&read, &diagnostics] {
        assert!(!view.to_string().contains("ana-secret-filter"), "{view}");
    }

    // An agent, the hub and the View as itself neither set nor read it.
    let as_page = Actor::Page { page: id.clone(), member: ana_id.clone() };
    assert!(matches!(w.refused(worker.clone(), set("filters", json!(2), None)), Rejected::NotAllowed { .. }));
    assert!(w.send(as_page.clone(), set("filters", json!(2), None)).is_err(), "the View as itself");
    for actor in [worker.clone(), as_page.clone()] {
        let refused = get(&w, &actor, Some("filters")).unwrap_err().to_string();
        assert!(!refused.contains("ana-secret-filter"), "{refused}");
        assert!(get(&w, &actor, None).is_err(), "{actor:?}");
    }
    assert!(w.hub(set("filters", json!(2), None)).is_err(), "the hub");
    assert_eq!(get(&w, &ana, Some("filters")).unwrap()["entry_rev"], 2, "nothing was written by any of them");
    assert!(get(&w, &Actor::Hub, Some("filters")).is_err());
    // A thread cannot even learn whether a View it may not see is there.
    let other = page_of(&w.ok(ana.clone(), Command::SidebarPageUpsert(publish(Some(&books), "ledger", 2)))).0;
    let theirs = Command::SidebarPageStoreSet(SidebarPageStoreSet { page: other.clone(), key: "k".into(), value: json!(1), expected_rev: None, scope: SidebarPageStoreScope::Member });
    assert!(matches!(w.refused(worker.clone(), theirs), Rejected::NotAllowed { .. }));

    // 500 keys for each member, apart from the shared store and each other.
    for n in 1..SIDEBAR_PAGE_MEMBER_KEYS_MOST {
        w.ok(ana.clone(), set(&format!("k{n:03}"), json!(n), None));
    }
    let full = w.refused(ana.clone(), set("one-more", json!(1), None));
    assert!(matches!(&full, Rejected::Invalid { reason } if reason.contains("500 keys")), "{full:?}");
    w.ok(ana.clone(), set("k001", json!("changed"), None));
    w.ok(bea.clone(), set("one-more", json!(1), None));
    w.ok(ana.clone(), Command::SidebarPageStoreSet(SidebarPageStoreSet { page: id.clone(), key: "shared".into(), value: json!(1), expected_rev: None, scope: SidebarPageStoreScope::Page }));
    // Every key, by key: a prefix, and a budget that stops before it is passed.
    let mine = get(&w, &ana, None).unwrap();
    assert_eq!(mine["keys"].as_array().unwrap().len(), SIDEBAR_PAGE_MEMBER_KEYS_MOST as usize);
    assert_eq!((mine["scope"].clone(), mine["truncated"].clone()), (json!("member"), json!(false)));
    let some = w.store.sidebar_page_store_get(&ana, &SidebarPageStoreGetArgs { page: id.clone(), key: None, scope: SidebarPageStoreScope::Member, prefix: Some("k00".into()), max_bytes: Some(20) }).unwrap();
    let keys: Vec<&str> = some["keys"].as_array().unwrap().iter().map(|k| k["key"].as_str().unwrap()).collect();
    // `k001` is `"changed"` (4 + 9 bytes), `k002` is `2` (4 + 1): 18, then `k003` passes 20.
    assert_eq!(keys, ["k001", "k002"], "{some}");
    assert_eq!((some["total_bytes"].clone(), some["truncated"].clone()), (json!(18), json!(true)));

    // A View's localStorage: 256 KiB for each member, its keys and values.
    let ls = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "notes", 3)))).0;
    let ls_set = |key: &str, value: serde_json::Value| Command::SidebarPageStoreSet(SidebarPageStoreSet { page: ls.clone(), key: key.into(), value, expected_rev: None, scope: SidebarPageStoreScope::Member });
    let chunk = 60 * 1024;
    for key in ["a", "b", "c", "d"] {
        w.ok(ana.clone(), ls_set(&format!("{SIDEBAR_PAGE_LS_PREFIX}{key}"), json!("x".repeat(chunk))));
    }
    let over = w.refused(ana.clone(), ls_set(&format!("{SIDEBAR_PAGE_LS_PREFIX}e"), json!("x".repeat(20 * 1024))));
    assert!(matches!(&over, Rejected::Invalid { reason } if reason.contains("256 KiB")), "{over:?}");
    // Counted with the write: a key made smaller, or one outside it, fits.
    w.ok(ana.clone(), ls_set(&format!("{SIDEBAR_PAGE_LS_PREFIX}a"), json!("small")));
    w.ok(ana.clone(), ls_set(&format!("{SIDEBAR_PAGE_LS_PREFIX}e"), json!("x".repeat(20 * 1024))));
    w.ok(ana.clone(), ls_set("not-local-storage", json!("x".repeat(chunk))));
    // Bea's is her own budget.
    for key in ["a", "b", "c", "d"] {
        w.ok(bea.clone(), ls_set(&format!("{SIDEBAR_PAGE_LS_PREFIX}{key}"), json!("y".repeat(chunk))));
    }
    // A snapshot within a budget, `__ls__:` keys alone.
    let snapshot = w.store.sidebar_page_store_get(&ana, &SidebarPageStoreGetArgs { page: ls.clone(), key: None, scope: SidebarPageStoreScope::Member, prefix: Some(SIDEBAR_PAGE_LS_PREFIX.into()), max_bytes: Some(u32::MAX) }).unwrap();
    let keys: Vec<&str> = snapshot["keys"].as_array().unwrap().iter().map(|k| k["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["__ls__:a", "__ls__:b", "__ls__:c", "__ls__:d", "__ls__:e"]);
    assert!(snapshot["total_bytes"].as_u64().unwrap() <= SIDEBAR_PAGE_LS_SNAPSHOT_BYTES_MOST as u64);

    // Moved: every member's keys go with it. Deleted: every one is gone.
    w.ok(ana.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { project: Some(books.clone()), ..meta(&id) }));
    let moved: Vec<SidebarPageEntry> = w.store.all::<SidebarPageEntry>().unwrap().into_iter().filter(|e| e.page == id).collect();
    assert!(moved.iter().any(|e| e.member.as_ref() == Some(&bea_id)));
    assert!(moved.iter().all(|e| e.project.as_ref() == Some(&books)), "every key moved");
    assert_eq!(get(&w, &ana, Some("filters")).unwrap()["entry_rev"], 2, "still read after the move");
    w.ok(ana.clone(), Command::SidebarPageDelete(SidebarPageOn { page: id.clone() }));
    assert!(w.store.all::<SidebarPageEntry>().unwrap().iter().all(|e| e.page != id), "no member's key is left behind");
    assert!(w.store.all::<SidebarPageEntry>().unwrap().iter().any(|e| e.page == ls && e.member.as_ref() == Some(&bea_id)), "another View's keys stay");
}

/// A member's `__ls__:` keys are the View's `window.localStorage` alone
/// (S5a fix round): a key of 1 to 120 characters, text values, and 500 of
/// them counted apart from the member's 500 other own keys; and a prefix is
/// read on the index's exact range, never a key beside it.
#[test]
fn a_members_local_storage_keys_are_reserved_counted_apart_and_read_by_exact_prefix() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = World::agent(&w.thread(Some(&launch), "Builds the board"));
    let ana = w.member();
    let id = page_of(&w.ok(worker, Command::SidebarPageUpsert(publish(Some(&launch), "caps", 1)))).0;
    let set = |key: &str, value: serde_json::Value| Command::SidebarPageStoreSet(SidebarPageStoreSet { page: id.clone(), key: key.into(), value, expected_rev: None, scope: SidebarPageStoreScope::Member });
    let ls = |key: &str| format!("{SIDEBAR_PAGE_LS_PREFIX}{key}");

    // Reserved: text values, keys of 1 to 120 characters; a removal always goes.
    for (key, value) in [(ls(""), json!("x")), (ls(&"k".repeat(121)), json!("x")), (ls("n"), json!(1)), (ls("o"), json!({ "a": 1 })), (ls("b"), json!(true))] {
        let refused = w.refused(ana.clone(), set(&key, value.clone()));
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("localStorage")), "{key} {value}: {refused:?}");
    }
    w.ok(ana.clone(), set(&ls(&"k".repeat(120)), json!("x")));
    w.ok(ana.clone(), set(&ls(&"k".repeat(120)), serde_json::Value::Null));
    w.ok(ana.clone(), set(&ls("never-there"), serde_json::Value::Null));
    // Outside `__ls__:`, any JSON, as before.
    w.ok(ana.clone(), set("__ls__", json!({ "any": 1 })));

    // Neighbours of the prefix under the index: `__ls__;`, `__ls_:`, the
    // last character there is.
    for key in [ls("a"), ls("\u{10FFFF}"), ls("z;"), "__ls__;x".into(), "__ls_:z".into(), "__ls__:".to_owned() + "\u{7F}x"] {
        let value = if key.starts_with(SIDEBAR_PAGE_LS_PREFIX) { json!("v") } else { json!(1) };
        if key.ends_with('\u{7F}') || key.contains('\u{7F}') {
            // A control character is never a key.
            assert!(matches!(w.refused(ana.clone(), set(&key, value)), Rejected::Invalid { .. }));
            continue;
        }
        w.ok(ana.clone(), set(&key, value));
    }
    let prefixed = |w: &World, prefix: &str| -> Vec<String> {
        let read = w.store.sidebar_page_store_get(&ana, &SidebarPageStoreGetArgs { page: id.clone(), key: None, scope: SidebarPageStoreScope::Member, prefix: Some(prefix.into()), max_bytes: None }).unwrap();
        read["keys"].as_array().unwrap().iter().map(|k| k["key"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(prefixed(&w, SIDEBAR_PAGE_LS_PREFIX), [ls("a"), ls("z;"), ls("\u{10FFFF}")]);
    assert_eq!(prefixed(&w, "__ls__"), ["__ls__".to_owned(), ls("a"), ls("z;"), ls("\u{10FFFF}"), "__ls__;x".into()]);
    assert_eq!(prefixed(&w, "__ls_:"), ["__ls_:z"]);
    assert_eq!(prefixed(&w, &ls("\u{10FFFF}")), [ls("\u{10FFFF}")]);
    // The View's shared store reads by prefix the same way.
    for key in ["ab", "ac", "b"] {
        w.ok(ana.clone(), Command::SidebarPageStoreSet(SidebarPageStoreSet { page: id.clone(), key: key.into(), value: json!(1), expected_rev: None, scope: SidebarPageStoreScope::Page }));
    }
    let shared = w.store.sidebar_page_store_get(&ana, &SidebarPageStoreGetArgs { page: id.clone(), key: None, scope: SidebarPageStoreScope::Page, prefix: Some("a".into()), max_bytes: None }).unwrap();
    let keys: Vec<&str> = shared["keys"].as_array().unwrap().iter().map(|k| k["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["ab", "ac"]);

    // 500 `__ls__:` keys and 500 others, each counted apart.
    let held_ls = prefixed(&w, SIDEBAR_PAGE_LS_PREFIX).len() as i64;
    for n in held_ls..SIDEBAR_PAGE_LS_KEYS_MOST {
        w.ok(ana.clone(), set(&ls(&format!("k{n:03}")), json!("1")));
    }
    let full = w.refused(ana.clone(), set(&ls("one-more"), json!("1")));
    assert!(matches!(&full, Rejected::Invalid { reason } if reason.contains("localStorage holds at most 500 keys")), "{full:?}");
    let all = w.store.sidebar_page_store_get(&ana, &SidebarPageStoreGetArgs { page: id.clone(), key: None, scope: SidebarPageStoreScope::Member, prefix: None, max_bytes: None }).unwrap();
    let others = all["keys"].as_array().unwrap().len() as i64 - SIDEBAR_PAGE_LS_KEYS_MOST;
    for n in others..SIDEBAR_PAGE_MEMBER_KEYS_MOST {
        w.ok(ana.clone(), set(&format!("own{n:03}"), json!(n)));
    }
    let full = w.refused(ana.clone(), set("own-one-more", json!(1)));
    assert!(matches!(&full, Rejected::Invalid { reason } if reason.contains("apart from its localStorage")), "{full:?}");
    // A key there already is still written, in each.
    w.ok(ana.clone(), set(&ls("a"), json!("changed")));
    w.ok(ana.clone(), set("__ls__", json!(2)));
}

// --- S2c: a View raises an Inbox ask as itself (`ask.raise`) ---------------

/// The words a View's ask says, after the line the bridge puts first.
const VIEW_WORDS: &str = "The release board found two flaky deploys this week. Yes retries both now, no leaves them for the next run.";

/// `[via view "Release board" v1] <words>`, as the bridge writes it.
fn via_view(words: &str) -> String {
    format!("[via view \"Release board\" v1] {words}")
}

/// A View's ask for `to` in every part it may ask: a choice, an approval,
/// words and a pick, with only inline blocks, `extra` laid over it.
fn view_ask(to: &MemberId, extra: serde_json::Value) -> Command {
    let mut ask = json!({
        "title": "Retry the flaky deploys?",
        "to": to,
        "context": via_view(VIEW_WORDS),
        "parts": [
            { "kind": "choice", "question": "Which deploys?", "options": [
                { "id": "both", "label": "Both", "consequence": "Retries both now", "blocks": [{ "kind": "meta", "items": [{ "label": "Failed", "value": "2" }] }] },
                { "id": "none", "label": "Neither", "consequence": "Leaves both for the next run" }
            ] },
            { "kind": "approve", "action": "Retry the deploy", "does": "Runs the deploy job again", "where": "Staging", "undo": "Roll back from the release page" },
            { "kind": "text", "question": "Anything the retry should skip?", "required": false },
            { "kind": "pick", "question": "Which regions?", "from": ["eu", "us"], "required": false }
        ],
        "blocks": [{ "kind": "quote", "text": "deploy failed: timeout" }, { "kind": "code", "text": "exit 124" }]
    });
    for (key, value) in extra.as_object().cloned().unwrap_or_default() {
        ask[key] = value;
    }
    Command::AskRaise(serde_json::from_value(ask).expect("an ask.raise"))
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask raised: {other:?}"),
    }
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let vault = w.project(name);
    let owner = w.member();
    let wall: CompartmentId = made(&w.ok(owner.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name} wall"), sealed: true })));
    w.ok(owner, Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(wall) }));
    vault
}

fn need_project(w: &World, ask: &AskId) -> Option<ProjectId> {
    use pill_record::RecordStore as _;
    w.store.needs(&w.owner).unwrap().into_iter().find(|n| &n.ask.id == ask).expect("in the member's Inbox").project
}

fn answer_yes(ask: &AskId, part: &str) -> Command {
    serde_json::from_value::<Command>(json!({ "name": "ask.answer", "args": { "ask": ask, "part": part, "value": { "kind": "yes" } } })).unwrap()
}

#[test]
fn a_view_raises_a_plain_ask_for_its_member_alone_in_its_own_project() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let (id, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&launch), "triage", 1))));
    let view = Actor::Page { page: id.clone(), member: w.owner.clone() };

    let ask = raised(&w.ok(view.clone(), view_ask(&w.owner, json!({}))));
    assert_eq!(ask.project.as_ref(), Some(&launch), "an ask of no item is its view's project's");
    assert!(matches!(&ask.raised.by, Actor::Page { page, member } if page == &id && member == &w.owner), "{:?}", ask.raised.by);
    assert_eq!(ask.from, AskFrom::Pill);
    assert_eq!(ask.to.as_ref(), Some(&w.owner), "for the member viewing it alone");
    assert_eq!((ask.for_hive.as_ref(), ask.via.as_ref(), ask.turn.as_ref(), ask.thread.as_ref()), (None, None, None, None));
    assert!(ask.brief.context.starts_with("[via view \"Release board\" v1] "), "{}", ask.brief.context);
    assert_eq!(ask.parts.iter().map(|p| p.spec.kind().as_str()).collect::<Vec<_>>(), ["choice", "approve", "text", "pick"]);
    assert_eq!(need_project(&w, &ask.id).as_ref(), Some(&launch));

    // The member answers it, and no thread is told: it names none.
    let queued_before: Vec<(ThreadId, usize)> = w.store.all::<Thread>().unwrap().into_iter().map(|t| (t.id, t.queued.len())).collect();
    let answered = w.ok(w.member(), answer_yes(&ask.id, "p2"));
    assert!(w.ask(&ask.id).parts[1].answer.is_some());
    let queued_after: Vec<(ThreadId, usize)> = w.store.all::<Thread>().unwrap().into_iter().map(|t| (t.id, t.queued.len())).collect();
    assert_eq!(queued_before, queued_after, "no thread is told of a view's ask's answer");
    assert!(events_of(&answered.events, EventKind::ThreadCreated).is_empty(), "no thread is opened for it");
}

#[test]
fn a_views_ask_names_no_thread_not_even_its_own_projects() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds the board");
    let (id, ..) = page_of(&w.ok(World::agent(&worker), Command::SidebarPageUpsert(publish(Some(&launch), "triage", 1))));
    let view = Actor::Page { page: id, member: w.owner.clone() };
    let hive = w.hive(&launch);
    for thread in [&worker, &hive] {
        let refused = w.refused(view.clone(), view_ask(&w.owner, json!({ "thread": thread })));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{thread}: {refused:?}");
    }
}

#[test]
fn a_sealed_projects_view_keeps_its_ask_inside_the_wall_wherever_the_view_goes() {
    let mut w = World::new();
    let vault = sealed_project(&mut w, "Client books");
    let open = w.project("Spring launch");
    let ship = w.outcome(&open, "Ship");
    let (id, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&vault), "books", 1))));
    let view = Actor::Page { page: id.clone(), member: w.owner.clone() };
    let ask = raised(&w.ok(view, view_ask(&w.owner, json!({ "item": null }))));
    assert_eq!(ask.project.as_ref(), Some(&vault), "never an ask of no project from behind a sealed wall");
    assert_eq!(need_project(&w, &ask.id).as_ref(), Some(&vault));
    // The view moved to Home: its ask stays where it was raised, once the
    // record re-files asks (any write of an item).
    w.ok(w.member(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { home: true, ..meta(&id) }));
    w.file(w.member(), item_under(&ship, "Anything"));
    assert_eq!(w.ask(&ask.id).project.as_ref(), Some(&vault), "kept behind the wall");
    assert_eq!(need_project(&w, &ask.id).as_ref(), Some(&vault));

    // A Home view's ask stays of no project when the view moves into one.
    let (home, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(None, "everything", 2))));
    let home_view = Actor::Page { page: home.clone(), member: w.owner.clone() };
    let unscoped = raised(&w.ok(home_view, view_ask(&w.owner, json!({ "title": "Home ask" }))));
    assert_eq!(unscoped.project, None);
    w.ok(w.member(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { project: Some(open.clone()), ..meta(&home) }));
    w.file(w.member(), item_under(&ship, "Anything else"));
    assert_eq!(w.ask(&unscoped.id).project, None);
    assert_eq!(need_project(&w, &unscoped.id), None);
}

#[test]
fn a_deleted_view_withdraws_its_open_asks_where_they_were_raised() {
    let mut w = World::new();
    let vault = sealed_project(&mut w, "Client books");
    let (id, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&vault), "books", 1))));
    let view = Actor::Page { page: id.clone(), member: w.owner.clone() };
    let ask = raised(&w.ok(view, view_ask(&w.owner, json!({})))).id;
    w.ok(w.member(), Command::SidebarPageDelete(SidebarPageOn { page: id }));
    let gone = w.ask(&ask);
    assert_eq!(gone.state, AskState::Withdrawn, "nobody is left to read its answer");
    assert_eq!(gone.project.as_ref(), Some(&vault));
}

#[test]
fn a_home_view_asks_outside_projects_and_of_items_its_work_sees_alone() {
    let (mut w, path) = on_disk("view-ask-home");
    let open = w.project("Spring launch");
    let vault = sealed_project(&mut w, "Client books");
    let ship = w.outcome(&open, "Ship");
    let hidden = w.outcome(&vault, "Close the year");
    let (our_item, _) = w.file(w.member(), item_under(&ship, "Retry deploys"));
    let (their_item, _) = w.file(w.member(), item_under(&hidden, "Reconcile"));
    // An item of no project: owed by a thread of work outside projects.
    let errands = w.thread(None, "Errands");
    let (loose, _) = w.file(w.member(), ItemFile { outcome: None, thread: Some(errands), ..item_under(&ship, "Loose") });
    // An item of the open project a contact's conversation owes.
    let contact = w.thread(None, "Maya on iMessage");
    rewrite_thread(&w, &path, &contact, |row| row.assistant = Some(session("Maya")));
    let (owed, _) = w.file(w.member(), item_under(&ship, "Maya's errand"));
    {
        let mut row = w.item(&owed);
        row.thread = Some(contact.clone());
        rusqlite::Connection::open(&path).unwrap().execute("UPDATE r_item SET body = ?1 WHERE id = ?2", rusqlite::params![serde_json::to_string(&row).unwrap(), owed.as_str()]).unwrap();
    }
    // An item of the open project a thread behind the sealed wall owes.
    let books = w.thread(Some(&vault), "Books");
    let (straddling, _) = w.file(w.member(), item_under(&ship, "Cross the wall"));
    {
        let mut row = w.item(&straddling);
        row.thread = Some(books.clone());
        rusqlite::Connection::open(&path).unwrap().execute("UPDATE r_item SET body = ?1 WHERE id = ?2", rusqlite::params![serde_json::to_string(&row).unwrap(), straddling.as_str()]).unwrap();
    }

    let (home, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(None, "everything", 1))));
    let view = Actor::Page { page: home, member: w.owner.clone() };
    let unscoped = raised(&w.ok(view.clone(), view_ask(&w.owner, json!({}))));
    assert_eq!(unscoped.project, None);
    let on_item = raised(&w.ok(view.clone(), view_ask(&w.owner, json!({ "item": our_item, "title": "About the item" }))));
    assert_eq!(on_item.project.as_ref(), Some(&open));
    for item in [&their_item, &loose, &owed, &straddling] {
        assert!(not_found(&w.refused(view.clone(), view_ask(&w.owner, json!({ "item": item, "title": "Across" }))), RowKind::Item), "{item}");
    }
}

#[test]
fn a_project_view_never_asks_about_another_projects_items() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let other = w.project("Other");
    let ship = w.outcome(&launch, "Ship");
    let elsewhere = w.outcome(&other, "Elsewhere");
    let (ours, _) = w.file(w.member(), item_under(&ship, "Ours"));
    let (theirs, _) = w.file(w.member(), item_under(&elsewhere, "Theirs"));
    let (id, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&launch), "triage", 1))));
    let view = Actor::Page { page: id, member: w.owner.clone() };
    let mine = raised(&w.ok(view.clone(), view_ask(&w.owner, json!({ "item": ours }))));
    assert_eq!(mine.project.as_ref(), Some(&launch));
    assert!(not_found(&w.refused(view, view_ask(&w.owner, json!({ "item": theirs }))), RowKind::Item));
}

#[test]
fn a_view_asks_only_plain_parts_with_inline_blocks_and_says_where_from() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let (id, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&launch), "triage", 1))));
    let view = Actor::Page { page: id, member: w.owner.clone() };
    let bea: MemberId = "mem_01JD00000000000000000000BE".parse().unwrap();
    let invalid = |rejected: &Rejected| matches!(rejected, Rejected::Invalid { .. });

    // Every part a view may not ask.
    for kind in ["draft", "spend", "private", "secret", "sign_off", "change", "connect", "page", "file", "computer_use"] {
        let refused = w.refused(view.clone(), view_ask(&w.owner, json!({ "parts": [{ "kind": kind }] })));
        assert!(invalid(&refused), "{kind}: {refused:?}");
    }
    // Nor a chosen id, a gate, a blocking ask, a part on a thing, an
    // attachment, or anyone but the member viewing it (nor everyone).
    for extra in [
        json!({ "id": "ask_01JD0000000000000000000001" }),
        json!({ "gate": "deploy" }),
        json!({ "gates": ["outside"] }),
        json!({ "blocking": true }),
        json!({ "to": bea }),
        json!({ "to": null }),
        json!({ "attachments": [{ "kind": "link", "at": "https://example.com", "title": "x" }] }),
        json!({ "attachments": [{ "kind": "page", "page": "pag_01JD0000000000000000000001" }] }),
        json!({ "attachments": [{ "kind": "file", "at": "/etc/passwd" }] }),
        json!({ "parts": [{ "kind": "text", "question": "Why?", "on": { "thing": "thg_01JD0000000000000000000001" } }] }),
    ] {
        let refused = w.refused(view.clone(), view_ask(&w.owner, extra.clone()));
        assert!(invalid(&refused), "{extra}: {refused:?}");
    }
    // Nor a block naming a page, a file, a picture, a diff, a comparison or
    // HTML, wherever it is shown: on the ask, a part or an option.
    let page_block = json!({ "kind": "page", "page": "pag_01JD0000000000000000000001" });
    let media_block = json!({ "kind": "media", "src": "/etc/hosts" });
    let html_block = json!({ "kind": "html_view", "path": "/tmp/x.html" });
    let code_of_a_file = json!({ "kind": "code", "path": "/etc/hosts", "text": "x" });
    for (block, at) in [(&page_block, "ask"), (&media_block, "ask"), (&html_block, "ask"), (&code_of_a_file, "ask"), (&page_block, "part"), (&page_block, "option")] {
        let extra = match at {
            "ask" => json!({ "blocks": [block] }),
            "part" => json!({ "parts": [{ "kind": "text", "question": "Why?", "blocks": [block] }] }),
            _ => json!({ "parts": [{ "kind": "choice", "question": "Which?", "options": [
                { "id": "a", "label": "A", "consequence": "Does A", "blocks": [block] },
                { "id": "b", "label": "B", "consequence": "Does B" }
            ] }] }),
        };
        let refused = w.refused(view.clone(), view_ask(&w.owner, extra));
        assert!(invalid(&refused), "{block} on the {at}: {refused:?}");
    }
    // Its context says which view raised it, then its own words, read cold.
    for context in [json!(VIEW_WORDS), json!(via_view("")), json!(via_view("ok")), json!(via_view("see thread")), json!("[via view \"Another\" v1] The release board found two flaky deploys this week."), json!(null)] {
        let refused = w.refused(view.clone(), view_ask(&w.owner, json!({ "context": context })));
        assert!(invalid(&refused), "{context}: {refused:?}");
    }
}

#[test]
fn a_view_keeps_a_few_asks_open_and_never_the_same_one_twice() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let (id, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&launch), "triage", 1))));
    let view = Actor::Page { page: id, member: w.owner.clone() };
    let conflict = |rejected: &Rejected| matches!(rejected, Rejected::Conflict { .. });
    let titled = |n: usize| json!({ "title": format!("Retry deploy {n}?") });

    let first = raised(&w.ok(view.clone(), view_ask(&w.owner, titled(1)))).id;
    // The same ask again, while it is open: refused.
    let again = w.refused(view.clone(), view_ask(&w.owner, titled(1)));
    assert!(conflict(&again), "{again:?}");
    let second = raised(&w.ok(view.clone(), view_ask(&w.owner, titled(2)))).id;
    raised(&w.ok(view.clone(), view_ask(&w.owner, titled(3))));
    // A fourth while three are open: refused.
    assert_eq!(SIDEBAR_PAGE_OPEN_ASKS_MOST, 3);
    let fourth = w.refused(view.clone(), view_ask(&w.owner, titled(4)));
    assert!(conflict(&fourth), "{fourth:?}");
    // One answered frees a slot; so does one withdrawn.
    for part in ["p1", "p2"] {
        let value = if part == "p1" { json!({ "kind": "chosen", "options": ["both"] }) } else { json!({ "kind": "yes" }) };
        w.ok(w.member(), serde_json::from_value::<Command>(json!({ "name": "ask.answer", "args": { "ask": first, "part": part, "value": value } })).unwrap());
    }
    assert_ne!(w.ask(&first).state, AskState::Open, "answered");
    raised(&w.ok(view.clone(), view_ask(&w.owner, titled(4))));
    assert!(conflict(&w.refused(view.clone(), view_ask(&w.owner, titled(5)))));
    w.ok(w.member(), serde_json::from_value::<Command>(json!({ "name": "ask.withdraw", "args": { "ask": second } })).unwrap());
    let fifth = raised(&w.ok(view.clone(), view_ask(&w.owner, titled(5)))).id;
    // The one answered is no longer open, so it is no duplicate: refused
    // here only for the cap, still three open.
    let capped = w.refused(view.clone(), view_ask(&w.owner, titled(1)));
    assert!(matches!(&capped, Rejected::Conflict { reason } if reason.contains("at most")), "still three open: {capped:?}");
    // Under the cap again, the answered one is asked again, and is then a
    // duplicate while it is open.
    w.ok(w.member(), serde_json::from_value::<Command>(json!({ "name": "ask.withdraw", "args": { "ask": fifth } })).unwrap());
    let asked_again = raised(&w.ok(view.clone(), view_ask(&w.owner, titled(1))));
    assert_ne!(asked_again.id, first, "a new ask, not the answered one");
    assert_eq!(asked_again.state, AskState::Open);
    let twice = w.refused(view, view_ask(&w.owner, titled(1)));
    assert!(matches!(&twice, Rejected::Conflict { reason } if reason.contains("same ask open")), "{twice:?}");
}

/// The cap and the duplicate check are each member's own: one member's open
/// asks never hold up or collide with another's viewing the same view. A
/// deleted view withdraws every member's open asks.
#[test]
fn a_views_open_asks_are_capped_and_deduplicated_for_each_member_apart() {
    let (mut w, path) = on_disk("view-ask-members");
    let bea: MemberId = IdGen::new().id(2);
    another_member(&path, &bea);
    let launch = w.project("Spring launch");
    let (id, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&launch), "triage", 1))));
    let ana = w.owner.clone();
    assert_ne!(ana, bea);
    let ana_view = Actor::Page { page: id.clone(), member: ana.clone() };
    let bea_view = Actor::Page { page: id.clone(), member: bea.clone() };
    let titled = |n: usize| json!({ "title": format!("Retry deploy {n}?") });
    let refused_for = |rejected: &Rejected, why: &str| matches!(rejected, Rejected::Conflict { reason } if reason.contains(why));

    // Ana fills her three, and is refused a duplicate and a fourth.
    let mut raised_ids = Vec::new();
    for n in 1..=3 {
        raised_ids.push(raised(&w.ok(ana_view.clone(), view_ask(&ana, titled(n)))).id);
    }
    assert!(refused_for(&w.refused(ana_view.clone(), view_ask(&ana, titled(1))), "same ask open"));
    assert!(refused_for(&w.refused(ana_view.clone(), view_ask(&ana, titled(4))), "at most"));

    // Bea asks the very same three: neither a duplicate of Ana's, nor held
    // up by Ana's cap.
    for n in 1..=3 {
        let ask = raised(&w.ok(bea_view.clone(), view_ask(&bea, titled(n))));
        assert_eq!(ask.to.as_ref(), Some(&bea));
        raised_ids.push(ask.id);
    }
    // And then her own duplicate and her own cap hold.
    assert!(refused_for(&w.refused(bea_view.clone(), view_ask(&bea, titled(2))), "same ask open"));
    assert!(refused_for(&w.refused(bea_view.clone(), view_ask(&bea, titled(4))), "at most"));
    // Neither member's view raises an ask for the other.
    assert!(matches!(w.refused(ana_view, view_ask(&bea, titled(9))), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(bea_view, view_ask(&ana, titled(9))), Rejected::Invalid { .. }));

    // Deleted, the view withdraws all six, both members' alike.
    w.ok(w.member(), Command::SidebarPageDelete(SidebarPageOn { page: id }));
    for ask in &raised_ids {
        assert_eq!(w.ask(ask).state, AskState::Withdrawn, "{ask}");
    }
}

/// The wall of the thread that owes an item is decided by its lineage, as
/// the bridge's sight decides it (`sees_thread`): a root of no project is
/// outside every sealed wall, so a sealed project's view never asks about an
/// item it owes (told it is not there), while an open project's view and
/// Home's may; a helper of no project under a sealed project's thread is
/// behind that wall, so the sealed view may ask about its item, and an open
/// project's view and Home's are told it is not there.
#[test]
fn a_views_ask_item_owner_is_walled_by_its_lineage() {
    let (mut w, path) = on_disk("view-ask-no-project-owner");
    let vault = sealed_project(&mut w, "Client books");
    let open = w.project("Spring launch");
    let close = w.outcome(&vault, "Close the year");
    let ship = w.outcome(&open, "Ship");
    // A root of no project, and a helper of no project under the vault's.
    let errands = w.thread(None, "Errands");
    let books = w.thread(Some(&vault), "Books");
    let helper = w.thread(None, "Books helper");
    rewrite_thread(&w, &path, &helper, |row| row.parent = Some(ThreadParent { thread: books.clone(), parent_as: ParentAs::Helper }));
    assert_eq!(w.store.find::<Thread>(helper.as_str()).unwrap().unwrap().project, None);
    let owed_by = |w: &mut World, outcome: &OutcomeId, owner: &ThreadId, title: &str| {
        let (item, _) = w.file(w.member(), item_under(outcome, title));
        let mut row = w.item(&item);
        row.thread = Some(owner.clone());
        rusqlite::Connection::open(&path).unwrap().execute("UPDATE r_item SET body = ?1 WHERE id = ?2", rusqlite::params![serde_json::to_string(&row).unwrap(), item.as_str()]).unwrap();
        item
    };
    let behind_the_wall = owed_by(&mut w, &close, &errands, "Reconcile");
    let out_in_the_open = owed_by(&mut w, &ship, &errands, "Retry deploys");
    let helpers_vault_item = owed_by(&mut w, &close, &helper, "Helper reconciles");
    let helpers_open_item = owed_by(&mut w, &ship, &helper, "Helper retries");
    assert_eq!(w.item(&behind_the_wall).project.as_ref(), Some(&vault));
    assert_eq!(w.item(&behind_the_wall).thread.as_ref(), Some(&errands));
    assert_eq!(w.store.find::<Thread>(errands.as_str()).unwrap().unwrap().project, None);

    let ana = w.owner.clone();
    let (sealed, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&vault), "books", 1))));
    let (opened, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&open), "triage", 2))));
    let (home, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(None, "everything", 3))));
    let view = |page: &SidebarPageId| Actor::Page { page: page.clone(), member: ana.clone() };
    let not_there = |item: &ItemId| Rejected::not_found(RowRef::new(RowKind::Item, item.to_string()));
    let about = |item: &ItemId, title: &str| view_ask(&ana, json!({ "item": item, "title": title }));

    // A root of no project: outside the sealed wall, told as not there.
    assert_eq!(w.refused(view(&sealed), about(&behind_the_wall, "Root's")), not_there(&behind_the_wall), "told as one that is not there");
    // An item of its own project no thread owes is still its to ask about.
    let (own, _) = w.file(w.member(), item_under(&close, "Unowed"));
    let mine = raised(&w.ok(view(&sealed), about(&own, "About ours")));
    assert_eq!(mine.project.as_ref(), Some(&vault));
    // The open project's view, and Home's, are walled by no compartment.
    let asked = raised(&w.ok(view(&opened), about(&out_in_the_open, "Root's")));
    assert_eq!(asked.project.as_ref(), Some(&open));
    let from_home = raised(&w.ok(view(&home), about(&out_in_the_open, "Root's from Home")));
    assert_eq!(from_home.project.as_ref(), Some(&open));

    // The helper of no project under the vault's thread is behind its wall.
    let helpers = raised(&w.ok(view(&sealed), about(&helpers_vault_item, "Helper's")));
    assert_eq!(helpers.project.as_ref(), Some(&vault));
    assert_eq!(w.refused(view(&opened), about(&helpers_open_item, "Helper's")), not_there(&helpers_open_item));
    assert_eq!(w.refused(view(&home), about(&helpers_open_item, "Helper's from Home")), not_there(&helpers_open_item));
}

/// An item whose owing thread is gone from the record is held by its own
/// project's wall alone: asked about from inside it, refused across it.
#[test]
fn an_item_whose_owing_thread_is_gone_is_held_by_its_own_projects_wall() {
    let (mut w, path) = on_disk("view-ask-gone-owner");
    let vault = sealed_project(&mut w, "Client books");
    let open = w.project("Spring launch");
    let close = w.outcome(&vault, "Close the year");
    let ship = w.outcome(&open, "Ship");
    let books = w.thread(Some(&vault), "Books");
    let launcher = w.thread(Some(&open), "Launcher");
    let keeper = w.thread(Some(&vault), "Keeper");
    let owed_by = |w: &mut World, outcome: &OutcomeId, owner: &ThreadId, title: &str| {
        let (item, _) = w.file(w.member(), item_under(outcome, title));
        let mut row = w.item(&item);
        row.thread = Some(owner.clone());
        rusqlite::Connection::open(&path).unwrap().execute("UPDATE r_item SET body = ?1 WHERE id = ?2", rusqlite::params![serde_json::to_string(&row).unwrap(), item.as_str()]).unwrap();
        item
    };
    let vault_item = owed_by(&mut w, &close, &books, "Reconcile");
    let open_item = owed_by(&mut w, &ship, &launcher, "Retry deploys");
    // An open project's item a sealed thread owes: across the wall while
    // that thread is there.
    let straddling = owed_by(&mut w, &ship, &keeper, "Cross the wall");
    let (opened, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&open), "triage", 2))));
    let ana = w.owner.clone();
    let open_view = Actor::Page { page: opened.clone(), member: ana.clone() };
    let refused = w.refused(open_view.clone(), view_ask(&ana, json!({ "item": straddling, "title": "Straddling" })));
    assert_eq!(refused, Rejected::not_found(RowRef::new(RowKind::Item, straddling.to_string())), "behind the keeper's wall");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        for gone in [&books, &launcher, &keeper] {
            assert_eq!(conn.execute("DELETE FROM r_thread WHERE id = ?1", [gone.as_str()]).unwrap(), 1);
        }
    }
    assert!(w.store.find::<Thread>(books.as_str()).unwrap().is_none());
    assert_eq!(w.item(&vault_item).thread.as_ref(), Some(&books), "still names its owner");

    let (sealed, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&vault), "books", 1))));
    let (home, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(None, "everything", 3))));
    let view = |page: &SidebarPageId| Actor::Page { page: page.clone(), member: ana.clone() };
    let not_there = |item: &ItemId| Rejected::not_found(RowRef::new(RowKind::Item, item.to_string()));

    // Inside its own project's wall: asked about.
    let in_vault = raised(&w.ok(view(&sealed), view_ask(&w.owner, json!({ "item": vault_item }))));
    assert_eq!(in_vault.project.as_ref(), Some(&vault));
    let in_open = raised(&w.ok(view(&opened), view_ask(&w.owner, json!({ "item": open_item }))));
    assert_eq!(in_open.project.as_ref(), Some(&open));
    let from_home = raised(&w.ok(view(&home), view_ask(&w.owner, json!({ "item": open_item, "title": "From Home" }))));
    assert_eq!(from_home.project.as_ref(), Some(&open));
    // Across it: not there.
    assert_eq!(w.refused(view(&sealed), view_ask(&w.owner, json!({ "item": open_item, "title": "Across" }))), not_there(&open_item));
    assert_eq!(w.refused(view(&opened), view_ask(&w.owner, json!({ "item": vault_item, "title": "Across" }))), not_there(&vault_item));
    assert_eq!(w.refused(view(&home), view_ask(&w.owner, json!({ "item": vault_item, "title": "Across" }))), not_there(&vault_item));
    // Its sealed owner gone, the straddling item is held by its own open
    // project's wall alone: asked about from inside it.
    let now_held = raised(&w.ok(open_view, view_ask(&ana, json!({ "item": straddling, "title": "Straddling" }))));
    assert_eq!(now_held.project.as_ref(), Some(&open));
}

#[test]
fn a_view_raises_an_ask_and_does_nothing_else_with_asks() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let (id, ..) = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(Some(&launch), "triage", 1))));
    let view = Actor::Page { page: id, member: w.owner.clone() };
    let ask = raised(&w.ok(view.clone(), view_ask(&w.owner, json!({})))).id;
    for (name, args) in [
        ("ask.answer", json!({ "ask": ask, "part": "p2", "value": { "kind": "yes" } })),
        ("ask.answer_many", json!({ "answers": [{ "ask": ask, "part": "p2", "value": { "kind": "yes" } }] })),
        ("ask.take_back", json!({ "ask": ask, "part": "p2" })),
        ("ask.withdraw", json!({ "ask": ask, "note": "never mind" })),
        ("ask.update", json!({ "ask": ask, "reason": "clearer", "title": "Retry?" })),
        ("ask.combine", json!({ "ask": ask, "text": "one message" })),
        ("ask.edit", json!({ "ask": ask, "part": "p1", "messages": ["m"] })),
        ("ask.split", json!({ "ask": ask })),
        ("ask.escalate", json!({ "ask": ask, "note": "for you" })),
    ] {
        let command = serde_json::from_value::<Command>(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        let refused = w.refused(view.clone(), command);
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{name}: {refused:?}");
    }
    assert_eq!(w.ask(&ask).state, AskState::Open, "nothing a view did changed it");
}

// ---- S7: pinned deliverables ----

fn artifact() -> DeliverableSource {
    DeliverableSource::Artifact { attachment: AttachmentId::from_ulid(ulid::Ulid::new()) }
}

const SHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

fn deliverable_by(w: &mut World, actor: Actor, project: Option<&ProjectId>, name: &str, media_type: &str) -> DeliverableId {
    let register = DeliverableRegister { project: project.cloned(), name: Some(name.into()), media_type: Some(media_type.into()), source: Some(artifact()), ..Default::default() };
    match &w.ok(actor, Command::DeliverableRegister(register)).output {
        Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable, .. } } => deliverable.clone(),
        other => panic!("not a registration: {other:?}"),
    }
}

fn deliverable(w: &mut World, project: Option<&ProjectId>, name: &str, media_type: &str) -> DeliverableId {
    let member = w.member();
    deliverable_by(w, member, project, name, media_type)
}

/// A pin of `deliverable` on a project's sidebar (Home's when none).
fn pin(project: Option<&ProjectId>, deliverable: &DeliverableId) -> SidebarPageUpsert {
    SidebarPageUpsert { project: project.cloned(), home: project.is_none(), deliverable: Some(deliverable.clone()), ..Default::default() }
}

fn says(rejected: &Rejected, words: &str) -> bool {
    matches!(rejected, Rejected::Invalid { reason } if reason.contains(words))
}

fn listed_rows(w: &World, actor: &Actor, args: SidebarPageListArgs) -> Vec<serde_json::Value> {
    w.store.sidebar_page_list(actor, &args).unwrap()["pages"].as_array().unwrap().clone()
}

fn read_of(w: &World, actor: &Actor, page: &SidebarPageId) -> Result<serde_json::Value, pill_record::StoreError> {
    w.store.sidebar_page_read(actor, &SidebarPageReadArgs { page: Some(page.clone()), ..Default::default() }, w.now).map(|(view, ..)| view)
}

fn unseen(read: Result<serde_json::Value, pill_record::StoreError>) -> bool {
    matches!(read, Err(pill_record::StoreError::Refused(ref r)) if not_found(r, RowKind::SidebarPage))
}

#[test]
fn a_deliverable_is_pinned_with_its_defaults_once_per_sidebar_and_stays_a_pin() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let worker = World::agent(&w.thread(Some(&launch), "Builds the forecast"));
    let forecast = deliverable(&mut w, Some(&launch), "Q3 forecast.xlsx", SHEET);

    // Pinned by an agent: no bundle, actions or versions; its label, slug
    // and icon from the deliverable.
    let (pinned, version, created) = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &forecast))));
    assert!(created);
    assert_eq!(version, 1);
    let row = page(&w, &pinned);
    assert_eq!(row.deliverable.as_ref(), Some(&forecast));
    assert_eq!((row.title.as_str(), row.slug.as_str(), row.icon.as_str()), ("Q3 forecast", "q3-forecast", "table"));
    assert_eq!((row.status, row.ever_pinned, row.project.as_ref()), (SidebarPageStatus::Pinned, true, Some(&launch)));
    assert!(row.bundle_sha256.is_empty() && row.kit_version == 0 && row.actions.is_empty() && row.versions.is_empty() && row.last_good_version.is_none());
    assert!(row.created_by_thread.is_some());

    // Pinned again on that sidebar: the same pin, nothing new; a chosen id
    // for it says it exists.
    let (again, _, created) = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &forecast))));
    assert_eq!((again, created), (pinned.clone(), false));
    let chosen = w.refused(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { id: Some("spg_01M9A5T4XQ0S44Q5BAK8ENDVZC".parse().unwrap()), ..pin(Some(&launch), &forecast) }));
    assert!(matches!(chosen, Rejected::Exists { .. }), "{chosen:?}");

    // Another of the same label: the next free slug, and its own icon.
    let pdf = deliverable(&mut w, Some(&launch), "Q3 forecast.pdf", "application/pdf");
    let (second, ..) = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &pdf))));
    assert_eq!((page(&w, &second).slug.as_str(), page(&w, &second).icon.as_str()), ("q3-forecast-2", "file-text"));
    // What is said is kept; an agent's label is held to the sidebar's.
    let deck = deliverable(&mut w, Some(&launch), "Roadmap deck", "application/vnd.openxmlformats-officedocument.presentationml.presentation");
    let long = w.refused(worker.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { title: Some("Roadmap Dashboard".into()), ..pin(Some(&launch), &deck) }));
    assert!(says(&long, "Dashboard"), "{long:?}");
    let said = SidebarPageUpsert { title: Some("Roadmap".into()), slug: Some("roadmap".into()), icon: Some("compass".into()), ..pin(Some(&launch), &deck) };
    let (roadmap, ..) = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(said)));
    assert_eq!((page(&w, &roadmap).title.as_str(), page(&w, &roadmap).slug.as_str(), page(&w, &roadmap).icon.as_str()), ("Roadmap", "roadmap", "compass"));
    let taken = w.refused(worker.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { slug: Some("roadmap".into()), ..pin(Some(&launch), &pdf) }));
    assert!(says(&taken, "change a page's slug"), "{taken:?}");

    // Never a bundle or actions with a pin, never one onto it, never an
    // HTML View turned into a pin, never a pin retargeted.
    let (view, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "release-board", 1))));
    for bad in [
        SidebarPageUpsert { bundle_sha256: blob(5), ..pin(Some(&launch), &forecast) },
        SidebarPageUpsert { html: Some("<main></main>".into()), ..pin(Some(&launch), &forecast) },
        SidebarPageUpsert { actions: Some(vec![SidebarPageAction { name: "x".into(), script_sha256: blob(6), ..Default::default() }]), ..pin(Some(&launch), &forecast) },
        SidebarPageUpsert { page: Some(pinned.clone()), bundle_sha256: blob(7), project: None, home: false, ..Default::default() },
        publish(Some(&launch), "q3-forecast", 8),
    ] {
        assert!(says(&w.refused(member.clone(), Command::SidebarPageUpsert(bad.clone())), "carries no `html` or `actions`"), "{bad:?}");
    }
    let turned = w.refused(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(view.clone()), project: None, home: false, ..pin(None, &forecast) }));
    assert!(says(&turned, "never becomes a pinned deliverable"), "{turned:?}");
    let retarget = w.refused(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(pinned.clone()), project: None, home: false, ..pin(None, &pdf) }));
    assert!(says(&retarget, "never changes"), "{retarget:?}");
    assert_eq!(page(&w, &pinned).deliverable.as_ref(), Some(&forecast));
    // Renamed as a pin, by the member.
    w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { title: Some("Forecast".into()), ..pin(Some(&launch), &forecast) }));
    assert_eq!(page(&w, &pinned).title, "Forecast");

    // A list names each one's deliverable (none for an HTML View).
    let rows = listed_rows(&w, &worker, SidebarPageListArgs::default());
    let of = |slug: &str| rows.iter().find(|r| r["slug"] == slug).unwrap_or_else(|| panic!("{slug}: {rows:?}"))["deliverable"].clone();
    assert_eq!(of("q3-forecast"), json!(forecast));
    assert_eq!(of("release-board"), serde_json::Value::Null);

    // Pinned on Home too (an open project's deliverable may sit there);
    // moved onto a sidebar that pins it already, refused.
    let (on_home, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin(None, &forecast))));
    assert_ne!(on_home, pinned);
    let moved = w.refused(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { project: Some(launch.clone()), ..meta(&on_home) }));
    assert!(says(&moved, "already pinned on that sidebar"), "{moved:?}");
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: pinned.clone() }));
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { project: Some(launch.clone()), ..meta(&on_home) }));
    assert_eq!(page(&w, &on_home).project.as_ref(), Some(&launch));

    // Suggested by an agent: a draft until the member pins it, whatever
    // the agent does after; the member pinning it again puts it on.
    let brief = deliverable(&mut w, Some(&launch), "Launch brief.md", "text/markdown");
    let (draft, ..) = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { status: Some(SidebarPageStatus::Draft), ..pin(Some(&launch), &brief) })));
    assert_eq!((page(&w, &draft).status, page(&w, &draft).ever_pinned), (SidebarPageStatus::Draft, false));
    let self_pin = w.refused(worker.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { status: Some(SidebarPageStatus::Pinned), ..pin(Some(&launch), &brief) }));
    assert!(says(&self_pin, "when the member pins it"), "{self_pin:?}");
    assert!(says(&w.refused(worker.clone(), Command::SidebarPageUnarchive(SidebarPageOn { page: draft.clone() })), "when the member pins it"));
    w.ok(worker.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &brief)));
    assert_eq!(page(&w, &draft).status, SidebarPageStatus::Draft, "an agent pinning it again changes nothing");
    w.ok(member.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &brief)));
    assert_eq!((page(&w, &draft).status, page(&w, &draft).ever_pinned), (SidebarPageStatus::Pinned, true));
    // Hidden, and pinned again by the member: back on the sidebar.
    w.ok(member.clone(), Command::SidebarPageArchive(SidebarPageOn { page: draft.clone() }));
    w.ok(member.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &brief)));
    assert_eq!(page(&w, &draft).status, SidebarPageStatus::Pinned);
}

#[test]
fn a_pin_is_seen_only_by_who_sees_its_deliverable_and_never_crosses_a_sealed_wall() {
    let mut w = World::new();
    let open = w.project("Spring launch");
    let other = w.project("Autumn launch");
    let vaulted = w.project("Client books");
    let member = w.member();
    let vault: CompartmentId = made(&w.ok(member.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })));
    w.ok(member.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vaulted.clone(), compartment: Some(vault) }));
    let home = World::agent(&w.thread(None, "Weekend plans"));
    let here = World::agent(&w.thread(Some(&open), "Spring work"));
    let there = World::agent(&w.thread(Some(&other), "Autumn work"));
    let inside = World::agent(&w.thread(Some(&vaulted), "Client work"));

    // The owner's own (the member's, outside projects) and work's own.
    let taxes = deliverable(&mut w, None, "Tax return.pdf", "application/pdf");
    let garden = deliverable_by(&mut w, home.clone(), None, "Garden plan.pdf", "application/pdf");
    assert_eq!(w.store.find::<Deliverable>(taxes.as_str()).unwrap().unwrap().scope, DeliverableScope::Owner);
    let (taxes_pin, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin(None, &taxes))));
    let (garden_pin, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin(None, &garden))));
    // Work outside projects sees its own pin, never the owner's: not
    // listed, not read, not written, not pinned again.
    // Every pin on Home gets a slug its name never shows through, work's
    // own outside projects too.
    let garden_slug = page(&w, &garden_pin).slug;
    assert_eq!(garden_slug, format!("del-{}", garden.as_str().trim_start_matches("del_").to_ascii_lowercase()));
    assert_eq!(listed(&w, &home, SidebarPageListArgs { home: true, ..Default::default() }), vec![garden_slug.clone()]);
    assert!(unseen(read_of(&w, &home, &taxes_pin)));
    assert!(read_of(&w, &home, &garden_pin).is_ok());
    // An open project's thread, which never sees work's own outside
    // projects, finds the name-made slug free: a guess tells nothing.
    assert!(unseen(read_of(&w, &here, &garden_pin)));
    let (probe, ..) = page_of(&w.ok(here.clone(), Command::SidebarPageUpsert(publish(None, "garden-plan", 4))));
    assert_eq!(page(&w, &probe).slug, "garden-plan");
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: probe }));
    // The owner's own pin's slug never comes from its name.
    let taxes_slug = page(&w, &taxes_pin).slug;
    assert_eq!(taxes_slug, format!("del-{}", taxes.as_str().trim_start_matches("del_").to_ascii_lowercase()));
    let by_slug = w.store.sidebar_page_read(&home, &SidebarPageReadArgs { slug: Some(taxes_slug.clone()), home: true, ..Default::default() }, w.now);
    assert!(matches!(by_slug, Err(pill_record::StoreError::Refused(ref r)) if says(r, "no page has the slug")), "{by_slug:?}");
    assert!(not_found(&w.refused(home.clone(), Command::SidebarPageArchive(SidebarPageOn { page: taxes_pin.clone() })), RowKind::SidebarPage));
    assert!(not_found(&w.refused(home.clone(), Command::SidebarPageUpsert(pin(None, &taxes))), RowKind::Deliverable));
    // A taken slug a pin it may not see holds is a slug taken, nothing more.
    let over = w.refused(home.clone(), Command::SidebarPageUpsert(publish(None, &taxes_slug, 3)));
    assert!(says(&over, "choose another slug") && !format!("{over:?}").contains(taxes.as_str()), "{over:?}");
    // A guess at a name-made slug finds nothing to tell: it is free.
    let (guessed, ..) = page_of(&w.ok(home.clone(), Command::SidebarPageUpsert(publish(None, "tax-return", 3))));
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: guessed }));

    // A project's deliverable pinned on Home: its own project's threads
    // see it there, another project's never.
    let forecast = deliverable(&mut w, Some(&open), "Forecast.xlsx", SHEET);
    let (forecast_pin, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin(None, &forecast))));
    let forecast_slug = page(&w, &forecast_pin).slug;
    assert_eq!(forecast_slug, format!("del-{}", forecast.as_str().trim_start_matches("del_").to_ascii_lowercase()), "another project's on Home: {forecast_slug}");
    assert_eq!(listed(&w, &here, SidebarPageListArgs { home: true, ..Default::default() }), vec![forecast_slug.clone()]);
    assert!(listed(&w, &there, SidebarPageListArgs { home: true, ..Default::default() }).is_empty());
    assert!(unseen(read_of(&w, &there, &forecast_pin)));
    let everywhere: Vec<String> = listed(&w, &there, SidebarPageListArgs { all: true, ..Default::default() });
    assert!(everywhere.is_empty(), "{everywhere:?}");
    // Nor a thread pins one it may not see: another project's reads as not there.
    assert!(not_found(&w.refused(there.clone(), Command::SidebarPageUpsert(pin(Some(&other), &forecast))), RowKind::Deliverable));
    assert!(not_found(&w.refused(here.clone(), Command::SidebarPageUpsert(pin(Some(&open), &taxes))), RowKind::Deliverable));

    // A sealed compartment's deliverable sits on its own project's sidebar
    // alone, and nothing from outside is pinned or moved into it.
    let books = deliverable(&mut w, Some(&vaulted), "Books.xlsx", SHEET);
    for target in [None, Some(&open)] {
        let out = w.refused(member.clone(), Command::SidebarPageUpsert(pin(target, &books)));
        assert!(says(&out, "only be pinned to its own project's sidebar"), "{out:?}");
    }
    let (books_pin, ..) = page_of(&w.ok(inside.clone(), Command::SidebarPageUpsert(pin(Some(&vaulted), &books))));
    let into = w.refused(member.clone(), Command::SidebarPageUpsert(pin(Some(&vaulted), &forecast)));
    assert!(says(&into, "into a sealed compartment"), "{into:?}");
    let moved_in = w.refused(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { project: Some(vaulted.clone()), ..meta(&forecast_pin) }));
    assert!(says(&moved_in, "into a sealed compartment"), "{moved_in:?}");
    let moved_out = w.refused(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { home: true, ..meta(&books_pin) }));
    assert!(says(&moved_out, "only be pinned to its own project's sidebar"), "{moved_out:?}");
    assert_eq!(listed(&w, &inside, SidebarPageListArgs::default()), vec!["books"]);
    assert!(unseen(read_of(&w, &here, &books_pin)));
    // An open project's pin moves to Home and back freely; the member sees every pin.
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { project: Some(open.clone()), ..meta(&forecast_pin) }));
    assert_eq!(listed(&w, &member, SidebarPageListArgs::default()).len(), 4);

    // A project's own pin, its slug from its name, moved to Home: a slug its
    // name never shows through, so another project's guess at the old one
    // finds it free; moved back, it keeps that slug. Named in the move, a
    // slug is kept as said.
    let plan = deliverable(&mut w, Some(&open), "Launch plan.pdf", "application/pdf");
    let (plan_pin, ..) = page_of(&w.ok(here.clone(), Command::SidebarPageUpsert(pin(Some(&open), &plan))));
    assert_eq!(page(&w, &plan_pin).slug, "launch-plan");
    w.ok(here.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { home: true, ..meta(&plan_pin) }));
    let opaque = format!("del-{}", plan.as_str().trim_start_matches("del_").to_ascii_lowercase());
    assert_eq!((page(&w, &plan_pin).project, page(&w, &plan_pin).slug), (None, opaque.clone()));
    assert!(unseen(read_of(&w, &there, &plan_pin)));
    let (probe, ..) = page_of(&w.ok(there.clone(), Command::SidebarPageUpsert(publish(None, "launch-plan", 5))));
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: probe }));
    w.ok(here.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { project: Some(open.clone()), ..meta(&plan_pin) }));
    assert_eq!((page(&w, &plan_pin).project.as_ref(), page(&w, &plan_pin).slug.as_str()), (Some(&open), opaque.as_str()));
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { home: true, slug: Some("launch-plan".into()), ..meta(&plan_pin) }));
    assert_eq!((page(&w, &plan_pin).project, page(&w, &plan_pin).slug), (None, "launch-plan".to_owned()));
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: plan_pin }));
    assert_eq!(listed(&w, &member, SidebarPageListArgs::default()).len(), 4);
}

#[test]
fn an_archived_or_gone_deliverable_is_never_pinned_anew_and_its_pin_still_unpins_leaving_it_whole() {
    let (mut w, path) = on_disk("s7-unpin");
    let launch = w.project("Spring launch");
    let member = w.member();
    let worker = World::agent(&w.thread(Some(&launch), "Builds the forecast"));
    let forecast = deliverable(&mut w, Some(&launch), "Forecast.xlsx", SHEET);
    let commit = DeliverableCommitRevision {
        deliverable: forecast.clone(),
        state: None,
        parents: None,
        content_ref: RevisionContentRef::Attachment { attachment: AttachmentId::from_ulid(ulid::Ulid::new()) },
        sha256: "ab".repeat(32),
        byte_size: 1001,
        summary: "first cut".into(),
        change_set_summary: None,
        expect_head: None,
        external_version: None,
        hold_wake: false,
    };
    w.ok(member.clone(), Command::DeliverableCommitRevision(commit));
    let (pinned, ..) = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &forecast))));

    // An archived deliverable is never pinned anew.
    let old = deliverable(&mut w, Some(&launch), "Old plan.pdf", "application/pdf");
    w.ok(member.clone(), Command::DeliverableArchive(DeliverableArchive { deliverable: old.clone(), archived: true }));
    assert!(says(&w.refused(worker.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &old))), "restore it first"));

    // Archived after it was pinned: its pin is still renamed, hidden, shown, listed and read.
    w.ok(member.clone(), Command::DeliverableArchive(DeliverableArchive { deliverable: forecast.clone(), archived: true }));
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { title: Some("Old forecast".into()), ..meta(&pinned) }));
    w.ok(member.clone(), Command::SidebarPageArchive(SidebarPageOn { page: pinned.clone() }));
    w.ok(member.clone(), Command::SidebarPageUnarchive(SidebarPageOn { page: pinned.clone() }));
    assert_eq!(listed(&w, &worker, SidebarPageListArgs::default()), vec!["forecast"]);
    let read = read_of(&w, &worker, &pinned).unwrap();
    let head = w.store.find::<Deliverable>(forecast.as_str()).unwrap().unwrap().head_revision;
    assert_eq!(read["deliverable_summary"]["available"], true, "{read}");
    assert_eq!(read["deliverable_summary"]["archived"], true);
    assert_eq!(read["deliverable_summary"]["name"], "Forecast.xlsx");
    assert_eq!(read["deliverable_summary"]["head_revision"], json!(head));
    assert!(read.get("bundle_sha256").is_none() && read.get("datasets").is_none(), "{read}");
    let (_, bundle, version) = w.store.sidebar_page_read(&worker, &SidebarPageReadArgs { page: Some(pinned.clone()), ..Default::default() }, w.now).unwrap();
    assert_eq!((bundle.as_str(), version), ("", 1), "no bundle for the hub to read");
    for asked in [SidebarPageReadArgs { page: Some(pinned.clone()), html: true, ..Default::default() }, SidebarPageReadArgs { page: Some(pinned.clone()), version: Some(1), ..Default::default() }] {
        let refused = w.store.sidebar_page_read(&worker, &asked, w.now);
        assert!(matches!(refused, Err(pill_record::StoreError::Refused(ref r)) if says(r, "open the deliverable")), "{refused:?}");
    }

    // Unpinned: the pin alone goes; the deliverable and its revision stay as they were.
    let before = w.store.find::<Deliverable>(forecast.as_str()).unwrap().unwrap();
    let revisions = w.store.all::<DeliverableRevision>().unwrap().len();
    let unpinned = w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: pinned.clone() }));
    assert_eq!(events_of(&unpinned.events, EventKind::SidebarPageDeleted).len(), 1);
    assert!(events_of(&unpinned.events, EventKind::DeliverableArchived).is_empty());
    assert!(w.store.find::<SidebarPage>(pinned.as_str()).unwrap().is_none());
    assert_eq!(w.store.find::<Deliverable>(forecast.as_str()).unwrap().unwrap(), before);
    assert_eq!(w.store.all::<DeliverableRevision>().unwrap().len(), revisions);
    assert_eq!(revisions, 1);

    // A pin whose deliverable is gone: the member alone reads it (as
    // unavailable) and unpins it; to a thread it is not there.
    let brief = deliverable(&mut w, Some(&launch), "Brief.md", "text/markdown");
    let (dangling, ..) = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &brief))));
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("DELETE FROM r_deliverable WHERE id = ?1", [brief.as_str()]).unwrap();
    let theirs = read_of(&w, &member, &dangling).unwrap();
    assert_eq!(theirs["deliverable_summary"], json!({ "id": brief, "available": false }));
    assert!(unseen(read_of(&w, &worker, &dangling)));
    assert!(listed(&w, &worker, SidebarPageListArgs::default()).is_empty());
    assert_eq!(listed(&w, &member, SidebarPageListArgs { project: Some(launch.clone()), ..Default::default() }), vec!["brief"]);
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: dangling.clone() }));
    assert!(w.store.find::<SidebarPage>(dangling.as_str()).unwrap().is_none());
}

#[test]
fn a_pin_refuses_every_verb_of_an_html_view_and_runs_nothing() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let owner = w.owner.clone();
    let forecast = deliverable(&mut w, Some(&launch), "Forecast.xlsx", SHEET);
    let (pinned, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &forecast))));
    let on = || pinned.clone();
    for refused in [
        w.refused(member.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: on(), version: Some(1) })),
        w.refused(member.clone(), Command::SidebarPageReadyAck(SidebarPageReadyAck { page: on(), version: 1 })),
        w.refused(member.clone(), Command::SidebarPageReportError(SidebarPageReportError { page: on(), version: 1, source: SidebarPageErrorSource::Runtime, message: "x".into(), stack: None, console: Vec::new(), action: None })),
        w.refused(member.clone(), Command::SidebarPageStoreSet(SidebarPageStoreSet { page: on(), key: "k".into(), value: json!(1), expected_rev: None, scope: SidebarPageStoreScope::Page })),
        w.refused(member.clone(), Command::SidebarPageStoreSet(SidebarPageStoreSet { page: on(), key: "k".into(), value: json!(1), expected_rev: None, scope: SidebarPageStoreScope::Member })),
        w.hub(Command::SidebarPageDatasetPut(SidebarPageDatasetPut { page: on(), name: "prs".into(), data: None, path: None, attachment: None, data_sha256: blob(7), data_bytes: 2, error: None, stale_after_ms: None })).unwrap_err(),
        w.refused(member.clone(), Command::SidebarPageActionApprove(SidebarPageActionApprove::of(on(), &SidebarPageAction { name: "prs".into(), ..Default::default() }))),
        w.hub(Command::HubSidebarPageRefresh(SidebarPageRefreshMark { page: on(), name: "prs".into(), waiting: None, waiting_for: None, over: false, failed: None, ran: None })).unwrap_err(),
    ] {
        assert!(says(&refused, "a pinned deliverable does not support"), "{refused:?}");
    }
    // No bridge call, nothing sent as itself, nothing to preflight.
    assert!(matches!(w.store.sidebar_page_for_call(&member, &pinned), Err(pill_record::StoreError::Refused(ref r)) if not_found(r, RowKind::SidebarPage)));
    let thread = w.thread(Some(&launch), "Triage");
    let view = Actor::Page { page: pinned.clone(), member: owner };
    let sent = w.refused(view, Command::ThreadSend(ThreadText { thread, text: "[via view] hello".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert!(not_found(&sent, RowKind::SidebarPage), "{sent:?}");
    assert_eq!(w.store.sidebar_page_publish_target(&member, &pin(Some(&launch), &forecast)).unwrap(), None);
    assert_eq!(w.store.sidebar_page_publish_target(&member, &SidebarPageUpsert { page: Some(pinned.clone()), ..Default::default() }).unwrap(), None);
    assert!(!w.store.sidebar_page_blobs().unwrap().contains(""));
}

#[test]
fn a_hidden_pin_is_never_told_by_a_slug_taken_or_a_place_to_reorder_to() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let other = w.project("Autumn launch");
    let member = w.member();
    let worker = World::agent(&w.thread(Some(&launch), "Spring work"));
    let ours = deliverable(&mut w, Some(&launch), "Spring plan.pdf", "application/pdf");
    let mine = deliverable(&mut w, None, "Salary letter.pdf", "application/pdf");
    let theirs = deliverable(&mut w, Some(&other), "Autumn budget.pdf", "application/pdf");

    // Same project's: a slug from its name. The owner's own and another
    // project's: one that never shows their name, on Home or a project's sidebar.
    let (ours_pin, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &ours))));
    assert_eq!(page(&w, &ours_pin).slug, "spring-plan");
    let mut hidden = Vec::new();
    for (target, del) in [(None, &mine), (None, &theirs), (Some(&launch), &mine), (Some(&launch), &theirs)] {
        let (pinned, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin(target, del))));
        let slug = page(&w, &pinned).slug;
        let expected = format!("del-{}", del.as_str().trim_start_matches("del_").to_ascii_lowercase());
        assert_eq!(slug, expected, "{target:?}");
        assert!(sidebar_page_slug(&slug).is_ok());
        if target.is_some() {
            hidden.push((pinned, slug));
        }
    }
    // Said by the member, a slug is kept as said.
    let named = deliverable(&mut w, None, "Passport scan.pdf", "application/pdf");
    let (named_pin, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { slug: Some("passport".into()), ..pin(Some(&launch), &named) })));
    assert_eq!(page(&w, &named_pin).slug, "passport");

    // The worker sees none of the member's own nor another project's pins
    // on its sidebar: a slug one holds is taken, and says nothing more.
    let (board, ..) = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "board", 1))));
    for (_, slug) in &hidden {
        let taken = w.refused(worker.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { slug: Some(slug.clone()), ..meta(&board) }));
        assert!(says(&taken, "choose another slug") && !says(&taken, "publish to it"), "{taken:?}");
    }
    let taken = w.refused(worker.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { slug: Some("passport".into()), ..meta(&board) }));
    assert!(says(&taken, "choose another slug") && !says(&taken, "publish to it"), "{taken:?}");
    let pinned_over = w.refused(worker.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { slug: Some("passport".into()), ..pin(Some(&launch), &ours) }));
    assert!(says(&pinned_over, "change a page's slug"), "the worker's own pin is there already: {pinned_over:?}");
    let fresh = deliverable(&mut w, Some(&launch), "Spring notes.pdf", "application/pdf");
    let over = w.refused(worker.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { slug: Some("passport".into()), ..pin(Some(&launch), &fresh) }));
    assert!(says(&over, "choose another slug") && !says(&over, "publish to it"), "{over:?}");
    // One it sees still says to publish to it.
    let seen = w.refused(worker.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { slug: Some("spring-plan".into()), ..meta(&board) }));
    assert!(says(&seen, "publish to it"), "{seen:?}");

    // Put before or after a hidden pin: refused as a page not there, the
    // same as one that is not anywhere.
    let missing: SidebarPageId = "spg_01M9A5T4XQ0S44Q5BAK8ENDVZC".parse().unwrap();
    let not_there = w.refused(worker.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { before: Some(missing.clone()), ..meta(&board) }));
    assert!(not_found(&not_there, RowKind::SidebarPage), "{not_there:?}");
    for (pinned, _) in &hidden {
        for reorder in [SidebarPageUpdateMeta { before: Some(pinned.clone()), ..meta(&board) }, SidebarPageUpdateMeta { after: Some(pinned.clone()), ..meta(&board) }] {
            let refused = w.refused(worker.clone(), Command::SidebarPageUpdateMeta(reorder));
            assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::SidebarPage && row.id == pinned.as_str()), "{refused:?}");
        }
    }
    // Before one it sees: done; the member reorders around any.
    w.ok(worker.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { before: Some(ours_pin.clone()), ..meta(&board) }));
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { after: Some(hidden[0].0.clone()), ..meta(&board) }));
}

#[test]
fn a_pin_whose_deliverable_is_gone_never_leaves_a_sealed_sidebar_and_the_hub_notes_no_call_on_a_pin() {
    let (mut w, path) = on_disk("s7-gone-sealed");
    let vaulted = w.project("Client books");
    let open = w.project("Spring launch");
    let member = w.member();
    let vault: CompartmentId = made(&w.ok(member.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })));
    w.ok(member.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vaulted.clone(), compartment: Some(vault) }));
    let books = deliverable(&mut w, Some(&vaulted), "Books.xlsx", SHEET);
    let (books_pin, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin(Some(&vaulted), &books))));

    // The hub notes no bridge call on a pin.
    let noted = w.hub(Command::HubSidebarPageCalled(SidebarPageCallNoted { page: books_pin.clone(), version: 1, tool: "wiki.index".into(), command: "c".into(), member: None })).unwrap_err();
    assert!(not_found(&noted, RowKind::SidebarPage), "{noted:?}");

    // Its deliverable gone from the record: the pin stays sealed in.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("DELETE FROM r_deliverable WHERE id = ?1", [books.as_str()]).unwrap();
    assert!(w.store.find::<Deliverable>(books.as_str()).unwrap().is_none());
    for out in [SidebarPageUpdateMeta { home: true, ..meta(&books_pin) }, SidebarPageUpdateMeta { project: Some(open.clone()), ..meta(&books_pin) }] {
        let refused = w.refused(member.clone(), Command::SidebarPageUpdateMeta(out));
        assert!(says(&refused, "only be pinned to its own project's sidebar"), "{refused:?}");
    }
    assert_eq!(page(&w, &books_pin).project.as_ref(), Some(&vaulted));
}

// ---- Stock Views (F1-B): lineage, anti-spoofing, copy-on-write fork,
// the base version kept, and a revert to it built in again ----

fn ledger(slot: &str, contract: &str) -> ViewContractSlot {
    ViewContractSlot { slot: slot.into(), contract: contract.into(), mode: ViewContractMode::ReadOnly, optional: false, fallback: None }
}

fn stock_origin(bundle: u64) -> SidebarPageOrigin {
    SidebarPageOrigin { template_id: "finance.budget".into(), template_version: "1.0.0".into(), base_sha256: blob(bundle), state: SidebarPageOriginState::BuiltIn, base_contracts: None }
}

/// The hub's publish of a stock View: built in, of its exact bundle, no actions.
fn stock(project: Option<&ProjectId>, slug: &str, bundle: u64) -> SidebarPageUpsert {
    SidebarPageUpsert {
        title: Some("Budget".into()),
        icon: Some("wallet".into()),
        actions: Some(Vec::new()),
        contracts: Some(vec![ledger("ledger", "finance.transactions@1")]),
        origin: Some(stock_origin(bundle)),
        ..publish(project, slug, bundle)
    }
}

fn origin_of(w: &World, id: &SidebarPageId) -> SidebarPageOrigin {
    page(w, id).origin.expect("a stock View")
}

fn hub_made(w: &mut World, up: SidebarPageUpsert) -> SidebarPageId {
    page_of(&w.hub(Command::SidebarPageUpsert(up)).expect("the hub makes a stock View")).0
}

#[test]
fn only_the_hub_makes_a_built_in_view_of_its_exact_stock_bundle() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds the board");
    let (agent, member) = (World::agent(&worker), w.member());
    let hub_alone = |r: &Rejected| matches!(r, Rejected::NotAllowed { reason } if reason.contains("the hub's alone"));

    // An agent or the member forging a stock View: refused, nothing made.
    let forged = w.refused(agent.clone(), Command::SidebarPageUpsert(stock(Some(&launch), "budget", 100)));
    assert!(hub_alone(&forged), "{forged:?}");
    let forged = w.refused(member.clone(), Command::SidebarPageUpsert(stock(Some(&launch), "budget", 100)));
    assert!(hub_alone(&forged), "{forged:?}");
    // Forked, as if a stock View's lineage were borrowed: the hub's alone too.
    let forked = SidebarPageUpsert { origin: Some(stock_origin(100).forked()), ..stock(Some(&launch), "budget", 100) };
    assert!(hub_alone(&w.refused(agent.clone(), Command::SidebarPageUpsert(forked.clone()))));
    assert!(listed(&w, &member, SidebarPageListArgs { project: Some(launch.clone()), ..Default::default() }).is_empty());

    // The hub too is held to a stock View's shape.
    let invalid_with = |r: &Rejected, said: &str| matches!(r, Rejected::Invalid { reason } if reason.contains(said));
    let r = w.hub(Command::SidebarPageUpsert(forked)).unwrap_err();
    assert!(invalid_with(&r, "built in"), "{r:?}");
    let r = w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { origin: Some(stock_origin(101)), ..stock(Some(&launch), "budget", 100) })).unwrap_err();
    assert!(invalid_with(&r, "`base_sha256` is the bundle it publishes"), "{r:?}");
    let node: NodeId = "nod_01JD0000000000000000000001".parse().unwrap();
    let r = w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { actions: Some(vec![action("prs", &node, 7)]), ..stock(Some(&launch), "budget", 100) })).unwrap_err();
    assert!(invalid_with(&r, "no actions"), "{r:?}");
    for bad in [
        SidebarPageOrigin { template_version: "1.0".into(), ..stock_origin(100) },
        SidebarPageOrigin { template_id: "budget".into(), ..stock_origin(100) },
        SidebarPageOrigin { base_sha256: "sha256:nope".into(), ..stock_origin(100) },
    ] {
        let r = w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { origin: Some(bad.clone()), ..stock(Some(&launch), "budget", 100) })).unwrap_err();
        assert!(matches!(r, Rejected::Invalid { .. }), "{bad:?}: {r:?}");
    }

    // The hub's: built in, its base the bundle, its slots and first version kept.
    let id = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    let made = page(&w, &id);
    assert_eq!(made.origin, Some(stock_origin(100)));
    assert_eq!(made.contracts, vec![ledger("ledger", "finance.transactions@1")]);
    assert_eq!(made.versions.len(), 1);
    assert_eq!(made.versions[0].origin_state, Some(SidebarPageOriginState::BuiltIn));
    assert_eq!(made.versions[0].contracts, made.contracts);
    assert_eq!(made.base_version(), Some(1));
    assert!(made.created_by_thread.is_none());

    // Nobody but the hub names its origin again, not even as it is.
    for who in [agent.clone(), member.clone()] {
        let again = SidebarPageUpsert { page: Some(id.clone()), slug: None, ..stock(Some(&launch), "budget", 100) };
        assert!(hub_alone(&w.refused(who, Command::SidebarPageUpsert(again))));
    }
    assert_eq!(page(&w, &id), made, "untouched");
    // A custom View never becomes a stock one, and a stock View's template never changes.
    let custom = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "plain", 1)))).0;
    let r = w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(custom.clone()), slug: None, ..stock(Some(&launch), "plain", 1) })).unwrap_err();
    assert!(invalid_with(&r, "never becomes a stock one"), "{r:?}");
    let other = SidebarPageOrigin { template_id: "finance.savings".into(), ..stock_origin(100) };
    let r = w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(id.clone()), slug: None, origin: Some(other), ..stock(Some(&launch), "budget", 100) })).unwrap_err();
    assert!(invalid_with(&r, "template never changes"), "{r:?}");
    // A pin carries no lineage or slots.
    let pin = SidebarPageUpsert { deliverable: Some("del_01JD0000000000000000000001".parse().unwrap()), origin: Some(stock_origin(100)), bundle_sha256: String::new(), ..Default::default() };
    assert!(matches!(w.hub(Command::SidebarPageUpsert(pin)).unwrap_err(), Rejected::Invalid { .. }));
}

#[test]
fn a_built_in_view_forks_on_its_first_edit_and_keeps_its_lineage() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds the board");
    let (agent, member) = (World::agent(&worker), w.member());
    let id = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    let built_in = |w: &World| origin_of(w, &id).state == SidebarPageOriginState::BuiltIn;

    // Its title, icon, layout, status, slug and place alone: built in still,
    // and no new version.
    let renamed = SidebarPageUpsert { page: Some(id.clone()), title: Some("Spending".into()), icon: Some("bar-chart".into()), layout: Some(SidebarPageLayout::Full), ..Default::default() };
    w.ok(member.clone(), Command::SidebarPageUpsert(renamed));
    w.ok(agent.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(id.clone()), title: Some("Budget".into()), ..Default::default() }));
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { slug: Some("spending".into()), title: Some("Spend".into()), ..meta(&id) }));
    w.ok(member.clone(), Command::SidebarPageArchive(SidebarPageOn { page: id.clone() }));
    w.ok(member.clone(), Command::SidebarPageUnarchive(SidebarPageOn { page: id.clone() }));
    // The same bundle and slots sent again: nothing new either.
    let same = SidebarPageUpsert { page: Some(id.clone()), bundle_sha256: blob(100), contracts: Some(vec![ledger("ledger", "finance.transactions@1")]), actions: Some(Vec::new()), ..Default::default() };
    w.ok(agent.clone(), Command::SidebarPageUpsert(same));
    let kept = page(&w, &id);
    assert!(built_in(&w));
    assert_eq!((kept.version, kept.versions.len(), kept.slug.as_str(), kept.title.as_str()), (1, 1, "spending", "Spend"));

    // An agent's first bundle edit: forked, its lineage as it was.
    let edited = page_of(&w.ok(agent.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(id.clone()), bundle_sha256: blob(101), ..Default::default() })));
    assert_eq!(edited.1, 2);
    let forked = origin_of(&w, &id);
    assert_eq!(forked, stock_origin(100).forked(), "template, version and base kept");
    let row = page(&w, &id);
    assert_eq!(row.versions[1].origin_state, Some(SidebarPageOriginState::Forked));
    assert_eq!(row.versions[1].contracts, vec![ledger("ledger", "finance.transactions@1")], "its slots carried to the new version");
    assert_eq!(row.base_version(), Some(1));
    // Forked stays forked; later edits keep the lineage.
    w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(id.clone()), bundle_sha256: blob(102), ..Default::default() }));
    assert_eq!(origin_of(&w, &id), stock_origin(100).forked());

    // A slots edit alone forks a built-in View too, as a new version.
    let other = hub_made(&mut w, stock(Some(&launch), "budget-two", 100));
    let slots = vec![ledger("ledger", "finance.transactions@1"), ViewContractSlot { mode: ViewContractMode::ReadWrite, optional: true, ..ledger("limits", "finance.budgets@1") }];
    let (_, version, _) = page_of(&w.ok(agent.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(other.clone()), contracts: Some(slots.clone()), ..Default::default() })));
    assert_eq!(version, 2);
    let row = page(&w, &other);
    assert_eq!(row.origin.as_ref().unwrap().state, SidebarPageOriginState::Forked);
    assert_eq!((row.bundle_sha256.as_str(), row.contracts.clone()), (blob(100).as_str(), slots.clone()));
    assert_eq!(row.versions[1].contracts, slots);
    // Its slots emptied: a change too.
    w.ok(agent.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(other.clone()), contracts: Some(Vec::new()), ..Default::default() }));
    assert!(page(&w, &other).contracts.is_empty());

    // The hub upgrades a built-in View to a newer stock version: built in,
    // its new base kept as its base.
    let third = hub_made(&mut w, stock(Some(&launch), "budget-three", 100));
    let upgrade = SidebarPageOrigin { template_version: "1.1.0".into(), base_sha256: blob(200), ..stock_origin(200) };
    w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(third.clone()), slug: None, origin: Some(upgrade.clone()), ..stock(Some(&launch), "budget-three", 200) })).unwrap();
    let row = page(&w, &third);
    assert_eq!((row.origin.clone(), row.version, row.bundle_sha256.clone()), (Some(upgrade), 2, blob(200)));
    assert_eq!(row.versions[1].origin_state, Some(SidebarPageOriginState::BuiltIn));
    assert_eq!(row.base_version(), Some(2));
}

#[test]
fn a_stock_views_base_version_outlives_any_churn_and_a_revert_to_it_is_built_in_again() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let id = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    let custom = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "plain", 1)))).0;
    let wider = vec![ledger("ledger", "finance.transactions@2"), ledger("goals", "finance.goals@1")];
    // Far more edits than are kept, its slots changed along the way; a
    // later version said ready, so the last good one is not the base.
    for n in 1..=(SIDEBAR_PAGE_VERSIONS_KEPT as u64 + 5) {
        let contracts = (n == 3).then(|| wider.clone());
        w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(id.clone()), bundle_sha256: blob(100 + n), contracts, ..Default::default() }));
        w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(custom.clone()), bundle_sha256: blob(1 + n), ..Default::default() }));
        if n == 6 {
            w.ok(member.clone(), Command::SidebarPageReadyAck(SidebarPageReadyAck { page: id.clone(), version: 7 }));
        }
    }
    let row = page(&w, &id);
    assert_eq!(row.version, SIDEBAR_PAGE_VERSIONS_KEPT as u32 + 6);
    assert_eq!(row.versions.len(), SIDEBAR_PAGE_VERSIONS_KEPT);
    assert_eq!(row.last_good_version, Some(7));
    assert!(row.kept(1).is_some(), "the stock base survives the churn");
    assert!(row.kept(7).is_some(), "and the last good version");
    assert!(row.kept(2).is_none(), "the oldest edit goes first");
    assert_eq!(row.base_version(), Some(1));
    assert_eq!(row.origin.as_ref().unwrap().state, SidebarPageOriginState::Forked);
    assert_eq!(row.contracts, wider);
    // A custom View keeps no base: its first version goes as any other.
    assert!(page(&w, &custom).kept(1).is_none());

    // Brought back to a forked version: forked still, that version's slots.
    let before = row.version - 1;
    w.ok(member.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: Some(before) }));
    let row = page(&w, &id);
    assert_eq!(row.origin.as_ref().unwrap().state, SidebarPageOriginState::Forked);
    assert_eq!(row.contracts, wider);
    // Brought back to its stock base: built in again, its stock slots and bundle.
    w.ok(member.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: Some(1) }));
    let row = page(&w, &id);
    assert_eq!(row.origin, Some(stock_origin(100)));
    assert_eq!(row.bundle_sha256, blob(100));
    assert_eq!(row.contracts, vec![ledger("ledger", "finance.transactions@1")]);
    let live = row.versions.last().unwrap();
    assert_eq!((live.version, live.reverted_from, live.origin_state), (row.version, Some(1), Some(SidebarPageOriginState::BuiltIn)));
    assert_eq!(live.contracts, row.contracts);
    // Built in again, so the next edit forks it again, lineage whole.
    w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(id.clone()), bundle_sha256: blob(999), ..Default::default() }));
    assert_eq!(origin_of(&w, &id), stock_origin(100).forked());
    // A custom View's revert says nothing of a lineage.
    w.ok(member.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: custom.clone(), version: Some(page(&w, &custom).version - 2) }));
    let plain = page(&w, &custom);
    assert!(plain.origin.is_none() && plain.versions.iter().all(|v| v.origin_state.is_none() && v.contracts.is_empty()));
}

#[test]
fn a_views_contract_slots_are_checked_where_it_sits() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds the board");
    let (agent, member) = (World::agent(&worker), w.member());
    let invalid_with = |r: &Rejected, said: &str| matches!(r, Rejected::Invalid { reason } if reason.contains(said));

    // A custom View declares slots too; a publish from before says none.
    let plain = page_of(&w.ok(agent.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "plain", 1)))).0;
    assert!(page(&w, &plain).contracts.is_empty() && page(&w, &plain).origin.is_none());
    let slots = vec![ledger("ledger", "finance.transactions@1")];
    let with = page_of(&w.ok(agent.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { contracts: Some(slots.clone()), ..publish(Some(&launch), "slots", 2) }))).0;
    let row = page(&w, &with);
    assert_eq!((row.contracts.clone(), row.versions[0].contracts.clone(), row.origin.clone()), (slots.clone(), slots.clone(), None));
    // Left out on a republish: kept as they are.
    w.ok(agent.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(with.clone()), bundle_sha256: blob(3), ..Default::default() }));
    assert_eq!(page(&w, &with).contracts, slots);

    let bad = [
        (vec![ledger("Ledger", "finance.transactions@1")], "slot's name"),
        (vec![ledger("ledger", "finance.transactions@0")], "major version"),
        (vec![ledger("ledger", "finance@1")], "<domain>.<resource>@<major>"),
        (vec![ledger("ledger", "finance.transactions@1"), ledger("ledger", "finance.accounts@1")], "twice"),
        ((0..=SIDEBAR_PAGE_CONTRACTS_MOST).map(|n| ledger(&format!("s{n}"), "finance.transactions@1")).collect(), "at most 8"),
    ];
    for (contracts, said) in bad {
        let r = w.refused(agent.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(with.clone()), contracts: Some(contracts), ..Default::default() }));
        assert!(invalid_with(&r, said), "{said}: {r:?}");
        let r = w.refused(agent.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { contracts: Some(vec![ledger("x", "bad")]), ..publish(Some(&launch), "new-slots", 4) }));
        assert!(matches!(r, Rejected::Invalid { .. }));
    }
    assert_eq!(page(&w, &with).contracts, slots, "untouched by a refused publish");

    // Home has no project store: a slot saying it falls back to one is
    // refused there; one saying nothing falls back to the member's own.
    let project_store = vec![ViewContractSlot { fallback: Some(ViewContractFallback::ProjectStore), ..ledger("ledger", "finance.transactions@1") }];
    let r = w.refused(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { contracts: Some(project_store.clone()), ..publish(None, "home-slots", 5) }));
    assert!(invalid_with(&r, "member_store"), "{r:?}");
    let home = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { contracts: Some(slots.clone()), ..publish(None, "home-slots", 5) }))).0;
    let kept = page(&w, &home).contracts;
    assert_eq!(kept, slots, "kept as said, left out");
    assert_eq!(kept[0].fallback_on(true), ViewContractFallback::MemberStore);
    // Moved Home: one saying nothing goes (and falls back to the member's
    // own there); one saying its project's store is refused.
    let said = page_of(&w.ok(agent.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { contracts: Some(project_store), ..publish(Some(&launch), "said", 6) }))).0;
    let r = w.refused(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { home: true, ..meta(&said) }));
    assert!(invalid_with(&r, "member_store"), "{r:?}");
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { home: true, ..meta(&with) }));
    assert_eq!(page(&w, &with).contracts[0].fallback_on(page(&w, &with).project.is_none()), ViewContractFallback::MemberStore);
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { home: true, ..meta(&plain) }));
}

#[test]
fn a_contracts_only_stock_upgrade_is_the_base_a_revert_comes_back_to() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let id = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    // 1.1.0 ships the same bundle with wider slots: the hub upgrades.
    let wider = vec![ledger("ledger", "finance.transactions@2"), ledger("goals", "finance.goals@1")];
    let upgrade = SidebarPageOrigin { template_version: "1.1.0".into(), ..stock_origin(100) };
    w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(id.clone()), slug: None, contracts: Some(wider.clone()), origin: Some(upgrade.clone()), ..stock(Some(&launch), "budget", 100) })).unwrap();
    let row = page(&w, &id);
    assert_eq!((row.version, row.origin.clone(), row.contracts.clone()), (2, Some(upgrade.clone()), wider.clone()));
    assert_eq!(row.base_version(), Some(2), "the upgrade is the base, not 1.0.0's version of the same bundle");

    // Brought back to 1.0.0's version: the same bundle, the old slots, and
    // made of 1.0.0 again, never built in at 1.1.0 with 1.0.0's slots. Held
    // there, so forked, though nothing in it was edited.
    w.ok(member.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: Some(1) }));
    let row = page(&w, &id);
    assert_eq!(row.origin, Some(stock_origin(100).forked()));
    assert_eq!(row.contracts, vec![ledger("ledger", "finance.transactions@1")]);
    assert_eq!(row.versions.last().unwrap().origin_state, Some(SidebarPageOriginState::Forked));
    assert_eq!(row.base_version(), Some(1), "1.0.0's, not the upgrade of the same bundle");
    assert!(row.is_older_stock());

    // Brought back to the upgrade: built in at 1.1.0, its slots.
    w.ok(member.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: Some(2) }));
    let row = page(&w, &id);
    assert_eq!((row.origin.clone(), row.bundle_sha256.clone(), row.contracts.clone()), (Some(upgrade), blob(100), wider));
    assert_eq!(row.versions.last().unwrap().origin_state, Some(SidebarPageOriginState::BuiltIn));
    // The revert is the newest base now; the upgrade it brought back may go.
    assert_eq!(row.base_version(), Some(row.version));

    // Far more edits than are kept: the base survives, 1.0.0's goes.
    for n in 1..=(SIDEBAR_PAGE_VERSIONS_KEPT as u64 + 5) {
        w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(id.clone()), bundle_sha256: blob(500 + n), ..Default::default() }));
    }
    let row = page(&w, &id);
    assert_eq!(row.versions.len(), SIDEBAR_PAGE_VERSIONS_KEPT);
    assert_eq!(row.base_version(), Some(4), "the base kept");
    assert!(row.kept(1).is_none() && row.kept(2).is_none(), "no base: they go as any other");
}

// ---- A stock View put back as shipped, and its edits carried to a newer
// version (`stock_view_edits`) ----

/// The template's 1.1.0, as the hub publishes it onto a View there: another
/// bundle and wider slots.
fn newer(id: &SidebarPageId, bundle: u64) -> SidebarPageUpsert {
    let origin = SidebarPageOrigin { template_version: "1.1.0".into(), ..stock_origin(bundle) };
    SidebarPageUpsert { page: Some(id.clone()), bundle_sha256: blob(bundle), actions: Some(Vec::new()), contracts: Some(vec![ledger("ledger", "finance.transactions@2")]), origin: Some(origin), ..Default::default() }
}

/// What a View edited at 1.0.0 is made of, once it was at another version
/// since: 1.0.0's own slots are told with it.
fn older_edit() -> SidebarPageOrigin {
    SidebarPageOrigin { base_contracts: Some(vec![ledger("ledger", "finance.transactions@1")]), ..stock_origin(100).forked() }
}

/// What a View is made of once its edits are carried to a stock version: that
/// one's bundle and slots, live nowhere.
fn carried_to(version: &str, bundle: u64) -> SidebarPageOrigin {
    SidebarPageOrigin { template_version: version.into(), base_contracts: Some(vec![ledger("ledger", "finance.transactions@2")]), ..stock_origin(bundle).forked() }
}

fn edit(id: &SidebarPageId, bundle: u64) -> SidebarPageUpsert {
    SidebarPageUpsert { page: Some(id.clone()), bundle_sha256: blob(bundle), ..Default::default() }
}

fn revert_to(id: &SidebarPageId, version: u32) -> Command {
    Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: Some(version) })
}

/// A reset takes the edits, the actions and the settings of a View; an Undo
/// brings back all three, what they were made of too, and asks nobody for an
/// approval again.
#[test]
fn a_reset_and_its_undo_bring_back_the_page_its_slots_its_actions_and_its_settings() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let node = pair(&mut w, member.clone(), "Studio", 1);
    let id = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { title: Some("Spend".into()), icon: Some("bar-chart".into()), ..meta(&id) }));
    let mine = vec![ledger("ledger", "finance.transactions@1"), ledger("mine", "finance.notes@1")];
    w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { actions: Some(vec![action("prs", &node, 7)]), contracts: Some(mine), ..edit(&id, 101) }));
    w.ok(member.clone(), Command::SidebarPageCustomize(customize(&id, json!({ "start": "proof" }))));
    w.ok(member.clone(), Command::SidebarPageCustomize(customize(&id, json!({ "sort": "age" }))));
    let before = page(&w, &id);
    assert_eq!((before.version, before.actions.len(), before.approved.len()), (2, 1, 1));

    let reset = SidebarPageUpsert { reset: true, note: Some("Reset to built-in 1.1.0".into()), expected_version: Some(2), ..newer(&id, 200) };
    // The hub's alone, with its origin, on a View there, at the version read.
    for who in [member.clone(), World::agent(&w.thread(Some(&launch), "Builds"))] {
        assert!(matches!(w.refused(who.clone(), Command::SidebarPageUpsert(reset.clone())), Rejected::NotAllowed { .. }));
        assert!(matches!(w.refused(who, Command::SidebarPageUpsert(SidebarPageUpsert { reset: true, ..edit(&id, 5) })), Rejected::Invalid { .. }));
    }
    assert!(matches!(w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { expected_version: Some(1), ..reset.clone() })), Err(Rejected::Conflict { .. })));
    assert!(matches!(w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { origin: Some(carried_to("1.1.0", 200)), ..reset.clone() })), Err(Rejected::Invalid { .. })));
    assert_eq!(page(&w, &id), before, "nothing moved");

    let done = w.hub(Command::SidebarPageUpsert(reset)).unwrap();
    let told = &events_of(&done.events, EventKind::SidebarPageCustomized)[0].detail;
    assert_eq!((&told["set"], &told["removed"], &told["rev"]), (&json!([]), &json!(["sort", "start"]), &json!(3)));
    let after = page(&w, &id);
    assert_eq!((after.version, after.bundle_sha256.clone(), after.contracts.clone()), (3, blob(200), vec![ledger("ledger", "finance.transactions@2")]));
    assert!(after.actions.is_empty() && after.custom.is_none() && after.custom_rev == 3);
    assert!(after.origin.as_ref().is_some_and(|origin| origin.is_built_in() && origin.template_version == "1.1.0"));
    assert_eq!(after.versions.last().unwrap().note.as_deref(), Some("Reset to built-in 1.1.0"));
    assert_eq!((&after.title, &after.icon, &after.slug, &after.rank, &after.approved), (&before.title, &before.icon, &before.slug, &before.rank, &before.approved));
    assert_eq!(after.kept(2).unwrap().custom, before.custom, "kept with the version it replaced");

    // Undone: as it was, made of 1.0.0 again, so 1.1.0 is offered again.
    let undone = w.ok(member.clone(), revert_to(&id, 2));
    assert_eq!(events_of(&undone.events, EventKind::SidebarPageCustomized)[0].detail["set"], json!(["sort", "start"]));
    let back = page(&w, &id);
    assert_eq!((&back.bundle_sha256, &back.contracts, &back.actions, &back.approved), (&before.bundle_sha256, &before.contracts, &before.actions, &before.approved));
    assert_eq!((before.origin, &back.origin), (Some(stock_origin(100).forked()), &Some(older_edit())));
    assert!(back.actions.iter().all(|action| back.approves(action)));
    let (was, now) = (before.custom.unwrap(), back.custom.clone().unwrap());
    assert_eq!((&now.values, &now.revs, now.rev, back.custom_rev), (&was.values, &was.revs, 4, 4), "its revision goes on");

    // Settings chosen since a reset are never written over by an older set.
    w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { reset: true, ..newer(&id, 200) })).unwrap();
    w.ok(member.clone(), Command::SidebarPageCustomize(customize(&id, json!({ "start": "all" }))));
    w.ok(member.clone(), revert_to(&id, 4));
    assert_eq!(chosen(&w, &id), (json!({ "start": "all" }), 6));
}

/// Only its settings differ from the newest stock version: the page and its
/// lineage are the same before and after, and it is a version all the same,
/// so Undo is there as for any reset.
#[test]
fn a_reset_of_settings_alone_makes_a_version_too() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let id = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    w.ok(member.clone(), Command::SidebarPageCustomize(customize(&id, json!({ "start": "proof" }))));
    let as_shipped = SidebarPageUpsert { page: Some(id.clone()), slug: None, project: None, title: None, icon: None, ..stock(Some(&launch), "budget", 100) };
    // Published as it is without `reset`: nothing new.
    w.hub(Command::SidebarPageUpsert(as_shipped.clone())).unwrap();
    assert_eq!(page(&w, &id).version, 1);
    w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { reset: true, ..as_shipped })).unwrap();
    let row = page(&w, &id);
    assert_eq!((row.version, row.custom.clone(), row.origin.clone()), (2, None, Some(stock_origin(100))));
    w.ok(member.clone(), revert_to(&id, 1));
    let row = page(&w, &id);
    assert_eq!((chosen(&w, &id), row.origin), ((json!({ "start": "proof" }), 3), Some(stock_origin(100))), "built in still");
}

/// Undone after an update, a View nobody edited is held at the version it
/// went back to, never built in at it: it is told of the newer one, and takes
/// it when somebody says so. An edit there is an edit of that version.
#[test]
fn a_view_brought_back_from_an_update_is_held_at_the_older_version() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let id = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    w.hub(Command::SidebarPageUpsert(newer(&id, 200))).unwrap();
    let row = page(&w, &id);
    assert_eq!(row.kept(1).unwrap().origin, Some(stock_origin(100)), "told what it was made of");
    assert!(row.kept(2).unwrap().origin.is_none() && !row.is_older_stock());

    w.ok(member.clone(), revert_to(&id, 1));
    let row = page(&w, &id);
    assert_eq!(row.origin, Some(stock_origin(100).forked()));
    assert!(row.is_older_stock());
    // Edited, and the edit undone: held there still.
    w.ok(member.clone(), Command::SidebarPageUpsert(edit(&id, 101)));
    assert!(!page(&w, &id).is_older_stock());
    assert_eq!(origin_of(&w, &id), stock_origin(100).forked(), "an edit of 1.0.0");
    for version in [3, 1] {
        w.ok(member.clone(), revert_to(&id, version));
        assert!(page(&w, &id).is_older_stock(), "version {version}");
    }
    // The update again: built in, at the newer one.
    w.hub(Command::SidebarPageUpsert(newer(&id, 200))).unwrap();
    assert!(origin_of(&w, &id).is_built_in() && origin_of(&w, &id).template_version == "1.1.0");
}

/// Edits carried to a newer version, by the hub or by whoever publishes them:
/// forked still, made of the newer version, whose bundle and slots are kept
/// though they were live nowhere, for the update after it too.
#[test]
fn edits_carried_to_a_newer_version_are_made_of_it_and_its_bundle_is_kept() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds the board");
    let (agent, member) = (World::agent(&worker), w.member());
    let id = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    w.ok(member.clone(), Command::SidebarPageUpsert(edit(&id, 101)));

    // The hub's: a page of the member's own, never without the slots of what
    // it is made of, nor over an edit made since it was read.
    let carried = |bundle: u64, origin: SidebarPageOrigin| SidebarPageUpsert { contracts: Some(vec![ledger("ledger", "finance.transactions@2")]), origin: Some(origin), ..edit(&id, bundle) };
    let unsaid = SidebarPageOrigin { base_contracts: None, ..carried_to("1.1.0", 200) };
    assert!(matches!(w.hub(Command::SidebarPageUpsert(carried(102, unsaid))), Err(Rejected::Invalid { .. })));
    let raced = SidebarPageUpsert { expected_version: Some(1), ..carried(102, carried_to("1.1.0", 200)) };
    assert!(matches!(w.hub(Command::SidebarPageUpsert(raced)), Err(Rejected::Conflict { .. })));
    w.hub(Command::SidebarPageUpsert(carried(102, carried_to("1.1.0", 200)))).unwrap();
    let row = page(&w, &id);
    assert_eq!((row.version, row.origin.clone(), row.bundle_sha256.clone()), (3, Some(carried_to("1.1.0", 200)), blob(102)));
    assert_eq!((row.base_version(), row.base_contracts()), (None, Some(&[ledger("ledger", "finance.transactions@2")][..])));
    assert!(!row.is_older_stock());

    // An agent's: as the hub settled it. Not settled, or settled otherwise
    // than it says: refused.
    let takes = |version: &str, base: Option<SidebarPageOrigin>| SidebarPageUpsert { takes_update: Some(version.into()), takes_base: base, ..edit(&id, 103) };
    let built_in = SidebarPageOrigin { state: SidebarPageOriginState::BuiltIn, ..carried_to("1.2.0", 300) };
    let other = SidebarPageOrigin { template_id: "finance.savings".into(), ..carried_to("1.2.0", 300) };
    for (version, base) in [("1.2.0", None), ("1.3.0", Some(carried_to("1.2.0", 300))), ("1.2.0", Some(built_in)), ("1.2.0", Some(other)), ("1.2.0", Some(SidebarPageOrigin { base_contracts: None, ..carried_to("1.2.0", 300) }))] {
        let refused = w.refused(agent.clone(), Command::SidebarPageUpsert(takes(version, base)));
        assert!(says(&refused, "`takes_update`"), "{refused:?}");
    }
    assert_eq!(page(&w, &id), row);
    w.ok(agent.clone(), Command::SidebarPageUpsert(takes("1.2.0", Some(carried_to("1.2.0", 300)))));
    let row = page(&w, &id);
    assert_eq!((row.version, row.origin.clone()), (4, Some(carried_to("1.2.0", 300))));
    // Said again as it goes on: no other lineage, and the edit is there.
    w.ok(agent.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { bundle_sha256: blob(104), ..takes("1.2.0", Some(carried_to("1.2.0", 300))) }));
    assert_eq!(origin_of(&w, &id), carried_to("1.2.0", 300));

    // Each version it was made of is kept, live here once or not, so the
    // next update is told apart from it, and so is an earlier one's.
    let kept = w.store.sidebar_page_blobs().unwrap();
    for bundle in [100, 101, 102, 103, 104, 200, 300] {
        assert!(kept.contains(&blob(bundle)), "{bundle}");
    }
    w.ok(member.clone(), revert_to(&id, 3));
    assert_eq!(origin_of(&w, &id), carried_to("1.1.0", 200));
    w.ok(member.clone(), revert_to(&id, 2));
    assert_eq!(origin_of(&w, &id), older_edit());

    // A custom View, a new one and a pin take none.
    let (plain, ..) = page_of(&w.ok(agent.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "plain", 1))));
    let settled = |up: SidebarPageUpsert| Command::SidebarPageUpsert(SidebarPageUpsert { takes_update: Some("1.2.0".into()), takes_base: Some(carried_to("1.2.0", 300)), ..up });
    for up in [edit(&plain, 2), publish(Some(&launch), "new", 3)] {
        assert!(says(&w.refused(agent.clone(), settled(up)), "`takes_update`"));
    }
    let sheet = deliverable(&mut w, Some(&launch), "Forecast.xlsx", SHEET);
    assert!(says(&w.refused(member, settled(pin(Some(&launch), &sheet))), "carries no `html`"));
}

/// Twenty versions are kept. Many made in a row by one thread give up their
/// inside first, so what the run started from is there to go back to; the base
/// and the last good version never go.
#[test]
fn the_inside_of_one_threads_run_of_edits_is_dropped_first() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let (one, two) = (World::agent(&w.thread(Some(&launch), "Builds the board")), World::agent(&w.thread(Some(&launch), "Trims it")));
    let member = w.member();
    let id = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    let versions = |w: &World| page(w, &id).versions.iter().map(|version| version.version).collect::<Vec<_>>();
    let mut bundle = 1_000;
    let mut edits = |w: &mut World, who: &Actor, times: usize| {
        for _ in 0..times {
            bundle += 1;
            w.ok(who.clone(), Command::SidebarPageUpsert(edit(&id, bundle)));
        }
    };
    // v1 stock; v2..3 the member's; v4..9 one thread's; v10..11 the member's.
    edits(&mut w, &member, 2);
    edits(&mut w, &one, 6);
    edits(&mut w, &member, 2);
    w.ok(member.clone(), Command::SidebarPageReadyAck(SidebarPageReadyAck { page: id.clone(), version: 6 }));
    // v12..24, another's: four over.
    edits(&mut w, &two, 13);
    // The first run's inside but the last good one, then the second's.
    assert_eq!(versions(&w), [vec![1, 2, 3, 4, 6, 9, 10, 11, 12], (14..=24).collect()].concat());
    edits(&mut w, &two, 11);
    let kept = versions(&w);
    assert_eq!(kept.len(), SIDEBAR_PAGE_VERSIONS_KEPT);
    for (version, why) in [(1, "the base"), (6, "the last good one"), (3, "before the first run"), (11, "before the second"), (12, "the second's first"), (35, "the live one")] {
        assert!(kept.contains(&version), "{why}: {kept:?}");
    }
    // Undo all, and no edit of either thread is left.
    w.ok(member.clone(), revert_to(&id, 11));

    // Versions by turns have no inside: the oldest go, but those a run
    // follows, and never more than are kept.
    let id = hub_made(&mut w, stock(Some(&launch), "budget-two", 100));
    for n in 0..60 {
        let who = [&one, &one, &member, &two][n % 4];
        w.ok(who.clone(), Command::SidebarPageUpsert(edit(&id, 2_000 + n as u64)));
        assert!(page(&w, &id).versions.len() <= SIDEBAR_PAGE_VERSIONS_KEPT);
    }
    let row = page(&w, &id);
    assert!(row.kept(1).is_some() && row.kept(row.version).is_some() && row.versions.len() == SIDEBAR_PAGE_VERSIONS_KEPT);
}

/// A setting renamed between versions is chosen under one id, then, brought
/// back to the version that called it otherwise, under the other. Both are
/// kept, and which was chosen last is told.
#[test]
fn the_order_settings_were_chosen_in_is_kept() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let (id, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "prs", 1))));
    let mut set = |set: serde_json::Value| {
        w.ok(member.clone(), Command::SidebarPageCustomize(customize(&id, set)));
        page(&w, &id).custom.map_or(json!(null), |custom| json!([custom.values, custom.revs]))
    };
    assert_eq!(set(json!({ "start": "all", "tab": null })), json!([{ "start": "all" }, { "start": 1 }]));
    assert_eq!(set(json!({ "tab": "proof" })), json!([{ "start": "all", "tab": "proof" }, { "start": 1, "tab": 2 }]));
    // Put back: remembered while an older value is kept that would come back.
    assert_eq!(set(json!({ "tab": null })), json!([{ "start": "all" }, { "start": 1, "tab": 3 }]));
    assert_eq!(set(json!({ "tab": "late" })), json!([{ "start": "all", "tab": "late" }, { "start": 1, "tab": 4 }]));
    // The same value again is a choice too, where the other id lets go.
    assert_eq!(set(json!({ "start": "all", "tab": null })), json!([{ "start": "all" }, { "start": 5 }]));
    assert_eq!(set(json!({ "start": null })), json!(null));
}

/// A value kept from before the setting was put back under its other id, then
/// chosen again: the page keeps the same value, and it is a change all the
/// same, told and counted, as it is the latest choice from then on. Once.
#[test]
fn a_kept_value_chosen_again_after_its_other_id_was_put_back_is_a_change() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let ids = |of: &[(&str, serde_json::Value)]| of.iter().map(|(id, value)| ((*id).to_owned(), value.clone())).collect::<serde_json::Map<_, _>>();
    // A choice, and a yes or no whose default is no; each called otherwise by
    // the older version.
    for (slug, now, was, value, other) in [("choice", "start", "tab", json!("proof"), json!("late")), ("toggle", "compact", "dense", json!(true), json!(true))] {
        let (id, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), slug, 1))));
        let mut set = |of: &[(&str, serde_json::Value)]| {
            let done = w.ok(member.clone(), Command::SidebarPageCustomize(customize(&id, ids(of).into())));
            let told: Vec<_> = events_of(&done.events, EventKind::SidebarPageCustomized).iter().map(|event| (event.detail["set"].clone(), event.detail["removed"].clone())).collect();
            let row = page(&w, &id);
            (told, row.custom_rev, json!(row.custom.map(|custom| (custom.values, custom.revs))))
        };
        set(&[(now, value.clone()), (was, json!(null))]);
        set(&[(was, other)]);
        let kept = json!(ids(&[(now, value.clone())]));
        assert_eq!(set(&[(was, json!(null))]).2, json!([kept, ids(&[(now, json!(1)), (was, json!(3))])]), "{slug}: put back last");
        let again = [(now, value.clone()), (was, json!(null))];
        assert_eq!(set(&again), (vec![(json!([now]), json!([]))], 4, json!([kept, ids(&[(now, json!(4))])])), "{slug}: chosen last");
        // The same once more, or beside another setting: that one alone.
        assert_eq!(set(&again), (Vec::new(), 4, json!([kept, ids(&[(now, json!(4))])])), "{slug}");
        assert_eq!(set(&[(now, value.clone()), (was, json!(null)), ("sort", json!("age"))]).0, [(json!(["sort"]), json!([]))], "{slug}");
        // Put back a second time, and everything cleared but it.
        set(&[(was, json!("x"))]);
        set(&[(was, json!(null))]);
        let cleared = SidebarPageCustomize { clear: true, ..customize(&id, ids(&[(now, value), ("sort", json!("age")), (was, json!(null))]).into()) };
        let done = w.ok(member.clone(), Command::SidebarPageCustomize(cleared));
        let mut both = [now, "sort"];
        both.sort_unstable();
        assert_eq!(events_of(&done.events, EventKind::SidebarPageCustomized)[0].detail["set"], json!(both), "{slug}");
        let custom = page(&w, &id).custom.unwrap();
        assert_eq!((custom.rev, json!(custom.revs)), (8, json!(ids(&[(now, json!(8)), ("sort", json!(8))]))), "{slug}");
    }
}

/// `takes_update` never takes a View back: a hub rolled back ships an older
/// version than it is made of. The same version again is fine.
#[test]
fn a_view_takes_no_update_to_an_older_version_than_it_is_made_of() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let id = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    let takes = |version: &str, base: u64, bundle: u64| Command::SidebarPageUpsert(SidebarPageUpsert { takes_update: Some(version.into()), takes_base: Some(carried_to(version, base)), ..edit(&id, bundle) });
    w.ok(member.clone(), takes("2.0.0", 200, 101));
    let before = page(&w, &id);
    for (version, base) in [("1.1.0", 110), ("1.10.0", 111), ("1.0.0", 100)] {
        assert!(says(&w.refused(member.clone(), takes(version, base, 102)), "older than the `2.0.0`"), "{version}");
    }
    assert_eq!(page(&w, &id), before);
    w.ok(member.clone(), takes("2.0.0", 200, 102));
    assert_eq!(origin_of(&w, &id), carried_to("2.0.0", 200));
    w.ok(member, takes("10.0.0", 300, 102));
    assert_eq!(origin_of(&w, &id), carried_to("10.0.0", 300));
}

/// An update taken with exactly the page and slots it ships, and no actions,
/// leaves nothing of anyone's own: built in, as the hub's own update makes
/// it, never an older version held.
#[test]
fn an_update_taken_as_it_ships_is_built_in() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let node = pair(&mut w, member.clone(), "Studio", 1);
    let wider = vec![ledger("ledger", "finance.transactions@2")];
    let shipped = SidebarPageOrigin { template_version: "1.1.0".into(), ..stock_origin(200) };
    let takes = |id: &SidebarPageId, bundle: u64, contracts: Option<Vec<ViewContractSlot>>, actions: Option<Vec<SidebarPageAction>>| {
        Command::SidebarPageUpsert(SidebarPageUpsert { takes_update: Some("1.1.0".into()), takes_base: Some(carried_to("1.1.0", 200)), contracts, actions, ..edit(id, bundle) })
    };
    // Its page, its slots or its actions the member's still: forked. Then the
    // same as it ships, though made of that version already: built in.
    for (slug, bundle, contracts, actions) in [("page", 201, Some(wider.clone()), None), ("slots", 200, None, None), ("actions", 200, Some(wider.clone()), Some(vec![action("prs", &node, 7)]))] {
        let id = hub_made(&mut w, stock(Some(&launch), slug, 100));
        w.ok(member.clone(), takes(&id, bundle, contracts, actions));
        assert_eq!(origin_of(&w, &id), carried_to("1.1.0", 200), "{slug}");
        assert!(!page(&w, &id).is_older_stock(), "{slug}");
        w.ok(member.clone(), takes(&id, 200, Some(wider.clone()), Some(Vec::new())));
        let row = page(&w, &id);
        assert_eq!((row.version, row.origin.clone(), row.base_version()), (3, Some(shipped.clone()), Some(3)), "{slug}");
        // Sent again: nothing new.
        w.ok(member.clone(), takes(&id, 200, Some(wider.clone()), Some(Vec::new())));
        assert_eq!(page(&w, &id), row, "{slug}");
        // Undone, it is the edit of 1.1.0 it was, told apart from it still.
        w.ok(member.clone(), revert_to(&id, 2));
        let row = page(&w, &id);
        assert_eq!((row.origin.clone().map(|origin| origin.state), row.base_contracts()), (Some(SidebarPageOriginState::Forked), Some(&wider[..])), "{slug}");
    }
}

/// An edit made at an earlier version of the template can still be told apart
/// from it once that version, as it shipped, has left the history: brought
/// back, its base's slots are known, so its edits can be carried again.
#[test]
fn an_edits_base_slots_outlast_the_version_that_kept_them() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let id = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    w.ok(member.clone(), Command::SidebarPageUpsert(edit(&id, 101)));
    w.hub(Command::SidebarPageUpsert(newer(&id, 200))).unwrap();
    let row = page(&w, &id);
    assert_eq!((row.kept(1).unwrap().origin.clone(), row.kept(2).unwrap().origin.clone()), (Some(stock_origin(100)), Some(older_edit())), "one as it shipped says its slots itself");
    // One version too many: the first goes, no base of what is live now.
    for n in 0..SIDEBAR_PAGE_VERSIONS_KEPT as u64 - 2 {
        w.ok(member.clone(), Command::SidebarPageUpsert(edit(&id, 500 + n)));
    }
    let row = page(&w, &id);
    assert!(row.kept(1).is_none() && row.kept(2).is_some());
    w.ok(member, revert_to(&id, 2));
    let row = page(&w, &id);
    assert_eq!((row.origin.clone(), row.base_version()), (Some(older_edit()), None));
    assert_eq!(row.base_contracts(), Some(&[ledger("ledger", "finance.transactions@1")][..]));
    assert!(w.store.sidebar_page_blobs().unwrap().contains(&blob(100)), "and its bundle is kept");
}

#[test]
fn the_hub_never_makes_a_stock_view_over_one_found_by_slug_or_leaves_its_slots_unsaid() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let id = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    // The member forks it and makes it their own, keeping its slug.
    let mine = vec![ledger("ledger", "finance.transactions@1"), ledger("mine", "finance.notes@1")];
    w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(id.clone()), bundle_sha256: blob(101), contracts: Some(mine.clone()), title: Some("My budget".into()), ..Default::default() }));
    let forked = page(&w, &id);
    assert_eq!(forked.origin, Some(stock_origin(100).forked()));

    // The stock View made again under the same slug: refused, never a
    // reset of the member's fork found by its slug.
    let r = w.hub(Command::SidebarPageUpsert(stock(Some(&launch), "budget", 100))).unwrap_err();
    assert!(matches!(&r, Rejected::Invalid { reason } if reason.contains("names the View it upgrades (`page`)")), "{r:?}");
    assert_eq!(page(&w, &id), forked, "untouched");
    // A custom View found by slug: refused the same way.
    page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "plain", 1))));
    assert!(matches!(w.hub(Command::SidebarPageUpsert(stock(Some(&launch), "plain", 1))).unwrap_err(), Rejected::Invalid { .. }));

    // A stock origin with its slots left out: refused, so a member's
    // edited slots are never kept under a stock label.
    let unsaid = SidebarPageUpsert { page: Some(id.clone()), slug: None, contracts: None, ..stock(Some(&launch), "budget", 100) };
    let r = w.hub(Command::SidebarPageUpsert(unsaid)).unwrap_err();
    assert!(matches!(&r, Rejected::Invalid { reason } if reason.contains("`contracts` whole")), "{r:?}");
    let r = w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { contracts: None, ..stock(Some(&launch), "budget-two", 100) })).unwrap_err();
    assert!(matches!(&r, Rejected::Invalid { reason } if reason.contains("`contracts` whole")), "{r:?}");
    assert_eq!(page(&w, &id), forked, "untouched");

    // Named by `page`, slots said: the hub's reset to stock goes.
    w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(id.clone()), slug: None, ..stock(Some(&launch), "budget", 100) })).unwrap();
    let reset = page(&w, &id);
    assert_eq!((reset.origin.clone(), reset.contracts.clone(), reset.bundle_sha256.clone()), (Some(stock_origin(100)), vec![ledger("ledger", "finance.transactions@1")], blob(100)));
    // The member's fork is kept in its history, to bring back.
    assert!(reset.versions.iter().any(|v| v.contracts == mine && v.bundle_sha256 == blob(101)));
}

#[test]
fn a_stock_views_slots_fall_back_as_the_sidebar_it_sits_on_says() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    // A template for either sidebar, its slots saying no fallback: made on
    // a project's sidebar and on Home alike.
    let on_project = hub_made(&mut w, stock(Some(&launch), "budget", 100));
    let on_home = hub_made(&mut w, stock(None, "budget", 100));
    for (id, home, fallback) in [(&on_project, false, ViewContractFallback::ProjectStore), (&on_home, true, ViewContractFallback::MemberStore)] {
        let row = page(&w, id);
        assert_eq!(row.project.is_none(), home);
        assert_eq!(row.origin, Some(stock_origin(100)));
        assert_eq!(row.contracts[0].fallback, None, "kept as said");
        assert_eq!(row.contracts[0].fallback_on(home), fallback);
    }
    // One saying its project's store is never made on Home.
    let project_store = vec![ViewContractSlot { fallback: Some(ViewContractFallback::ProjectStore), ..ledger("ledger", "finance.transactions@1") }];
    let r = w.hub(Command::SidebarPageUpsert(SidebarPageUpsert { contracts: Some(project_store.clone()), ..stock(None, "budget-two", 100) })).unwrap_err();
    assert!(matches!(&r, Rejected::Invalid { reason } if reason.contains("member_store")), "{r:?}");
    hub_made(&mut w, SidebarPageUpsert { contracts: Some(project_store), ..stock(Some(&launch), "budget-two", 100) });
}

// ---- Sidebar-pinned wiki docs ----

/// A project wiki doc written by the member, and the doc as the record keeps it.
fn wiki_doc(w: &mut World, project: &ProjectId, slug: &str, title: &str) -> WikiPage {
    let member = w.member();
    w.ok(member, Command::WikiWrite(WikiWrite { project: Some(project.clone()), slug: slug.into(), title: Some(title.into()), summary: Some(format!("About {slug}")), body: "Body.".into(), ..Default::default() }));
    doc_at(w, project, slug)
}

fn doc_at(w: &World, project: &ProjectId, slug: &str) -> WikiPage {
    w.store.all::<WikiPage>().unwrap().into_iter().find(|d| d.project.as_ref() == Some(project) && d.slug == slug).unwrap_or_else(|| panic!("no doc {slug}"))
}

/// A pin of a wiki doc, on its own project's sidebar (left out: its own).
fn wiki_pin(doc: &WikiPage) -> SidebarPageUpsert {
    SidebarPageUpsert { wiki_page: Some(doc.id.clone()), ..Default::default() }
}

#[test]
fn a_wiki_doc_is_pinned_once_to_its_own_projects_sidebar_with_its_defaults_and_stays_a_pin() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let other = w.project("Autumn");
    let member = w.member();
    let worker = World::agent(&w.thread(Some(&launch), "Writes specs"));
    let spec = wiki_doc(&mut w, &launch, "product/spec", "Launch spec");

    // Pinned by the member, its project left out: its own project's
    // sidebar, its title, `book-open` and a `wk-` slug of its own.
    let (pinned, version, created) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(wiki_pin(&spec))));
    assert!(created);
    assert_eq!(version, 1);
    let row = page(&w, &pinned);
    assert_eq!(row.wiki_page.as_ref(), Some(&spec.id));
    assert!(row.deliverable.is_none() && row.is_wiki_doc() && row.is_pin());
    assert_eq!((row.title.as_str(), row.slug.as_str(), row.icon.as_str()), ("Launch spec", "wk-product-spec", "book-open"));
    assert_eq!((row.status, row.ever_pinned, row.project.as_ref()), (SidebarPageStatus::Pinned, true, Some(&launch)));
    assert!(row.bundle_sha256.is_empty() && row.kit_version == 0 && row.actions.is_empty() && row.versions.is_empty());

    // Pinned again (named project or not, by the member or its project's
    // thread): the same pin. A chosen id for it says it exists.
    for (actor, up) in [(member.clone(), wiki_pin(&spec)), (member.clone(), SidebarPageUpsert { project: Some(launch.clone()), ..wiki_pin(&spec) }), (worker.clone(), wiki_pin(&spec))] {
        let (again, _, created) = page_of(&w.ok(actor, Command::SidebarPageUpsert(up)));
        assert_eq!((again, created), (pinned.clone(), false));
    }
    let chosen = w.refused(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { id: Some("spg_01M9A5T4XQ0S44Q5BAK8ENDVZC".parse().unwrap()), ..wiki_pin(&spec) }));
    assert!(matches!(chosen, Rejected::Exists { .. }), "{chosen:?}");
    assert_eq!(w.store.all::<SidebarPage>().unwrap().len(), 1);

    // Only on its own project's sidebar: never Home's, never another's,
    // and never moved off it.
    for bad in [SidebarPageUpsert { home: true, ..wiki_pin(&spec) }, SidebarPageUpsert { project: Some(other.clone()), ..wiki_pin(&spec) }] {
        assert!(says(&w.refused(member.clone(), Command::SidebarPageUpsert(bad.clone())), "its own project's sidebar alone"), "{bad:?}");
    }
    for to in [SidebarPageUpdateMeta { home: true, ..meta(&pinned) }, SidebarPageUpdateMeta { project: Some(other.clone()), ..meta(&pinned) }] {
        assert!(says(&w.refused(member.clone(), Command::SidebarPageUpdateMeta(to)), "its own project's sidebar alone"));
    }
    assert_eq!(page(&w, &pinned).project.as_ref(), Some(&launch));
    // Renamed, re-iconed and reordered as any pin.
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { title: Some("Spec".into()), icon: Some("file-text".into()), ..meta(&pinned) }));
    assert_eq!((page(&w, &pinned).title.as_str(), page(&w, &pinned).icon.as_str()), ("Spec", "file-text"));

    // One target only; never a bundle or actions; never turned into or
    // out of a View or a deliverable's pin; never retargeted.
    let forecast = deliverable(&mut w, Some(&launch), "Forecast.xlsx", SHEET);
    let both = w.refused(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { deliverable: Some(forecast.clone()), ..wiki_pin(&spec) }));
    assert!(says(&both, "not both"), "{both:?}");
    for bad in [
        SidebarPageUpsert { bundle_sha256: blob(5), ..wiki_pin(&spec) },
        SidebarPageUpsert { html: Some("<main></main>".into()), ..wiki_pin(&spec) },
        SidebarPageUpsert { actions: Some(vec![SidebarPageAction { name: "x".into(), script_sha256: blob(6), ..Default::default() }]), ..wiki_pin(&spec) },
        SidebarPageUpsert { page: Some(pinned.clone()), bundle_sha256: blob(7), ..Default::default() },
        publish(Some(&launch), "wk-product-spec", 8),
    ] {
        assert!(says(&w.refused(member.clone(), Command::SidebarPageUpsert(bad.clone())), "a pinned wiki doc carries no `html` or `actions`"), "{bad:?}");
    }
    let (view, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "release-board", 1))));
    let (del_pin, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &forecast))));
    let notes = wiki_doc(&mut w, &launch, "notes", "Notes");
    for (onto, words) in [(view, "an HTML View never becomes a pinned wiki doc"), (del_pin.clone(), "a pinned deliverable never becomes a pinned wiki doc"), (pinned.clone(), "a pin's wiki doc never changes")] {
        let refused = w.refused(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(onto), ..wiki_pin(&notes) }));
        assert!(says(&refused, words), "{refused:?}");
    }
    let turned = w.refused(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(pinned.clone()), project: Some(launch.clone()), ..pin(None, &forecast) }));
    assert!(says(&turned, "a pinned wiki doc never becomes a pinned deliverable"), "{turned:?}");
    assert_eq!(page(&w, &pinned).wiki_page.as_ref(), Some(&spec.id));

    // A list names each one's wiki doc (none for a View or a deliverable's pin).
    let rows = listed_rows(&w, &worker, SidebarPageListArgs::default());
    let of = |slug: &str| rows.iter().find(|r| r["slug"] == slug).unwrap_or_else(|| panic!("{slug}: {rows:?}"))["wiki_page"].clone();
    assert_eq!(of("wk-product-spec"), json!(spec.id));
    assert_eq!(of("release-board"), serde_json::Value::Null);
    assert_eq!(of("forecast"), serde_json::Value::Null);

    // Moved in the wiki: the pin keeps its doc, and reads its new slug.
    w.ok(member.clone(), Command::WikiMove(WikiMove { project: Some(launch.clone()), contact: None, from: "product/spec".into(), to: "product/launch-spec".into(), recursive: false, change_summary: None, ..Default::default() }));
    let read = read_of(&w, &worker, &pinned).unwrap();
    assert_eq!(read["wiki_summary"]["slug"], "product/launch-spec", "{read}");
    assert_eq!(read["wiki_summary"]["available"], true);
    assert!(read.get("bundle_sha256").is_none() && read.get("body").is_none(), "{read}");
    assert!(w.store.sidebar_page_read(&member, &SidebarPageReadArgs { page: Some(pinned.clone()), html: true, ..Default::default() }, w.now).is_err());

    // Suggested by an agent: a draft until the member pins it.
    let guide = wiki_doc(&mut w, &launch, "guide", "Guide");
    let (draft, ..) = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { status: Some(SidebarPageStatus::Draft), ..wiki_pin(&guide) })));
    assert_eq!((page(&w, &draft).status, page(&w, &draft).ever_pinned), (SidebarPageStatus::Draft, false));
    assert!(says(&w.refused(worker.clone(), Command::SidebarPageUnarchive(SidebarPageOn { page: draft.clone() })), "when the member pins it"));
    w.ok(member.clone(), Command::SidebarPageUpsert(wiki_pin(&guide)));
    assert_eq!(page(&w, &draft).status, SidebarPageStatus::Pinned);

    // Unpinned: the pin alone goes; the doc is as it was.
    let before = doc_at(&w, &launch, "guide");
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: draft.clone() }));
    assert!(w.store.find::<SidebarPage>(draft.as_str()).unwrap().is_none());
    assert_eq!(doc_at(&w, &launch, "guide"), before);
}

#[test]
fn a_wiki_doc_pin_is_walled_as_its_project_and_an_archived_doc_is_never_pinned_but_still_unpins() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let other = w.project("Autumn");
    let vault = sealed_project(&mut w, "Vault");
    let member = w.member();
    let ours = World::agent(&w.thread(Some(&launch), "Ours"));
    let theirs = World::agent(&w.thread(Some(&other), "Theirs"));
    let inside = World::agent(&w.thread(Some(&vault), "Inside"));
    let spec = wiki_doc(&mut w, &launch, "spec", "Spec");
    let secrets = wiki_doc(&mut w, &vault, "secrets", "Secrets");

    // Another project's thread: the doc is not there, whatever it names.
    for up in [wiki_pin(&spec), SidebarPageUpsert { project: Some(launch.clone()), ..wiki_pin(&spec) }, SidebarPageUpsert { project: Some(other.clone()), ..wiki_pin(&spec) }] {
        let refused = w.refused(theirs.clone(), Command::SidebarPageUpsert(up));
        assert!(not_found(&refused, RowKind::WikiPage) || not_found(&refused, RowKind::Project), "{refused:?}");
    }
    // A sealed project's doc: pinned inside its wall alone, and seen there alone.
    let walled = w.refused(ours.clone(), Command::SidebarPageUpsert(wiki_pin(&secrets)));
    assert!(not_found(&walled, RowKind::WikiPage), "{walled:?}");
    let (vaulted, ..) = page_of(&w.ok(inside.clone(), Command::SidebarPageUpsert(wiki_pin(&secrets))));
    assert_eq!(page(&w, &vaulted).project.as_ref(), Some(&vault));
    assert!(unseen(read_of(&w, &ours, &vaulted)));
    assert!(unseen(read_of(&w, &theirs, &vaulted)));
    let (ours_pin, ..) = page_of(&w.ok(ours.clone(), Command::SidebarPageUpsert(wiki_pin(&spec))));
    assert!(unseen(read_of(&w, &theirs, &ours_pin)));
    assert!(listed(&w, &theirs, SidebarPageListArgs::default()).is_empty());
    assert_eq!(listed(&w, &ours, SidebarPageListArgs::default()), vec!["wk-spec"]);

    // Every HTML verb refused on it; it runs nothing, and needs no preflight.
    let on = || ours_pin.clone();
    for refused in [
        w.refused(member.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: on(), version: Some(1) })),
        w.refused(member.clone(), Command::SidebarPageReadyAck(SidebarPageReadyAck { page: on(), version: 1 })),
        w.refused(member.clone(), Command::SidebarPageStoreSet(SidebarPageStoreSet { page: on(), key: "k".into(), value: json!(1), expected_rev: None, scope: SidebarPageStoreScope::Page })),
        w.hub(Command::SidebarPageDatasetPut(SidebarPageDatasetPut { page: on(), name: "prs".into(), data: None, path: None, attachment: None, data_sha256: blob(7), data_bytes: 2, error: None, stale_after_ms: None })).unwrap_err(),
        w.refused(member.clone(), Command::SidebarPageActionApprove(SidebarPageActionApprove::of(on(), &SidebarPageAction { name: "prs".into(), ..Default::default() }))),
    ] {
        assert!(says(&refused, "a pinned wiki doc does not support"), "{refused:?}");
    }
    assert!(matches!(w.store.sidebar_page_for_call(&member, &ours_pin), Err(pill_record::StoreError::Refused(ref r)) if not_found(r, RowKind::SidebarPage)));
    assert_eq!(w.store.sidebar_page_publish_target(&member, &wiki_pin(&spec)).unwrap(), None);

    // An archived doc: never pinned anew, its hidden pin never put back,
    // and its pin still unpinned.
    let old = wiki_doc(&mut w, &launch, "old", "Old plan");
    w.ok(member.clone(), Command::WikiArchive(WikiOnPage { project: Some(launch.clone()), contact: None, slug: "old".into() }));
    assert!(says(&w.refused(member.clone(), Command::SidebarPageUpsert(wiki_pin(&old))), "cannot pin an archived wiki doc"));
    w.ok(member.clone(), Command::SidebarPageArchive(SidebarPageOn { page: ours_pin.clone() }));
    w.ok(member.clone(), Command::WikiArchive(WikiOnPage { project: Some(launch.clone()), contact: None, slug: "spec".into() }));
    assert!(says(&w.refused(member.clone(), Command::SidebarPageUnarchive(SidebarPageOn { page: ours_pin.clone() })), "cannot pin an archived wiki doc"));
    assert!(says(&w.refused(member.clone(), Command::SidebarPageUpsert(wiki_pin(&spec))), "cannot pin an archived wiki doc"));
    assert_eq!(read_of(&w, &member, &ours_pin).unwrap()["wiki_summary"]["archived"], true);
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: ours_pin.clone() }));
    assert!(w.store.find::<SidebarPage>(ours_pin.as_str()).unwrap().is_none());
}

#[test]
fn sidebar_pinning_a_wiki_doc_never_prompt_pins_it_and_rules_pins_freely() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let worker = w.thread(Some(&launch), "Turn");
    let spec = wiki_doc(&mut w, &launch, "spec", "Spec");
    let index = |w: &World| {
        let row = w.store.find::<Thread>(worker.as_str()).unwrap().unwrap();
        w.store.wiki_turn_index(&row, w.now).unwrap().unwrap()
    };
    let line = |text: &str, slug: &str| text.lines().find(|l| l.starts_with(&format!("- {slug} ["))).map(str::to_owned).unwrap_or_else(|| panic!("{slug}: {text}"));
    let before = index(&w);
    assert!(!line(&before, "spec").contains("PINNED"), "{before}");

    // Pinned to the sidebar: the doc is untouched, never prompt-pinned, and
    // the agents' turn-start index reads exactly as before.
    let (pinned, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(wiki_pin(&spec))));
    assert_eq!(doc_at(&w, &launch, "spec"), spec);
    assert!(!doc_at(&w, &launch, "spec").pinned);
    assert_eq!(index(&w), before);
    w.ok(member.clone(), Command::SidebarPageArchive(SidebarPageOn { page: pinned.clone() }));
    w.ok(member.clone(), Command::SidebarPageUnarchive(SidebarPageOn { page: pinned.clone() }));
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: pinned.clone() }));
    assert_eq!(doc_at(&w, &launch, "spec"), spec);
    assert_eq!(index(&w), before);

    // A prompt-pinned doc stays prompt-pinned through its sidebar pin and unpin.
    w.ok(member.clone(), Command::WikiPin(WikiPin { project: Some(launch.clone()), contact: None, slug: "spec".into(), pinned: true }));
    let prompt_pinned = doc_at(&w, &launch, "spec");
    assert!(prompt_pinned.pinned);
    let (again, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(wiki_pin(&prompt_pinned))));
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: again }));
    assert_eq!(doc_at(&w, &launch, "spec"), prompt_pinned);

    // The fixed `rules` page pins and unpins on the sidebar freely, its
    // prompt pin left as it is.
    let rules = doc_at(&w, &launch, "rules");
    assert!(rules.pinned);
    let (rules_pin, _, created) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(wiki_pin(&rules))));
    assert!(created);
    assert_eq!((page(&w, &rules_pin).slug.as_str(), page(&w, &rules_pin).icon.as_str()), ("wk-rules", "book-open"));
    w.ok(member.clone(), Command::SidebarPageDelete(SidebarPageOn { page: rules_pin }));
    assert_eq!(doc_at(&w, &launch, "rules"), rules);
}

#[test]
fn an_archived_docs_hidden_pin_is_never_put_back_by_a_plain_publish_naming_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let spec = wiki_doc(&mut w, &launch, "spec", "Spec");
    let (pinned, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(wiki_pin(&spec))));
    let slug = page(&w, &pinned).slug;
    w.ok(member.clone(), Command::SidebarPageArchive(SidebarPageOn { page: pinned.clone() }));
    w.ok(member.clone(), Command::WikiArchive(WikiOnPage { project: Some(launch.clone()), contact: None, slug: "spec".into() }));
    // Named by its id, or by its sidebar and slug, with no `wiki_page`: refused alike.
    for up in [
        SidebarPageUpsert { page: Some(pinned.clone()), status: Some(SidebarPageStatus::Pinned), ..Default::default() },
        SidebarPageUpsert { project: Some(launch.clone()), slug: Some(slug.clone()), status: Some(SidebarPageStatus::Pinned), ..Default::default() },
    ] {
        let refused = w.refused(member.clone(), Command::SidebarPageUpsert(up.clone()));
        assert!(says(&refused, "cannot pin an archived wiki doc"), "{up:?}: {refused:?}");
    }
    assert_eq!(page(&w, &pinned).status, SidebarPageStatus::Archived);
    // Renamed while hidden is still fine; the doc back, it pins again.
    w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(pinned.clone()), title: Some("Old spec".into()), ..Default::default() }));
    w.ok(member.clone(), Command::WikiUnarchive(WikiOnPage { project: Some(launch.clone()), contact: None, slug: "spec".into() }));
    w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(pinned.clone()), status: Some(SidebarPageStatus::Pinned), ..Default::default() }));
    assert_eq!(page(&w, &pinned).status, SidebarPageStatus::Pinned);
}

#[test]
fn a_wiki_doc_pin_is_seen_only_by_who_reads_its_projects_wiki() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let ours = World::agent(&w.thread(Some(&launch), "Ours"));
    // Outside every project: sees the project's sidebar, but reads no project's wiki.
    let outside = World::agent(&w.thread(None, "Home work"));
    let spec = wiki_doc(&mut w, &launch, "spec", "Spec");
    let (view, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "release-board", 1))));
    let (pinned, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(wiki_pin(&spec))));
    assert!(w.store.wiki_read(&outside, &WikiReadArgs { project: Some(launch.clone()), slug: "spec".into(), version: None, ..Default::default() }, w.now).is_err(), "the outside thread reads no project's wiki");
    // Its own project's thread and the member see the pin; the outside thread the View alone.
    assert_eq!(listed(&w, &ours, SidebarPageListArgs::default()), vec!["release-board", "wk-spec"]);
    assert_eq!(listed(&w, &outside, SidebarPageListArgs::default()), vec!["release-board"]);
    assert_eq!(listed(&w, &outside, SidebarPageListArgs { all: true, ..Default::default() }), vec!["release-board"]);
    assert!(unseen(read_of(&w, &outside, &pinned)));
    assert!(read_of(&w, &outside, &view).is_ok());
    assert!(read_of(&w, &ours, &pinned).is_ok());
    assert!(read_of(&w, &member, &pinned).is_ok());
    // Nor does it act on it, or pin the doc itself.
    assert!(not_found(&w.refused(outside.clone(), Command::SidebarPageArchive(SidebarPageOn { page: pinned.clone() })), RowKind::SidebarPage));
    assert!(not_found(&w.refused(outside.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { project: Some(launch.clone()), ..wiki_pin(&spec) })), RowKind::WikiPage));
}

// ---- A pinned wiki doc's title follows its doc's (wiki rename sync) ----

/// The member's write of a doc's new title, its body and summary as they are.
fn retitle(w: &mut World, project: &ProjectId, slug: &str, title: &str) -> Applied {
    let doc = doc_at(w, project, slug);
    let member = w.member();
    w.ok(
        member,
        Command::WikiWrite(WikiWrite {
            project: Some(project.clone()),
            slug: slug.into(),
            title: Some(title.into()),
            body: doc.body.clone(),
            expected_version: Some(doc.version),
            change_summary: "Renamed".into(),
            ..Default::default()
        }),
    )
}

fn pin_updates(applied: &Applied) -> Vec<&Event> {
    events_of(&applied.events, EventKind::SidebarPageUpdated)
}

#[test]
fn a_wiki_doc_renamed_renames_its_default_titled_pin_whether_pinned_suggested_or_hidden() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let worker = World::agent(&w.thread(Some(&launch), "Writes specs"));
    let spec = wiki_doc(&mut w, &launch, "spec", "Launch spec");
    let (pinned, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(wiki_pin(&spec))));
    assert_eq!(page(&w, &pinned).title, "Launch spec");

    // Renamed: the pin wears the new title, said once as an update of the pin.
    w.now += 1_000;
    let renamed = retitle(&mut w, &launch, "spec", "Spring launch spec");
    let row = page(&w, &pinned);
    assert_eq!(row.title, "Spring launch spec");
    assert_eq!(row.updated_at, w.now);
    let said = pin_updates(&renamed);
    assert_eq!(said.len(), 1, "{:?}", renamed.events);
    assert_eq!(said[0].detail["page"], json!(pinned));
    assert_eq!(said[0].detail["project"], json!(launch));
    assert_eq!(said[0].detail["from_project"], json!(launch));
    assert_eq!(said[0].detail["slug"], json!(row.slug));
    assert_eq!(said[0].detail["wiki_page"], json!(spec.id));
    assert_eq!(said[0].detail["by"], json!(member));
    // Its slug, icon, status and place stay as they were.
    assert_eq!((row.slug.as_str(), row.icon.as_str(), row.status), ("wk-spec", "book-open", SidebarPageStatus::Pinned));

    // Again and again (A -> B -> C): each time the title the doc's gives,
    // cut and cleaned as a new pin's is.
    retitle(&mut w, &launch, "spec", "Launch plan");
    assert_eq!(page(&w, &pinned).title, "Launch plan");
    let long = "🚀 Launch plan for spring with every market, every channel and every date named".to_owned();
    retitle(&mut w, &launch, "spec", &long);
    assert_eq!(page(&w, &pinned).title, sidebar_page_wiki_title(&long));
    retitle(&mut w, &launch, "spec", "Final plan");
    assert_eq!(page(&w, &pinned).title, "Final plan");

    // Only the body or summary changed, or a title that gives the same
    // pin title: the pin is left alone, and nothing is said of it.
    let before = page(&w, &pinned);
    w.now += 1_000;
    let doc = doc_at(&w, &launch, "spec");
    let body_only = w.ok(
        member.clone(),
        Command::WikiWrite(WikiWrite {
            project: Some(launch.clone()),
            slug: "spec".into(),
            summary: Some("A new summary".into()),
            body: "A new body.".into(),
            expected_version: Some(doc.version),
            change_summary: "Rewrote".into(),
            ..Default::default()
        }),
    );
    assert!(pin_updates(&body_only).is_empty());
    let same_pin_title = retitle(&mut w, &launch, "spec", "Final plan 🎯");
    assert_eq!(doc_at(&w, &launch, "spec").title, "Final plan 🎯");
    assert!(pin_updates(&same_pin_title).is_empty());
    assert_eq!(page(&w, &pinned), before);

    // Suggested by an agent (a draft) or hidden (archived): it follows too.
    let guide = wiki_doc(&mut w, &launch, "guide", "Guide");
    let (draft, ..) = page_of(&w.ok(worker.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { status: Some(SidebarPageStatus::Draft), ..wiki_pin(&guide) })));
    retitle(&mut w, &launch, "guide", "Field guide");
    assert_eq!((page(&w, &draft).title.as_str(), page(&w, &draft).status), ("Field guide", SidebarPageStatus::Draft));
    w.ok(member.clone(), Command::SidebarPageArchive(SidebarPageOn { page: pinned.clone() }));
    retitle(&mut w, &launch, "spec", "Shelved plan");
    assert_eq!((page(&w, &pinned).title.as_str(), page(&w, &pinned).status), ("Shelved plan", SidebarPageStatus::Archived));

    // Renamed by its project's thread: the same.
    let doc = doc_at(&w, &launch, "guide");
    w.ok(
        worker.clone(),
        Command::WikiWrite(WikiWrite { project: Some(launch.clone()), slug: "guide".into(), title: Some("Team guide".into()), body: doc.body.clone(), expected_version: Some(doc.version), change_summary: "Renamed".into(), ..Default::default() }),
    );
    assert_eq!(page(&w, &draft).title, "Team guide");

    // A doc with no pin renamed: no pin is made or touched.
    let pins = w.store.all::<SidebarPage>().unwrap();
    wiki_doc(&mut w, &launch, "notes", "Notes");
    let unpinned = retitle(&mut w, &launch, "notes", "Meeting notes");
    assert!(pin_updates(&unpinned).is_empty());
    assert_eq!(w.store.all::<SidebarPage>().unwrap(), pins);
}

#[test]
fn a_pin_the_member_gave_a_label_of_its_own_keeps_it_when_its_doc_is_renamed() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let spec = wiki_doc(&mut w, &launch, "spec", "Launch spec");
    let notes = wiki_doc(&mut w, &launch, "notes", "Notes");

    // Labelled when pinned (`upsert` with `title`).
    let (labelled, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { title: Some("Our spec".into()), ..wiki_pin(&spec) })));
    assert_eq!(page(&w, &labelled).title, "Our spec");
    let before = page(&w, &labelled);
    let renamed = retitle(&mut w, &launch, "spec", "Spring launch spec");
    assert!(pin_updates(&renamed).is_empty());
    assert_eq!(page(&w, &labelled), before);

    // Renamed on the sidebar afterwards (`update_meta`): kept through every rename.
    let (pinned, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(wiki_pin(&notes))));
    assert_eq!(page(&w, &pinned).title, "Notes");
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { title: Some("Standup".into()), ..meta(&pinned) }));
    for title in ["Meeting notes", "Weekly notes"] {
        let renamed = retitle(&mut w, &launch, "notes", title);
        assert!(pin_updates(&renamed).is_empty());
        assert_eq!(page(&w, &pinned).title, "Standup");
    }

    // A label that happens to be the doc's old title is the default again,
    // and follows the doc from then on.
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { title: Some("Weekly notes".into()), ..meta(&pinned) }));
    retitle(&mut w, &launch, "notes", "Notes archive");
    assert_eq!(page(&w, &pinned).title, "Notes archive");
}

#[test]
fn a_contacts_wiki_doc_renamed_never_touches_a_project_docs_pin() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let spec = wiki_doc(&mut w, &launch, "spec", "Spec");
    let (pinned, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(wiki_pin(&spec))));
    // The owner's own contact (`You`), whose wiki the member writes.
    let line = |address: &str| ChannelAddress { kind: "phone".into(), address: address.into() };
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        member.clone(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(line("+15550100")), own_address: Some(line("+15550999")), ..ChannelAdd::default() }),
    );
    if !w.store.all::<Contact>().unwrap().iter().any(|c| c.tier() == Tier::Owner) {
        w.ok(member.clone(), Command::AssistantContactAddOwnerLine(OwnerLineAdd { line: "imessage".into(), handle: "+15550100".into() }));
    }
    let you = w.store.all::<Contact>().unwrap().into_iter().find(|c| c.tier() == Tier::Owner).unwrap().id;
    // A contact's doc of the same slug and title as the pinned one, renamed.
    w.ok(member.clone(), Command::WikiWrite(WikiWrite { contact: Some(you.clone()), slug: "spec".into(), title: Some("Spec".into()), summary: Some("About spec".into()), body: "Body.".into(), ..Default::default() }));
    let theirs = w.store.all::<WikiPage>().unwrap().into_iter().find(|d| d.contact.as_ref() == Some(&you) && d.slug == "spec").unwrap();
    assert!(theirs.project.is_none());
    let before = page(&w, &pinned);
    let renamed = w.ok(
        member.clone(),
        Command::WikiWrite(WikiWrite { contact: Some(you.clone()), slug: "spec".into(), title: Some("Their spec".into()), body: theirs.body.clone(), expected_version: Some(theirs.version), change_summary: "Renamed".into(), ..Default::default() }),
    );
    assert!(pin_updates(&renamed).is_empty());
    assert_eq!(page(&w, &pinned), before);
}

// ---- Status badges, and icons of a page's own ----

fn set_badge(page: &SidebarPageId, badge: Option<SidebarPageBadge>) -> Command {
    Command::SidebarPageSetBadge(SidebarPageSetBadge { page: page.clone(), badge })
}

fn count(count: u32) -> SidebarPageBadge {
    SidebarPageBadge { count: Some(count), ..Default::default() }
}

#[test]
fn a_view_wears_a_badge_until_it_is_cleared_and_nothing_else_of_it_changes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Triages");
    let me = World::agent(&worker);
    let (id, ..) = page_of(&w.ok(me.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "prs", 1))));
    let made = page(&w, &id);
    assert_eq!(made.badge, None);

    w.now += 60_000;
    let set = w.ok(me.clone(), set_badge(&id, Some(SidebarPageBadge { label: Some(" Pull requests to decide ".into()), icon: Some("git-pull-request".into()), ..count(4) })));
    let told = events_of(&set.events, EventKind::SidebarPageBadgeSet);
    assert_eq!(told.len(), 1);
    assert_eq!((&told[0].detail["badge"]["count"], &told[0].detail["project"]), (&json!(4), &json!(launch)));
    let now = page(&w, &id);
    assert_eq!(now.badge, Some(SidebarPageBadge { label: Some("Pull requests to decide".into()), icon: Some("git-pull-request".into()), ..count(4) }));
    // A badge is no edit of the View: its version, its history and when it
    // was last updated stay.
    assert_eq!(SidebarPage { badge: None, rev: made.rev, ..now.clone() }, made);

    // The same again, spaces and all: nothing written, nobody told.
    let same = w.ok(me.clone(), set_badge(&id, now.badge.clone()));
    assert!(same.events.is_empty() && page(&w, &id).rev == now.rev);
    // A new version keeps it; a list gives it.
    w.ok(me.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "prs", 2)));
    assert_eq!(page(&w, &id).badge, now.badge);
    let listed = w.store.sidebar_page_list(&me, &SidebarPageListArgs::default()).unwrap();
    assert_eq!(listed["pages"][0]["badge"]["count"], 4, "{listed}");

    // Down to nothing: cleared by 0, or by none; cleared again, nothing said.
    w.ok(w.member(), set_badge(&id, Some(count(1))));
    assert_eq!(events_of(&w.ok(me.clone(), set_badge(&id, Some(count(0)))).events, EventKind::SidebarPageBadgeSet)[0].detail["badge"], json!(null));
    assert_eq!(page(&w, &id).badge, None);
    assert!(w.ok(me.clone(), set_badge(&id, None)).events.is_empty());
    let listed = w.store.sidebar_page_list(&me, &SidebarPageListArgs::default()).unwrap();
    assert!(listed["pages"][0].get("badge").is_none(), "{listed}");

    for bad in [SidebarPageBadge { tone: SidebarPageBadgeTone::Neutral, icon: Some("inbox".into()), ..count(2) }, SidebarPageBadge { icon: Some("github".into()), ..count(2) }, count(1_000_000), SidebarPageBadge { label: Some("two\nlines".into()), ..count(2) }] {
        assert!(matches!(w.refused(me.clone(), set_badge(&id, Some(bad.clone()))), Rejected::Invalid { .. }), "{bad:?}");
    }
    assert_eq!(page(&w, &id).badge, None);
}

/// A badge is set by whoever may change the View, and by the View itself:
/// its own alone. Any other View, across a wall or not, is not there to it;
/// a pin wears none.
#[test]
fn a_badge_is_its_own_views_and_never_a_pins() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let other = w.project("Other");
    let member = w.member();
    let (ours, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "ours", 1))));
    let (beside, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "beside", 2))));
    let (theirs, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&other), "theirs", 3))));

    // Another project's thread.
    let elsewhere = w.thread(Some(&other), "Elsewhere");
    assert!(not_found(&w.refused(World::agent(&elsewhere), set_badge(&ours, Some(count(3)))), RowKind::SidebarPage));

    // The View itself.
    let view = Actor::Page { page: ours.clone(), member: w.owner.clone() };
    let set = w.ok(view.clone(), set_badge(&ours, Some(count(3))));
    assert_eq!(events_of(&set.events, EventKind::SidebarPageBadgeSet)[0].detail["by"]["page"], json!(ours));
    for not_its_own in [&beside, &theirs] {
        assert!(not_found(&w.refused(view.clone(), set_badge(not_its_own, Some(count(3)))), RowKind::SidebarPage));
        assert_eq!(page(&w, not_its_own).badge, None);
    }
    // Nothing else of itself is the View's to change.
    assert!(matches!(w.refused(view.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { title: Some("Mine".into()), ..meta(&ours) })), Rejected::NotAllowed { .. }));
    // Hidden, it runs nothing and sets nothing; its badge is kept for when it is back.
    w.ok(member.clone(), Command::SidebarPageArchive(SidebarPageOn { page: ours.clone() }));
    assert!(not_found(&w.refused(view, set_badge(&ours, None)), RowKind::SidebarPage));
    assert_eq!(page(&w, &ours).badge, Some(count(3)));

    let forecast = deliverable(&mut w, Some(&launch), "Forecast.xlsx", SHEET);
    let (pinned, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &forecast))));
    assert!(says(&w.refused(member, set_badge(&pinned, Some(count(3)))), "does not support a badge"));
}

// ---- Settings of a page's own ----

fn customize(page: &SidebarPageId, set: serde_json::Value) -> SidebarPageCustomize {
    SidebarPageCustomize { page: page.clone(), set: serde_json::from_value(set).unwrap(), clear: false, expected_rev: None }
}

/// The values chosen for a page's settings, and their revision.
fn chosen(w: &World, id: &SidebarPageId) -> (serde_json::Value, u64) {
    let page = page(w, id);
    let rev = page.customized_rev();
    if let Some(custom) = &page.custom {
        assert_eq!((custom.rev, page.custom_rev), (rev, rev), "one revision, said alike");
    }
    (page.custom.map_or(json!({}), |custom| json!(custom.values)), rev)
}

#[test]
fn a_views_settings_are_changed_key_by_key_and_nothing_else_of_it_changes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds");
    let me = World::agent(&worker);
    let (id, ..) = page_of(&w.ok(me.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "prs", 1))));
    let made = page(&w, &id);
    assert_eq!(made.custom, None);

    w.now += 60_000;
    let set = w.ok(me.clone(), Command::SidebarPageCustomize(customize(&id, json!({ "start": "proof", "owners": ["Ana"], "stale_days": 7 }))));
    let told = events_of(&set.events, EventKind::SidebarPageCustomized);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].detail, json!({ "page": id, "project": launch, "rev": 1, "set": ["owners", "stale_days", "start"], "removed": [], "by": me }), "their ids alone, never a value");
    let now = page(&w, &id);
    let custom = now.custom.clone().unwrap();
    assert_eq!((json!(custom.values), &custom.by, custom.at, custom.rev), (json!({ "owners": ["Ana"], "stale_days": 7, "start": "proof" }), &me, w.now, 1));
    // No edit of the View: its version, bundle, history, author and when it
    // was last updated stay.
    assert_eq!(SidebarPage { custom: None, custom_rev: 0, rev: made.rev, ..now.clone() }, made);

    // By key: the rest stay. `null` puts one back.
    let member = w.member();
    let set = w.ok(member.clone(), Command::SidebarPageCustomize(customize(&id, json!({ "start": "all", "owners": null, "never_set": null }))));
    let told = &events_of(&set.events, EventKind::SidebarPageCustomized)[0].detail;
    assert_eq!((&told["set"], &told["removed"], &told["rev"]), (&json!(["start"]), &json!(["owners"]), &json!(2)));
    assert_eq!(chosen(&w, &id), (json!({ "stale_days": 7, "start": "all" }), 2));
    assert_eq!(page(&w, &id).custom.unwrap().by, member);

    // The same again: nothing written, nobody told.
    let (rev, same) = (page(&w, &id).rev, w.ok(me.clone(), Command::SidebarPageCustomize(customize(&id, json!({ "start": "all", "owners": null })))));
    assert!(same.events.is_empty() && page(&w, &id).rev == rev);

    // A new version, a revert and a move keep what was chosen.
    let kept = chosen(&w, &id);
    w.ok(me.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "prs", 2)));
    assert_eq!((chosen(&w, &id), page(&w, &id).version), (kept.clone(), 2));
    w.ok(me.clone(), Command::SidebarPageRevert(SidebarPageRevert { page: id.clone(), version: Some(1) }));
    assert_eq!((chosen(&w, &id), page(&w, &id).version, page(&w, &id).versions.len()), (kept.clone(), 3, 3));
    w.ok(member.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { home: true, ..meta(&id) }));
    assert_eq!(chosen(&w, &id), kept);

    // `clear` puts all back first, then sets; with nothing left the row says none.
    w.ok(member.clone(), Command::SidebarPageCustomize(SidebarPageCustomize { clear: true, ..customize(&id, json!({ "compact": true })) }));
    assert_eq!(chosen(&w, &id), (json!({ "compact": true }), 3));
    let gone = w.ok(member.clone(), Command::SidebarPageCustomize(SidebarPageCustomize { clear: true, ..customize(&id, json!({})) }));
    let told = &events_of(&gone.events, EventKind::SidebarPageCustomized)[0].detail;
    assert_eq!((&told["rev"], &told["removed"]), (&json!(4), &json!(["compact"])));
    assert_eq!((page(&w, &id).custom, chosen(&w, &id).1), (None, 4), "none chosen, and its revision goes on");
    // Nothing to put back: nothing written, and no revision of it.
    for nothing in [SidebarPageCustomize { clear: true, ..customize(&id, json!({})) }, customize(&id, json!({ "compact": null }))] {
        assert!(w.ok(member.clone(), Command::SidebarPageCustomize(nothing)).events.is_empty());
    }
    assert_eq!(chosen(&w, &id), (json!({}), 4));
}

/// A change made from what was read before a reset is refused after it: the
/// revision of a View's settings goes on through one, never back to what
/// somebody read (`expected_rev`).
#[test]
fn a_change_read_before_a_reset_never_passes_for_one_read_after_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let stale = |refused: Rejected, at: u64, said: u64| assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains(&format!("at revision {at}, not {said}"))), "{refused:?}");
    let resets = |id: &SidebarPageId| [SidebarPageCustomize { clear: true, ..customize(id, json!({})) }, customize(id, json!({ "start": null }))];
    for n in 0..2 {
        let (id, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), &format!("prs-{n}"), 1))));
        let at = |rev: u64, set: serde_json::Value| Command::SidebarPageCustomize(SidebarPageCustomize { expected_rev: Some(rev), ..customize(&id, set) });
        w.ok(member.clone(), at(0, json!({ "start": "all" })));
        assert_eq!(chosen(&w, &id), (json!({ "start": "all" }), 1));
        w.ok(member.clone(), Command::SidebarPageCustomize(resets(&id)[n].clone()));
        assert_eq!((page(&w, &id).custom, chosen(&w, &id)), (None, (json!({}), 2)));
        // Read when nothing was ever chosen, and read before the reset.
        stale(w.refused(member.clone(), at(0, json!({ "start": "proof" }))), 2, 0);
        stale(w.refused(member.clone(), at(1, json!({ "start": "proof" }))), 2, 1);
        // Read after it.
        w.ok(member.clone(), at(2, json!({ "start": "proof" })));
        assert_eq!(chosen(&w, &id), (json!({ "start": "proof" }), 3));
        stale(w.refused(member.clone(), at(1, json!({ "start": "all" }))), 3, 1);
        stale(w.refused(member.clone(), at(2, json!({ "start": "all" }))), 3, 2);
        // An update keeps it, chosen or not.
        w.ok(member.clone(), Command::SidebarPageCustomize(resets(&id)[n].clone()));
        w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), &format!("prs-{n}"), 2)));
        assert_eq!(chosen(&w, &id), (json!({}), 4));
    }
}

#[test]
fn a_change_of_settings_says_the_revision_it_read_and_is_held_to_its_size_and_shape() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let (id, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "prs", 1))));
    let at = |rev: u64, set: serde_json::Value| Command::SidebarPageCustomize(SidebarPageCustomize { expected_rev: Some(rev), ..customize(&id, set) });

    assert!(matches!(w.refused(member.clone(), at(1, json!({ "start": "all" }))), Rejected::Conflict { reason } if reason.contains("at revision 0, not 1")));
    w.ok(member.clone(), at(0, json!({ "start": "all" })));
    assert!(matches!(w.refused(member.clone(), at(0, json!({ "start": "proof" }))), Rejected::Conflict { reason } if reason.contains("at revision 1, not 0")));
    w.ok(member.clone(), at(1, json!({ "start": "proof" })));
    let kept = (json!({ "start": "proof" }), 2);
    assert_eq!(chosen(&w, &id), kept);

    for (bad, why) in [
        (json!({ "Start": "all" }), "a setting's id is lowercase"),
        (json!({ "a".repeat(33): "all" }), "a setting's id is lowercase"),
        (json!({ "Start": null }), "a setting's id is lowercase"),
        (json!({ "start": { "of": "it" } }), "a yes or no, a number, text, or a list of texts"),
        (json!({ "start": [1] }), "a yes or no, a number, text, or a list of texts"),
        (json!({}), "say what to change"),
        (json!({ "note": "x".repeat(SIDEBAR_PAGE_CUSTOM_MOST) }), "at most 8 KiB in all"),
    ] {
        assert!(says(&w.refused(member.clone(), Command::SidebarPageCustomize(customize(&id, bad.clone()))), why), "{bad}");
    }
    assert_eq!(chosen(&w, &id), kept, "nothing of a refused change is kept");
    // Counted together, to the byte: `{"note":"…","start":"proof"}`.
    let room = SIDEBAR_PAGE_CUSTOM_MOST - json!({ "note": "", "start": "proof" }).to_string().len();
    assert!(says(&w.refused(member.clone(), Command::SidebarPageCustomize(customize(&id, json!({ "note": "x".repeat(room + 1) })))), "at most 8 KiB in all"));
    w.ok(member, Command::SidebarPageCustomize(customize(&id, json!({ "note": "x".repeat(room) }))));
}

/// Settings are changed by whoever may rename the View: never across a
/// wall, never by the View itself, and a pin has none.
#[test]
fn a_views_settings_are_changed_by_who_may_rename_it_and_never_by_itself() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let other = w.project("Other");
    let member = w.member();
    let (ours, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "ours", 1))));
    let change = |page: &SidebarPageId| Command::SidebarPageCustomize(customize(page, json!({ "start": "all" })));

    let elsewhere = w.thread(Some(&other), "Elsewhere");
    let why = w.refused(World::agent(&elsewhere), change(&ours));
    assert!(not_found(&why, RowKind::SidebarPage));
    assert_eq!(why, w.refused(World::agent(&elsewhere), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { title: Some("Mine".into()), ..meta(&ours) })), "as its rename is");

    let view = Actor::Page { page: ours.clone(), member: w.owner.clone() };
    assert!(matches!(w.refused(view, change(&ours)), Rejected::NotAllowed { .. }));
    assert_eq!(page(&w, &ours).custom, None);

    let forecast = deliverable(&mut w, Some(&launch), "Forecast.xlsx", SHEET);
    let (pinned, ..) = page_of(&w.ok(member.clone(), Command::SidebarPageUpsert(pin(Some(&launch), &forecast))));
    assert!(says(&w.refused(member, change(&pinned)), "does not support settings"));
}

#[test]
fn a_page_wears_an_icon_of_its_own_beside_its_standard_one() {
    use SidebarPageCustomIconInput as Input;
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Builds");
    let me = World::agent(&worker);
    let github = || Input::Brand { brand: "github".into() };
    let (id, ..) = page_of(&w.ok(me.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { custom_icon: Some(github()), ..publish(Some(&launch), "prs", 1) })));
    let made = page(&w, &id);
    assert_eq!((made.icon.as_str(), &made.icon_custom), ("kanban", &Some(SidebarPageCustomIcon::Brand { brand: "github".into() })));

    let wear = |own: Input| Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { custom_icon: Some(own), ..meta(&id) });
    // An SVG is kept as its shapes alone.
    let drawn = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><!-- mine --><path id=\"a\" d=\"M4 4h16\" stroke=\"currentcolor\"/></svg>";
    w.ok(me.clone(), wear(Input::Svg { svg: drawn.into() }));
    let Some(SidebarPageCustomIcon::Svg { svg }) = page(&w, &id).icon_custom else { panic!("an SVG") };
    assert_eq!(svg, "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path d=\"M4 4h16\" stroke=\"currentColor\"/></svg>");
    // A list says there is one, never its text.
    let listed = w.store.sidebar_page_list(&me, &SidebarPageListArgs::default()).unwrap();
    assert_eq!(listed["pages"][0]["icon_custom"], json!({ "kind": "svg" }), "{listed}");
    // A rename, or a publish that says nothing of it, leaves it.
    w.ok(me.clone(), Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { title: Some("Open PRs".into()), icon: Some("table".into()), ..meta(&id) }));
    w.ok(me.clone(), Command::SidebarPageUpsert(publish(Some(&launch), "prs", 2)));
    assert!(matches!(page(&w, &id).icon_custom, Some(SidebarPageCustomIcon::Svg { .. })));
    // Another icon is no new version.
    let version = page(&w, &id).version;
    w.ok(me.clone(), wear(Input::Picture { at: blob(9) }));
    assert_eq!((page(&w, &id).version, page(&w, &id).icon_custom), (version, Some(SidebarPageCustomIcon::Picture { at: blob(9) })));
    // Let go: the standard one again.
    w.ok(me.clone(), wear(Input::None));
    assert_eq!((page(&w, &id).icon_custom, page(&w, &id).icon.as_str()), (None, "kanban"));

    // What the hub never settled, or could never draw, is refused.
    for bad in [
        Input::File { path: "icon.svg".into() },
        Input::Brand { brand: "Not A Slug".into() },
        Input::Picture { at: "https://example.com/a.png".into() },
        Input::Svg { svg: "<svg onload=\"alert(1)\"><path d=\"M0 0\"/></svg>".into() },
    ] {
        assert!(matches!(w.refused(me.clone(), wear(bad.clone())), Rejected::Invalid { .. }), "{bad:?}");
    }
    assert_eq!(page(&w, &id).icon_custom, None);

    // A pin takes one too, as it is made and after.
    let forecast = deliverable(&mut w, Some(&launch), "Forecast.xlsx", SHEET);
    let (pinned, ..) = page_of(&w.ok(me.clone(), Command::SidebarPageUpsert(SidebarPageUpsert { custom_icon: Some(github()), ..pin(Some(&launch), &forecast) })));
    assert!(page(&w, &pinned).icon_custom.is_some());
    w.ok(me, Command::SidebarPageUpdateMeta(SidebarPageUpdateMeta { custom_icon: Some(Input::None), ..meta(&pinned) }));
    assert_eq!(page(&w, &pinned).icon_custom, None);
}

/// A pin is named in a message only to a thread that sees what it pins, as
/// it is read; and no View at all to a contact's conversation. Each refused
/// as one that is not there, so its title is told to nobody it is kept from.
#[test]
fn a_reference_names_a_pin_only_to_who_sees_it_and_nothing_to_a_contact() {
    use pill_proto::attach::{RefKind, Reference, SendAttached};
    let (mut w, path) = on_disk("view-refs");
    let shop = w.project("Shop");
    let other = w.project("Ops");
    let worker = w.thread(Some(&shop), "Builds the shop");
    let elsewhere = w.thread(Some(&other), "Runs the servers");
    let contact = w.thread(None, "Maya on iMessage");
    rewrite_thread(&w, &path, &contact, |row| row.assistant = Some(session("Maya")));
    let mut registered = |project: Option<&ProjectId>, name: &str| -> DeliverableId {
        let args = DeliverableRegister {
            project: project.cloned(),
            name: Some(name.into()),
            media_type: Some("text/markdown".into()),
            source: Some(DeliverableSource::Artifact { attachment: AttachmentId::from_ulid(ulid::Ulid::new()) }),
            ..Default::default()
        };
        match w.ok(w.member(), Command::DeliverableRegister(args)).output {
            Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable, .. } } => deliverable,
            other => panic!("not a registration: {other:?}"),
        }
    };
    let plan = registered(Some(&shop), "Shop plan.md");
    let private = registered(None, "Owner's private plan.md");
    let mut pinned = |project: Option<&ProjectId>, deliverable: &DeliverableId| page_of(&w.ok(w.member(), Command::SidebarPageUpsert(SidebarPageUpsert { deliverable: Some(deliverable.clone()), project: project.cloned(), home: project.is_none(), ..Default::default() }))).0;
    let plan_pin = pinned(Some(&shop), &plan);
    let private_pin = pinned(None, &private);
    let errands = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(publish(None, "errands", 4)))).0;
    let spec = wiki_doc(&mut w, &shop, "spec", "Spec");
    let spec_pin = page_of(&w.ok(w.member(), Command::SidebarPageUpsert(wiki_pin(&spec)))).0;
    let named = |w: &mut World, to: &ThreadId, id: &SidebarPageId| -> bool {
        let send = SendAttached {
            thread: to.clone(),
            text: "See".into(),
            notes: Vec::new(),
            refs: vec![Reference { kind: RefKind::View, id: id.to_string() }],
            events: Vec::new(),
            steer: false,
            mentions: Vec::new(),
            attachments: Vec::new(),
            files: Vec::new(),
            stored: Vec::new(),
            promoted_files: Vec::new(),
            execution_target: None,
            draft: None,
        };
        match w.send(w.member(), Command::ThreadSendAttached(send)) {
            Ok(_) => true,
            Err(refused) => {
                assert!(not_found(&refused, RowKind::SidebarPage), "{refused:?}");
                false
            }
        }
    };
    for (to, want, whose) in [(&worker, [true, false, true, true], "the project's own"), (&elsewhere, [false, false, true, false], "another project's"), (&contact, [false; 4], "a contact's")] {
        for (id, want) in [&plan_pin, &private_pin, &errands, &spec_pin].into_iter().zip(want) {
            assert_eq!(named(&mut w, to, id), want, "{} to {whose} thread", page(&w, id).title);
            // The hub resolves a chip of it for that thread by the same word.
            assert_eq!(w.store.sidebar_page_named_to(&World::agent(to), &page(&w, id)).unwrap(), want, "{} as {whose} thread", page(&w, id).title);
        }
    }
    for id in [&plan_pin, &private_pin, &errands, &spec_pin] {
        assert!(w.store.sidebar_page_named_to(&w.member(), &page(&w, id)).unwrap(), "the member is told of every page");
        assert!(!w.store.sidebar_page_named_to(&Actor::Outside { name: "ci".into() }, &page(&w, id)).unwrap());
    }
}
