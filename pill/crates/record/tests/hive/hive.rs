//! Hive: a project starts with it and a workhorse, the member talks to it,
//! and it proposes the outcomes.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn model(w: &mut World, name: &str) {
    w.account("the main account");
    w.runs_on("the main account");
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: name.into(),
            names: ModelNames::default(),
            efforts: Vec::new(),
            accounts: vec!["the main account".into()],
        }),
    );
}

fn on(model: &str) -> Option<RoleModel> {
    Some(RoleModel {
        model: model.into(),
        harness: None,
        effort: None,
        speed: None,
        source: None,
    })
}

fn create(name: &str, hive: Option<RoleModel>, workhorse: Option<RoleModel>) -> Command {
    Command::ProjectCreate(ProjectCreate {
        id: None,
        name: name.into(),
        icon: None,
        description: None,
        metadata: None,
        setup_thread: None,
        rank: None,
        hive,
        workhorse,
    })
}

fn role(w: &World, id: &RoleId) -> Role {
    w.store.find::<Role>(id.as_str()).unwrap().unwrap()
}

fn thread(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn roles_of(w: &World, project: &ProjectId) -> Vec<Role> {
    let scope = Scope::Project {
        project: project.clone(),
    };
    w.store
        .all::<Role>()
        .unwrap()
        .into_iter()
        .filter(|role| role.scope == scope)
        .collect()
}

/// A project starts with two roles and no others.
///
/// The member makes a software release and chooses what its Hive and its
/// workhorse run on. Those are the project's only roles, and they keep
/// their names for as long as it lasts. An agent may make a project, but
/// not choose what it runs on. A thread the member starts in the project
/// is a discussion with Hive, the first of which the project's row names;
/// one he starts outside any project has no role. Hive starts the
/// project's other threads; a thread it starts with no role named is in
/// its own role. A discussion that leaves the project has no role, and a
/// thread with none that the member moves in is with Hive. No agent moves
/// a thread into a project.
#[test]
fn a_project_starts_with_its_hive_and_its_workhorse() {
    let mut w = World::new();
    model(&mut w, "careful");
    model(&mut w, "quick");
    let release: ProjectId = made(&w.ok(
        w.member(),
        create("Version 4 release", on("careful"), on("quick")),
    ));
    let roles = roles_of(&w, &release);
    assert_eq!(roles.len(), 2, "{roles:?}");
    let hive = w.project_role(&release, ProjectRole::Hive);
    let workhorse = w.project_role(&release, ProjectRole::Workhorse);
    assert_eq!(role(&w, &hive).name, "hive");
    assert_eq!(role(&w, &hive).model.as_deref(), Some("careful"));
    assert_eq!(role(&w, &workhorse).name, "workhorse");
    assert_eq!(role(&w, &workhorse).model.as_deref(), Some("quick"));
    // No role is built in beside them: the workspace has only the five
    // that do the system's own work.
    let others: Vec<Role> = w
        .store
        .all::<Role>()
        .unwrap()
        .into_iter()
        .filter(|role| role.scope == Scope::Workspace && role.built_in.is_none())
        .collect();
    assert!(others.is_empty(), "{others:?}");

    // They stay, and keep their names; no other role of the project takes
    // either name. A role of the workspace may.
    let rename = |role: &RoleId, name: &str| {
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: role.clone(),
            name: Some(name.into()),
            model: None,
            harness: None,
            effort: None,
            fallbacks: None,
            picks_up: None,
            may_decide: None,
            may_use: None,
            drafts_outward: None,
            asks_first: None,
            at_once: None,
            compact: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        })
    };
    assert!(matches!(
        w.refused(w.member(), rename(&workhorse, "builder")),
        Rejected::Conflict { .. }
    ));
    assert!(matches!(
        w.refused(
            w.member(),
            Command::RoleRemove(OnRole { role: hive.clone() })
        ),
        Rejected::Conflict { .. }
    ));
    let mut second = RoleCreate {
        stuck_if_silent: None,
        id: None,
        scope: Scope::Project {
            project: release.clone(),
        },
        name: "hive".into(),
        model: None,
        harness: None,
        effort: None,
        fallbacks: Vec::new(),
        picks_up: PicksUp::default(),
        may_decide: Vec::new(),
        may_use: MayUse::default(),
        drafts_outward: false,
        asks_first: None,
        at_once: None,
        compact: Compact::default(),
        text: String::new(),
        auto_dispatch: None,
        reads_only: false,
        target: None,
        context_window: None,
        auto_compact_cold_over: None,
        auto_rotate_over: None,
        prompt_cache_ttl: None,
        speed: None,
        source: None,
    };
    assert!(matches!(
        w.refused(w.member(), Command::RoleCreate(second.clone())),
        Rejected::Conflict { .. }
    ));
    second.name = "reviewer".into();
    let reviewer: RoleId = made(&w.ok(w.member(), Command::RoleCreate(second.clone())));
    assert!(matches!(
        w.refused(w.member(), rename(&reviewer, "workhorse")),
        Rejected::Conflict { .. }
    ));
    let workspace_hive = w.role("hive", |_| {});
    assert_eq!(role(&w, &workspace_hive).project_role, None);

    // A project made with no models chosen still has both roles, on no
    // model until the member sets one.
    let matter = w.project("Supplier agreement");
    assert_eq!(roles_of(&w, &matter).len(), 2);
    assert_eq!(
        role(&w, &w.project_role(&matter, ProjectRole::Hive)).model,
        None
    );

    // The member talks to Hive: every discussion he opens is with Hive,
    // any number at once, and each runs on Hive's model.
    let first = w.discussion(&release, "What is this release for?");
    assert_eq!(thread(&w, &first).role, Some(hive.clone()));
    assert_eq!(thread(&w, &first).model.as_deref(), Some("careful"));
    let second = w.discussion(&release, "The changelog");
    assert_eq!(thread(&w, &second).role, Some(hive.clone()));
    assert_eq!(thread(&w, &second).model.as_deref(), Some("careful"));
    // Outside any project a thread has no role.
    let loose = w.thread(None, "A question about anything");
    assert_eq!(thread(&w, &loose).role, None);

    // Hive starts the work, in the workhorse role or in any other of its
    // project. A thread it starts with no role named is in its own.
    let mut build = new_thread(Some(&release), "Build the installers");
    build.role = Some(workhorse.clone());
    let build: ThreadId = made(&w.ok(World::agent(&second), Command::ThreadCreate(build)));
    assert_eq!(thread(&w, &build).model.as_deref(), Some("quick"));
    let mut review = new_thread(Some(&release), "Review the installers");
    review.role = Some(reviewer.clone());
    w.ok(World::agent(&first), Command::ThreadCreate(review));
    let plain: ThreadId = made(&w.ok(
        World::agent(&build),
        Command::ThreadCreate(new_thread(Some(&release), "A helper")),
    ));
    assert_eq!(thread(&w, &plain).role, Some(workhorse.clone()));
    // Another thread starts one only in a role that may do no more than
    // its own. The reviewer's role says nothing yet, so the workhorse may.
    let mut more = new_thread(Some(&release), "Another review");
    more.role = Some(reviewer.clone());
    w.ok(World::agent(&build), Command::ThreadCreate(more));

    // An agent makes a project, but chooses nothing it runs on.
    assert!(matches!(
        w.refused(
            World::agent(&first),
            create("A side project", on("quick"), None)
        ),
        Rejected::MembersOnly { .. }
    ));
    w.ok(World::agent(&first), create("A side project", None, None));

    // A discussion that leaves its project has no role.
    w.ok(
        w.member(),
        Command::ThreadMove(ThreadMove {
            thread: first.clone(),
            project: None,
        }),
    );
    assert_eq!(thread(&w, &first).role, None);
    // A thread moves itself (or one it started) into an open project, as
    // the member does; a thread with no role that comes in is with Hive.
    let move_in = |thread: &ThreadId| {
        Command::ThreadMove(ThreadMove {
            thread: thread.clone(),
            project: Some(release.clone()),
        })
    };
    w.ok(World::agent(&loose), move_in(&loose));
    assert_eq!(thread(&w, &loose).role, Some(hive.clone()));
    let other = w.thread(None, "Another question");
    w.ok(w.member(), move_in(&other));
    assert_eq!(thread(&w, &other).role, Some(hive.clone()));
    // A thread in the workhorse role cannot leave: its role is the
    // project's.
    assert!(matches!(
        w.refused(
            w.member(),
            Command::ThreadMove(ThreadMove {
                thread: build.clone(),
                project: None,
            })
        ),
        Rejected::Conflict { .. }
    ));
}

fn propose(title: &str, statement: &str) -> Command {
    Command::OutcomePropose(OutcomePropose {
        id: None,
        title: title.into(),
        statement: statement.into(),
    })
}

fn answer(ask: &AskId, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.clone(),
        part: "p1".into(),
        value,
        through: "the app".into(),
        note: String::new(),
        expect_rev: None,
    })
}

fn top_level(project: &ProjectId, title: &str) -> Command {
    Command::OutcomeCreate(OutcomeCreate {
        id: None,
        project: project.clone(),
        parent: None,
        title: title.into(),
        rank: None,
    })
}

/// Large work in a discussion becomes an outcome only when the member
/// accepts Hive's proposal.
///
/// In a product launch the member asks for the press kit. Hive proposes an
/// outcome with a first statement; it is a `change` ask in the discussion.
/// The member accepts, and in the same step the outcome is made, the
/// discussion is linked to it and Hive is told its id; the answer is then
/// used and cannot be taken back. Hive proposes a second, which the member
/// declines: the same title is not offered in that discussion again,
/// though other work is, and another discussion may still offer it. No
/// other thread proposes, and no agent makes a top-level outcome itself;
/// parts are Hive's or the member's to make.
#[test]
fn an_outcome_is_made_when_the_member_accepts_what_hive_proposes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.discussion(&launch, "The press kit");
    let worker = w.thread(Some(&launch), "The photographs");
    let loose = w.thread(None, "A thread outside any project");

    // Only Hive proposes, and only from a discussion.
    assert!(matches!(
        w.refused(World::agent(&worker), propose("Press kit ready", "")),
        Rejected::NotAllowed { .. }
    ));
    assert!(matches!(
        w.refused(World::agent(&loose), propose("Press kit ready", "")),
        Rejected::NotAllowed { .. }
    ));
    assert!(matches!(
        w.refused(w.member(), propose("Press kit ready", "")),
        Rejected::NotAllowed { .. }
    ));
    // A proposal is not raised as a plain ask.
    let plain = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: None,
        to: None,
        title: "A new outcome".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![NewPart {
            id: None,
            spec: PartSpec::Change {
                of: Some(ChangeOf::Outcome {
                    title: "Press kit ready".into(),
                    statement: String::new(),
                }),
                before: String::new(),
                after: "Press kit ready".into(),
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
    assert!(matches!(
        w.refused(World::agent(&hive), Command::AskRaise(plain)),
        Rejected::Invalid { .. }
    ));
    // No agent makes a top-level outcome, Hive included.
    for agent in [&hive, &worker] {
        assert!(matches!(
            w.refused(World::agent(agent), top_level(&launch, "Press kit ready")),
            Rejected::NotAllowed { .. }
        ));
    }

    // Hive proposes. It is a `change` ask in the discussion, as the
    // member will see it.
    let raised = w.ok(
        World::agent(&hive),
        propose(
            "Press kit ready",
            "Photographs, a fact sheet and the release, approved.",
        ),
    );
    let ask: AskId = made(&raised);
    let row = w.ask(&ask);
    assert_eq!(row.thread, Some(hive.clone()));
    assert_eq!(row.state, AskState::Open);
    assert_eq!(row.parts.len(), 1);
    assert_eq!(row.parts[0].spec.kind(), PartKind::Change);
    // Proposed twice while open is once.
    assert!(matches!(
        w.refused(World::agent(&hive), propose("press kit  READY", "")),
        Rejected::Conflict { .. }
    ));
    // Nothing is made before the member answers.
    let outcomes = |w: &World| w.store.all::<Outcome>().unwrap();
    assert!(outcomes(&w).is_empty());

    // The member accepts. The outcome is made in the same step, with the
    // proposal's statement, and the discussion is linked to it.
    let accepted = w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let made_now = outcomes(&w);
    assert_eq!(made_now.len(), 1);
    let kit = &made_now[0];
    assert_eq!(kit.title, "Press kit ready");
    assert_eq!(kit.project, launch);
    assert_eq!(kit.parent, None);
    let statement = kit.statement.as_ref().expect("the first statement");
    assert_eq!(
        statement.text,
        "Photographs, a fact sheet and the release, approved."
    );
    assert_eq!(statement.by, World::agent(&hive));
    let discussion = w.store.find::<Thread>(hive.as_str()).unwrap().unwrap();
    assert_eq!(discussion.outcomes, vec![kit.id.clone()]);
    // Hive is told the id.
    let told = events_of(&accepted.events, EventKind::OutcomeAccepted);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].detail["outcome"], kit.id.to_string());
    assert_eq!(told[0].detail["thread"], hive.to_string());
    // The answer has been used: it cannot be taken back.
    assert!(w.ask(&ask).parts[0].answer.as_ref().unwrap().used.is_some());
    assert!(matches!(
        w.refused(
            w.member(),
            Command::AskTakeBack(AskTakeBack {
                ask: ask.clone(),
                part: "p1".into(),
            })
        ),
        Rejected::Conflict { .. }
    ));

    // Parts under it are made by Hive or the member, no other thread.
    let part = |title: &str| {
        Command::OutcomeCreate(OutcomeCreate {
            id: None,
            project: launch.clone(),
            parent: Some(kit.id.clone()),
            title: title.into(),
            rank: None,
        })
    };
    w.ok(World::agent(&hive), part("Photographs chosen"));
    w.ok(w.member(), part("Fact sheet written"));
    assert!(matches!(
        w.refused(World::agent(&worker), part("Release approved")),
        Rejected::NotAllowed { .. }
    ));

    // A second proposal, declined. Nothing is made, and the same title is
    // not offered in this discussion again, however it is written.
    let second: AskId = made(&w.ok(World::agent(&hive), propose("A launch event", "")));
    let declined = w.ok(w.member(), answer(&second, AnswerValue::No));
    assert_eq!(
        events_of(&declined.events, EventKind::OutcomeDeclined).len(),
        1
    );
    assert_eq!(outcomes(&w).len(), 3);
    let refused = w.refused(World::agent(&hive), propose("a launch EVENT", ""));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert!(refused.to_string().contains("declined"), "{refused}");
    // Other work in the discussion may still be offered.
    w.ok(World::agent(&hive), propose("Stockists briefed", ""));
    // And another discussion may offer the declined title.
    let other = w.discussion(&launch, "Marketing");
    w.ok(World::agent(&other), propose("A launch event", ""));
}
