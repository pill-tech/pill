//! A lineage, and the index's lineage filters, never name a thread the
//! assistant holds from the caller (#7127 O1): the owner's assistant thread
//! and a contact's conversation, live or removed, are left out of the
//! `parent`, `root` and `ancestors` of open work an open worker, a Home
//! thread or an open Hive reads (`work_history`, `recall.search`,
//! `threads.index`), and `threads.index` filtered by `root_thread`,
//! `parent_thread`, `descendant_of` or `ancestor_of` naming one finds what
//! a filter naming no thread finds: nothing (`registry::Viewer::sees_id`).
//! The member, and the owner's assistant itself, still read every lineage
//! whole; a parent the caller may see still shows.
//!
//! Run with `cargo test -p pill-record --test assistant assistant_lineage_oracle::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::reads::*;
use pill_proto::*;

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const MAYA_PHONE: &str = "+15550111";
const GHOST: &str = "thr_01JD0000000000000000000000";
const WORDS: &str = "lantern";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

fn register(w: &mut World, thread: &ThreadId, title: &str) {
    w.ok(
        w.member(),
        Command::ThreadRegister(ThreadRegister {
            thread: Some(thread.clone()),
            title: title.into(),
            short_desc: format!("{title}, by {WORDS} light."),
            focus_paths: Some(Vec::new()),
            lineage_note: None,
            reason: None,
            expect_revision: None,
        }),
    );
}

/// A thread the member starts under `parent`, as it came from it.
fn under(w: &mut World, project: Option<&ProjectId>, title: &str, parent: &ThreadId, parent_as: ParentAs) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as });
    create.origin = Some(ThreadOrigin::Thread { thread: parent.clone() });
    let thread = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    register(w, &thread, title);
    thread
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let compartment = made::<CompartmentId>(&w.ok(
        w.member(),
        Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name}'s"), sealed: true }),
    ));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(compartment) }));
    project
}

struct Setup {
    w: World,
    /// An open project's worker and its Hive; a thread outside any project.
    worker: ThreadId,
    hive: ThreadId,
    home: ThreadId,
    /// The owner's assistant thread, and Maya's conversation.
    owners: ThreadId,
    maya: ThreadId,
    /// Open work of the project under the owner's assistant (`brief`), a
    /// hand-off of that (`step`), and open work under Maya's conversation.
    brief: ThreadId,
    step: ThreadId,
    for_maya: ThreadId,
    /// A helper of the open worker: a parent every caller here may see.
    beside: ThreadId,
    /// A sealed thread, and work of an open project under it.
    audit: ThreadId,
    crossed: ThreadId,
}

fn setup() -> Setup {
    let mut w = World::new();
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:17".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at("phone", OWNER_PHONE)),
            ..ChannelAdd::default()
        }),
    );
    let owners = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread");
    let guests = w.place("Guests", 4);
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", MAYA_PHONE), "hi it's Maya", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == MAYA_PHONE).expect("her request").id;
    let contact: ContactId = made(&w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(guests)),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    let maya = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact))
        .expect("her conversation")
        .id;

    let launch = w.project("Spring launch");
    let client_a = sealed_project(&mut w, "Client A");
    let worker = w.thread(Some(&launch), "Print quotes");
    register(&mut w, &worker, "Print quotes");
    let hive = w.hive(&launch);
    let home = w.thread(None, "Setting up");
    let brief = under(&mut w, Some(&launch), "Owner's brief", &owners, ParentAs::Helper);
    let step = under(&mut w, Some(&launch), "Brief follow-up", &brief, ParentAs::Handoff);
    let for_maya = under(&mut w, Some(&launch), "Maya's venue", &maya, ParentAs::Handoff);
    let beside = under(&mut w, Some(&launch), "Quote check", &worker, ParentAs::Helper);
    let audit = w.thread(Some(&client_a), "Audit");
    register(&mut w, &audit, "Audit");
    let crossed = under(&mut w, Some(&launch), "Crossed", &audit, ParentAs::Handoff);
    Setup { w, worker, hive, home, owners, maya, brief, step, for_maya, beside, audit, crossed }
}

/// The lineage a caller reads of `of`, from each of the three reads that
/// give one, all three asserted alike: `work_history`, `recall.search`
/// (its hit for the thread) and `threads.index` (its entry).
fn lineages(w: &World, by: &Actor, of: &ThreadId) -> ThreadLineage {
    let history = w.store.work_history(by, of).unwrap_or_else(|why| panic!("{by:?} reads the history of {of}: {why}")).expect("remembered");
    let filter = RecallFilter { project: Some(OneOrMany::One(ALL_PROJECTS.into())), ..RecallFilter::default() };
    let hits = w.store.registry_search(by, WORDS, &filter, 100).unwrap();
    let hit = hits.iter().find(|hit| &hit.thread == of).unwrap_or_else(|| panic!("{by:?} finds {of} in Memory"));
    let index = w.store.threads_index(by, &ThreadsIndexArgs { all_projects: true, limit: 200, include_self: true, ..ThreadsIndexArgs::default() }, w.now).unwrap();
    let entry = index.threads.iter().find(|e| &e.thread == of).unwrap_or_else(|| panic!("{by:?} finds {of} in the index"));
    assert_eq!(hit.registration.lineage, history.lineage, "{by:?}: {of}: Memory's search and its history read apart");
    assert_eq!(entry.lineage, history.lineage, "{by:?}: {of}: the index and its history read apart");
    history.lineage
}

/// Nothing a caller reads by words, by the index or by name names any of
/// `hidden`.
fn names_none(w: &World, by: &Actor, of: &[&ThreadId], hidden: &[&ThreadId], who: &str) {
    let filter = RecallFilter { project: Some(OneOrMany::One(ALL_PROJECTS.into())), ..RecallFilter::default() };
    let mut said = serde_json::to_string(&w.store.registry_search(by, WORDS, &filter, 100).unwrap()).unwrap();
    let index = w.store.threads_index(by, &ThreadsIndexArgs { all_projects: true, limit: 200, include_self: true, ..ThreadsIndexArgs::default() }, w.now).unwrap();
    said.push_str(&serde_json::to_string(&index).unwrap());
    for thread in of {
        said.push_str(&serde_json::to_string(&w.store.work_history(by, thread).unwrap()).unwrap());
    }
    for kept in hidden {
        assert!(!said.contains(kept.as_str()), "{who} is told of {kept}: {said}");
    }
}

/// The lineage of a thread with `ancestors` the caller may see, top-most
/// first: none, it is a root.
fn rooted(lineage: &ThreadLineage, own: &ThreadId, ancestors: &[&ThreadId], what: &str) {
    let want: Vec<ThreadId> = ancestors.iter().map(|t| (*t).clone()).collect();
    assert_eq!(lineage.ancestors, want, "{what}: ancestors");
    assert_eq!(lineage.root, want.first().cloned().unwrap_or_else(|| own.clone()), "{what}: root");
    assert_eq!(lineage.parent, want.last().cloned(), "{what}: parent");
    if lineage.parent.is_none() {
        assert_eq!(lineage.parent_as, None, "{what}: parent_as");
    }
    assert_eq!(lineage.depth as usize, want.len(), "{what}: depth");
}

fn index(w: &World, by: &Actor, set: impl FnOnce(&mut ThreadsIndexArgs)) -> Vec<ThreadId> {
    let mut args = ThreadsIndexArgs { all_projects: true, limit: 200, include_self: true, ..ThreadsIndexArgs::default() };
    set(&mut args);
    let found = w.store.threads_index(by, &args, w.now).unwrap_or_else(|why| panic!("{by:?}: {why}"));
    let mut ids: Vec<ThreadId> = found.threads.into_iter().map(|e| e.thread).collect();
    ids.sort();
    ids
}

/// Each lineage filter naming `kept` finds, for `by`, exactly what one
/// naming no thread finds: nothing.
fn filters_find_nothing(w: &World, by: &Actor, kept: &ThreadId, who: &str, what: &str) {
    let ghost = ThreadId::parse(GHOST).unwrap();
    type Set = fn(&mut ThreadsIndexArgs, ThreadId);
    let filters: [(&str, Set); 4] = [
        ("root_thread", |a, t| a.root_thread = Some(t)),
        ("parent_thread", |a, t| a.parent_thread = Some(t)),
        ("descendant_of", |a, t| a.descendant_of = Some(t)),
        ("ancestor_of", |a, t| a.ancestor_of = Some(t)),
    ];
    for (name, set) in filters {
        let named = index(w, by, |a| set(a, kept.clone()));
        let missing = index(w, by, |a| set(a, ghost.clone()));
        assert!(missing.is_empty(), "{who}: `{name}` naming no thread found {missing:?}");
        assert_eq!(named, missing, "{who}: `{name}` naming {what} tells it from no thread");
    }
}

/// itm_01M9JFXCNW8H0KR3MG5MY1TM6C (#7127 O1): open work started under the
/// owner's assistant thread (or a contact's conversation) named it as its
/// parent, root and ancestor to every thread that could read that work,
/// and `threads.index` filtered by it found its children. Now it is left
/// out, as a sealed thread is.
#[test]
fn open_work_under_the_assistant_never_names_it() {
    let s = setup();
    let callers = [("an open worker", &s.worker), ("a Home thread", &s.home), ("an open Hive", &s.hive), ("the hand-off itself", &s.step)];
    for (who, by) in callers {
        let reader = World::agent(by);
        // The premise: the assistant's threads are held from the caller.
        let held = s.w.store.assistant_held_from(by).unwrap();
        assert!(held.contains(&s.owners) && held.contains(&s.maya), "the premise: {who} is held from the assistant's");
        assert!(!held.contains(&s.brief) && !held.contains(&s.for_maya), "the premise: the work under them is work");

        rooted(&lineages(&s.w, &reader, &s.brief), &s.brief, &[], &format!("{who}: under the owner's assistant"));
        rooted(&lineages(&s.w, &reader, &s.step), &s.step, &[&s.brief], &format!("{who}: a hand-off under it"));
        rooted(&lineages(&s.w, &reader, &s.for_maya), &s.for_maya, &[], &format!("{who}: under a contact's conversation"));
        names_none(&s.w, &reader, &[&s.brief, &s.step, &s.for_maya], &[&s.owners, &s.maya], who);

        for (what, kept) in [("the owner's assistant thread", &s.owners), ("a contact's conversation", &s.maya)] {
            filters_find_nothing(&s.w, &reader, kept, who, what);
        }
        // An open thread it sees: its ancestors are those it may see.
        assert_eq!(index(&s.w, &reader, |a| a.ancestor_of = Some(s.step.clone())), vec![s.brief.clone()], "{who}");
        assert_eq!(index(&s.w, &reader, |a| a.descendant_of = Some(s.brief.clone())), vec![s.step.clone()], "{who}");
    }
    // Its own ancestors, as the hand-off reads them relative to itself.
    let step = World::agent(&s.step);
    assert_eq!(index(&s.w, &step, |a| a.relation = Some(LineageRelation::Ancestors)), vec![s.brief.clone()]);
}

/// What a caller may see still reads whole: the member and the owner's
/// assistant read the assistant in each lineage and find its children by
/// it; a parent an open caller sees still shows; a sealed one does not.
#[test]
fn a_lineage_the_caller_may_see_still_reads_whole() {
    let s = setup();
    for (who, by) in [("the member", s.w.member()), ("the owner's assistant", World::agent(&s.owners))] {
        let brief = s.w.store.work_history(&by, &s.brief).unwrap().expect("remembered").lineage;
        rooted(&brief, &s.brief, &[&s.owners], &format!("{who}: the brief"));
        let step = s.w.store.work_history(&by, &s.step).unwrap().expect("remembered").lineage;
        rooted(&step, &s.step, &[&s.owners, &s.brief], &format!("{who}: the hand-off"));
        let mut under_owners = vec![s.brief.clone(), s.step.clone()];
        under_owners.sort();
        assert_eq!(index(&s.w, &by, |a| a.descendant_of = Some(s.owners.clone())), under_owners, "{who}");
        assert_eq!(index(&s.w, &by, |a| a.root_thread = Some(s.owners.clone())).iter().filter(|t| under_owners.contains(t)).count(), 2, "{who}");
        assert_eq!(index(&s.w, &by, |a| a.parent_thread = Some(s.owners.clone())), vec![s.brief.clone()], "{who}");
        assert!(index(&s.w, &by, |a| a.ancestor_of = Some(s.step.clone())).contains(&s.brief), "{who}");
    }
    // The member reads Maya's conversation in the lineage of work under it.
    let for_maya = s.w.store.work_history(&s.w.member(), &s.for_maya).unwrap().expect("remembered").lineage;
    rooted(&for_maya, &s.for_maya, &[&s.maya], "the member: under Maya's conversation");
    assert_eq!(index(&s.w, &s.w.member(), |a| a.parent_thread = Some(s.maya.clone())), vec![s.for_maya.clone()]);

    for (who, by) in [("an open worker", &s.worker), ("a Home thread", &s.home), ("an open Hive", &s.hive)] {
        let reader = World::agent(by);
        // A parent it may see: shown, and found by. (The worker came from
        // its project's Hive, so the helper's lineage is the member's whole.)
        let whole = s.w.store.work_history(&s.w.member(), &s.beside).unwrap().expect("remembered").lineage;
        assert_eq!(whole.parent.as_ref(), Some(&s.worker), "the premise: the worker is its parent");
        let seen: Vec<&ThreadId> = whole.ancestors.iter().collect();
        rooted(&lineages(&s.w, &reader, &s.beside), &s.beside, &seen, &format!("{who}: a worker's helper"));
        assert_eq!(index(&s.w, &reader, |a| a.parent_thread = Some(s.worker.clone())), vec![s.beside.clone()], "{who}");
        // A sealed one stays out of sight, as before: work under it takes
        // its compartment's reach, so is not read at all, and no filter
        // naming the sealed thread finds anything.
        assert!(s.w.store.work_history(&reader, &s.crossed).is_err(), "{who}: work under a sealed thread is out of sight");
        filters_find_nothing(&s.w, &reader, &s.audit, who, "a sealed thread");
    }
}

/// A removed assistant thread is held as a live one is: work started
/// from a helper of Maya's conversation outside any project still names
/// both in its lineage once both are removed (`registry::any_thread`), and
/// neither shows to an open caller, the helper told hers through her
/// removed row (`assistant::holds_removed_from`). A hand-off the helper
/// left behind stays hers (`#12567`): tagged with her and held from every
/// open caller, never work for standing alone. The member still reads
/// every one of them.
#[test]
fn a_removed_assistant_thread_is_held_as_a_live_one() {
    let mut s = setup();
    let hers = s.w.store.find::<Thread>(s.maya.as_str()).unwrap().and_then(|t| t.assistant).expect("her tag").contact_id;
    // A helper of Maya's conversation outside any project (hers, through
    // her), work handed off from it there, and work the member started
    // from it with no parent (work by its own row, its lineage alone
    // naming where it came from).
    let errand = under(&mut s.w, None, "Maya's errand", &s.maya, ParentAs::Helper);
    let after = under(&mut s.w, None, "After the errand", &errand, ParentAs::Handoff);
    let alone = {
        let mut create = new_thread(None, "Errand notes");
        create.origin = Some(ThreadOrigin::Thread { thread: errand.clone() });
        let thread = made(&s.w.ok(s.w.member(), Command::ThreadCreate(create)));
        register(&mut s.w, &thread, "Errand notes");
        thread
    };
    let held = s.w.store.assistant_held_from(&s.worker).unwrap();
    assert!(held.contains(&errand) && held.contains(&after), "the premise: her helper and its hand-off are hers");
    assert!(!held.contains(&alone), "the premise: work started from her helper with no parent is work");
    let whole = s.w.store.work_history(&s.w.member(), &alone).unwrap().expect("remembered").lineage;
    rooted(&whole, &alone, &[&s.maya, &errand], "the member: from her helper");
    // Removing her conversation removes its helper; the hand-off stays,
    // as its own, and still came from it.
    s.w.ok(s.w.member(), Command::ThreadRemove(OnThread { thread: s.maya.clone() }.into()));
    for gone in [&s.maya, &errand] {
        assert!(s.w.store.find::<Thread>(gone.as_str()).unwrap().is_none(), "the premise: {gone} is removed");
    }
    let row = s.w.store.find::<Thread>(after.as_str()).unwrap().expect("the hand-off stays");
    assert_eq!(row.parent, None, "the premise: the hand-off stands alone");
    assert_eq!(row.assistant.as_ref().map(|tag| &tag.contact_id), Some(&hers), "the hand-off stays hers, tagged with her");
    let row = s.w.store.find::<Thread>(alone.as_str()).unwrap().expect("the work stays");
    assert_eq!((row.parent.as_ref(), row.project.as_ref(), row.assistant.as_ref()), (None, None, None), "the premise: work outside any project");
    for of in [&after, &alone] {
        let whole = s.w.store.work_history(&s.w.member(), of).unwrap().expect("remembered").lineage;
        rooted(&whole, of, &[&s.maya, &errand], &format!("the member: {of} through both removed rows"));
    }

    for (who, by) in [("an open worker", &s.worker), ("a Home thread", &s.home), ("an open Hive", &s.hive)] {
        let held = s.w.store.assistant_held_from(by).unwrap();
        assert!(held.contains(&after), "{who}: her hand-off, alone, is held");
        assert!(!held.contains(&alone), "{who}: the work started from her helper is work");
        let reader = World::agent(by);
        assert!(!matches!(s.w.store.work_history(&reader, &after), Ok(Some(_))), "{who} is given the history of her hand-off");
        rooted(&lineages(&s.w, &reader, &alone), &alone, &[], &format!("{who}: after two removed assistant threads"));
        names_none(&s.w, &reader, &[&alone], &[&s.maya, &errand, &after], who);
        filters_find_nothing(&s.w, &reader, &s.maya, who, "a removed contact's conversation");
        filters_find_nothing(&s.w, &reader, &errand, who, "a removed helper of one");
    }
    // The member still finds the hand-off and the work by either.
    let mut both = vec![after.clone(), alone.clone()];
    both.sort();
    for kept in [&s.maya, &errand] {
        assert_eq!(index(&s.w, &s.w.member(), |a| a.descendant_of = Some(kept.clone())), both, "the member: descendants of {kept}");
    }
}

fn ghost_page() -> PageId {
    PageId::parse(GHOST_PAGE).unwrap()
}

const GHOST_PAGE: &str = "pag_01JD0000000000000000000000";

fn note_on(page: &PageId) -> Command {
    Command::NoteAdd(NoteAdd { retention_sources: Default::default(), id: None, page: page.clone(), version: None, anchor: String::new(), kind: NoteKind::Text, body: "Looks right.".into() })
}

/// An ask of `by`'s that brings `page` to read.
fn ask_bringing(by: &ThreadId, page: &PageId) -> Command {
    let mut part: NewPart = serde_json::from_value(PartKind::Approve.example()).expect("an example is a part");
    part.id = Some("p1".into());
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(by.clone()),
        to: None,
        title: "Go ahead with the plan?".into(),
        attachments: vec![Attachment::Page { page: page.clone(), note: "The plan".into() }],
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![part],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

/// A refusal of the page kept from the caller and one of a page id that
/// names nothing read the same, word for word and as JSON, once each names
/// the id it was given.
fn page_refusals_alike(kept: &Rejected, kept_id: &PageId, missing: &Rejected, what: &str) {
    for (refused, id) in [(kept, kept_id.as_str()), (missing, GHOST_PAGE)] {
        match refused {
            Rejected::NotFound { row } => {
                assert_eq!(row.kind, RowKind::Page, "{what}");
                assert_eq!(row.id, id, "{what}");
            }
            other => panic!("{what}: refused as {other:?}, not as no page"),
        }
    }
    let json = |r: &Rejected| serde_json::to_string(r).unwrap();
    assert_eq!(
        format!("{kept} | {kept:?} | {}", json(kept)).replace(kept_id.as_str(), "<id>"),
        format!("{missing} | {missing:?} | {}", json(missing)).replace(GHOST_PAGE, "<id>"),
        "{what}: a hidden page and a missing one read apart"
    );
}

/// Review 1 #8011 M3: a page of the owner's assistant thread, kept in an
/// open project, is held from that project's work as its thread is
/// (`reduce::page::sees_page_on` through `Viewer::sees_id`). Memory's page
/// search leaves it out and never names the thread, and noting it or
/// bringing it to an ask reads as no page at all. The member and the
/// owner's assistant still read and note it; a page of a thread the caller
/// sees still reads.
#[test]
fn a_page_of_the_owners_assistant_reads_as_no_page_to_open_work() {
    let mut s = setup();
    let launch = s.w.store.find::<Thread>(s.worker.as_str()).unwrap().unwrap().project.expect("the worker's project");
    let blob = |n: u8| format!("sha256:{}", format!("{n:02x}").repeat(32));
    let create = |thread: &ThreadId, title: &str, n: u8| {
        Command::PageCreate(PageCreate { retention_sources: Default::default(), id: None, project: Some(launch.clone()), thread: Some(thread.clone()), title: title.into(), kind: "markdown".into(), content: None, blob: blob(n), inline: false })
    };
    let plan: PageId = made(&s.w.ok(s.w.member(), create(&s.owners, "The owner's launch plan", 1)));
    let quotes: PageId = made(&s.w.ok(s.w.member(), create(&s.worker, "Print quotes", 2)));
    let page_row = s.w.store.find::<Page>(plan.as_str()).unwrap().unwrap();
    assert_eq!((page_row.project.as_ref(), page_row.thread.as_ref()), (Some(&launch), Some(&s.owners)), "the premise: his thread's page, in the project");

    let pages = |viewer: Option<&ThreadId>| -> Vec<pill_record::PageMeta> {
        let reach = pill_record::CuratedReach {
            member: viewer.is_none(),
            viewer_thread: viewer.cloned(),
            projects: vec![(launch.clone(), 0)],
            ..Default::default()
        };
        s.w.store.recall_pages_meta(&reach, None, None, 100).unwrap()
    };
    let ids = |found: &[pill_record::PageMeta]| -> Vec<PageId> { found.iter().map(|p| p.id.clone()).collect() };

    // The member, and the owner's assistant, find it in Memory.
    assert!(ids(&pages(None)).contains(&plan), "the member finds his assistant's page");
    assert!(ids(&pages(Some(&s.owners))).contains(&plan), "his assistant finds its own page");
    for (who, by) in [("an open worker", &s.worker), ("an open Hive", &s.hive), ("a Home thread", &s.home)] {
        let found = pages(Some(by));
        assert!(!ids(&found).contains(&plan), "{who} finds the owner's assistant's page: {found:?}");
        let said = found.iter().map(|p| format!("{} {:?} {:?} {}", p.id, p.thread, p.project, p.title)).collect::<Vec<_>>().join("\n");
        assert!(!said.contains(s.owners.as_str()), "{who} is told of the owner's assistant thread: {said}");
    }
    // A page of a thread the caller sees still reads.
    for (who, by) in [("an open worker", &s.worker), ("an open Hive", &s.hive)] {
        assert!(ids(&pages(Some(by))).contains(&quotes), "{who} finds the worker's page");
    }

    // Noting it, or bringing it to an ask: no such page, word for word.
    for (who, by) in [("an open worker", s.worker.clone()), ("an open Hive", s.hive.clone())] {
        let kept = s.w.refused(World::agent(&by), note_on(&plan));
        let missing = s.w.refused(World::agent(&by), note_on(&ghost_page()));
        page_refusals_alike(&kept, &plan, &missing, &format!("{who}: note.add"));
        let kept = s.w.refused(World::agent(&by), ask_bringing(&by, &plan));
        let missing = s.w.refused(World::agent(&by), ask_bringing(&by, &ghost_page()));
        page_refusals_alike(&kept, &plan, &missing, &format!("{who}: ask.raise bringing it"));
        // What it sees, it still notes and brings.
        s.w.ok(World::agent(&by), note_on(&quotes));
        s.w.ok(World::agent(&by), ask_bringing(&by, &quotes));
    }
    // The member notes it, and so does the owner's assistant, its own.
    s.w.ok(s.w.member(), note_on(&plan));
    s.w.ok(World::agent(&s.owners), note_on(&plan));
}
