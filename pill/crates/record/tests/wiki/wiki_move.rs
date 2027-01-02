//! Stories about a wiki that grows into subwikis: deep, dotted slugs and
//! bigger bodies, listing and searching one subwiki by its prefix, folder
//! summaries, and moving a page or a whole folder in one step (its id,
//! history, sources and freshness kept, links to it rewritten, pinned
//! pages asked of the member, nothing half done).

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::Value;

fn write(project: &ProjectId, slug: &str, body: &str) -> WikiWrite {
    WikiWrite {
        project: Some(project.clone()),
        slug: slug.into(),
        title: Some(format!("The {slug}")),
        summary: Some(format!("All about {slug}")),
        body: body.into(),
        ..Default::default()
    }
}

fn page(w: &World, project: &ProjectId, slug: &str) -> Option<WikiPage> {
    w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.project.as_ref() == Some(project) && p.slug == slug)
}

fn need(w: &World, project: &ProjectId, slug: &str) -> WikiPage {
    page(w, project, slug).unwrap_or_else(|| panic!("no page {slug}"))
}

fn moving(project: &ProjectId, from: &str, to: &str, recursive: bool) -> Command {
    Command::WikiMove(WikiMove { contact: None, project: Some(project.clone()), from: from.into(), to: to.into(), recursive, change_summary: None, expect: None })
}

fn slugs(listed: &Value) -> Vec<String> {
    listed["pages"].as_array().unwrap().iter().map(|p| p["slug"].as_str().unwrap().to_owned()).collect()
}

fn index(w: &World, who: &Actor, project: &ProjectId, prefix: Option<&str>, archived: bool) -> Value {
    w.store.wiki_index(who, &WikiIndexArgs { project: Some(project.clone()), archived, prefix: prefix.map(str::to_owned), ..Default::default() }, w.now).unwrap()
}

fn search(w: &World, who: &Actor, project: &ProjectId, query: &str, prefix: Option<&str>) -> Vec<String> {
    let found = w.store.wiki_search(who, &WikiSearchArgs { contact: None, all_contacts: false, project: Some(project.clone()), query: query.into(), archived: false, limit: None, prefix: prefix.map(str::to_owned) }, w.now).unwrap();
    slugs(&found)
}

#[test]
fn deep_dotted_slugs_and_rich_bodies_are_written_and_read_back() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let spec = "# Relay\n\n".to_owned() + &"Framing and handshakes. ".repeat(3_000);
    assert!(spec.len() > 64 * 1024 && spec.len() < WIKI_BODY_MOST);
    for slug in ["pill.link/spec/relay-protocol", "v1.2/spec", "marketing/brand/guidelines", "a/b/c/d/e/f"] {
        w.ok(me.clone(), Command::WikiWrite(write(&p, slug, &spec)));
        let read = w.store.wiki_read(&me, &WikiReadArgs { project: Some(p.clone()), slug: slug.into(), version: None, ..Default::default() }, w.now).unwrap();
        assert_eq!(read["page"]["slug"], slug);
        assert_eq!(read["body_over_soft_limit"], true, "{slug}");
    }
    for bad in ["a/b/c/d/e/f/g", "pill..link/x", "dot./x", ".dot", "trail-"] {
        let no = w.refused(me.clone(), Command::WikiWrite(write(&p, bad, "b")));
        assert!(no.to_string().contains("slug"), "{bad}: {no}");
    }
    let mut huge = write(&p, "huge", "b");
    huge.body = "x".repeat(WIKI_BODY_MOST + 1);
    assert!(w.refused(me.clone(), Command::WikiWrite(huge)).to_string().contains("at most 128 KiB"));
}

#[test]
fn a_page_made_before_dots_with_a_trailing_dash_is_still_read_written_and_moved() {
    let dir = std::env::temp_dir().join(format!("pill-wiki-legacy-slug-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "notes", "Old notes.")));
    // As an older record keeps it: a name that ends in a dash.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE r_wiki_page SET slug = 'notes-', body = json_set(body, '$.slug', 'notes-') WHERE slug = 'notes'", []).unwrap();
    drop(raw);
    let read = w.store.wiki_read(&me, &WikiReadArgs { project: Some(p.clone()), slug: "notes-".into(), version: None, ..Default::default() }, w.now).unwrap();
    assert_eq!(read["page"]["body"], "Old notes.");
    let mut again = write(&p, "notes-", "Newer notes.");
    again.expected_version = Some(1);
    again.change_summary = "Newer".into();
    w.ok(me.clone(), Command::WikiWrite(again));
    assert_eq!(need(&w, &p, "notes-").version, 2);
    // Moved, it takes a slug as the rule is now; never one like it again.
    assert!(w.refused(me.clone(), moving(&p, "notes-", "other-", false)).to_string().contains("slug"));
    w.ok(me.clone(), moving(&p, "notes-", "notes/archive", false));
    assert_eq!(need(&w, &p, "notes/archive").body, "Newer notes.");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_prefix_lists_and_searches_one_subwiki_folder_by_folder() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    for slug in ["pill.link/spec", "pill.link/spec/relay", "pill.link/spec/index", "pill.link/spec/v1.2/framing", "pill.link/spec-old", "pill.link/brand", "architecture"] {
        w.ok(me.clone(), Command::WikiWrite(write(&p, slug, "The relay handshake is framed.")));
    }
    w.ok(me.clone(), Command::WikiWrite(write(&p, "pill.link/spec/gone", "The relay handshake was framed.")));
    w.ok(me.clone(), Command::WikiArchive(WikiOnPage { contact: None, project: Some(p.clone()), slug: "pill.link/spec/gone".into() }));
    let listed = index(&w, &me, &p, Some("pill.link/spec/"), false);
    let mut got = slugs(&listed);
    got.sort();
    assert_eq!(got, ["pill.link/spec", "pill.link/spec/index", "pill.link/spec/relay", "pill.link/spec/v1.2/framing"]);
    assert_eq!(listed["prefix"], "pill.link/spec");
    // Its folders, under the prefix alone, summed up.
    let folders: Vec<(String, u64, Option<String>)> = listed["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["folder"].as_str().unwrap().to_owned(), f["pages"].as_u64().unwrap(), f["index"].as_str().map(str::to_owned)))
        .collect();
    assert_eq!(folders, [("pill.link/spec".into(), 3, Some("pill.link/spec/index".into())), ("pill.link/spec/v1.2".into(), 1, None)]);
    // Archived ones too when asked.
    assert!(slugs(&index(&w, &me, &p, Some("pill.link/spec"), true)).contains(&"pill.link/spec/gone".to_owned()));
    // The whole wiki's folders when there is no prefix.
    let whole = index(&w, &me, &p, None, false);
    assert_eq!(whole["pages"].as_array().unwrap().len(), 8, "{whole}");
    assert!(whole.get("prefix").is_none());
    assert!(whole["folders"].as_array().unwrap().iter().any(|f| f["folder"] == "pill.link" && f["pages"] == 6));
    // A search within the prefix, never past it.
    let mut found = search(&w, &me, &p, "handshake", Some("pill.link/spec"));
    found.sort();
    assert_eq!(found, ["pill.link/spec", "pill.link/spec/index", "pill.link/spec/relay", "pill.link/spec/v1.2/framing"]);
    assert_eq!(search(&w, &me, &p, "handshake", None).len(), 7);
    assert!(search(&w, &me, &p, "handshake", Some("nowhere")).is_empty());
    // A prefix that is no slug is refused.
    assert!(w.store.wiki_index(&me, &WikiIndexArgs { project: Some(p.clone()), archived: false, prefix: Some("../x".into()), ..Default::default() }, w.now).is_err());
    // A thread reads its own project's subwiki the same way.
    let agent = w.thread(Some(&p), "Agent");
    let mine = w.store.wiki_index(&World::agent(&agent), &WikiIndexArgs { project: None, archived: false, prefix: Some("pill.link/brand".into()), ..Default::default() }, w.now).unwrap();
    assert_eq!(slugs(&mine), ["pill.link/brand"]);
}

#[test]
fn a_folder_moves_whole_with_its_ids_history_and_links_in_one_step() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let agent = w.thread(Some(&p), "Agent");
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec", "Overview. See [[spec/relay|the relay]].")));
    let mut relay = write(&p, "spec/relay", "Framing: [[spec/relay/framing#bytes]]. Code: `[[spec/relay]]`.\n\n```\n[[spec/relay]]\n```");
    relay.watch_paths = Some(vec!["crates/relay".into()]);
    relay.source_commits = vec!["abc123".into()];
    w.ok(World::agent(&agent), Command::WikiWrite(relay));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/relay/framing", "Bytes.")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/old", "Retired.")));
    w.ok(me.clone(), Command::WikiArchive(WikiOnPage { contact: None, project: Some(p.clone()), slug: "spec/old".into() }));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "architecture", "Read [the spec](spec/relay) and [[spec/relay/framing|framing]]; not [[spec-old]].")));
    w.ok(me.clone(), Command::WikiFlagStale(WikiFlagStale { contact: None, project: Some(p.clone()), slug: "spec/relay".into(), reason: "the port moved".into() }));
    let before = need(&w, &p, "spec/relay");
    let archived = need(&w, &p, "spec/old");
    w.pass(1_000);

    let moved = w.ok(me.clone(), moving(&p, "spec", "pill.link/spec", true));
    let Output::WikiMoved { moved: pages, relinked } = &moved.output else { panic!("{:?}", moved.output) };
    let pairs: Vec<(&str, &str)> = pages.iter().map(|m| (m.from.as_str(), m.to.as_str())).collect();
    assert_eq!(pairs, [("spec", "pill.link/spec"), ("spec/old", "pill.link/spec/old"), ("spec/relay", "pill.link/spec/relay"), ("spec/relay/framing", "pill.link/spec/relay/framing")]);
    assert_eq!(relinked, &["architecture".to_owned()]);
    assert_eq!(events_of(&moved.events, EventKind::WikiMoved).len(), 4);
    for old in ["spec", "spec/relay", "spec/relay/framing", "spec/old"] {
        assert!(page(&w, &p, old).is_none(), "{old} is still there");
    }

    // The same page: its id, sources, watched paths and freshness kept,
    // one version more, its history whole.
    let after = need(&w, &p, "pill.link/spec/relay");
    assert_eq!(after.id, before.id);
    assert_eq!(after.version, before.version + 1);
    assert_eq!((&after.watch_paths, &after.source_threads, &after.source_commits), (&before.watch_paths, &before.source_threads, &before.source_commits));
    assert_eq!((after.verified_at, after.stale_reason.as_deref()), (before.verified_at, Some("the port moved")));
    assert_eq!(after.body, "Framing: [[pill.link/spec/relay/framing#bytes]]. Code: `[[spec/relay]]`.\n\n```\n[[spec/relay]]\n```");
    let history = w.store.wiki_history(&me, &WikiHistoryArgs { contact: None, project: Some(p.clone()), slug: "pill.link/spec/relay".into(), limit: None, bodies: Some(true), before: None }).unwrap();
    let revs = history["revisions"].as_array().unwrap();
    assert_eq!(revs.len(), 2);
    assert_eq!(revs[0]["change_summary"], "Moved from `spec/relay` to `pill.link/spec/relay`");
    assert_eq!(revs[0]["slug"], "pill.link/spec/relay");
    assert_eq!(revs[1]["slug"], "spec/relay");
    // An archived page moves with its folder and stays archived.
    let old = need(&w, &p, "pill.link/spec/old");
    assert_eq!((old.id, old.archived), (archived.id, true));
    // Links elsewhere follow, in a revision of their own.
    let arch = need(&w, &p, "architecture");
    assert_eq!(arch.body, "Read [the spec](pill.link/spec/relay) and [[pill.link/spec/relay/framing|framing]]; not [[spec-old]].");
    assert_eq!(arch.version, 2);
    assert_eq!(need(&w, &p, "pill.link/spec").body, "Overview. See [[pill.link/spec/relay|the relay]].");
    // The search index follows: found under the new slug alone.
    let mut under = search(&w, &me, &p, "bytes", Some("pill.link/spec"));
    under.sort();
    assert_eq!(under, ["pill.link/spec/relay", "pill.link/spec/relay/framing"]);
    assert!(search(&w, &me, &p, "bytes", Some("spec")).is_empty());
    let found = search(&w, &me, &p, "bytes", None);
    assert!(found.contains(&"pill.link/spec/relay/framing".to_owned()) && !found.iter().any(|s| s.starts_with("spec/")), "{found:?}");
}

#[test]
fn a_single_page_moves_alone_and_may_become_a_folders_overview() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "relay", "The relay.")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "relay/framing", "Bytes. Up: [[relay]].")));
    let moved = w.ok(me.clone(), Command::WikiMove(WikiMove { contact: None, project: Some(p.clone()), from: "relay".into(), to: "relay/index".into(), recursive: false, change_summary: Some("Made the overview".into()), expect: None }));
    let Output::WikiMoved { moved: pages, relinked } = &moved.output else { panic!("{:?}", moved.output) };
    assert_eq!(pages.len(), 1);
    assert_eq!(relinked, &["relay/framing".to_owned()]);
    assert_eq!(need(&w, &p, "relay/framing").body, "Bytes. Up: [[relay/index]].");
    let history = w.store.wiki_history(&me, &WikiHistoryArgs { contact: None, project: Some(p.clone()), slug: "relay/index".into(), limit: Some(1), bodies: Some(false), before: None }).unwrap();
    assert_eq!(history["revisions"][0]["change_summary"], "Made the overview (moved from `relay` to `relay/index`)");
    let listed = index(&w, &me, &p, Some("relay"), false);
    assert_eq!(listed["folders"][0]["index"], "relay/index");
}

#[test]
fn a_move_is_refused_whole_before_anything_changes() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    for slug in ["a", "a/b", "a/b/c", "z", "z/b"] {
        w.ok(me.clone(), Command::WikiWrite(write(&p, slug, "Body.")));
    }
    w.ok(me.clone(), Command::WikiWrite(write(&p, "gone", "Body.")));
    w.ok(me.clone(), Command::WikiArchive(WikiOnPage { contact: None, project: Some(p.clone()), slug: "gone".into() }));
    let cases: Vec<(Command, &str)> = vec![
        (moving(&p, "rules", "policy", false), "Rules page is fixed"),
        (moving(&p, "rules", "policy", true), "Rules page is fixed"),
        (moving(&p, "a", "rules", false), "fixed Rules page"),
        (moving(&p, "a", "gone", false), "archived pages count"),
        (moving(&p, "a/b", "z/b", false), "has a page `z/b` already"),
        (moving(&p, "a", "z", true), "has a page `z` already"),
        (moving(&p, "a", "a/b/x", true), "never moves into itself"),
        (moving(&p, "a", "a", true), "nothing to move"),
        (moving(&p, "missing", "y", false), "no page `missing`"),
        (moving(&p, "missing", "y", true), "no page at or under `missing`"),
        (moving(&p, "a", "Bad", true), "slug"),
        (moving(&p, "a", "1/2/3/4/5", true), "no slug a page may take"),
        (moving(&p, "", "y", false), "`from` and `to`"),
    ];
    let before: Vec<WikiPage> = w.store.all::<WikiPage>().unwrap();
    for (command, why) in cases {
        let no = w.refused(me.clone(), command.clone());
        assert!(no.to_string().contains(why), "{command:?}: {no}");
    }
    assert_eq!(w.store.all::<WikiPage>().unwrap(), before, "nothing changed");
    // Moved from one folder to a sibling one, a page's old folder stays
    // with what is left in it.
    w.ok(me.clone(), moving(&p, "a/b/c", "y/c", false));
    assert!(page(&w, &p, "a/b").is_some() && page(&w, &p, "y/c").is_some());
}

#[test]
fn a_threads_move_of_a_pinned_page_is_asked_of_the_member() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we agreed.")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/relay", "The relay.")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/framing", "Bytes.")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "guide", "Read [[spec/framing]].")));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "spec/relay".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");

    // An unpinned page: moved at once.
    w.ok(World::agent(&agent), Command::WikiMove(WikiMove { contact: None, project: None, from: "guide".into(), to: "guides/start".into(), recursive: false, change_summary: None, expect: None }));
    assert!(page(&w, &p, "guides/start").is_some());

    // A pinned page: asked, nothing moved until the member says yes.
    let asked = w.ok(World::agent(&agent), Command::WikiMove(WikiMove { contact: None, project: None, from: "decisions".into(), to: "agreed/decisions".into(), recursive: false, change_summary: None, expect: None }));
    let Output::Raised { ask } = &asked.output else { panic!("{:?}", asked.output) };
    assert_eq!(ask.title, "Move the pinned wiki doc The decisions");
    assert_eq!(
        w.ask(&ask.id).brief.context,
        "A thread proposes moving the wiki doc \"The decisions\" from decisions to agreed/decisions. It gave no reason. Yes moves them as listed, keeping each doc's history; if the wiki has changed by then, nothing moves and the thread is told."
    );
    assert_eq!(events_of(&asked.events, EventKind::WikiMoveAsked).len(), 1);
    assert!(page(&w, &p, "decisions").is_some() && page(&w, &p, "agreed/decisions").is_none());
    let part = ask.parts[0].id.clone();
    w.ok(me.clone(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part, value: AnswerValue::Yes, note: String::new(), through: "the app".into(), expect_rev: None }));
    let moved = need(&w, &p, "agreed/decisions");
    assert!(moved.pinned && page(&w, &p, "decisions").is_none());
    assert_eq!(moved.updated_by, me);

    // A folder holding a pinned page: asked whole, with each slug.
    let asked = w.ok(World::agent(&agent), moving(&p, "spec", "pill.link/spec", true));
    let ask = w.ask(&match &asked.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("{other:?}"),
    });
    assert_eq!(ask.title, "Move 2 wiki docs from spec");
    assert_eq!(
        ask.brief.context,
        "A thread proposes moving 2 wiki docs from spec to pill.link/spec, with every doc under it. It gave no reason. Yes moves them as listed, keeping each doc's history; if the wiki has changed by then, nothing moves and the thread is told."
    );
    let PartSpec::Change { before, after, .. } = &ask.parts[0].spec else { panic!() };
    assert_eq!((before.as_str(), after.as_str()), ("spec/framing\nspec/relay", "pill.link/spec/framing\npill.link/spec/relay"));
    assert!(page(&w, &p, "spec/relay").is_some());
    // The wiki changes before the yes: the move is not made, and the ask
    // closes with why.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "pill.link/spec/relay", "Someone took the slug.")));
    let part = ask.parts[0].id.clone();
    let yes = w.ok(me.clone(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part, value: AnswerValue::Yes, note: String::new(), through: "the app".into(), expect_rev: None }));
    assert!(events_of(&yes.events, EventKind::WikiMoved).is_empty());
    assert!(page(&w, &p, "spec/relay").is_some() && page(&w, &p, "spec/framing").is_some(), "nothing half moved");
    let closed = w.ask(&ask.id);
    assert_eq!(closed.state, AskState::Withdrawn);
    assert!(closed.withdrawn.as_ref().unwrap().note.contains("nothing was moved"), "{:?}", closed.withdrawn);
    let row: Thread = w.store.find(agent.as_str()).unwrap().unwrap();
    assert!(row.queued.last().unwrap().text.contains("was not made"), "{:?}", row.queued.last());

    // A move that rewrites a pinned page's links is asked too; the Rules
    // page's links are its threads' to keep.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "notes", "Body.")));
    let mut agreed = write(&p, "agreed/decisions", "We agreed. See [[notes]].");
    agreed.title = None;
    agreed.expected_version = Some(2);
    agreed.change_summary = "Link notes".into();
    w.ok(me.clone(), Command::WikiWrite(agreed));
    let asked = w.ok(World::agent(&agent), moving(&p, "notes", "notes/index", false));
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    // An unpinned doc that relinks a pinned one: its ask names the pinned doc.
    let ask = w.ask(&match &asked.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("{other:?}"),
    });
    assert_eq!(ask.title, "Move the wiki doc The notes");
    let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!() };
    assert_eq!(after.as_str(), "notes/index\n\nLinks to them are updated in the pinned docs The decisions");
    assert_eq!(
        ask.brief.context,
        "A thread proposes moving the wiki doc \"The notes\" from notes to notes/index. It also rewrites links in pinned docs that point at them. It gave no reason. Yes moves them as listed, keeping each doc's history; if the wiki has changed by then, nothing moves and the thread is told."
    );
    let rules = need(&w, &p, "rules");
    let mut linked = write(&p, "rules", &format!("{}\n\nSee [[guides/start]].", rules.body));
    linked.title = None;
    linked.expected_version = Some(rules.version);
    linked.change_summary = "Link the guide".into();
    w.ok(me.clone(), Command::WikiWrite(linked));
    let done = w.ok(World::agent(&agent), moving(&p, "guides/start", "guides/getting-started", false));
    let Output::WikiMoved { relinked, .. } = &done.output else { panic!("{:?}", done.output) };
    assert_eq!(relinked, &["rules".to_owned()]);
    assert!(need(&w, &p, "rules").body.ends_with("See [[guides/getting-started]]."));
}

#[test]
fn a_thread_moves_pages_of_its_own_projects_wiki_alone() {
    let mut w = World::new();
    let ours = w.project("Engineering");
    let theirs = w.project("Client A");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&theirs, "notes", "Theirs.")));
    let agent = w.thread(Some(&ours), "Agent");
    let no = w.refused(World::agent(&agent), moving(&theirs, "notes", "elsewhere", false));
    assert!(no.to_string().contains("own project's wiki"), "{no}");
    assert!(page(&w, &theirs, "notes").is_some());
}

fn yes(w: &mut World, ask: &AskId) -> Applied {
    let part = w.ask(ask).parts[0].id.clone();
    w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part, value: AnswerValue::Yes, note: String::new(), through: "the app".into(), expect_rev: None }))
}

fn raised_id(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("no ask: {other:?}"),
    }
}

fn change_of(w: &World, ask: &AskId) -> Command {
    match &w.ask(ask).parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => (**command).clone(),
        other => panic!("{other:?}"),
    }
}

/// P1-1 (a): a thread's change to a pinned page waits on the member; the
/// member moves the page; his yes lands on the moved page, at the version
/// the move took it to, with the move's link rewrite in the change too.
#[test]
fn an_open_change_to_a_pinned_page_follows_it_when_it_moves() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "Postgres. See [[guide]].")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "guide", "Start here.")));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let mut change = write(&p, "decisions", "Mongo. See [[guide]].");
    change.title = None;
    change.expected_version = Some(1);
    change.change_summary = "Mongo after all".into();
    let ask = raised_id(&w.ok(World::agent(&agent), Command::WikiWrite(change)));

    // The member moves the page, and the guide it links to.
    w.ok(me.clone(), moving(&p, "decisions", "agreed/decisions", false));
    w.ok(me.clone(), moving(&p, "guide", "guides/start", false));
    let Command::WikiWrite(asked) = change_of(&w, &ask) else { panic!() };
    assert_eq!((asked.slug.as_str(), asked.expected_version), ("agreed/decisions", Some(3)), "{asked:?}");
    assert_eq!(asked.body, "Mongo. See [[guides/start]].");
    // Its card is drawn again from the moved page: the new slug, never the old.
    let card = serde_json::to_string(&w.ask(&ask).parts[0].blocks).unwrap();
    assert!(card.contains("agreed/decisions") && card.contains("guides/start"), "{card}");
    assert!(!card.contains("\"decisions\"") && !card.contains("wiki/decisions.md"), "{card}");

    let said = yes(&mut w, &ask);
    assert!(events_of(&said.events, EventKind::AskWithdrawn).is_empty(), "the ask lapsed");
    let page = need(&w, &p, "agreed/decisions");
    assert_eq!((page.version, page.body.as_str()), (4, "Mongo. See [[guides/start]]."));
    assert!(page.pinned && self::page(&w, &p, "decisions").is_none());
}

/// An open change to a pinned page keeps its relative, spaced and table
/// links reaching their pages, in its proposed body and in the body it
/// was asked against, as the page and the page it links to move.
#[test]
fn an_open_changes_relative_spaced_and_table_links_follow_the_moves() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let links = "[[./guide]], [[ ./guide | Guide ]] and [[./guide\\|Guide]]";
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", &format!("Postgres. See {links}."))));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "guide", "Start here.")));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let mut change = write(&p, "decisions", &format!("Mongo. See {links}."));
    change.title = None;
    change.expected_version = Some(1);
    change.change_summary = "Mongo after all".into();
    let ask = raised_id(&w.ok(World::agent(&agent), Command::WikiWrite(change)));
    let asked = |w: &World| {
        let Command::WikiWrite(asked) = change_of(w, &ask) else { panic!() };
        let PartSpec::Change { before, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
        (asked, before.clone())
    };

    // The pinned page moves one folder down: its links climb one.
    w.ok(me.clone(), moving(&p, "decisions", "agreed/decisions", false));
    let up = "[[../guide]], [[ ../guide | Guide ]] and [[../guide\\|Guide]]";
    let (change, before) = asked(&w);
    assert_eq!((change.slug.as_str(), change.expected_version), ("agreed/decisions", Some(2)));
    assert_eq!(change.body, format!("Mongo. See {up}."));
    assert!(before.ends_with(&format!("Postgres. See {up}.")), "{before}");
    assert_eq!(need(&w, &p, "agreed/decisions").body, format!("Postgres. See {up}."));

    // The page they link to moves: they follow it, kept relative.
    w.ok(me.clone(), moving(&p, "guide", "guides/start", false));
    let start = "[[../guides/start]], [[ ../guides/start | Guide ]] and [[../guides/start\\|Guide]]";
    let (change, before) = asked(&w);
    assert_eq!((change.slug.as_str(), change.expected_version), ("agreed/decisions", Some(3)));
    assert_eq!(change.body, format!("Mongo. See {start}."));
    assert!(before.ends_with(&format!("Postgres. See {start}.")), "{before}");
    assert_eq!(need(&w, &p, "agreed/decisions").body, format!("Postgres. See {start}."));

    let said = yes(&mut w, &ask);
    assert!(events_of(&said.events, EventKind::AskWithdrawn).is_empty(), "the ask lapsed");
    assert_eq!(need(&w, &p, "agreed/decisions").body, format!("Mongo. See {start}."));
}

/// P1-1 (b): a thread asks to pin a page, then moves it itself (unpinned,
/// so at once): the member's yes pins the moved page.
#[test]
fn an_open_pin_follows_its_page_when_a_thread_moves_it() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "guide", "Start here.")));
    let agent = w.thread(Some(&p), "Agent");
    let ask = raised_id(&w.ok(World::agent(&agent), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "guide".into(), pinned: true })));
    w.ok(World::agent(&agent), moving(&p, "guide", "guides/start", false));
    let Command::WikiPin(asked) = change_of(&w, &ask) else { panic!() };
    assert_eq!(asked.slug, "guides/start");
    yes(&mut w, &ask);
    assert!(need(&w, &p, "guides/start").pinned);
}

/// P1-1 (c): an ask still naming a slug another page has taken since (as
/// one raised before asks followed their page would) is never applied to
/// that page: a write at the very version asked, or a pin, closes the ask
/// and tells the thread.
#[test]
fn a_slug_taken_by_another_page_after_the_ask_is_never_written_or_pinned() {
    let dir = std::env::temp_dir().join(format!("pill-wiki-reused-slug-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "Postgres.")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "guide", "Start here.")));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let mut change = write(&p, "decisions", "Mongo.");
    change.title = None;
    change.expected_version = Some(1);
    change.change_summary = "Mongo after all".into();
    let write_ask = raised_id(&w.ok(World::agent(&agent), Command::WikiWrite(change)));
    let pin_ask = raised_id(&w.ok(World::agent(&agent), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "guide".into(), pinned: true })));
    w.ok(me.clone(), moving(&p, "decisions", "agreed/decisions", false));
    w.ok(me.clone(), moving(&p, "guide", "guides/start", false));
    // As an ask from before asks followed their page keeps it: the old
    // slug, at the version it asked.
    let raw = rusqlite::Connection::open(&path).unwrap();
    for (ask, from, to) in [(&write_ask, "\"slug\":\"agreed/decisions\"", "\"slug\":\"decisions\""), (&pin_ask, "\"slug\":\"guides/start\"", "\"slug\":\"guide\"")] {
        let body: String = raw.query_row("SELECT body FROM r_ask WHERE id = ?", [ask.as_str()], |row| row.get(0)).unwrap();
        assert!(body.contains(from), "{body}");
        let body = body.replace(from, to).replace("\"expected_version\":2", "\"expected_version\":1");
        raw.execute("UPDATE r_ask SET body = ? WHERE id = ?", rusqlite::params![body, ask.as_str()]).unwrap();
    }
    drop(raw);
    // New pages take the old slugs, at version 1.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "A new page.")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "guide", "Another new page.")));
    for ask in [&write_ask, &pin_ask] {
        let said = yes(&mut w, ask);
        assert_eq!(events_of(&said.events, EventKind::AskWithdrawn).len(), 1, "{ask}");
        let closed = w.ask(ask);
        assert_eq!(closed.state, AskState::Withdrawn);
        assert!(closed.withdrawn.as_ref().unwrap().note.contains("no longer the one this was asked about"), "{:?}", closed.withdrawn);
    }
    let reused = need(&w, &p, "decisions");
    assert_eq!((reused.version, reused.body.as_str(), reused.pinned), (1, "A new page.", false));
    assert!(!need(&w, &p, "guide").pinned);
    assert_eq!(need(&w, &p, "agreed/decisions").body, "Postgres.");
    let row: Thread = w.store.find(agent.as_str()).unwrap().unwrap();
    assert!(row.queued.last().unwrap().text.contains("is no longer at that slug"), "{:?}", row.queued.last());
    let _ = std::fs::remove_dir_all(&dir);
}

/// P2-1: the member's yes to a thread's move makes exactly the move he
/// read: a page added under the folder since closes the ask, and nothing
/// moves. Asked again, the move is made, with the thread's reason kept in
/// the ask's brief.
#[test]
fn a_moves_yes_is_made_only_as_it_was_asked() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/relay", "The relay.")));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "spec/relay".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let ask_move = || Command::WikiMove(WikiMove { contact: None, project: None, from: "spec".into(), to: "product/spec".into(), recursive: true, change_summary: Some("Group the product's specs".into()), expect: None });
    let ask = raised_id(&w.ok(World::agent(&agent), ask_move()));
    let asked = w.ask(&ask);
    assert!(asked.brief.context.contains("Why: Group the product's specs"), "{}", asked.brief.context);
    let Command::WikiMove(kept) = change_of(&w, &ask) else { panic!() };
    assert_eq!(kept.expect.as_ref().unwrap().pages.iter().map(|f| f.slug.as_str()).collect::<Vec<_>>(), ["spec/relay"]);
    // A page added under the folder before the yes.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/framing", "Bytes.")));
    let said = yes(&mut w, &ask);
    assert!(events_of(&said.events, EventKind::WikiMoved).is_empty());
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn);
    assert!(page(&w, &p, "spec/relay").is_some() && page(&w, &p, "spec/framing").is_some(), "nothing moved");
    // A page renamed inside the folder closes it too.
    let ask = raised_id(&w.ok(World::agent(&agent), ask_move()));
    w.ok(me.clone(), moving(&p, "spec/framing", "spec/bytes", false));
    yes(&mut w, &ask);
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn);
    // As asked, it is made.
    let ask = raised_id(&w.ok(World::agent(&agent), ask_move()));
    let said = yes(&mut w, &ask);
    assert_eq!(events_of(&said.events, EventKind::WikiMoved).len(), 2);
    assert!(need(&w, &p, "product/spec/relay").pinned && page(&w, &p, "product/spec/bytes").is_some());
}

/// S1 residual: a declined pin follows its page too. The member says no,
/// the page moves, an older page moves into the freed slug, and the member
/// takes the no back and says yes: the moved page is pinned, never the one
/// now at the old slug (made before the ask, so the guard alone would not
/// tell it apart).
#[test]
fn a_declined_ask_taken_back_after_a_move_follows_its_page() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "older", "Made before the ask.")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "guide", "Start here.")));
    let agent = w.thread(Some(&p), "Agent");
    let ask = raised_id(&w.ok(World::agent(&agent), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "guide".into(), pinned: true })));
    let part = w.ask(&ask).parts[0].id.clone();
    w.ok(me.clone(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: part.clone(), value: AnswerValue::No, note: String::new(), through: "the app".into(), expect_rev: None }));
    assert_eq!(w.ask(&ask).state, AskState::Answered);

    w.ok(World::agent(&agent), moving(&p, "guide", "guides/start", false));
    w.ok(World::agent(&agent), moving(&p, "older", "guide", false));
    let Command::WikiPin(asked) = change_of(&w, &ask) else { panic!() };
    assert_eq!(asked.slug, "guides/start", "the declined ask followed its page");

    w.ok(me.clone(), Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part }));
    assert_eq!(w.ask(&ask).state, AskState::Open);
    let said = yes(&mut w, &ask);
    assert!(events_of(&said.events, EventKind::AskWithdrawn).is_empty(), "the ask lapsed");
    assert!(need(&w, &p, "guides/start").pinned);
    let reused = need(&w, &p, "guide");
    assert!(!reused.pinned && reused.body == "Made before the ask.", "{reused:?}");
}

/// Relative links (`./sibling`, `../folder/page`), `[[ slug ]]` with
/// spaces and a table's `[[slug\|Label]]` follow a folder move and a page
/// move: each still names the page it named, kept in the form it was
/// written in, and code is left alone.
#[test]
fn relative_spaced_and_table_links_follow_folder_and_page_moves() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let guide = "Start at [[./spec/api]], [read](./spec/relay#ports), [[ spec/api ]], [[ spec/api#auth | Auth ]].\n\n\
| Page | Why |\n|---|---|\n| [[spec/relay\\|Relay]] | wire |\n| [[./spec/api\\|API]] | calls |\n\n\
`[[./spec/api]]` stays.\n```\n[[spec/relay]]\n```";
    w.ok(me.clone(), Command::WikiWrite(write(&p, "guide", guide)));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/api", "Sibling [[./relay]], up [[../guide#top]], escape [[../../../escapes-root]], cell [[../guide\\|Guide]].")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/relay", "Back to [[./api]] and [[../guide]].")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "tools/cli", "Uses [[../spec/api]] and [[ ../spec/relay#ports | ports ]].")));

    // The folder moves one deeper.
    let done = w.ok(me.clone(), moving(&p, "spec", "docs/spec", true));
    let Output::WikiMoved { relinked, .. } = &done.output else { panic!("{:?}", done.output) };
    assert_eq!(relinked, &["guide".to_owned(), "tools/cli".to_owned()]);
    assert_eq!(
        need(&w, &p, "guide").body,
        "Start at [[./docs/spec/api]], [read](./docs/spec/relay#ports), [[ docs/spec/api ]], [[ docs/spec/api#auth | Auth ]].\n\n\
| Page | Why |\n|---|---|\n| [[docs/spec/relay\\|Relay]] | wire |\n| [[./docs/spec/api\\|API]] | calls |\n\n\
`[[./spec/api]]` stays.\n```\n[[spec/relay]]\n```"
    );
    // Moved together, siblings keep `./`; links out climb one folder more;
    // one above the top is left as written.
    assert_eq!(need(&w, &p, "docs/spec/api").body, "Sibling [[./relay]], up [[../../guide#top]], escape [[../../../escapes-root]], cell [[../../guide\\|Guide]].");
    assert_eq!(need(&w, &p, "docs/spec/relay").body, "Back to [[./api]] and [[../../guide]].");
    assert_eq!(need(&w, &p, "tools/cli").body, "Uses [[../docs/spec/api]] and [[ ../docs/spec/relay#ports | ports ]].");

    // One page moves out of its folder, alone.
    let done = w.ok(me.clone(), moving(&p, "docs/spec/api", "archive/api", false));
    let Output::WikiMoved { relinked, .. } = &done.output else { panic!("{:?}", done.output) };
    assert_eq!(relinked, &["docs/spec/relay".to_owned(), "guide".to_owned(), "tools/cli".to_owned()]);
    assert_eq!(need(&w, &p, "archive/api").body, "Sibling [[../docs/spec/relay]], up [[../guide#top]], escape [[../../../escapes-root]], cell [[../guide\\|Guide]].");
    assert_eq!(need(&w, &p, "docs/spec/relay").body, "Back to [[../../archive/api]] and [[../../guide]].");
    assert_eq!(need(&w, &p, "tools/cli").body, "Uses [[../archive/api]] and [[ ../docs/spec/relay#ports | ports ]].");
    assert!(need(&w, &p, "guide").body.starts_with("Start at [[./archive/api]], [read](./docs/spec/relay#ports), [[ archive/api ]], [[ archive/api#auth | Auth ]]."));

    // A move nothing links to rewrites nothing: every link above is settled.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "misc", "Nothing links here.")));
    let done = w.ok(me.clone(), moving(&p, "misc", "attic/misc", false));
    let Output::WikiMoved { relinked, .. } = &done.output else { panic!("{:?}", done.output) };
    assert!(relinked.is_empty(), "{relinked:?}");
}

/// Pages moved with their folder keep their relative links into it as
/// written, to pages not written yet too (`./future`, `./index`, `.`),
/// so following one offers to write it in the new folder, never the old.
/// A page that stays relinks only pages that exist, as slug links do.
#[test]
fn a_folder_move_keeps_its_pages_relative_links_to_pages_not_written_yet() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let api = "Next [[./future]], overview [[./index]], up [[.]], sibling [[./relay]], [plan](./future#a), [[ ./index | Index ]], [[./future\\|Cell]], slug [[spec/future]].";
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/api", api)));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/relay", "Back to [[./api]].")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "home", "See [[./spec/future]] and [[./spec/relay]].")));
    // Open changes a thread asked for, on a pinned page that moves with the
    // folder and on a pinned page that stays and the move relinks: each
    // proposes a link to a page not written yet.
    for slug in ["spec/relay", "home"] {
        w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: slug.into(), pinned: true }));
    }
    let agent = w.thread(Some(&p), "Agent");
    let ask_for = |w: &mut World, slug: &str, body: &str| {
        let mut change = write(&p, slug, body);
        change.title = None;
        change.expected_version = Some(1);
        change.change_summary = "Point at what comes next".into();
        raised_id(&w.ok(World::agent(&agent), Command::WikiWrite(change)))
    };
    let inside = ask_for(&mut w, "spec/relay", "Back to [[./api]], then [[./future]].");
    let staying = ask_for(&mut w, "home", "Next: [[./spec/future]].");
    let asked = |w: &World, ask: &AskId| {
        let Command::WikiWrite(asked) = change_of(w, ask) else { panic!() };
        let PartSpec::Change { before, .. } = &w.ask(ask).parts[0].spec else { panic!() };
        (asked.slug, asked.body, before.clone())
    };

    let done = w.ok(me.clone(), moving(&p, "spec", "docs/spec", true));
    let Output::WikiMoved { relinked, .. } = &done.output else { panic!("{:?}", done.output) };
    assert_eq!(relinked, &["home".to_owned()]);
    assert_eq!(need(&w, &p, "docs/spec/api").body, api, "moved together, nothing rewritten");
    assert_eq!(need(&w, &p, "docs/spec/relay").body, "Back to [[./api]].");
    // A page that stays: a link to a page that exists follows it; one to a
    // page not written yet is left, as a slug link would be.
    assert_eq!(need(&w, &p, "home").body, "See [[./spec/future]] and [[./docs/spec/relay]].");
    // The open changes follow as their pages do: the one inside the folder
    // carried with it (its `./future` stays), the one that stays given no
    // carry (its `./spec/future` stays too, only `./spec/relay` follows).
    let (slug, body, before) = asked(&w, &inside);
    assert_eq!(slug, "docs/spec/relay");
    assert_eq!(body, "Back to [[./api]], then [[./future]].", "an open change inside the folder keeps its links to pages not written yet");
    assert!(before.ends_with("Back to [[./api]]."), "{before}");
    let (slug, body, before) = asked(&w, &staying);
    assert_eq!(slug, "home");
    assert_eq!(body, "Next: [[./spec/future]].", "an open change on a page that stays never follows the folder to a page not written yet");
    assert!(before.ends_with("See [[./spec/future]] and [[./docs/spec/relay]]."), "{before}");

    // A pinned page inside the folder whose links stay as written asks
    // nothing of the member about its links (only its own move is asked).
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/api", api)));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/relay", "Back to [[./api]] and [[./future]].")));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "spec/relay".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let ask = raised_id(&w.ok(World::agent(&agent), moving(&p, "spec", "docs/spec", true)));
    let Command::WikiMove(m) = change_of(&w, &ask) else { panic!() };
    assert!(m.expect.unwrap().pinned_links.is_empty());
    yes(&mut w, &ask);
    assert_eq!(need(&w, &p, "docs/spec/relay").body, "Back to [[./api]] and [[./future]].");
    assert_eq!(need(&w, &p, "docs/spec/api").body, api);
}

/// Pictures (`![alt](src)`) are no links: a move never rewrites them, on a
/// single page's move or a folder's, while an embed (`![[page]]`) and the
/// link around a linked picture follow their page.
#[test]
fn pictures_stay_as_written_when_pages_and_folders_move() {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let pics = "![arch](./arch.png) ![a](./images/arch.png)";
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/api", &format!("{pics} [[./relay]]"))));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/relay", &format!("{pics} ![[spec/api]] [![b](./b.png)](./api)"))));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "home", &format!("{pics} ![[spec/api]] [![b](./b.png)](./spec/api)"))));

    // One page moves alone.
    w.ok(me.clone(), moving(&p, "spec/api", "archive/api", false));
    assert_eq!(need(&w, &p, "archive/api").body, format!("{pics} [[../spec/relay]]"));
    assert_eq!(need(&w, &p, "spec/relay").body, format!("{pics} ![[archive/api]] [![b](./b.png)](../archive/api)"));
    assert_eq!(need(&w, &p, "home").body, format!("{pics} ![[archive/api]] [![b](./b.png)](./archive/api)"));

    // A folder moves.
    let done = w.ok(me.clone(), moving(&p, "spec", "docs/spec", true));
    let Output::WikiMoved { relinked, .. } = &done.output else { panic!("{:?}", done.output) };
    assert_eq!(relinked, &["archive/api".to_owned()]);
    assert_eq!(need(&w, &p, "archive/api").body, format!("{pics} [[../docs/spec/relay]]"));
    assert_eq!(need(&w, &p, "docs/spec/relay").body, format!("{pics} ![[archive/api]] [![b](./b.png)](../../archive/api)"));
    assert_eq!(need(&w, &p, "home").body, format!("{pics} ![[archive/api]] [![b](./b.png)](./archive/api)"));
}

/// A pinned page linking to a page a thread moves is asked of the member
/// whatever form its link takes: relative, spaced, a table's `\|`, or a
/// Markdown link; never rewritten quietly. One whose relative links still
/// reach their pages is left alone and asks nothing.
#[test]
fn a_pinned_pages_relative_spaced_or_table_link_to_a_moved_page_is_asked_of_the_member() {
    let forms = [
        ("decisions", "See [[./spec/api]]."),
        ("decisions", "See [[ spec/api ]]."),
        ("decisions", "See [[ spec/api#auth | Auth ]]."),
        ("decisions", "| Page |\n|---|\n| [[spec/api\\|API]] |"),
        ("decisions", "| Page |\n|---|\n| [[./spec/api\\|API]] |"),
        ("decisions", "See [the API](./spec/api#auth)."),
        ("team/decisions", "See [[../spec/api]]."),
        ("team/decisions", "| [[ ../spec/api \\| API ]] |"),
    ];
    for (slug, body) in forms {
        let mut w = World::new();
        let p = w.project("Engineering");
        let me = w.member();
        w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/api", "The API.")));
        w.ok(me.clone(), Command::WikiWrite(write(&p, slug, body)));
        w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: slug.into(), pinned: true }));
        let pinned = need(&w, &p, slug);
        let agent = w.thread(Some(&p), "Agent");
        let asked = w.ok(World::agent(&agent), moving(&p, "spec/api", "docs/api", false));
        let ask = raised_id(&asked);
        let Command::WikiMove(m) = change_of(&w, &ask) else { panic!("{body}") };
        assert_eq!(m.expect.unwrap().pinned_links, vec![pinned.id.clone()], "{body}");
        let PartSpec::Change { after, .. } = &w.ask(&ask).parts[0].spec else { panic!() };
        assert!(after.contains("Links to them are updated in the pinned docs"), "{body}: {after}");
        // Nothing moved, nothing rewritten, until the member says yes.
        assert!(page(&w, &p, "spec/api").is_some() && page(&w, &p, "docs/api").is_none(), "{body}");
        assert_eq!(need(&w, &p, slug).body, body);
        assert_eq!(need(&w, &p, slug).version, pinned.version);
        // On his yes, the link follows in the form it was written.
        yes(&mut w, &ask);
        assert!(page(&w, &p, "docs/api").is_some(), "{body}");
        let after = need(&w, &p, slug).body;
        assert_ne!(after, body);
        assert!(after.contains("docs/api") && !after.contains("spec/api"), "{body} → {after}");
        assert_eq!(after.contains("\\|"), body.contains("\\|"), "{after}");
        assert_eq!(after.contains("./") || after.contains("../"), body.contains("./"), "{after}");
    }

    // A pinned page whose relative links reach pages that stay asks
    // nothing: the move is made at once.
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/api", "The API.")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "spec/relay", "The relay.")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "team/decisions", "See [[../spec/relay]], [[ spec/relay ]] and `[[../spec/api]]`.")));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "team/decisions".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let done = w.ok(World::agent(&agent), moving(&p, "spec/api", "docs/api", false));
    assert!(matches!(done.output, Output::WikiMoved { .. }), "{:?}", done.output);
    assert_eq!(need(&w, &p, "team/decisions").body, "See [[../spec/relay]], [[ spec/relay ]] and `[[../spec/api]]`.");
}
