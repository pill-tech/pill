//! Asks v2, Slice 5a: a `file` part asks for uploads, and its answer hands
//! the files to the thread that asked.
//!
//! The hub fills in what shows each file named (`AnswerValue::Files`
//! `stored`: id, name, type and size, from `way_in`) and, beside the answer,
//! its whole record of each (`kept_files`); the record takes an answer only
//! when every id has exactly that. The ask keeps only what shows each file;
//! the files are queued whole with what the asker is told, so its next turn
//! stages them onto its machine. Never steered as words alone into a turn
//! that runs.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::TOLD;

fn file_part(id: &str, several: bool) -> NewPart {
    let mut part: NewPart = serde_json::from_value(serde_json::json!({
        "kind": "file", "question": "Upload the November statement", "accept": [".pdf"], "several": several
    }))
    .unwrap();
    part.id = Some(id.into());
    part
}

fn text_part(id: &str) -> NewPart {
    let mut part: NewPart = serde_json::from_value(PartKind::Text.example()).unwrap();
    part.id = Some(id.into());
    part
}

fn ask_for(thread: &ThreadId, title: &str, parts: Vec<NewPart>) -> AskRaise {
    AskRaise {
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
        brief: Brief { context: "The bookkeeping thread reconciles November and needs the bank's statement to go on.".into(), ..Default::default() },
        blocks: Vec::new(),
    }
}

/// A file as the hub keeps it.
fn kept(name: &str, mime: &str, size: u64) -> AttachmentMeta {
    let id: AttachmentId = format!("att_{}", ulid::Ulid::new()).parse().unwrap();
    AttachmentMeta { pages: None, encrypted: false,
        id: id.clone(),
        sha256: "ab".repeat(32),
        size,
        mime: mime.into(),
        declared_mime: None,
        name: name.into(),
        class: if mime == "application/pdf" { AttachmentClass::Pdf } else { AttachmentClass::Text },
        dims: None,
        runs_at: None,
        path: format!("attachments/{id}/{name}"),
        derivatives: Vec::new(),
    }
}

/// Files as the ask keeps them: every id with what shows it.
fn uploaded(files: &[&AttachmentMeta]) -> AnswerValue {
    AnswerValue::Files { files: files.iter().map(|m| m.id.clone()).collect(), stored: files.iter().map(|m| StoredFile::from(*m)).collect() }
}

fn whole(files: &[&AttachmentMeta]) -> Vec<AttachmentMeta> {
    files.iter().map(|m| (*m).clone()).collect()
}

fn answer(ask: &AskId, part: &str, value: AnswerValue) -> Command {
    answer_carrying(ask, part, value, Vec::new())
}

/// An answer with what the hub carries beside it: its whole record of each
/// file the asker is handed (`kept_files`).
fn answer_carrying(ask: &AskId, part: &str, value: AnswerValue, kept_files: Vec<AttachmentMeta>) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files, ask: ask.clone(), part: part.into(), value, through: "web".into(), note: String::new(), expect_rev: None })
}

/// An upload as the hub hands it on (`way_in`): what shows each file on
/// the answer, and its whole record of each beside it.
fn upload(ask: &AskId, part: &str, files: &[&AttachmentMeta]) -> Command {
    answer_carrying(ask, part, uploaded(files), whole(files))
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// The told messages waiting on a thread.
fn told(w: &World, thread: &ThreadId) -> Vec<QueuedMessage> {
    thread_row(w, thread).queued.into_iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).collect()
}

fn ids(attachments: &[AttachmentMeta]) -> Vec<AttachmentId> {
    attachments.iter().map(|m| m.id.clone()).collect()
}

/// A turn of the thread takes what waits for it, and ends.
fn take_turn(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let row = thread_row(w, thread);
    let turn = row.turn.clone().expect("a turn, running");
    let message = row.queued.last().map(|m| m.id.clone());
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message, sandbox_provider: None, sandbox_workspace: None, in_vm: false })).unwrap();
    for waiting in row.queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: waiting.id })).unwrap();
    }
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

/// A thread whose turn runs now.
fn running(w: &mut World, title: &str) -> ThreadId {
    let thread = w.thread(None, title);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    // The hub says the turn takes nothing queued (nothing was).
    let turn = thread_row(w, &thread).turn.expect("a turn, running");
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false })).unwrap();
    thread
}

#[test]
fn an_upload_answers_its_part_and_the_files_go_to_the_asker() {
    let mut w = World::new();
    let asker = w.thread(None, "November bookkeeping");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "The November statement", vec![file_part("p1", false)]))));
    let raised = w.ask(&ask);
    assert!(matches!(&raised.parts[0].spec, PartSpec::File { accept, several: false, .. } if accept == &[".pdf".to_owned()]));

    let statement = kept("wio-nov-2026.pdf", "application/pdf", 248_000);
    let answered = w.ok(w.member(), upload(&ask, "p1", &[&statement]));
    assert_eq!(events_of(&answered.events, EventKind::AskAnswered).len(), 1);
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Answered);
    // The ask keeps what shows it, so clients see it too; never where the
    // hub keeps it or its hash, which only the asker is handed.
    assert_eq!(row.parts[0].answer.as_ref().unwrap().value, uploaded(&[&statement]));
    let json = serde_json::to_value(&row).unwrap();
    let kept = &json["parts"][0]["answer"]["value"]["stored"][0];
    assert_eq!(*kept, serde_json::json!({ "id": statement.id.as_str(), "name": "wio-nov-2026.pdf", "mime": "application/pdf", "size": 248_000 }), "{json}");
    let text = json.to_string();
    assert!(!text.contains(&statement.path) && !text.contains(&statement.sha256), "never on the ask row: {text}");

    let told = told(&w, &asker);
    assert_eq!(told.len(), 1);
    assert!(told[0].text.contains("Upload the November statement: uploaded 1 file: wio-nov-2026.pdf (application/pdf, 243 KB)"), "{}", told[0].text);
    assert!(told[0].text.contains("The files uploaded come with this message."), "{}", told[0].text);
    assert_eq!(told[0].attachments, vec![statement]);
}

#[test]
fn an_answer_names_only_files_the_hub_filled_in() {
    let mut w = World::new();
    let asker = w.thread(None, "November bookkeeping");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "The statements", vec![file_part("p1", true)]))));
    let a = kept("a.pdf", "application/pdf", 120_000);
    let b = kept("b.csv", "text/csv", 4_000);
    // Not filled in by the hub: refused, saying how to upload.
    let bare = AnswerValue::Files { files: vec![a.id.clone()], stored: Vec::new() };
    let why = w.refused(w.member(), answer(&ask, "p1", bare)).to_string();
    assert!(why.contains("attachment.upload"), "{why}");
    // What it keeps of another file: refused.
    let other = AnswerValue::Files { files: vec![a.id.clone()], stored: vec![StoredFile::from(&b)] };
    assert!(w.refused(w.member(), answer(&ask, "p1", other)).to_string().contains(a.id.as_str()));
    // More than was named: refused.
    let more = AnswerValue::Files { files: vec![a.id.clone()], stored: vec![StoredFile::from(&a), StoredFile::from(&b)] };
    assert!(w.refused(w.member(), answer(&ask, "p1", more)).to_string().contains("never sent as `stored`"));
    // None, and the same file twice: refused by the part.
    let none = AnswerValue::Files { files: Vec::new(), stored: Vec::new() };
    assert!(w.refused(w.member(), answer(&ask, "p1", none)).to_string().contains("at least one file"));
    let twice = AnswerValue::Files { files: vec![a.id.clone(), a.id.clone()], stored: vec![StoredFile::from(&a), StoredFile::from(&a)] };
    assert!(w.refused(w.member(), answer(&ask, "p1", twice)).to_string().contains("duplicate file"));
    // What shows the file, without the hub's whole record of it beside the
    // answer: refused, never told without it.
    let why = w.refused(w.member(), answer(&ask, "p1", uploaded(&[&a]))).to_string();
    assert!(why.contains(a.id.as_str()) && why.contains("attachment.upload"), "{why}");
    // The hub's record of another file, or one that does not match what
    // shows it: refused.
    assert!(w.refused(w.member(), answer_carrying(&ask, "p1", uploaded(&[&a]), whole(&[&b]))).to_string().contains(a.id.as_str()));
    let renamed = AttachmentMeta { name: "other.pdf".into(), ..a.clone() };
    assert!(w.refused(w.member(), answer_carrying(&ask, "p1", uploaded(&[&a]), vec![renamed])).to_string().contains(a.id.as_str()));
    assert_eq!(w.ask(&ask).state, AskState::Open);
    assert!(told(&w, &asker).is_empty(), "nothing told of a refused answer");
    // Several files where the part takes several: taken, in order.
    w.ok(w.member(), upload(&ask, "p1", &[&a, &b]));
    let told = told(&w, &asker);
    assert!(told[0].text.contains("uploaded 2 files: a.pdf (application/pdf, 118 KB), b.csv (text/csv, 4 KB)"), "{}", told[0].text);
    assert_eq!(ids(&told[0].attachments), vec![a.id.clone(), b.id.clone()]);

    // One file only, where the part takes one.
    let single: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "One statement", vec![file_part("p1", false)]))));
    let why = w.refused(w.member(), upload(&single, "p1", &[&a, &b])).to_string();
    assert!(why.contains("takes one file"), "{why}");
    // Files answer only a file part; words still answer a file part.
    let words: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "Words", vec![text_part("p1")]))));
    assert!(w.refused(w.member(), upload(&words, "p1", &[&a])).to_string().contains("`text` part takes"));
    w.ok(w.member(), answer(&single, "p1", AnswerValue::Text { text: "The bank has not sent it yet.".into() }));
    assert_eq!(w.ask(&single).state, AskState::Answered);
}

/// A running asker is never steered the answer as words alone: the told
/// message waits in its queue, files and all, for its next turn.
#[test]
fn a_running_asker_gets_the_files_queued_never_steered() {
    let mut w = World::new();
    let asker = running(&mut w, "November bookkeeping");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "The statement", vec![file_part("p1", false)]))));
    let statement = kept("statement.pdf", "application/pdf", 2_400_000);
    let answered = w.ok(w.member(), upload(&ask, "p1", &[&statement]));
    assert!(events_of(&answered.events, EventKind::ThreadSteered).iter().all(|e| e.row.id != asker.as_str()), "never steered: {:?}", answered.events);
    let row = thread_row(&w, &asker);
    assert_eq!(row.state, ThreadState::Running);
    let told = told(&w, &asker);
    assert_eq!(told.len(), 1, "{:?}", row.queued);
    assert!(told[0].text.contains("statement.pdf (application/pdf, 2.3 MB)"), "{}", told[0].text);
    assert_eq!(told[0].attachments, vec![statement.clone()]);

    // An answer in words to another ask joins that message, which keeps
    // its files.
    let other: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "Which month?", vec![text_part("p1")]))));
    w.ok(w.member(), answer(&other, "p1", AnswerValue::Text { text: "November".into() }));
    let told = self::told(&w, &asker);
    assert_eq!(told.len(), 1);
    assert!(told[0].text.contains("November"));
    assert_eq!(told[0].attachments, vec![statement]);
}

/// What one thread is told waits as one message: files that came with
/// later answers join it, each once.
#[test]
fn answers_waiting_together_keep_each_file_once() {
    let mut w = World::new();
    let asker = w.thread(None, "November bookkeeping");
    let first: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "First", vec![file_part("p1", true)]))));
    let second: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "Second", vec![file_part("p1", true)]))));
    let a = kept("a.pdf", "application/pdf", 1_000);
    let b = kept("b.pdf", "application/pdf", 2_000);
    w.ok(w.member(), upload(&first, "p1", &[&a]));
    w.ok(w.member(), upload(&second, "p1", &[&a, &b]));
    let told = told(&w, &asker);
    assert_eq!(told.len(), 1);
    assert_eq!(ids(&told[0].attachments), vec![a.id.clone(), b.id.clone()]);

    // A batch tells each thread once, with every file each once.
    let other = w.thread(None, "December bookkeeping");
    let third: AskId = made(&w.ok(World::agent(&other), Command::AskRaise(ask_for(&other, "Third", vec![file_part("p1", true)]))));
    let fourth: AskId = made(&w.ok(World::agent(&other), Command::AskRaise(ask_for(&other, "Fourth", vec![file_part("p1", true)]))));
    let c = kept("c.pdf", "application/pdf", 3_000);
    let one = |ask: &AskId, value| OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "p1".into(), value, note: String::new(), expect_rev: None };
    let batch = w.ok(
        w.member(),
        Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: whole(&[&b, &c]), answers: vec![one(&third, uploaded(&[&b, &c])), one(&fourth, uploaded(&[&c]))], through: "web".into() }),
    );
    assert_eq!(batch.output, Output::Batch { answered: 2, left: 0, left_asks: Vec::new() });
    let told = self::told(&w, &other);
    assert_eq!(told.len(), 1);
    assert!(told[0].text.contains("Third") && told[0].text.contains("Fourth"), "{}", told[0].text);
    assert_eq!(ids(&told[0].attachments), vec![b.id.clone(), c.id.clone()]);
    // A batch with an unhydrated answer stands for none of it.
    let fifth: AskId = made(&w.ok(World::agent(&other), Command::AskRaise(ask_for(&other, "Fifth", vec![file_part("p1", true)]))));
    let bare = AnswerValue::Files { files: vec![c.id.clone()], stored: Vec::new() };
    w.refused(w.member(), Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![one(&fifth, bare)], through: "web".into() }));
    assert_eq!(w.ask(&fifth).state, AskState::Open);
}

/// A choice opens an upload: answered `upload`, the file part is asked and
/// required; answered otherwise, it is not, and the ask is answered.
#[test]
fn a_choice_opens_a_required_upload() {
    let mut w = World::new();
    let asker = w.thread(None, "November bookkeeping");
    let how: NewPart = serde_json::from_value(serde_json::json!({
        "id": "how", "kind": "choice", "question": "How do we get the statement?",
        "options": [
            {"id": "upload", "label": "I'll upload it", "consequence": "Reconciled today."},
            {"id": "bank", "label": "Fetch it from the bank", "consequence": "Takes a day."}
        ]
    }))
    .unwrap();
    let mut file = file_part("file", false);
    file.when = Some(serde_json::from_value(serde_json::json!({"selected": {"part": "how", "option": "upload"}})).unwrap());
    let raise = ask_for(&asker, "The statement", vec![how, file]);
    let skipped: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(raise.clone())));
    let chosen = |id: &str| AnswerValue::Chosen { options: vec![id.into()] };
    // The file part is not asked until the choice opens it.
    let statement = kept("statement.pdf", "application/pdf", 900);
    assert!(w.refused(w.member(), upload(&skipped, "file", &[&statement])).to_string().contains("not active"));
    w.ok(w.member(), answer(&skipped, "how", chosen("bank")));
    assert_eq!(w.ask(&skipped).state, AskState::Answered);
    assert!(told(&w, &asker)[0].attachments.is_empty());

    let asker = w.thread(None, "December bookkeeping");
    let raise = AskRaise { thread: Some(asker.clone()), ..raise };
    let opened: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(raise)));
    w.ok(w.member(), answer(&opened, "how", chosen("upload")));
    assert_eq!(w.ask(&opened).state, AskState::Open, "the upload is required now");
    w.ok(w.member(), upload(&opened, "file", &[&statement]));
    assert_eq!(w.ask(&opened).state, AskState::Answered);
    assert_eq!(told(&w, &asker)[0].attachments, vec![statement]);
}

/// An optional upload answered after the ask was: the asker hears that
/// part alone, files and all. Taken back, it is told so, and handed
/// nothing again.
#[test]
fn a_late_optional_upload_is_told_and_taking_it_back_hands_nothing_again() {
    let mut w = World::new();
    let asker = w.thread(None, "November bookkeeping");
    let mut extra = file_part("extra", true);
    extra.required = false;
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "The statement", vec![text_part("p1"), extra]))));
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Text { text: "Spring sale".into() }));
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    let receipt = kept("receipt.pdf", "application/pdf", 512);
    w.ok(w.member(), upload(&ask, "extra", &[&receipt]));
    let told = told(&w, &asker);
    assert_eq!(told.len(), 1);
    assert!(told[0].text.contains("more of your ask"), "{}", told[0].text);
    assert!(told[0].text.contains("uploaded 1 file: receipt.pdf (application/pdf, 1 KB)"), "{}", told[0].text);
    assert_eq!(told[0].attachments, vec![receipt.clone()]);

    // Its turn takes that message; the member takes the upload back.
    take_turn(&mut w, &asker);
    assert!(self::told(&w, &asker).is_empty());
    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "extra".into() }));
    let told = self::told(&w, &asker);
    assert_eq!(told.len(), 1);
    assert!(told[0].text.contains("took back") && told[0].text.contains("receipt.pdf"), "{}", told[0].text);
    assert!(told[0].attachments.is_empty(), "nothing handed again: {:?}", told[0].attachments);
}

/// An open ask is updated with an upload added, then rewritten: each is
/// checked as a raised part is.
#[test]
fn an_update_adds_and_rewrites_an_upload() {
    let mut w = World::new();
    let asker = w.thread(None, "November bookkeeping");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "The statement", vec![text_part("p1")]))));
    let update = |add: Vec<NewPart>, replace: Vec<NewPart>| {
        Command::AskUpdate(AskUpdate {
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            ask: ask.clone(),
            reason: "The bank sends the statement as a file now.".into(),
            title: None,
            brief: None,
            blocks: None,
            add_parts: add,
            replace_parts: replace,
            remove_parts: Vec::new(),
        })
    };
    let mut bad = file_part("p2", false);
    bad.spec = PartSpec::File { question: "Upload it".into(), accept: vec![".pdf .csv".into()], several: false };
    let Rejected::AskRefused { parts } = w.refused(World::agent(&asker), update(vec![bad], Vec::new())) else { panic!("refused as a part") };
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].kind, PartKind::File);
    assert!(parts[0].missing.iter().any(|m| m.contains("`accept` entry")), "{:?}", parts[0].missing);
    w.ok(World::agent(&asker), update(vec![file_part("p2", false)], Vec::new()));
    assert!(matches!(w.ask(&ask).part("p2").unwrap().spec, PartSpec::File { several: false, .. }));
    let mut several = file_part("p2", true);
    several.spec = PartSpec::File { question: "Upload every statement".into(), accept: vec!["application/pdf".into(), "image/*".into()], several: true };
    w.ok(World::agent(&asker), update(Vec::new(), vec![several]));
    let a = kept("a.pdf", "application/pdf", 10);
    let b = kept("b.png", "image/png", 20);
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Text { text: "Both months".into() }));
    w.ok(w.member(), upload(&ask, "p2", &[&a, &b]));
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    let told = told(&w, &asker);
    assert!(told.iter().any(|m| m.text.contains("Upload every statement: uploaded 2 files")), "{told:?}");
    assert_eq!(told.iter().flat_map(|m| ids(&m.attachments)).collect::<Vec<_>>(), vec![a.id, b.id]);
}

/// An upload taken back while its asker's turn runs: the files never
/// reach its next turn. Uploaded again, only the new file does.
#[test]
fn a_running_askers_waiting_message_loses_a_taken_back_upload() {
    let mut w = World::new();
    let asker = running(&mut w, "November bookkeeping");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "The statement", vec![file_part("p1", false)]))));
    let first = kept("wrong-month.pdf", "application/pdf", 3_000);
    w.ok(w.member(), upload(&ask, "p1", &[&first]));
    assert_eq!(told(&w, &asker)[0].attachments, vec![first.clone()]);
    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "p1".into() }));
    let waiting = told(&w, &asker);
    assert_eq!(waiting.len(), 1, "the take-back joins the waiting message");
    assert!(waiting[0].attachments.is_empty(), "taken back, never handed: {:?}", waiting[0].attachments);
    assert!(waiting[0].text.contains("took back"), "{}", waiting[0].text);
    let second = kept("november.pdf", "application/pdf", 4_000);
    w.ok(w.member(), upload(&ask, "p1", &[&second]));
    let waiting = told(&w, &asker);
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].attachments, vec![second], "only the upload that stands");
}

/// A later answer that closes the branch an upload was asked on clears it:
/// the asker's waiting message no longer hands its files. A file another
/// standing answer still hands stays.
#[test]
fn a_closed_branch_takes_its_upload_out_of_what_waits() {
    let mut w = World::new();
    let asker = running(&mut w, "November bookkeeping");
    let mut extra = file_part("extra", true);
    extra.required = false;
    extra.when = Some(serde_json::from_value(serde_json::json!({"not": {"answered": {"part": "skip"}}})).unwrap());
    let mut skip = text_part("skip");
    skip.required = false;
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "The statements", vec![text_part("main"), extra, skip]))));
    let other: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "The receipts", vec![file_part("p1", true)]))));
    let shared = kept("shared.pdf", "application/pdf", 1_000);
    let only = kept("only-here.pdf", "application/pdf", 2_000);
    w.ok(w.member(), answer(&ask, "main", AnswerValue::Text { text: "Both months".into() }));
    w.ok(w.member(), upload(&ask, "extra", &[&shared, &only]));
    w.ok(w.member(), upload(&other, "p1", &[&shared]));
    assert_eq!(ids(&told(&w, &asker)[0].attachments), vec![shared.id.clone(), only.id.clone()]);
    // Answering `skip` closes the branch `extra` was asked on.
    w.ok(w.member(), answer(&ask, "skip", AnswerValue::Text { text: "No extra statements".into() }));
    assert!(w.ask(&ask).part("extra").unwrap().answer.is_none(), "the branch's answer is cleared");
    let waiting = told(&w, &asker);
    assert_eq!(waiting.len(), 1);
    assert!(waiting[0].text.contains("no longer hold"), "{}", waiting[0].text);
    assert_eq!(ids(&waiting[0].attachments), vec![shared.id], "the receipts' answer still hands the shared file");
}

/// `thread.respond` never takes an upload: what it says the files are
/// would be the caller's, not the hub's.
#[test]
fn thread_respond_refuses_uploaded_files() {
    let mut w = World::new();
    let asker = w.thread(None, "November bookkeeping");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "The statement", vec![file_part("p1", false)]))));
    let forged = kept("forged.exe", "application/x-msdownload", 1);
    let respond = Command::ThreadRespond(ThreadRespond {
        kept_files: Vec::new(),
        thread: asker.clone(),
        request: ask.to_string(),
        response: serde_json::json!({"kind": "files", "files": [forged.id.as_str()], "stored": [forged]}),
    });
    let why = w.refused(w.member(), respond).to_string();
    assert!(why.contains("`ask.answer`, not `thread.respond`"), "{why}");
    assert_eq!(w.ask(&ask).state, AskState::Open);
    assert!(w.ask(&ask).parts[0].answer.is_none());
    // Words still answer it there.
    let words = Command::ThreadRespond(ThreadRespond { kept_files: Vec::new(), thread: asker.clone(), request: ask.to_string(), response: serde_json::json!("Not yet") });
    w.ok(w.member(), words);
    let given = w.ask(&ask).parts[0].answer.clone().unwrap();
    assert_eq!(given.value, AnswerValue::Text { text: "Not yet".into() });
    assert!(told(&w, &asker)[0].text.contains("answered in words instead of uploading a file: \u{201c}Not yet\u{201d}"), "{}", told(&w, &asker)[0].text);
}

/// S5a follow-up: a file part answered by one command, and the ask
/// finished by another (another part answered, in `ask.answer`, a batch or
/// `thread.respond`). The ask keeps only what shows the file; the asker is
/// handed it whole from what the hub carries beside the command that
/// finishes the ask (`kept_files`), and a file the hub no longer keeps is
/// named, never handed.
#[test]
fn a_file_answered_before_the_ask_is_finished_is_handed_whole_when_it_is() {
    #[derive(Clone, Copy, Debug)]
    enum Finish {
        Answer,
        Batch,
        Respond,
    }
    for finish in [Finish::Answer, Finish::Batch, Finish::Respond] {
        for still_kept in [true, false] {
            let mut w = World::new();
            let asker = w.thread(None, "November bookkeeping");
            let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "The statement", vec![file_part("p1", false), text_part("p2")]))));
            let statement = kept("statement.pdf", "application/pdf", 248_000);
            w.ok(w.member(), upload(&ask, "p1", &[&statement]));
            assert_eq!(w.ask(&ask).state, AskState::Open);
            assert!(told(&w, &asker).is_empty(), "not told until the ask is answered");
            // What the hub carries beside the command that finishes it: the
            // file the first part uploaded, as long as it keeps it.
            let kept_files = if still_kept { whole(&[&statement]) } else { Vec::new() };
            let words = AnswerValue::Text { text: "Reconcile it today".into() };
            let finishing = match finish {
                Finish::Answer => answer_carrying(&ask, "p2", words, kept_files),
                Finish::Batch => Command::AskAnswerMany(AskAnswerMany {
                    retention_sources: Default::default(),
                    kept_files,
                    answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "p2".into(), value: words, note: String::new(), expect_rev: None }],
                    through: "web".into(),
                }),
                Finish::Respond => Command::ThreadRespond(ThreadRespond { kept_files, thread: asker.clone(), request: ask.to_string(), response: serde_json::json!("Reconcile it today") }),
            };
            w.ok(w.member(), finishing);
            let row = w.ask(&ask);
            assert_eq!(row.state, AskState::Answered, "{finish:?}");
            let text = serde_json::to_string(&row).unwrap();
            assert!(!text.contains(&statement.path) && !text.contains(&statement.sha256), "{finish:?}: never on the ask row: {text}");
            let told = told(&w, &asker);
            assert_eq!(told.len(), 1, "{finish:?}");
            assert!(told[0].text.contains("uploaded 1 file: statement.pdf (application/pdf, 243 KB)"), "{finish:?}: {}", told[0].text);
            assert!(told[0].text.contains("Reconcile it today"), "{finish:?}: {}", told[0].text);
            if still_kept {
                assert_eq!(told[0].attachments, vec![statement.clone()], "{finish:?}: handed whole, path and all");
            } else {
                assert!(told[0].attachments.is_empty(), "{finish:?}: no longer kept, never handed: {:?}", told[0].attachments);
            }
        }
    }
}

/// A file part answered in a batch beside a part answered before: both of
/// the ask's files are handed whole, each once.
#[test]
fn a_batch_hands_the_files_it_uploads_and_those_answered_before() {
    let mut w = World::new();
    let asker = w.thread(None, "November bookkeeping");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "The statements", vec![file_part("p1", false), file_part("p2", true)]))));
    let first = kept("october.pdf", "application/pdf", 1_000);
    let second = kept("november.pdf", "application/pdf", 2_000);
    w.ok(w.member(), upload(&ask, "p1", &[&first]));
    let batch = Command::AskAnswerMany(AskAnswerMany {
        retention_sources: Default::default(),
        kept_files: whole(&[&second, &first]),
        answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "p2".into(), value: uploaded(&[&second, &first]), note: String::new(), expect_rev: None }],
        through: "web".into(),
    });
    w.ok(w.member(), batch);
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    let told = told(&w, &asker);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].attachments, vec![first, second], "each once, in the ask's order");
}

/// S5a follow-up, as SQLite keeps it: the `r_ask` row an upload writes
/// holds only what shows the file. A row written before (the hub's whole
/// record of each file, path, hash and derivatives) still reads, its ask is
/// still finished and handed the file the hub carries beside the command,
/// and it is written back trimmed.
#[test]
fn an_ask_row_keeps_only_what_shows_a_file_and_one_kept_before_is_written_back_trimmed() {
    static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("pill-ask-stored-trim-{}-{run}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut w = World::with(pill_record::SqliteStore::open(&path).expect("a store on a file opens"));
    let asker = w.thread(None, "November bookkeeping");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "The statement", vec![file_part("p1", false), text_part("p2")]))));
    let mut statement = kept("statement.pdf", "application/pdf", 248_000);
    statement.declared_mime = Some("application/x-pdf".into());
    statement.derivatives = vec![Derivative { purpose: "preview".into(), mime: "image/webp".into(), sha256: "cd".repeat(32), path: format!("attachments/{}/preview.webp", statement.id), size: 12 }];
    w.ok(w.member(), upload(&ask, "p1", &[&statement]));

    let raw = rusqlite::Connection::open(&path).expect("the store's file opens");
    let body = |raw: &rusqlite::Connection| -> serde_json::Value {
        let body: String = raw.query_row("SELECT body FROM r_ask WHERE id = ?", [ask.as_str()], |row| row.get(0)).unwrap();
        serde_json::from_str(&body).unwrap()
    };
    let trimmed = serde_json::json!({ "id": statement.id.as_str(), "name": "statement.pdf", "mime": "application/pdf", "size": 248_000 });
    let written = body(&raw);
    assert_eq!(written["parts"][0]["answer"]["value"]["stored"], serde_json::json!([trimmed.clone()]), "{written}");
    for internal in [statement.path.as_str(), statement.sha256.as_str(), "derivatives", "declared_mime", "kept_files", "\"path\"", "sha256"] {
        assert!(!written.to_string().contains(internal), "{internal} never kept on the ask row: {written}");
    }

    // As a hub before this kept it: the whole record of the file.
    let mut legacy = written;
    legacy["parts"][0]["answer"]["value"]["stored"] = serde_json::json!([serde_json::to_value(&statement).unwrap()]);
    for internal in ["path", "sha256", "declared_mime", "class", "derivatives"] {
        assert!(legacy["parts"][0]["answer"]["value"]["stored"][0].get(internal).is_some(), "the old row has {internal}");
    }
    raw.execute("UPDATE r_ask SET body = ? WHERE id = ?", rusqlite::params![legacy.to_string(), ask.as_str()]).unwrap();
    assert_eq!(w.ask(&ask).parts[0].answer.as_ref().unwrap().value, uploaded(&[&statement]), "the old row reads, its internals dropped");

    // Finished by the next part: the asker is handed the file whole from
    // what the hub carries, and the row is written back trimmed.
    w.ok(w.member(), answer_carrying(&ask, "p2", AnswerValue::Text { text: "The business account".into() }, whole(&[&statement])));
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    let told = told(&w, &asker);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].attachments, vec![statement.clone()], "handed whole, path and all");
    let rewritten = body(&raw);
    assert_eq!(rewritten["parts"][0]["answer"]["value"]["stored"], serde_json::json!([trimmed]), "{rewritten}");
    assert!(!rewritten.to_string().contains(&statement.path) && !rewritten.to_string().contains(&statement.sha256), "{rewritten}");
    drop(raw);
    drop(w);
    let _ = std::fs::remove_file(&path);
}
