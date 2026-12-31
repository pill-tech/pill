//! Memory's curated tier (schema 5): every command that writes a standing
//! rule, an ask, a wiki page, an outcome, a role or a board post keeps its
//! search index in step in the same transaction; an answered ask is one
//! dated question and answer with its secrets redacted (the ask itself is
//! never changed) and leaves the index when its answer is taken back; and
//! what a caller may be given is held in SQL, before anything is read
//! whole: another project, a sealed compartment's, a contact's
//! conversation, the owner's own work outside a project, a rule for
//! another role, or anything from before a project's memory came on.
//!
//! Every name, number and secret here is synthetic.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CatalogueOf, CuratedHit, CuratedReach, SqliteStore, StoreError, CURATED_ENRICH_KINDS, CURATED_KINDS};

fn text_part(id: &str, question: &str) -> NewPart {
    let mut part: NewPart = serde_json::from_value(PartKind::Text.example()).expect("an example is a part");
    part.id = Some(id.into());
    if let PartSpec::Text { question: asked, .. } = &mut part.spec {
        *asked = question.into();
    }
    part
}

fn raise(thread: &ThreadId, title: &str, context: &str, parts: Vec<NewPart>) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts,
        together: false,
        brief: Brief { context: context.into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn answer(ask: &AskId, part: &str, text: &str) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: part.into(), value: AnswerValue::Text { text: text.into() }, through: "web".into(), note: String::new(), expect_rev: None })
}

fn rule(w: &mut World, scope: Scope, role: Option<RoleId>, text: &str) -> RuleId {
    let origin = Origin { member: w.owner.clone(), words: text.into(), at: w.now, said_in: None, thread: None };
    made(&w.ok(
        w.member(),
        Command::RuleAdd(RuleAdd { id: None, scope, role, text: text.into(), origin: Some(origin), kind: RuleKind::Way, private: false, answers: Vec::new(), replaces: Vec::new() }),
    ))
}

fn wiki(w: &mut World, project: &ProjectId, slug: &str, body: &str) {
    w.ok(
        w.member(),
        Command::WikiWrite(WikiWrite { project: Some(project.clone()), slug: slug.into(), title: Some(format!("Page {slug}")), summary: Some("A synthetic page".into()), body: body.into(), ..Default::default() }),
    );
}

/// A reach of every project, the workspace and the member's own.
fn everything(store: &SqliteStore) -> CuratedReach {
    let projects = store.all::<Project>().unwrap().into_iter().map(|p| (p.id, 0)).collect::<Vec<_>>();
    let boards = projects.iter().map(|(p, since)| (p.clone(), *since, pill_record::ReadGate::open())).collect();
    CuratedReach { workspace: true, member: true, owner: true, projects, boards, thread_role: None, viewer_thread: None, circle: None, walled_contacts: Vec::new() }
}

fn found(store: &SqliteStore, reach: &CuratedReach, words: &str) -> Vec<CuratedHit> {
    store.curated_search(reach, words, CURATED_KINDS, None, None, 50).unwrap()
}

fn kinds_of(hits: &[CuratedHit]) -> Vec<String> {
    let mut kinds: Vec<String> = hits.iter().map(|h| h.kind.clone()).collect();
    kinds.sort();
    kinds
}

#[test]
fn an_answered_ask_is_one_redacted_question_and_answer_until_it_is_taken_back() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    let talk = w.discussion(&alpha, "Talk");
    let ask: AskId = made(&w.ok(
        w.member(),
        raise(&talk, "Which heron feeder card do we bill?", "The heron feeder order needs a card on file before it ships.", vec![text_part("p1", "Which card for the heron feeder?")]),
    ));
    // Open: not searched.
    assert!(found(&w.store, &everything(&w.store), "heron feeder").iter().all(|h| h.kind != "ask"));

    w.pass(MINUTE);
    let said = "Use 4111 1111 1111 1111 with password: hunter22 and token sk-ant-api03-AbCdEfGhIjKlMnOpQrStUv";
    w.ok(w.member(), answer(&ask, "p1", said));
    let hits = found(&w.store, &everything(&w.store), "heron feeder card");
    let asked: Vec<&CuratedHit> = hits.iter().filter(|h| h.kind == "ask").collect();
    assert_eq!(asked.len(), 1, "{hits:?}");
    let hit = asked[0];
    assert_eq!(hit.row_id, ask.to_string());
    assert_eq!(hit.project.as_ref(), Some(&alpha));
    assert_eq!(hit.at, w.now, "dated by its answer");
    assert!(hit.body.contains("Which card for the heron feeder?") && hit.body.contains("****1111"), "{}", hit.body);
    for secret in ["4111 1111 1111 1111", "hunter22", "sk-ant-api03"] {
        assert!(!hit.body.contains(secret) && !hit.title.contains(secret), "{secret} reached the index: {}", hit.body);
    }
    // The ask itself still says what was answered, word for word.
    let row = w.ask(&ask);
    assert_eq!(row.parts[0].answer.as_ref().unwrap().value, AnswerValue::Text { text: said.into() });

    // Taken back: out of the index, in the same command.
    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "p1".into() }));
    assert!(found(&w.store, &everything(&w.store), "heron feeder card").iter().all(|h| h.kind != "ask"));
}

#[test]
fn every_curated_kind_is_kept_in_step_and_leaves_when_it_stops_being_in_force() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    let worker = w.thread(Some(&alpha), "Worker");
    let kept = rule(&mut w, Scope::Project { project: alpha.clone() }, None, "Plover surveys run on the cloud sandbox only.");
    wiki(&mut w, &alpha, "guide-1", "# Plover\nThe plover survey runbook.\n## Counting\nCount at dawn.");
    w.outcome(&alpha, "Plover survey published");
    w.ok(World::agent(&worker), Command::BoardPost(BoardPostArgs { channel: Some("surveys/plover".into()), body: "Plover survey moved to Thursday".into(), ..BoardPostArgs::default() }));
    w.role("Plover counter", |r| r.text = "Hand every plover tally here.".into());
    let hits = found(&w.store, &everything(&w.store), "plover");
    assert_eq!(kinds_of(&hits), ["board", "outcome", "role", "rule", "wiki"], "{hits:?}");
    let page = hits.iter().find(|h| h.kind == "wiki").unwrap();
    assert_eq!(page.heading, "Plover\nCounting", "a page's headings are their own column");
    assert_eq!(page.path.as_deref(), Some("guide-1"));

    // Edited: the new words alone.
    w.ok(
        w.member(),
        Command::WikiWrite(WikiWrite { project: Some(alpha.clone()), slug: "guide-1".into(), title: Some("Page guide-1".into()), summary: Some("A synthetic page".into()), body: "# Kestrel\nNow about kestrels.".into(), expected_version: Some(1), change_summary: "Kestrels now".into(), ..Default::default() }),
    );
    assert!(found(&w.store, &everything(&w.store), "plover").iter().all(|h| h.kind != "wiki"));
    assert_eq!(found(&w.store, &everything(&w.store), "kestrels").len(), 1);
    // A rule removed is no longer in force.
    w.ok(w.member(), Command::RuleRemove(OnRule { rule: kept }));
    assert!(found(&w.store, &everything(&w.store), "plover sandbox").iter().all(|h| h.kind != "rule"));
}

#[test]
fn reach_is_held_in_sql_project_by_project_role_by_role_and_from_when_memory_came_on() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    let beta = w.project("Beta");
    let reviewer = w.role("Reviewer", |r| r.text = "Reviews things.".into());
    rule(&mut w, Scope::Workspace, None, "Every egret deploy waits for a yes.");
    rule(&mut w, Scope::Project { project: alpha.clone() }, None, "Egret builds for Alpha stay on the sandbox.");
    rule(&mut w, Scope::Project { project: beta.clone() }, None, "Egret keys for Beta stay sealed.");
    rule(&mut w, Scope::Workspace, Some(reviewer.clone()), "Egret reviews are adversarial.");
    let home = w.thread(None, "Home");
    let ask: AskId = made(&w.ok(w.member(), raise(&home, "Egret holiday dates?", "The owner's own plans outside any project.", vec![text_part("p1", "When is the egret trip?")])));
    w.ok(w.member(), answer(&ask, "p1", "The second week"));

    let alpha_only = CuratedReach { workspace: true, projects: vec![(alpha.clone(), 0)], thread_role: Some(None), ..CuratedReach::default() };
    let texts = |hits: Vec<CuratedHit>| {
        let mut out: Vec<String> = hits.into_iter().map(|h| h.body).collect();
        out.sort();
        out
    };
    // A thread of Alpha with no role: the workspace's and Alpha's, never
    // Beta's, a rule for the reviewer or the owner's own ask.
    assert_eq!(texts(found(&w.store, &alpha_only, "egret")), ["Egret builds for Alpha stay on the sandbox.", "Every egret deploy waits for a yes."]);
    // The reviewer's thread: its rule too.
    let as_reviewer = CuratedReach { thread_role: Some(Some(reviewer.clone())), ..alpha_only.clone() };
    assert_eq!(found(&w.store, &as_reviewer, "egret reviews").iter().filter(|h| h.kind == "rule" && h.body.contains("adversarial")).count(), 1);
    // The member, with everything: the owner's own ask too.
    let all = found(&w.store, &everything(&w.store), "egret");
    assert_eq!(all.iter().filter(|h| h.kind == "ask").count(), 1, "{all:?}");
    assert_eq!(all.iter().filter(|h| h.kind == "rule").count(), 4, "{all:?}");
    // A project's memory from later than its rule: left out.
    let later = CuratedReach { projects: vec![(alpha.clone(), w.now + HOUR)], ..alpha_only.clone() };
    assert_eq!(texts(found(&w.store, &later, "egret")), ["Every egret deploy waits for a yes."]);
    // Nothing reached: nothing found, whatever the words.
    assert!(found(&w.store, &CuratedReach::default(), "egret").is_empty());
    // A time range is held in SQL too.
    assert!(w.store.curated_search(&everything(&w.store), "egret", CURATED_KINDS, Some(w.now + 1), None, 50).unwrap().is_empty());
}

#[test]
fn a_record_from_schema_4_is_backfilled_to_the_same_index_its_commands_keep() {
    let dir = std::env::temp_dir().join(format!("pill-curated-backfill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let alpha = w.project("Alpha");
    let talk = w.discussion(&alpha, "Talk");
    rule(&mut w, Scope::Workspace, None, "Ibis exports are checked twice.");
    wiki(&mut w, &alpha, "ibis", "# Ibis\nIbis export notes.");
    w.outcome(&alpha, "Ibis export shipped");
    let ask: AskId = made(&w.ok(w.member(), raise(&talk, "Ibis export format?", "The ibis export needs a format.", vec![text_part("p1", "Which ibis format?")])));
    w.ok(w.member(), answer(&ask, "p1", "CSV with secret=abc12345"));
    let live = found(&w.store, &everything(&w.store), "ibis");
    drop(w);

    // Taken back to schema 4: the curated tier was never there.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("DROP TABLE curated_fts; DROP TABLE curated_doc;").unwrap();
    conn.pragma_update(None, "user_version", 4).unwrap();
    drop(conn);

    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), pill_record::CURRENT_SCHEMA_VERSION);
    let filled = found(&store, &everything(&store), "ibis");
    let key = |hits: &[CuratedHit]| {
        let mut out: Vec<(String, String, String)> = hits.iter().map(|h| (h.kind.clone(), h.row_id.clone(), h.body.clone())).collect();
        out.sort();
        out
    };
    assert_eq!(key(&filled), key(&live), "the backfill indexes what the commands did");
    assert!(filled.iter().any(|h| h.kind == "ask" && h.body.contains("secret=[redacted]")), "{filled:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_hive_answer_is_told_from_the_owners_and_a_sealed_part_is_never_indexed_by_its_value() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    // A worker's ask goes to its Hive, which answers it alone.
    let worker = w.thread(Some(&alpha), "Worker");
    let by_hive: AskId = made(&w.ok(
        World::agent(&worker),
        raise(&worker, "Which grebe survey day?", "The grebe survey needs a day before it is booked.", vec![text_part("p1", "Which grebe survey day?")]),
    ));
    let hive = w.ask(&by_hive).for_hive.expect("the ask goes to Hive");
    w.ok(World::agent(&hive), answer(&by_hive, "p1", "Thursday"));
    // The member answers another, and a private part in words.
    let talk = w.discussion(&alpha, "Talk");
    let mut private: NewPart = serde_json::from_value(PartKind::Private.example()).expect("an example is a part");
    private.id = Some("p2".into());
    let by_owner: AskId = made(&w.ok(
        w.member(),
        raise(&talk, "Grebe hide access", "The grebe hide needs its door code and a day.", vec![text_part("p1", "Which grebe hide day?"), private]),
    ));
    w.ok(w.member(), answer(&by_owner, "p1", "Friday"));
    w.ok(w.member(), answer(&by_owner, "p2", "the door code is 8814-hideaway"));

    let hits = found(&w.store, &everything(&w.store), "grebe");
    let asked: Vec<&CuratedHit> = hits.iter().filter(|h| h.kind == "ask").collect();
    assert_eq!(asked.len(), 2, "{hits:?}");
    let hives = asked.iter().find(|h| h.row_id == by_hive.to_string()).unwrap();
    assert_eq!(hives.answered_by.as_deref(), Some("hive"));
    assert!(hives.body.contains("Thursday") && hives.body.contains("(answered by Hive)"), "{}", hives.body);
    let owners = asked.iter().find(|h| h.row_id == by_owner.to_string()).unwrap();
    assert_eq!(owners.answered_by.as_deref(), Some("owner"));
    assert!(owners.body.contains("Friday") && owners.body.contains("(answered by the owner)"), "{}", owners.body);
    assert!(owners.body.contains("answered in words (withheld)"), "{}", owners.body);
    for leaked in ["8814", "hideaway"] {
        assert!(!owners.body.contains(leaked) && !owners.heading.contains(leaked), "{leaked} was indexed: {}", owners.body);
        assert!(found(&w.store, &everything(&w.store), leaked).is_empty(), "{leaked} is searchable");
    }
}

#[test]
fn identifiers_and_words_at_a_sentences_end_are_found_as_the_index_splits_them() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    wiki(&mut w, &alpha, "runbook", "# Runbook\nCall job_start from registry.rs in pill-hub. The count was 42. Shipped in M4.");
    for words in ["job_start", "registry.rs", "pill-hub", "42", "M4", "registry"] {
        let hits = found(&w.store, &everything(&w.store), words);
        assert!(hits.iter().any(|h| h.kind == "wiki" && h.path.as_deref() == Some("runbook")), "{words}: {hits:?}");
    }
    // A rule's hit carries its title: its first sentence.
    rule(&mut w, Scope::Workspace, None, "Shrike deploys wait for a yes. Always.");
    let hit = found(&w.store, &everything(&w.store), "shrike").into_iter().find(|h| h.kind == "rule").unwrap();
    assert_eq!(hit.title, "Shrike deploys wait for a yes");
}

#[test]
fn a_board_gate_is_held_in_sql_so_a_channel_it_keeps_out_never_takes_a_place() {
    let mut w = World::new();
    let p = w.project("Spring launch");
    let worker = w.thread(Some(&p), "Release");
    // Threads may post in ops/ but not read it.
    w.ok(w.member(), Command::BoardGrantSet(BoardGrantSet { project: p.clone(), principal: GrantPrincipal::Threads, pattern: "ops/".into(), perms: vec![BoardPerm::Post], remove: false }));
    let post = |channel: &str, body: &str| Command::BoardPost(BoardPostArgs { project: Some(p.clone()), channel: Some(channel.into()), body: body.into(), ..BoardPostArgs::default() });
    // Many posts the gate keeps out that rank above the one it lets in
    // (the board is agents' own: the thread posts where it may not read).
    for n in 0..30 {
        w.ok(World::agent(&worker), post("ops/vault", &format!("Plover plover rotation {n}")));
    }
    w.ok(World::agent(&worker), post("dev/hub", "The plover deploy notes, with many other words around them so it ranks below every vault post."));
    let gate = w.store.board_read_gate(&p, &World::agent(&worker)).unwrap();
    assert!(!gate.allows("ops/vault") && gate.allows("dev/hub"));
    let reach = CuratedReach { boards: vec![(p.clone(), 0, gate)], thread_role: Some(None), viewer_thread: Some(worker.clone()), ..CuratedReach::default() };
    // One place: the post it lets in, however many it keeps out above it.
    let hits = w.store.curated_search(&reach, "plover", &["board"], None, None, 1).unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].path.as_deref(), Some("dev/hub"));
    assert!(found(&w.store, &reach, "plover").iter().all(|h| h.path.as_deref() == Some("dev/hub")));
    // An open gate (the member's) reads every channel.
    let open = found(&w.store, &everything(&w.store), "plover");
    assert_eq!(open.iter().filter(|h| h.path.as_deref() == Some("ops/vault")).count(), 30);
}

// ------------------------------------------------------------ Wave M5

/// A page's document id, as the index names it.
fn page_doc(store: &SqliteStore, words: &str, slug: &str) -> String {
    let hit = found(store, &everything(store), words).into_iter().find(|h| h.kind == "wiki" && h.path.as_deref() == Some(slug)).unwrap_or_else(|| panic!("no page {slug} for {words}"));
    format!("wiki:{}", hit.row_id)
}

/// A reach of one project alone, as a thread of it reads.
fn only(project: &ProjectId) -> CuratedReach {
    CuratedReach { projects: vec![(project.clone(), 0)], thread_role: Some(None), ..CuratedReach::default() }
}

fn rewrite(w: &mut World, project: &ProjectId, slug: &str, title: &str, body: &str, version: u32) {
    w.ok(
        w.member(),
        Command::WikiWrite(WikiWrite {
            project: Some(project.clone()),
            slug: slug.into(),
            title: Some(title.into()),
            summary: Some("A synthetic page".into()),
            body: body.into(),
            expected_version: Some(version),
            change_summary: "Rewritten".into(),
            ..Default::default()
        }),
    );
}

#[test]
fn ids_from_outside_the_record_are_held_to_the_callers_reach_in_sql() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    let beta = w.project("Beta");
    wiki(&mut w, &alpha, "osprey", "# Osprey\nThe osprey nest camera runbook.");
    wiki(&mut w, &beta, "falcon", "# Falcon\nThe falcon tower budget, private to Beta.");
    let osprey = page_doc(&w.store, "osprey", "osprey");
    let falcon = page_doc(&w.store, "falcon", "falcon");
    let reach = only(&alpha);
    let asked = vec![falcon.clone(), "wiki:../../etc".into(), "nonsense".into(), osprey.clone(), "rule:rul_nothere".into()];
    let got = w.store.curated_get_by_ids(&reach, &asked, CURATED_KINDS, None, None).unwrap();
    assert_eq!(got.len(), 1, "another project's page is never read by its id: {got:?}");
    assert_eq!(got[0].path.as_deref(), Some("osprey"));
    // Three ids at most are read, in the order named.
    let many = vec![osprey.clone(); 5];
    assert_eq!(w.store.curated_get_by_ids(&everything(&w.store), &many, CURATED_KINDS, None, None).unwrap().len(), 1);
    let both = w.store.curated_get_by_ids(&everything(&w.store), &[falcon.clone(), osprey.clone()], CURATED_KINDS, None, None).unwrap();
    assert_eq!(both.iter().map(|h| h.path.clone().unwrap()).collect::<Vec<_>>(), ["falcon", "osprey"]);
    // Nothing for a reach of nothing; a kind not asked for is left out.
    assert!(w.store.curated_get_by_ids(&CuratedReach::default(), std::slice::from_ref(&osprey), CURATED_KINDS, None, None).unwrap().is_empty());
    assert!(w.store.curated_get_by_ids(&reach, std::slice::from_ref(&osprey), &["ask"], None, None).unwrap().is_empty());
    // The catalogue: ids and titles of what the reach lets in, never another project's.
    let catalogue = w.store.curated_catalogue(&reach, "falcon osprey", CURATED_KINDS, 40, 10).unwrap();
    assert!(catalogue.iter().any(|c| c.doc_id == osprey), "{catalogue:?}");
    assert!(catalogue.iter().all(|c| c.doc_id != falcon), "{catalogue:?}");
}

#[test]
fn a_renamed_or_moved_page_is_still_found_by_its_old_title_and_slug() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    w.ok(
        w.member(),
        Command::WikiWrite(WikiWrite { project: Some(alpha.clone()), slug: "heron-runbook".into(), title: Some("Heron gate runbook".into()), summary: Some("Access".into()), body: "# Gates\nOpen at dawn.".into(), ..Default::default() }),
    );
    rewrite(&mut w, &alpha, "heron-runbook", "Kestrel access guide", "# Access\nOpen the north door at dawn.", 1);
    let hits = found(&w.store, &everything(&w.store), "gate");
    let page = hits.iter().find(|h| h.kind == "wiki").unwrap_or_else(|| panic!("found by its old title: {hits:?}"));
    assert_eq!(page.title, "Kestrel access guide");
    assert!(page.alias.contains("Heron gate runbook"), "{}", page.alias);
    // Moved to a new slug: its old one still finds it.
    w.ok(w.member(), Command::WikiMove(WikiMove { project: Some(alpha.clone()), from: "heron-runbook".into(), to: "guides/kestrel-access".into(), recursive: false, change_summary: None, ..Default::default() }));
    let hits = found(&w.store, &everything(&w.store), "heron runbook");
    let moved = hits.iter().find(|h| h.kind == "wiki").unwrap_or_else(|| panic!("{hits:?}"));
    assert_eq!(moved.path.as_deref(), Some("guides/kestrel-access"));
    assert!(moved.alias.contains("heron-runbook") && moved.alias.contains("Heron gate runbook"), "{}", moved.alias);
}

#[test]
fn an_enrichment_lands_redacted_keeps_on_an_unchanged_rewrite_and_a_stale_one_is_refused() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    wiki(&mut w, &alpha, "deploys", "# Deploys\nWe ship from the release branch on Tuesdays.");
    let doc = page_doc(&w.store, "deploys", "deploys");
    let source = w.store.curated_enrich_source(&doc, 8).unwrap().expect("a page is enriched");
    assert_eq!(source.kind, "wiki");
    assert_eq!(source.project.as_ref(), Some(&alpha));
    let aliases = vec!["rollout cadence".to_owned(), "token sk-ant-api03-AbCdEfGhIjKlMnOpQrStUv".to_owned(), "Rollout Cadence".to_owned(), "line\u{1F}break\u{1D}marks".to_owned()];
    let done = w.store.curated_apply_enrichment(&doc, &source.stamp, &aliases, &[]).unwrap();
    assert!(!done.stale);
    assert_eq!(done.aliases, 3, "deduplicated: {done:?}");
    let hit = found(&w.store, &everything(&w.store), "rollout cadence").into_iter().find(|h| h.kind == "wiki").expect("found by its alias");
    assert!(!hit.alias.contains("AbCdEfGhIjKl"), "redacted: {}", hit.alias);
    assert!(!hit.alias.contains('\u{1F}') && !hit.alias.contains('\u{1D}'), "{:?}", hit.alias);
    assert!(found(&w.store, &everything(&w.store), "AbCdEfGhIjKlMnOpQrStUv").is_empty(), "a secret in an alias is never searchable");

    // Written again with the same words (checked and still true): its
    // aliases stay.
    w.pass(MINUTE);
    w.ok(w.member(), Command::WikiVerify(WikiVerify { contact: None, project: Some(alpha.clone()), slug: "deploys".into(), version: None }));
    assert!(found(&w.store, &everything(&w.store), "rollout cadence").iter().any(|h| h.kind == "wiki"), "kept on an unchanged rewrite");
    // Changed: its aliases go with its old words, and an enrichment made
    // from them is refused.
    rewrite(&mut w, &alpha, "deploys", "Page deploys", "# Deploys\nWe ship continuously now.", 1);
    assert!(found(&w.store, &everything(&w.store), "cadence").iter().all(|h| h.kind != "wiki"));
    let late = w.store.curated_apply_enrichment(&doc, &source.stamp, &["rollout cadence".into()], &[]).unwrap();
    assert!(late.stale, "{late:?}");
    assert!(found(&w.store, &everything(&w.store), "cadence").iter().all(|h| h.kind != "wiki"));
    // An open ask is not enriched; nor is a document not there.
    assert!(w.store.curated_enrich_source("wiki:wkp_nothere", 8).unwrap().is_none());
    assert!(CURATED_ENRICH_KINDS.contains(&"wiki") && !CURATED_ENRICH_KINDS.contains(&"board"));
}

#[test]
fn supersession_stays_in_its_scope_never_cycles_and_clears_when_the_newer_one_goes() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    let beta = w.project("Beta");
    wiki(&mut w, &alpha, "hosting-v1", "# Hosting\nWe host the plover site on the old cluster.");
    wiki(&mut w, &beta, "hosting-beta", "# Hosting\nBeta hosts the plover site elsewhere.");
    w.pass(MINUTE);
    wiki(&mut w, &alpha, "hosting-v2", "# Hosting\nWe host the plover site on the new cluster.");
    let (v1, v2, other) = (page_doc(&w.store, "plover", "hosting-v1"), page_doc(&w.store, "plover", "hosting-v2"), page_doc(&w.store, "plover", "hosting-beta"));
    let stamp = w.store.curated_enrich_source(&v2, 8).unwrap().unwrap().stamp;
    let done = w.store.curated_apply_enrichment(&v2, &stamp, &[], &[v1.clone(), other.clone(), v2.clone(), "garbage".into()]).unwrap();
    assert_eq!((done.superseded, done.refused), (1, 2), "another project's page and itself refused, past three never read: {done:?}");
    let junk = w.store.curated_apply_enrichment(&v2, &stamp, &[], &["garbage".into(), "wiki:".into()]).unwrap();
    assert_eq!((junk.superseded, junk.refused), (0, 2), "{junk:?}");
    // Never dropped: found, with what supersedes it.
    let hits = found(&w.store, &everything(&w.store), "plover");
    let old = hits.iter().find(|h| h.path.as_deref() == Some("hosting-v1")).expect("a superseded page is still found");
    assert_eq!(old.superseded_by.as_deref(), Some(v2.as_str()));
    assert_eq!(old.superseded_by_title.as_deref(), Some("Page hosting-v2"));
    assert!(old.superseded_by_at.is_some_and(|at| at >= old.at));
    let newer = hits.iter().find(|h| h.path.as_deref() == Some("hosting-v2")).unwrap();
    assert!(newer.superseded_by.is_none());
    assert!(hits.iter().find(|h| h.path.as_deref() == Some("hosting-beta")).unwrap().superseded_by.is_none());
    let listed = w.store.curated_superseded(&everything(&w.store), CURATED_KINDS, 50).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].doc_id.as_str(), listed[0].by.as_str()), (v1.as_str(), v2.as_str()));
    // An older page never supersedes a newer one.
    let stamp = w.store.curated_enrich_source(&v1, 8).unwrap().unwrap().stamp;
    let back = w.store.curated_apply_enrichment(&v1, &stamp, &[], std::slice::from_ref(&v2)).unwrap();
    assert_eq!((back.superseded, back.refused), (0, 1));

    // The newer page archived: the older is superseded by nothing.
    w.ok(w.member(), Command::WikiArchive(WikiOnPage { contact: None, project: Some(alpha.clone()), slug: "hosting-v2".into() }));
    let hits = found(&w.store, &everything(&w.store), "plover");
    assert!(hits.iter().find(|h| h.path.as_deref() == Some("hosting-v1")).unwrap().superseded_by.is_none(), "{hits:?}");
    assert!(w.store.curated_superseded(&everything(&w.store), CURATED_KINDS, 50).unwrap().is_empty());
}

#[test]
fn two_documents_of_one_moment_never_supersede_each_other_in_a_cycle() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    wiki(&mut w, &alpha, "egret-a", "# Egret\nEgret counts happen weekly.");
    wiki(&mut w, &alpha, "egret-b", "# Egret\nEgret counts happen daily.");
    wiki(&mut w, &alpha, "egret-c", "# Egret\nEgret counts happen hourly.");
    let (a, b, c) = (page_doc(&w.store, "egret", "egret-a"), page_doc(&w.store, "egret", "egret-b"), page_doc(&w.store, "egret", "egret-c"));
    let stamp = |w: &World, id: &str| w.store.curated_enrich_source(id, 8).unwrap().unwrap().stamp;
    assert_eq!(w.store.curated_apply_enrichment(&b, &stamp(&w, &b), &[], std::slice::from_ref(&a)).unwrap().superseded, 1);
    assert_eq!(w.store.curated_apply_enrichment(&c, &stamp(&w, &c), &[], std::slice::from_ref(&b)).unwrap().superseded, 1);
    // a -> b -> c: c superseded by a would go round.
    let looped = w.store.curated_apply_enrichment(&a, &stamp(&w, &a), &[], std::slice::from_ref(&c)).unwrap();
    assert_eq!((looped.superseded, looped.refused), (0, 1), "{looped:?}");
    // b is superseded already, by c: never taken over.
    let again = w.store.curated_apply_enrichment(&a, &stamp(&w, &a), &[], std::slice::from_ref(&b)).unwrap();
    assert_eq!(again.superseded, 0);
    // Candidates are never superseded already, and never itself.
    let source = w.store.curated_enrich_source(&c, 8).unwrap().unwrap();
    assert!(source.candidates.iter().all(|cand| cand.doc_id != c && cand.doc_id != a && cand.doc_id != b), "{:?}", source.candidates);
}

#[test]
fn a_standing_rule_is_never_superseded_softly_and_a_role_rule_never_reaches_past_its_role() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    let reviewer = w.role("Reviewer", |r| r.text = "Reviews.".into());
    rule(&mut w, Scope::Project { project: alpha.clone() }, None, "Merges wait for review before noon always.");
    wiki(&mut w, &alpha, "merge-policy", "# Merges\nMerges wait for review before noon.");
    w.pass(MINUTE);
    rule(&mut w, Scope::Project { project: alpha.clone() }, None, "Merges wait for review before lunch always.");
    let hits = found(&w.store, &everything(&w.store), "merges review noon lunch");
    let old_rule = hits.iter().find(|h| h.kind == "rule" && h.title.contains("noon")).unwrap();
    let new_rule = hits.iter().find(|h| h.kind == "rule" && h.title.contains("lunch")).unwrap();
    let page = page_doc(&w.store, "merges", "merge-policy");
    let source = w.store.curated_enrich_source(&format!("rule:{}", new_rule.row_id), 8).unwrap().unwrap();
    assert!(source.candidates.iter().all(|c| c.kind != "rule"), "a rule is never a candidate: {:?}", source.candidates);
    assert!(source.candidates.iter().any(|c| c.doc_id == page), "{:?}", source.candidates);
    // A newer rule may supersede an older page of its own project, never an older rule.
    let done = w.store.curated_apply_enrichment(&source.doc_id, &source.stamp, &[], &[format!("rule:{}", old_rule.row_id), page.clone()]).unwrap();
    assert_eq!((done.superseded, done.refused), (1, 1), "{done:?}");
    // A rule for one role: its scope is its role's, so nothing outside it is a candidate.
    rule(&mut w, Scope::Workspace, Some(reviewer), "Reviewers check merges before dinner always.");
    let role_rule = found(&w.store, &everything(&w.store), "dinner").into_iter().find(|h| h.kind == "rule").unwrap();
    let source = w.store.curated_enrich_source(&format!("rule:{}", role_rule.row_id), 8).unwrap().unwrap();
    assert!(source.candidates.is_empty(), "{:?}", source.candidates);
}

// ------------------------------------------------- Wave M5, Review 1 fixes

/// An ask raised in `thread` and answered there by the member: its
/// document id.
fn owner_answered(w: &mut World, thread: &ThreadId, title: &str, said: &str) -> String {
    let ask: AskId = made(&w.ok(w.member(), raise(thread, title, "The kiwi pen needs a ruling before the keepers start.", vec![text_part("p1", title)])));
    w.ok(w.member(), answer(&ask, "p1", said));
    format!("ask:{ask}")
}

#[test]
fn an_owner_answer_gives_way_to_his_own_ruling_alone() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    let talk = w.discussion(&alpha, "Talk");
    let worker = w.thread(Some(&alpha), "Worker");
    let first = owner_answered(&mut w, &talk, "Which day are the kiwi pens cleaned?", "Mondays");
    let second = owner_answered(&mut w, &talk, "Who cleans the kiwi pens?", "The morning keeper");
    w.pass(MINUTE);
    // Newer documents of the same scope that are not his rulings: an
    // agent's page, an outcome, a Hive answer, a way of working a thread
    // learned.
    wiki(&mut w, &alpha, "kiwi-pens", "# Kiwi pens\nThe kiwi pens are cleaned on Fridays by the night keeper.");
    let page = page_doc(&w.store, "kiwi", "kiwi-pens");
    let outcome = format!("outcome:{}", w.outcome(&alpha, "Kiwi pens cleaned on Fridays"));
    let by_hive: AskId = made(&w.ok(
        World::agent(&worker),
        raise(&worker, "Which day for the kiwi pens now?", "The kiwi pen rota is being redone.", vec![text_part("p1", "Which day for the kiwi pens now?")]),
    ));
    let hive = w.ask(&by_hive).for_hive.expect("the ask goes to Hive");
    w.ok(World::agent(&hive), answer(&by_hive, "p1", "Fridays"));
    let hive_answer = format!("ask:{by_hive}");
    let learned: RuleId = made(&w.ok(
        World::agent(&worker),
        Command::RuleAdd(RuleAdd {
            id: None,
            scope: Scope::Project { project: alpha.clone() },
            role: None,
            text: "Kiwi pens are cleaned on Fridays from now on.".into(),
            origin: None,
            kind: RuleKind::Way,
            private: false,
            answers: Vec::new(),
            replaces: Vec::new(),
        }),
    ));
    assert!(w.store.all::<Rule>().unwrap().into_iter().find(|r| r.id == learned).unwrap().origin.thread.is_some(), "a thread wrote it down");
    let learned = format!("rule:{learned}");
    for (what, doc) in [("an agent's page", &page), ("an outcome", &outcome), ("a Hive answer", &hive_answer), ("a rule a thread learned", &learned)] {
        let source = w.store.curated_enrich_source(doc, 12).unwrap().unwrap_or_else(|| panic!("{what} is enriched"));
        assert!(source.candidates.iter().all(|c| c.doc_id != first && c.doc_id != second), "{what} is never offered the owner's answer: {:?}", source.candidates);
        let done = w.store.curated_apply_enrichment(doc, &source.stamp, &[], std::slice::from_ref(&first)).unwrap();
        assert_eq!((done.superseded, done.refused), (0, 1), "{what} never supersedes the owner's answer: {done:?}");
    }
    // His own rulings may: a rule a member set, a newer ask he answered.
    let set = rule(&mut w, Scope::Project { project: alpha.clone() }, None, "Kiwi pens are cleaned on Tuesdays always.");
    let set = format!("rule:{set}");
    let source = w.store.curated_enrich_source(&set, 12).unwrap().unwrap();
    assert!(source.candidates.iter().any(|c| c.doc_id == first), "{:?}", source.candidates);
    let done = w.store.curated_apply_enrichment(&set, &source.stamp, &[], std::slice::from_ref(&first)).unwrap();
    assert_eq!((done.superseded, done.refused), (1, 0), "{done:?}");
    let newer = owner_answered(&mut w, &talk, "Who cleans the kiwi pens now?", "The evening keeper");
    let source = w.store.curated_enrich_source(&newer, 12).unwrap().unwrap();
    assert!(source.candidates.iter().any(|c| c.doc_id == second), "{:?}", source.candidates);
    let done = w.store.curated_apply_enrichment(&newer, &source.stamp, &[], std::slice::from_ref(&second)).unwrap();
    assert_eq!((done.superseded, done.refused), (1, 0), "{done:?}");
    // A Hive answer is still superseded by an agent's newer page as before.
    w.pass(MINUTE);
    wiki(&mut w, &alpha, "kiwi-rota", "# Kiwi rota\nThe kiwi rota is kept by the night keeper.");
    let rota = page_doc(&w.store, "rota", "kiwi-rota");
    let source = w.store.curated_enrich_source(&rota, 12).unwrap().unwrap();
    let done = w.store.curated_apply_enrichment(&rota, &source.stamp, &[], std::slice::from_ref(&hive_answer)).unwrap();
    assert_eq!((done.superseded, done.refused), (1, 0), "{done:?}");
}

#[test]
fn a_document_says_it_is_enriched_until_its_words_change() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    wiki(&mut w, &alpha, "loons", "# Loons\nLoon counts happen at dusk.");
    let doc = page_doc(&w.store, "loons", "loons");
    let source = w.store.curated_enrich_source(&doc, 8).unwrap().unwrap();
    assert!(!source.already_enriched);
    // Replaces alone write no aliases: not enriched as far as it says.
    w.store.curated_apply_enrichment(&doc, &source.stamp, &[], &[]).unwrap();
    assert!(!w.store.curated_enrich_source(&doc, 8).unwrap().unwrap().already_enriched);
    w.store.curated_apply_enrichment(&doc, &source.stamp, &["diver census".into()], &[]).unwrap();
    assert!(w.store.curated_enrich_source(&doc, 8).unwrap().unwrap().already_enriched);
    // Written again as it was (checked and still true): still so.
    w.pass(MINUTE);
    w.ok(w.member(), Command::WikiVerify(WikiVerify { contact: None, project: Some(alpha.clone()), slug: "loons".into(), version: None }));
    assert!(w.store.curated_enrich_source(&doc, 8).unwrap().unwrap().already_enriched);
    // Its words changed: to be enriched again.
    rewrite(&mut w, &alpha, "loons", "Page loons", "# Loons\nLoon counts happen at dawn now.", 1);
    assert!(!w.store.curated_enrich_source(&doc, 8).unwrap().unwrap().already_enriched);
}

#[test]
fn a_found_document_is_followed_along_its_chain_to_the_newest_it_reaches() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    let beta = w.project("Beta");
    wiki(&mut w, &alpha, "chain-a", "# Grebe\nGrebe hosting on the first rack.");
    w.pass(MINUTE);
    wiki(&mut w, &alpha, "chain-b", "# Grebe\nGrebe hosting on the second rack.");
    w.pass(MINUTE);
    wiki(&mut w, &alpha, "chain-c", "# Grebe\nGrebe hosting on the third rack.");
    let (a, b, c) = (page_doc(&w.store, "grebe", "chain-a"), page_doc(&w.store, "grebe", "chain-b"), page_doc(&w.store, "grebe", "chain-c"));
    let stamp = |w: &World, id: &str| w.store.curated_enrich_source(id, 8).unwrap().unwrap().stamp;
    assert_eq!(w.store.curated_apply_enrichment(&b, &stamp(&w, &b), &[], std::slice::from_ref(&a)).unwrap().superseded, 1);
    assert_eq!(w.store.curated_apply_enrichment(&c, &stamp(&w, &c), &[], std::slice::from_ref(&b)).unwrap().superseded, 1);
    // A, found by its slug: its head is C, two hops on.
    let got = w.store.curated_superseded_for(&only(&alpha), &[], &[(alpha.clone(), "chain-a".into())]).unwrap();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!((got[0].doc_id.as_str(), got[0].by.as_str(), got[0].by_title.as_str()), (a.as_str(), c.as_str(), "Page chain-c"));
    // By id too; C itself is in force; nothing named, nothing read.
    let got = w.store.curated_superseded_for(&everything(&w.store), &[a.clone(), b.clone(), c.clone()], &[]).unwrap();
    let mut pairs: Vec<(String, String)> = got.iter().map(|s| (s.doc_id.clone(), s.by.clone())).collect();
    pairs.sort();
    let mut wanted = vec![(a.clone(), c.clone()), (b.clone(), c.clone())];
    wanted.sort();
    assert_eq!(pairs, wanted, "{got:?}");
    assert!(w.store.curated_superseded_for(&everything(&w.store), &[], &[]).unwrap().is_empty());
    // Another project's reader is told nothing of it.
    assert!(w.store.curated_superseded_for(&only(&beta), std::slice::from_ref(&a), &[(alpha.clone(), "chain-a".into())]).unwrap().is_empty());
}

/// What the reader does not see ends a chain; and where that cannot be
/// told, the read fails with why, and asks of no other document.
#[test]
fn a_chain_whose_reader_cannot_be_weighed_fails_at_once() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    let mut older = Vec::new();
    for bird in ["heron", "ibis", "plover"] {
        wiki(&mut w, &alpha, &format!("{bird}-old"), &format!("# {bird}\nThe {bird} count is on paper."));
        w.pass(MINUTE);
        wiki(&mut w, &alpha, &format!("{bird}-new"), &format!("# {bird}\nThe {bird} count is on screen."));
        let (old, new) = (page_doc(&w.store, bird, &format!("{bird}-old")), page_doc(&w.store, bird, &format!("{bird}-new")));
        let stamp = w.store.curated_enrich_source(&new, 8).unwrap().unwrap().stamp;
        assert_eq!(w.store.curated_apply_enrichment(&new, &stamp, &[], std::slice::from_ref(&old)).unwrap().superseded, 1);
        older.push(old);
    }
    let reach = everything(&w.store);
    let mut asked = 0;
    let mut told = |answer: fn() -> Result<bool, StoreError>| {
        asked = 0;
        let found = w.store.curated_superseded_seen(&reach, &older, &[], &mut |_| {
            asked += 1;
            answer()
        });
        (found.map(|found| found.len()).map_err(|why| why.to_string()), asked)
    };
    assert_eq!(told(|| Ok(true)), (Ok(3), 3));
    assert_eq!(told(|| Ok(false)), (Ok(0), 3));
    let (failed, asked) = told(|| Err(rusqlite::Error::InvalidQuery.into()));
    assert_eq!((failed, asked), (Err(StoreError::from(rusqlite::Error::InvalidQuery).to_string()), 1), "asked once, never of the others");
}

/// A search and a catalogue read a page at a time give what they give at
/// once, each document in one page alone, and say where they end.
#[test]
fn pages_of_the_tier_are_what_it_gives_at_once() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    // All said at once, and most alike: their order hangs on more than
    // their rank and their time.
    for n in 0..23 {
        wiki(&mut w, &alpha, &format!("dunlin-{n}"), if n % 5 == 0 { "# Dunlin\nDunlin, dunlin." } else { "# Tides\nA dunlin." });
    }
    let reach = only(&alpha);
    let paged = |page: &dyn Fn(u32, u32) -> (Vec<String>, Option<u32>)| {
        let (mut all, mut past, mut pages) = (Vec::new(), 0, 0);
        loop {
            let (found, next) = page(past, 4);
            assert!(found.len() <= 4);
            all.extend(found);
            pages += 1;
            let Some(on) = next else { return (all, pages) };
            assert!(on > past, "each goes on");
            past = on;
        }
    };
    let whole: Vec<String> = w.store.curated_search(&reach, "dunlin", CURATED_KINDS, None, None, 50).unwrap().into_iter().map(|hit| hit.row_id).collect();
    assert_eq!(whole.len(), 23);
    let (search, pages) = paged(&|past, most| {
        let page = w.store.curated_search_page(&reach, "dunlin", CURATED_KINDS, None, None, past, most).unwrap();
        (page.found.into_iter().map(|hit| hit.row_id).collect(), page.next)
    });
    assert_eq!(search, whole);
    assert!(pages >= 6, "{pages}");
    for (of, newest, matched) in [(CatalogueOf::Newest, 50, 0), (CatalogueOf::Matched, 0, 50)] {
        let whole: Vec<String> = w.store.curated_catalogue(&reach, "dunlin", CURATED_KINDS, newest, matched).unwrap().into_iter().map(|one| one.doc_id).collect();
        let (found, _) = paged(&|past, most| {
            let page = w.store.curated_catalogue_page(&reach, "dunlin", CURATED_KINDS, of, past, most).unwrap();
            (page.found.into_iter().map(|one| one.doc_id).collect(), page.next)
        });
        assert!(whole.len() >= 23 && found == whole, "{of:?}: {found:?} for {whole:?}");
    }
}

// ------------------------------------------------- Wave M5.1 (#8524 P2-N1)

/// The Rules page and a pinned page are standing rulings: never offered to
/// an enrichment as a document it may replace, refused when one names
/// them anyway (pinned after its candidates were read, or named by the
/// owner's own ruling), and a page superseded before it was pinned is
/// superseded by nothing once it is.
#[test]
fn the_rules_page_and_a_pinned_page_are_never_superseded_softly() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    // A project is made with its Rules page: written over, as any edit.
    rewrite(&mut w, &alpha, "rules", "Rules", "# Rules\nThe osprey deploy waits for review.", 1);
    wiki(&mut w, &alpha, "osprey-policy", "# Osprey\nThe osprey deploy waits for two reviews.");
    wiki(&mut w, &alpha, "osprey-notes", "# Osprey\nThe osprey deploy needs a note.");
    w.pass(MINUTE);
    wiki(&mut w, &alpha, "osprey-v2", "# Osprey\nThe osprey deploy waits for no one now.");
    let (rules, policy, notes, v2) = (
        page_doc(&w.store, "osprey", "rules"),
        page_doc(&w.store, "osprey", "osprey-policy"),
        page_doc(&w.store, "osprey", "osprey-notes"),
        page_doc(&w.store, "osprey", "osprey-v2"),
    );
    let pages = w.store.all::<WikiPage>().unwrap();
    assert!(pages.iter().any(|p| p.slug == "rules" && p.pinned), "the Rules page is made pinned");

    // The Rules page is never a candidate; an unpinned page is.
    let source = w.store.curated_enrich_source(&v2, 12).unwrap().unwrap();
    let offered: Vec<&str> = source.candidates.iter().map(|c| c.doc_id.as_str()).collect();
    assert!(!offered.contains(&rules.as_str()), "{offered:?}");
    assert!(offered.contains(&policy.as_str()) && offered.contains(&notes.as_str()), "{offered:?}");

    // Pinned after its candidates were read: refused on apply all the same.
    w.ok(w.member(), Command::WikiPin(WikiPin { project: Some(alpha.clone()), contact: None, slug: "osprey-policy".into(), pinned: true }));
    let done = w.store.curated_apply_enrichment(&v2, &source.stamp, &[], &[rules.clone(), policy.clone(), notes.clone()]).unwrap();
    assert_eq!((done.superseded, done.refused), (1, 2), "the Rules page and the pinned page refused: {done:?}");
    let hits = found(&w.store, &everything(&w.store), "osprey");
    let by = |slug: &str| hits.iter().find(|h| h.path.as_deref() == Some(slug)).unwrap_or_else(|| panic!("{slug}: {hits:?}")).superseded_by.clone();
    assert_eq!((by("rules"), by("osprey-policy"), by("osprey-notes")), (None, None, Some(v2.clone())));
    let source = w.store.curated_enrich_source(&v2, 12).unwrap().unwrap();
    assert!(source.candidates.iter().all(|c| c.doc_id != rules && c.doc_id != policy), "{:?}", source.candidates);

    // Not even the owner's own ruling supersedes them softly: only their
    // own edit changes them.
    w.pass(MINUTE);
    rule(&mut w, Scope::Project { project: alpha.clone() }, None, "The osprey deploy waits for the owner always.");
    let ruling = found(&w.store, &everything(&w.store), "owner").into_iter().find(|h| h.kind == "rule").map(|h| format!("rule:{}", h.row_id)).unwrap();
    let source = w.store.curated_enrich_source(&ruling, 12).unwrap().unwrap();
    assert!(source.candidates.iter().all(|c| c.doc_id != rules && c.doc_id != policy), "{:?}", source.candidates);
    assert!(source.candidates.iter().any(|c| c.doc_id == v2), "{:?}", source.candidates);
    let done = w.store.curated_apply_enrichment(&ruling, &source.stamp, &[], &[rules.clone(), policy.clone()]).unwrap();
    assert_eq!((done.superseded, done.refused), (0, 2), "{done:?}");

    // A page superseded before it was pinned: pinned, it stands again.
    w.ok(w.member(), Command::WikiPin(WikiPin { project: Some(alpha.clone()), contact: None, slug: "osprey-notes".into(), pinned: true }));
    let hits = found(&w.store, &everything(&w.store), "osprey");
    assert!(hits.iter().find(|h| h.path.as_deref() == Some("osprey-notes")).unwrap().superseded_by.is_none(), "{hits:?}");
    assert!(w.store.curated_superseded(&everything(&w.store), CURATED_KINDS, 50).unwrap().is_empty());

    // Unpinned, a page is an ordinary candidate again.
    w.ok(w.member(), Command::WikiPin(WikiPin { project: Some(alpha.clone()), contact: None, slug: "osprey-policy".into(), pinned: false }));
    let source = w.store.curated_enrich_source(&v2, 12).unwrap().unwrap();
    assert!(source.candidates.iter().any(|c| c.doc_id == policy), "{:?}", source.candidates);
    assert!(source.candidates.iter().all(|c| c.doc_id != rules), "{:?}", source.candidates);
}

/// Distinct pages of one subwiki (two films under `marketing/films`, the
/// subwiki's playbook, the parent's index) are entries of their own: an
/// enrichment never marks one superseded by another, nor offers one as
/// another's candidate, however alike their words. A stage of the same
/// entry (`-draft`, `-v3`) still gives way.
#[test]
fn distinct_pages_of_one_subwiki_never_supersede_each_other() {
    let mut w = World::new();
    let alpha = w.project("Alpha");
    wiki(&mut w, &alpha, "marketing/index", "# Marketing\nThe marketing films: You say yes, Series 2. Drive uploads in the playbook.");
    wiki(&mut w, &alpha, "marketing/films/production-playbook", "# Playbook\nYou say yes v2.1 film masters uploaded to the Drive Videos folder on 16 Dec.");
    wiki(&mut w, &alpha, "marketing/films/you-say-yes", "# You say yes\nThe Pill film v2.1, finished and published to the Drive.");
    wiki(&mut w, &alpha, "marketing/films/you-say-yes-draft", "# You say yes draft\nThe Pill film storyboard draft.");
    w.pass(MINUTE);
    wiki(&mut w, &alpha, "marketing/films/nobody-told-marketing", "# Nobody told marketing\nThe Pill film for Series 2, film 3, replacing nothing.");
    let doc = |slug: &str| page_doc(&w.store, "film", slug);
    let (index, playbook, yes, draft, nobody) = (
        doc("marketing/index"),
        doc("marketing/films/production-playbook"),
        doc("marketing/films/you-say-yes"),
        doc("marketing/films/you-say-yes-draft"),
        doc("marketing/films/nobody-told-marketing"),
    );

    // The Series 2 film is never offered the other film, the playbook or
    // the index as what it might replace, and naming them is refused.
    let source = w.store.curated_enrich_source(&nobody, 12).unwrap().unwrap();
    let offered: Vec<&str> = source.candidates.iter().map(|c| c.doc_id.as_str()).collect();
    for other in [&index, &playbook, &yes, &draft] {
        assert!(!offered.contains(&other.as_str()), "{other} offered: {offered:?}");
    }
    let done = w.store.curated_apply_enrichment(&nobody, &source.stamp, &[], &[yes.clone(), playbook.clone(), index.clone()]).unwrap();
    assert_eq!((done.superseded, done.refused), (0, 3), "{done:?}");

    // Nor the other way round: the older film never supersedes the newer
    // one, and never its subwiki's playbook or the parent's index either.
    let source = w.store.curated_enrich_source(&yes, 12).unwrap().unwrap();
    let offered: Vec<&str> = source.candidates.iter().map(|c| c.doc_id.as_str()).collect();
    assert!(!offered.contains(&playbook.as_str()) && !offered.contains(&index.as_str()), "{offered:?}");
    assert!(offered.contains(&draft.as_str()), "a stage of the same film is offered: {offered:?}");
    let done = w.store.curated_apply_enrichment(&yes, &source.stamp, &[], &[playbook.clone(), index.clone(), draft.clone()]).unwrap();
    assert_eq!((done.superseded, done.refused), (1, 2), "only its own draft: {done:?}");

    let hits = found(&w.store, &everything(&w.store), "film");
    let by = |slug: &str| hits.iter().find(|h| h.path.as_deref() == Some(slug)).unwrap_or_else(|| panic!("{slug}: {hits:?}")).superseded_by.clone();
    assert_eq!(by("marketing/films/you-say-yes"), None);
    assert_eq!(by("marketing/films/nobody-told-marketing"), None);
    assert_eq!(by("marketing/films/production-playbook"), None, "the Drive upload record stands");
    assert_eq!(by("marketing/index"), None);
    assert_eq!(by("marketing/films/you-say-yes-draft"), Some(yes.clone()));
    let listed = w.store.curated_superseded(&everything(&w.store), CURATED_KINDS, 50).unwrap();
    assert_eq!(listed.iter().map(|s| (s.doc_id.as_str(), s.by.as_str())).collect::<Vec<_>>(), [(draft.as_str(), yes.as_str())]);
}

// ------------------------------- a removed thread's answered asks (P2-1)

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The iMessage line, with the owner's own conversation on it opened.
fn imessage(w: &mut World) {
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
}

/// A contact on the iMessage line and their own conversation, opened by
/// their first message.
fn contact_conversation(w: &mut World, name: &str, phone: &str, seq: Millis) -> ThreadId {
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: name.into(),
            addresses: vec![Address { channel: "iMessage".into(), address: phone.into(), kind: Some("phone".into()) }],
            place: None,
            projects: Vec::new(),
        }),
    );
    let landed = w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", phone), format!("Hi, it's {name}"), seq))).unwrap();
    let conversation: ThreadId = events_of(&landed.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(w.store.find::<Thread>(conversation.as_str()).unwrap().unwrap().contact_conversation(), "{name}'s own conversation");
    conversation
}

/// A removed thread is judged by its row as it was left: the answered ask
/// of a removed thread of work stays its project's (recallable), and a
/// removed contact's conversation's stays the contact's (never recalled),
/// whether the index is kept by its commands, written again, or rebuilt
/// from every row (schema step 5).
#[test]
fn a_removed_thread_of_works_ask_stays_recallable_and_a_removed_contacts_never_after_a_rebuild() {
    let dir = std::env::temp_dir().join(format!("pill-curated-removed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    imessage(&mut w);
    let alpha = w.project("Alpha");
    let work = w.thread(Some(&alpha), "Plover work");
    let work_ask = owner_answered(&mut w, &work, "Which plover tag colour?", "Teal plover tags");
    let dana = contact_conversation(&mut w, "Dana", "+1 555 0123", 2);
    let dana_ask = owner_answered(&mut w, &dana, "Which plover hide did Dana book?", "The north plover hide");
    let ids = |store: &SqliteStore| -> Vec<String> {
        let mut out: Vec<String> = found(store, &everything(store), "plover").into_iter().filter(|h| h.kind == "ask").map(|h| format!("ask:{}", h.row_id)).collect();
        out.sort();
        out
    };
    assert_eq!(ids(&w.store), std::slice::from_ref(&work_ask), "the premise: a contact's ask is never recalled, a thread of work's is");

    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: work.clone() }.into()));
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: dana.clone() }.into()));
    assert!(w.store.find::<Thread>(work.as_str()).unwrap().is_none() && w.store.find::<Thread>(dana.as_str()).unwrap().is_none(), "the premise: both are gone");
    assert_eq!(ids(&w.store), std::slice::from_ref(&work_ask), "kept by the commands");
    drop(w);

    // Rebuilt from every row: judged the same.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("DROP TABLE curated_fts; DROP TABLE curated_doc;").unwrap();
    conn.pragma_update(None, "user_version", 4).unwrap();
    drop(conn);
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(ids(&store), [work_ask], "a removed thread of work's ask is still recallable, and a removed contact's never: {dana_ask}");
    let hit = found(&store, &everything(&store), "plover").into_iter().find(|h| h.kind == "ask").unwrap();
    assert_eq!((hit.audience.as_str(), hit.project.as_ref()), ("project", Some(&alpha)), "{hit:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
