//! Asks v2, slice 3c: the record's own asks carry what they would do as
//! review blocks on their part, beside the words they always had. A pinned
//! wiki page's change as a diff of the page; an outcome, a routine, a
//! role, an integration and its probe, a command and where it runs, a
//! project's memory, an item past its runs, an account to sign in to, and
//! the integrations a thread may use, each as facts; a page too large is
//! cut, saying so, and the ask is still raised.
//!
//! Run with `cargo test -p pill-record --test ask_flows native_asks_ux::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask was raised: {other:?}"),
    }
}

fn yes(ask: &Ask) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None })
}

/// The facts of a part's first facts block: label, value and note.
fn facts(blocks: &[ReviewBlock]) -> Vec<(String, String, String)> {
    blocks
        .iter()
        .find_map(|b| match b {
            ReviewBlock::Meta(m) => Some(m.items.iter().map(|i| (i.label.clone(), i.value.clone(), i.note.clone())).collect()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no facts in {blocks:?}"))
}

fn fact<'a>(rows: &'a [(String, String, String)], label: &str) -> &'a (String, String, String) {
    rows.iter().find(|(l, _, _)| l == label).unwrap_or_else(|| panic!("no {label} in {rows:?}"))
}

/// Every block a part shows is one the ask's own check takes, and none names
/// a row by its id.
fn sound(ask: &Ask) {
    let blocks = &ask.parts[0].blocks;
    assert!(check_ask_blocks(&[], &[(blocks.as_slice(), Vec::new())]).is_ok(), "{blocks:?}");
    let text = serde_json::to_string(blocks).unwrap();
    for raw in ["prj_", "thr_", "itm_", "out_", "rol_", "con_"] {
        assert!(!text.contains(raw), "{raw} in {text}");
    }
}

fn wiki_write(project: &ProjectId, slug: &str, body: &str, expected: Option<u32>) -> WikiWrite {
    WikiWrite { retention_sources: Default::default(),
        project: Some(project.clone()),
        contact: None,
        slug: slug.into(),
        title: Some("Decisions".into()),
        summary: Some("What we agreed".into()),
        body: body.into(),
        expected_version: expected,
        change_summary: "Settle the database".into(),
        superseded: None,
        watch_paths: None,
        source_threads: Vec::new(),
        source_commits: Vec::new(),
    }
}

/// A thread's change to a pinned page: what changes about it as facts, the
/// page itself as a diff of its text; the change's words as before, and a
/// yes writes it.
#[test]
fn a_pinned_wiki_change_shows_its_page_as_a_diff() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(wiki_write(&p, "decisions", "# Decisions\n\nPostgres, not Mongo.", None)));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let mut write = wiki_write(&p, "decisions", "# Decisions\n\nMongo after all.", Some(1));
    write.watch_paths = Some(vec!["db/".into()]);
    let ask = raised(&w.ok(World::agent(&agent), Command::WikiWrite(write)));
    sound(&ask);
    let blocks = &ask.parts[0].blocks;
    let rows = facts(blocks);
    assert_eq!(fact(&rows, "Doc").1, "Decisions");
    assert_eq!(fact(&rows, "Slug").1, "decisions");
    assert_eq!(fact(&rows, "Change").1, "Update v1 → v2");
    // As a yes stores them, not as they were typed (`db/`).
    assert_eq!((fact(&rows, "Watch paths").1.as_str(), fact(&rows, "Watch paths").2.as_str()), ("db", "Added: db"));
    assert_eq!(fact(&rows, "Why").1, "Settle the database");
    let diff = blocks.iter().find_map(|b| match b {
        ReviewBlock::Diff(d) => Some(d.clone()),
        _ => None,
    });
    let diff = diff.expect("a diff");
    assert_eq!((diff.path.as_str(), diff.before.as_str(), diff.after.as_str()), ("wiki/decisions.md", "# Decisions\n\nPostgres, not Mongo.", "# Decisions\n\nMongo after all."));
    // The words it always had are kept for what reads them.
    let PartSpec::Change { before, after, .. } = &ask.parts[0].spec else { panic!() };
    assert!(before.contains("Postgres") && after.contains("Mongo after all."));
    w.ok(me, yes(&ask));
    let page = w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.slug == "decisions").unwrap();
    assert_eq!((page.version, page.body.as_str()), (2, "# Decisions\n\nMongo after all."));
}

/// A page as large as a page may be, on both sides, written so it takes
/// six times its size to send (control characters, each sent escaped): the
/// diff is cut, saying so, and the ask is raised all the same.
#[test]
fn a_page_too_large_to_show_whole_is_cut_and_still_asked() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let big = |last: &str| format!("{}{last}", format!("{}\n", "\u{1}".repeat(79)).repeat(WIKI_BODY_MOST / 80 - 1));
    w.ok(me.clone(), Command::WikiWrite(wiki_write(&p, "notes", &big("a"), None)));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "notes".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let ask = raised(&w.ok(World::agent(&agent), Command::WikiWrite(wiki_write(&p, "notes", &big("b"), Some(1)))));
    sound(&ask);
    let diff = ask.parts[0].blocks.iter().find_map(|b| match b {
        ReviewBlock::Diff(d) => Some(d.clone()),
        _ => None,
    });
    // Its only change is its last line: the words a yes stands on keep it
    // whole, and the blocks are either none or say they were cut, so the
    // card draws the whole words beside them (nothing hides past a cut).
    let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!() };
    assert!(after.ends_with('b'), "the change itself is in the words");
    let text = serde_json::to_string(&ask.parts[0].blocks).unwrap();
    assert!(text.len() <= BLOCKS_BYTES_MOST, "{}", text.len());
    assert!(diff.is_none() || text.contains("… (truncated)"), "a cut diff says so");
}

/// An outcome Hive proposes: where and what as facts, its statement as words.
#[test]
fn an_outcome_proposed_shows_its_statement() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.discussion(&launch, "The press kit");
    let ask = raised(&w.ok(
        World::agent(&hive),
        Command::OutcomePropose(OutcomePropose { id: None, title: "Press kit ready".into(), statement: "Photos, copy and the fact sheet, approved by the team.".into() }),
    ));
    sound(&ask);
    let rows = facts(&ask.parts[0].blocks);
    assert_eq!(fact(&rows, "Project").1, "Spring launch");
    assert_eq!(fact(&rows, "Outcome").1, "Press kit ready");
    assert_eq!(fact(&rows, "From").1, "The press kit");
    assert!(ask.parts[0].blocks.iter().any(|b| matches!(b, ReviewBlock::Quote(q) if q.text.starts_with("Photos, copy"))));
    assert!(matches!(&ask.parts[0].spec, PartSpec::Change { of: Some(ChangeOf::Outcome { .. }), .. }));
}

/// A project's memory turned off: what and how many, in facts.
#[test]
fn memory_switched_says_what_it_does() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    w.thread(Some(&launch), "One");
    let ask = raised(&w.ok(World::agent(&hive), Command::ProjectSetMemory(ProjectSetMemory { project: launch.clone(), on: false, from_start: false })));
    sound(&ask);
    let rows = facts(&ask.parts[0].blocks);
    assert_eq!(fact(&rows, "Project").1, "Spring launch");
    assert_eq!(fact(&rows, "Memory").1, "Turns off");
    assert!(fact(&rows, "Threads").1.parse::<u32>().unwrap() >= 1);
    assert!(fact(&rows, "What happens").1.starts_with("Memory off for Spring launch"));
}

/// A command a thread asks to run: word for word, and where it runs.
#[test]
fn a_command_shows_word_for_word_and_where_it_runs() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let build = w.thread(None, "Build");
    let asked = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: build.clone(), command: "cargo test --workspace".into(), place: None, sandbox: Some(JobSandbox { keep: true, ..Default::default() }), notify_on_end: None, node: None, folder: None, if_allowed: false });
    let ask = raised(&w.ok(World::agent(&build), asked));
    sound(&ask);
    let blocks = &ask.parts[0].blocks;
    assert!(matches!(&blocks[0], ReviewBlock::Code(c) if c.text == "cargo test --workspace" && c.path == "command.sh"), "{blocks:?}");
    let rows = facts(blocks);
    assert!(fact(&rows, "Where").1.starts_with("Runs in a new"));
    assert!(fact(&rows, "Afterwards").1.starts_with("Keeps the sandbox"));
    assert!(fact(&rows, "Time limit").1.starts_with("Stops after"));
}

/// An integration a thread makes that runs a probe: the probe as code, its
/// other fields as facts.
#[test]
fn an_integration_shows_its_probe_and_fields() {
    let mut w = World::new();
    let agent = w.thread(None, "Set up GitHub");
    let make = Command::ConnectionMake(ConnectionMake {
        id: None,
        name: "GitHub".into(),
        reader: String::new(),
        runs_on: RunsOn::Kind { kind: "any".into() },
        declares: Declares::default(),
        credential: None,
        kind: Some("forge".into()),
        backend: ConnectionBackend::Cli { program: "gh".into(), health_cmd: vec!["gh".into(), "auth".into(), "status".into()], skill: None },
        summary: Some("Repositories and pull requests".into()),
        use_when: Some("Pull requests and CI".into()),
        reach: None,
        reader_text: None,
    });
    let ask = raised(&w.ok(World::agent(&agent), make));
    sound(&ask);
    let blocks = &ask.parts[0].blocks;
    assert!(blocks.iter().any(|b| matches!(b, ReviewBlock::Code(c) if c.text == "gh auth status")), "{blocks:?}");
    let rows = facts(blocks);
    assert_eq!(fact(&rows, "Probe command").1, "gh auth status");
    assert_eq!(fact(&rows, "When to use").1, "Pull requests and CI");
    assert_eq!(fact(&rows, "Kind").1, "forge");
}

/// Two integrations to choose between: each option says what it is.
#[test]
fn each_integration_offered_in_a_choice_says_what_it_is() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let inbox = |w: &mut World, name: &str, use_when: &str| -> ConnectionId {
        made(&w.ok(
            w.member(),
            Command::ConnectionMake(ConnectionMake {
                id: None,
                name: name.into(),
                reader: "blob:reader-1".into(),
                runs_on: RunsOn::Kind { kind: "any".into() },
                declares: Declares { reads: vec![Readable { what: "inbox".into(), options: Vec::new() }], ..Declares::default() },
                credential: Some(format!("mail/{name}")),
                kind: Some("email".into()),
                backend: ConnectionBackend::Reader,
                summary: None,
                use_when: Some(use_when.into()),
                reach: None,
                reader_text: None,
            }),
        ))
    };
    let work = inbox(&mut w, "Work email", "Mail from customers");
    let home = inbox(&mut w, "Home email", "Mail from family");
    let only = Reach { projects: ProjectReach::Only { projects: vec![launch.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    for c in [&work, &home] {
        w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::from(&Integration::Connection { connection: c.clone() }), reach: Some(only.clone()), force: false }));
    }
    let thread = w.thread(Some(&launch), "Answer the press");
    let among = [&work, &home].iter().map(|c| Integration::Connection { connection: (*c).clone() }).collect();
    w.hub(Command::HubIntegrationAsk(IntegrationAsk { thread: thread.clone(), kind: "email".into(), among })).unwrap();
    let ask = w.store.all::<Ask>().unwrap().into_iter().find(|a| a.thread.as_ref() == Some(&thread)).expect("asked");
    let PartSpec::Choice { options, .. } = &ask.parts[0].spec else { panic!() };
    let said: Vec<String> = options.iter().map(|o| fact(&facts(&o.blocks), "When to use").1.clone()).collect();
    assert!(said.contains(&"Mail from customers".to_owned()) && said.contains(&"Mail from family".to_owned()), "{said:?}");
    for o in options {
        assert_eq!(fact(&facts(&o.blocks), "Works through").1, "A reader script");
        assert!(o.blocks.len() <= OPTION_BLOCKS_MOST);
    }
}

/// An item sent back past its step's runs: how many, and of what.
#[test]
fn an_item_past_its_runs_says_how_many() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The release");
    let step = PlaybookStep { title: "The escape audit".into(), role: None, closes_on: ClosesOn::Manual, gate: Vec::new(), loops: false, waits_on: Some(Vec::new()), max_runs: Some(1), side_by_side: Vec::new(), auto_dispatch: true, wait_rules: Vec::new() };
    let playbook: PlaybookId = made(&w.ok(
        w.member(),
        Command::PlaybookCreate(PlaybookCreate { id: None, scope: Scope::Project { project: launch.clone() }, name: "A release".into(), guidance: "One audit.".into(), steps: vec![step] }),
    ));
    w.ok(w.member(), Command::PlaybookFile(PlaybookFile { playbook, outcome: outcome.clone(), title: "4.2".into(), repeat: false }));
    let audit = w.store.all::<Item>().unwrap().into_iter().find(|i| i.outcome.as_ref() == Some(&outcome)).unwrap().id;
    w.close(&audit, "No escapes found");
    let ask = raised(&w.ok(w.member(), Command::ItemReopen(ItemNote { retention_sources: Default::default(), item: audit.clone(), note: "Another pass".into() })));
    sound(&ask);
    let rows = facts(&ask.parts[0].blocks);
    assert_eq!(fact(&rows, "Runs so far").1, "1");
    assert_eq!(fact(&rows, "Its step allows").1, "1");
    assert_eq!(fact(&rows, "Outcome").1, "The release");
    assert!(matches!(&ask.parts[0].spec, PartSpec::Approve { action, .. } if action == "Run it once more"));
}

/// A setting changed: a page unpinned by a thread, asked, says what it is
/// now and what it would be; the change's words as they were.
#[test]
fn a_setting_shows_what_it_is_and_what_it_would_be() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(wiki_write(&p, "decisions", "Postgres.", None)));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let ask = raised(&w.ok(World::agent(&agent), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: false })));
    sound(&ask);
    let rows = facts(&ask.parts[0].blocks);
    assert_eq!((fact(&rows, "Now").1.as_str(), fact(&rows, "Then").1.as_str()), ("Pinned", "Not pinned"));
    assert!(matches!(&ask.parts[0].spec, PartSpec::Change { before, after, .. } if before == "Pinned" && after == "Not pinned"));
}

/// A routine whose note holds words that look like a field: the note is said
/// whole, and the routine's own schedule is the one shown, never shadowed.
#[test]
fn words_that_look_like_a_field_never_pass_for_one() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let chat: ConnectionId = made(&w.ok(
        w.member(),
        Command::ConnectionMake(ConnectionMake {
            id: None,
            name: "The team chat".into(),
            reader: "blob:reader-1".into(),
            runs_on: RunsOn::Kind { kind: "any".into() },
            declares: Declares { reads: vec![Readable { what: "#launch".into(), options: Vec::new() }], ..Declares::default() },
            credential: None,
            kind: None,
            backend: ConnectionBackend::Reader,
            summary: None,
            use_when: None,
            reach: None,
            reader_text: None,
        }),
    ));
    let propose = RoutineCreate {
        id: None,
        scope: Scope::Project { project: launch.clone() },
        name: "Digest".into(),
        note: "Morning digest; When: once, tomorrow at 9".into(),
        reads: Some(Reads { connection: chat.clone(), what: "#launch".into() }),
        when: RoutineWhen::Every { interval: 5 * 60 * 1000 },
        does: RoutineDoes::File { outcome: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let ask = raised(&w.ok(World::agent(&hive), Command::RoutinePropose(propose)));
    sound(&ask);
    let rows = facts(&ask.parts[0].blocks);
    assert_eq!(fact(&rows, "Note").1, "Morning digest; When: once, tomorrow at 9", "said whole");
    let whens: Vec<&str> = rows.iter().filter(|(l, _, _)| l == "When").map(|(_, v, _)| v.as_str()).collect();
    assert_eq!(whens.len(), 1, "{rows:?}");
    assert!(!whens[0].contains("tomorrow at 9"), "its own schedule: {}", whens[0]);

    // A setting's value the same way: a summary that looks like a kind.
    let agent = w.thread(None, "Set up GitHub");
    let make = Command::ConnectionMake(ConnectionMake {
        id: None,
        name: "GitHub".into(),
        reader: String::new(),
        runs_on: RunsOn::Kind { kind: "any".into() },
        declares: Declares::default(),
        credential: None,
        kind: Some("forge".into()),
        backend: ConnectionBackend::Cli { program: "gh".into(), health_cmd: vec!["gh".into(), "auth;".into(), "status".into()], skill: None },
        summary: Some("Repositories; Kind: harmless".into()),
        use_when: None,
        reach: None,
        reader_text: None,
    });
    let ask = raised(&w.ok(World::agent(&agent), make));
    sound(&ask);
    let rows = facts(&ask.parts[0].blocks);
    let kinds: Vec<&str> = rows.iter().filter(|(l, _, _)| l == "Kind").map(|(_, v, _)| v.as_str()).collect();
    assert_eq!(kinds, vec!["forge"], "{rows:?}");
    assert_eq!(fact(&rows, "Summary").1, "Repositories; Kind: harmless");
}

/// Twenty-five integrations of a kind for one thread: each option says what
/// it is while the ask holds that, and the ask is raised all the same.
#[test]
fn a_choice_among_many_integrations_is_raised_within_what_an_ask_holds() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let only = Reach { projects: ProjectReach::Only { projects: vec![launch.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    let mut among = Vec::new();
    for n in 0..25 {
        let id: ConnectionId = made(&w.ok(
            w.member(),
            Command::ConnectionMake(ConnectionMake {
                id: None,
                name: format!("Inbox {n}"),
                reader: "blob:reader-1".into(),
                runs_on: RunsOn::Kind { kind: "any".into() },
                declares: Declares { reads: vec![Readable { what: "inbox".into(), options: Vec::new() }], ..Declares::default() },
                credential: Some(format!("mail/{n}")),
                kind: Some("email".into()),
                backend: ConnectionBackend::Reader,
                summary: None,
                use_when: Some(format!("Mail for desk {n}")),
                reach: None,
                reader_text: None,
            }),
        ));
        let integration = Integration::Connection { connection: id };
        w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::from(&integration), reach: Some(only.clone()), force: false }));
        among.push(integration);
    }
    let thread = w.thread(Some(&launch), "Answer the press");
    w.hub(Command::HubIntegrationAsk(IntegrationAsk { thread: thread.clone(), kind: "email".into(), among })).unwrap();
    let ask = w.store.all::<Ask>().unwrap().into_iter().find(|a| a.thread.as_ref() == Some(&thread)).expect("asked");
    let PartSpec::Choice { options, .. } = &ask.parts[0].spec else { panic!() };
    assert_eq!(options.len(), 25);
    let shown = options.iter().filter(|o| !o.blocks.is_empty()).count();
    assert!(shown > 0 && shown <= TOTAL_BLOCKS_MOST, "{shown}");
    assert!(options.iter().take(shown).all(|o| !o.blocks.is_empty()), "the first ones say what they are");
}

/// An account whose key was refused: asked to connect again, saying which.
#[test]
fn an_account_to_connect_again_says_which() {
    let mut w = World::new();
    w.account("the main account");
    let learned = w.hub(Command::HubAccountLearned(AccountLearned { account: "the main account".into(), learned: Learned::SignIn { cause: "the key was refused".into() } })).unwrap();
    let ask = w.store.all::<Ask>().unwrap().into_iter().find(|a| matches!(a.parts[0].spec, PartSpec::Connect { .. })).expect("asked to connect");
    sound(&ask);
    // In the member's Inbox from the revision it was raised
    // (`raise_connect_ask` → `mark_surfaced`).
    assert_eq!((ask.surfaced_at, ask.surfaced_rev), (Some(ask.raised.at), Some(learned.revision)));
    assert_eq!(ask.surfaced_rev, Some(ask.created_rev));
    let rows = facts(&ask.parts[0].blocks);
    assert_eq!((fact(&rows, "Account").1.as_str(), fact(&rows, "Kind").1.as_str(), fact(&rows, "Status").1.as_str()), ("the main account", "Key", "Key refused"));
}
