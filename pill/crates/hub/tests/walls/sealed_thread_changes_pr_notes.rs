//! `thread.changes` pins the review comments and failing checks of the
//! pull requests tied to a thread, or to an item it holds, beside its diff
//! (`git::notes`). A thread is given only those of the ties it sees, as
//! `pr.link` and `pr.unlink` judge one (`Viewer::sees_pr_link`, through
//! `SqliteStore::pr_links_seen_by`): never one whose Git account is kept
//! for a sealed compartment the thread is outside, one left pinned on the
//! other side of a sealed wall when its item or thread moved across it, one
//! naming a thread in another sealed compartment, or one naming a
//! conversation the assistant holds from it. Its reviewers' logins, words,
//! files and lines never cross the wall. The member, and a thread on the
//! tie's own side, still read theirs.
//!
//! The tie a reader is judged by is the caller's own sight, not the sight
//! of the thread whose changes it reads; and a tie whose Git account is
//! gone (removed once its pull request closed) is the member's alone.
//!
//! A tie made in no project (on a Home item or thread, or on a project-less
//! helper and the items it owes) is pinned to the wall its work was on
//! (`PrLink.wall`): moving that work, or a thread above it, across a sealed
//! wall gives the side it comes to none of its comments either.
//!
//! A tie from before walls were pinned on a Home item whose owning thread
//! was carried into a sealed project gives that project none either.
//!
//! `itm_01M9MWF2QCVVS51K4TBZEJWDXN` (`#8469` M5, Review 1 `#9451` P2-1, N1);
//! `itm_01M9P2NF38SCJNX209P4YFR0H9` (Review 1 `#9451` P2-2);
//! `itm_01M9S1ZYS49R9FHK1YA323S8W6` (Review 2 `#11346` R2-P2-1).
//!
//! Run with `cargo test -p pill-hub --test walls sealed_thread_changes_pr_notes::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::transcripts::Meta;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::wire::{ChangedFile, ChangesFrame, HubFrame, NodeFrame};
use pill_proto::*;
use serde_json::json;

const NODE_KEY: &str = "the-key-this-node-was-given";
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const PATH: &str = "src/page.ts";
const T0: i64 = 1_900_000_000_000;

struct World {
    _scratch: Scratch,
    hub: Hub,
    owner: MemberId,
    member: Client,
    node_id: NodeId,
    next: u64,
}

impl World {
    async fn start(name: &str) -> World {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let node_id: NodeId = IdGen::new().id(1);
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
        member.done("node.pair", json!({ "id": node_id, "name": "the laptop", "public_key": pill_hub::keys::digest(NODE_KEY) }));
        member.harness("a-harness");
        let (node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
        said_connected(&hub, &node_id).await;
        serve(node);
        World { _scratch: scratch, hub, owner, member, node_id, next: 0 }
    }

    fn me(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    async fn apply(&mut self, actor: Actor, command: Command) -> Applied {
        self.next += 1;
        let id = format!("sealed-notes-{}", self.next);
        self.hub.record.apply(Envelope::new(&id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
    }

    async fn made<T: std::str::FromStr>(&mut self, actor: Actor, command: Command) -> T
    where
        T::Err: std::fmt::Debug,
    {
        match self.apply(actor, command).await.output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("nothing was made: {other:?}"),
        }
    }

    fn project(&mut self, name: &str) -> ProjectId {
        ProjectId::parse(&self.member.created("project.create", json!({ "name": name }))).unwrap()
    }

    fn seal(&mut self, projects: &[&ProjectId], name: &str) -> CompartmentId {
        let vault = CompartmentId::parse(&self.member.created("compartment.create", json!({ "name": name, "sealed": true }))).unwrap();
        for project in projects {
            self.member.done("project.set_compartment", json!({ "project": project, "compartment": vault }));
        }
        vault
    }

    fn thread(&mut self, project: Option<&ProjectId>, title: &str) -> ThreadId {
        let mut args = json!({ "title": title, "harness": "a-harness" });
        if let Some(project) = project {
            args["project"] = json!(project);
        }
        thread_id(&self.member.created("thread.create", args))
    }

    /// An item of `project`, held by `thread`.
    fn held_item(&mut self, project: &ProjectId, title: &str, thread: &ThreadId) -> ItemId {
        let filed = self.member.done("item.file", json!({ "project": project, "title": title, "claim": { "thread": thread, "lease": 86_400_000 } }));
        ItemId::parse(filed["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {filed}"))).unwrap()
    }

    /// An item of `project`, held by no one yet.
    fn item(&mut self, project: &ProjectId, title: &str) -> ItemId {
        let filed = self.member.done("item.file", json!({ "project": project, "title": title }));
        ItemId::parse(filed["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {filed}"))).unwrap()
    }

    fn claim(&mut self, item: &ItemId, thread: &ThreadId) {
        self.member.done("item.claim", json!({ "item": item, "thread": thread, "lease": 86_400_000 }));
    }

    fn move_item(&mut self, item: &ItemId, to: &ProjectId) {
        self.member.done("item.move", json!({ "item": item, "project": to }));
    }

    fn move_thread(&mut self, thread: &ThreadId, to: &ProjectId) {
        self.member.done("thread.move", json!({ "thread": thread, "project": to }));
    }

    /// Moves `thread` out of its project, to Home.
    fn move_thread_home(&mut self, thread: &ThreadId) {
        self.member.done("thread.move", json!({ "thread": thread, "project": null }));
    }

    /// A helper of `parent`, outside projects: its items have no project.
    fn helper(&mut self, parent: &ThreadId, title: &str) -> ThreadId {
        thread_id(&self.member.created("thread.create", json!({ "title": title, "harness": "a-harness", "parent": { "thread": parent, "as": "helper" } })))
    }

    /// As a record from before walls were pinned keeps a tie: no pin.
    fn unpin(&self, link: &PrLinkId) {
        let raw = rusqlite::Connection::open(self.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        let changed = raw.execute("UPDATE r_pr_link SET body = json_remove(body, '$.wall') WHERE id = ?1", [link.as_str()]).unwrap();
        assert_eq!(changed, 1, "{link} is kept");
    }

    /// An item owed by `thread`, in no project and under no outcome.
    fn owed_item(&mut self, thread: &ThreadId, title: &str) -> ItemId {
        let filed = self.member.done("item.file", json!({ "thread": thread, "title": title }));
        ItemId::parse(filed["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {filed}"))).unwrap()
    }

    /// A Git account signed in through pill.dev, kept for `reach` when given.
    async fn git_account(&mut self, login: &str, reach: Option<Reach>) -> GitAccountId {
        let add = GitAccountAdd {
            id: None,
            forge: Forge::Github,
            host: String::new(),
            base_url: None,
            login: login.into(),
            sign_in: GitSignIn::App { secret_ref: format!("git/{login}"), how: GitAuth::Token },
            token: None,
        };
        let id: GitAccountId = self.made(self.me(), Command::GitAccountAdd(add)).await;
        if let Some(reach) = reach {
            self.apply(self.me(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::GitAccount { git_account: id.clone() }, reach: Some(reach), force: false })).await;
        }
        id
    }

    /// A pull request tied by the member, with one review comment on the
    /// changed file whose words are `words`, as the forge said it.
    async fn tie(&mut self, account: &GitAccountId, number: u64, item: Option<&ItemId>, thread: Option<&ThreadId>, words: &str) -> PrLinkId {
        self.tie_in(PrState::Open, account, number, item, thread, words).await
    }

    /// [`World::tie`], the forge saying the pull request is `state`.
    async fn tie_in(&mut self, state: PrState, account: &GitAccountId, number: u64, item: Option<&ItemId>, thread: Option<&ThreadId>, words: &str) -> PrLinkId {
        let add = PrLinkAdd { id: None, repo: "acme/site".into(), number, url: String::new(), git_account: Some(account.clone()), item: item.cloned(), thread: thread.cloned() };
        let link: PrLinkId = self.made(self.me(), Command::PrLink(add)).await;
        let review = PrReview { by: format!("{words}-reviewer"), verdict: None, text: words.into(), on: Some(LineNote { path: PATH.into(), line: 1, end_line: None, text: String::new() }), at: None };
        let checked = PrChecked { pr_link: link.clone(), state, title: Some(format!("{words} title")), url: None, branch: None, fork: None, checks: Vec::new(), reviews: vec![review] };
        self.apply(Actor::Hub, Command::HubPrChecked(checked)).await;
        link
    }

    /// The review comments `thread.changes` gives `reader` (a thread, by its
    /// token; none, the member) for `of`'s diff: their words, sorted. The
    /// node is asked for the files and answers with the one file every
    /// comment is on ([`serve`]).
    async fn notes(&mut self, reader: Option<&ThreadId>, of: &ThreadId) -> Vec<String> {
        self.hub.transcripts.set(of, Meta::Node(self.node_id.clone()));
        let mut client = match reader {
            Some(thread) => connect_thread(&self.hub, thread, T0),
            None => Client::connect(&self.hub.config.socket, json!({ "kind": "member", "member": self.owner.to_string(), "key": self.hub.keys.local_key() })),
        };
        let request = json!({ "do": "read", "name": "thread.changes", "args": { "thread": of } });
        let answer = tokio::task::spawn_blocking(move || client.ask(request)).await.unwrap();
        assert_eq!(answer["ok"], true, "{answer}");
        let notes = answer["result"]["notes"].as_array().unwrap_or_else(|| panic!("no notes: {answer}"));
        let mut words: Vec<String> = notes
            .iter()
            .filter(|note| note["kind"] == "review")
            .map(|note| {
                assert_eq!(note["path"], PATH, "{note}");
                note["text"].as_str().unwrap().to_owned()
            })
            .collect();
        words.sort();
        // A comment withheld is withheld whole: no reviewer, file or line.
        let said = answer.to_string();
        for note in notes {
            let by = note["by"].as_str().unwrap_or_default();
            assert!(words.iter().any(|w| by == format!("{w}-reviewer")), "a reviewer of a withheld comment: {said}");
        }
        words
    }
}

/// The node: answers every read of a thread's changes, whenever it comes,
/// with the one file every comment is on.
///
/// On a task of its own, so what the hub sends is read as it is sent. A test
/// that read it only while it waited for an answer, and for so long, left a
/// read that came later in the line, and answered that one in place of the
/// next: the hub then waited out its whole time on the next, and said the
/// machine did not answer.
fn serve(mut node: StandIn) {
    tokio::spawn(async move {
        loop {
            let Ok(frame) = node.next(Duration::from_secs(600)).await else { return };
            match frame {
                HubFrame::ReadChanges(read) => {
                    let patch = "diff --git a/src/page.ts b/src/page.ts\n--- a/src/page.ts\n+++ b/src/page.ts\n@@ -1 +1 @@\n-old\n+new\n";
                    let file = ChangedFile { path: PATH.into(), status: "modified".into(), additions: 1, deletions: 1, patch: patch.into(), ..ChangedFile::default() };
                    node.send(&NodeFrame::Changes(ChangesFrame { files: vec![file], additions: 1, deletions: 1, ..ChangesFrame::to(read.id, read.thread) })).await;
                }
                HubFrame::CreateThread(create) => node.applied(&create.id).await,
                HubFrame::Settings(settings) => node.applied(&settings.id).await,
                HubFrame::Tools(tools) => node.applied(&tools.id).await,
                _ => {}
            }
        }
    });
}

fn in_projects(projects: &[&ProjectId]) -> Reach {
    Reach { projects: ProjectReach::Only { projects: projects.iter().map(|p| (*p).clone()).collect() }, ..Reach::nowhere() }
}

fn in_compartment(compartment: &CompartmentId) -> Reach {
    Reach { projects: ProjectReach::Compartments { compartments: vec![compartment.clone()] }, ..Reach::nowhere() }
}

fn words(list: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = list.iter().map(|w| (*w).to_owned()).collect();
    out.sort();
    out
}

struct Walls {
    /// Sealed in `Clients`.
    client_a: ProjectId,
    /// Sealed in `Rival`.
    rival: ProjectId,
    /// Open.
    launch: ProjectId,
    open_account: GitAccountId,
    clients_account: GitAccountId,
    rival_account: GitAccountId,
}

async fn walls(w: &mut World) -> Walls {
    let client_a = w.project("Client A");
    let clients = w.seal(&[&client_a], "Clients");
    let rival = w.project("Rival");
    let rivals = w.seal(&[&rival], "Rival");
    let launch = w.project("Spring launch");
    let open_account = w.git_account("open-team", None).await;
    let clients_account = w.git_account("clients-team", Some(in_compartment(&clients))).await;
    let rival_account = w.git_account("rival-team", Some(in_compartment(&rivals))).await;
    Walls { client_a, rival, launch, open_account, clients_account, rival_account }
}

/// A pull request tied with Client A's sealed account (by the member) onto
/// an open thread, and onto an open item that thread holds: none of its
/// comments reach the open thread. The open account's comments do, and
/// the member reads them all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_accounts_review_notes_never_reach_an_open_thread() {
    let mut w = World::start("sealed-notes-account").await;
    let Walls { launch, open_account, clients_account, .. } = walls(&mut w).await;
    let open = w.thread(Some(&launch), "Print run");
    let held = w.held_item(&launch, "Print quotes", &open);
    w.tie(&clients_account, 1, None, Some(&open), "sealed-on-thread").await;
    w.tie(&clients_account, 2, Some(&held), None, "sealed-on-item").await;
    w.tie(&open_account, 3, None, Some(&open), "open-on-thread").await;
    w.tie(&open_account, 4, Some(&held), None, "open-on-item").await;

    assert_eq!(w.notes(Some(&open), &open).await, words(&["open-on-item", "open-on-thread"]), "the open thread reads only the open account's notes");
    assert_eq!(
        w.notes(None, &open).await,
        words(&["open-on-item", "open-on-thread", "sealed-on-item", "sealed-on-thread"]),
        "the member reads every note"
    );
}

/// An item moved across a sealed wall, either way, leaves its tie pinned
/// on the side it was made on: the thread holding it on its new side is
/// given none of that tie's comments, while a tie made afresh there is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tie_left_behind_by_an_item_moved_across_a_wall_gives_its_new_holder_no_notes() {
    let mut w = World::start("sealed-notes-item-move").await;
    let Walls { client_a, launch, open_account, clients_account, .. } = walls(&mut w).await;
    let open = w.thread(Some(&launch), "Print run");
    let sealed = w.thread(Some(&client_a), "Clause review");

    // Sealed → open.
    let item = w.item(&client_a, "Clause 9");
    w.tie(&open_account, 10, Some(&item), None, "pinned-in-client-a").await;
    w.move_item(&item, &launch);
    w.claim(&item, &open);
    w.tie(&open_account, 11, Some(&item), None, "made-in-launch").await;
    assert_eq!(w.notes(Some(&open), &open).await, words(&["made-in-launch"]), "sealed → open: the pinned tie's notes stay behind");

    // Open → sealed, through an account Client A is told of, so only the
    // tie's project withholds its notes, never its account.
    let shared = w.git_account("client-a-and-launch", Some(in_projects(&[&client_a, &launch]))).await;
    let item = w.item(&launch, "Print proofs");
    w.tie(&shared, 12, Some(&item), None, "pinned-in-launch").await;
    w.move_item(&item, &client_a);
    w.claim(&item, &sealed);
    w.tie(&clients_account, 13, Some(&item), None, "made-in-client-a").await;
    assert_eq!(w.notes(Some(&sealed), &sealed).await, words(&["made-in-client-a"]), "open → sealed: the pinned tie's notes stay behind");
}

/// A thread moved across a sealed wall, either way, leaves its own ties
/// pinned on the side they were made on: none of their comments reach it
/// on its new side.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tie_left_behind_by_a_thread_moved_across_a_wall_gives_it_no_notes() {
    let mut w = World::start("sealed-notes-thread-move").await;
    let Walls { client_a, launch, open_account, clients_account, .. } = walls(&mut w).await;

    // Sealed → open, with the sealed account and with an open one.
    let moved = w.thread(Some(&client_a), "Clause review");
    w.tie(&clients_account, 20, None, Some(&moved), "sealed-account-in-client-a").await;
    w.tie(&open_account, 21, None, Some(&moved), "open-account-in-client-a").await;
    w.move_thread(&moved, &launch);
    w.tie(&open_account, 22, None, Some(&moved), "made-in-launch").await;
    assert_eq!(w.notes(Some(&moved), &moved).await, words(&["made-in-launch"]), "sealed → open: the pinned ties' notes stay behind");

    // Open → sealed, through an account Client A is told of, so only the
    // tie's project withholds its notes, never its account.
    let shared = w.git_account("client-a-and-launch", Some(in_projects(&[&client_a, &launch]))).await;
    let moved = w.thread(Some(&launch), "Print run");
    w.tie(&shared, 23, None, Some(&moved), "pinned-in-launch").await;
    w.move_thread(&moved, &client_a);
    w.tie(&clients_account, 24, None, Some(&moved), "made-in-client-a").await;
    assert_eq!(w.notes(Some(&moved), &moved).await, words(&["made-in-client-a"]), "open → sealed: the pinned tie's notes stay behind");
}

/// One sealed compartment's tie never gives another's thread a comment:
/// not by another compartment's account, nor by naming a thread there.
/// Nor does a tie naming a contact's conversation, which the assistant
/// holds from a thread of work. A thread on the tie's own side still
/// reads its notes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ties_across_compartments_or_on_a_held_conversation_give_no_notes() {
    let mut w = World::start("sealed-notes-compartments").await;
    let Walls { client_a, rival, launch, open_account, clients_account, rival_account } = walls(&mut w).await;
    let sealed = w.thread(Some(&client_a), "Clause review");
    let theirs = w.thread(Some(&rival), "Rival audit");
    let held = w.held_item(&client_a, "Clause 9", &sealed);
    w.tie(&rival_account, 30, None, Some(&sealed), "rival-account").await;
    w.tie(&clients_account, 31, Some(&held), Some(&theirs), "names-a-rival-thread").await;
    w.tie(&clients_account, 32, None, Some(&sealed), "clients-own").await;
    assert_eq!(w.notes(Some(&sealed), &sealed).await, words(&["clients-own"]), "Client A's thread reads only its own compartment's notes");
    assert_eq!(w.notes(None, &sealed).await, words(&["clients-own", "names-a-rival-thread", "rival-account"]), "the member reads every note");

    // A contact's conversation, tied with an item an open thread holds.
    let place = assistant_line(&mut w).await;
    let maya = contact(&mut w, &place, "Maya", "+15550111").await;
    let open = w.thread(Some(&launch), "Print run");
    let item = w.held_item(&launch, "Print quotes", &open);
    w.tie(&open_account, 33, Some(&item), Some(&maya), "names-a-conversation").await;
    w.tie(&open_account, 34, Some(&item), None, "launch-own").await;
    assert_eq!(w.notes(Some(&open), &open).await, words(&["launch-own"]), "the conversation's tie gives the open thread nothing");
}

/// The owner's line with the assistant on it, and the place contacts'
/// conversations run at.
async fn assistant_line(w: &mut World) -> PlaceId {
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    };
    w.apply(Actor::Hub, Command::HubPluginBuiltIn(plugin)).await;
    let line = ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", OWNER_PHONE)), ..ChannelAdd::default() };
    w.apply(w.me(), Command::ChannelAdd(line)).await;
    let place = PlaceAdd {
        region: None,
        reach: None,
        kind: PlaceKind::Node,
        id: None,
        keeps_idle: None,
        updates: None,
        provider: String::new(),
        name: "Guests".into(),
        location: Where::Here,
        at_once: 4,
        when_full: WhenFull::Queue,
    };
    w.made(w.me(), Command::PlaceAdd(place)).await
}

/// A contact who wrote on the line, approved as Trusted: their
/// conversation's thread.
async fn contact(w: &mut World, place: &PlaceId, name: &str, phone: &str) -> ThreadId {
    w.apply(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", phone), format!("hi it's {name}"), 1))).await;
    let from = phone.to_owned();
    let request = w.hub.record.read(move |store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == from).unwrap().id)).await.unwrap();
    let approve = ContactApprove {
        request,
        access: AccessChoice::preset(Tier::Trusted),
        runs_at: Some(RunsAt::Place(place.clone())),
        name: Some(name.into()),
        contact: None,
        confirm_preapproval: false,
        preapproval: None,
        messages: Vec::new(),
        change_access: false,
    };
    w.apply(w.me(), Command::AssistantContactApprove(approve)).await;
    let who = name.to_owned();
    w.hub
        .record
        .read(move |store| {
            let contact = store.all::<Contact>()?.into_iter().find(|c| c.name == who).unwrap().id;
            Ok(store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).unwrap().id)
        })
        .await
        .unwrap()
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// A pull request tied with Client A's sealed account onto an open thread
/// is merged, and the member then removes that account (refused only while
/// a pull request it ties is open): the open thread still gets none of its
/// comments, and the member still reads them all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tie_whose_git_account_is_gone_gives_an_open_thread_no_notes() {
    let mut w = World::start("sealed-notes-account-gone").await;
    let Walls { launch, open_account, clients_account, .. } = walls(&mut w).await;
    let open = w.thread(Some(&launch), "Print run");
    w.tie_in(PrState::Merged, &clients_account, 70, None, Some(&open), "sealed-then-gone").await;
    w.tie(&open_account, 71, None, Some(&open), "open-own").await;
    assert_eq!(w.notes(Some(&open), &open).await, words(&["open-own"]), "while the account is there");

    w.apply(w.me(), Command::GitAccountRemove(OnGitAccount { git_account: clients_account.clone() })).await;
    let id = clients_account.to_string();
    let gone = w.hub.record.read(move |store| store.find::<GitAccount>(&id)).await.unwrap();
    assert!(gone.is_none(), "the account is gone");

    assert_eq!(w.notes(Some(&open), &open).await, words(&["open-own"]), "its account gone, the tie's notes stay withheld");
    assert_eq!(w.notes(None, &open).await, words(&["open-own", "sealed-then-gone"]), "the member reads every note");
}

/// A thread reading another thread's changes is given the notes it sees
/// itself, not those of the thread it reads: an account kept for Client A
/// and one open project (OpenX) reaches OpenX's thread, which reads the
/// tie's comments, and not a thread of another open project (OpenY), which
/// reads none of them on OpenX's diff. The member reads them all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_is_judged_by_its_own_sight_not_by_the_thread_it_reads() {
    let mut w = World::start("sealed-notes-reader").await;
    let Walls { client_a, launch, open_account, .. } = walls(&mut w).await;
    let open_y = w.project("Autumn");
    let shared = w.git_account("client-a-and-launch", Some(in_projects(&[&client_a, &launch]))).await;
    let x = w.thread(Some(&launch), "Print run");
    let y = w.thread(Some(&open_y), "Autumn plans");
    w.tie(&shared, 80, None, Some(&x), "shared-account").await;
    w.tie(&open_account, 81, None, Some(&x), "open-account").await;

    assert_eq!(w.notes(Some(&x), &x).await, words(&["open-account", "shared-account"]), "OpenX's own thread reads both");
    assert_eq!(w.notes(Some(&y), &x).await, words(&["open-account"]), "OpenY reading OpenX's changes: only what OpenY sees");
    assert_eq!(w.notes(None, &x).await, words(&["open-account", "shared-account"]), "the member reads every note");
}

/// A Home item's tie and a Home thread's own tie, the item and the thread
/// moved into Client A: the Client A thread that holds the item, the moved
/// thread and a Client A peer are given none of their comments. The member
/// reads them all. Every tie is made through the Clients account, and each
/// half has a tie made there afresh through it that both readers read, so
/// only the Home tie's open pin (`Viewer::sees_wall_pin`) withholds its
/// notes, not its account.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_home_tie_moved_into_a_sealed_project_gives_it_no_notes() {
    let mut w = World::start("sealed-notes-home-move").await;
    let Walls { client_a, clients_account, .. } = walls(&mut w).await;

    // A Home item, moved into Client A and held there.
    let home = w.thread(None, "Errands");
    let item = w.owed_item(&home, "Clause 9");
    w.tie(&clients_account, 90, Some(&item), None, "home-item").await;
    w.move_item(&item, &client_a);
    let sealed = w.thread(Some(&client_a), "Clause review");
    w.claim(&item, &sealed);
    w.tie(&clients_account, 91, Some(&item), None, "made-in-client-a").await;
    assert_eq!(w.notes(Some(&sealed), &sealed).await, words(&["made-in-client-a"]), "Home item → Client A: the Home tie's notes stay behind");
    assert_eq!(w.notes(None, &sealed).await, words(&["home-item", "made-in-client-a"]), "the member reads every note");

    // A Home thread, moved into Client A.
    let moved = w.thread(None, "Errand notes");
    w.tie(&clients_account, 92, None, Some(&moved), "home-thread").await;
    w.move_thread(&moved, &client_a);
    assert_eq!(w.notes(Some(&moved), &moved).await, words(&[]), "Home thread → Client A: the moved thread reads none");
    assert_eq!(w.notes(Some(&sealed), &moved).await, words(&[]), "Home thread → Client A: a Client A peer reads none");
    w.tie(&clients_account, 93, None, Some(&moved), "made-on-the-moved-thread").await;
    assert_eq!(w.notes(Some(&moved), &moved).await, words(&["made-on-the-moved-thread"]), "the moved thread reads the Clients account's notes on a tie made there");
    assert_eq!(w.notes(Some(&sealed), &moved).await, words(&["made-on-the-moved-thread"]), "so does a Client A peer");
    assert_eq!(w.notes(None, &moved).await, words(&["home-thread", "made-on-the-moved-thread"]), "the member reads every note");
}

/// A project-less helper under a Client A thread, its own tie and its
/// item's made with an account that reaches everywhere: its parent moved
/// out to Home, the helper, its parent and a Home thread are given none of
/// their comments. The other way, a Home thread's helper's tie gives
/// nothing to Client A once the parent moves in. The member reads them all.
/// That Home helper's tie is made through the Clients account, and a tie
/// made afresh through it after the move gives the helper and a Client A
/// peer its notes, so only the open pin withholds the Home tie's, not its
/// account.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helpers_tie_gives_no_notes_across_the_wall_its_parent_moved_over() {
    let mut w = World::start("sealed-notes-helper-move").await;
    let Walls { client_a, open_account, clients_account, .. } = walls(&mut w).await;

    // Client A → Home.
    let parent = w.thread(Some(&client_a), "Clause review");
    let helper = w.helper(&parent, "Clause notes");
    let item = w.owed_item(&helper, "Clause 9");
    w.claim(&item, &helper);
    w.tie(&open_account, 100, None, Some(&helper), "sealed-helper").await;
    w.tie(&open_account, 101, Some(&item), None, "sealed-helper-item").await;
    w.move_thread_home(&parent);
    let home = w.thread(None, "Errands");
    assert_eq!(w.notes(Some(&helper), &helper).await, words(&[]), "Client A → Home: the helper reads none");
    assert_eq!(w.notes(Some(&parent), &helper).await, words(&[]), "Client A → Home: its parent reads none");
    assert_eq!(w.notes(Some(&home), &helper).await, words(&[]), "Client A → Home: a Home thread reads none");
    assert_eq!(w.notes(None, &helper).await, words(&["sealed-helper", "sealed-helper-item"]), "the member reads every note");

    // Home → Client A.
    let parent = w.thread(None, "Errand run");
    let helper = w.helper(&parent, "Errand notes");
    w.tie(&clients_account, 102, None, Some(&helper), "open-helper").await;
    w.move_thread(&parent, &client_a);
    let peer = w.thread(Some(&client_a), "Clause drafting");
    assert_eq!(w.notes(Some(&helper), &helper).await, words(&[]), "Home → Client A: the helper reads none");
    assert_eq!(w.notes(Some(&peer), &helper).await, words(&[]), "Home → Client A: a Client A peer reads none");
    w.tie(&clients_account, 103, None, Some(&helper), "made-after-the-move").await;
    assert_eq!(w.notes(Some(&helper), &helper).await, words(&["made-after-the-move"]), "the helper reads the Clients account's notes on a tie made after the move");
    assert_eq!(w.notes(Some(&peer), &helper).await, words(&["made-after-the-move"]), "so does a Client A peer");
    assert_eq!(w.notes(None, &helper).await, words(&["made-after-the-move", "open-helper"]), "the member reads every note");
}

/// A tie from before walls were pinned (no pin) on a Home item, the item
/// carried into Client A by a move before the upgrade: the Client A thread
/// holding it is given none of its comments; the member reads them all.
/// Tied through the Clients account, which Client A reads (a tie made
/// afresh there through it gives its notes), so only the item's project
/// (`Viewer::sees_pr_link`) withholds the old tie's, not its account.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_home_items_tie_carried_across_a_wall_gives_it_no_notes() {
    let mut w = World::start("sealed-notes-legacy-carried-item").await;
    let Walls { client_a, clients_account, .. } = walls(&mut w).await;
    let sealed = w.thread(Some(&client_a), "Clause review");
    let home = w.thread(None, "Errands");
    let item = w.owed_item(&home, "Clause 9");
    let link = w.tie(&clients_account, 110, Some(&item), None, "old-home-item").await;
    w.move_item(&item, &client_a);
    w.unpin(&link);
    w.claim(&item, &sealed);
    assert_eq!(w.notes(Some(&sealed), &sealed).await, words(&[]), "an old Home item's tie carried into Client A: no notes there");
    w.tie(&clients_account, 114, Some(&item), None, "made-in-client-a").await;
    assert_eq!(w.notes(Some(&sealed), &sealed).await, words(&["made-in-client-a"]), "Client A reads the Clients account's notes on a tie made there");
    assert_eq!(w.notes(None, &sealed).await, words(&["made-in-client-a", "old-home-item"]), "the member reads every note");
}

/// A Home thread's own tie from before pins, the thread carried into
/// Client A: neither it nor a Client A peer is given its comments. Tied
/// through the Clients account, which both read, so only the thread's
/// project withholds the old tie's notes, not its account.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_home_threads_tie_carried_across_a_wall_gives_it_no_notes() {
    let mut w = World::start("sealed-notes-legacy-carried-thread").await;
    let Walls { client_a, clients_account, .. } = walls(&mut w).await;
    let sealed = w.thread(Some(&client_a), "Clause review");
    let moved = w.thread(None, "Errand notes");
    let link = w.tie(&clients_account, 111, None, Some(&moved), "old-home-thread").await;
    w.move_thread(&moved, &client_a);
    w.unpin(&link);
    assert_eq!(w.notes(Some(&moved), &moved).await, words(&[]), "the carried thread reads none of its old tie");
    assert_eq!(w.notes(Some(&sealed), &moved).await, words(&[]), "a Client A peer reads none");
    w.tie(&clients_account, 115, None, Some(&moved), "made-in-client-a").await;
    assert_eq!(w.notes(Some(&moved), &moved).await, words(&["made-in-client-a"]), "the carried thread reads the Clients account's notes on a tie made there");
    assert_eq!(w.notes(Some(&sealed), &moved).await, words(&["made-in-client-a"]), "so does a Client A peer");
    assert_eq!(w.notes(None, &moved).await, words(&["made-in-client-a", "old-home-thread"]), "the member reads every note");
}

/// An unpinned tie on an item a sealed helper owes, the item moved straight
/// into an open project: the open thread holding it there is given none of
/// its comments.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_sealed_helpers_item_tie_gives_an_open_holder_no_notes() {
    let mut w = World::start("sealed-notes-legacy-helper-item").await;
    let Walls { client_a, launch, open_account, .. } = walls(&mut w).await;
    let parent = w.thread(Some(&client_a), "Clause review");
    let helper = w.helper(&parent, "Clause notes");
    let item = w.owed_item(&helper, "Clause 9");
    let link = w.tie(&open_account, 112, Some(&item), None, "old-sealed-helper-item").await;
    w.unpin(&link);
    w.move_item(&item, &launch);
    let open = w.thread(Some(&launch), "Print run");
    w.claim(&item, &open);
    assert_eq!(w.notes(Some(&open), &open).await, words(&[]), "the open holder reads none");
    assert_eq!(w.notes(None, &open).await, words(&["old-sealed-helper-item"]), "the member reads every note");
}

/// A tie from before pins on a Home item (item only) the Home thread that
/// owes it holds, that thread carried into Client A before the upgrade (the
/// item itself stays in no project): neither the carried owner nor a
/// Client A peer is given its comments. The member reads them all. Tied
/// through the Clients account, which both read, so only the carried owner
/// (`git::owner_carried`) withholds the old tie's notes, not its account.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_home_items_tie_whose_owner_was_carried_across_a_wall_gives_it_no_notes() {
    let mut w = World::start("sealed-notes-legacy-carried-owner").await;
    let Walls { client_a, clients_account, .. } = walls(&mut w).await;
    let owner = w.thread(None, "Errands");
    let item = w.owed_item(&owner, "Clause 9");
    w.claim(&item, &owner);
    let link = w.tie(&clients_account, 113, Some(&item), None, "old-home-owner-item").await;
    w.move_thread(&owner, &client_a);
    w.unpin(&link);
    let peer = w.thread(Some(&client_a), "Clause review");
    assert_eq!(w.notes(Some(&owner), &owner).await, words(&[]), "the carried owner reads none of its item's old tie");
    assert_eq!(w.notes(Some(&peer), &owner).await, words(&[]), "a Client A peer reads none");
    w.tie(&clients_account, 116, Some(&item), None, "made-in-client-a").await;
    assert_eq!(w.notes(Some(&owner), &owner).await, words(&["made-in-client-a"]), "the carried owner reads the Clients account's notes on a tie made there");
    assert_eq!(w.notes(Some(&peer), &owner).await, words(&["made-in-client-a"]), "so does a Client A peer");
    assert_eq!(w.notes(None, &owner).await, words(&["made-in-client-a", "old-home-owner-item"]), "the member reads every note");
}
