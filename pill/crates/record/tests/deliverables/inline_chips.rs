//! Inline chips in a message (`thread.send_attached`): entities, files the
//! hub keeps and node files named where they stand in the words, each
//! shown there as a link the agent and a screen read; references of every
//! kind resolved to what the receiving thread may see, never across a
//! sealed compartment; and the files the hub keeps carried with the
//! message, sent or steered, for the turn to be given natively.
//!
//! Run with `cargo test -p pill-record --test deliverables inline_chips::`.

use crate::common;

use common::*;
use pill_proto::attach::{RefKind, Reference, SendAttached};
use pill_proto::command::*;
use pill_proto::*;

fn thread(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn last(w: &World, id: &ThreadId) -> QueuedMessage {
    thread(w, id).queued.last().cloned().expect("a message waits")
}

fn attached(to: &ThreadId, text: &str) -> SendAttached {
    SendAttached {
        thread: to.clone(),
        text: text.into(),
        notes: Vec::new(),
        refs: Vec::new(),
        events: Vec::new(),
        steer: false,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: None,
        draft: None,
    }
}

fn block(text: &str) -> serde_json::Value {
    let body = text.split("```pill-attached\n").nth(1).expect("the block").trim_end().trim_end_matches("```");
    serde_json::from_str(body).unwrap()
}

fn kept(id: &str, name: &str, mime: &str, class: AttachmentClass) -> AttachmentMeta {
    AttachmentMeta { pages: None, encrypted: false,
        id: AttachmentId::parse(id).unwrap(),
        sha256: "ab".repeat(32),
        size: 1_234,
        mime: mime.into(),
        declared_mime: None,
        name: name.into(),
        class,
        dims: (class == AttachmentClass::Image).then_some((800, 600)),
        runs_at: None,
        path: format!("/hub/uploads/ab/{name}"),
        derivatives: Vec::new(),
    }
}

const SHOT: &str = "att_01JD0000000000000000000011";
const NOTES: &str = "att_01JD0000000000000000000012";

fn wiki(w: &mut World, project: &ProjectId, slug: &str, title: &str) -> WikiPageId {
    w.ok(
        w.member(),
        Command::WikiWrite(WikiWrite { project: Some(project.clone()), slug: slug.into(), title: Some(title.into()), summary: Some("What it is".into()), body: "# Body".into(), ..Default::default() }),
    );
    w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.project.as_ref() == Some(project) && p.slug == slug).unwrap().id
}

fn page(w: &mut World, project: &ProjectId, title: &str) -> PageId {
    made(&w.ok(
        w.member(),
        Command::PageCreate(PageCreate {
            retention_sources: Default::default(),
            id: None,
            project: Some(project.clone()),
            thread: None,
            title: title.into(),
            kind: "markdown".into(),
            content: None,
            blob: format!("sha256:{}", "cd".repeat(32)),
            inline: false,
        }),
    ))
}

#[test]
fn inline_chips_stand_where_they_were_put_and_listed_ones_stay_listed() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "Daily-Driver UX");
    let (task, _) = w.file(w.member(), item_under(&outcome, "Write the (release) notes"));
    let plans = w.discussion(&launch, "Launch plans");
    let to = w.discussion(&launch, "");
    let mut a = attached(&to, &format!("Ship [[pill:ref:outcome:{outcome}]] after [[pill:ref:item:{task}]], see [[pill:ref:outcome:{outcome}]] again"));
    // Listed, and inline too: once, inline. Listed only: in the plain list.
    a.refs = vec![Reference { kind: RefKind::Thread, id: plans.to_string() }, Reference { kind: RefKind::Outcome, id: outcome.to_string() }];
    w.ok(w.member(), Command::ThreadSendAttached(a));
    let text = last(&w, &to).text;
    let shown_outcome = format!("[outcome: \"Daily-Driver UX\" ({outcome})](pill-ref://outcome/{outcome})");
    let shown_task = format!("[item: \"Write the \\(release\\) notes\" ({task})](pill-ref://item/{task})");
    let words = format!("Ship {shown_outcome} after {shown_task}, see {shown_outcome} again\n\nAttached:\n");
    assert!(text.starts_with(&words), "{text}");
    assert!(text.contains("- Reference to the discussion \u{201C}Launch plans\u{201D}"), "{text}");
    assert!(!text.contains("Reference to the outcome"), "an inline one is not listed again: {text}");
    let json = block(&text);
    let refs = json["refs"].as_array().unwrap();
    assert_eq!(refs.len(), 3, "each once: {refs:?}");
    assert_eq!((refs[0]["kind"].as_str(), refs[0].get("inline")), (Some("discussion"), None));
    assert_eq!((refs[1]["kind"].as_str(), &refs[1]["inline"]), (Some("outcome"), &serde_json::json!(true)));
    assert_eq!((refs[2]["kind"].as_str(), &refs[2]["inline"]), (Some("task"), &serde_json::json!(true)));
    assert_eq!(refs[1]["project_name"], "Spring launch");
    // Named from its words as they read, never from the links.
    let title = thread(&w, &to).title;
    assert!(title.starts_with("Ship Daily-Driver UX after Write the (release) notes"), "{title}");
    assert!(!title.contains("pill-ref") && !title.contains("]("), "{title}");
}

/// A long paste sent as a chip (`pill_proto::attach::sent_pastes`): a token in it stays as it was pasted, the one in the
/// member's words is resolved, and the thread is named from the words with no mark in its title, sent either way.
#[test]
fn a_long_paste_stays_as_pasted_and_its_marks_never_name_a_thread() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "Daily-Driver UX");
    let chip = format!("[[pill:ref:outcome:{outcome}]]");
    let paste = format!("<!-- pill:paste:sp_a join=after -->\nINFO hub: tick {chip}\n```\n<!-- /pill:paste:sp_a -->");
    let to = w.discussion(&launch, "");
    w.ok(w.member(), Command::ThreadSendAttached(attached(&to, &format!("{paste}\n\n for {chip}"))));
    let text = last(&w, &to).text;
    assert!(text.starts_with(&format!("{paste}\n\n for [outcome: \"Daily-Driver UX\"")), "{text}");
    let title = thread(&w, &to).title;
    assert!(title.starts_with("INFO hub: tick") && !title.contains("pill:paste"), "{title}");

    let plain = w.discussion(&launch, "");
    let words = "<!-- pill:paste:sp_a -->\nINFO hub: tick 1\nINFO hub: tick 2\n<!-- /pill:paste:sp_a -->";
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: plain.clone(), text: words.into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(last(&w, &plain).text, words, "kept as it was sent");
    assert_eq!(thread(&w, &plain).title, "INFO hub: tick 1");
}

/// A vault chip goes as the link the composer writes (`vaultLink`), nothing the hub resolves: a thread is named by what
/// the entry is called, else its name, sent either way, and the message keeps the link for the agent.
#[test]
fn a_vault_chip_names_a_thread_by_its_label() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "Daily-Driver UX");
    let card = "[vault: Travel card (TRAVEL_CARD)](pill-vault://TRAVEL_CARD)";

    for (words, title) in [
        (format!("Renew the plan with {card}"), "Renew the plan with Travel card"),
        ("Renew the plan with [vault: TRAVEL_CARD](pill-vault://TRAVEL_CARD)".to_owned(), "Renew the plan with TRAVEL_CARD"),
    ] {
        let to = w.discussion(&launch, "");
        w.ok(w.member(), Command::ThreadSend(ThreadText { thread: to.clone(), text: words.clone(), mentions: Vec::new(), execution_target: None, draft: None }));
        assert_eq!(last(&w, &to).text, words, "kept as it was sent");
        assert_eq!(thread(&w, &to).title, title);

        let to = w.discussion(&launch, "");
        w.ok(w.member(), Command::ThreadSendAttached(attached(&to, &words)));
        assert_eq!(thread(&w, &to).title, title);
    }

    // Beside a chip the hub does resolve.
    let to = w.discussion(&launch, "");
    w.ok(w.member(), Command::ThreadSendAttached(attached(&to, &format!("Pay for [[pill:ref:outcome:{outcome}]] with {card}"))));
    assert_eq!(thread(&w, &to).title, "Pay for Daily-Driver UX with Travel card");
}

#[test]
fn every_new_kind_resolves_inline_and_never_across_a_sealed_compartment() {
    let mut w = World::new();
    let ours = w.project("Daybreak");
    let theirs = w.project("Other client");
    let sealed: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Other client".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: theirs.clone(), compartment: Some(sealed) }));
    let here = w.discussion(&ours, "Plans");
    let our_wiki = wiki(&mut w, &ours, "conventions", "Conventions");
    let their_wiki = wiki(&mut w, &theirs, "secrets", "Their rules");
    let our_page = page(&mut w, &ours, "Launch plan");
    let their_page = page(&mut w, &theirs, "Their plan");
    let their_outcome = w.outcome(&theirs, "Their launch");
    // Ours, inline: each where it stands, with the tool that reads it.
    let a = attached(&here, &format!("Read [[pill:wiki:x]] [[pill:ref:wiki:{our_wiki}]] then [[pill:ref:page:{our_page}]]"));
    w.ok(w.member(), Command::ThreadSendAttached(a));
    let text = last(&w, &here).text;
    assert!(text.starts_with(&format!("Read [[pill:wiki:x]] [wiki: \"Conventions \\(conventions\\)\" ({our_wiki})](pill-ref://wiki/{our_wiki}) then [page: \"Launch plan\" ({our_page})](pill-ref://page/{our_page})")), "{text}");
    let json = block(&text);
    assert_eq!(json["refs"][0]["read_with"][0], "wiki_read");
    assert_eq!(json["refs"][1]["read_with"][0], "page_read");
    // Theirs, inline, into ours: as if it were not there, every kind.
    for (kind, id) in [("wiki", their_wiki.to_string()), ("page", their_page.to_string()), ("outcome", their_outcome.to_string()), ("project", theirs.to_string())] {
        let a = attached(&here, &format!("Look at [[pill:ref:{kind}:{id}]]"));
        let refused = w.refused(w.member(), Command::ThreadSendAttached(a));
        assert!(matches!(refused, Rejected::NotFound { .. }), "{kind}: {refused:?}");
    }
    // And one that is not there at all is refused the same way.
    let a = attached(&here, "Look at [[pill:ref:page:pag_01JZZZZZZZZZZZZZZZZZZZZZZZ]]");
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(a)), Rejected::NotFound { .. }));
}

#[test]
fn a_board_message_is_named_only_where_the_receiver_reads_that_board() {
    let mut w = World::new();
    let ours = w.project("Daybreak");
    let here = w.discussion(&ours, "Plans");
    // Agents post on the board; members steer them in their threads.
    w.ok(World::agent(&here), Command::BoardPost(BoardPostArgs { channel: Some("dev/hub".into()), body: "# Ship the beta\nDetails".into(), ..BoardPostArgs::default() }));
    let post = w.store.all::<BoardPost>().unwrap().into_iter().find(|p| p.project == ours).unwrap();
    w.ok(w.member(), Command::ThreadSendAttached(attached(&here, &format!("See [[pill:ref:board_post:{}]]", post.id))));
    let text = last(&w, &here).text;
    assert!(text.starts_with(&format!("See [board_post: \"#{} Ship the beta\" ({})](pill-ref://board_post/{})", post.seq, post.id, post.id)), "{text}");
    // A thread of no project reads no project's board.
    let home = w.thread(None, "Notes");
    let refused = w.refused(w.member(), Command::ThreadSendAttached(attached(&home, &format!("See [[pill:ref:board_post:{}]]", post.id))));
    assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
}

#[test]
fn files_the_hub_keeps_go_with_the_message_and_stand_where_they_were_put() {
    let mut w = World::new();
    let to = w.thread(None, "Review");
    let mut a = attached(&to, &format!("This [[pill:att:{SHOT}:shot.heic]] is off, and [[pill:file::/src/app.ts]] too"));
    a.attachments = vec![AttachmentId::parse(NOTES).unwrap()];
    // What the hub keeps of each, in the order first named (filled by the hub).
    a.stored = vec![kept(NOTES, "notes.pdf", "application/pdf", AttachmentClass::Pdf), kept(SHOT, "shot.heic", "image/heic", AttachmentClass::Image)];
    w.ok(w.member(), Command::ThreadSendAttached(a.clone()));
    let message = last(&w, &to);
    assert!(message.text.starts_with(&format!("This ![shot.heic ({SHOT})](pill-att://{SHOT}) is off, and [file: app.ts (/src/app.ts)](pill-file:////src/app.ts) too\n\nAttached:\n- The file \u{201C}notes.pdf\u{201D} ({NOTES}), application/pdf, goes with this message.\n\n```pill-attached\n")), "{}", message.text);
    let ids: Vec<String> = message.attachments.iter().map(|m| m.id.to_string()).collect();
    assert_eq!(ids, [NOTES, SHOT], "listed first, then as the words name them");
    let json = block(&message.text);
    assert_eq!(json["attachments"][1]["width"], 800);
    assert_eq!(json["attachments"][1]["inline"], true);
    assert!(json["attachments"][0].get("path").is_none());
    assert_eq!(json["files"][0]["path"], "/src/app.ts");
    // One the hub did not describe is refused: nothing it does not keep goes.
    let mut missing = a.clone();
    missing.stored.pop();
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(missing)), Rejected::Invalid { .. }));
    // Nor anything more than was named.
    let mut extra = a.clone();
    extra.stored.push(kept("att_01JD0000000000000000000013", "other.png", "image/png", AttachmentClass::Image));
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(extra)), Rejected::Invalid { .. }));
    // A node that is not there is refused.
    let mut far = attached(&to, "[[pill:file:nod_01JZZZZZZZZZZZZZZZZZZZZZZZ:/etc/hosts]]");
    far.text.push_str(" here");
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(far)), Rejected::NotFound { .. }));
}

#[test]
fn files_go_into_a_running_turn_with_a_steer() {
    let mut w = World::new();
    let to = w.thread(None, "Running");
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: to.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let mut a = attached(&to, &format!("And this [[pill:att:{SHOT}:shot.png]]"));
    a.steer = true;
    a.stored = vec![kept(SHOT, "shot.png", "image/png", AttachmentClass::Image)];
    let sent = w.ok(w.member(), Command::ThreadSendAttached(a));
    let steered = events_of(&sent.events, EventKind::ThreadSteered);
    assert_eq!(steered.len(), 1);
    let detail = &steered[0].detail;
    assert!(detail["text"].as_str().unwrap().starts_with(&format!("And this ![shot.png ({SHOT})](pill-att://{SHOT})")), "{detail}");
    let files: Vec<AttachmentMeta> = serde_json::from_value(detail["attachments"].clone()).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "/hub/uploads/ab/shot.png", "the hub routes it as a turn's message's");
}

#[test]
fn an_upload_is_what_the_hub_kept() {
    let mut w = World::new();
    let meta = kept(SHOT, "shot.png", "image/png", AttachmentClass::Image);
    let done = w.ok(w.member(), Command::AttachmentUpload(AttachmentUpload { raw: None, data: None, name: Some("shot.png".into()), mime: None, kept: Some(meta.clone()), digest: String::new(), upload_id: None, offset: None, done: None }));
    assert_eq!(done.output, Output::Attachment { id: meta.id.clone(), name: "shot.png".into(), mime: "image/png".into(), size: 1_234, class: AttachmentClass::Image, width: Some(800), height: Some(600) });
    assert_eq!(events_of(&done.events, EventKind::AttachmentKept).len(), 1);
    // Bytes never reach the record, and nothing kept is nothing.
    let refused = w.refused(w.member(), Command::AttachmentUpload(AttachmentUpload { raw: None, data: Some("aGk=".into()), name: None, mime: None, kept: Some(meta.clone()), digest: String::new(), upload_id: None, offset: None, done: None }));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    let refused = w.refused(w.member(), Command::AttachmentUpload(AttachmentUpload { raw: Some(pill_proto::client::RawBytes(b"hi".to_vec())), data: None, name: None, mime: None, kept: Some(meta.clone()), digest: String::new(), upload_id: None, offset: None, done: None }));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    let refused = w.refused(w.member(), Command::AttachmentUpload(AttachmentUpload { raw: None, data: None, name: None, mime: None, kept: None, digest: String::new(), upload_id: None, offset: None, done: None }));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    // Of any size: one past 25 MiB came in pieces, and is kept the same.
    let mut huge = meta.clone();
    huge.id = AttachmentId::parse("att_01JD0000000000000000000HGE").unwrap();
    huge.size = 500 << 20;
    let done = w.ok(w.member(), Command::AttachmentUpload(AttachmentUpload { raw: None, data: None, name: None, mime: None, kept: Some(huge.clone()), digest: String::new(), upload_id: Some("up-1".into()), offset: Some(0), done: Some(true) }));
    assert!(matches!(done.output, Output::Attachment { size, .. } if size == 500 << 20), "{:?}", done.output);
    assert!(pill_proto::attach::UPLOAD_MOST < huge.size, "past what one piece holds");
    // Empty, never.
    let mut empty = meta;
    empty.size = 0;
    let refused = w.refused(w.member(), Command::AttachmentUpload(AttachmentUpload { raw: None, data: None, name: None, mime: None, kept: Some(empty), digest: String::new(), upload_id: None, offset: None, done: None }));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
}

fn page_of(w: &mut World, thread: Option<&ThreadId>, project: Option<&ProjectId>, title: &str) -> PageId {
    made(&w.ok(
        w.member(),
        Command::PageCreate(PageCreate {
            retention_sources: Default::default(),
            id: None,
            project: project.cloned(),
            thread: thread.cloned(),
            title: title.into(),
            kind: "markdown".into(),
            content: None,
            blob: format!("sha256:{}", "ef".repeat(32)),
            inline: false,
        }),
    ))
}

fn approval(title: &str) -> AskRaise {
    AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: None,
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(PartKind::Approve.example()).expect("an example is a part")],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    }
}

fn raised(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("raising gave {other:?}"),
    }
}

/// A page is seen only where both its thread and its project are: one the
/// member filed on an open thread but in a sealed project is never named
/// on the open side (nor its project's name), and the sealed side never
/// sees the open thread's either; by a member or by a thread alike.
#[test]
fn a_page_is_seen_only_where_its_thread_and_its_project_both_are() {
    let mut w = World::new();
    let ours = w.project("Daybreak");
    let theirs = w.project("Other client");
    let sealed: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Other client".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: theirs.clone(), compartment: Some(sealed) }));
    let desk = w.thread(None, "Desk");
    let here = w.discussion(&ours, "Plans");
    let peer = w.discussion(&ours, "Copy");
    let there = w.discussion(&theirs, "Their plans");
    let open_page = page_of(&mut w, Some(&desk), Some(&ours), "Open plan");
    let split = page_of(&mut w, Some(&desk), Some(&theirs), "Their numbers");
    // Its thread and its project both open: named, by the member and by a thread.
    w.ok(w.member(), Command::ThreadSendAttached(attached(&here, &format!("See [[pill:ref:page:{open_page}]]"))));
    w.ok(World::agent(&peer), Command::ThreadSendAttached(attached(&here, &format!("See [[pill:ref:page:{open_page}]]"))));
    // An open thread's page in a sealed project: nothing on the open side...
    for sender in [w.member(), World::agent(&peer)] {
        let refused = w.refused(sender, Command::ThreadSendAttached(attached(&here, &format!("See [[pill:ref:page:{split}]]"))));
        assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
    }
    assert!(!last(&w, &here).text.contains("Other client"), "the sealed project's name never reaches the open side");
    // ...nor on the sealed side, where its open thread is not seen.
    let refused = w.refused(w.member(), Command::ThreadSendAttached(attached(&there, &format!("See [[pill:ref:page:{split}]]"))));
    assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
    let refused = w.refused(World::agent(&there), Command::ThreadSendAttached(attached(&there, &format!("Again [[pill:ref:page:{split}]]"))));
    assert!(matches!(refused, Rejected::NotFound { .. } | Rejected::Invalid { .. }), "{refused:?}");
}

/// An ask is seen as the thread that raised it is, and once that thread is
/// removed, by nobody's message: its sealed project is never fallen back
/// from to the workspace's reach.
#[test]
fn an_ask_of_a_removed_thread_is_named_nowhere() {
    let mut w = World::new();
    let ours = w.project("Daybreak");
    let theirs = w.project("Other client");
    let sealed: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Other client".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: theirs.clone(), compartment: Some(sealed) }));
    let here = w.discussion(&ours, "Plans");
    let peer = w.discussion(&ours, "Copy");
    let desk = w.thread(None, "Desk");
    let notes = w.thread(None, "Notes");
    let there = w.discussion(&theirs, "Their plans");
    let open_ask = raised(&w.ok(World::agent(&desk), Command::AskRaise(approval("Send the summary"))));
    let sealed_ask = raised(&w.ok(World::agent(&there), Command::AskRaise(approval("Send their numbers"))));
    // While its thread is there: named where that thread is seen.
    w.ok(w.member(), Command::ThreadSendAttached(attached(&notes, &format!("About [[pill:ref:ask:{open_ask}]]"))));
    assert!(last(&w, &notes).text.contains("[ask: \"Send the summary\""), "{}", last(&w, &notes).text);
    for sender in [w.member(), World::agent(&peer)] {
        let refused = w.refused(sender, Command::ThreadSendAttached(attached(&here, &format!("About [[pill:ref:ask:{sealed_ask}]]"))));
        assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
    }
    // Once its thread is removed: nowhere, open or sealed, member or thread.
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: there.clone() }.into()));
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: desk.clone() }.into()));
    for (sender, to, ask) in [(w.member(), &here, &sealed_ask), (World::agent(&peer), &here, &sealed_ask), (w.member(), &notes, &open_ask), (World::agent(&peer), &here, &open_ask)] {
        let refused = w.refused(sender, Command::ThreadSendAttached(attached(to, &format!("About [[pill:ref:ask:{ask}]]"))));
        assert!(matches!(refused, Rejected::NotFound { .. }), "{ask}: {refused:?}");
    }
}

#[test]
fn a_message_of_inline_chips_or_files_alone_keeps_its_list_line() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "Daily-Driver UX");
    let to = w.discussion(&launch, "Plans");
    w.ok(w.member(), Command::ThreadSendAttached(attached(&to, &format!("Ship [[pill:ref:outcome:{outcome}]]"))));
    let text = last(&w, &to).text;
    assert!(text.contains(")\n\nAttached:\n\n```pill-attached\n"), "{text}");
    let mut only = attached(&to, "");
    only.attachments = vec![AttachmentId::parse(NOTES).unwrap()];
    only.stored = vec![kept(NOTES, "notes.pdf", "application/pdf", AttachmentClass::Pdf)];
    w.ok(w.member(), Command::ThreadSendAttached(only));
    let text = last(&w, &to).text;
    assert!(text.starts_with(&format!("Attached:\n- The file \u{201C}notes.pdf\u{201D} ({NOTES}), application/pdf, goes with this message.\n\n```pill-attached\n")), "{text}");
}

fn notice(w: &mut World, by: Actor, project: Option<&ProjectId>, about: Option<&ThreadId>, text: &str) -> NoticeId {
    let post: NoticePost = serde_json::from_value(serde_json::json!({ "text": text, "project": project, "thread": about, "links": [{ "url": "https://example.com/notes", "title": "The notes" }] })).unwrap();
    made(&w.ok(by, Command::NoticePost(post)))
}

/// The owner's assistant thread, by an iMessage channel the assistant
/// answers on: its id.
fn owners_assistant(w: &mut World) -> ThreadId {
    const SENDBLUE: &str = "dev.pill.sendblue";
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:9009".into(),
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
            member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
            ..ChannelAdd::default()
        }),
    );
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread")
}

/// A notice is named by its first line in plain words, with where it
/// stands, the thread it is of, its words after its title and its links.
#[test]
fn a_notice_is_named_by_its_first_line_and_says_where_it_stands() {
    let mut w = World::new();
    let ours = w.project("Daybreak");
    let here = w.discussion(&ours, "Plans");
    let poster = w.discussion(&ours, "Copy");
    let told = notice(&mut w, World::agent(&poster), Some(&ours), None, "## **Shipped** the beta\n\n- see `notes`");
    w.ok(w.member(), Command::ThreadSendAttached(attached(&here, &format!("About [[pill:ref:notice:{told}]]"))));
    let text = last(&w, &here).text;
    assert!(text.starts_with(&format!("About [notice: \"Shipped the beta\" ({told})](pill-ref://notice/{told})")), "{text}");
    let r = block(&text)["refs"][0].clone();
    assert_eq!((r["kind"].as_str(), r["project"].as_str(), r["project_name"].as_str()), (Some("notice"), Some(ours.as_str()), Some("Daybreak")));
    assert_eq!(r["read_with"], serde_json::json!(["record_rows"]));
    assert_eq!(r["notice"], serde_json::json!({ "state": "active", "thread": poster, "preview": "see notes", "links": [{ "url": "https://example.com/notes", "title": "The notes" }] }));
    // Dismissed, it is still named, and says so. Listed, it is in the plain list.
    w.ok(w.member(), Command::NoticeDismiss(NoticeDismiss { notice: told.clone() }));
    let mut listed = attached(&here, "And this");
    listed.refs = vec![Reference { kind: RefKind::Notice, id: told.to_string().to_lowercase() }];
    w.ok(w.member(), Command::ThreadSendAttached(listed));
    let text = last(&w, &here).text;
    assert!(text.contains(&format!("- Reference to the notice \u{201C}Shipped the beta\u{201D} ({told}), in the project \u{201C}Daybreak\u{201D} ({ours}). Read it with `record_rows`.")), "{text}");
    assert_eq!(block(&text)["refs"][0]["notice"]["state"], "dismissed");
    // The hub's of a thread that crashed again and again, from before it
    // left out why: the thread it is sent to is not told why.
    let post: NoticePost = serde_json::from_value(serde_json::json!({
        "text": "\"Copy\" stopped picking up by itself after 3 crashes in a row with no progress (SECRET Mac went away). Send it a message to try again.",
        "key": format!("crash-spent:{poster}:7"), "project": ours, "thread": poster,
    })).unwrap();
    let spent: NoticeId = made(&w.hub(Command::NoticePost(post)).unwrap());
    w.ok(w.member(), Command::ThreadSendAttached(attached(&here, &format!("See [[pill:ref:notice:{spent}]]"))));
    let text = last(&w, &here).text;
    assert!(text.contains("stopped picking up by itself after 3 crashes"), "{text}");
    assert!(!text.contains("SECRET"), "{text}");
    // One that is not there is refused.
    let gone = w.refused(w.member(), Command::ThreadSendAttached(attached(&here, "See [[pill:ref:notice:ntc_01JZZZZZZZZZZZZZZZZZZZZZZZ]]")));
    assert!(matches!(gone, Rejected::NotFound { .. }), "{gone:?}");
}

/// What the owner's assistant posts about nothing is the owner's own: named
/// in its own conversation alone. Naming a thread or a project, it is told
/// to that work, the conversation it came from unnamed.
#[test]
fn an_assistants_notice_about_nothing_is_named_to_no_work() {
    let mut w = World::new();
    let ours = w.project("Daybreak");
    let here = w.discussion(&ours, "Plans");
    let desk = w.thread(None, "Desk");
    let mine = owners_assistant(&mut w);
    let private = notice(&mut w, World::agent(&mine), None, None, "The owner's private plans");
    let of_desk = notice(&mut w, World::agent(&mine), None, Some(&desk), "For the desk");
    let of_ours = notice(&mut w, World::agent(&mine), Some(&ours), None, "For the work");
    let send = |to: &ThreadId, id: &NoticeId| Command::ThreadSendAttached(attached(to, &format!("See [[pill:ref:notice:{id}]]")));
    for by in [w.member(), World::agent(&here)] {
        let refused = w.refused(by, send(&here, &private));
        assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Notice, private.as_str()) }, "refused as no notice");
    }
    assert!(thread(&w, &here).queued.is_empty(), "nothing of it is told");
    for (id, thread, project) in [(&of_desk, Some(&desk), None), (&of_ours, None, Some(&ours))] {
        w.ok(w.member(), send(&here, id));
        let text = last(&w, &here).text;
        let r = block(&text)["refs"][0].clone();
        assert_eq!((r["notice"]["thread"].as_str(), r["project"].as_str()), (thread.map(|t| t.as_str()), project.map(|p| p.as_str())), "{r}");
        assert!(!text.contains(mine.as_str()), "the conversation it came from is not named: {text}");
    }
    w.ok(w.member(), send(&mine, &private));
}

/// A notice that names no project is filed under that of the thread that
/// posted it, whatever thread it is about; a member's under that of the
/// thread it is about. As the Inbox files it (the app's `noticeProject.ts`).
#[test]
fn a_notice_is_filed_where_the_inbox_files_it() {
    let mut w = World::new();
    let ours = w.project("Daybreak");
    let here = w.discussion(&ours, "Plans");
    let work = w.discussion(&ours, "Copy");
    let desk = w.thread(None, "Desk");
    let member = w.member();
    for (by, about, want) in [(World::agent(&work), &desk, Some("Daybreak")), (World::agent(&desk), &work, None), (member.clone(), &work, Some("Daybreak"))] {
        let id = notice(&mut w, by, None, Some(about), "Done");
        w.ok(member.clone(), Command::ThreadSendAttached(attached(&here, &format!("See [[pill:ref:notice:{id}]]"))));
        let r = block(&last(&w, &here).text)["refs"][0].clone();
        assert_eq!((r["project_name"].as_str(), r["notice"]["thread"].as_str()), (want, Some(about.as_str())), "{r}");
    }
}

/// A notice crosses no sealed wall, either way, by the member or a thread:
/// a reference resolves exactly where the record lets the receiver name it
/// (`notice.withdraw`, by `setting::notice_sealed_from`), refused as one
/// that is not there.
#[test]
fn a_notice_is_named_only_where_the_receiver_sees_it() {
    let mut w = World::new();
    let ours = w.project("Daybreak");
    let theirs = w.project("Other client");
    let sealed: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Other client".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: theirs.clone(), compartment: Some(sealed) }));
    let here = w.discussion(&ours, "Plans");
    let peer = w.discussion(&ours, "Copy");
    let there = w.discussion(&theirs, "Their plans");
    let inside = w.discussion(&theirs, "Their copy");
    let desk = w.thread(None, "Desk");
    let member = w.member();
    let open_one = notice(&mut w, World::agent(&peer), Some(&ours), None, "Our numbers");
    let sealed_one = notice(&mut w, World::agent(&inside), Some(&theirs), None, "Their numbers");
    let about_sealed = notice(&mut w, member.clone(), None, Some(&there), "About their thread");
    let workspace = notice(&mut w, member.clone(), None, None, "The workspace's");
    let of_desk = notice(&mut w, World::agent(&desk), None, Some(&desk), "Desk's own");
    let all = [&open_one, &sealed_one, &about_sealed, &workspace, &of_desk];
    let named = |w: &mut World, to: &ThreadId, id: &NoticeId, by: Actor| -> bool {
        match w.send(by, Command::ThreadSendAttached(attached(to, &format!("See [[pill:ref:notice:{id}]]")))) {
            Ok(_) => true,
            Err(Rejected::NotFound { row }) => {
                assert_eq!(row, RowRef::new(RowKind::Notice, id.as_str()), "refused as no notice");
                false
            }
            Err(other) => panic!("{id}: {other:?}"),
        }
    };
    for (to, want) in [(&here, [true, false, false, true, true]), (&there, [false, true, true, false, false])] {
        for (id, want) in all.into_iter().zip(want) {
            assert_eq!(named(&mut w, to, id, member.clone()), want, "{id} to {to}");
        }
    }
    // By a thread of the same side: the same; never one it does not see itself.
    assert!(named(&mut w, &here, &open_one, World::agent(&peer)));
    assert!(!named(&mut w, &here, &sealed_one, World::agent(&peer)));
    assert!(named(&mut w, &there, &sealed_one, World::agent(&inside)));
    assert!(!named(&mut w, &there, &open_one, World::agent(&inside)));
    assert!(!last(&w, &here).text.contains("Other client"), "the sealed project's name never reaches the open side");
    // The record's guard says the same of each: what a thread may not name it may not withdraw, as no notice.
    for (thread, unseen) in [(&here, [&sealed_one, &about_sealed]), (&there, [&open_one, &workspace])] {
        for id in unseen {
            let refused = w.refused(World::agent(thread), Command::NoticeWithdraw(NoticeWithdraw { notice: id.clone(), note: "Old".into() }));
            assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Notice, id.as_str()) });
        }
    }
    // The thread that posted it removed: named in no thread, on either side.
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: peer.clone() }.into()));
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: inside.clone() }.into()));
    assert!(!named(&mut w, &here, &open_one, member.clone()), "its poster is gone");
    assert!(!named(&mut w, &there, &sealed_one, member), "its poster is gone");
}

/// A View on a project's sidebar (Home's when none), published by the member.
fn view(w: &mut World, project: Option<&ProjectId>, slug: &str, title: &str) -> SidebarPageId {
    let publish = SidebarPageUpsert {
        project: project.cloned(),
        home: project.is_none(),
        slug: Some(slug.into()),
        title: Some(title.into()),
        icon: Some("kanban".into()),
        bundle_sha256: format!("sha256:{:064x}", 7),
        ..Default::default()
    };
    match w.ok(w.member(), Command::SidebarPageUpsert(publish)).output {
        Output::SidebarPage { id, .. } => id,
        other => panic!("not a page: {other:?}"),
    }
}

/// A View is named by its title with the tools that read it, inline and
/// listed, hidden from the sidebar or not; of another project's, which the
/// thread's own tools refuse, it is told what it is and offered no tool.
#[test]
fn a_view_is_named_by_its_title_with_the_tools_that_read_it() {
    let mut w = World::new();
    let ours = w.project("Daybreak");
    let other = w.project("Nightfall");
    let here = w.discussion(&ours, "Plans");
    let board = view(&mut w, Some(&ours), "release-board", "Release board");
    w.ok(w.member(), Command::ThreadSendAttached(attached(&here, &format!("Fix [[pill:ref:view:{board}]] first"))));
    let text = last(&w, &here).text;
    assert!(text.starts_with(&format!("Fix [view: \"Release board\" ({board})](pill-ref://view/{board}) first")), "{text}");
    let r = block(&text)["refs"][0].clone();
    assert_eq!((r["kind"].as_str(), r["project"].as_str(), r["project_name"].as_str(), r["inline"].as_bool()), (Some("view"), Some(ours.as_str()), Some("Daybreak"), Some(true)), "{r}");
    assert_eq!(r["read_with"], serde_json::json!(["sidebar_page_read", "sidebar_page_diagnostics"]));

    // Hidden, it is still named. Listed (its id in any case), it is in the plain list.
    w.ok(w.member(), Command::SidebarPageArchive(SidebarPageOn { page: board.clone() }));
    let mut listed = attached(&here, "And this");
    listed.refs = vec![Reference { kind: RefKind::View, id: board.to_string().to_lowercase() }];
    w.ok(w.member(), Command::ThreadSendAttached(listed));
    let text = last(&w, &here).text;
    assert!(text.contains(&format!("- Reference to the view \u{201C}Release board\u{201D} ({board}), in the project \u{201C}Daybreak\u{201D} ({ours}). Read it with `sidebar_page_read` or `sidebar_page_diagnostics`.\n")), "{text}");

    // Home's is read by a project's thread too; another project's is not.
    let errands = view(&mut w, None, "errands", "Errands");
    let theirs = view(&mut w, Some(&other), "burn-down", "Burn-down");
    let mut both = attached(&here, "See");
    both.refs = [&errands, &theirs].map(|id| Reference { kind: RefKind::View, id: id.to_string() }).to_vec();
    w.ok(w.member(), Command::ThreadSendAttached(both));
    let text = last(&w, &here).text;
    let refs = block(&text)["refs"].clone();
    assert_eq!((refs[0]["title"].as_str(), refs[0].get("project"), refs[0]["read_with"][0].as_str()), (Some("Errands"), None, Some("sidebar_page_read")), "{refs}");
    assert_eq!((refs[1]["title"].as_str(), refs[1]["read_with"].clone()), (Some("Burn-down"), serde_json::json!([])), "{refs}");
    assert!(text.contains(&format!("- Reference to the view \u{201C}Burn-down\u{201D} ({theirs}), in the project \u{201C}Nightfall\u{201D} ({other}).\n")), "{text}");

    // One that is not there, and an id of another kind, are refused as no View.
    for id in ["spg_01JZZZZZZZZZZZZZZZZZZZZZZZ", here.as_str()] {
        let gone = w.refused(w.member(), Command::ThreadSendAttached(attached(&here, &format!("See [[pill:ref:view:{id}]]"))));
        assert_eq!(gone, Rejected::NotFound { row: RowRef::new(RowKind::SidebarPage, id) });
    }
}

/// A View crosses no sealed wall, either way, by the member or a thread, and
/// is refused as one that is not there; Home's is the open side's.
#[test]
fn a_view_is_named_only_where_the_receiver_sees_it() {
    let mut w = World::new();
    let ours = w.project("Daybreak");
    let theirs = w.project("Other client");
    let sealed: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Other client".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: theirs.clone(), compartment: Some(sealed) }));
    let here = w.discussion(&ours, "Plans");
    let peer = w.discussion(&ours, "Copy");
    let there = w.discussion(&theirs, "Their plans");
    let inside = w.discussion(&theirs, "Their copy");
    let desk = w.thread(None, "Desk");
    let open_one = view(&mut w, Some(&ours), "board", "Our board");
    let sealed_one = view(&mut w, Some(&theirs), "board", "Their numbers");
    let home_one = view(&mut w, None, "board", "Home board");
    let member = w.member();
    let named = |w: &mut World, to: &ThreadId, id: &SidebarPageId, by: Actor, listed: bool| -> bool {
        let mut a = attached(to, &if listed { "See".to_owned() } else { format!("See [[pill:ref:view:{id}]]") });
        if listed {
            a.refs = vec![Reference { kind: RefKind::View, id: id.to_string() }];
        }
        match w.send(by, Command::ThreadSendAttached(a)) {
            Ok(_) => true,
            Err(Rejected::NotFound { row }) => {
                assert_eq!(row, RowRef::new(RowKind::SidebarPage, id.as_str()), "refused as no View");
                false
            }
            Err(other) => panic!("{id}: {other:?}"),
        }
    };
    for listed in [false, true] {
        for (to, want) in [(&here, [true, false, true]), (&there, [false, true, false]), (&desk, [true, false, true])] {
            for (id, want) in [&open_one, &sealed_one, &home_one].into_iter().zip(want) {
                assert_eq!(named(&mut w, to, id, member.clone(), listed), want, "{id} to {to}, listed {listed}");
            }
        }
    }
    // By a thread: what both it and the receiver see, and never across the wall.
    assert!(named(&mut w, &here, &open_one, World::agent(&peer), false));
    assert!(!named(&mut w, &here, &sealed_one, World::agent(&peer), false));
    assert!(named(&mut w, &there, &sealed_one, World::agent(&inside), false));
    assert!(!named(&mut w, &there, &open_one, World::agent(&inside), false));
    assert!(!named(&mut w, &there, &home_one, World::agent(&inside), false));
    for thread_id in [&here, &desk] {
        assert!(thread(&w, thread_id).queued.iter().all(|m| !m.text.contains("Their numbers") && !m.text.contains("Other client")), "nothing sealed is told to the open side");
    }
    assert!(thread(&w, &there).queued.iter().all(|m| !m.text.contains("Our board") && !m.text.contains("Home board")), "nor the open side's to the sealed one");
}
