//! Pictures a thread's reply names by a path where it runs are kept by the
//! hub once its turn ends (`pill_hub::reply_media`), so they still show
//! once its machine or cloud sandbox is away and the file is gone. A
//! picture cut across two streamed pieces is found whole and kept, its
//! path left as written; one whole in a piece is said again in place
//! naming the kept file (`pill-att://<id>`), no text moving between
//! pieces and every piece keeping its number. A file named as a picture
//! that is none is left as it was, its neighbours kept still. An SVG
//! (which `attachment.picture` never draws) keeps its path in the reply.
//! An app that drew the reply before it was said again still reads each
//! path, from what was kept, once the machine is away or the file is gone
//! from it (a piece of it at a time too); never past a refusal. A later
//! turn's new picture at the same path is kept apart, the earlier turn's
//! untouched. A thread moved since (to another project, or into one
//! from none) is still the member's to read so. A contact's conversation
//! never reads the owner's kept picture, by either way. A forgotten thread keeps none: its rows and
//! its kept files go.
//!
//! Run with `cargo test -p pill-hub --test asks reply_media_snapshot::`.

use crate::common;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::pictures::{base64_decode, base64_encode};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::transcript::EntryBody;
use pill_proto::wire::{FilePiece, HubFrame, NodeFrame, ReadFile, StartTurn, TurnOutcome};
use pill_proto::{IdGen, NodeId, ThreadId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;

/// The smallest PNG there is: one transparent pixel.
const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89,
];
const SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"><rect width=\"1\" height=\"1\"/></svg>";
/// Named as a picture, and a page of text.
const FAKE: &[u8] = b"<!doctype html><h1>404 Not Found</h1>";

/// A picture whole in one streamed piece, kept and named by its kept file.
fn whole_pixel() -> Vec<u8> {
    let mut bytes = PIXEL.to_vec();
    bytes.extend_from_slice(b"whole in one piece");
    bytes
}

/// A thread of no project's picture.
fn loose_pixel() -> Vec<u8> {
    let mut bytes = PIXEL.to_vec();
    bytes.extend_from_slice(b"kept with no project");
    bytes
}

fn second_pixel() -> Vec<u8> {
    let mut bytes = PIXEL.to_vec();
    bytes.extend_from_slice(b"the second take");
    bytes
}

fn read_of(frame: &HubFrame) -> Option<ReadFile> {
    match frame {
        HubFrame::ReadFile(order) => Some(order.clone()),
        _ => None,
    }
}

fn turn_for<'a>(thread: &'a ThreadId) -> impl Fn(&HubFrame) -> Option<StartTurn> + 'a {
    move |frame| match frame {
        HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
        _ => None,
    }
}

/// Answers `reads` reads on the stand-in machine from `files`, by the end
/// of each path: one it holds nothing at is not there. The paths read.
async fn serve(node: &mut StandIn, files: &HashMap<&str, Vec<u8>>, reads: usize) -> Vec<String> {
    let mut paths = Vec::new();
    for _ in 0..reads {
        let order = node.until("a read on the machine", read_of).await;
        let piece = match files.iter().find(|(end, _)| order.path.ends_with(*end)) {
            Some((_, bytes)) => {
                let start = (order.offset as usize).min(bytes.len());
                let end = start.saturating_add(order.length.unwrap_or(u64::MAX).min(usize::MAX as u64) as usize).min(bytes.len());
                let chunk = &bytes[start..end];
                FilePiece { id: order.id.clone(), path: order.path.clone(), offset: start as u64, size: bytes.len() as u64, base64: Some(base64_encode(chunk)), length: chunk.len() as u64, ..FilePiece::default() }
            }
            None => FilePiece { id: order.id.clone(), path: order.path.clone(), error: Some(format!("{}: No such file or directory (os error 2)", order.path)), ..FilePiece::default() },
        };
        paths.push(order.path.clone());
        node.send(&NodeFrame::FilePiece(piece)).await;
    }
    paths
}

fn read(client: &mut Client, name: &str, args: Value) -> Result<Value, Value> {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    if answer["ok"] == true {
        Ok(answer["result"].clone())
    } else {
        Err(answer)
    }
}

/// The text each piece of `thread` says, by its number, and every number
/// it holds.
fn texts(hub: &Hub, thread: &ThreadId) -> (HashMap<u64, String>, Vec<u64>) {
    let pieces = hub.transcripts.read(thread, 0, 500, false).unwrap();
    let seqs = pieces.iter().map(|p| p.seq).collect();
    let texts = pieces
        .into_iter()
        .filter_map(|p| match p.entry {
            Some(EntryBody::Text { text }) => Some((p.seq, text)),
            _ => None,
        })
        .collect();
    (texts, seqs)
}

/// Waits until piece `seq` of `thread` names a kept file, and gives its text.
async fn until_kept(hub: &Hub, thread: &ThreadId, seq: u64) -> String {
    for _ in 0..300 {
        if let Some(text) = texts(hub, thread).0.get(&seq).filter(|t| t.contains("pill-att://")) {
            return text.clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("piece {seq} never named a kept file: {:?}", texts(hub, thread).0);
}

/// The kept ids a text names, in order.
fn kept_in(text: &str) -> Vec<String> {
    text.match_indices("pill-att://").map(|(at, _)| text[at + "pill-att://".len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect()).collect()
}

/// A member's read of `thread`'s file at `path` (as the app reads a
/// picture it drew), whole: its bytes, or why not.
async fn member_reads(hub: &Hub, thread: &ThreadId, path: &str) -> Result<Vec<u8>, String> {
    member_reads_at(hub, thread, path, 0, 1 << 20).await
}

/// [`member_reads`], `length` bytes from `offset` on (a piece of it).
async fn member_reads_at(hub: &Hub, thread: &ThreadId, path: &str, offset: u64, length: u64) -> Result<Vec<u8>, String> {
    let files = hub.way.files().expect("the hub reads files").clone();
    let wanted = pill_proto::client::Wanted::File { node: None, place: None, project: None, path: path.into(), offset, length: Some(length), thread: Some(thread.clone()) };
    match files.read(&hub.record, wanted).await? {
        pill_sync::Read::Piece(piece) => {
            if let Some(why) = piece.error {
                return Err(why);
            }
            match (piece.text, piece.base64) {
                (Some(text), _) => Ok(text.into_bytes()),
                (None, Some(b64)) => base64_decode(&b64),
                (None, None) => Ok(Vec::new()),
            }
        }
        _ => Err("not a piece".into()),
    }
}

fn picture_of(member: &mut Client, att: &str, thread: &ThreadId) -> Result<Vec<u8>, Value> {
    let picture = read(member, "attachment.picture", json!({ "attachment": att, "thread": thread }))?;
    Ok(base64_decode(picture["bytes_b64"].as_str().unwrap()).unwrap())
}

const SENDBLUE: &str = "dev.pill.sendblue";

fn at(kind: &str, address: &str) -> pill_proto::ChannelAddress {
    pill_proto::ChannelAddress { kind: kind.into(), address: address.into() }
}

async fn apply(hub: &Hub, id: &str, actor: pill_proto::Actor, command: pill_proto::Command) -> pill_proto::Applied {
    hub.record.apply(pill_proto::Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

/// A contact who wrote on the owner's assistant line, approved, and their
/// conversation's thread (as `tool_surface` makes one).
async fn contact_thread(hub: &Hub, owner: &pill_proto::MemberId) -> ThreadId {
    use pill_proto::command::*;
    use pill_proto::*;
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
    apply(hub, "plugin", Actor::Hub, Command::HubPluginBuiltIn(plugin)).await;
    let me = Actor::Member { member: owner.clone() };
    let line = ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", "+15550100")), ..ChannelAdd::default() };
    apply(hub, "line", me.clone(), Command::ChannelAdd(line)).await;
    let place = PlaceAdd { region: None, reach: None, kind: PlaceKind::Node, id: None, keeps_idle: None, updates: None, provider: String::new(), name: "Guests".into(), location: Where::Here, at_once: 4, when_full: WhenFull::Queue };
    let place: PlaceId = match apply(hub, "place", me.clone(), Command::PlaceAdd(place)).await.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let phone = "+15550123";
    apply(hub, "hi", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", phone), "hi it's Noor".to_owned(), 1))).await;
    let request = hub.record.read(move |store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == phone).unwrap().id)).await.unwrap();
    let approve = ContactApprove { request, access: AccessChoice::preset(Tier::Trusted), runs_at: Some(RunsAt::Place(place)), name: Some("Noor".into()), contact: None, confirm_preapproval: false, messages: Vec::new(), change_access: false };
    apply(hub, "approve", me, Command::AssistantContactApprove(approve)).await;
    hub.record
        .read(move |store| {
            let contact = store.all::<Contact>()?.into_iter().find(|c| c.name == "Noor").unwrap().id;
            Ok(store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).unwrap().id)
        })
        .await
        .unwrap()
}

/// How many paths and attachments `thread` keeps on disk, read past the
/// store.
fn kept_rows(hub: &Hub, thread: &ThreadId) -> (i64, i64) {
    let conn = rusqlite::Connection::open(hub.config.transcripts_path()).unwrap();
    let count = |table: &str| conn.query_row(&format!("SELECT count(*) FROM {table} WHERE thread = ?1"), [thread.as_str()], |row| row.get(0)).unwrap();
    (count("thread_kept_image"), count("thread_kept_att"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reply_media_pictures_a_reply_names_are_kept_past_its_machine() {
    let scratch = Scratch::new("reply-media-snapshot");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    member.harness("a-harness");
    let project = member.created("project.create", json!({ "name": "Brand" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    wait("the node, connected", SOON, || (member.get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));
    let designer = thread_id(&member.created("thread.create", json!({ "project": project, "title": "Landing page", "folder": "/work/brand", "harness": "a-harness" })));
    let mut files: HashMap<&str, Vec<u8>> = HashMap::from([("/omp-designs/s1.png", PIXEL.to_vec()), ("/logo.svg", SVG.to_vec()), ("/fake.png", FAKE.to_vec()), ("/whole.png", whole_pixel())]);

    // Turn 1: a picture cut across two streamed pieces, an SVG, a fake
    // picture, one whole in a piece, and pictures in code (never read).
    member.done("thread.send", json!({ "thread": designer, "text": "Show me the shots" }));
    let turn = node.until("the first turn", turn_for(&designer)).await;
    node.applied(&turn.id).await;
    let said: [&str; 3] = [
        "Here: ![Shot](omp-",
        "designs/s1.png \"Hero\") and ![Logo](logo.svg) and ![Fake](fake.png) and ![Whole](whole.png \"W\")\n",
        "`![code](code.png)`\n```\n![fenced](fenced.png)\n```\n",
    ];
    node.send(&NodeFrame::Entry(mark_piece(&designer, 1, started()))).await;
    for (n, words) in said.iter().enumerate() {
        node.send(&NodeFrame::Entry(text_piece(&designer, 2 + n as u64, 1, n + 1 < said.len(), words))).await;
    }
    node.send(&NodeFrame::Entry(mark_piece(&designer, 5, ended(TurnOutcome::Completed)))).await;
    let read_paths = serve(&mut node, &files, 4).await;
    assert_eq!(read_paths, ["/work/brand/omp-designs/s1.png", "/work/brand/logo.svg", "/work/brand/fake.png", "/work/brand/whole.png"], "each local picture read once, in its folder, none in code");
    let piece = until_kept(&hub, &designer, 3).await;
    let whole = kept_in(&piece);
    assert_eq!(whole.len(), 1, "{piece}");
    let whole = whole[0].clone();
    // Each piece said again in place, none moving text to another: the
    // picture cut across two keeps its path; the whole one names its kept
    // file; the rest as they were.
    assert_eq!(piece, format!("designs/s1.png \"Hero\") and ![Logo](logo.svg) and ![Fake](fake.png) and ![Whole](pill-att://{whole} \"W\")\n"));
    let (said_now, seqs) = texts(&hub, &designer);
    assert_eq!((said_now[&2].as_str(), said_now[&4].as_str()), (said[0], said[2]), "the other pieces say what they said");
    assert!((1..=5).all(|seq| seqs.contains(&seq)), "every piece keeps its number: {seqs:?}");
    assert_eq!(picture_of(&mut member, &whole, &designer).expect("the kept picture shows"), whole_pixel());
    // Q5: noted as made in the thread that replied, as it was kept.
    let noted = pill_hub::attachments::made_in(&data.join("uploads"), &pill_proto::AttachmentId::parse(&whole).unwrap());
    assert_eq!(noted.as_deref(), Some(designer.as_str()), "a reply's picture, noted as made in its thread");
    let kept_image = |path: &str| hub.transcripts.kept_image_for_thread(&designer, path).unwrap().map(|id| id.to_string());
    let shot_v1 = kept_image("omp-designs/s1.png").expect("cut across two pieces, kept still");
    assert_eq!(picture_of(&mut member, &shot_v1, &designer).unwrap(), PIXEL);
    assert!(kept_image("logo.svg").is_some(), "the SVG kept, though left by its path");
    assert_eq!(kept_image("fake.png"), None, "a page named as a picture is never kept");
    assert_eq!(kept_image("whole.png").as_deref(), Some(whole.as_str()));

    // Turn 2: a new take at the same path, kept apart; turn 1's still
    // shows.
    files.insert("/omp-designs/s1.png", second_pixel());
    member.done("thread.send", json!({ "thread": designer, "text": "Again" }));
    let turn = node.until("the second turn", turn_for(&designer)).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&designer, 6, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&designer, 7, 2, false, "Retaken: ![Shot](./omp-designs/s1.png)"))).await;
    node.send(&NodeFrame::Entry(mark_piece(&designer, 8, ended(TurnOutcome::Completed)))).await;
    serve(&mut node, &files, 1).await;
    let said2 = until_kept(&hub, &designer, 7).await;
    let shot_v2 = kept_in(&said2)[0].clone();
    assert_ne!(shot_v2, shot_v1, "a new take, a new kept file");
    assert_eq!(kept_in(&texts(&hub, &designer).0[&3]), std::slice::from_ref(&whole), "turn 1 names its own still");
    assert_eq!(picture_of(&mut member, &shot_v1, &designer).unwrap(), PIXEL);
    assert_eq!(picture_of(&mut member, &shot_v2, &designer).unwrap(), second_pixel());

    // A thread of no project keeps its reply's picture too.
    let loose = thread_id(&member.created("thread.create", json!({ "title": "Loose ends", "folder": "/work/brand", "harness": "a-harness" })));
    files.insert("/loose.png", loose_pixel());
    member.done("thread.send", json!({ "thread": loose, "text": "And yours" }));
    let turn = node.until("the loose thread's turn", turn_for(&loose)).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&loose, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&loose, 2, 1, false, "Mine: ![L](loose.png)"))).await;
    node.send(&NodeFrame::Entry(mark_piece(&loose, 3, ended(TurnOutcome::Completed)))).await;
    serve(&mut node, &files, 1).await;
    until_kept(&hub, &loose, 2).await;

    // The machine still there, the file gone from it: it answers the read
    // with its error, and the read is answered from what was kept.
    files.clear();
    let (read, _) = tokio::join!(member_reads(&hub, &designer, "omp-designs/s1.png"), serve(&mut node, &files, 1));
    assert_eq!(read.expect("answered from what was kept"), second_pixel());
    // Refused for where it is: never answered from what was kept.
    let refusing = async {
        let order = node.until("a read on the machine", read_of).await;
        let piece = FilePiece { id: order.id.clone(), path: order.path.clone(), error: Some(format!("{} is outside the folders this may read", order.path)), ..FilePiece::default() };
        node.send(&NodeFrame::FilePiece(piece)).await;
    };
    let (read, _) = tokio::join!(member_reads(&hub, &designer, "omp-designs/s1.png"), refusing);
    assert!(read.is_err(), "a refusal stands: {:?}", read.map(|b| b.len()));

    // The machine away and every file gone with it: the kept pictures show,
    // and a path an app drew before the reply was said again reads from
    // what was kept (as written, `./`, inside the thread's folder, or a
    // piece of it at a time).
    drop(node);
    wait("the node, away", SOON, || (member.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));
    assert_eq!(picture_of(&mut member, &shot_v1, &designer).unwrap(), PIXEL);
    assert_eq!(member_reads(&hub, &designer, "omp-designs/s1.png").await.unwrap(), second_pixel(), "the newest take at that path");
    assert_eq!(member_reads(&hub, &designer, "./omp-designs/s1.png").await.unwrap(), second_pixel());
    assert_eq!(member_reads_at(&hub, &designer, "omp-designs/s1.png", 8, 8).await.unwrap(), second_pixel()[8..16], "a piece of it, from its offset");
    assert_eq!(member_reads(&hub, &designer, "/work/brand/logo.svg").await.unwrap(), SVG);
    assert_eq!(member_reads(&hub, &designer, "whole.png").await.unwrap(), whole_pixel());
    assert!(member_reads(&hub, &designer, "fake.png").await.is_err(), "never kept, so not there");
    assert!(member_reads(&hub, &designer, "other.png").await.is_err());

    // Moved since its pictures were kept (to another project, or filed into
    // one from none): still the member's to read from what was kept.
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    member.done("thread.move", json!({ "thread": designer, "project": elsewhere }));
    member.done("thread.move", json!({ "thread": loose, "project": project }));
    assert_eq!(member_reads(&hub, &designer, "omp-designs/s1.png").await.unwrap(), second_pixel(), "moved to another project");
    assert_eq!(member_reads(&hub, &designer, "logo.svg").await.unwrap(), SVG, "an SVG, by its path, moved");
    assert_eq!(member_reads(&hub, &loose, "loose.png").await.unwrap(), loose_pixel(), "filed into a project from none");

    // A contact's conversation never reads the owner's kept picture, even
    // with its path kept for it.
    let noor = contact_thread(&hub, &owner).await;
    {
        let conn = rusqlite::Connection::open(hub.config.transcripts_path()).unwrap();
        conn.execute("INSERT INTO thread_kept_image (thread, path, att_id, updated_at) VALUES (?1, 'omp-designs/s1.png', ?2, 1)", rusqlite::params![noor.as_str(), shot_v2]).unwrap();
    }
    assert_eq!(hub.transcripts.kept_image_for_thread(&noor, "omp-designs/s1.png").unwrap().map(|id| id.to_string()).as_deref(), Some(shot_v2.as_str()));
    let refused = member_reads(&hub, &noor, "omp-designs/s1.png").await;
    assert!(refused.as_ref().is_err(), "not the contact's to read: {:?}", refused.map(|b| b.len()));
    assert!(picture_of(&mut member, &shot_v2, &noor).is_err(), "never shown in the contact's conversation");

    // Forgotten: its kept pictures with it, rows and files, every take.
    assert_eq!(kept_rows(&hub, &designer), (3, 4), "three paths; four files kept, the first take too");
    let uploads = data.join("uploads");
    let kept_files: Vec<std::path::PathBuf> = [&shot_v1, &whole]
        .into_iter()
        .map(|att| pill_hub::attachments::recall(&uploads, &att.parse().unwrap()).expect("kept").path.into())
        .collect();
    assert!(kept_files.iter().all(|file| file.exists()));
    hub.transcripts.forget(&designer);
    hub.transcripts.flush().await;
    assert_eq!(hub.transcripts.kept_image_for_thread(&designer, "omp-designs/s1.png").unwrap(), None);
    assert_eq!(kept_rows(&hub, &designer), (0, 0));
    wait("its kept files, gone", SOON, || kept_files.iter().all(|file| !file.exists()).then_some(()));
    assert!(pill_hub::attachments::recall(&uploads, &shot_v1.parse().unwrap()).is_none());
}
