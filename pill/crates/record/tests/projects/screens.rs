//! What the screens read: when a thread was last seen, a collection's rows
//! as they are, sources of past sessions, how a place keeps its threads,
//! channels and contacts, and what Memory was asked.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

fn seen(thread: &ThreadId, rev: Revision) -> Command {
    Command::ThreadSeen(ThreadSeen {
        thread: thread.clone(),
        rev,
    })
}

fn kinds(rows: &[AnyRow]) -> Vec<RowKind> {
    rows.iter().map(AnyRow::kind).collect()
}

/// The member opens a thread in the morning and again after lunch. Its
/// `seen` row says when, so a screen can list what he opened lately. A
/// collection's rows can be read as they are, without what left it: an
/// answered ask is not among the open rows.
#[test]
fn a_seen_row_says_when_and_a_collection_reads_as_it_is() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let notes = w.discussion(&launch, "Release notes");
    let opened = w.now;
    let rev = w.store.revision();
    w.ok(w.member(), seen(&notes, rev));
    let row = |w: &World| {
        w.store
            .all::<Seen>()
            .unwrap()
            .into_iter()
            .next()
            .expect("a seen row")
    };
    assert_eq!(row(&w).at, opened);
    w.pass(4 * HOUR);
    w.ok(
        w.member(),
        Command::ThreadRename(ThreadRename {
            thread: notes.clone(),
            title: "Release notes, final".into(),
        }),
    );
    let rev = w.store.revision();
    w.ok(w.member(), seen(&notes, rev));
    assert_eq!(row(&w).at, opened + 4 * HOUR);

    // The threads collection as it is: the thread and the member's seen
    // row, at the revision they are as of.
    let (at, rows) = w.store.rows_in(SyncCollection::Threads).unwrap();
    assert_eq!(at, w.store.revision());
    let mut found: Vec<&str> = kinds(&rows).iter().map(RowKind::as_str).collect();
    found.sort();
    assert_eq!(found, vec!["seen", "thread"]);

    // An ask that was answered has left the open rows; the feed from zero
    // still says it went.
    let mut ask = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: None,
        to: None,
        title: "Which date?".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![NewPart {
            id: None,
            spec: PartSpec::Text {
                question: "Which date should the notes go out?".into(),
                multiline: false,
                initial: String::new(),
                placeholder: String::new(),
            },
            required: true,
            recommended: None,
            on: None,
            blocks: Vec::new(),
            when: None,
        }],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    };
    let answered: AskId = made(&w.ok(World::agent(&notes), Command::AskRaise(ask.clone())));
    ask.title = "Which time?".into();
    let open: AskId = made(&w.ok(World::agent(&notes), Command::AskRaise(ask)));
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: answered.clone(),
            part: "p1".into(),
            value: AnswerValue::Text {
                text: "Tuesday".into(),
            },
            through: "the app".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    let (_, rows) = w.store.rows_in(SyncCollection::Open).unwrap();
    let asks: Vec<String> = rows
        .iter()
        .filter(|row| row.kind() == RowKind::Ask)
        .map(|row| row.key())
        .collect();
    assert_eq!(asks, vec![open.to_string()]);
    let gone = w
        .store
        .changes_since(SyncCollection::Open, Revision::ZERO)
        .unwrap()
        .into_iter()
        .any(|change| matches!(change, Change::Gone { row, .. } if row.id == answered.as_str()));
    assert!(gone);
}

/// Hermes is no harness of the record, but its folder may be added as a
/// source read for its usage alone; that adds no harness that could run.
#[test]
fn a_hermes_folder_is_added_for_its_usage_and_is_no_harness() {
    let mut w = World::new();
    let node: NodeId = IdGen::new().id(START);
    let add = |harness: &str| {
        Command::SourceAdd(SourceAdd { node: node.clone(), path: format!("/home/.{harness}"), name: harness.into(), format: SourceFormat::Harness { harness: harness.into() }, project: None })
    };
    w.ok(w.member(), add("hermes"));
    assert!(w.store.find::<Harness>("hermes").unwrap().is_none(), "no harness to run");
    w.refused(w.member(), add("some-other-tool"));
}

/// A machine paired as `name`, that says its home is `home`.
fn homed(w: &mut World, name: &str, digit: &str, home: Option<&str>) -> NodeId {
    let node: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", digit.repeat(64)) })));
    says_home(w, &node, home);
    node
}

fn says_home(w: &mut World, node: &NodeId, home: Option<&str>) {
    let said = NodeReported { node: node.clone(), os: "macOS 27".into(), sandbox: None, capacity: None, threads_dir: None, home: home.map(str::to_owned) };
    let _ = w.hub(Command::HubNodeReported(said));
}

fn codex_at(node: &NodeId, path: &str) -> Command {
    Command::SourceAdd(SourceAdd { node: node.clone(), path: path.into(), name: "Codex".into(), format: SourceFormat::Harness { harness: "codex".into() }, project: None })
}

/// The paths of the sources on `node`, in order.
fn paths_on(w: &World, node: &NodeId) -> Vec<String> {
    let mut paths: Vec<String> = w.store.all::<SessionSource>().unwrap().into_iter().filter(|row| &row.node == node).map(|row| row.path).collect();
    paths.sort();
    paths
}

/// A folder under a machine's home is one source, whether its path starts
/// at `~/` or is written whole: added the other way it is refused, by the
/// path it was added with.
#[test]
fn a_folder_under_a_machines_home_is_one_source_however_it_is_written() {
    let mut w = World::new();
    w.harness("codex");
    let studio = homed(&mut w, "Studio", "a", Some("/Users/ana/"));
    assert_eq!(w.store.find::<Node>(studio.as_str()).unwrap().unwrap().home.as_deref(), Some("/Users/ana"));
    let (short, whole) = ("~/.codex/sessions", "/Users/ana/.codex/sessions");
    for (first, then) in [(short, vec![whole, "/Users/ana/.codex/sessions/", "~/.codex//sessions/"]), (whole, vec![short, "~/.codex/sessions/"])] {
        w.ok(w.member(), codex_at(&studio, first));
        for path in then {
            match w.refused(w.member(), codex_at(&studio, path)) {
                Rejected::Exists { row } => assert_eq!(row, RowRef::new(RowKind::SessionSource, format!("{studio}:{path}")), "{path}: as it was asked"),
                other => panic!("{path}: {other:?}"),
            }
        }
        assert_eq!(paths_on(&w, &studio), [first]);
        w.ok(w.member(), Command::SourceRemove(SourceRemove { node: studio.clone(), path: first.into() }));
    }

    // The home itself.
    w.ok(w.member(), codex_at(&studio, "~"));
    assert!(matches!(w.refused(w.member(), codex_at(&studio, "/Users/ana")), Rejected::Exists { .. }));

    // On Windows, either slash and any case.
    let desk = homed(&mut w, "Desk", "b", Some("C:\\Users\\Ana"));
    w.ok(w.member(), codex_at(&desk, short));
    assert!(matches!(w.refused(w.member(), codex_at(&desk, "c:\\users\\ana\\.codex\\sessions")), Rejected::Exists { .. }));
    w.ok(w.member(), codex_at(&desk, "D:\\Users\\Ana\\.codex\\sessions"));
}

/// A thread is told no machine's home, so one that adds a folder there
/// already, on the member's direct word, is refused by the path it gave,
/// never by the one that writes the home out: it may see neither that source
/// nor its project. With no word of his it is asked of him, and told nothing.
#[test]
fn a_thread_refused_a_folder_is_not_told_the_machines_home() {
    let mut w = World::new();
    w.harness("codex");
    let studio = homed(&mut w, "Studio", "a", Some("/Users/ana"));
    w.ok(w.member(), codex_at(&studio, "/Users/ana/.codex/sessions"));
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    let add = codex_at(&studio, "~/.codex/sessions");

    let asked = w.ok(World::agent(&talk), add.clone());
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    assert!(!serde_json::to_string(&asked.output).unwrap().contains("/Users/ana"), "{:?}", asked.output);

    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: talk.clone(), text: "Add my Codex sessions to Memory".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: talk.clone(), person_waiting: true, move_up_only_if_queued: false }));
    assert!(w.store.find::<Thread>(talk.as_str()).unwrap().unwrap().directed_by.is_some(), "the premise: its turn is on his word");
    match w.refused(World::agent(&talk), add.clone()) {
        Rejected::Exists { row } => assert_eq!(row, RowRef::new(RowKind::SessionSource, format!("{studio}:~/.codex/sessions"))),
        other => panic!("{other:?}"),
    }
    // So is the member: the refusal never says how the one there is written.
    match w.refused(w.member(), add) {
        Rejected::Exists { row } => assert_eq!(row, RowRef::new(RowKind::SessionSource, format!("{studio}:~/.codex/sessions"))),
        other => panic!("{other:?}"),
    }
    assert_eq!(paths_on(&w, &studio), ["/Users/ana/.codex/sessions"]);
}

/// Nor on the turn the member started, where a thread's source for its own
/// project is added as him with no direct word carried (`ctx.in_turn`).
#[test]
fn a_thread_refused_a_folder_for_its_own_project_is_not_told_the_machines_home() {
    let mut w = World::new();
    w.harness("codex");
    let studio = homed(&mut w, "Studio", "a", Some("/Users/ana"));
    w.ok(w.member(), codex_at(&studio, "/Users/ana/.codex/sessions"));
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: talk.clone(), text: "Add my Codex sessions to Memory".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: talk.clone(), person_waiting: true, move_up_only_if_queued: false }));

    let add = Command::SourceAdd(SourceAdd { node: studio.clone(), path: "~/.codex/sessions".into(), name: "Codex".into(), format: SourceFormat::Harness { harness: "codex".into() }, project: Some(launch.clone()) });
    let refused = w.refused(World::agent(&talk), add);
    assert!(!format!("{refused:?}").contains("/Users/ana"), "told the home: {refused:?}");
    match refused {
        Rejected::Exists { row } => assert_eq!(row, RowRef::new(RowKind::SessionSource, format!("{studio}:~/.codex/sessions"))),
        other => panic!("{other:?}"),
    }
    assert_eq!(paths_on(&w, &studio), ["/Users/ana/.codex/sessions"]);
}

/// A yes to a folder that is there already has nothing left to add: the ask
/// is closed, its yes spent, and the thread that asked told not to ask
/// again. Nobody is told the path it is kept under (here one a sealed
/// project's source has, with the home written out), the owner's assistant
/// answering for him no more than the thread that asked.
#[test]
fn a_yes_to_a_folder_there_already_closes_its_ask_and_says_no_kept_path() {
    let (short, whole) = ("~/.codex/sessions", "/Users/ana/.codex/sessions");
    for by_assistant in [false, true] {
        for kept in [whole, short] {
            let case = format!("kept as {kept}, answered by the assistant: {by_assistant}");
            let mut w = World::new();
            w.harness("codex");
            let studio = homed(&mut w, "Studio", "a", Some("/Users/ana"));
            w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "Line".into(), kind: "example".into(), assistant: true, ..ChannelAdd::default() }));
            let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant thread");
            let client = w.project("Client A");
            let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A".into(), sealed: true })));
            w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(vault) }));
            let launch = w.project("Spring launch");
            let talk = w.discussion(&launch, "The press kit");

            let asked = w.ok(World::agent(&talk), codex_at(&studio, short));
            let Output::Raised { ask } = asked.output else { panic!("{case}: asked of the member: {:?}", asked.output) };
            // There by the time he says yes.
            w.ok(w.member(), Command::SourceAdd(SourceAdd { node: studio.clone(), path: kept.into(), name: "Codex".into(), format: SourceFormat::Harness { harness: "codex".into() }, project: Some(client.clone()) }));
            let yes = Command::AskAnswer(AskAnswer {
                retention_sources: Default::default(),
                note_files: Vec::new(),
                note_stored: Vec::new(),
                note_refs: Vec::new(),
                kept_files: Vec::new(),
                ask: ask.id.clone(),
                part: ask.parts[0].id.clone(),
                value: AnswerValue::Yes,
                through: "the app".into(),
                note: String::new(),
                expect_rev: None,
            });
            let by = if by_assistant { World::agent(&assistant) } else { w.member() };
            let said = w.ok(by, yes);

            let closed = w.ask(&ask.id);
            assert_eq!(closed.state, AskState::Withdrawn, "{case}");
            assert!(closed.parts[0].answer.as_ref().is_some_and(|given| given.used.is_some()), "{case}: the yes is spent");
            let note = closed.withdrawn.as_ref().map(|w| w.note.clone()).unwrap_or_default();
            assert!(note.contains("already added"), "{case}: {note}");
            assert!(events_of(&said.events, EventKind::SettingChanged).is_empty(), "{case}: nothing changed");
            let told: Vec<String> = w.store.find::<Thread>(talk.as_str()).unwrap().unwrap().queued.into_iter().map(|m| m.text).collect();
            assert!(told.iter().any(|text| text.starts_with("Your change (`source.add`) was not made: ")), "{case}: {told:?}");
            for (what, words) in [("the note", note), ("the thread", told.join("\n")), ("the answer", format!("{:?} {:?}", said.output, said.events)), ("the ask", format!("{closed:?}"))] {
                assert!(!words.contains("/Users/ana") && !words.contains("Client A"), "{case}: {what} says where it is kept: {words}");
            }
            assert_eq!(paths_on(&w, &studio), [kept], "{case}: not added again");
        }
    }
}

/// A thread's folder is asked of the member only as one that could be
/// added: its path named, and its harness known to the record, or read for
/// its usage alone. Any other is refused to the thread, and no ask is raised.
#[test]
fn a_folder_of_no_known_harness_is_refused_to_a_thread_and_never_asked() {
    let mut w = World::new();
    w.harness("codex");
    let studio = homed(&mut w, "Studio", "a", Some("/Users/ana"));
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    let read_as = |harness: &str, path: &str| {
        Command::SourceAdd(SourceAdd { node: studio.clone(), path: path.into(), name: "Past work".into(), format: SourceFormat::Harness { harness: harness.into() }, project: None })
    };
    for (harness, path, says) in [("some-other-tool", "~/.other/sessions", "`some-other-tool` is not a harness the record knows"), ("codex", " ", "the folder's path")] {
        match w.refused(World::agent(&talk), read_as(harness, path)) {
            Rejected::Invalid { reason } => assert!(reason.contains(says), "{harness} at {path:?}: {reason}"),
            other => panic!("{harness} at {path:?}: {other:?}"),
        }
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing is asked of the member");

    for harness in ["codex", "hermes"] {
        let asked = w.ok(World::agent(&talk), read_as(harness, &format!("~/.{harness}/sessions")));
        assert!(matches!(asked.output, Output::Raised { .. }), "{harness}: {:?}", asked.output);
    }
}

/// A harness removed after a thread asked for a folder of its sessions: the
/// member's yes can add nothing, so the ask is closed, its yes spent, and
/// the thread told why. It is never left open on a yes that can't run.
#[test]
fn a_yes_to_a_folder_whose_harness_is_gone_closes_its_ask_and_says_why() {
    let mut w = World::new();
    w.harness("codex");
    let studio = homed(&mut w, "Studio", "a", Some("/Users/ana"));
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    let asked = w.ok(World::agent(&talk), codex_at(&studio, "~/.codex/sessions"));
    let Output::Raised { ask } = asked.output else { panic!("asked of the member: {:?}", asked.output) };
    w.ok(w.member(), Command::HarnessRemove(OnHarness { harness: "codex".into() }));

    let yes = Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.id.clone(),
        part: ask.parts[0].id.clone(),
        value: AnswerValue::Yes,
        through: "the app".into(),
        note: String::new(),
        expect_rev: None,
    });
    let said = w.ok(w.member(), yes);

    let closed = w.ask(&ask.id);
    assert_eq!(closed.state, AskState::Withdrawn);
    assert!(closed.parts[0].answer.as_ref().is_some_and(|given| given.used.is_some()), "the yes is spent");
    let note = closed.withdrawn.as_ref().map(|w| w.note.clone()).unwrap_or_default();
    assert!(note.contains("can no longer be done as it was asked"), "{note}");
    assert!(events_of(&said.events, EventKind::SettingChanged).is_empty(), "nothing changed");
    assert!(paths_on(&w, &studio).is_empty(), "nothing is added");
    let told: Vec<String> = w.store.find::<Thread>(talk.as_str()).unwrap().unwrap().queued.into_iter().map(|m| m.text).collect();
    assert!(told.iter().any(|text| text.starts_with("Your change (`source.add`) was not made: ") && text.contains("`codex` is not a harness the record knows")), "{told:?}");
}

/// Only a machine's own home, as it said it, is its `~`: another account's
/// folder, one whose name starts the same, and another machine's are folders
/// of their own, and so is every path on a machine that says no home. The
/// same folder read as another thing is another source, as it was.
#[test]
fn another_accounts_folder_is_never_taken_for_the_machines_own() {
    let mut w = World::new();
    w.harness("codex");
    let studio = homed(&mut w, "Studio", "a", Some("/Users/ana"));
    let mini = homed(&mut w, "Mini", "b", Some("/Users/sam"));
    let older = homed(&mut w, "Older", "c", None);
    let every = ["/Users/ana2/.codex/sessions", "/Users/sam/.codex/sessions", "/home/ana/.codex/sessions", "/root/.codex/sessions", "~/.codex/sessions", "~/.codex/sessions2"];
    for path in every {
        w.ok(w.member(), codex_at(&studio, path));
    }
    assert_eq!(paths_on(&w, &studio), every);
    // What is another account's there is this one's own here, and the other
    // way round.
    w.ok(w.member(), codex_at(&mini, "~/.codex/sessions"));
    w.ok(w.member(), codex_at(&mini, "/Users/ana/.codex/sessions"));
    assert!(matches!(w.refused(w.member(), codex_at(&mini, "/Users/sam/.codex/sessions")), Rejected::Exists { .. }));

    for path in ["~/.codex/sessions", "/Users/ana/.codex/sessions", "/Users/ana/.codex/sessions/"] {
        w.ok(w.member(), codex_at(&older, path));
        assert!(matches!(w.refused(w.member(), codex_at(&older, path)), Rejected::Exists { .. }), "the same path, as ever");
    }
    // One that is no home a path could be told by is not kept.
    for not_taken in ["/", "Users/ana", "/Users/../ana"] {
        says_home(&mut w, &older, Some(not_taken));
        assert_eq!(w.store.find::<Node>(older.as_str()).unwrap().unwrap().home, None, "{not_taken}");
    }

    let open = Command::SourceAdd(SourceAdd { node: studio.clone(), path: "/Users/ana/.codex/sessions".into(), name: "Notes".into(), format: SourceFormat::Open, project: None });
    w.ok(w.member(), open);
}

/// One folder kept under both spellings, from before its machine said its
/// home: each is read, read again and removed as itself, and only once both
/// are gone may the folder be added again.
#[test]
fn a_folder_kept_twice_from_before_is_read_and_removed_each_as_itself() {
    let mut w = World::new();
    w.harness("codex");
    let studio = homed(&mut w, "Studio", "a", None);
    let (short, whole) = ("~/.codex/sessions", "/Users/ana/.codex/sessions");
    w.ok(w.member(), codex_at(&studio, short));
    w.ok(w.member(), codex_at(&studio, whole));
    says_home(&mut w, &studio, Some("/Users/ana"));
    assert_eq!(paths_on(&w, &studio), [whole, short], "both stay");

    let row = |w: &World, path: &str| w.store.find::<SessionSource>(&format!("{studio}:{path}")).unwrap().unwrap();
    for (path, sessions) in [(short, 3), (whole, 5)] {
        w.hub(Command::HubSourceRead(SourceRead { node: studio.clone(), path: path.into(), sessions, indexed: sessions, state: SourceState::Ready, ingested: None, unreadable: None, unreadable_folders: None })).unwrap();
        w.ok(w.member(), Command::SourceRescan(SourceRescan { node: studio.clone(), path: path.into(), full: false }));
    }
    assert_eq!((row(&w, short).sessions, row(&w, whole).sessions), (3, 5));

    w.ok(w.member(), Command::SourceRemove(SourceRemove { node: studio.clone(), path: short.into() }));
    assert_eq!(paths_on(&w, &studio), [whole]);
    assert!(matches!(w.refused(w.member(), codex_at(&studio, short)), Rejected::Exists { .. }), "the other is still there");
    w.ok(w.member(), Command::SourceRemove(SourceRemove { node: studio.clone(), path: whole.into() }));
    w.ok(w.member(), codex_at(&studio, short));
}

/// The member adds a folder of past sessions on the office machine, in an
/// harness's own format. It starts out indexing; the hub says how
/// many sessions it holds and how many are indexed, and then that it is
/// ready. A source that fails says why. Removing it leaves the sessions
/// where they are.
#[test]
fn a_source_of_past_sessions_says_how_reading_it_goes() {
    let mut w = World::new();
    w.harness("a harness");
    // A machine of the workspace's: a thread names no other.
    let node: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Office".into(), public_key: format!("sha256:{}", "7c".repeat(32)) })));
    let add = |format: SourceFormat| {
        Command::SourceAdd(SourceAdd {
            node: node.clone(),
            path: "/home/sessions".into(),
            name: "Last year's work".into(),
            format,
            project: None,
        })
    };
    // Only the member adds one, in the format of a harness that was added
    // or in the open one.
    let launch = w.project("Spring launch");
    let agent = w.thread(Some(&launch), "Background reading");
    // A thread's is asked of the member first.
    assert!(matches!(
        w.ok(
            World::agent(&agent),
            add(SourceFormat::Harness {
                harness: "a harness".into()
            })
        )
        .output,
        Output::Raised { .. }
    ));
    w.refused(
        w.member(),
        add(SourceFormat::Harness {
            harness: "a harness nobody added".into(),
        }),
    );
    w.ok(
        w.member(),
        add(SourceFormat::Harness {
            harness: "a harness".into(),
        }),
    );
    assert!(matches!(
        w.refused(w.member(), add(SourceFormat::Open)),
        Rejected::Exists { .. }
    ));
    let row = |w: &World| {
        w.store
            .all::<SessionSource>()
            .unwrap()
            .into_iter()
            .next()
            .expect("the source")
    };
    assert_eq!(row(&w).state, SourceState::Indexing);
    assert_eq!(row(&w).last_read, None);

    let read = |sessions: u64, indexed: u64, state: SourceState| {
        Command::HubSourceRead(SourceRead {
            node: node.clone(),
            path: "/home/sessions".into(),
            sessions,
            indexed,
            state,
            ingested: None,
            unreadable: None,
            unreadable_folders: None,
        })
    };
    // Only the hub says how reading goes.
    assert!(matches!(
        w.refused(w.member(), read(10, 4, SourceState::Indexing)),
        Rejected::HubOnly { .. }
    ));
    w.hub(read(120, 40, SourceState::Indexing)).unwrap();
    assert_eq!((row(&w).sessions, row(&w).indexed), (120, 40));
    assert_eq!(row(&w).last_read, Some(w.now));
    w.pass(MINUTE);
    w.hub(read(120, 120, SourceState::Ready)).unwrap();
    assert_eq!(row(&w).state, SourceState::Ready);
    // How many the hub holds whole is said when it changes, and kept when not.
    let ingested = |ingested: u64| {
        Command::HubSourceRead(SourceRead {
            node: node.clone(),
            path: "/home/sessions".into(),
            sessions: 120,
            indexed: 120,
            state: SourceState::Ready,
            ingested: Some(ingested),
            unreadable: Some(2),
            unreadable_folders: Some(1),
        })
    };
    w.hub(ingested(90)).unwrap();
    assert_eq!((row(&w).ingested, row(&w).unreadable, row(&w).unreadable_folders), (90, 2, 1));
    w.hub(read(120, 120, SourceState::Ready)).unwrap();
    assert_eq!((row(&w).ingested, row(&w).unreadable), (90, 2), "left out, they stay as they were");
    assert!(w.hub(read(120, 121, SourceState::Ready)).is_err());
    assert!(w
        .hub(read(120, 120, SourceState::Failed { reason: " ".into() }))
        .is_err());
    w.hub(read(
        120,
        120,
        SourceState::Failed {
            reason: "the folder cannot be read".into(),
        },
    ))
    .unwrap();
    // A screen reads it with the rest of the core rows.
    let (_, rows) = w.store.rows_in(SyncCollection::Core).unwrap();
    assert!(kinds(&rows).contains(&RowKind::SessionSource));

    // Read again: the member's to ask, of a folder there is; its node is
    // told, and how it goes comes back as every read does.
    let rescan = |path: &str, full: bool| Command::SourceRescan(SourceRescan { node: node.clone(), path: path.into(), full });
    let before = row(&w);
    let asked = w.ok(w.member(), rescan("/home/sessions", true));
    assert_eq!(row(&w).state, before.state, "the record waits for the node");
    assert_eq!(events_of(&asked.events, EventKind::SourceRescanned)[0].detail["full"], true);
    assert!(matches!(w.refused(w.member(), rescan("/home/nowhere", false)), Rejected::NotFound { .. }));

    w.ok(
        w.member(),
        Command::SourceRemove(SourceRemove {
            node: node.clone(),
            path: "/home/sessions".into(),
        }),
    );
    assert!(w.store.all::<SessionSource>().unwrap().is_empty());
}

/// A place says how long it keeps an idle thread and how an agent
/// harness there is updated: by itself, after asking, or never. Left out,
/// the place keeps threads its own way and asks first.
#[test]
fn a_place_says_how_long_it_keeps_an_idle_thread_and_how_it_is_updated() {
    let mut w = World::new();
    let office = w.place("The office machine", 2);
    let place = |w: &World| w.store.find::<Place>(office.as_str()).unwrap().unwrap();
    assert_eq!(place(&w).keeps_idle, None);
    assert_eq!(place(&w).updates, Updates::AskFirst);
    let update = |keeps_idle: Option<Millis>, updates: Option<Updates>, clear: bool| {
        Command::PlaceUpdate(PlaceUpdate { region: None, 
            kind: None,
            place: office.clone(),
            name: None,
            keeps_idle,
            updates,
            clear_keeps_idle: clear,
            at_once: None,
            when_full: None,
            state: None,
        })
    };
    w.ok(
        w.member(),
        update(Some(30 * MINUTE), Some(Updates::Itself), false),
    );
    assert_eq!(place(&w).keeps_idle, Some(30 * MINUTE));
    assert_eq!(place(&w).updates, Updates::Itself);
    w.refused(w.member(), update(Some(0), None, false));
    w.refused(w.member(), update(Some(MINUTE), None, true));
    w.ok(w.member(), update(None, Some(Updates::Never), true));
    assert_eq!(place(&w).keeps_idle, None);
    assert_eq!(place(&w).updates, Updates::Never);

    let rented: PlaceId = made(&w.ok(
        w.member(),
        Command::PlaceAdd(PlaceAdd { region: None, reach: None, 
            kind: PlaceKind::Node,
            id: None,
            keeps_idle: Some(5 * MINUTE),
            updates: Some(Updates::Never),
            provider: "a provider".into(),
            name: "A rented box".into(),
            location: Where::Vm,
            at_once: 1,
            when_full: WhenFull::Queue,
        }),
    ));
    let row = w.store.find::<Place>(rented.as_str()).unwrap().unwrap();
    assert_eq!(
        (row.keeps_idle, row.updates),
        (Some(5 * MINUTE), Updates::Never)
    );
}

/// A legal matter is reached by email and by chat. The email channel calls
/// the assistant by its own name and starts a conversation fresh after a
/// day's rest; the adapter keeps its own settings beside them. A contact,
/// the other side's counsel, has an address on each channel. Who answers
/// is not the contact's to say: a rule sends their messages to the matter,
/// whose Hive answers, and setting it again replaces it.
#[test]
fn a_contact_is_reached_on_channels_and_answered_by_hive_or_the_assistant() {
    let mut w = World::new();
    let matter = w.project("Supplier agreement");
    let mut settings = ChannelSettings {
        assistant_name: Some("The desk".into()),
        fresh_after: Some(DAY),
        adapter: Default::default(),
    };
    settings
        .adapter
        .insert("mailbox".into(), serde_json::json!("counsel@desk.example"));
    let add = |name: &str, settings: ChannelSettings| {
        Command::ChannelAdd(ChannelAdd {
            name: name.into(),
            kind: name.into(),
            settings,
            ..ChannelAdd::default()
        })
    };
    w.ok(w.member(), add("email", settings.clone()));
    w.ok(w.member(), add("chat", ChannelSettings::default()));
    let email = w.store.find::<Channel>("email").unwrap().unwrap();
    assert_eq!(email.settings, settings);
    let json = serde_json::to_value(&email.settings).unwrap();
    assert_eq!(json["mailbox"], "counsel@desk.example");
    assert_eq!(json["assistant_name"], "The desk");
    let blank = ChannelSettings { fresh_after: Some(0), ..Default::default() };
    w.refused(w.member(), add("fax", blank));

    let address = |channel: &str, at: &str| Address {
        channel: channel.into(),
        address: at.into(),
        kind: None,
    };
    let counsel = |addresses: Vec<Address>| {
        Command::ContactAdd(ContactAdd {
            id: None,
            name: "Their counsel".into(),
            addresses,
            place: None,
            projects: vec![matter.clone()],
        })
    };
    // Every address is on a channel the workspace has.
    w.refused(w.member(), counsel(vec![address("post", "1 High Street")]));
    let contact: ContactId = made(&w.ok(
        w.member(),
        counsel(vec![
            address("email", "counsel@firm.example"),
            address("chat", "@counsel"),
        ]),
    ));
    let row = w.store.find::<Contact>(contact.as_str()).unwrap().unwrap();
    assert_eq!(row.addresses.len(), 2);

    let rule = |project: Option<ProjectId>| {
        Command::ChannelRuleSet(ChannelRuleSet {
            channel: "email".into(),
            matches: "counsel@firm.example".into(),
            project,
            place: None,
            on: true,
            reply: "within a day".into(),
        })
    };
    w.ok(w.member(), rule(None));
    w.ok(w.member(), rule(Some(matter.clone())));
    let rules = w.store.all::<ChannelRule>().unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].project, Some(matter.clone()));

    w.ok(
        w.member(),
        Command::ContactRemove(OnContact {
            contact: contact.clone(),
        }),
    );
    assert!(w.store.all::<Contact>().unwrap().is_empty());
}

/// The member asks Memory what was decided about the venue; later a
/// thread asks what the supplier's last price was. Each question is kept
/// with who asked, when, the answer and what it came from, and the list
/// reads newest first. Only the hub writes them down, and only the member
/// or a thread asks.
#[test]
fn what_memory_was_asked_is_kept_newest_first() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let buyer = w.thread(Some(&launch), "Supplier prices");
    let recalled = |by: Actor, question: &str, from: Vec<RecalledFrom>| {
        Command::HubRecalled(Recalled {
            id: None,
            question: question.into(),
            by,
            answer: "An answer, with where it came from.".into(),
            from,
        })
    };
    let venue = recalled(
        w.member(),
        "What did we decide about the venue?",
        vec![RecalledFrom::Thread {
            thread: buyer.clone(),
            from_seq: Some(4),
            to_seq: Some(9),
        }],
    );
    assert!(matches!(
        w.refused(w.member(), venue.clone()),
        Rejected::HubOnly { .. }
    ));
    let first: RecallId = made(&w.hub(venue).unwrap());
    w.pass(MINUTE);
    let node: NodeId = IdGen::new().id(START);
    let second: RecallId = made(
        &w.hub(recalled(
            World::agent(&buyer),
            "What was the supplier's last price?",
            vec![RecalledFrom::Session {
                node,
                path: "/home/sessions".into(),
                session: "a session".into(),
            }],
        ))
        .unwrap(),
    );
    assert!(w
        .hub(recalled(Actor::Hub, "Who asked this?", Vec::new()))
        .is_err());

    let list = w.store.recalls(10).unwrap();
    let ids: Vec<RecallId> = list.iter().map(|row| row.id.clone()).collect();
    assert_eq!(ids, vec![second, first.clone()]);
    assert_eq!(list[0].by, World::agent(&buyer));
    assert_eq!(list[1].by, w.member());
    assert_eq!(list[1].at, START);
    assert_eq!(w.store.recalls(1).unwrap().len(), 1);
}

/// The workspace has one member and no command adds a second. A key
/// account names its own address, a base URL.
#[test]
fn one_member_and_an_account_at_its_own_address() {
    assert!(!command::COMMAND_NAMES.contains(&"member.pair"));
    assert!(!command::COMMAND_NAMES.contains(&"member.revoke"));
    let mut w = World::new();
    assert_eq!(w.store.all::<Member>().unwrap().len(), 1);
    let key = |address: &str| {
        Command::AccountAdd(AccountAdd {
            name: format!("A key at {address}"),
            provider: "a provider".into(),
            kind: AccountKind::Key,
            plan: String::new(),
            format: "messages".into(),
            address: address.into(),
            credential: "the key".into(),
            key_in: None,
            models: Default::default(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        })
    };
    w.ok(w.member(), key("https://proxy.example/v1"));
    w.ok(w.member(), key("http://127.0.0.1:8080"));
    w.refused(w.member(), key("proxy.example"));
    w.refused(w.member(), key("https://proxy.example/ v1"));
}

/// The assistant has one name, the workspace's, set in System: a fresh
/// workspace calls it `Pill-E`; any non-empty name is kept trimmed; an empty
/// one is `Pill-E` again. A channel's own `assistant_name` (an older row's)
/// is ignored, and an empty one no longer refuses the channel.
#[test]
fn the_assistant_has_one_name_the_workspaces() {
    let mut w = World::new();
    let ws = |w: &World| w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    assert_eq!(pill_proto::settings::DEFAULT_ASSISTANT_NAME, "Pill-E");
    assert_eq!(ws(&w).assistant_name, "Pill-E");
    assert_eq!(ws(&w).effective_assistant_name(), "Pill-E");

    let named = w.ok(w.member(), Command::WorkspaceNameAssistant(Named { name: "  Jarvis ".into() }));
    assert_eq!(ws(&w).assistant_name, "Jarvis");
    assert_eq!(events_of(&named.events, EventKind::AssistantNamed)[0].detail["name"], "Jarvis");
    w.ok(w.member(), Command::WorkspaceNameAssistant(Named { name: "Pill-E".into() }));
    assert_eq!(ws(&w).effective_assistant_name(), "Pill-E");
    w.ok(w.member(), Command::WorkspaceNameAssistant(Named { name: "   ".into() }));
    assert_eq!(ws(&w).assistant_name, "Pill-E");

    // A workspace row that never had a name reads as Pill-E.
    let mut row = serde_json::to_value(ws(&w)).unwrap();
    row.as_object_mut().unwrap().remove("assistant_name");
    let older: Workspace = serde_json::from_value(row).unwrap();
    assert_eq!(older.effective_assistant_name(), "Pill-E");
    assert_eq!(pill_proto::settings::effective_assistant_name(None), "Pill-E");

    w.ok(w.member(), Command::WorkspaceNameAssistant(Named { name: "Jarvis".into() }));
    let old_channel = ChannelSettings { assistant_name: Some(String::new()), ..ChannelSettings::default() };
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "chat".into(), kind: "chat".into(), settings: old_channel, ..ChannelAdd::default() }),
    );
    assert_eq!(ws(&w).effective_assistant_name(), "Jarvis");
}

/// The assistant's picture is optional: none by default, set to where the
/// hub keeps one, the same again changing nothing, and taken off. Only a
/// well-formed place is taken; an older row with none reads as none.
#[test]
fn the_assistant_has_an_optional_picture() {
    let mut w = World::new();
    let ws = |w: &World| w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    assert_eq!(ws(&w).assistant_picture, None);
    assert!(serde_json::to_value(ws(&w)).unwrap().get("assistant_picture").is_none(), "none is left out of the row");

    let at = format!("sha256:{}", "ab".repeat(32));
    let set = w.ok(w.member(), Command::WorkspaceSetAssistantPicture(SetAssistantPicture { picture: Some(at.clone()) }));
    assert_eq!(ws(&w).assistant_picture.as_deref(), Some(at.as_str()));
    assert_eq!(events_of(&set.events, EventKind::AssistantPictureSet)[0].detail["picture"], at.as_str());

    let again = w.ok(w.member(), Command::WorkspaceSetAssistantPicture(SetAssistantPicture { picture: Some(at.clone()) }));
    assert!(events_of(&again.events, EventKind::AssistantPictureSet).is_empty(), "the same picture again tells no one");

    for bad in ["sha256:", "sha256:xyz", "AB", "/etc/passwd", &format!("sha256:{}", "AB".repeat(32)), &format!("sha256:{}", "ab".repeat(33)), &format!("md5:{}", "ab".repeat(32))] {
        let refused = w.refused(w.member(), Command::WorkspaceSetAssistantPicture(SetAssistantPicture { picture: Some(bad.to_owned()) }));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{bad}: {refused:?}");
    }
    assert_eq!(ws(&w).assistant_picture.as_deref(), Some(at.as_str()), "a refused one changes nothing");

    let off = w.ok(w.member(), Command::WorkspaceSetAssistantPicture(SetAssistantPicture { picture: None }));
    assert_eq!(ws(&w).assistant_picture, None);
    assert_eq!(events_of(&off.events, EventKind::AssistantPictureSet)[0].detail["picture"], serde_json::Value::Null);
    let wire: SetAssistantPicture = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(wire.picture, None, "left out is none");
    assert_eq!(Command::WorkspaceSetAssistantPicture(wire).name(), "workspace.set_assistant_picture");
}
