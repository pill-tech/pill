//! Pictures a project's wiki keeps (`wiki.asset_upload`, `wiki.asset_list`,
//! `wiki.asset_read`), through the hub as a member's app and a thread's
//! tools reach it: bytes sent in base64 or read from the thread's own
//! machine by their path, found out by their bytes (an SVG only from a
//! file named `.svg`), held to 8 MiB (an SVG to 2 MiB), kept once on disk
//! by their hash, and read back only through an asset of a project the
//! caller may see: never another project's, never past a sealed
//! compartment, and refused alike whether it is another's or none.
//!
//! Run with `cargo test -p pill-hub --test memory wiki_assets::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::pictures::{base64_decode, base64_encode};
use pill_hub::wiki_assets::WikiAssets;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{FilePiece, HubFrame, NodeFrame, ReadFile};
use pill_proto::{IdGen, NodeId, ThreadId, WIKI_ASSET_PROJECT_MOST};
use serde_json::{json, Value};

/// The smallest PNG there is: one transparent pixel.
const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89,
];
const SVG: &[u8] = b"\xef\xbb\xbf<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" [<!ENTITY a \">\">]>\n<!-- the logo -->\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"><rect width=\"1\" height=\"1\"/></svg>";

fn read_of(frame: &HubFrame) -> Option<ReadFile> {
    match frame {
        HubFrame::ReadFile(order) => Some(order.clone()),
        _ => None,
    }
}

/// A client speaking as a thread, with the token the hub gave it.
fn as_thread(hub: &Hub, thread: &str, now: i64) -> Client {
    connect_thread(hub, &ThreadId::parse(thread).unwrap(), now)
}

fn read(client: &mut Client, name: &str, args: Value) -> Result<Value, Value> {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    if answer["ok"] == true {
        Ok(answer["result"].clone())
    } else {
        Err(answer)
    }
}

/// What a refusal says, in words.
fn said(refused: &Value) -> String {
    refused["error"].as_str().map(str::to_owned).unwrap_or_else(|| refused.to_string())
}

fn uploaded(result: &Value) -> Value {
    let output = result["output"].clone();
    assert_eq!(output["kind"], "wiki_asset", "{result}");
    output
}

fn ids(listed: &Value) -> Vec<String> {
    listed["assets"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_owned()).collect()
}

/// The files kept on disk, nothing partial among them.
fn kept_on_disk(data: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(data.join("wiki_assets")).map(|dir| dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wikis_pictures_are_kept_by_their_bytes_and_read_only_within_their_project() {
    let scratch = Scratch::new("wiki-assets");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    let brand = member.created("project.create", json!({ "name": "Brand" }));
    let other = member.created("project.create", json!({ "name": "Other" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let designer = member.created("thread.create", json!({ "project": brand, "title": "Brand guide", "folder": "/work/brand" }));
    let sealed_thread = member.created("thread.create", json!({ "project": client_a, "title": "Client A guide" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    wait("the node, connected", SOON, || (member.get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));

    // The member uploads a PNG in base64: kept under its hash, named by a
    // `pill-wiki-asset://` link, with a picture to paste into a page.
    let first = uploaded(&member.done("wiki.asset_upload", json!({ "project": brand, "data_base64": base64_encode(PIXEL), "filename": "pixel.png", "alt": "A [tiny] pixel" })));
    let id = first["id"].as_str().unwrap().to_owned();
    assert!(id.starts_with("was_") && id.len() == 4 + 26, "{id}");
    assert_eq!(first["uri"], format!("pill-wiki-asset://{id}"));
    assert_eq!(first["markdown"], format!("![A \\[tiny\\] pixel](pill-wiki-asset://{id})"));
    assert_eq!((&first["media_type"], &first["size"], &first["filename"]), (&json!("image/png"), &json!(PIXEL.len()), &json!("pixel.png")));
    let hash = WikiAssets::at_of(PIXEL);
    assert_eq!(first["sha256"], hash[7..]);
    assert!(first.get("existing").is_none(), "{first}");
    assert_eq!(kept_on_disk(&data), [hash[7..].to_owned()]);

    // The same bytes again in the same wiki: the asset it has.
    let again = uploaded(&member.done("wiki.asset_upload", json!({ "project": brand, "data_base64": base64_encode(PIXEL), "filename": "again.png" })));
    assert_eq!((again["id"].as_str(), &again["existing"]), (Some(id.as_str()), &json!(true)));
    // The same bytes in another project's wiki: an asset of its own, and
    // still one file on disk; nothing says the other is there.
    let theirs = uploaded(&member.done("wiki.asset_upload", json!({ "project": other, "data_base64": base64_encode(PIXEL), "filename": "theirs.png" })));
    let theirs = theirs["id"].as_str().unwrap().to_owned();
    assert_ne!(theirs, id);
    assert!(uploaded(&member.done("wiki.asset_upload", json!({ "project": other, "data_base64": base64_encode(PIXEL), "filename": "x.png" })))["existing"] == true);
    let secret = uploaded(&member.done("wiki.asset_upload", json!({ "project": client_a, "data_base64": base64_encode(SVG), "filename": "client-logo.svg" })));
    let secret = secret["id"].as_str().unwrap().to_owned();
    assert_eq!(kept_on_disk(&data).len(), 2, "the PNG once and the SVG");

    // A thread of the project, through its tools: an SVG from a file
    // named `.svg`, in base64.
    let mut worker = as_thread(&hub, &designer, t0);
    let logo = uploaded(&worker.done("wiki.asset_upload", json!({ "data_base64": base64_encode(SVG), "filename": "logo.svg", "alt": "The logo" })));
    assert_eq!(logo["media_type"], "image/svg+xml");
    let logo = logo["id"].as_str().unwrap().to_owned();
    // A blank source beside the one given is none: a harness may fill every
    // optional field.
    let filled = uploaded(&worker.done("wiki.asset_upload", json!({ "data_base64": base64_encode(SVG), "filename": "logo.svg", "path": " ", "attachment": "" })));
    assert_eq!((filled["id"].as_str(), &filled["existing"]), (Some(logo.as_str()), &json!(true)));

    // Refused, by what the bytes are and never by what the sender says,
    // and nothing kept of any of them.
    let before = kept_on_disk(&data);
    let mut large = PIXEL.to_vec();
    large.resize((8 << 20) + 1, 0);
    let mut large_svg = SVG.to_vec();
    large_svg.resize((2 << 20) + 1, b' ');
    for (args, why) in [
        (json!({ "data_base64": base64_encode(SVG), "filename": "logo.png" }), "named `.svg`"),
        (json!({ "data_base64": base64_encode(SVG) }), "filename"),
        (json!({ "data_base64": base64_encode(b"<html><body><script>alert(1)</script></body></html>"), "filename": "page.svg" }), "PNG, JPEG, GIF, WebP, AVIF or SVG"),
        (json!({ "data_base64": base64_encode(b"alert(document.cookie)"), "filename": "x.png", "media_type": "image/png" }), "PNG, JPEG, GIF, WebP, AVIF or SVG"),
        (json!({ "data_base64": base64_encode(&large), "filename": "big.png" }), "8 MiB"),
        (json!({ "data_base64": base64_encode(&large_svg), "filename": "big.svg" }), "2 MiB"),
        (json!({ "data_base64": "not base64!", "filename": "x.png" }), "base64"),
        (json!({ "filename": "x.png" }), "give the picture"),
        (json!({ "path": "", "data_base64": " ", "attachment": "", "filename": "x.png" }), "give the picture: "),
        (json!({ "data_base64": base64_encode(PIXEL), "path": "x.png", "filename": "x.png" }), "give the picture once"),
        (json!({ "data_base64": base64_encode(PIXEL), "filename": "../x.png" }), "no folders"),
        (json!({ "data_base64": base64_encode(PIXEL), "filename": "x.png", "alt": "two\nlines" }), "one line"),
        (json!({ "data_base64": base64_encode(PIXEL), "filename": "x.png", "at": "sha256:00", "size": 1 }), ""),
    ] {
        match worker.cmd("wiki.asset_upload", args.clone()) {
            Err(refused) => assert!(said(&refused).contains(why), "{args}: {refused}"),
            // What only the hub fills is never taken from the caller.
            Ok(done) if why.is_empty() => assert_eq!(uploaded(&done)["id"].as_str(), Some(id.as_str()), "{done}"),
            Ok(done) => panic!("{args} was kept: {done}"),
        }
    }
    assert_eq!(kept_on_disk(&data), before, "nothing refused was kept");
    // Its own project's wiki alone.
    let no = worker.cmd("wiki.asset_upload", json!({ "project": other, "data_base64": base64_encode(PIXEL), "filename": "x.png" })).unwrap_err();
    assert!(said(&no).contains("own project's wiki"), "{no}");

    // A file on its own machine by its path: read there through its node,
    // in the folder it works in.
    let path_upload = {
        let socket = hub.config.socket.clone();
        let token = hub.tokens.for_thread(&ThreadId::parse(&designer).unwrap(), t0).unwrap();
        tokio::task::spawn_blocking(move || {
            let mut thread = Client::connect(&socket, json!({ "kind": "thread", "token": token }));
            thread.cmd("wiki.asset_upload", json!({ "path": "brand/mark.svg", "alt": "The mark", "data_base64": "" }))
        })
    };
    let order = node.until("the file, read on the node", read_of).await;
    assert_eq!(order.thread.as_ref().map(ThreadId::as_str), Some(designer.as_str()));
    assert!(order.path.ends_with("/brand/mark.svg") && order.path.starts_with('/'), "in its folder: {}", order.path);
    node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size: SVG.len() as u64, base64: Some(base64_encode(SVG)), length: SVG.len() as u64, ..FilePiece::default() })).await;
    let mark = uploaded(&path_upload.await.unwrap().expect("kept from its path"));
    // The same bytes as the logo: that asset, as it was kept.
    assert_eq!((&mark["filename"], &mark["existing"], mark["id"].as_str() == Some(logo.as_str())), (&json!("logo.svg"), &json!(true), true), "{mark}");
    // A path that climbs out is refused before the node is asked; a file
    // too large is refused from its first piece.
    let climbs = worker.cmd("wiki.asset_upload", json!({ "path": "../../etc/passwd" })).unwrap_err();
    assert!(said(&climbs).contains("climb"), "{climbs}");
    let too_large = {
        let socket = hub.config.socket.clone();
        let token = hub.tokens.for_thread(&ThreadId::parse(&designer).unwrap(), t0).unwrap();
        tokio::task::spawn_blocking(move || Client::connect(&socket, json!({ "kind": "thread", "token": token })).cmd("wiki.asset_upload", json!({ "path": "huge.png" })))
    };
    let order = node.until("the large file's first piece", read_of).await;
    node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size: 9 << 20, base64: Some(base64_encode(PIXEL)), length: PIXEL.len() as u64, ..FilePiece::default() })).await;
    let refused = too_large.await.unwrap().unwrap_err();
    assert!(said(&refused).contains("over the 8 MiB"), "{refused}");
    // The member has no machine of a thread's to read a path on.
    assert!(said(&member.cmd("wiki.asset_upload", json!({ "project": brand, "path": "logo.svg" })).unwrap_err()).contains("data_base64"));

    // Listed: its own project's alone, newest first; one by its link.
    let listed = read(&mut worker, "wiki.asset_list", json!({})).unwrap();
    assert_eq!(ids(&listed), [logo.clone(), id.clone()], "{listed}");
    assert_eq!(listed["total"], 2);
    let one = read(&mut worker, "wiki.asset_list", json!({ "asset": format!("pill-wiki-asset://{logo}") })).unwrap();
    assert_eq!(one["assets"][0]["markdown"], format!("![The logo](pill-wiki-asset://{logo})"));
    // Another project's asset, a sealed one's, and one that is not there
    // are refused alike: nothing tells them apart.
    let nowhere = format!("was_{}", "0".repeat(26));
    let refusal = |client: &mut Client, asset: &str| said(&read(client, "wiki.asset_list", json!({ "asset": asset })).unwrap_err()).replace(asset, "<asset>");
    let none = refusal(&mut worker, &nowhere);
    assert!(none.contains("keeps no asset"), "{none}");
    assert_eq!(refusal(&mut worker, &theirs), none);
    assert_eq!(refusal(&mut worker, &secret), none);
    assert!(read(&mut worker, "wiki.asset_list", json!({ "project": other })).is_err());
    assert!(read(&mut worker, "wiki.asset_list", json!({ "project": client_a })).is_err());
    // The sealed project's own thread sees its own, and none of Brand's.
    let mut inside = as_thread(&hub, &sealed_thread, t0);
    assert_eq!(ids(&read(&mut inside, "wiki.asset_list", json!({})).unwrap()), [secret.as_str()]);
    assert_eq!(refusal(&mut inside, &id).replace("Client A", "Brand"), none);
    assert!(inside.cmd("wiki.asset_upload", json!({ "project": brand, "data_base64": base64_encode(PIXEL), "filename": "x.png" })).is_err());

    // The bytes are a lazy read of every thread of work's: its own
    // project's picture whole, by its id or its link; another project's, a
    // sealed one's and none refused alike.
    for asset in [logo.clone(), format!("pill-wiki-asset://{logo}")] {
        let seen = read(&mut worker, "wiki.asset_read", json!({ "asset": asset })).unwrap();
        assert_eq!((&seen["id"], &seen["media_type"], &seen["immutable"]), (&json!(logo), &json!("image/svg+xml"), &json!(true)));
        assert_eq!(base64_decode(seen["bytes_b64"].as_str().unwrap()).unwrap(), SVG);
    }
    let refused = |client: &mut Client, asset: &str| said(&read(client, "wiki.asset_read", json!({ "asset": asset })).unwrap_err()).replace(asset, "<asset>");
    let none = refused(&mut worker, &nowhere);
    assert!(none.contains("keeps no asset"), "{none}");
    assert_eq!(refused(&mut worker, &theirs), none);
    assert_eq!(refused(&mut worker, &secret), none);
    assert!(read(&mut worker, "wiki.asset_read", json!({ "project": client_a, "asset": secret })).is_err());
    assert_eq!(read(&mut inside, "wiki.asset_read", json!({ "asset": secret })).unwrap()["id"], json!(secret), "a sealed project's thread sees its own");
    assert_eq!(refused(&mut inside, &id).replace("Client A", "Brand"), none);
    let shown = member.get("read", json!({ "name": "wiki.asset_read", "args": { "project": brand, "asset": format!("pill-wiki-asset://{logo}") } }));
    assert_eq!((&shown["media_type"], &shown["immutable"]), (&json!("image/svg+xml"), &json!(true)));
    assert_eq!(base64_decode(shown["bytes_b64"].as_str().unwrap()).unwrap(), SVG);
    let png = member.get("read", json!({ "name": "wiki.asset_read", "args": { "asset": theirs } }));
    assert_eq!(base64_decode(png["bytes_b64"].as_str().unwrap()).unwrap(), PIXEL, "the member reads any project's");
    // Named with a project, another project's is refused as none is.
    let read_refusal = |member: &mut Client, asset: &str| said(&member.try_get("read", json!({ "name": "wiki.asset_read", "args": { "project": brand, "asset": asset } })).unwrap_err()).replace(asset, "<asset>");
    let none = read_refusal(&mut member, &nowhere);
    assert_eq!(read_refusal(&mut member, &theirs), none);
    assert_eq!(read_refusal(&mut member, &secret), none);
    assert!(none.contains("keeps no asset"), "{none}");

    // Its bytes changed on disk under it: never sent as something else, nor
    // other bytes of the same kind as the picture its hash names.
    let mut tampered = PIXEL.to_vec();
    tampered.push(0);
    for changed in [tampered.as_slice(), b"<html>not a picture</html>"] {
        std::fs::write(data.join("wiki_assets").join(&hash[7..]), changed).unwrap();
        let refused = member.try_get("read", json!({ "name": "wiki.asset_read", "args": { "asset": id } })).unwrap_err();
        assert!(said(&refused).contains("no longer kept"), "{refused}");
    }
}

/// A PNG no other upload has: one pixel, then `n` as its tail.
fn fresh(n: u64) -> Vec<u8> {
    let mut bytes = PIXEL.to_vec();
    bytes.extend_from_slice(format!("fresh-{n}").as_bytes());
    bytes
}

/// `n` pictures of `project`'s wiki, written straight into the record's
/// own table in one transaction (live rows, as the hub's uploads leave
/// them), so a wiki at its cap is made in well under a second. Their ids
/// sort below every id the hub makes, newest (largest) first in the list
/// given back, and their hashes are no real bytes'.
fn seed_assets(record: &std::path::Path, project: &str, n: usize) -> Vec<String> {
    let project = pill_proto::ProjectId::parse(project).unwrap();
    let mut conn = rusqlite::Connection::open(record).unwrap();
    conn.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
    {
        let mut insert = tx.prepare("INSERT INTO r_wiki_asset (id, rev, created_rev, gone, body, project, at, contact) VALUES (?1, 1, 1, 0, ?2, ?3, ?4, NULL)").unwrap();
        for k in 0..n {
            let asset = pill_proto::WikiAsset {
                id: pill_proto::WikiAssetId::parse(&format!("was_00{k:024}")).unwrap(),
                project: Some(project.clone()),
                contact: None,
                at: format!("sha256:{k:064x}"),
                media_type: "image/png".into(),
                size: 10,
                filename: format!("seed-{k}.png"),
                alt: None,
                caption: None,
                created_at: 1_000,
                created_by: pill_proto::Actor::Hub,
                rev: pill_proto::Revision(1),
                created_rev: pill_proto::Revision(1),
            };
            insert.execute(rusqlite::params![asset.id.as_str(), serde_json::to_string(&asset).unwrap(), project.as_str(), asset.at]).unwrap();
        }
    }
    tx.commit().unwrap();
    (0..n).rev().map(|k| format!("was_00{k:024}")).collect()
}

/// Nothing is written to the hub's disk before the record says yes: a
/// thread outside any project, a thread naming another project's wiki and
/// an upload to a wiki at its 50,000 pictures are refused in the record's
/// own words, and not a file more is kept (bytes no upload had before, so
/// a file kept for them would show). Bytes a full wiki has already are
/// still given back. And a file the hub keeps already (an attachment) is
/// made a wiki's picture, checked as any upload is, only by one who may
/// send it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_upload_writes_nothing_and_a_kept_file_becomes_a_wiki_picture() {
    let scratch = Scratch::new("wiki-assets-admit");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let brand = member.created("project.create", json!({ "name": "Brand" }));
    let other = member.created("project.create", json!({ "name": "Other" }));
    let designer = member.created("thread.create", json!({ "project": brand, "title": "Brand guide" }));
    let charts = member.created("thread.create", json!({ "project": other, "title": "Charts" }));
    member.harness("a-harness");
    let loose = member.created("thread.create", json!({ "title": "Outside any project", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &designer, t0);
    let mut outside = as_thread(&hub, &loose, t0);
    let upload = |n: u64| json!({ "data_base64": base64_encode(&fresh(n)), "filename": format!("fresh-{n}.png") });

    // Kept while there is room: one file.
    let had = uploaded(&worker.done("wiki.asset_upload", upload(1)));
    let before = kept_on_disk(&data);
    assert_eq!(before.len(), 1);

    // Refused by the record before a byte is written.
    let no = outside.cmd("wiki.asset_upload", upload(2)).unwrap_err();
    assert!(said(&no).contains("outside any project has no wiki"), "{no}");
    let mut theirs = upload(3);
    theirs["project"] = json!(other);
    let no = worker.cmd("wiki.asset_upload", theirs).unwrap_err();
    assert!(said(&no).contains("own project's wiki alone"), "{no}");
    assert_eq!(kept_on_disk(&data), before, "nothing kept for a sender no wiki takes it from");

    // A wiki at its cap (filled straight in the record's own table, in one
    // transaction, as the hub's uploads leave its rows): new bytes refused,
    // nothing written; the bytes it has already still give the asset it
    // has.
    let seeded = seed_assets(&hub.config.record_path(), &brand, WIKI_ASSET_PROJECT_MOST - 1);
    let full = format!("keeps at most {WIKI_ASSET_PROJECT_MOST} pictures");
    assert_eq!(full, "keeps at most 50000 pictures");
    let no = worker.cmd("wiki.asset_upload", upload(4)).unwrap_err();
    assert!(said(&no).contains(&full), "{no}");
    assert_eq!(kept_on_disk(&data), before, "nothing kept past the cap");
    let again = uploaded(&worker.done("wiki.asset_upload", upload(1)));
    assert_eq!((&again["id"], &again["existing"]), (&had["id"], &json!(true)));
    assert_eq!(kept_on_disk(&data), before);
    // Listed a page at a time from a full wiki: every picture counted,
    // 50 newest first, and a cursor to the next 50, none twice.
    let first = read(&mut member, "wiki.asset_list", json!({ "project": brand })).unwrap();
    assert_eq!(first["total"], json!(WIKI_ASSET_PROJECT_MOST), "{}", first["total"]);
    let first_ids = ids(&first);
    assert_eq!(first_ids.len(), 50);
    assert_eq!(first_ids[0], had["id"].as_str().unwrap(), "the upload is newer than every seeded row");
    assert_eq!(first_ids[1..], seeded[..49]);
    let next = first["next_before"].as_str().expect("more follow a full wiki's first page");
    assert_eq!(next, first_ids[49]);
    let second = read(&mut member, "wiki.asset_list", json!({ "project": brand, "before": next })).unwrap();
    assert_eq!(second["total"], json!(WIKI_ASSET_PROJECT_MOST));
    let second_ids = ids(&second);
    assert_eq!(second_ids, seeded[49..99]);
    assert!(second["next_before"].is_string(), "{}", second["next_before"]);
    let mut both = [first_ids.clone(), second_ids.clone()].concat();
    let walked = both.clone();
    both.sort_by(|x, y| y.cmp(x));
    both.dedup();
    assert_eq!(both, walked, "100 distinct pictures, newest first");
    // A thread's page is held to the read cap, and its cursor still walks
    // the same pictures, none skipped or twice.
    let (mut its, mut asked) = (Vec::new(), json!({}));
    while its.len() < walked.len() {
        let page = read(&mut worker, "wiki.asset_list", asked).unwrap();
        assert!(page.to_string().len() <= pill_hub::projection::AGENT_READ_BYTE_CAP, "{} B", page.to_string().len());
        let listed = ids(&page);
        assert_eq!((page["total"].clone(), page["remaining"].clone()), (json!(WIKI_ASSET_PROJECT_MOST), json!(50 - listed.len())));
        assert_eq!(page["next_before"], json!(listed.last().expect("one at least")));
        its.extend(listed);
        asked = json!({ "before": page["next_before"] });
    }
    assert_eq!(its[..walked.len()], walked);

    // A kept file made a wiki's picture: the member's upload, used by a
    // thread of work once a message carried it into the thread's own
    // project, named by the file's own name. Before that it is refused as
    // a file that is not there.
    let attach = |member: &mut Client, bytes: &[u8], name: &str| -> String {
        member.done("attachment.upload", json!({ "data": base64_encode(bytes), "name": name }))["output"]["id"].as_str().unwrap().to_owned()
    };
    let send = |member: &mut Client, thread: &str, id: &str| {
        member.done("thread.send_attached", json!({ "thread": thread, "text": "For the wiki", "attachments": [id] }));
    };
    let nowhere = format!("att_{}", "0".repeat(26));
    let refused = |maker: &mut Client, id: &str| said(&maker.cmd("wiki.asset_upload", json!({ "attachment": id })).unwrap_err()).replace(id, "<att>");
    let mut maker = as_thread(&hub, &charts, t0);
    let none = refused(&mut maker, &nowhere);
    assert!(none.contains("no file is kept under that id"), "{none}");
    let chart = attach(&mut member, &fresh(5), "chart.png");
    assert_eq!(refused(&mut maker, &chart), none, "a file no message carried into its project");
    send(&mut member, &charts, &chart);
    // The other two blank beside it: the attachment alone is given.
    let made = uploaded(&maker.done("wiki.asset_upload", json!({ "attachment": chart, "alt": "The chart", "path": "", "data_base64": "" })));
    assert_eq!((&made["filename"], &made["media_type"], &made["sha256"]), (&json!("chart.png"), &json!("image/png"), &json!(WikiAssets::at_of(&fresh(5))[7..])));
    assert_eq!(made["markdown"], format!("![The chart](pill-wiki-asset://{})", made["id"].as_str().unwrap()));
    let listed = read(&mut maker, "wiki.asset_list", json!({})).unwrap();
    assert_eq!(ids(&listed), [made["id"].as_str().unwrap()]);
    let now = kept_on_disk(&data);
    assert_eq!(now.len(), before.len() + 1);
    // Carried into `Other` alone: a thread of `Brand` may not use it.
    assert_eq!(refused(&mut worker, &chart), none, "carried into another project");
    let uploads = data.join("uploads");
    let kept_still = |id: &str| pill_hub::attachments::recall(&uploads, &pill_proto::AttachmentId::parse(id).unwrap()).is_some();
    assert!(kept_still(&chart), "a file a message carried is a conversation's: it stays");

    // Checked as any upload: an SVG only by a `.svg` name, never markup or
    // a file that is no picture; never two sources at once.
    let svg = attach(&mut member, SVG, "logo.png");
    send(&mut member, &charts, &svg);
    assert!(said(&maker.cmd("wiki.asset_upload", json!({ "attachment": svg })).unwrap_err()).contains("named `.svg`"));
    let page = attach(&mut member, b"<html><script>alert(1)</script></html>", "page.svg");
    send(&mut member, &charts, &page);
    assert!(said(&maker.cmd("wiki.asset_upload", json!({ "attachment": page })).unwrap_err()).contains("none of them"));
    assert!(kept_still(&svg) && kept_still(&page), "a thread's refused upload forgets nothing");
    let both = maker.cmd("wiki.asset_upload", json!({ "attachment": chart, "data_base64": base64_encode(&fresh(6)), "filename": "x.png" })).unwrap_err();
    assert!(said(&both).contains("give the picture once"), "{both}");
    // Only a file its sender may send: one kept for a contact is refused as
    // one that is not there, carried or not.
    let contacts = attach(&mut member, &fresh(7), "theirs.png");
    pill_hub::attachments::own(&uploads, &pill_proto::AttachmentId::parse(&contacts).unwrap(), "ctc_01M9DRP55CES20B5HV70RSY6A3");
    assert_eq!(refused(&mut maker, &contacts), none);
    pill_hub::attachments::carry(&uploads, &pill_proto::AttachmentId::parse(&contacts).unwrap(), &pill_proto::ProjectId::parse(&other).unwrap());
    assert_eq!(refused(&mut maker, &contacts), none);
    assert_eq!(kept_on_disk(&data), now, "nothing refused was kept");
    // The member may use any kept file; one kept for a contact stays kept.
    let mine = uploaded(&member.done("wiki.asset_upload", json!({ "project": other, "attachment": contacts })));
    assert_eq!(mine["filename"], "theirs.png");
    assert!(kept_still(&contacts));

    // A file the member uploaded for the wiki alone goes once it is a
    // wiki's picture: told again, the same command is answered as at
    // first; another command naming it finds nothing.
    let logo = attach(&mut member, &fresh(8), "logo.png");
    let upload_logo = json!({ "do": "command", "id": "logo-upload", "name": "wiki.asset_upload", "args": { "project": other, "attachment": logo, "alt": "Logo" } });
    let first = member.ask(upload_logo.clone());
    assert_eq!(first["ok"], true, "{first}");
    let logo_asset = uploaded(&first["result"]);
    assert_eq!(logo_asset["filename"], "logo.png");
    assert!(!kept_still(&logo), "a file uploaded for the wiki alone is forgotten once kept as its picture");
    let again = member.ask(upload_logo);
    assert_eq!(again["ok"], true, "told again, answered as at first: {again}");
    assert_eq!(uploaded(&again["result"])["id"], logo_asset["id"]);
    let other_command = member.cmd("wiki.asset_upload", json!({ "project": other, "attachment": logo })).unwrap_err();
    assert!(said(&other_command).contains("no file is kept under that id"), "{other_command}");
    // One a message carried stays, even once the member makes it a picture.
    let sent = attach(&mut member, &fresh(10), "sent.png");
    send(&mut member, &designer, &sent);
    uploaded(&member.done("wiki.asset_upload", json!({ "project": other, "attachment": sent })));
    assert!(kept_still(&sent));
    // One refused as no picture goes too; one refused for its words stays,
    // to be tried again.
    let junk = attach(&mut member, b"%PDF-1.7 not a picture", "junk.png");
    assert!(member.cmd("wiki.asset_upload", json!({ "project": other, "attachment": junk })).is_err());
    assert!(!kept_still(&junk), "bytes that are no picture under any name are let go");
    let worded = attach(&mut member, &fresh(9), "worded.png");
    assert!(member.cmd("wiki.asset_upload", json!({ "project": other, "attachment": worded, "alt": "a\nb" })).is_err());
    assert!(kept_still(&worded), "a refusal of its words keeps the file");
    // A picture refused for its name (an SVG not named `.svg`) is a
    // picture still: it stays, to be tried again under its right name.
    let misnamed = attach(&mut member, SVG, "logo-svg.png");
    let no = member.cmd("wiki.asset_upload", json!({ "project": other, "attachment": misnamed })).unwrap_err();
    assert!(said(&no).contains("named `.svg`"), "{no}");
    assert!(kept_still(&misnamed), "an SVG refused for its name is kept");
    uploaded(&member.done("wiki.asset_upload", json!({ "project": other, "attachment": misnamed, "filename": "logo.svg" })));

    // Only a positive mark lets go: a new upload is marked as not yet
    // sent; one kept before marks were has none, and stays.
    let att_id = |id: &str| pill_proto::AttachmentId::parse(id).unwrap();
    let older = attach(&mut member, &fresh(11), "older.png");
    assert!(pill_hub::attachments::unsent_upload(&uploads, &att_id(&older)), "a new upload is marked");
    std::fs::remove_file(uploads.join(".index").join(format!("{older}.upload"))).unwrap();
    uploaded(&member.done("wiki.asset_upload", json!({ "project": other, "attachment": older })));
    assert!(kept_still(&older), "a file kept before uploads were marked is never let go");
    // Sent to a thread outside any project (as the owner's assistant
    // is): sent all the same, and kept.
    let to_loose = attach(&mut member, &fresh(12), "loose.png");
    send(&mut member, &loose, &to_loose);
    assert!(!pill_hub::attachments::unsent_upload(&uploads, &att_id(&to_loose)), "sending it takes its mark off");
    uploaded(&member.done("wiki.asset_upload", json!({ "project": other, "attachment": to_loose })));
    assert!(kept_still(&to_loose), "a file sent to a thread outside projects stays");
    // Refused by the record after the hub kept the bytes (an id used
    // before, for another file): nothing is let go, and the file can be
    // made a picture under a new id.
    let first = attach(&mut member, &fresh(14), "first.png");
    let reused = |att: &str| json!({ "do": "command", "id": "reused-upload", "name": "wiki.asset_upload", "args": { "project": other, "attachment": att } });
    let took = member.ask(reused(&first));
    assert_eq!(took["ok"], true, "{took}");
    assert!(!kept_still(&first));
    let second = attach(&mut member, &fresh(15), "second.png");
    let no = member.ask(reused(&second));
    assert_eq!(no["ok"], false, "an id used before, for another file: {no}");
    assert!(kept_still(&second), "a refusal after the bytes were kept lets go of nothing");
    let replayed = member.ask(reused(&first));
    assert_eq!(replayed["ok"], true, "the first command told again is answered as at first: {replayed}");
    assert_eq!(uploaded(&replayed["result"])["id"], uploaded(&took["result"])["id"]);
    uploaded(&member.done("wiki.asset_upload", json!({ "project": other, "attachment": second })));
    assert!(!kept_still(&second), "under a new id it is kept as a picture, and let go");
    // At the cap: refused, and the file stays.
    let capped = attach(&mut member, &fresh(13), "capped.png");
    let no = member.cmd("wiki.asset_upload", json!({ "project": brand, "attachment": capped })).unwrap_err();
    assert!(said(&no).contains(&full), "{no}");
    assert!(kept_still(&capped), "a refusal at the cap keeps the file");

    // Nothing is read for a sender with no wiki: the project is asked first.
    let no = outside.cmd("wiki.asset_upload", json!({ "attachment": nowhere })).unwrap_err();
    assert!(said(&no).contains("outside any project has no wiki"), "{no}");
    let no = outside.cmd("wiki.asset_upload", json!({ "path": "/etc/hosts" })).unwrap_err();
    assert!(said(&no).contains("outside any project has no wiki"), "{no}");
    let no = worker.cmd("wiki.asset_upload", json!({ "project": other, "attachment": chart })).unwrap_err();
    assert!(said(&no).contains("own project's wiki alone"), "{no}");
}

/// A file carried into a sealed compartment's project is that project's to
/// make a wiki's picture of: a thread of work outside the wall is refused
/// it as one that is not there, and one inside is given it. And a file
/// carried by an answer's files counts as a message's does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_file_never_crosses_a_sealed_wall_into_a_wiki() {
    let scratch = Scratch::new("wiki-assets-sealed");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let open = member.created("project.create", json!({ "name": "Open" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let outside_wall = member.created("thread.create", json!({ "project": open, "title": "Open work" }));
    let inside_wall = member.created("thread.create", json!({ "project": client_a, "title": "Client A work" }));
    let mut outsider = as_thread(&hub, &outside_wall, t0);
    let mut insider = as_thread(&hub, &inside_wall, t0);
    let upload = |member: &mut Client, bytes: &[u8]| -> String {
        member.done("attachment.upload", json!({ "data": base64_encode(bytes), "name": "plan.png" }))["output"]["id"].as_str().unwrap().to_owned()
    };
    let refused = |thread: &mut Client, id: &str| said(&thread.cmd("wiki.asset_upload", json!({ "attachment": id })).unwrap_err()).replace(id, "<att>");
    let none = refused(&mut outsider, &format!("att_{}", "0".repeat(26)));

    // Carried into the sealed project: the thread outside is refused it as
    // nothing, the one inside is given it.
    let plan = upload(&mut member, &fresh(20));
    member.done("thread.send_attached", json!({ "thread": inside_wall, "text": "The plan", "attachments": [plan] }));
    assert_eq!(refused(&mut outsider, &plan), none, "nothing across the wall");
    let made = uploaded(&insider.done("wiki.asset_upload", json!({ "attachment": plan })));
    assert_eq!(made["filename"], "plan.png");
    assert!(read(&mut outsider, "wiki.asset_list", json!({})).unwrap()["assets"].as_array().unwrap().is_empty());

    // Carried out of it into the open project: the outside thread may use
    // it there, and the inside one may not use one carried only outside.
    let notes = upload(&mut member, &fresh(21));
    member.done("thread.send_attached", json!({ "thread": outside_wall, "text": "Notes", "attachments": [notes] }));
    assert_eq!(refused(&mut insider, &notes), none);
    uploaded(&outsider.done("wiki.asset_upload", json!({ "attachment": notes })));

    // A file the member answers an ask with is carried to the asking
    // thread's project too.
    let asked = member.done(
        "ask.raise",
        json!({
            "thread": inside_wall,
            "title": "The logo",
            "brief": { "context": "The Client A guide shows its logo and needs the file." },
            "parts": [{ "id": "logo", "kind": "file", "question": "Upload the logo", "accept": ["image/*"] }]
        }),
    );
    let ask = asked["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("{asked}")).to_owned();
    let logo = upload(&mut member, &fresh(22));
    assert_eq!(refused(&mut insider, &logo), none);
    member.done("ask.answer", json!({ "ask": ask, "part": "logo", "value": { "kind": "files", "files": [logo] } }));
    uploaded(&insider.done("wiki.asset_upload", json!({ "attachment": logo })));
    assert_eq!(refused(&mut outsider, &logo), none);

    // A thread of work names in a message only a file carried into its own
    // project: one carried only into the sealed project is refused it, in
    // the very words of a file the hub does not keep, and stays out of its
    // reach.
    let secret = upload(&mut member, &fresh(23));
    member.done("thread.send_attached", json!({ "thread": inside_wall, "text": "Inside only", "attachments": [secret] }));
    let send_refused = |thread: &mut Client, id: &str| said(&thread.cmd("thread.send_attached", json!({ "thread": outside_wall, "text": "Mine now", "attachments": [id] })).unwrap_err()).replace(id, "<att>");
    let not_kept = send_refused(&mut outsider, &format!("att_{}", "0".repeat(26)));
    assert_eq!(send_refused(&mut outsider, &secret), not_kept, "refused as a file not kept");
    assert_eq!(refused(&mut outsider, &secret), none, "a refused send carries nothing");

    // A picture the hub draws for a thread of work is carried into its
    // project: it may make it its wiki's picture, a thread of another
    // project may not.
    let drawn = read(&mut insider, "render.image", json!({ "kind": "table", "title": "Plan", "columns": [{ "label": "Day" }], "rows": [["Mon"]] })).unwrap();
    let picture = drawn["attachment_id"].as_str().unwrap_or_else(|| panic!("{drawn}")).to_owned();
    assert_eq!(refused(&mut outsider, &picture), none, "drawn for another project");
    let made = uploaded(&insider.done("wiki.asset_upload", json!({ "attachment": picture, "alt": "The plan" })));
    assert_eq!(made["filename"], "plan.png");
    let uploads = data.join("uploads");
    assert!(pill_hub::attachments::recall(&uploads, &pill_proto::AttachmentId::parse(&picture).unwrap()).is_some(), "a drawn picture is never let go so");
}
