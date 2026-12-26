//! A project's check-in digest names only the items its own work sees, and,
//! read for a caller, whose owing thread the caller sees too
//! (`check_in::BehindSight::sees`): its stalled claims, its stuck items and
//! the items that need recovery leave out, title, id, role, reason and
//! count alike, one owed by a thread moved behind a sealed wall, by a
//! helper straddling one, by one of the owner's assistant's conversations
//! held from work, or by a live thread hidden from the caller. What the
//! project's work sees stays named: an item owed by no thread (its claim
//! ungoverned however far its thread went), one its own thread owes in an
//! open or a sealed project, and one whose owing thread is gone, even for
//! a caller that sees live threads only. An item the project's work does
//! not see never makes the project active either
//! (`hub::has_open_work_beside`), so it never wakes a periodic check-in
//! that is skipped when inactive; one it sees does.
//!
//! `itm_01M9WQ98S2KEX11KQFN1J42QSP` (`waves/active #15881`).
//!
//! Run with `cargo test -p pill-record --test check_in_sight check_in_unseen_item_isolation::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CheckInDigest, SqliteStore, EVENT_COALESCE_MS};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A claim that runs past every read here.
const LEASE: Millis = 6 * HOUR;
/// A claim let lapse before the digest is read.
const SHORT: Millis = 30 * MINUTE;
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";
const SECRET_ROLE: &str = "Nightjar Cipher Desk";
const SECRET_THREAD: &str = "Nightjar ledger";
const SECRET_REASON: &str = "nightjar vault keys are with the far side";
const HOLD_REASON: &str = "waits on the sign maker";

/// The digest's sections an item's own sight gates, by the label each line
/// of the words starts with.
const SECTIONS: [&str; 4] = ["Failed claims", "Stalled or warm claims", "Stuck (", "Needs recovery"];

// ----------------------------------------------------------------- setup

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A scratch folder, removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A world kept in a file, so a test may write a row as an older record
/// keeps it; its folder goes when the scratch is dropped.
fn file_world(tag: &str) -> (World, PathBuf, Scratch) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pill-check-in-unseen-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scratch = Scratch(dir.clone());
    let db = dir.join("record.db");
    let store = SqliteStore::open(&db).unwrap();
    (World::with(store), db, scratch)
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// A project: its outcome, its workhorse and its Hive discussion.
#[derive(Clone)]
struct Side {
    project: ProjectId,
    outcome: OutcomeId,
    role: RoleId,
}

fn side(w: &mut World, name: &str) -> Side {
    let project = w.project(name);
    let outcome = w.outcome(&project, "The work");
    let role = w.project_role(&project, ProjectRole::Workhorse);
    w.hive(&project);
    Side { project, outcome, role }
}

/// `project` put behind a sealed wall, with a place of its own to run on
/// (and one for open work beside it).
fn seal(w: &mut World, project: &ProjectId) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault.clone()) }));
    let place = w.place("The vault machine", 16);
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet {
            inherit: false,
            target: ReachTarget::Place { place },
            reach: Some(Reach { projects: ProjectReach::Compartments { compartments: vec![vault] }, ..Reach::nowhere() }),
            force: true,
        }),
    );
    w.place("The office machine", 16);
}

/// A workspace role named [`SECRET_ROLE`]: a thread in it may be moved
/// anywhere.
fn secret_role(w: &mut World) -> RoleId {
    w.role(SECRET_ROLE, |_| {})
}

/// An item of `outcome`'s project held by `holder`, never started by the
/// hub: owed by `owner` (under no outcome) when one is given.
fn filed(w: &mut World, outcome: &OutcomeId, title: &str, holder: Holder, owner: Option<&ThreadId>) -> ItemId {
    let mut file = item_under(outcome, title);
    file.holder = Some(holder);
    file.auto_dispatch = Some(false);
    if let Some(owner) = owner {
        file.outcome = None;
        file.thread = Some(owner.clone());
    }
    let item = w.file(w.member(), file).0;
    assert_eq!(w.item(&item).thread.as_ref(), owner, "the premise: owed by {owner:?}");
    item
}

fn claim_for(w: &mut World, by: &ThreadId, item: &ItemId, lease: Millis) {
    w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease }));
    assert_eq!(w.item(item).claim.map(|c| c.thread), Some(by.clone()), "the premise: claimed");
}

fn mark_stuck(w: &mut World, item: &ItemId, reason: &str) {
    w.ok(w.member(), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: item.clone(), reason: reason.into(), epoch: None }));
    assert!(w.item(item).stuck.is_some(), "the premise: stuck");
}

fn move_thread(w: &mut World, thread: &ThreadId, to: &ProjectId) {
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(to.clone()) }));
    assert_eq!(thread_row(w, thread).project.as_ref(), Some(to), "the premise: moved");
}

/// `item` owed by `thread` and under no outcome, as an older record keeps
/// it (no filing puts a project's item on the assistant's conversation).
fn owe_to(w: &World, db: &Path, item: &ItemId, thread: &ThreadId) {
    let raw = rusqlite::Connection::open(db).unwrap();
    let written = raw
        .execute(
            "UPDATE r_item SET thread = ?1, outcome = NULL, body = json_set(body, '$.thread', ?1, '$.outcome', NULL) WHERE id = ?2",
            [thread.as_str(), item.as_str()],
        )
        .unwrap();
    assert_eq!(written, 1);
    drop(raw);
    let row = w.item(item);
    assert_eq!(row.thread.as_ref(), Some(thread), "the premise: owed by the conversation");
    assert_eq!(row.outcome, None, "the premise: under no outcome");
}

/// A thread that is gone, what it owes and claims left as an older record
/// keeps it.
fn forget(w: &World, db: &Path, thread: &ThreadId) {
    let raw = rusqlite::Connection::open(db).unwrap();
    assert_eq!(raw.execute("DELETE FROM r_thread WHERE id = ?", [thread.as_str()]).unwrap(), 1);
    drop(raw);
    assert!(w.store.find::<Thread>(thread.as_str()).unwrap().is_none(), "the premise: gone");
}

fn want_turn(w: &mut World, thread: &ThreadId) -> Output {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap().output
}

fn start(w: &mut World, thread: &ThreadId) {
    assert_eq!(want_turn(w, thread), Output::Started);
    assert_eq!(thread_row(w, thread).state, ThreadState::Running, "the premise: running");
}

fn end(w: &mut World, thread: &ThreadId) {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
}

fn set_at_once(w: &mut World, role: &RoleId, at_once: u32) {
    w.ok(w.member(), command("role.update", json!({ "role": role, "at_once": at_once })));
}

/// Every message waiting in the project's threads taken, as a turn would.
fn drain(w: &mut World, project: &ProjectId) {
    let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project)).collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
}

/// The iMessage line, with the owner's own conversation on it opened: his
/// assistant thread, outside every project.
fn assistant(w: &mut World) -> ThreadId {
    let at = |kind: &str, address: &str| ChannelAddress { kind: kind.into(), address: address.into() };
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at("phone", OWNER_PHONE)),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

// ----------------------------------------------------------------- worlds

/// One item for each gated section: a claim that stays (`stalled`), one
/// let lapse (`needs_recovery`) and one said stuck (`stuck`).
#[derive(Clone)]
struct Trio {
    claimed: ItemId,
    lapsed: ItemId,
    stuck: ItemId,
}

impl Trio {
    fn all(&self) -> [&ItemId; 3] {
        [&self.claimed, &self.lapsed, &self.stuck]
    }
}

/// The titles an owner's items are filed under: `tag` makes them its own.
fn titles(tag: &str) -> [String; 3] {
    [format!("{tag} claimed"), format!("{tag} lapsed"), format!("{tag} stuck")]
}

/// A world whose digest is read: its project, what the project's work
/// sees (`seen`), what it must not (`unseen`, with the words of it never
/// to be said), and its folder.
struct Digested {
    w: World,
    project: ProjectId,
    seen: Trio,
    unseen: Option<(Trio, Vec<String>)>,
    _scratch: Scratch,
}

/// The project's own seen work beside whatever a world adds: an item owed
/// by no thread claimed by its own thread, one claimed and let lapse
/// (after [`lapse`]), and one said stuck.
fn own_controls(w: &mut World, open: &Side) -> Trio {
    let shown = w.thread_in(&open.project, &open.role, "Shown");
    let any = || Holder::Agent { role: None };
    let claimed = filed(w, &open.outcome, "Own claimed", any(), None);
    claim_for(w, &shown, &claimed, LEASE);
    let lapsed = filed(w, &open.outcome, "Own lapsed", any(), None);
    claim_for(w, &shown, &lapsed, SHORT);
    let stuck = filed(w, &open.outcome, "Own stuck", any(), None);
    mark_stuck(w, &stuck, "the venue has not answered");
    Trio { claimed, lapsed, stuck }
}

/// Every short claim let lapse: past [`SHORT`], one tick.
fn lapse(w: &mut World, trios: &[&Trio]) {
    w.pass(SHORT + MINUTE);
    w.tick();
    for trio in trios {
        let row = w.item(&trio.lapsed);
        assert!(row.claim.is_none() && !row.past_claims.is_empty(), "the premise: its claim lapsed: {row:?}");
        assert!(!row.auto_dispatch, "the premise: the hub never starts it again: {row:?}");
        assert!(w.item(&trio.claimed).claim.is_some(), "the premise: the long claim is kept");
    }
    // Past the grace in which the worker Hive was opened with for a lapse
    // places it (`Placers::being_placed`): the digest names it from here.
    w.pass(EVENT_COALESCE_MS);
}

/// Items `owner` owes in `side`'s project, filed while it is there: one
/// it claims for good, one it claims and lets lapse (after [`lapse`]), and
/// one held for `role` it never claims, said stuck for [`SECRET_REASON`].
fn owed_trio(w: &mut World, side: &Side, owner: &ThreadId, role: &RoleId, tag: &str) -> Trio {
    let [t_claimed, t_lapsed, t_stuck] = titles(tag);
    let any = || Holder::Agent { role: None };
    let claimed = filed(w, &side.outcome, &t_claimed, any(), Some(owner));
    claim_for(w, owner, &claimed, LEASE);
    let lapsed = filed(w, &side.outcome, &t_lapsed, any(), Some(owner));
    claim_for(w, owner, &lapsed, SHORT);
    let stuck = filed(w, &side.outcome, &t_stuck, Holder::Agent { role: Some(role.clone()) }, Some(owner));
    mark_stuck(w, &stuck, SECRET_REASON);
    Trio { claimed, lapsed, stuck }
}

fn secrets(trio: &Trio, tag: &str, owner: &ThreadId) -> Vec<String> {
    let mut words: Vec<String> = trio.all().iter().map(|id| id.to_string()).collect();
    words.extend(titles(tag));
    words.extend([owner.to_string(), SECRET_REASON.to_owned()]);
    words
}

/// The premise every unseen item holds: open, in `project`, owed as said.
fn premise(w: &World, trio: &Trio, project: &ProjectId, owner: &ThreadId) {
    for id in trio.all() {
        let row = w.item(id);
        assert_eq!(row.state, ItemState::Open, "the premise: open");
        assert_eq!(row.project.as_ref(), Some(project), "the premise: in the project");
        assert_eq!(row.thread.as_ref(), Some(owner), "the premise: owed by {owner}");
    }
}

// (a) owed by a thread moved behind a sealed wall.
fn owner_behind_a_wall() -> Digested {
    let (mut w, _, scratch) = file_world("wall");
    let open = side(&mut w, "Spring launch");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    let role = secret_role(&mut w);
    let seen = own_controls(&mut w, &open);
    let owner = w.thread_in(&open.project, &role, SECRET_THREAD);
    let unseen = owed_trio(&mut w, &open, &owner, &role, "Walled");
    move_thread(&mut w, &owner, &sealed.project);
    lapse(&mut w, &[&seen, &unseen]);
    premise(&w, &unseen, &open.project, &owner);
    let words = secrets(&unseen, "Walled", &owner);
    Digested { w, project: open.project, seen, unseen: Some((unseen, words)), _scratch: scratch }
}

// (b) owed by a helper straddling a sealed wall.
fn helper_straddling() -> Digested {
    let (mut w, _, scratch) = file_world("straddle");
    let open = side(&mut w, "Spring launch");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    let role = secret_role(&mut w);
    let seen = own_controls(&mut w, &open);
    let parent = w.thread_in(&open.project, &role, "Lead");
    let mut create = new_thread(Some(&open.project), SECRET_THREAD);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(World::agent(&parent), Command::ThreadCreate(create)));
    assert_eq!(thread_row(&w, &helper).project.as_ref(), Some(&open.project), "the premise: the open project's helper");
    let unseen = owed_trio(&mut w, &open, &helper, &role, "Straddled");
    move_thread(&mut w, &parent, &sealed.project);
    assert_eq!(thread_row(&w, &helper).project.as_ref(), Some(&open.project), "the premise: the helper stays, straddling");
    lapse(&mut w, &[&seen, &unseen]);
    premise(&w, &unseen, &open.project, &helper);
    let words = secrets(&unseen, "Straddled", &helper);
    Digested { w, project: open.project, seen, unseen: Some((unseen, words)), _scratch: scratch }
}

// (c) owed by the owner's assistant's conversation, held from work.
fn owed_by_the_assistant() -> Digested {
    let (mut w, db, scratch) = file_world("assistant");
    let open = side(&mut w, "Autumn fair");
    let role = secret_role(&mut w);
    let seen = own_controls(&mut w, &open);
    let owners = assistant(&mut w);
    let [t_claimed, t_lapsed, t_stuck] = titles("Diary");
    let any = || Holder::Agent { role: None };
    let claimed = filed(&mut w, &open.outcome, &t_claimed, any(), None);
    claim_for(&mut w, &owners, &claimed, LEASE);
    let lapsed = filed(&mut w, &open.outcome, &t_lapsed, any(), None);
    claim_for(&mut w, &owners, &lapsed, SHORT);
    let stuck = filed(&mut w, &open.outcome, &t_stuck, Holder::Agent { role: Some(role) }, None);
    mark_stuck(&mut w, &stuck, SECRET_REASON);
    let unseen = Trio { claimed, lapsed, stuck };
    for id in unseen.all() {
        owe_to(&w, &db, id, &owners);
    }
    lapse(&mut w, &[&seen, &unseen]);
    premise(&w, &unseen, &open.project, &owners);
    let words = secrets(&unseen, "Diary", &owners);
    Digested { w, project: open.project, seen, unseen: Some((unseen, words)), _scratch: scratch }
}

/// (d) owed by a live thread of the project that a caller does not see:
/// the world and that thread.
fn owed_by_a_hidden_thread() -> (Digested, ThreadId) {
    let (mut w, _, scratch) = file_world("hidden");
    let open = side(&mut w, "Autumn fair");
    let role = secret_role(&mut w);
    let seen = own_controls(&mut w, &open);
    let hidden = w.thread_in(&open.project, &role, SECRET_THREAD);
    let unseen = owed_trio(&mut w, &open, &hidden, &role, "Hidden");
    lapse(&mut w, &[&seen, &unseen]);
    premise(&w, &unseen, &open.project, &hidden);
    assert!(w.store.find::<Thread>(hidden.as_str()).unwrap().is_some(), "the premise: live");
    let words = secrets(&unseen, "Hidden", &hidden);
    (Digested { w, project: open.project, seen, unseen: Some((unseen, words)), _scratch: scratch }, hidden)
}

// --------------------------------------------------------------- reading

type Caller<'a> = Option<&'a dyn Fn(&ThreadId) -> bool>;

/// The digest as `project.check_in_state` reads it now, for `caller`: the
/// row, its words, and the row as JSON.
fn read(w: &World, project: &ProjectId, caller: Caller<'_>) -> (CheckInDigest, String, Value) {
    let (digest, text) = w.store.check_in_digest(project, w.now, caller, Some(&pill_record::ReadGate::open())).unwrap();
    let json = serde_json::to_value(&digest).unwrap();
    (digest, text, json)
}

/// The ids a section of the row names, in order.
fn ids(json: &Value, section: &str) -> Vec<String> {
    json[section].as_array().unwrap_or_else(|| panic!("no `{section}` in {json}")).iter().map(|e| e["item"].as_str().unwrap().to_owned()).collect()
}

/// The digest's lines of the sections item sight gates.
fn gated_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| SECTIONS.iter().any(|label| l.trim_start().starts_with(label))).collect()
}

/// What the gated sections say, row and words: the rows of `stalled`,
/// `stuck` and `needs_recovery` as JSON, then their lines.
fn gated_said(text: &str, json: &Value) -> String {
    let rows = ["stalled", "stuck", "needs_recovery"].iter().map(|s| json[s].to_string()).collect::<Vec<_>>().join("\n");
    format!("{rows}\n{}", gated_lines(text).join("\n"))
}

/// Read for `caller`, the digest names the world's seen work, each in its
/// section and counted once, and nothing of its unseen work: not in the
/// gated sections (row or words, with no `+N more`), and not the claimed
/// or stuck item, its title, its reason or its thread anywhere at all.
fn never_named(d: &Digested, caller: Caller<'_>, what: &str) {
    let (unseen, words) = d.unseen.as_ref().expect("a world with unseen work");
    let (digest, text, json) = read(&d.w, &d.project, caller);
    assert_eq!(ids(&json, "stalled"), vec![d.seen.claimed.to_string()], "{what}: stalled: {text}");
    assert_eq!(ids(&json, "stuck"), vec![d.seen.stuck.to_string()], "{what}: stuck: {text}");
    assert_eq!(ids(&json, "needs_recovery"), vec![d.seen.lapsed.to_string()], "{what}: needs recovery: {text}");
    assert_eq!(
        (digest.stalled_count, digest.failed_count, digest.stuck_count, digest.needs_recovery_count),
        (1, 0, 1, 1),
        "{what}: counted past what is seen: {text}"
    );
    let gated = gated_said(&text, &json);
    assert!(!gated.contains(" more"), "{what}: a count of more than is named: {gated}");
    for word in words.iter().map(String::as_str).chain([SECRET_ROLE, SECRET_THREAD]) {
        assert!(!gated.contains(word), "{what}: `{word}` leaked into a gated section: {gated}");
    }
    // Neither the claimed nor the stuck item is ready: nothing anywhere
    // says them. (A lapsed one is ready, and the ready list is weighed
    // apart, `itm_01M9VKJ97H2J5ZFVS9MBJNRXYY`.)
    let whole = format!("{text}\n{json}");
    let [t_claimed, _, t_stuck] = titles_of(words);
    let owner = &words[6];
    for word in [unseen.claimed.as_str(), unseen.stuck.as_str(), t_claimed.as_str(), t_stuck.as_str(), owner.as_str(), SECRET_REASON, SECRET_ROLE, SECRET_THREAD] {
        assert!(!whole.contains(word), "{what}: `{word}` leaked into the digest: {whole}");
    }
}

/// The titles among a world's secret words, as [`secrets`] keeps them
/// (then its owner, then [`SECRET_REASON`]).
fn titles_of(words: &[String]) -> [String; 3] {
    [words[3].clone(), words[4].clone(), words[5].clone()]
}

/// Read for `caller`, each of `trio` is named in its own section.
fn named(w: &World, project: &ProjectId, caller: Caller<'_>, trio: &Trio, what: &str) -> (CheckInDigest, String, Value) {
    let (digest, text, json) = read(w, project, caller);
    for (section, id) in [("stalled", &trio.claimed), ("stuck", &trio.stuck), ("needs_recovery", &trio.lapsed)] {
        assert!(ids(&json, section).contains(&id.to_string()), "{what}: {id} not in `{section}`: {text}");
        assert!(gated_lines(&text).iter().any(|l| l.contains(id.as_str())), "{what}: {id} not said: {text}");
    }
    (digest, text, json)
}

// ------------------------------------------------------- the unseen ones

#[test]
fn items_owed_across_a_sealed_wall_are_never_named() {
    let d = owner_behind_a_wall();
    never_named(&d, None, "a sealed wall");
}

#[test]
fn items_owed_by_a_straddling_helper_are_never_named() {
    let d = helper_straddling();
    never_named(&d, None, "a straddling helper");
}

#[test]
fn items_owed_by_the_assistants_conversation_are_never_named() {
    let d = owed_by_the_assistant();
    never_named(&d, None, "the assistant's conversation");
}

/// Read for a caller that does not see a live thread of the project, what
/// that thread owes is not named; read for no caller, or for one that
/// sees it, it is, each in its section.
#[test]
fn items_owed_by_a_thread_hidden_from_the_caller_are_never_named_to_it() {
    let (d, hidden) = owed_by_a_hidden_thread();
    let blind: &dyn Fn(&ThreadId) -> bool = &move |t: &ThreadId| *t != hidden;
    never_named(&d, Some(blind), "a hidden thread");

    let (unseen, _) = d.unseen.as_ref().unwrap();
    let everyone: &dyn Fn(&ThreadId) -> bool = &|_: &ThreadId| true;
    for (caller, what) in [(None, "no caller"), (Some(everyone), "a caller seeing it")] {
        let (digest, text, _) = named(&d.w, &d.project, caller, unseen, what);
        named(&d.w, &d.project, caller, &d.seen, what);
        assert_eq!((digest.stalled_count, digest.stuck_count, digest.needs_recovery_count), (2, 2, 2), "{what}: {text}");
        assert!(text.contains(SECRET_REASON), "{what}: its reason is said: {text}");
    }
}

// ------------------------------------------------------ positive controls

/// An item owed by no thread, claimed by a thread the member then moved
/// behind a sealed wall, is the project's own work: its claim named
/// ungoverned, counted; lapsed, it needs recovery; said stuck, it is stuck.
#[test]
fn an_item_owed_by_no_thread_stays_named_however_far_its_claim_went() {
    let (mut w, _, _scratch) = file_world("ungoverned");
    let open = side(&mut w, "Spring launch");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    let role = secret_role(&mut w);
    let far = w.thread_in(&open.project, &role, SECRET_THREAD);
    let any = || Holder::Agent { role: None };
    let claimed = filed(&mut w, &open.outcome, "Far claimed", any(), None);
    claim_for(&mut w, &far, &claimed, LEASE);
    let lapsed = filed(&mut w, &open.outcome, "Far lapsed", any(), None);
    claim_for(&mut w, &far, &lapsed, SHORT);
    let stuck = filed(&mut w, &open.outcome, "Far stuck", any(), None);
    claim_for(&mut w, &far, &stuck, LEASE);
    mark_stuck(&mut w, &stuck, "the printer is out");
    move_thread(&mut w, &far, &sealed.project);
    let trio = Trio { claimed, lapsed, stuck };
    lapse(&mut w, &[&trio]);
    for id in trio.all() {
        assert_eq!(w.item(id).thread, None, "the premise: owed by no thread");
    }

    let (digest, text, json) = named(&w, &open.project, None, &trio, "an ungoverned claim");
    assert_eq!((digest.stalled_count, digest.stuck_count, digest.needs_recovery_count), (2, 1, 1), "{text}");
    for row in json["stalled"].as_array().unwrap() {
        assert_eq!(row["ungoverned"], true, "named ungoverned: {row}");
        assert!(row["thread"].is_null(), "its thread is never said: {row}");
    }
    for secret in [far.as_str(), SECRET_THREAD] {
        assert!(!text.contains(secret) && !json.to_string().contains(secret), "`{secret}` leaked: {text}");
    }
}

/// Items owed by the project's own thread, `sealed` or not: each named.
fn owed_by_its_own(sealed: bool) {
    let (mut w, _, _scratch) = file_world(if sealed { "own-sealed" } else { "own-open" });
    let own = side(&mut w, "Client A");
    if sealed {
        seal(&mut w, &own.project);
    }
    let owner = w.thread_in(&own.project, &own.role, "Runner");
    let trio = owed_trio(&mut w, &own, &owner, &own.role, "Runner's");
    lapse(&mut w, &[&trio]);
    premise(&w, &trio, &own.project, &owner);
    let what = if sealed { "a sealed project's own" } else { "an open project's own" };
    let (digest, text, json) = named(&w, &own.project, None, &trio, what);
    assert_eq!((digest.stalled_count, digest.stuck_count, digest.needs_recovery_count), (1, 1, 1), "{what}: {text}");
    let row = &json["stalled"][0];
    assert_eq!((row["thread"].as_str(), row["ungoverned"].is_null()), (Some(owner.as_str()), true), "{what}: named whole: {row}");
}

#[test]
fn items_owed_by_an_open_projects_own_thread_stay_named() {
    owed_by_its_own(false);
}

#[test]
fn items_owed_by_a_sealed_projects_own_thread_stay_named() {
    owed_by_its_own(true);
}

/// Items owed by a thread of the project that is gone stay the project's:
/// named for no caller, and for a caller that sees live threads only (as
/// `Seer::sees_thread_id` does), each in its section; a hold the ledger
/// keeps on one is told to both alike.
#[test]
fn items_owed_by_a_gone_thread_stay_named_for_a_caller_seeing_live_threads() {
    let (mut w, db, _scratch) = file_world("gone");
    let own = side(&mut w, "Autumn fair");
    let owner = w.thread_in(&own.project, &own.role, "Signs");
    let trio = owed_trio(&mut w, &own, &owner, &own.role, "Signs");
    lapse(&mut w, &[&trio]);
    forget(&w, &db, &owner);
    let live: Vec<ThreadId> = w.store.all::<Thread>().unwrap().into_iter().map(|t| t.id).collect();
    assert!(!live.contains(&owner), "the premise: gone");
    let sees_live: &dyn Fn(&ThreadId) -> bool = &move |t: &ThreadId| live.contains(t);
    let callers = [(None, "no caller"), (Some(sees_live), "a caller seeing live threads")];
    for (caller, what) in callers {
        let (digest, text, _) = named(&w, &own.project, caller, &trio, what);
        assert_eq!((digest.stalled_count, digest.stuck_count, digest.needs_recovery_count), (1, 1, 1), "{what}: {text}");
    }

    // The member holds the lapsed one back: its hold is told to both.
    w.ok(
        w.member(),
        Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger {
            project: Some(own.project.clone()),
            upsert_holds: Some(vec![CheckInHoldInput { item: trio.lapsed.clone(), reason: HOLD_REASON.into(), recheck_condition: "once the signs are found".into(), release_item: None, remaining_check_ins: (), updated_at: () }]),
            ..Default::default()
        }),
    );
    for (caller, what) in callers {
        let (digest, text, _) = read(&w, &own.project, caller);
        let hold = digest.ledger.holds.iter().find(|h| h.item == trio.lapsed).unwrap_or_else(|| panic!("{what}: the gone owner's hold is not in the ledger: {text}"));
        assert_eq!(hold.reason, HOLD_REASON, "{what}");
        assert!(text.contains(HOLD_REASON), "{what}: the hold's reason is not said: {text}");
    }
}

// ------------------------------------------- inactivity: the periodic wake

/// Whether a tick's periodic beat for `project` took it as active: any
/// beat that went on to open, coalesce, tell or pass says its `thread`;
/// one skipped as inactive says nothing.
fn woken(events: &[Event], project: &ProjectId) -> bool {
    events_of(events, EventKind::ProjectHiveCheckedIn).iter().any(|e| e.row.id == project.as_str() && e.detail.get("thread").is_some())
}

/// Every check-in of `project` the hub opened and has not archived run to
/// its end, then every message waiting in its threads taken.
fn settle(w: &mut World, project: &ProjectId) {
    let open: Vec<ThreadId> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && t.origin.is_hidden_hub() && t.state != ThreadState::Archived)
        .map(|t| t.id)
        .collect();
    for id in open {
        if want_turn(w, &id) == Output::Started {
            end(w, &id);
        }
    }
    drain(w, project);
}

/// `times` intervals pass, and the project's periodic check-in never takes
/// it as active.
fn stays_quiet(w: &mut World, project: &ProjectId, times: usize, what: &str) {
    for n in 0..times {
        w.pass(10 * MINUTE);
        let events = w.tick();
        assert!(!woken(&events, project), "{what} (interval {n}): woken as active: {events:?}");
    }
}

/// An open project skipped when inactive (the default) whose only open
/// item is owed by a thread moved behind a sealed wall, claimed by it: a
/// discussion of its own made (`notes`), the role the item is held for
/// (`role`) full of the far thread's turn so the item is never ready to
/// place once its claim lapses, and everything the setup opened settled.
struct Quiet {
    w: World,
    open: Side,
    role: RoleId,
    notes: ThreadId,
    unseen: ItemId,
    _scratch: Scratch,
}

fn quiet_with_unseen() -> Quiet {
    let (mut w, _, scratch) = file_world("quiet");
    let open = side(&mut w, "Spring launch");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    assert!(w.store.find::<Project>(open.project.as_str()).unwrap().unwrap().settings.hive_check_in_skip_when_inactive, "the premise: skipped when inactive");
    let role = secret_role(&mut w);
    let notes = w.discussion(&open.project, "Notes");
    let owner = w.thread_in(&open.project, &role, SECRET_THREAD);
    let unseen = filed(&mut w, &open.outcome, "Walled", Holder::Agent { role: Some(role.clone()) }, Some(&owner));
    claim_for(&mut w, &owner, &unseen, LEASE);
    move_thread(&mut w, &owner, &sealed.project);
    set_at_once(&mut w, &role, 1);
    start(&mut w, &owner);
    settle(&mut w, &open.project);
    settle(&mut w, &sealed.project);
    Quiet { w, open, role, notes, unseen, _scratch: scratch }
}

/// Claimed, and once its claim lapsed, unclaimed: an item the project's
/// work does not see never makes it active. An item of its own (owed by
/// no thread) then does.
#[test]
fn an_unseen_item_never_wakes_a_check_in_skipped_when_inactive() {
    let mut q = quiet_with_unseen();
    let project = q.open.project.clone();
    stays_quiet(&mut q.w, &project, 3, "claimed, across a sealed wall");

    // Its claim lapses: Hive is told of it then, and that is settled.
    q.w.pass(LEASE);
    q.w.tick();
    let row = q.w.item(&q.unseen);
    assert!(row.claim.is_none() && row.state == ItemState::Open, "the premise: unclaimed, open: {row:?}");
    assert!(row.open_waits().next().is_none() && matches!(row.holder, Holder::Agent { .. }), "the premise: Hive's to place: {row:?}");
    settle(&mut q.w, &project);
    stays_quiet(&mut q.w, &project, 3, "lapsed, across a sealed wall");

    // One of its own: woken at the next interval.
    filed(&mut q.w, &q.open.outcome, "Our own", Holder::Agent { role: Some(q.role.clone()) }, None);
    q.w.pass(10 * MINUTE);
    let events = q.w.tick();
    assert!(woken(&events, &project), "the project's own item: not woken: {events:?}");
}

/// An item owed by the project's own discussion wakes it, beside an
/// unseen one.
#[test]
fn an_item_its_own_thread_owes_wakes_a_check_in_skipped_when_inactive() {
    let mut q = quiet_with_unseen();
    let project = q.open.project.clone();
    stays_quiet(&mut q.w, &project, 2, "claimed, across a sealed wall");
    let notes = q.notes.clone();
    filed(&mut q.w, &q.open.outcome, "Owed by our notes", Holder::Agent { role: Some(q.role.clone()) }, Some(&notes));
    q.w.pass(10 * MINUTE);
    let events = q.w.tick();
    assert!(woken(&events, &project), "the project's own thread's item: not woken: {events:?}");
}
