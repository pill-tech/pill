use super::*;
use crate::ask::{Attachment, PartSpec};
use crate::blocks::{ReviewBlock, ReviewMediaKind};
use serde_json::json;

fn kept(path: &str, page: bool, id: &str, name: &str, mime: &str) -> KeptAskMedia {
    KeptAskMedia { path: path.into(), page, attachment: id.parse().unwrap(), name: name.into(), mime: mime.into() }
}

/// Each path the hub kept is named as its attachment: its kind told
/// while its name says it, its type filled where it said none, its
/// file's name its title when it has no title and no caption (two
/// untitled screenshots are never called the same), a picture it brings
/// the file it is, by its name; nothing else changes.
#[test]
fn what_the_hub_kept_is_named_as_kept() {
    let hash = format!("sha256:{}", "ab".repeat(32));
    let mut raise: AskRaise = serde_json::from_value(json!({
        "title": "Pick the hero",
        "blocks": [
            { "kind": "media", "src": "shots/hero.png", "caption": "The bold one" },
            { "kind": "gallery", "items": [{ "src": "shots/001.png" }, { "src": "shots/002.png" }, { "src": hash }, { "src": "clips/walk", "mime": "video/mp4", "title": "Walk" }] },
            { "kind": "compare", "items": [
                { "label": "A", "block": { "kind": "media", "src": "/workspace/a.svg" } },
                { "label": "B", "block": { "kind": "html_view", "path": "mock/b.html" } },
            ] },
            { "kind": "html_view", "html": "<p>inline</p>" },
        ],
        "parts": [{ "kind": "choice", "question": "Which?", "blocks": [{ "kind": "media", "src": "rec/take.m4a" }], "options": [
            { "id": "a", "label": "A", "consequence": "Ships.", "blocks": [{ "kind": "media", "src": "/workspace/a.svg" }] },
        ] }],
        "attachments": [
            { "kind": "picture", "at": "shots/hero.png" },
            { "kind": "file", "at": "out/report", "note": "The report" },
            { "kind": "file", "at": "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FAV", "title": "Kept" },
            { "kind": "file", "at": "file:///etc/hosts" },
        ],
    }))
    .unwrap();
    // Named once each, as the hub reads them.
    let named: Vec<(String, bool)> = raise.files_mut().named().into_iter().map(|(p, page, _)| (p, page)).collect();
    assert!(named.contains(&("mock/b.html".into(), true)) && !named.iter().any(|(p, _)| p.starts_with("sha256:") || p.starts_with("pill-att:") || p.starts_with("file:")), "{named:?}");
    let original = raise.clone();
    raise.kept_media = vec![
        kept("shots/hero.png", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA1", "hero.png", "image/png"),
        kept("shots/001.png", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA2", "001.png", "image/png"),
        kept("shots/002.png", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA3", "002.png", "image/png"),
        kept("clips/walk", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA4", "walk", "video/mp4"),
        kept("/workspace/a.svg", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA5", "a.svg", "image/svg+xml"),
        kept("mock/b.html", true, "att_01ARZ3NDEKTSV4RRFFQ69G5FA6", "b.html", "text/html"),
        kept("out/report", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA7", "report", "application/pdf"),
    ];
    // As sent, the command is its caller's: what the hub kept left out.
    assert_eq!(*Command::AskRaise(raise.clone()).as_sent(), Command::AskRaise(original));
    let named = raise.with_kept_media().into_owned();
    assert!(named.kept_media.is_empty());
    let ReviewBlock::Media(hero) = &named.blocks[0] else { panic!() };
    assert_eq!((hero.src.as_str(), hero.media_kind, hero.mime.as_str(), hero.caption.as_str(), hero.title.as_str()), ("pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA1", Some(ReviewMediaKind::Image), "image/png", "The bold one", ""), "a caption is never joined by a title");
    let ReviewBlock::Gallery(gallery) = &named.blocks[1] else { panic!() };
    let titles: Vec<&str> = gallery.items.iter().map(|m| m.title.as_str()).collect();
    assert_eq!(titles, ["001.png", "002.png", "", "Walk"], "untitled ones named by their files, never alike");
    assert_eq!(gallery.items[2].src, hash);
    assert_eq!((gallery.items[3].src.as_str(), gallery.items[3].media_kind), ("pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA4", Some(ReviewMediaKind::Video)));
    let ReviewBlock::Compare(compare) = &named.blocks[2] else { panic!() };
    let ReviewBlock::Media(svg) = &*compare.items[0].block else { panic!() };
    assert_eq!((svg.mime.as_str(), svg.media_kind, svg.title.as_str()), ("image/svg+xml", Some(ReviewMediaKind::Image), "a.svg"));
    let ReviewBlock::HtmlView(page) = &*compare.items[1].block else { panic!() };
    assert_eq!((page.path.as_str(), page.html.as_str()), ("pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA6", ""));
    let ReviewBlock::HtmlView(inline) = &named.blocks[3] else { panic!() };
    assert_eq!(inline.html, "<p>inline</p>");
    let PartSpec::Choice { options, .. } = &named.parts[0].spec else { panic!() };
    let ReviewBlock::Media(option) = &options[0].blocks[0] else { panic!() };
    assert_eq!(option.src, "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA5");
    // Not kept (its machine away): left as it was.
    let ReviewBlock::Media(take) = &named.parts[0].blocks[0] else { panic!() };
    assert_eq!((take.src.as_str(), take.media_kind, take.title.as_str()), ("rec/take.m4a", None, ""));
    assert_eq!(named.attachments[0], Attachment::File { at: "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA1".into(), title: "hero.png".into(), note: String::new(), media_type: Some("image/png".into()) }, "a picture, the file it is, by its name");
    assert_eq!(named.attachments[1], Attachment::File { at: "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA7".into(), title: "report".into(), note: "The report".into(), media_type: Some("application/pdf".into()) });
    assert_eq!(named.attachments[2], Attachment::File { at: "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FAV".into(), title: "Kept".into(), note: String::new(), media_type: None });
    assert_eq!(named.attachments[3], Attachment::File { at: "file:///etc/hosts".into(), title: String::new(), note: String::new(), media_type: None });
    // Still an ask the record takes.
    for block in &named.blocks {
        block.check().unwrap();
    }
    for attachment in &named.attachments[..3] {
        attachment.check().unwrap();
    }
    // Nothing kept: the command as it is.
    let plain: AskRaise = serde_json::from_value(json!({ "title": "Plain", "parts": [] })).unwrap();
    assert!(matches!(plain.with_kept_media(), std::borrow::Cow::Borrowed(_)));
}

/// What an ask names of what the hub keeps is found wherever it names a
/// file, each once; a wiki's picture kept with it is named as its
/// attachment in every one of those places, and the command as sent is
/// its caller's still.
#[test]
fn what_the_hub_keeps_is_found_everywhere_and_a_wikis_picture_named_as_kept() {
    let hash = format!("sha256:{}", "ab".repeat(32));
    let other = format!("sha256:{}", "cd".repeat(32));
    let att = "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    let was = "pill-wiki-asset://was_01ARZ3NDEKTSV4RRFFQ69G5FA1";
    let bare = "was_01ARZ3NDEKTSV4RRFFQ69G5FA2";
    let mut raise: AskRaise = serde_json::from_value(json!({
        "title": "Pick",
        "blocks": [
            { "kind": "media", "src": format!(" {was} ") },
            { "kind": "gallery", "items": [{ "src": hash }, { "src": was, "title": "Mine", "alt": "A chart" }, { "src": "shots/a.png" }] },
            { "kind": "compare", "items": [
                { "label": "A", "block": { "kind": "gallery", "items": [{ "src": was }, { "src": bare }] } },
                { "label": "B", "block": { "kind": "html_view", "path": att } },
            ] },
        ],
        "parts": [{ "kind": "choice", "question": "Which?", "blocks": [{ "kind": "media", "src": was }], "options": [
            { "id": "a", "label": "A", "consequence": "Ships.", "blocks": [{ "kind": "media", "src": was }, { "kind": "media", "src": other }] },
        ] }],
        "attachments": [{ "kind": "picture", "at": was }, { "kind": "file", "at": was, "note": "The chart" }, { "kind": "picture", "at": hash }, { "kind": "file", "at": att }, { "kind": "link", "at": "https://example.com" }],
    }))
    .unwrap();
    let refs = raise.files_mut().kept_refs();
    assert_eq!(refs, AskKeptRefs { pictures: vec![hash.clone(), other], attachments: vec![att.into()], wiki_assets: vec![was.into(), bare.into()] });
    let paths: Vec<String> = raise.files_mut().named().into_iter().map(|(p, ..)| p).collect();
    assert_eq!(paths, ["shots/a.png"], "a wiki's picture is no file where the thread runs");
    for block in &raise.blocks {
        block.check().unwrap();
    }
    raise.attachments.iter().for_each(|a| a.check().unwrap());
    let original = raise.clone();
    raise.kept_media = vec![
        kept(was, false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA3", "chart.svg", "image/svg+xml"),
        kept(bare, false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA4", "two.png", "image/png"),
    ];
    assert_eq!(*Command::AskRaise(raise.clone()).as_sent(), Command::AskRaise(original));
    let named = raise.with_kept_media().into_owned();
    let row = serde_json::to_string(&named).unwrap();
    assert!(!row.contains("was_"), "{row}");
    assert_eq!(row.matches("att_01ARZ3NDEKTSV4RRFFQ69G5FA3").count(), 7, "{row}");
    let ReviewBlock::Media(first) = &named.blocks[0] else { panic!() };
    assert_eq!((first.media_kind, first.mime.as_str(), first.title.as_str()), (Some(ReviewMediaKind::Image), "image/svg+xml", "chart.svg"));
    let ReviewBlock::Gallery(gallery) = &named.blocks[1] else { panic!() };
    assert_eq!((gallery.items[0].src.as_str(), gallery.items[1].title.as_str(), gallery.items[1].alt.as_str()), (hash.as_str(), "Mine", "A chart"));
    let Attachment::File { title, media_type, .. } = &named.attachments[0] else { panic!("{:?}", named.attachments[0]) };
    assert_eq!((title.as_str(), media_type.as_deref()), ("chart.svg", Some("image/svg+xml")));
    let Attachment::File { note, .. } = &named.attachments[1] else { panic!() };
    assert_eq!(note, "The chart");
    // One that only starts as a wiki's picture is refused.
    for wrong in [json!({ "kind": "picture", "at": "pill-wiki-asset://nope" }), json!({ "kind": "file", "at": "Pill-Wiki-Asset://" })] {
        let wrong: Attachment = serde_json::from_value(wrong).unwrap();
        assert!(wrong.check().unwrap_err().contains("the wiki asset's id"), "{wrong:?}");
    }
}

/// A picture or a file an ask brings may name a kept file by its id
/// alone, as the app shows it: found as one, never a path, and never
/// renamed by a file of that name a block shows. A block's is a path.
/// Anything but the id exactly as the hub writes it is a path too; one
/// the app would trim into an id is refused.
#[test]
fn a_bare_kept_id_an_ask_brings_is_a_kept_file_and_a_blocks_is_a_path() {
    let id = "att_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    let padded = format!(" {id} ");
    let mut raise: AskRaise = serde_json::from_value(json!({
        "title": "Pick",
        "blocks": [{ "kind": "media", "src": id }],
        "parts": [],
        "attachments": [{ "kind": "picture", "at": id }, { "kind": "file", "at": padded }, { "kind": "file", "at": id.to_lowercase() }, { "kind": "file", "at": "att_notes.txt" }, { "kind": "link", "at": id }],
    }))
    .unwrap();
    assert_eq!(raise.files_mut().kept_refs(), AskKeptRefs { attachments: vec![id.into()], ..Default::default() });
    let paths: Vec<String> = raise.files_mut().named().into_iter().map(|(p, ..)| p).collect();
    assert_eq!(paths, [id.to_owned(), id.to_lowercase(), "att_notes.txt".into()], "the block's alone, and what is no id");
    raise.kept_media = vec![kept(id, false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA1", "shot.png", "image/png")];
    let named = raise.with_kept_media().into_owned();
    let ReviewBlock::Media(shot) = &named.blocks[0] else { panic!() };
    assert_eq!(shot.src, "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA1");
    assert_eq!(named.attachments, raise.attachments, "what it brings is left as it named it");
    for at in [format!("\u{feff}{id}"), format!("{id}\u{feff}"), format!(" \u{feff}pill-att://{id}")] {
        for kind in ["picture", "file"] {
            let brought: Attachment = serde_json::from_value(json!({ "kind": kind, "at": at })).unwrap();
            assert!(brought.check().unwrap_err().contains("U+FEFF"), "{at:?}");
        }
        let block: ReviewBlock = serde_json::from_value(json!({ "kind": "media", "src": at })).unwrap();
        assert!(block.check().unwrap_err().contains("U+FEFF"), "{at:?}");
    }
}

/// What an ask in the record shows as files is found in every place it
/// shows one, and in none of its words.
#[test]
fn an_asks_files_are_never_what_its_words_name() {
    let att = |n: u8| format!("pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA{n}");
    let words = "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    let mut ask: crate::ask::Ask = serde_json::from_value(json!({
        "id": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV",
        "title": words,
        "state": "open",
        "raised": { "at": 1, "by": { "kind": "hub" } },
        "brief": { "context": words },
        "context": words,
        "blocks": [
            { "kind": "media", "src": att(1), "title": words, "caption": words, "alt": words },
            { "kind": "gallery", "caption": words, "items": [{ "src": att(2) }] },
            { "kind": "compare", "items": [{ "label": words, "block": { "kind": "html_view", "path": att(3) } }, { "label": "B", "block": { "kind": "html_view", "html": words } }] },
            { "kind": "quote", "text": words },
            { "kind": "code", "text": words, "path": words },
            { "kind": "diff", "path": words, "before": words, "after": words },
            { "kind": "link", "url": "https://example.com", "title": words, "note": words },
        ],
        "parts": [{ "id": "p1", "spec": { "kind": "choice", "question": words, "options": [{ "id": "a", "label": words, "consequence": words, "blocks": [{ "kind": "media", "src": att(4) }] }] }, "blocks": [{ "kind": "media", "src": att(5) }] }],
        "attachments": [{ "kind": "picture", "at": att(6) }, { "kind": "file", "at": att(7), "title": words, "note": words }, { "kind": "link", "at": words, "title": words, "note": words }],
        "rev": 1,
        "created_rev": 1,
    }))
    .unwrap();
    let mut found = ask.files_mut().kept_refs().attachments;
    found.sort_unstable();
    assert_eq!(found, (1..=7).map(att).collect::<Vec<_>>());
}

/// An update's blocks and the parts it adds or rewrites are named as
/// kept too; as sent, what the hub kept is left out; a caller's
/// `kept_media` is never in the tool's schema.
#[test]
fn an_update_is_named_as_kept_and_sent_as_its_caller_sent_it() {
    let mut update: AskUpdate = serde_json::from_value(json!({
        "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV",
        "reason": "New shots",
        "blocks": [{ "kind": "gallery", "items": [{ "src": "s/1.png" }] }],
        "add_parts": [{ "kind": "choice", "question": "Ship?", "options": [{ "id": "y", "label": "Yes", "consequence": "Ships." }], "blocks": [{ "kind": "media", "src": "s/2.png" }] }],
    }))
    .unwrap();
    let paths: Vec<String> = update.files_mut().named().into_iter().map(|(p, ..)| p).collect();
    assert_eq!(paths, ["s/1.png", "s/2.png"]);
    let original = update.clone();
    update.kept_media = vec![kept("s/1.png", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA1", "1.png", "image/png")];
    assert_eq!(*Command::AskUpdate(update.clone()).as_sent(), Command::AskUpdate(original));
    let named = update.with_kept_media();
    let Some(blocks) = &named.blocks else { panic!() };
    let ReviewBlock::Gallery(gallery) = &blocks[0] else { panic!() };
    assert_eq!((gallery.items[0].src.as_str(), gallery.items[0].title.as_str()), ("pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA1", "1.png"));
    let ReviewBlock::Media(two) = &named.add_parts[0].blocks[0] else { panic!() };
    assert_eq!(two.src, "s/2.png");
    let schema = serde_json::to_string(&schemars::schema_for!(AskRaise)).unwrap() + &serde_json::to_string(&schemars::schema_for!(AskUpdate)).unwrap();
    assert!(!schema.contains("kept_media"), "the hub's alone: never offered to a caller");
}

/// The kind the hub stamps on a `vault_unlock` part is its own: as sent,
/// an ask raised or updated is its caller's, stamped or not, whichever
/// kind it was, with files kept of it or none; and nothing else of the
/// part is left out.
#[test]
fn an_unlocks_stamped_kind_is_left_out_of_an_ask_as_sent() {
    use crate::vault::SecretKind;
    let unlock = |secret: &str| json!({ "id": secret, "kind": "vault_unlock", "secret": secret, "action": "secret_env", "reason": "Sign in", "target": "a-job" });
    let stamp = |part: &mut NewPart, kind: SecretKind| {
        if let crate::ask::PartSpec::VaultUnlock { secret_kind, .. } = &mut part.spec {
            *secret_kind = Some(kind);
        }
    };
    let text = json!({ "id": "why", "kind": "text", "question": "Why?" });
    let raise: AskRaise = serde_json::from_value(json!({ "title": "The vault", "parts": [text, unlock("GH_LOGIN"), unlock("DEPLOY_KEY")] })).unwrap();
    let update: AskUpdate = serde_json::from_value(json!({ "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV", "reason": "The key too", "add_parts": [unlock("DEPLOY_KEY")], "replace_parts": [unlock("GH_LOGIN")] })).unwrap();
    for command in [Command::AskRaise(raise.clone()), Command::AskUpdate(update.clone())] {
        assert!(matches!(command.as_sent(), std::borrow::Cow::Borrowed(_)), "nothing filled in: {command:?}");
    }
    let media = vec![kept("s/1.png", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA1", "1.png", "image/png")];
    for kind in SecretKind::ALL {
        for kept_media in [vec![], media.clone()] {
            // One part stamped is enough, whichever it is.
            for at in [1, 2] {
                let mut stamped = AskRaise { kept_media: kept_media.clone(), ..raise.clone() };
                stamp(&mut stamped.parts[at], kind);
                assert_ne!(stamped, raise);
                assert_eq!(*Command::AskRaise(stamped).as_sent(), Command::AskRaise(raise.clone()), "{kind:?} {at}");
            }
            for (add, replace) in [(true, false), (false, true), (true, true)] {
                let mut stamped = AskUpdate { kept_media: kept_media.clone(), ..update.clone() };
                for part in stamped.add_parts.iter_mut().filter(|_| add).chain(stamped.replace_parts.iter_mut().filter(|_| replace)) {
                    stamp(part, kind);
                }
                assert_ne!(stamped, update);
                assert_eq!(*Command::AskUpdate(stamped).as_sent(), Command::AskUpdate(update.clone()), "{kind:?} {add} {replace}");
            }
        }
    }
}

/// An ask raised and a notice posted take the deliverables they arrive
/// with, said flat and short; left out, null or empty they are the
/// command as it was, byte for byte.
#[test]
fn an_ask_and_a_notice_take_deliverables_and_say_nothing_of_none() {
    let id = "del_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    let ask = |extra: Value| {
        let mut args = json!({ "title": "Ship it?", "parts": [] });
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        serde_json::from_value::<AskRaise>(args).unwrap()
    };
    let notice = |extra: Value| {
        let mut args = json!({ "text": "Shipped" });
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        serde_json::from_value::<NoticePost>(args).unwrap()
    };
    for none in [json!({}), json!({ "deliverables": null }), json!({ "deliverables": [] })] {
        assert!(serde_json::to_value(ask(none.clone())).unwrap().get("deliverables").is_none(), "{none}");
        assert!(serde_json::to_value(notice(none.clone())).unwrap().get("deliverables").is_none(), "{none}");
    }
    let given = json!({ "deliverables": [{ "deliverable": id, "title": "The plan" }] });
    let (raised, posted) = (ask(given.clone()), notice(given.clone()));
    assert_eq!((&raised.deliverables, raised.deliverables[0].deliverable.as_str()), (&posted.deliverables, id));
    assert_eq!(serde_json::to_value(&raised).unwrap()["deliverables"], given["deliverables"]);
    assert_eq!(*Command::AskRaise(raised.clone()).as_sent(), Command::AskRaise(raised), "as its caller sent it");
    for name in ["ask.raise", "notice.post"] {
        let spec = registry().into_iter().find(|spec| spec.name == name).unwrap();
        let field = &spec.args["properties"]["deliverables"];
        assert_eq!((&field["type"], &field["items"]["type"]), (&json!("array"), &json!("object")), "{name}: {field}");
        let said = field["description"].as_str().unwrap();
        // Typed on a notice; in words on an ask, which is held to 4 KiB as sent.
        if name == "notice.post" {
            assert_eq!(field["items"]["required"], json!(["deliverable"]), "{field}");
            for wanted in ["deliverable", "revision", "compare_from", "title", "summary"] {
                assert!(field["items"]["properties"].get(wanted).is_some(), "{wanted}: {field}");
            }
        } else {
            assert!(said.contains("{deliverable,revision?,compare_from?,title?,summary?}"), "{said}");
        }
        assert!(said.to_lowercase().contains(&format!("at most {}", crate::DELIVERABLE_REFS_MOST)) && said.contains("`deliverable_commit`"), "{name}: {said}");
        for never in ["$ref", "oneOf", "$defs"] {
            assert!(!field.to_string().contains(never), "{name}: {field}");
        }
    }
}

/// The project an ask is raised in is the hub's alone: never offered in
/// the tool's schema, left out when none, and (the hub's same intent
/// each try) kept as sent.
#[test]
fn an_asks_project_is_the_hubs_never_in_the_schema_and_kept_as_sent() {
    let schema = serde_json::to_value(schemars::schema_for!(AskRaise)).unwrap();
    let properties = schema.get("properties").and_then(serde_json::Value::as_object).expect("AskRaise's schema names its properties");
    assert!(properties.contains_key("title") && properties.contains_key("thread"), "{properties:?}");
    assert!(!properties.contains_key("project"), "the hub's alone: never offered to a caller");
    let mut raise: AskRaise = serde_json::from_value(json!({ "title": "Confirm", "parts": [] })).unwrap();
    assert_eq!(raise.project, None);
    assert!(serde_json::to_value(&raise).unwrap().get("project").is_none(), "left out when none");
    let project: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
    raise.project = Some(project.clone());
    let wire = serde_json::to_value(&raise).unwrap();
    assert_eq!(wire.get("project"), Some(&json!(project)));
    assert_eq!(serde_json::from_value::<AskRaise>(wire).unwrap().project, Some(project));
    let command = Command::AskRaise(raise);
    assert!(matches!(command.as_sent(), std::borrow::Cow::Borrowed(_)), "the hub's same intent each try: kept as sent");
}

/// Where the harness that asks for a helper is, and on which machine: left
/// out where not known, so a command kept from before reads, and is written,
/// as it was.
#[test]
fn a_helper_wanted_from_before_says_nothing_of_where_it_was_asked_from() {
    let parent = "thr_01JD0000000000000000000001";
    let old = json!({ "parent": parent, "title": "Helps" });
    let wanted: HelperWanted = serde_json::from_value(old).unwrap();
    assert_eq!((wanted.caller_in_vm, &wanted.caller_node), (None, &None));
    let written = serde_json::to_value(&wanted).unwrap();
    assert!(written.get("caller_in_vm").is_none() && written.get("caller_node").is_none(), "{written}");
    let node: NodeId = "nod_01JD0000000000000000000001".parse().unwrap();
    for in_vm in [true, false] {
        let said = HelperWanted { caller_in_vm: Some(in_vm), caller_node: Some(node.clone()), ..wanted.clone() };
        let written = serde_json::to_value(&said).unwrap();
        assert_eq!((&written["caller_in_vm"], &written["caller_node"]), (&json!(in_vm), &json!(node)));
        assert_eq!(serde_json::from_value::<HelperWanted>(written).unwrap(), said);
    }
}

/// Where a run was asked for from is the hub's weighing of it then, another
/// maybe when it is asked again: left out as sent, and the question is the same
/// as one a hub from before this kept. Never where that is an Isolated VM: that
/// and its machine stay, so nothing let start outside one answers for it.
#[test]
fn a_helper_wanted_is_as_sent_without_where_it_was_asked_from_but_from_a_vm() {
    let node = |n: u8| -> NodeId { format!("nod_01JD000000000000000000000{n}").parse().unwrap() };
    let wanted = |caller_in_vm: Option<bool>, caller_node: Option<NodeId>| {
        let old: HelperWanted = serde_json::from_value(json!({ "parent": "thr_01JD0000000000000000000001", "title": "Helps" })).unwrap();
        Command::HubHelperWanted(HelperWanted { caller_in_vm, caller_node, ..old })
    };
    let before = wanted(None, None);
    assert!(matches!(before.as_sent(), std::borrow::Cow::Borrowed(_)));
    for (in_vm, on) in [(None, Some(node(1))), (Some(false), Some(node(1))), (Some(false), Some(node(2))), (Some(false), None)] {
        assert_eq!(*wanted(in_vm, on.clone()).as_sent(), before, "{in_vm:?} on {on:?}");
    }
    for on in [Some(node(1)), Some(node(2)), None] {
        let from_vm = wanted(Some(true), on);
        assert!(matches!(from_vm.as_sent(), std::borrow::Cow::Borrowed(_)), "kept whole: {from_vm:?}");
        assert_ne!(*from_vm.as_sent(), before);
    }
    assert_ne!(*wanted(Some(true), Some(node(1))).as_sent(), *wanted(Some(true), Some(node(2))).as_sent());
}
