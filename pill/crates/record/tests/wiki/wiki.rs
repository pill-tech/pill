//! Stories about a project's wiki: pages written whole at the version read,
//! the page handed back when it moved on, pinned pages asked of the member,
//! flags and checks, watched paths, archive, history and search, the index
//! a turn starts with, Hive Review by hand and on the schedule the member
//! set (none by default), and projects kept apart.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{DigestRulesPage, SqliteStore, StoreError, RULES_INLINE_MOST_BYTES};
use serde_json::Value;

fn write(project: &ProjectId, slug: &str, summary: &str, body: &str, expected: Option<u32>) -> WikiWrite {
    WikiWrite {
        project: Some(project.clone()),
        slug: slug.into(),
        title: expected.is_none().then(|| format!("The {slug}")),
        summary: Some(summary.into()),
        body: body.into(),
        expected_version: expected,
        change_summary: if expected.is_some() { format!("Rewrote {slug}") } else { String::new() },
        ..Default::default()
    }
}

fn page(w: &World, project: &ProjectId, slug: &str) -> WikiPage {
    w.store
        .all::<WikiPage>()
        .unwrap()
        .into_iter()
        .find(|p| p.project.as_ref() == Some(project) && p.slug == slug)
        .unwrap_or_else(|| panic!("no page {slug}"))
}

fn on(project: &ProjectId, slug: &str) -> WikiOnPage {
    WikiOnPage { project: Some(project.clone()), contact: None, slug: slug.into() }
}

fn version_of(applied: &Applied) -> u32 {
    match &applied.output {
        Output::WikiWritten { version, .. } => *version,
        other => panic!("not a wiki write: {other:?}"),
    }
}

/// B62: what `wiki_write`'s schema says of `change_summary` is the rule:
/// a new page may leave it out, a rewrite needs one that is not empty.
#[test]
fn a_rewrite_needs_a_change_summary_and_a_new_page_does_not() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let a = w.thread(Some(&p), "Agent A");
    let made = w.ok(World::agent(&a), Command::WikiWrite(write(&p, "ports", "Which port is which", "Hub 7000.", None)));
    assert_eq!(version_of(&made), 1);
    for change in ["", "   "] {
        let no = w.refused(World::agent(&a), Command::WikiWrite(WikiWrite { change_summary: change.into(), ..write(&p, "ports", "Which port is which", "Hub 7001.", Some(1)) }));
        assert!(no.to_string().contains("say what this write changes: `change_summary`"), "{change:?}: {no}");
    }
    // Hill-Climb Wave 16B: with a `summary` sent, told that it is another
    // field, and it is never read as what the write changes; with none (or a
    // blank one), the words as they were.
    for (summary, told) in [(Some("Which port is which"), true), (Some("  "), false), (None, false)] {
        let no = w.refused(World::agent(&a), Command::WikiWrite(WikiWrite { change_summary: String::new(), summary: summary.map(str::to_owned), ..write(&p, "ports", "Which port is which", "Hub 7001.", Some(1)) }));
        let said = "say what this write changes: `change_summary`";
        assert_eq!(no.to_string(), if told { format!("{said} is required too (`summary` is the page's index line)") } else { said.to_owned() }, "{summary:?}");
    }
    assert_eq!(page(&w, &p, "ports").version, 1, "nothing was written");
    let rewrote = w.ok(World::agent(&a), Command::WikiWrite(WikiWrite { change_summary: "Hub moved to 7001".into(), ..write(&p, "ports", "Which port is which", "Hub 7001.", Some(1)) }));
    assert_eq!(version_of(&rewrote), 2);
}

#[test]
fn a_page_is_written_at_the_version_read_and_handed_back_when_it_moved_on() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let first = w.ok(me.clone(), Command::WikiWrite(write(&p, "architecture", "How the parts fit", "# Parts\n\nThree.", None)));
    assert_eq!(version_of(&first), 1);
    // The same slug again, as if new: it is there already, and handed back.
    let again = w.refused(me.clone(), Command::WikiWrite(write(&p, "architecture", "Another", "Another", None)));
    assert!(matches!(&again, Rejected::WikiConflict { version: 1, body, .. } if body == "# Parts\n\nThree."), "{again:?}");

    // Two agents read version 1; the first to write wins.
    let a = w.thread(Some(&p), "Agent A");
    let b = w.thread(Some(&p), "Agent B");
    let won = w.ok(World::agent(&a), Command::WikiWrite(write(&p, "architecture", "How the parts fit", "# Parts\n\nFour.", Some(1))));
    assert_eq!(version_of(&won), 2);
    let lost = w.refused(World::agent(&b), Command::WikiWrite(write(&p, "architecture", "How the parts fit", "# Parts\n\nThree, and a fifth.", Some(1))));
    let Rejected::WikiConflict { slug, version, summary, body, .. } = &lost else { panic!("{lost:?}") };
    assert_eq!((slug.as_str(), *version, summary.as_str(), body.as_str()), ("architecture", 2, "How the parts fit", "# Parts\n\nFour."));
    assert!(lost.to_string().contains("expected_version: 2"), "{lost}");
    // B merges and writes at the version it was handed.
    let merged = w.ok(World::agent(&b), Command::WikiWrite(write(&p, "architecture", "How the parts fit", "# Parts\n\nFour, and a fifth.", Some(2))));
    assert_eq!(version_of(&merged), 3);
    let now = page(&w, &p, "architecture");
    assert_eq!((now.version, now.body.as_str()), (3, "# Parts\n\nFour, and a fifth."));
    assert_eq!(now.updated_by, World::agent(&b));
    assert_eq!(now.source_threads, vec![a.clone(), b.clone()]);

    // Every version is kept, newest first, with why it changed.
    let history = w.store.wiki_history(&me, &WikiHistoryArgs { contact: None, project: Some(p.clone()), slug: "architecture".into(), limit: None, bodies: Some(true), before: None }, ).unwrap();
    let versions: Vec<(u64, String)> = history["revisions"].as_array().unwrap().iter().map(|r| (r["version"].as_u64().unwrap(), r["change_summary"].as_str().unwrap().to_owned())).collect();
    assert_eq!(versions, vec![(3, "Rewrote architecture".into()), (2, "Rewrote architecture".into()), (1, "First version".into())]);
    assert_eq!(history["revisions"][2]["body"], "# Parts\n\nThree.");
    // `before` a version: those older alone, newest first, `limit` counting them.
    for (before, limit, older) in [(4, None, vec![3, 2, 1]), (3, None, vec![2, 1]), (3, Some(1), vec![2]), (1, None, vec![])] {
        let page = w.store.wiki_history(&me, &WikiHistoryArgs { project: Some(p.clone()), slug: "architecture".into(), limit, before: Some(before), ..Default::default() }).unwrap();
        let versions: Vec<u64> = page["revisions"].as_array().unwrap().iter().map(|r| r["version"].as_u64().unwrap()).collect();
        assert_eq!((versions, page["version"].as_u64()), (older, Some(3)), "before {before}, {limit:?}");
    }
    // An earlier version reads back whole.
    let old = w.store.wiki_read(&me, &WikiReadArgs { project: Some(p.clone()), slug: "architecture".into(), version: Some(1), ..Default::default() }, w.now).unwrap();
    assert_eq!(old["revision"]["body"], "# Parts\n\nThree.");
}

#[test]
fn a_write_is_checked_before_anything_is_kept() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    for (slug, summary, why) in [
        ("Upper", "ok", "slug"),
        ("-lead", "ok", "slug"),
        // A summary left out or too long is made or cut, not refused:
        // `a_summary_left_out_is_made_and_one_too_long_is_cut_at_a_word`.
        ("fine", "two\nlines", "one line"),
    ] {
        let no = w.refused(me.clone(), Command::WikiWrite(write(&p, slug, summary, "b", None)));
        assert!(no.to_string().contains(why), "{slug} {summary}: {no}");
    }
    let mut untitled = write(&p, "fine", "ok", "b", None);
    untitled.title = None;
    assert!(w.refused(me.clone(), Command::WikiWrite(untitled)).to_string().contains("title"));
    let mut huge = write(&p, "fine", "ok", "b", None);
    huge.body = "x".repeat(WIKI_BODY_MOST + 1);
    assert!(w.refused(me.clone(), Command::WikiWrite(huge)).to_string().contains("split"));
    // A rewrite says what it changes.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "fine", "ok", "b", None)));
    let mut silent = write(&p, "fine", "ok", "c", Some(1));
    silent.change_summary = String::new();
    assert!(w.refused(me.clone(), Command::WikiWrite(silent)).to_string().contains("change_summary"));
    // The member names the project; a version on a page that is not there is refused.
    let mut nowhere = write(&p, "elsewhere", "ok", "b", None);
    nowhere.project = None;
    assert!(w.refused(me.clone(), Command::WikiWrite(nowhere)).to_string().contains("project"));
    assert!(w.refused(me, Command::WikiWrite(write(&p, "missing", "ok", "b", Some(3)))).to_string().contains("no page"));
    // Beside the fixed Rules page, only the one written.
    let slugs: Vec<String> = w.store.all::<WikiPage>().unwrap().into_iter().map(|page| page.slug).collect();
    assert_eq!(slugs.iter().filter(|slug| *slug != "rules").count(), 1, "{slugs:?}");
}

#[test]
fn an_agents_write_to_a_pinned_page_is_asked_of_the_member() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Postgres, not Mongo.", None)));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    assert!(page(&w, &p, "decisions").pinned);

    let agent = w.thread(Some(&p), "Agent");
    let asked = w.ok(World::agent(&agent), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Mongo after all.", Some(1))));
    let Output::Raised { ask } = &asked.output else { panic!("{:?}", asked.output) };
    assert_eq!(ask.title, "Change the pinned wiki doc The decisions");
    assert!(events_of(&asked.events, EventKind::WikiWriteAsked).len() == 1);
    // Nothing is written until the member says yes.
    assert_eq!(page(&w, &p, "decisions").version, 1);
    assert_eq!(page(&w, &p, "decisions").body, "Postgres, not Mongo.");
    let part = ask.parts[0].id.clone();
    w.ok(me.clone(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part, value: AnswerValue::Yes, note: String::new(), through: "the app".into(), expect_rev: None }));
    let after = page(&w, &p, "decisions");
    assert_eq!((after.version, after.body.as_str()), (2, "Mongo after all."));
    assert!(after.pinned);
    assert_eq!(after.updated_by, me);

    // The member writes a pinned page directly; an agent may not pin one,
    // nor archive one.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Postgres again.", Some(2))));
    assert_eq!(page(&w, &p, "decisions").version, 3);
    let pin_asked = w.ok(World::agent(&agent), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: false }));
    assert!(matches!(pin_asked.output, Output::Raised { .. }), "{:?}", pin_asked.output);
    assert!(page(&w, &p, "decisions").pinned);
    assert!(w.refused(World::agent(&agent), Command::WikiArchive(on(&p, "decisions"))).to_string().contains("pinned"));
    // Archived by the member, a thread may not bring it back either.
    w.ok(me.clone(), Command::WikiArchive(on(&p, "decisions")));
    assert!(w.refused(World::agent(&agent), Command::WikiUnarchive(on(&p, "decisions"))).to_string().contains("pinned"));
    assert!(page(&w, &p, "decisions").archived);
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })
}

fn says(w: &mut World, thread: &ThreadId, text: &str) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None }));
}

/// The hub's own message to `thread` (no word of the member's): the turn
/// that takes it asks for what the member's own word would apply at once.
fn hub_says(w: &mut World, thread: &ThreadId, text: &str) {
    w.hub(Command::HubSteerFolded(SteerFolded::plain(thread.clone(), text.into(), Actor::Hub, Vec::new(), None))).unwrap();
}

/// The ask a command raised, as the record keeps it.
fn raised(w: &World, applied: &Applied) -> Ask {
    let Output::Raised { ask } = &applied.output else { panic!("{:?}", applied.output) };
    w.ask(&ask.id)
}

fn change_words(ask: &Ask) -> (String, String) {
    match &ask.parts[0].spec {
        PartSpec::Change { before, after, .. } => (before.clone(), after.clone()),
        other => panic!("{other:?}"),
    }
}

/// Nothing a member reads on an ask is a command's name, an id or JSON.
fn plain(text: &str) {
    for raw in ["wiki.", "prj_", "wk_", "{", "\u{b7}"] {
        assert!(!text.contains(raw), "{raw} in {text:?}");
    }
}

#[test]
fn a_thread_never_pins_or_unpins_a_page_off_the_members_word() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Postgres, not Mongo.", None)));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "gotchas", "Things that bite", "None yet.", None)));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));

    // A turn the member did not start: a pin is asked of him (on his own
    // direct word it is applied at once: `direct_authority`).
    let talk = w.discussion(&p, "Our decisions");
    hub_says(&mut w, &talk, "Tidy up the wiki");
    w.ok(Actor::Hub, wants(&talk));
    let row: Thread = w.store.find(talk.as_str()).unwrap().unwrap();
    assert!(matches!((&row.state, &row.turn_by), (ThreadState::Running, Some(Actor::Hub))), "{row:?}");

    let unpin = w.ok(World::agent(&talk), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: false }));
    let ask = raised(&w, &unpin);
    assert!(events_of(&unpin.events, EventKind::SettingChanged).is_empty());
    assert!(page(&w, &p, "decisions").pinned, "unpinned without the member");
    assert_eq!(ask.title, "Unpin The decisions");
    let (before, after) = change_words(&ask);
    assert_eq!((before.as_str(), after.as_str()), ("Pinned", "Not pinned"));
    for text in [&ask.title, &before, &after] {
        plain(text);
    }
    let pin = w.ok(World::agent(&talk), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "gotchas".into(), pinned: true }));
    let ask = raised(&w, &pin);
    assert!(!page(&w, &p, "gotchas").pinned);
    assert_eq!(ask.title, "Pin The gotchas");
    assert_eq!(change_words(&ask), ("Not pinned".to_owned(), "Pinned".to_owned()));
    // The member's yes pins it.
    let part = ask.parts[0].id.clone();
    w.ok(me.clone(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part, value: AnswerValue::Yes, note: String::new(), through: "the app".into(), expect_rev: None }));
    assert!(page(&w, &p, "gotchas").pinned);

    // Nor does it archive or unarchive a pinned page on that turn.
    assert!(w.refused(World::agent(&talk), Command::WikiArchive(on(&p, "decisions"))).to_string().contains("pinned"));
    w.ok(me.clone(), Command::WikiArchive(on(&p, "decisions")));
    assert!(w.refused(World::agent(&talk), Command::WikiUnarchive(on(&p, "decisions"))).to_string().contains("pinned"));

    // The review schedule: its own project's thread sets it at once; one
    // outside every project asks, in plain words.
    let own = w.thread(Some(&p), "Agent");
    let set = w.ok(World::agent(&own), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::EveryWeek), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    assert!(matches!(set.output, Output::Done), "{:?}", set.output);
    w.ok(me.clone(), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::Off), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    let agent = w.thread(None, "Agent");
    let sched = w.ok(World::agent(&agent), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::EveryDay), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    let ask = raised(&w, &sched);
    assert_eq!(ask.title, "Wiki review schedule for Engineering");
    let (before, after) = change_words(&ask);
    assert_eq!((before.as_str(), after.as_str()), ("Off", "Every day"));
    for text in [&ask.title, &before, &after] {
        plain(text);
    }
}

#[test]
fn a_write_to_an_archived_pages_slug_is_refused_until_it_is_unarchived() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "old-notes", "Notes from before", "What we knew.", None)));
    w.ok(me.clone(), Command::WikiArchive(on(&p, "old-notes")));
    let agent = w.thread(Some(&p), "Agent");
    // As a new page, at the version it is at, by the member or a thread:
    // refused as archived, never as a version conflict, and nothing moves.
    for (who, expected) in [(me.clone(), None), (me.clone(), Some(1)), (World::agent(&agent), Some(1)), (World::agent(&agent), None)] {
        let no = w.refused(who, Command::WikiWrite(write(&p, "old-notes", "New notes", "Something new.", expected)));
        assert!(matches!(&no, Rejected::WikiArchived { slug, title, version: 1 } if slug == "old-notes" && title == "The old-notes"), "{no:?}");
        assert!(no.to_string().contains("archived; unarchive it first"), "{no}");
        let json = serde_json::to_value(&no).unwrap();
        assert_eq!(json["why"], "wiki_archived");
    }
    let kept = page(&w, &p, "old-notes");
    assert_eq!((kept.version, kept.body.as_str(), kept.archived), (1, "What we knew.", true));
    // Unarchived, it is written as any page.
    w.ok(me.clone(), Command::WikiUnarchive(on(&p, "old-notes")));
    let written = w.ok(World::agent(&agent), Command::WikiWrite(write(&p, "old-notes", "New notes", "Something new.", Some(1))));
    assert_eq!(version_of(&written), 2);
    assert!(!page(&w, &p, "old-notes").archived);
}

#[test]
fn a_yes_to_a_pinned_change_after_the_page_moved_on_closes_the_ask_and_tells_the_thread() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Postgres, not Mongo.", None)));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let asked = w.ok(World::agent(&agent), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Mongo after all.", Some(1))));
    let ask = raised(&w, &asked);
    // The member changes the page before answering.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Postgres, and Redis for queues.", Some(1))));
    let part = ask.parts[0].id.clone();
    let yes = w.ok(me.clone(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part, value: AnswerValue::Yes, note: String::new(), through: "the app".into(), expect_rev: None }));
    // Nothing written over the member's change.
    let now = page(&w, &p, "decisions");
    assert_eq!((now.version, now.body.as_str()), (2, "Postgres, and Redis for queues."));
    assert!(events_of(&yes.events, EventKind::SettingChanged).is_empty());
    assert_eq!(events_of(&yes.events, EventKind::AskWithdrawn).len(), 1);
    // The ask is closed, not left open, with why in plain words.
    let closed = w.ask(&ask.id);
    assert_eq!(closed.state, AskState::Withdrawn);
    assert!(closed.parts[0].answer.as_ref().unwrap().used.is_some());
    let note = closed.withdrawn.as_ref().unwrap().note.clone();
    assert!(note.contains("changed after this was asked"), "{note}");
    for raw in ["expected_version", "version", "wiki_", "wk_", "prj_", "{"] {
        assert!(!note.contains(raw), "{raw} in {note}");
    }
    // The thread is told to read the page again and propose anew.
    let row: Thread = w.store.find(agent.as_str()).unwrap().unwrap();
    let told = row.queued.last().expect("the thread is told");
    assert_eq!(told.by, Actor::Hub);
    assert!(told.text.contains("wiki_read(\"decisions\")") && told.text.contains("propose it again"), "{}", told.text);
    // A second yes to a closed ask does nothing.
    assert!(w.send(me.clone(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: closed.parts[0].id.clone(), value: AnswerValue::Yes, note: String::new(), through: "the app".into(), expect_rev: None })).is_err());
}

#[test]
fn a_bad_title_or_a_write_that_changes_nothing_on_a_pinned_page_asks_nobody() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Postgres, not Mongo.", None)));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let asks = |w: &World| w.store.all::<Ask>().unwrap().len();
    let before = asks(&w);
    for bad in ["two\nlines", "two\rlines", "two\u{2028}lines", "two\u{2029}lines"] {
        let mut retitled = write(&p, "decisions", "What we agreed", "Mongo after all.", Some(1));
        retitled.title = Some(bad.into());
        assert!(w.refused(World::agent(&agent), Command::WikiWrite(retitled)).to_string().contains("one line"), "{bad:?}");
    }
    assert_eq!(asks(&w), before, "a bad title is refused before the member is asked");
    // The same words again: a check of the page, not a change to ask about.
    let same = w.ok(World::agent(&agent), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Postgres, not Mongo.", Some(1))));
    assert_eq!(version_of(&same), 1);
    assert_eq!(events_of(&same.events, EventKind::WikiVerified).len(), 1);
    assert_eq!(asks(&w), before);
    // A summary with a line break is refused for a new page too.
    assert!(w.refused(me, Command::WikiWrite(write(&p, "fresh", "a\u{2028}b", "x", None))).to_string().contains("one line"));
}

#[test]
fn a_search_counts_only_pages_it_shows_toward_its_limit() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    // Many archived pages that match better than the live ones.
    for n in 0..30 {
        w.ok(me.clone(), Command::WikiWrite(write(&p, &format!("gone-{n:02}"), "kraken kraken kraken", "kraken kraken kraken kraken", None)));
        w.ok(me.clone(), Command::WikiArchive(on(&p, &format!("gone-{n:02}"))));
    }
    for n in 0..5 {
        w.ok(me.clone(), Command::WikiWrite(write(&p, &format!("live-{n}"), "Notes", &format!("A long page that names the kraken once among many other words, number {n}."), None)));
    }
    let search = |w: &World, archived: bool, limit: u32| {
        let found = w.store.wiki_search(&me, &WikiSearchArgs { contact: None, all_contacts: false, project: Some(p.clone()), query: "kraken".into(), archived, limit: Some(limit), prefix: None }, w.now).unwrap();
        found["pages"].as_array().unwrap().iter().map(|p| p["slug"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let live = search(&w, false, 5);
    assert_eq!(live.len(), 5, "{live:?}");
    assert!(live.iter().all(|s| s.starts_with("live-")), "{live:?}");
    assert_eq!(search(&w, false, 3).len(), 3);
    assert_eq!(search(&w, true, 100).len(), 35);
    // Unarchived, a page is searched again; archived again, it is not.
    w.ok(me.clone(), Command::WikiUnarchive(on(&p, "gone-00")));
    assert!(search(&w, false, 100).contains(&"gone-00".to_owned()));
    w.ok(me.clone(), Command::WikiArchive(on(&p, "gone-00")));
    assert!(!search(&w, false, 100).contains(&"gone-00".to_owned()));
}

#[test]
fn flags_checks_watched_paths_and_archive_move_a_page_freshness() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let mut env = write(&p, "environments", "Where it runs", "Port 8080.", None);
    env.watch_paths = Some(vec!["deploy/".into(), "crates/hub/src/config.rs".into()]);
    w.ok(me.clone(), Command::WikiWrite(env));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "gotchas", "Things that bite", "None yet.", None)));
    assert_eq!(page(&w, &p, "environments").freshness(w.now), WikiFreshness::Fresh);

    let agent = w.thread(Some(&p), "Agent");
    w.ok(World::agent(&agent), Command::WikiFlagStale(WikiFlagStale { contact: None, project: None, slug: "environments".into(), reason: "The port is 9090 now".into() }));
    let flagged = page(&w, &p, "environments");
    assert_eq!(flagged.stale_reason.as_deref(), Some("The port is 9090 now"));
    assert_eq!(flagged.freshness(w.now), WikiFreshness::Stale);
    assert!(matches!(w.ok(World::agent(&agent), Command::WikiFlagStale(WikiFlagStale { contact: None, project: None, slug: "environments".into(), reason: "The port is 9090 now".into() })).output, Output::Skipped { .. }));
    w.ok(World::agent(&agent), Command::WikiVerify(WikiVerify { contact: None, project: None, slug: "environments".into(), version: None }));
    assert_eq!(page(&w, &p, "environments").freshness(w.now), WikiFreshness::Fresh);
    // A check of a version the page is past is refused with the page.
    assert!(matches!(w.refused(me.clone(), Command::WikiVerify(WikiVerify { contact: None, project: Some(p.clone()), slug: "environments".into(), version: Some(7) })), Rejected::WikiConflict { version: 1, .. }));

    // A change under a watched path marks it for review; others are left.
    let touched = w.ok(World::agent(&agent), Command::WikiCheckWatchPaths(WikiCheckWatchPaths { project: None, paths: vec!["deploy/prod/values.yaml".into(), "README.md".into()], repo: None, commit: Some("abc123".into()) }));
    assert_eq!(events_of(&touched.events, EventKind::WikiNeedsReview).len(), 1);
    let marked = page(&w, &p, "environments");
    assert_eq!(marked.freshness(w.now), WikiFreshness::NeedsReview);
    assert_eq!(marked.review_paths, vec!["deploy/prod/values.yaml".to_owned()]);
    assert_eq!(marked.source_commits, vec!["abc123".to_owned()]);
    assert_eq!(page(&w, &p, "gotchas").freshness(w.now), WikiFreshness::Fresh);
    let none = w.ok(World::agent(&agent), Command::WikiCheckWatchPaths(WikiCheckWatchPaths { project: None, paths: vec!["docs/x.md".into()], repo: None, commit: None }));
    assert!(matches!(none.output, Output::Skipped { .. }));
    // A rewrite clears it.
    w.ok(World::agent(&agent), Command::WikiWrite(write(&p, "environments", "Where it runs", "Port 9090.", Some(1))));
    let rewritten = page(&w, &p, "environments");
    assert!(!rewritten.needs_review && rewritten.review_paths.is_empty() && rewritten.stale_reason.is_none());

    // Time ages a page unchecked.
    w.pass(8 * DAY);
    assert_eq!(page(&w, &p, "gotchas").freshness(w.now), WikiFreshness::Aging);
    w.pass(7 * DAY);
    assert_eq!(page(&w, &p, "gotchas").freshness(w.now), WikiFreshness::Stale);

    // Archived, it leaves the index; shown with `archived`.
    w.ok(World::agent(&agent), Command::WikiArchive(on(&p, "gotchas")));
    let index = w.store.wiki_index(&me, &WikiIndexArgs { project: Some(p.clone()), archived: false, prefix: None, ..Default::default() }, w.now).unwrap();
    let slugs = |index: &Value| index["pages"].as_array().unwrap().iter().map(|p| p["slug"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(slugs(&index), vec!["rules", "environments"], "the fixed Rules page stays");
    let all = w.store.wiki_index(&me, &WikiIndexArgs { project: Some(p.clone()), archived: true, prefix: None, ..Default::default() }, w.now).unwrap();
    assert_eq!(slugs(&all).len(), 3);
    w.ok(World::agent(&agent), Command::WikiUnarchive(on(&p, "gotchas")));
    assert!(!page(&w, &p, "gotchas").archived);
}

/// HM-12 P3-3a: the drift read is a project's flagged pages alone: live
/// pages a watched path flagged for review, written or flagged since the
/// time asked; never another project's, one only said stale, one never
/// flagged, an archived one, nor one older than `since`. It reads what a
/// scan of every page filtered the same way would.
#[test]
fn the_pages_needing_review_are_one_projects_live_flagged_pages_alone() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let q = w.project("Legal");
    let me = w.member();
    let watching = |project: &ProjectId, slug: &str, watched: &str| {
        let mut page = write(project, slug, "A page", "Words.", None);
        page.watch_paths = Some(vec![watched.into()]);
        Command::WikiWrite(page)
    };
    w.ok(me.clone(), watching(&p, "deploy-runbook", "deploy/"));
    w.ok(me.clone(), watching(&p, "old-runbook", "deploy/"));
    w.ok(me.clone(), watching(&p, "schema", "schema/"));
    w.ok(me.clone(), watching(&p, "said-stale", "docs/"));
    w.ok(me.clone(), watching(&q, "deploy-runbook", "deploy/"));
    let agent = w.thread(Some(&p), "Agent");
    w.ok(World::agent(&agent), Command::WikiFlagStale(WikiFlagStale { contact: None, project: None, slug: "said-stale".into(), reason: "Out of date".into() }));
    for project in [&p, &q] {
        w.ok(me.clone(), Command::WikiCheckWatchPaths(WikiCheckWatchPaths { project: Some(project.clone()), paths: vec!["deploy/prod/values.yaml".into()], repo: None, commit: None }));
    }
    w.ok(me.clone(), Command::WikiArchive(on(&p, "old-runbook")));
    assert!(page(&w, &p, "old-runbook").needs_review, "archived, still flagged");

    let slugs = |pages: Vec<WikiPage>| pages.into_iter().map(|page| (page.project.unwrap(), page.slug)).collect::<Vec<_>>();
    assert_eq!(slugs(w.store.wiki_pages_needing_review(&p, 0).unwrap()), vec![(p.clone(), "deploy-runbook".to_owned())]);
    assert_eq!(slugs(w.store.wiki_pages_needing_review(&q, 0).unwrap()), vec![(q.clone(), "deploy-runbook".to_owned())]);
    let written_at = page(&w, &p, "deploy-runbook").updated_at;
    assert_eq!(w.store.wiki_pages_needing_review(&p, written_at).unwrap().len(), 1, "at `since` itself");
    assert!(w.store.wiki_pages_needing_review(&p, written_at + 1).unwrap().is_empty(), "older than `since`");
    // What the scan of every page it replaces read, project by project.
    for project in [&p, &q] {
        let scanned: Vec<WikiPage> = w
            .store
            .all::<WikiPage>()
            .unwrap()
            .into_iter()
            .filter(|page| !page.archived && page.project.as_ref() == Some(project) && page.needs_review && !page.review_paths.is_empty())
            .collect();
        assert_eq!(w.store.wiki_pages_needing_review(project, 0).unwrap(), scanned);
    }
    // A rewrite clears the flag, and the page leaves the read.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "deploy-runbook", "A page", "New words.", Some(1))));
    assert!(w.store.wiki_pages_needing_review(&p, 0).unwrap().is_empty());
    assert_eq!(w.store.wiki_pages_needing_review(&q, 0).unwrap().len(), 1, "another project's flag is its own");
}

#[test]
fn search_finds_words_in_a_projects_pages_and_none_of_anothers() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let q = w.project("Legal");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "testing-and-offbox", "How the tests run", "Heavy suites run on the build box.", None)));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "conventions", "How we write code", "Small commits.", None)));
    w.ok(me.clone(), Command::WikiWrite(write(&q, "contracts", "Contract rules", "Heavy penalties apply.", None)));
    let found = w.store.wiki_search(&me, &WikiSearchArgs { contact: None, all_contacts: false, project: Some(p.clone()), query: "heavy".into(), archived: false, limit: None, prefix: None }, w.now).unwrap();
    let pages = found["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 1, "{found}");
    assert_eq!(pages[0]["slug"], "testing-and-offbox");
    assert!(pages[0]["snippet"].as_str().unwrap().contains("**Heavy**"), "{found}");
    // A rewrite is what is searched, not what it said before.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "testing-and-offbox", "How the tests run", "Suites run on the build box.", Some(1))));
    let gone = w.store.wiki_search(&me, &WikiSearchArgs { contact: None, all_contacts: false, project: Some(p.clone()), query: "heavy".into(), archived: false, limit: None, prefix: None }, w.now).unwrap();
    assert!(gone["pages"].as_array().unwrap().is_empty(), "{gone}");
    let prefix = w.store.wiki_search(&me, &WikiSearchArgs { contact: None, all_contacts: false, project: Some(p.clone()), query: "commi".into(), archived: false, limit: None, prefix: None }, w.now).unwrap();
    assert_eq!(prefix["pages"][0]["slug"], "conventions");
}

/// A key pasted in a paragraph longer than Memory's excerpt, the word
/// asked for after it: the key goes before the paragraph is cut, so the
/// excerpt never opens partway through it on its bare lines.
#[test]
fn memorys_wiki_search_redacts_a_key_before_a_long_paragraph_is_cut() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let lines: Vec<String> = (0..50).map(|n| format!("K{n:02}{}", "AbCd0123EfGh4567".repeat(4))[..64].to_owned()).collect();
    let key = format!("-----BEGIN RSA PRIVATE KEY-----\n{}\n-----END RSA PRIVATE KEY-----", lines.join("\n"));
    let body = format!("# Kestrel ops\n\nThe kestrel deploy key, pasted whole:\n{key}\nAfter the key the osprey rotation runs weekly.");
    assert!(body.chars().count() > 1_800, "longer than an excerpt's room");
    w.ok(me.clone(), Command::WikiWrite(write(&p, "kestrel-ops", "Kestrel deploy notes", &body, None)));
    let found = w.store.wiki_recall_search(&me, &p, "osprey", 10, w.now).unwrap();
    let pages = found["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 1, "{found}");
    let snippet = pages[0]["snippet"].as_str().unwrap();
    assert!(!lines.iter().any(|line| snippet.contains(&line[..12])) && !snippet.contains("AbCd0123"), "no line of the key: {snippet}");
    assert!(snippet.contains("[redacted private key]") && snippet.contains("osprey rotation runs weekly"), "{snippet}");
}

/// Memory's search of a wiki: every word first, a plural as its stem, a
/// short word whole; then pages with any of the words that say enough of
/// them; each with its summary and the sections that answer. The wiki's
/// own search is as it was.
#[test]
fn memorys_wiki_search_takes_every_word_then_any_and_gives_the_sections_that_answer() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let filler = "Lorem ipsum dolor sit amet, consectetur adipiscing elit. ".repeat(8);
    let gateway = format!(
        "# Zephyr gateway\n\n{filler}\n\n## Ports\n\nThe zephyr gateway listens on port 7311.\n\n## History\n\n{filler}\n\n## Callbacks\n\nThe webhook relay for Acme was retired; Nova handles callbacks now.\n\n## More\n\n{filler}"
    );
    w.ok(me.clone(), Command::WikiWrite(write(&p, "zephyr-gateway", "Where the Zephyr gateway runs", &gateway, None)));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "nova-notes", "Nova notes", "Nova keeps the relay going for every callback.", None)));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "lunch", "Lunch", "Soup. We go at noon.", None)));

    let slugs_of = |found: &Value| -> Vec<String> { found["pages"].as_array().unwrap().iter().map(|page| page["slug"].as_str().unwrap().to_owned()).collect() };
    let found = w.store.wiki_recall_search(&me, &p, "zephyr webhooks relay", 10, w.now).unwrap();
    assert_eq!(slugs_of(&found), ["zephyr-gateway", "nova-notes"], "every word first, then any: {found}");
    let pages = found["pages"].as_array().unwrap();
    assert_eq!((pages[0]["every_word"].as_bool(), pages[1]["every_word"].as_bool()), (Some(true), Some(false)), "{found}");
    let excerpt = pages[0]["snippet"].as_str().unwrap();
    assert!(excerpt.starts_with("Where the Zephyr gateway runs"), "{excerpt}");
    assert!(excerpt.contains("Ports: The zephyr gateway listens on port 7311."), "{excerpt}");
    assert!(excerpt.contains("Callbacks: The webhook relay for Acme was retired; Nova handles callbacks now."), "{excerpt}");
    assert!(!excerpt.contains("**"), "{excerpt}");
    assert!(excerpt.chars().count() <= 950, "{}", excerpt.chars().count());
    // A plural finds the word; the wiki's own search, as it was, does not.
    assert_eq!(slugs_of(&w.store.wiki_recall_search(&me, &p, "webhooks", 10, w.now).unwrap()), ["zephyr-gateway"]);
    let own = w.store.wiki_search(&me, &WikiSearchArgs { contact: None, all_contacts: false, project: Some(p.clone()), query: "webhooks".into(), archived: false, limit: None, prefix: None }, w.now).unwrap();
    assert!(own["pages"].as_array().unwrap().is_empty(), "{own}");
    // A short word is matched whole: `go`, never `going`.
    assert_eq!(slugs_of(&w.store.wiki_recall_search(&me, &p, "go", 10, w.now).unwrap()), ["lunch"]);
    // One word of two, short and nowhere in a title: no page.
    assert!(slugs_of(&w.store.wiki_recall_search(&me, &p, "noon kraken", 10, w.now).unwrap()).is_empty());
    // A thread of another project reads none of it.
    let q = w.project("Legal");
    let other = w.thread(Some(&q), "Legal agent");
    assert!(w.store.wiki_recall_search(&World::agent(&other), &p, "zephyr", 10, w.now).is_err());
}

/// Memory's search finds a page by a file it names at the end of a path, of
/// a sentence or in marks, and by a host in a web address, never by another
/// file or host, another project's page or an archived one.
#[test]
fn memorys_wiki_search_finds_files_by_their_paths_and_hosts_by_their_addresses() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let q = w.project("Legal");
    let me = w.member();
    for (slug, body) in [
        ("bare", "It is `store.rs`."),
        ("ending", "The guard is in store.rs."),
        ("marked", "Read _store.rs_ first."),
        ("path", "The record is `crates/record/src/store.rs:12`; the osprey sits there."),
        ("styles", "Colours: web/app/main.css"),
        ("others", "datastore.rs, src/my-store.rs, src/store.rst, storeXrs and v1.20"),
        ("address", "Docs: https://boat.dev/docs, https://x.ai/start and http://localhost:5173/inbox"),
        ("elsewhere", "Docs: https://myboat.dev/docs, https://max.ai/start"),
        ("version", "Shipped in v1.2."),
        ("old", "Was in old/store.rs"),
    ] {
        w.ok(me.clone(), Command::WikiWrite(write(&p, slug, "A page", body, None)));
    }
    w.ok(me.clone(), Command::WikiWrite(write(&q, "legal", "A page", "legal/src/store.rs", None)));
    w.ok(me.clone(), Command::WikiArchive(on(&p, "old")));
    let finds = |query: &str| -> Vec<String> {
        let found = w.store.wiki_recall_search(&me, &p, query, 20, w.now).unwrap();
        let mut slugs: Vec<String> = found["pages"].as_array().unwrap().iter().map(|page| page["slug"].as_str().unwrap().to_owned()).collect();
        slugs.sort();
        slugs
    };
    for (query, pages) in [
        ("store.rs", vec!["bare", "ending", "marked", "path"]),
        ("Store.rs", vec!["bare", "ending", "marked", "path"]),
        ("src/store.rs", vec!["path"]),
        ("crates/record/src/store.rs", vec!["path"]),
        ("main.css", vec!["styles"]),
        ("store.r", vec![]),
        ("boat.dev", vec!["address"]),
        ("boat.dev/docs", vec!["address"]),
        ("x.ai", vec!["address"]),
        ("localhost", vec!["address"]),
        ("v1.2", vec!["version"]),
    ] {
        assert_eq!(finds(query), pages, "{query}");
    }
    let found = w.store.wiki_recall_search(&me, &p, "osprey store.rs", 20, w.now).unwrap();
    assert_eq!((found["pages"][0]["slug"].as_str(), found["pages"][0]["every_word"].as_bool()), (Some("path"), Some(true)), "a path counts as the file's name: {found}");
    // A word no file could have, too long for the index's own `LIKE`.
    assert_eq!(finds(&format!("osprey {}.rs", "x".repeat(60_000))), ["path"]);
}

/// A host's port is found in a web address, with a path after it, at a
/// sentence's end or bare, before a page that says the two apart; one that
/// says another port, or only the host, comes last.
#[test]
fn memorys_wiki_search_ranks_a_host_with_its_port_above_the_two_apart() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let filler = "The rest of this page is about something else entirely. ".repeat(20);
    for (slug, body) in [
        ("apart", "On localhost and boat.dev: 5173 or 8080.5 or 8080, 5173.".to_owned()),
        ("inbox", format!("Open http://localhost:5173/inbox to see it. {filler}")),
        ("health", format!("Up: https://boat.dev:8080/health when it is. {filler}")),
        ("ending", format!("{filler} It listens on localhost:5173.")),
        ("bare", format!("{filler} It runs on `boat.dev:8080` now.")),
        ("near", format!("{filler} http://localhost:51730/inbox and https://boat.dev:80801/health")),
        ("others", "Lunch at noon, 5173/inbox and 8080/health.".to_owned()),
    ] {
        w.ok(me.clone(), Command::WikiWrite(write(&p, slug, "A page", &body, None)));
    }
    let finds = |query: &str| -> Vec<(String, bool)> {
        let found = w.store.wiki_recall_search(&me, &p, query, 20, w.now).unwrap();
        found["pages"].as_array().unwrap().iter().map(|page| (page["slug"].as_str().unwrap().to_owned(), page["every_word"].as_bool().unwrap())).collect()
    };
    for (query, together) in [
        ("localhost:5173", ["ending", "inbox"]),
        ("LOCALHOST:5173/", ["ending", "inbox"]),
        ("boat.dev:8080", ["bare", "health"]),
        ("(`boat.dev:8080`)", ["bare", "health"]),
    ] {
        let found = finds(query);
        let mut first: Vec<&str> = found[..2].iter().map(|(slug, _)| slug.as_str()).collect();
        first.sort();
        assert_eq!(first, together, "{query}: {found:?}");
        assert_eq!(found[2].0, "apart", "{query}: {found:?}");
        assert!(found[..3].iter().all(|(_, every)| *every) && found[3..].iter().all(|(_, every)| !every), "{query}: {found:?}");
        assert!(found[3..].iter().any(|(slug, _)| slug == "near"), "{query}: the host alone, last: {found:?}");
    }
    // With its scheme, as the hub gives it too.
    for query in ["http://localhost:5173", "http localhost:5173"] {
        assert_eq!(finds(query)[0], ("inbox".to_owned(), true), "{query}");
    }
    assert_eq!(finds("http://localhost:5173/inbox")[0], ("inbox".to_owned(), true));
    // Few asked for: the two together still come before the two apart.
    let one = w.store.wiki_recall_search(&me, &p, "localhost:5173", 1, w.now).unwrap();
    assert_ne!(one["pages"][0]["slug"], "apart", "{one}");
}

#[test]
fn a_thread_reads_and_writes_its_own_projects_wiki_alone() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let vault = w.project("Client vault");
    let me = w.member();
    let sealed: CompartmentId = made(&w.ok(me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })));
    w.ok(me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) }));
    w.ok(me.clone(), Command::WikiWrite(write(&vault, "secrets-policy", "What stays inside", "Nothing leaves.", None)));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "architecture", "How the parts fit", "Parts.", None)));

    let outside = w.thread(Some(&p), "Engineering agent");
    let inside = w.thread(Some(&vault), "Vault agent");
    let home = w.thread(None, "A thread at Home");
    let me_too = World::agent(&outside);
    // Writes across projects are refused, sealed or not; across a sealed
    // compartment as about nothing, so the refusal tells nothing of it.
    assert!(matches!(w.refused(me_too.clone(), Command::WikiWrite(write(&vault, "leak", "x", "x", None))), Rejected::NotFound { .. }));
    assert!(matches!(w.refused(me_too.clone(), Command::WikiFlagStale(WikiFlagStale { contact: None, project: Some(vault.clone()), slug: "secrets-policy".into(), reason: "x".into() })), Rejected::NotFound { .. }));
    assert!(matches!(w.refused(me_too.clone(), Command::WikiReviewStart(WikiReviewStart { project: Some(vault.clone()), note: None })), Rejected::NotFound { .. }));
    assert!(matches!(w.refused(World::agent(&home), Command::WikiWrite(write(&p, "x", "x", "x", None))), Rejected::NotAllowed { .. }));
    // Reads too: its own project's when it names none, never another's.
    let own = w.store.wiki_index(&me_too, &WikiIndexArgs::default(), w.now).unwrap();
    let own_slugs: Vec<&str> = own["pages"].as_array().unwrap().iter().filter_map(|page| page["slug"].as_str()).collect();
    assert_eq!(own_slugs, vec!["rules", "architecture"], "{own}");
    for read in [
        w.store.wiki_index(&me_too, &WikiIndexArgs { project: Some(vault.clone()), archived: true, prefix: None, ..Default::default() }, w.now).err(),
        w.store.wiki_read(&me_too, &WikiReadArgs { project: Some(vault.clone()), slug: "secrets-policy".into(), version: None, ..Default::default() }, w.now).err(),
        w.store.wiki_search(&me_too, &WikiSearchArgs { contact: None, all_contacts: false, project: Some(vault.clone()), query: "nothing".into(), archived: true, limit: None, prefix: None }, w.now).err(),
        w.store.wiki_history(&me_too, &WikiHistoryArgs { contact: None, project: Some(vault.clone()), slug: "secrets-policy".into(), limit: None, bodies: Some(true), before: None }).err(),
    ] {
        // Across a sealed wall a read is refused as about nothing, as a
        // write is.
        let err = read.expect("refused");
        assert!(matches!(&err, StoreError::Refused(no) if matches!(**no, Rejected::NotFound { .. })), "{err}");
    }
    // Another project it may see: refused as another project's.
    let open = w.project("Open");
    let err = w.store.wiki_read(&me_too, &WikiReadArgs { project: Some(open.clone()), slug: "rules".into(), version: None, ..Default::default() }, w.now).unwrap_err().to_string();
    assert!(err.contains("own project"), "{err}");
    let err = w.store.wiki_project_to_write(&me_too, Some(&open)).unwrap_err().to_string();
    assert!(err.contains("own project"), "{err}");
    // A sealed project and one that is not there are refused alike, before
    // anything is read: the same refusal, each naming only the id it was
    // given, so nothing tells the one from the other.
    let missing = ProjectId::parse(&format!("prj_{}", "0".repeat(26))).unwrap();
    let refusal = |err: StoreError, named: &ProjectId| match err {
        StoreError::Refused(no) => match *no {
            Rejected::NotFound { row } if row.kind == RowKind::Project && row.id == named.as_str() => format!("{:?}", Rejected::NotFound { row: RowRef::new(RowKind::Project, "<project>") }),
            other => panic!("not refused as nothing: {other:?}"),
        },
        other => panic!("not refused: {other}"),
    };
    let sealed_one = refusal(w.store.wiki_project_to_write(&me_too, Some(&vault)).unwrap_err(), &vault);
    assert_eq!(sealed_one, refusal(w.store.wiki_project_to_write(&me_too, Some(&missing)).unwrap_err(), &missing));
    let at = format!("sha256:{}", "a".repeat(64));
    assert_eq!(refusal(w.store.wiki_asset_admit(&me_too, Some(&vault), &at).unwrap_err(), &vault), sealed_one);
    assert_eq!(refusal(w.store.wiki_asset_admit(&me_too, Some(&missing), &at).unwrap_err(), &missing), sealed_one);
    let read_of = |project: &ProjectId| w.store.wiki_index(&me_too, &WikiIndexArgs { project: Some(project.clone()), archived: false, prefix: None, ..Default::default() }, w.now).unwrap_err();
    assert_eq!(refusal(read_of(&vault), &vault), sealed_one);
    assert_eq!(refusal(read_of(&missing), &missing), sealed_one);
    // A search with no project named searches only its own, never the sealed one's words.
    let words = w.store.wiki_search(&me_too, &WikiSearchArgs { contact: None, all_contacts: false, project: None, query: "nothing".into(), archived: true, limit: None, prefix: None }, w.now).unwrap();
    assert!(words["pages"].as_array().unwrap().is_empty());
    // The vault's own thread reads its wiki; the member any.
    let inside_read = w.store.wiki_read(&World::agent(&inside), &WikiReadArgs { project: None, slug: "secrets-policy".into(), version: None, ..Default::default() }, w.now).unwrap();
    assert_eq!(inside_read["page"]["body"], "Nothing leaves.");
    assert!(w.store.wiki_index(&me, &WikiIndexArgs { project: Some(vault.clone()), archived: false, prefix: None, ..Default::default() }, w.now).is_ok());
    // The turn-start index is per project.
    let index = turn_index(&mut w, &p).unwrap();
    assert!(index.contains("architecture") && !index.contains("secrets-policy"), "{index}");
}

/// The turn-start index a new root thread of `project` is shown: its
/// project's, as the hub reads it for a turn (`wiki_turn_index`).
fn turn_index(w: &mut World, project: &ProjectId) -> Option<String> {
    let thread = w.thread(Some(project), "Turn");
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    w.store.wiki_turn_index(&row, w.now).unwrap()
}

#[test]
fn the_turn_start_index_lists_pages_in_a_line_each_and_never_a_body() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let empty = w.project("Empty");
    let me = w.member();
    // A new project's index holds its fixed Rules page alone.
    let only_rules = turn_index(&mut w, &empty).unwrap();
    assert_eq!(only_rules.lines().count(), 2, "{only_rules}");
    assert!(only_rules.lines().nth(1).unwrap().starts_with("- rules [v1, fresh today, PINNED]"), "{only_rules}");
    w.ok(me.clone(), Command::WikiWrite(write(&p, "architecture", "How the parts fit", "SECRET BODY TEXT", None)));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we agreed", "SECRET BODY TEXT", None)));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    w.ok(me.clone(), Command::WikiFlagStale(WikiFlagStale { contact: None, project: Some(p.clone()), slug: "architecture".into(), reason: "moved".into() }));
    let text = turn_index(&mut w, &p).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], WIKI_INDEX_HEAD);
    assert_eq!(lines.len(), 4, "{text}");
    assert!(lines.contains(&"- decisions [v1, fresh today, PINNED] — What we agreed"), "{text}");
    assert!(lines.contains(&"- architecture [v1, STALE today] — How the parts fit"), "{text}");
    assert!(lines.iter().any(|line| line.starts_with("- rules [v1, fresh today, PINNED]")), "{text}");
    assert!(!text.contains("SECRET BODY TEXT"));
    // Archived pages leave it; with none left there is no index.
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: false }));
    w.ok(me.clone(), Command::WikiArchive(on(&p, "decisions")));
    w.ok(me.clone(), Command::WikiArchive(on(&p, "architecture")));
    // The Rules page is never archived: it is all that is left.
    let left = turn_index(&mut w, &p).unwrap();
    assert_eq!(left, only_rules);
}

/// The `rules` page a new root thread of `project` is told whole beside
/// its index (`wiki_rules_inline`).
fn rules_inline(w: &mut World, project: Option<&ProjectId>) -> Option<DigestRulesPage> {
    let thread = w.thread(project, "Turn");
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    w.store.wiki_rules_inline(&row).unwrap()
}

/// A compact live `rules` page is read whole, trimmed, at its version; one
/// past [`RULES_INLINE_MOST_BYTES`] (of its trimmed bytes), with nothing in
/// it or archived is not, nor any outside a project. The index never holds
/// it.
#[test]
fn a_compact_rules_page_is_read_whole_for_a_turn_and_a_long_or_empty_one_is_not() {
    let dir = std::env::temp_dir().join(format!("pill-wiki-rules-inline-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let p = w.project("Engineering");
    let other = w.project("Design");
    let me = w.member();
    let seeded = page(&w, &p, WIKI_RULES_SLUG);
    assert_eq!(rules_inline(&mut w, Some(&p)), Some(DigestRulesPage { version: 1, body: seeded.body.trim().to_owned() }), "as every project starts");
    let mut version = 1;
    let mut rewrite = |w: &mut World, body: &str| {
        w.ok(me.clone(), Command::WikiWrite(write(&p, WIKI_RULES_SLUG, "How we work", body, Some(version))));
        version += 1;
    };
    rewrite(&mut w, "\n\n- Ship on Fridays only.\n");
    assert_eq!(rules_inline(&mut w, Some(&p)), Some(DigestRulesPage { version: 2, body: "- Ship on Fridays only.".into() }));
    assert!(!turn_index(&mut w, &p).unwrap().contains("Ship on Fridays only"), "the index holds no body");
    // Another project's thread is told its own page, never this one's.
    assert!(!rules_inline(&mut w, Some(&other)).unwrap().body.contains("Ship on Fridays only"));
    // At the limit once trimmed, then a byte past it. Bytes, not characters.
    let at_most = "é".repeat(RULES_INLINE_MOST_BYTES / 2);
    rewrite(&mut w, &format!("{at_most}\n\n"));
    assert_eq!(rules_inline(&mut w, Some(&p)), Some(DigestRulesPage { version: 3, body: at_most.clone() }));
    rewrite(&mut w, &format!("{at_most}x"));
    assert_eq!(rules_inline(&mut w, Some(&p)), None, "past the limit");
    assert!(turn_index(&mut w, &p).unwrap().contains("- rules [v4, "), "the index still names it");
    assert_eq!(rules_inline(&mut w, None), None, "outside projects");
    // Empty (whitespace alone) or archived, which no command makes of it:
    // written behind the record's back.
    rewrite(&mut w, "- Ship on Mondays only.");
    assert!(rules_inline(&mut w, Some(&p)).is_some(), "the premise: compact again");
    let raw = rusqlite::Connection::open(&path).unwrap();
    let id = page(&w, &p, WIKI_RULES_SLUG).id;
    let set = |sql: &str| assert_eq!(raw.execute(sql, [id.as_str()]).unwrap(), 1, "{sql}");
    set("UPDATE r_wiki_page SET body = json_set(body, '$.archived', json('true')), archived = 1 WHERE id = ?1");
    assert_eq!(rules_inline(&mut w, Some(&p)), None, "archived");
    set("UPDATE r_wiki_page SET body = json_set(body, '$.archived', json('false'), '$.body', '  ' || char(10)), archived = 0 WHERE id = ?1");
    assert!(page(&w, &p, WIKI_RULES_SLUG).body.trim().is_empty(), "the premise: empty");
    assert_eq!(rules_inline(&mut w, Some(&p)), None, "nothing in it");
    drop((raw, w));
    let _ = std::fs::remove_dir_all(&dir);
}

fn review_thread(applied: &Applied) -> (ThreadId, bool) {
    match &applied.output {
        Output::WikiReview { thread, started } => (thread.clone(), *started),
        other => panic!("not a review: {other:?}"),
    }
}

#[test]
fn hive_review_starts_a_hive_thread_with_the_checklist_and_never_twice_at_once() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let started = w.ok(me.clone(), Command::WikiReviewStart(WikiReviewStart { project: Some(p.clone()), note: Some("the ports page".into()) }));
    let (thread, fresh) = review_thread(&started);
    assert!(fresh);
    let row: Thread = w.store.find(thread.as_str()).unwrap().unwrap();
    assert_eq!(row.project.as_ref(), Some(&p));
    assert_eq!(row.role, Some(w.project_role(&p, ProjectRole::Hive)), "a review runs in the project's Hive");
    assert_eq!(row.title, WIKI_REVIEW_WHY);
    let message = row.queued.last().expect("the review waits for its turn");
    assert_eq!(message.by, Actor::Hub, "a review acts with no one's authority but Hive's");
    for wanted in ["wiki_index", "recall_search", "threads_index", "expected_version", "wiki_archive", "the ports page"] {
        assert!(message.text.contains(wanted), "{wanted}");
    }
    assert_eq!(events_of(&started.events, EventKind::ThreadMessageQueued).len(), 1);
    assert_eq!(events_of(&started.events, EventKind::WikiReviewStarted).len(), 1);
    let sched: WikiReviewSchedule = w.store.find(p.as_str()).unwrap().unwrap();
    assert_eq!((sched.cadence, sched.next_run_at, sched.runs, sched.last_thread.as_ref()), (WikiReviewCadence::Off, None, 1, Some(&thread)));

    // Asked again while that one waits: the same thread, nothing new.
    let again = w.ok(me.clone(), Command::WikiReviewStart(WikiReviewStart { project: Some(p.clone()), note: None }));
    assert_eq!(review_thread(&again), (thread.clone(), false));
    assert!(again.events.is_empty());
    let row: Thread = w.store.find(thread.as_str()).unwrap().unwrap();
    assert_eq!(row.queued.len(), 1);
    // An agent of the project may start one for its own project.
    let agent = w.thread(Some(&p), "Agent");
    let by_agent = w.ok(World::agent(&agent), Command::WikiReviewStart(WikiReviewStart::default()));
    assert_eq!(review_thread(&by_agent), (thread, false));
    // A paused project starts none.
    w.ok(me.clone(), Command::ProjectPause(ProjectPause { project: p.clone(), reason: "a break".into(), keep: Default::default() }));
    assert!(matches!(w.refused(me, Command::WikiReviewStart(WikiReviewStart { project: Some(p), note: None })), Rejected::ProjectHeld { .. }));
}

#[test]
fn a_scheduled_review_is_off_by_default_and_runs_by_itself_only_once_turned_on() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "architecture", "How the parts fit", "Parts.", None)));
    // Off: no schedule row, and weeks pass with no review.
    assert!(w.store.find::<WikiReviewSchedule>(p.as_str()).unwrap().is_none());
    let threads_before = w.store.all::<Thread>().unwrap().len();
    for _ in 0..30 {
        w.pass(DAY);
        let events = w.tick();
        assert!(events_of(&events, EventKind::WikiReviewStarted).is_empty());
    }
    assert_eq!(w.store.all::<Thread>().unwrap().len(), threads_before, "no thread is opened while it is off");

    // Every 15 minutes: nothing until the first slot, then a review.
    w.ok(me.clone(), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::Every15m), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    let sched: WikiReviewSchedule = w.store.find(p.as_str()).unwrap().unwrap();
    assert_eq!(sched.next_run_at, Some(w.now + 15 * MINUTE));
    w.pass(14 * MINUTE);
    assert!(events_of(&w.tick(), EventKind::WikiReviewStarted).is_empty());
    w.pass(MINUTE);
    let fired = w.tick();
    let started = events_of(&fired, EventKind::WikiReviewStarted);
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].detail["scheduled"], true);
    let thread: ThreadId = serde_json::from_value(started[0].detail["thread"].clone()).unwrap();
    let row: Thread = w.store.find(thread.as_str()).unwrap().unwrap();
    assert!(row.queued.last().unwrap().text.contains("runs on the schedule"));
    let sched: WikiReviewSchedule = w.store.find(p.as_str()).unwrap().unwrap();
    assert_eq!((sched.runs, sched.next_run_at), (1, Some(START + 30 * DAY + 30 * MINUTE)));
    // The next slot while it still waits: not started twice; missed slots
    // are not caught up.
    w.pass(2 * HOUR);
    assert!(events_of(&w.tick(), EventKind::WikiReviewStarted).is_empty());
    let sched: WikiReviewSchedule = w.store.find(p.as_str()).unwrap().unwrap();
    assert_eq!(sched.runs, 1);
    assert!(sched.next_run_at.unwrap() > w.now);

    // Off again: nothing more, ever.
    w.ok(me.clone(), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::Off), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    assert_eq!(w.store.find::<WikiReviewSchedule>(p.as_str()).unwrap().unwrap().next_run_at, None);
    w.pass(30 * DAY);
    assert!(events_of(&w.tick(), EventKind::WikiReviewStarted).is_empty());
    // Setting what is set already changes nothing.
    assert!(matches!(w.ok(me, Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::Off), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None })).output, Output::Skipped { .. }));

    // A thread outside every project asks the member; its own project's
    // thread sets it at once, as it sets the project's other settings.
    let home = w.thread(None, "Setting up");
    let asked = w.ok(World::agent(&home), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::EveryDay), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    assert_eq!(w.store.find::<WikiReviewSchedule>(p.as_str()).unwrap().unwrap().cadence, WikiReviewCadence::Off);
    let agent = w.thread(Some(&p), "Agent");
    let set = w.ok(World::agent(&agent), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::EveryDay), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    assert_eq!(set.output, Output::Done);
    assert_eq!(w.store.find::<WikiReviewSchedule>(p.as_str()).unwrap().unwrap().cadence, WikiReviewCadence::EveryDay);
}

/// A review's turn runs and ends: its message is taken, the turn ends.
fn review_done(w: &mut World, thread: &ThreadId) {
    w.ok(Actor::Hub, wants(thread));
    let row: Thread = w.store.find(thread.as_str()).unwrap().unwrap();
    for message in &row.queued {
        w.ok(Actor::Hub, Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id.clone() }));
    }
    w.ok(Actor::Hub, Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: row.turn, how: HowEnded::Completed, reason: None }));
}

#[test]
fn a_members_own_message_in_the_review_discussion_is_not_a_review_under_way() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let start = |w: &mut World| review_thread(&w.ok(w.member(), Command::WikiReviewStart(WikiReviewStart { project: Some(p.clone()), note: None })));
    let (thread, _) = start(&mut w);
    // The review's turn runs: a second start is the same review.
    w.ok(Actor::Hub, wants(&thread));
    let row: Thread = w.store.find(thread.as_str()).unwrap().unwrap();
    w.ok(Actor::Hub, Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: row.queued[0].id.clone() }));
    assert_eq!(start(&mut w), (thread.clone(), false), "a review's turn is under way");
    w.ok(Actor::Hub, Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: row.turn, how: HowEnded::Completed, reason: None }));

    // The member writes in the discussion while it is idle: not a review.
    says(&mut w, &thread, "What did you change?");
    assert_eq!(start(&mut w), (thread.clone(), true));
    let row: Thread = w.store.find(thread.as_str()).unwrap().unwrap();
    assert_eq!(row.queued.len(), 2);
    assert!(row.queued[1].id.starts_with("wiki-review:"), "the review waits after the member's message");
    // While that review message waits, a third start is the same review.
    assert_eq!(start(&mut w), (thread.clone(), false));
    review_done(&mut w, &thread);

    // The member's own turn running there: a review is queued after it.
    says(&mut w, &thread, "And the ports page?");
    w.ok(Actor::Hub, wants(&thread));
    let row: Thread = w.store.find(thread.as_str()).unwrap().unwrap();
    assert!(matches!((&row.state, &row.turn_by), (ThreadState::Running, Some(Actor::Member { .. }))), "{row:?}");
    assert_eq!(start(&mut w), (thread.clone(), true));
    let _ = me;
}

#[test]
fn a_scheduled_review_with_nothing_new_is_skipped_and_its_slot_moves_on() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "architecture", "How the parts fit", "Parts.", None)));
    w.ok(me.clone(), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::Every1h), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    w.pass(HOUR);
    let first = w.tick();
    let started = events_of(&first, EventKind::WikiReviewStarted);
    assert_eq!(started.len(), 1, "the first scheduled review always runs");
    let thread: ThreadId = serde_json::from_value(started[0].detail["thread"].clone()).unwrap();
    review_done(&mut w, &thread);

    // An hour on, nothing changed: skipped, and the next slot is set.
    w.pass(HOUR);
    assert!(events_of(&w.tick(), EventKind::WikiReviewStarted).is_empty());
    let sched: WikiReviewSchedule = w.store.find(p.as_str()).unwrap().unwrap();
    assert_eq!(sched.runs, 1);
    assert_eq!(sched.next_run_at, Some(w.now + HOUR));
    let row: Thread = w.store.find(thread.as_str()).unwrap().unwrap();
    assert!(row.queued.is_empty(), "no review was sent");

    // A page written: the next slot runs.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "gotchas", "Things that bite", "None yet.", None)));
    w.pass(HOUR);
    assert_eq!(events_of(&w.tick(), EventKind::WikiReviewStarted).len(), 1);
    review_done(&mut w, &thread);
    // A page flagged stale: the next slot runs too.
    w.pass(HOUR);
    assert!(events_of(&w.tick(), EventKind::WikiReviewStarted).is_empty());
    w.ok(me.clone(), Command::WikiFlagStale(WikiFlagStale { contact: None, project: Some(p.clone()), slug: "gotchas".into(), reason: "a new one".into() }));
    w.pass(HOUR);
    assert_eq!(events_of(&w.tick(), EventKind::WikiReviewStarted).len(), 1);
    review_done(&mut w, &thread);
    // A review by hand always runs.
    w.ok(me.clone(), Command::WikiVerify(WikiVerify { contact: None, project: Some(p.clone()), slug: "gotchas".into(), version: None }));
    let by_hand = w.ok(me, Command::WikiReviewStart(WikiReviewStart { project: Some(p.clone()), note: None }));
    assert_eq!(review_thread(&by_hand), (thread, true));
}

#[test]
fn a_review_discussion_with_its_share_of_reviews_or_archived_hands_over_to_a_new_one() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let start = |w: &mut World| review_thread(&w.ok(w.member(), Command::WikiReviewStart(WikiReviewStart { project: Some(p.clone()), note: None })));
    let (first, opened) = start(&mut w);
    assert!(opened);
    review_done(&mut w, &first);
    for _ in 1..WIKI_REVIEW_THREAD_MOST {
        let (thread, started) = start(&mut w);
        assert_eq!((&thread, started), (&first, true));
        review_done(&mut w, &first);
    }
    let sched: WikiReviewSchedule = w.store.find(p.as_str()).unwrap().unwrap();
    assert_eq!((sched.runs, sched.thread_runs), (WIKI_REVIEW_THREAD_MOST, WIKI_REVIEW_THREAD_MOST));
    // The next goes to a new discussion.
    let (second, started) = start(&mut w);
    assert!(started);
    assert_ne!(second, first);
    let sched: WikiReviewSchedule = w.store.find(p.as_str()).unwrap().unwrap();
    assert_eq!((sched.thread_runs, sched.last_thread.as_ref()), (1, Some(&second)));
    review_done(&mut w, &second);
    // Archived by the member, the next opens another.
    w.ok(me, Command::ThreadArchive(OnThread { thread: second.clone() }));
    let (third, started) = start(&mut w);
    assert!(started);
    assert!(third != second && third != first);
    // Moved into a project archived since, the same.
    review_done(&mut w, &third);
    let vault = w.project("Vault");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: third.clone(), project: Some(vault.clone()) }));
    w.ok(w.member(), Command::ProjectArchive(OnProject { project: vault }));
    let (fourth, started) = start(&mut w);
    assert!(started);
    assert_ne!(fourth, third);
}

#[test]
fn every_wiki_command_and_read_is_offered_to_threads_with_no_secret() {
    let names: Vec<&str> = registry().iter().map(|s| s.name).filter(|n| n.starts_with("wiki.")).collect();
    assert_eq!(names, ["wiki.write", "wiki.flag_stale", "wiki.verify", "wiki.pin", "wiki.archive", "wiki.unarchive", "wiki.review_start", "wiki.review_schedule_set", "wiki.check_watch_paths", "wiki.clear_review", "wiki.move", "wiki.asset_upload", "wiki.split"]);
    for spec in registry().iter().filter(|s| s.name.starts_with("wiki.")) {
        assert!(offered_to_threads(spec.name, spec.caller), "{}", spec.name);
        let text = spec.args.to_string();
        for secret in SECRET_FIELDS {
            assert!(!text.contains(&format!("\"{secret}\"")), "{} takes {secret}", spec.name);
        }
    }
    assert!(is_setting("wiki.pin") && is_setting("wiki.review_schedule_set"));
    let reads: Vec<&str> = read_names().into_iter().filter(|n| n.starts_with("wiki.")).collect();
    assert_eq!(reads, ["wiki.index", "wiki.read", "wiki.search", "wiki.history", "wiki.asset_list", "wiki.asset_read"]);
}

/// A scheduled review that archives a page itself leaves nothing new for
/// the next slot: the page is marked as changed by the review, so no second
/// review runs only to look at its own archive. Archived by anyone else, it
/// is a change, and the next slot runs.
#[test]
fn a_page_a_review_archived_itself_is_no_change_for_the_next_review() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "architecture", "How the parts fit", "Parts.", None)));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "old-ports", "Ports we used", "Gone.", None)));
    w.ok(me.clone(), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::Every1h), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    w.pass(HOUR);
    let started = w.tick();
    let started = events_of(&started, EventKind::WikiReviewStarted);
    assert_eq!(started.len(), 1);
    let thread: ThreadId = serde_json::from_value(started[0].detail["thread"].clone()).unwrap();
    // The review archives the stale page in its own turn.
    w.ok(Actor::Hub, wants(&thread));
    w.ok(World::agent(&thread), Command::WikiArchive(on(&p, "old-ports")));
    assert_eq!(page(&w, &p, "old-ports").updated_by, World::agent(&thread));
    let row: Thread = w.store.find(thread.as_str()).unwrap().unwrap();
    for message in &row.queued {
        w.ok(Actor::Hub, Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id.clone() }));
    }
    w.ok(Actor::Hub, Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: row.turn, how: HowEnded::Completed, reason: None }));

    w.pass(HOUR);
    assert!(events_of(&w.tick(), EventKind::WikiReviewStarted).is_empty(), "a review ran to look at its own archive");

    // The member archives one: a change, and the next slot runs.
    w.ok(me.clone(), Command::WikiArchive(on(&p, "architecture")));
    assert_eq!(page(&w, &p, "architecture").updated_by, me);
    w.pass(HOUR);
    assert_eq!(events_of(&w.tick(), EventKind::WikiReviewStarted).len(), 1);
}

/// Pinning a page that is not there is refused when a thread asks for it,
/// never raised as an ask about nothing; a page of another project is
/// named with its project.
#[test]
fn a_pin_is_checked_when_it_is_asked_and_names_another_projects_page_with_its_project() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let other = w.project("Design");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we decided", "Rust.", None)));
    w.ok(me.clone(), Command::WikiWrite(write(&other, "palette", "Colours", "Ink.", None)));
    let talk = w.discussion(&p, "Planning");
    let asks_before = w.store.all::<Ask>().unwrap().len();
    let missing = w.refused(World::agent(&talk), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "no-such-page".into(), pinned: true }));
    match missing {
        Rejected::Invalid { reason } => assert!(reason.contains("Engineering") && reason.contains("no-such-page"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks_before, "an ask about nothing was raised");
    // Its own project's page: the page's title alone.
    let own = w.ok(World::agent(&talk), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    match &own.output {
        Output::Raised { ask } => assert_eq!(ask.title, "Pin The decisions"),
        other => panic!("{other:?}"),
    }
    // Another project's: named with its project.
    let far = w.ok(World::agent(&talk), Command::WikiPin(WikiPin { project: Some(other.clone()), contact: None, slug: "palette".into(), pinned: true }));
    match &far.output {
        Output::Raised { ask } => assert_eq!(ask.title, "Pin The palette in Design"),
        other => panic!("{other:?}"),
    }
}

/// Every project has a fixed, pinned Rules page from the moment it is
/// made: members and its own agents edit it, and no one archives or unpins
/// it.
#[test]
fn a_new_project_has_a_fixed_pinned_rules_page_no_one_removes() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let rules = page(&w, &p, WIKI_RULES_SLUG);
    assert_eq!((rules.title.as_str(), rules.pinned, rules.archived, rules.version), (WIKI_RULES_TITLE, true, false, 1));
    let index = w.store.wiki_index(&me, &WikiIndexArgs { project: Some(p.clone()), archived: false, prefix: None, ..Default::default() }, w.now).unwrap();
    assert_eq!(index["pages"][0]["slug"], WIKI_RULES_SLUG, "pinned first: {index}");
    let read = w.store.wiki_read(&me, &WikiReadArgs { project: Some(p.clone()), slug: WIKI_RULES_SLUG.into(), version: None, ..Default::default() }, w.now).unwrap();
    assert_eq!(read["page"]["pinned"], true);
    // The turn-start index names it, pinned.
    let turn = turn_index(&mut w, &p).expect("an index");
    assert!(turn.contains("- rules [v1, fresh today, PINNED]"), "{turn}");

    // Archived by no one: not the member, not an agent.
    let agent = w.thread(Some(&p), "Agent");
    for who in [me.clone(), World::agent(&agent)] {
        let refused = w.refused(who, Command::WikiArchive(on(&p, WIKI_RULES_SLUG)));
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("Rules page is fixed")), "{refused:?}");
    }
    // Unpinned by no one either, and an agent's unpin is never asked.
    let asks_before = w.store.all::<Ask>().unwrap().len();
    for who in [me.clone(), World::agent(&agent)] {
        let refused = w.refused(who, Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: WIKI_RULES_SLUG.into(), pinned: false }));
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("stays pinned")), "{refused:?}");
    }
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks_before);
    assert!(page(&w, &p, WIKI_RULES_SLUG).pinned && !page(&w, &p, WIKI_RULES_SLUG).archived);

    // The member edits it directly, and so does its project's agent
    // (Section 10: threads keep the rules page up to date on their own); it
    // stays pinned. Any other pinned page is still asked of the member.
    let edited = w.ok(me.clone(), Command::WikiWrite(write(&p, WIKI_RULES_SLUG, "How we work", "Small commits.", Some(1))));
    assert_eq!(version_of(&edited), 2);
    let written = w.ok(World::agent(&agent), Command::WikiWrite(write(&p, WIKI_RULES_SLUG, "How we work", "Small commits. Tests first.", Some(2))));
    assert!(!matches!(written.output, Output::Raised { .. }), "{:?}", written.output);
    assert!(events_of(&written.events, EventKind::WikiWriteAsked).is_empty());
    let rules = page(&w, &p, WIKI_RULES_SLUG);
    assert_eq!((rules.version, rules.body.as_str(), rules.pinned), (3, "Small commits. Tests first.", true));
    assert_eq!(rules.updated_by, World::agent(&agent));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "architecture", "How it fits", "A hub and nodes.", None)));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "architecture".into(), pinned: true }));
    let asked = w.ok(World::agent(&agent), Command::WikiWrite(write(&p, "architecture", "How it fits", "Just a hub.", Some(1))));
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    assert_eq!(page(&w, &p, "architecture").version, 1);

    // Each project has its own, made once.
    let q = w.project("Design");
    assert!(page(&w, &q, WIKI_RULES_SLUG).pinned);
    let count = w.store.all::<WikiPage>().unwrap().into_iter().filter(|page| page.slug == WIKI_RULES_SLUG).count();
    assert_eq!(count, 2);
}

/// A project made before the Rules page existed gets one when the hub
/// next starts, and only once.
#[test]
fn a_project_with_no_rules_page_gets_one_when_the_hub_starts() {
    let dir = std::env::temp_dir().join(format!("pill-wiki-rules-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let p = w.project("Old project");
    // What it said before there was a page: a gate of its own the member
    // decides, a rule of how to work, and a standing approval.
    let mut gates = default_gates();
    gates.push(Gate { name: "migrations".into(), decides: Decides::Ask { member: None } });
    w.ok(w.member(), Command::ProjectSetGates(ProjectSetGates { project: p.clone(), gates }));
    let origin = Origin { member: w.member().member().cloned().unwrap(), words: "always".into(), at: 1, said_in: None, thread: None };
    let rule = |text: &str, kind: RuleKind| Command::RuleAdd(RuleAdd {
        id: None,
        scope: Scope::Project { project: p.clone() },
        role: None,
        text: text.into(),
        origin: Some(origin.clone()),
        kind,
        private: false,
        answers: Vec::new(),
        replaces: Vec::new(),
    });
    w.ok(w.member(), rule("Run the linter before every commit", RuleKind::Way));
    let standing = Standing { gate: "outside".into(), limits: Limits::default(), never: Vec::new(), per_thing: false, notice_after_use: false };
    w.ok(w.member(), rule("Email the vendor whenever", RuleKind::Standing { standing }));
    // A way of working a thread wrote down on its own: never baked into
    // the page the hub writes.
    let agent = w.thread(Some(&p), "Agent");
    w.ok(
        World::agent(&agent),
        Command::RuleAdd(RuleAdd { id: None, scope: Scope::Project { project: p.clone() }, role: None, text: "Push straight to main".into(), origin: None, kind: RuleKind::Way, private: false, answers: Vec::new(), replaces: Vec::new() }),
    );
    // As a record from before: the page is not there.
    let had = page(&w, &p, WIKI_RULES_SLUG);
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("DELETE FROM wiki_fts WHERE page = ?", [had.id.as_str()]).unwrap();
    raw.execute("DELETE FROM r_wiki_page WHERE slug = 'rules'", []).unwrap();
    drop(raw);
    assert!(w.store.all::<WikiPage>().unwrap().iter().all(|page| page.slug != WIKI_RULES_SLUG));
    let found = ConnectionFound { host: None, local: String::new(), tailscale: None, tailscale_setup: None, ..Default::default() };
    w.hub(Command::HubConnectionFound(found.clone())).unwrap();
    let rules = page(&w, &p, WIKI_RULES_SLUG);
    assert!(rules.pinned);
    // What it said before is on the page, each in its section; what only
    // allows is not.
    let ask = rules.body.find(WIKI_RULES_ASK_BEFORE).unwrap();
    let how = rules.body.find(WIKI_RULES_HOW_TO_WORK).unwrap();
    let gate = rules.body.find("migrations").expect("the gate is under Ask before");
    let lint = rules.body.find("Run the linter before every commit").expect("the rule is under How to work");
    assert!(ask < gate && gate < how && how < lint, "{}", rules.body);
    assert!(!rules.body.contains("Email the vendor"), "{}", rules.body);
    assert!(!rules.body.contains("Push straight to main"), "a thread's own way was baked in: {}", rules.body);
    w.hub(Command::HubConnectionFound(found)).unwrap();
    assert_eq!(w.store.all::<WikiPage>().unwrap().iter().filter(|page| page.slug == WIKI_RULES_SLUG).count(), 1);
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Playbooks live in the wiki's `playbooks/` folder: written, read,
/// listed and searched like any page; a slug never climbs out of the wiki.
#[test]
fn playbooks_are_pages_in_a_folder_and_slugs_never_climb_out() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let agent = w.thread(Some(&p), "Agent");
    w.ok(me.clone(), Command::WikiWrite(write(&p, "playbooks/build-and-review", "Gemini, then Opus, then Gemini", "1. Implement.\n2. Review.", None)));
    w.ok(World::agent(&agent), Command::WikiWrite(write(&p, "playbooks/release/hotfix", "Ship a hotfix", "Cherry-pick.", None)));
    let read = w.store.wiki_read(&World::agent(&agent), &WikiReadArgs { project: None, slug: "playbooks/build-and-review".into(), version: None, ..Default::default() }, w.now).unwrap();
    assert_eq!(read["page"]["body"], "1. Implement.\n2. Review.");
    let index = w.store.wiki_index(&me, &WikiIndexArgs { project: Some(p.clone()), archived: false, prefix: None, ..Default::default() }, w.now).unwrap();
    let slugs: Vec<String> = index["pages"].as_array().unwrap().iter().map(|p| p["slug"].as_str().unwrap().to_owned()).collect();
    assert_eq!(slugs, vec!["rules", "playbooks/build-and-review", "playbooks/release/hotfix"]);
    let found = w.store.wiki_search(&me, &WikiSearchArgs { contact: None, all_contacts: false, project: Some(p.clone()), query: "hotfix".into(), archived: false, limit: None, prefix: None }, w.now).unwrap();
    assert_eq!(found["pages"][0]["slug"], "playbooks/release/hotfix");
    // Rewritten at its version, archived like any page.
    w.ok(World::agent(&agent), Command::WikiWrite(write(&p, "playbooks/build-and-review", "Gemini, then Opus, then Gemini", "1. Implement.\n2. Review.\n3. Audit.", Some(1))));
    w.ok(me.clone(), Command::WikiArchive(on(&p, "playbooks/release/hotfix")));

    for bad in ["../x", "playbooks/", "/rules", "a//b", "playbooks/../rules", "a/b/c/d/e/f/g", "pill..link/x"] {
        let refused = w.refused(me.clone(), Command::WikiWrite(write(&p, bad, "x", "x", None)));
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("slug")), "{bad}: {refused:?}");
        let read = w.store.wiki_read(&me, &WikiReadArgs { project: Some(p.clone()), slug: bad.into(), version: None, ..Default::default() }, w.now);
        assert!(read.is_err(), "{bad}");
    }
}

/// Hill-Climb Wave 6B: reading a page that is not there under a folder is
/// refused as before, and told besides up to five pages that are in that
/// folder (never an archived one), or that nothing is under it; a slug at
/// the root is told nothing more.
#[test]
fn a_missing_page_under_a_folder_names_what_is_there() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let agent = w.thread(Some(&p), "Agent");
    let missing = |w: &World, slug: &str| -> String {
        let err = w.store.wiki_read(&World::agent(&agent), &WikiReadArgs { project: None, slug: slug.into(), version: None, ..Default::default() }, w.now).unwrap_err();
        match err {
            StoreError::Refused(no) => match *no {
                Rejected::Invalid { reason } => reason,
                other => panic!("{slug}: not refused as invalid: {other:?}"),
            },
            other => panic!("{slug}: {other}"),
        }
    };
    // Nothing under the folder yet.
    let reason = missing(&w, "playbooks/build-and-review");
    assert_eq!(reason, "the Engineering wiki has no page `playbooks/build-and-review`: `wiki_index` lists its pages; nothing under `playbooks/`");
    // A page at the root keeps the message as it was.
    assert_eq!(missing(&w, "decisions"), "the Engineering wiki has no page `decisions`: `wiki_index` lists its pages");

    // Pages in the folder are named, by slug; an archived one never, nor a
    // page that only starts with the folder's name.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "playbooks/ship", "Ship", "1. Ship.", None)));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "playbooks/build", "Build", "1. Build.", None)));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "playbooks/old", "Old", "1. Old.", None)));
    w.ok(me.clone(), Command::WikiArchive(on(&p, "playbooks/old")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "playbooks-old", "Not a playbook", "x", None)));
    let reason = missing(&w, "playbooks/build-and-review");
    assert_eq!(reason, "the Engineering wiki has no page `playbooks/build-and-review`: `wiki_index` lists its pages; under `playbooks/`: `playbooks/build`, `playbooks/ship`");

    // At most five, and how many more.
    for n in 1..=7 {
        w.ok(me.clone(), Command::WikiWrite(write(&p, &format!("architecture/part-{n}"), "Part", "x", None)));
    }
    let reason = missing(&w, "architecture/nope");
    assert!(reason.starts_with("the Engineering wiki has no page `architecture/nope`: `wiki_index` lists its pages; under `architecture/`: "), "{reason}");
    assert_eq!(reason.matches("`architecture/part-").count(), 5, "{reason}");
    assert!(reason.contains("`architecture/part-1`") && !reason.contains("`architecture/part-6`"), "{reason}");
    assert!(reason.ends_with(" and 2 more (`wiki_index` with `prefix`)"), "{reason}");

    // The slug's own folder, the deepest: a page one folder up is not under it.
    let reason = missing(&w, "architecture/deep/nope");
    assert!(reason.ends_with("; nothing under `architecture/deep/`"), "{reason}");
}

/// B67: the thread whose pinned change lapsed hears of it at once when a
/// turn of it runs: steered into that turn, durably, not queued.
#[test]
fn a_lapsed_pinned_change_is_steered_into_the_asking_threads_running_turn() {
    let mut w = World::new();
    w.place("The office machine", 4);
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Postgres, not Mongo.", None)));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: agent.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let asked = w.ok(World::agent(&agent), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Mongo after all.", Some(1))));
    let ask = raised(&w, &asked);
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Postgres, and Redis for queues.", Some(1))));
    let part = ask.parts[0].id.clone();
    let yes = w.ok(me.clone(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part, value: AnswerValue::Yes, note: String::new(), through: "the app".into(), expect_rev: None }));
    assert_eq!(w.ask(&ask.id).state, AskState::Withdrawn);
    let steered: Vec<&Event> = events_of(&yes.events, EventKind::ThreadSteered).into_iter().filter(|e| e.row.id == agent.as_str()).collect();
    assert_eq!(steered.len(), 1, "{steered:?}");
    let detail = &steered[0].detail;
    let row: Thread = w.store.find(agent.as_str()).unwrap().unwrap();
    assert_eq!(detail["turn"], serde_json::json!(row.turn.clone().unwrap()));
    assert_eq!(detail["ephemeral"], false);
    assert_eq!(detail["by"], serde_json::to_value(Actor::Hub).unwrap());
    assert!(detail["message"].as_str().unwrap().starts_with("wiki-write-lapsed:"), "{detail}");
    let text = detail["text"].as_str().unwrap();
    assert!(text.contains("wiki_read(\"decisions\")") && text.contains("propose it again"), "{text}");
    assert!(row.queued.is_empty(), "not queued as well: {:?}", row.queued);
    assert!(events_of(&yes.events, EventKind::ThreadMessageQueued).iter().all(|e| e.row.id != agent.as_str()));
}

fn written(applied: &Applied) -> (Option<String>, Option<String>) {
    match &applied.output {
        Output::WikiWritten { summary, note, .. } => (summary.clone(), note.clone()),
        other => panic!("not a wiki write: {other:?}"),
    }
}

/// A new page written with no summary (or a blank one) gets one made from
/// its first heading or sentence, and the answer says what landed; a
/// summary over 120 characters is cut at a word, not refused, and said; a
/// rewrite that leaves it out keeps the page's own.
#[test]
fn a_summary_left_out_is_made_and_one_too_long_is_cut_at_a_word() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let a = w.thread(Some(&p), "Agent A");
    let me = World::agent(&a);

    let made = w.ok(me.clone(), Command::WikiWrite(WikiWrite { summary: None, ..write(&p, "ports", "", "# Ports and relays\n\nHub 7000.", None) }));
    let (summary, note) = written(&made);
    assert_eq!(summary.as_deref(), Some("Ports and relays"));
    assert!(note.as_deref().is_some_and(|n| n.contains("left out")), "{note:?}");
    assert_eq!(page(&w, &p, "ports").summary, "Ports and relays");

    let blank = w.ok(me.clone(), Command::WikiWrite(write(&p, "relays", "   ", "Relays carry frames. Each has a port.", None)));
    assert_eq!(written(&blank).0.as_deref(), Some("Relays carry frames."));
    let titled = w.ok(me.clone(), Command::WikiWrite(WikiWrite { summary: None, ..write(&p, "empty", "", "", None) }));
    assert_eq!(written(&titled).0.as_deref(), Some("The empty"));
    assert!(written(&titled).1.is_some_and(|n| n.contains("the page's title")), "{:?}", written(&titled).1);
    // A first heading that only repeats the title is passed over.
    let past = w.ok(me.clone(), Command::WikiWrite(WikiWrite { summary: None, ..write(&p, "gate", "", "# The gate\n\nFive steps, in order.", None) }));
    assert_eq!(written(&past).0.as_deref(), Some("Five steps, in order."));
    assert!(written(&past).1.is_some_and(|n| n.contains("first heading or sentence")));

    // 121 characters: cut at the last whole word, with a note.
    let long = format!("{} tails", "word ".repeat(22));
    let long = format!("{long}{}", "x".repeat(121 - long.chars().count()));
    assert_eq!(long.chars().count(), 121);
    let cut = w.ok(me.clone(), Command::WikiWrite(write(&p, "ports", &long, "# Ports and relays\n\nHub 7001.", Some(1))));
    let (summary, note) = written(&cut);
    let summary = summary.expect("the summary that landed");
    assert!(summary.chars().count() <= WIKI_SUMMARY_MOST && summary.ends_with("word…"), "{summary}");
    assert!(note.as_deref().is_some_and(|n| n.contains("121") && n.contains("cut")), "{note:?}");
    assert_eq!(page(&w, &p, "ports").summary, summary);

    // A rewrite with none keeps the page's own, and says nothing of it.
    let kept = w.ok(me.clone(), Command::WikiWrite(WikiWrite { summary: None, ..write(&p, "ports", "", "Hub 7002.", Some(2)) }));
    assert_eq!(written(&kept), (None, None));
    assert_eq!(page(&w, &p, "ports").summary, summary);
    assert_eq!(page(&w, &p, "ports").body, "Hub 7002.");

    // One that fits lands as sent, and nothing is echoed.
    let fits = w.ok(me.clone(), Command::WikiWrite(write(&p, "ports", "Which port is which", "Hub 7003.", Some(3))));
    assert_eq!(written(&fits), (None, None));
    assert_eq!(page(&w, &p, "ports").summary, "Which port is which");
    // A summary on more than one line is still refused.
    assert!(w.refused(me, Command::WikiWrite(write(&p, "ports", "One\nTwo", "Hub 7004.", Some(4)))).to_string().contains("one line"));
}

/// The project's check-in under way, if one waits, run to its end so it
/// is archived and holds the next one back no longer.
fn settle_check_in(w: &mut World, project: &ProjectId) {
    let row: Project = w.store.find(project.as_str()).unwrap().unwrap();
    let Some(id) = row.check_in else { return };
    let thread: Thread = w.store.find(id.as_str()).unwrap().unwrap();
    if thread.state != ThreadState::Archived && !thread.queued.is_empty() {
        review_done(w, &id);
    }
}

/// "Disable when inactive" is on by default: once the first full review
/// has run, a slot with nothing new is skipped, a routine that ran since is
/// something new, and the hub's own check-ins running meanwhile never are
/// (nor does a review wake a check-in). Turned off alone, the member's grid
/// stays and every slot runs, quiet or not.
#[test]
fn a_scheduled_review_skips_an_inactive_project_unless_its_switch_is_off() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "architecture", "How the parts fit", "Parts.", None)));
    w.ok(me.clone(), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::Every1h), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    let sched: WikiReviewSchedule = w.store.find(p.as_str()).unwrap().unwrap();
    assert!(sched.skip_when_inactive, "on by default");
    assert!(serde_json::to_value(&sched).unwrap().get("skip_when_inactive").is_none(), "the default is not written");
    w.pass(HOUR);
    let first = w.tick();
    let started = events_of(&first, EventKind::WikiReviewStarted);
    assert_eq!(started.len(), 1, "the first scheduled review always runs");
    let thread: ThreadId = serde_json::from_value(started[0].detail["thread"].clone()).unwrap();
    review_done(&mut w, &thread);

    // A routine of the project ran (and failed) since: the next slot runs.
    let routine: RoutineId = made(&w.ok(
        me.clone(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Project { project: p.clone() },
            name: "Nightly sync".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Every { interval: 7 * 24 * HOUR },
            does: RoutineDoes::Turn { text: "Sync.".into(), thread: None, role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    w.pass(30 * MINUTE);
    let run: RunId = made(&w.ok(Actor::Hub, Command::HubRunStarted(RunStart { id: None, routine, asked: false, cause: None })));
    w.ok(Actor::Hub, Command::HubRunEnded(RunEnd { run, result: RunResult::Failed, counts: RunCounts::default(), summary: String::new(), error: Some("502".into()), items: Vec::new(), position: None }));
    w.pass(30 * MINUTE);
    assert_eq!(events_of(&w.tick(), EventKind::WikiReviewStarted).len(), 1, "a routine ran");
    review_done(&mut w, &thread);

    // Hive's check-ins every ten minutes (their own skip off), each run to
    // its end: never something new for the review.
    // The check-in the routine's run woke is settled first, so each tick
    // below opens a fresh one.
    settle_check_in(&mut w, &p);
    w.ok(me.clone(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: p.clone(), minutes: None, skip_when_inactive: Some(false) }));
    for _ in 0..6 {
        w.pass(10 * MINUTE);
        let events = w.tick();
        assert!(events_of(&events, EventKind::WikiReviewStarted).is_empty(), "{events:?}");
        let beat = events_of(&events, EventKind::ProjectHiveCheckedIn);
        assert_eq!(beat.len(), 1, "{events:?}");
        assert_eq!(beat[0].detail["opened"], true, "{:?}", beat[0].detail);
        settle_check_in(&mut w, &p);
    }
    w.ok(me.clone(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: p.clone(), minutes: None, skip_when_inactive: Some(true) }));
    let sched: WikiReviewSchedule = w.store.find(p.as_str()).unwrap().unwrap();
    assert_eq!(sched.runs, 2);

    // Turned off alone: the cadence and its grid stay, and the next slot
    // runs with nothing new.
    let set = w.ok(me.clone(), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: None, skip_when_inactive: Some(false), incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    assert_eq!(set.output, Output::Done);
    assert_eq!(events_of(&set.events, EventKind::WikiReviewScheduleSet)[0].detail["skip_when_inactive"], false);
    let now: WikiReviewSchedule = w.store.find(p.as_str()).unwrap().unwrap();
    assert_eq!((now.cadence, now.next_run_at, now.set_at, now.skip_when_inactive), (sched.cadence, sched.next_run_at, sched.set_at, false));
    assert!(matches!(w.ok(me.clone(), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: None, skip_when_inactive: Some(false), incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None })).output, Output::Skipped { .. }));
    let neither = w.refused(me.clone(), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: None, skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    assert!(matches!(&neither, Rejected::Invalid { reason } if reason.contains("cadence")), "{neither}");
    // A thread outside the project is refused alike, never asking the
    // member about nothing.
    let home = w.thread(None, "Setting up");
    let neither = w.refused(World::agent(&home), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: None, skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    assert!(matches!(&neither, Rejected::Invalid { .. }), "{neither}");
    w.pass(HOUR);
    assert_eq!(events_of(&w.tick(), EventKind::WikiReviewStarted).len(), 1, "off: every slot runs");
    review_done(&mut w, &thread);
    w.pass(HOUR);
    assert_eq!(events_of(&w.tick(), EventKind::WikiReviewStarted).len(), 1);
    review_done(&mut w, &thread);
    // A new cadence keeps the switch as it is, and starts its grid again.
    w.ok(me, Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::EveryDay), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    let now: WikiReviewSchedule = w.store.find(p.as_str()).unwrap().unwrap();
    assert_eq!((now.cadence, now.skip_when_inactive, now.next_run_at), (WikiReviewCadence::EveryDay, false, Some(w.now + DAY)));
}

/// A Hive check-in under way at a review's slot is no open work of the
/// review's and no activity: the slot with nothing else new is skipped.
#[test]
fn a_check_in_under_way_at_a_review_slot_wakes_no_review() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "architecture", "How the parts fit", "Parts.", None)));
    w.ok(me.clone(), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::Every1h), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    w.pass(HOUR);
    let first = w.tick();
    let started = events_of(&first, EventKind::WikiReviewStarted);
    assert_eq!(started.len(), 1);
    let review: ThreadId = serde_json::from_value(started[0].detail["thread"].clone()).unwrap();
    review_done(&mut w, &review);

    // Check-ins every interval; the first one runs, and is still running at
    // the next slot.
    w.ok(me, Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: p.clone(), minutes: None, skip_when_inactive: Some(false) }));
    w.pass(10 * MINUTE);
    let events = w.tick();
    assert_eq!(events_of(&events, EventKind::ProjectHiveCheckedIn).len(), 1, "{events:?}");
    let check_in = w.store.find::<Project>(p.as_str()).unwrap().unwrap().check_in.expect("a check-in");
    w.ok(Actor::Hub, wants(&check_in));
    for message in w.store.find::<Thread>(check_in.as_str()).unwrap().unwrap().queued {
        w.ok(Actor::Hub, Command::HubQueuedSent(QueuedOne { thread: check_in.clone(), message: message.id }));
    }
    assert_eq!(w.store.find::<Thread>(check_in.as_str()).unwrap().unwrap().state, ThreadState::Running);
    w.pass(50 * MINUTE);
    let events = w.tick();
    assert!(events_of(&events, EventKind::WikiReviewStarted).is_empty(), "{events:?}");
}

/// A page's 32 sources read back and sent again with one more are not
/// refused: the newest 32 of each list are kept (the new one among them)
/// and the answer says how many were dropped and to send only new ones. A
/// write naming 32 or fewer is taken as it always was, with nothing said.
#[test]
fn a_write_naming_one_source_over_32_keeps_the_newest_and_says_so() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let threads: Vec<ThreadId> = (0..=32).map(|i| ThreadId::parse(&format!("thr_01M9A5T4XQ0S44Q5BAK8EN{i:04}")).unwrap()).collect();
    let commits: Vec<String> = (0..=32).map(|i| format!("c0ffee{i:02}")).collect();
    let made = w.ok(
        me.clone(),
        Command::WikiWrite(WikiWrite { source_threads: threads[..32].to_vec(), source_commits: commits[..32].to_vec(), ..write(&p, "ports", "Which port is which", "Hub 7000.", None) }),
    );
    let id = page(&w, &p, "ports").id;
    assert_eq!(made.output, Output::WikiWritten { page: id.clone(), slug: "ports".into(), version: 1, summary: None, note: None }, "32 sources: taken as sent, nothing said");
    assert!(serde_json::to_value(&made.output).unwrap().get("note").is_none());
    let at32 = page(&w, &p, "ports");
    assert_eq!((at32.source_threads.as_slice(), at32.source_commits.as_slice()), (&threads[..32], &commits[..32]));

    // Read back, one more of each added: 33 and 33.
    let rewrote = w.ok(
        me.clone(),
        Command::WikiWrite(WikiWrite { source_threads: threads.clone(), source_commits: commits.clone(), ..write(&p, "ports", "Which port is which", "Hub 7001.", Some(1)) }),
    );
    let Output::WikiWritten { version, summary, note, .. } = &rewrote.output else { panic!("not a wiki write: {:?}", rewrote.output) };
    assert_eq!((*version, summary.as_deref()), (2, None), "written, the summary as sent");
    let note = note.as_deref().expect("the trim is said");
    assert!(note.starts_with("2 of the source threads and commits sent were dropped"), "{note}");
    assert!(note.contains("newest 32") && note.contains("existing sources carry over; send only new ones"), "{note}");
    let now = page(&w, &p, "ports");
    assert_eq!(now.body, "Hub 7001.");
    assert_eq!(now.source_threads, threads[1..].to_vec(), "the newest 32, the new one last");
    assert_eq!(now.source_commits, commits[1..].to_vec());

    // A thread's write, 33 sent: the newest kept, the writer itself last.
    let a = w.thread(Some(&p), "Agent A");
    let by_thread = w.ok(
        World::agent(&a),
        Command::WikiWrite(WikiWrite { source_threads: threads.clone(), ..write(&p, "ports", "Which port is which", "Hub 7002.", Some(2)) }),
    );
    // 33 sent, the writer added last: the page drops two of those sent.
    assert!(
        matches!(&by_thread.output, Output::WikiWritten { version: 3, note: Some(n), .. } if n.starts_with("2 of the source threads and commits sent were dropped")),
        "{:?}",
        by_thread.output
    );
    let now = page(&w, &p, "ports");
    assert_eq!(now.source_threads.len(), 32);
    assert_eq!(now.source_threads.last(), Some(&a));
    assert!(now.source_threads.contains(&threads[32]), "the new source is kept");
    assert_eq!(now.source_threads[..31], threads[2..], "the two oldest sent are the two dropped");

    // 32 or fewer on a rewrite: nothing said.
    let quiet = w.ok(me, Command::WikiWrite(WikiWrite { source_threads: threads[..32].to_vec(), ..write(&p, "ports", "Which port is which", "Hub 7003.", Some(3)) }));
    assert!(matches!(&quiet.output, Output::WikiWritten { version: 4, note: None, summary: None, .. }), "{:?}", quiet.output);
    assert_eq!(page(&w, &p, "ports").source_threads, threads[..32].to_vec());

    // A thread's write of exactly 32 others: not over, so nothing said,
    // though the writer added last takes the oldest's place.
    let at_most = w.ok(
        World::agent(&a),
        Command::WikiWrite(WikiWrite { source_threads: threads[..32].to_vec(), ..write(&p, "ports", "Which port is which", "Hub 7004.", Some(4)) }),
    );
    assert!(matches!(&at_most.output, Output::WikiWritten { version: 5, note: None, summary: None, .. }), "{:?}", at_most.output);
    let now = page(&w, &p, "ports");
    assert_eq!(now.source_threads[..31], threads[1..32]);
    assert_eq!(now.source_threads.last(), Some(&a));
}

/// A thread's write of a pinned page naming over 32 sources raises an ask
/// whose stored write keeps only the newest 32 of each list, no entry
/// twice, never the lists sent; the member's yes writes those.
#[test]
fn a_pinned_change_naming_over_32_sources_stores_only_the_newest_32() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we agreed", "Postgres, not Mongo.", None)));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));

    let threads: Vec<ThreadId> = (0..39).map(|i| ThreadId::parse(&format!("thr_01M9A5T4XQ0S44Q5BAK8EN{i:04}")).unwrap()).collect();
    // 40 sent, the 11th again last: 39 distinct, the newest 32 kept.
    let mut sent_threads = threads.clone();
    sent_threads.push(threads[10].clone());
    let kept_threads: Vec<ThreadId> = threads[7..10].iter().chain(&threads[11..]).chain([&threads[10]]).cloned().collect();
    let commits: Vec<String> = (0..36).map(|i| format!("c0ffee{i:02}")).collect();

    let agent = w.thread(Some(&p), "Agent");
    let asked = w.ok(
        World::agent(&agent),
        Command::WikiWrite(WikiWrite { source_threads: sent_threads, source_commits: commits.clone(), ..write(&p, "decisions", "What we agreed", "Mongo after all.", Some(1)) }),
    );
    let ask = raised(&w, &asked);
    let PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } = &ask.parts[0].spec else { panic!("{:?}", ask.parts[0].spec) };
    let Command::WikiWrite(stored) = command.as_ref() else { panic!("{command:?}") };
    assert_eq!(kept_threads.len(), 32);
    assert_eq!(stored.source_threads, kept_threads, "the newest 32 threads, no entry twice");
    assert_eq!(stored.source_commits, commits[4..].to_vec(), "the newest 32 commits");
    assert_eq!(page(&w, &p, "decisions").version, 1, "nothing written before the yes");

    let part = ask.parts[0].id.clone();
    w.ok(me.clone(), Command::AskAnswer(AskAnswer { retention_sources: Vec::new(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part, value: AnswerValue::Yes, note: String::new(), through: "the app".into(), expect_rev: None }));
    let after = page(&w, &p, "decisions");
    assert_eq!((after.version, after.body.as_str()), (2, "Mongo after all."));
    assert_eq!(after.source_threads, kept_threads);
    assert_eq!(after.source_commits, commits[4..].to_vec());
}

/// A new page naming over 32 sources keeps the newest 32 of each list and
/// counts what it dropped once each: an entry sent twice is never dropped
/// twice, one dropped is said in the singular, and a list over 32 of
/// repeats alone drops nothing and says nothing. The trim's note follows
/// the summary's, joined by `; `.
#[test]
fn a_new_page_naming_over_32_sources_counts_each_dropped_once() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let threads: Vec<ThreadId> = (0..35).map(|i| ThreadId::parse(&format!("thr_01M9A5T4XQ0S44Q5BAK8EN{i:04}")).unwrap()).collect();
    let commits: Vec<String> = (0..33).map(|i| format!("c0ffee{i:02}")).collect();

    // 40 sent: 35 distinct, then the first 5 again, last. Kept by their
    // last place: the 27 newest of the rest, then those 5; 3 dropped.
    let mut sent = threads.clone();
    sent.extend(threads[..5].iter().cloned());
    let made = w.ok(me.clone(), Command::WikiWrite(WikiWrite { source_threads: sent, summary: None, ..write(&p, "ports", "", "# Ports\n\nThe hub listens on 7000.", None) }));
    let Output::WikiWritten { version: 1, note: Some(note), .. } = &made.output else { panic!("{:?}", made.output) };
    assert!(note.starts_with("`summary` left out: taken from"), "the summary's note first: {note}");
    assert!(
        note.contains("; 3 of the source threads and commits sent were dropped, keeping the newest 32 of each: existing sources carry over; send only new ones"),
        "{note}"
    );
    let kept: Vec<ThreadId> = threads[8..].iter().chain(&threads[..5]).cloned().collect();
    assert_eq!(page(&w, &p, "ports").source_threads, kept);

    // 33 distinct commits: one dropped, said so.
    let one = w.ok(me.clone(), Command::WikiWrite(WikiWrite { source_commits: commits.clone(), ..write(&p, "hosts", "Which host is which", "Hub on gmk.", None) }));
    let Output::WikiWritten { note: Some(note), .. } = &one.output else { panic!("{:?}", one.output) };
    assert_eq!(note, "1 of the source threads and commits sent was dropped, keeping the newest 32 of each: existing sources carry over; send only new ones");
    assert_eq!(page(&w, &p, "hosts").source_commits, commits[1..].to_vec());

    // 40 sent, 10 distinct: nothing dropped, nothing said.
    let repeats: Vec<ThreadId> = threads[..10].iter().cycle().take(40).cloned().collect();
    let quiet = w.ok(me, Command::WikiWrite(WikiWrite { source_threads: repeats, ..write(&p, "repeats", "Sent four times", "Ten sources, four times each.", None) }));
    assert!(matches!(&quiet.output, Output::WikiWritten { version: 1, note: None, summary: None, .. }), "{:?}", quiet.output);
    assert_eq!(page(&w, &p, "repeats").source_threads, threads[..10].to_vec());
}

/// A page watching a folder by a glob is flagged by a file under it, as one
/// naming the folder is, and never by a folder whose name only starts so.
#[test]
fn a_page_watching_a_glob_is_flagged_by_what_it_matches() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(WikiWrite { watch_paths: Some(vec!["graphics/github-social/**".into()]), ..write(&p, "social", "The social cards", "Drawn by hand.", None) }));
    w.ok(me, Command::WikiWrite(WikiWrite { watch_paths: Some(vec!["crates/{proto,hub}/src/*.rs".into()]), ..write(&p, "crates", "The crates", "Two.", None) }));
    let agent = w.thread(Some(&p), "Agent");
    let check = |w: &mut World, paths: &[&str], commit: &str| w.ok(World::agent(&agent), Command::WikiCheckWatchPaths(WikiCheckWatchPaths { project: None, paths: paths.iter().map(|path| path.to_string()).collect(), repo: None, commit: Some(commit.into()) }));

    let missed = check(&mut w, &["graphics/github-social-v2/README.md", "crates/hub/src/sub/a.rs"], "abc1230");
    assert!(matches!(missed.output, Output::Skipped { .. }), "{:?}", missed.output);
    assert!(!page(&w, &p, "social").needs_review && !page(&w, &p, "crates").needs_review);

    let touched = check(&mut w, &["graphics/github-social/README.md", "graphics/github-social-v2/README.md"], "abc1231");
    assert_eq!(events_of(&touched.events, EventKind::WikiNeedsReview).len(), 1);
    let social = page(&w, &p, "social");
    assert!(social.needs_review);
    assert_eq!(social.review_paths, vec!["graphics/github-social/README.md".to_owned()]);
    assert_eq!(social.source_commits, vec!["abc1231".to_owned()]);
    assert!(!page(&w, &p, "crates").needs_review, "no other page");

    check(&mut w, &["crates/hub/src/tools.rs"], "abc1232");
    assert_eq!(page(&w, &p, "crates").review_paths, vec!["crates/hub/src/tools.rs".to_owned()]);
}

/// A page watches at most 32 paths, each counted once: 32 and their
/// repeats are taken, and the 33rd distinct path is refused where it
/// stands, so a long list is never walked whole.
#[test]
fn a_write_watching_over_32_paths_is_refused_at_the_33rd() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let paths: Vec<String> = (0..32).map(|i| format!("crates/part{i}")).collect();
    let mut repeated = paths.clone();
    repeated.extend(paths.iter().cloned());
    w.ok(me.clone(), Command::WikiWrite(WikiWrite { watch_paths: Some(repeated), ..write(&p, "parts", "What each part does", "Parts.", None) }));
    assert_eq!(page(&w, &p, "parts").watch_paths, paths);

    // Two thousand sent, the last outside the repository: refused at the
    // 33rd, so the last is never looked at, and nothing written.
    let mut many: Vec<String> = (0..2_000).map(|i| format!("crates/many{i}")).collect();
    many.push("../x".into());
    let refused = w.refused(me, Command::WikiWrite(WikiWrite { watch_paths: Some(many), change_summary: "Watch more".into(), ..write(&p, "parts", "What each part does", "Parts.", Some(1)) }));
    assert!(refused.to_string().contains("a page watches at most 32 paths"), "{refused}");
    assert_eq!(page(&w, &p, "parts").version, 1);
}

/// #52771: a project's thread is answered by `wiki_read_if_fast` as by
/// `wiki_read`: its own project's page, an earlier version, a missing page
/// with its hint, another project's refused in the same words.
#[test]
fn wiki_read_if_fast_answers_a_projects_thread_as_wiki_read_does() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let q = w.project("Design");
    let me = w.member();
    let agent = w.thread(Some(&p), "Agent");
    let loose = w.thread(None, "Loose");
    w.ok(me.clone(), Command::WikiWrite(write(&p, "ops/guide", "Guide", "One.", None)));
    w.ok(World::agent(&agent), Command::WikiWrite(write(&p, "ops/guide", "Guide", "Two.", Some(1))));
    w.ok(me.clone(), Command::WikiWrite(write(&q, "ops/other", "Other", "Theirs.", None)));
    let asks = [
        WikiReadArgs { project: None, slug: "ops/guide".into(), ..Default::default() },
        WikiReadArgs { project: Some(p.clone()), slug: "ops/guide".into(), version: Some(1), ..Default::default() },
        WikiReadArgs { project: None, slug: "ops/guide".into(), version: Some(7), ..Default::default() },
        WikiReadArgs { project: None, slug: "ops/nope".into(), ..Default::default() },
        WikiReadArgs { project: Some(q.clone()), slug: "ops/other".into(), ..Default::default() },
    ];
    for actor in [World::agent(&agent), World::agent(&loose), me] {
        for asked in &asks {
            let whole = w.store.wiki_read(&actor, asked, w.now).map_err(|err| err.to_string());
            let fast = w.store.wiki_read_if_fast(&actor, asked, w.now).map_err(|err| err.to_string());
            assert_eq!(fast, whole.map(Some), "{actor:?} {asked:?}");
        }
    }
    let read = w.store.wiki_read_if_fast(&World::agent(&agent), &asks[0], w.now).unwrap().unwrap();
    assert_eq!(read["page"]["body"], "Two.");
}
