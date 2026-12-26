//! The reads of a project's wiki (`pill_proto::reads`): `wiki.index`,
//! `wiki.read`, `wiki.search`, `wiki.history` and `wiki.asset_list`,
//! answered for a thread's tools, a client's `get` and the local socket
//! alike, and `wiki.asset_read`, a kept picture's bytes for the member's
//! app and for a thread to look at. The record decides who reads what: a
//! thread its own project's wiki alone, the member and the hub any
//! project's.

use pill_proto::reads::ReadView;
use pill_proto::{Actor, Millis, WikiAssetListArgs, WikiAssetReadArgs, WikiHistoryArgs, WikiIndexArgs, WikiReadArgs, WikiSearchArgs};
use pill_record::RecordStore;
use serde_json::{json, Value};

use crate::record::Record;
use crate::visual_render::{thumbnail, THUMB_PX_LEAST, THUMB_PX_MOST};

/// One of the wiki's reads, for a caller.
pub async fn read(record: &Record, actor: &Actor, name: &str, args: Value, now: Millis) -> Result<Value, String> {
    let args = if args.is_null() { json!({}) } else { args };
    let shape = |err: serde_json::Error| format!("the arguments of `{name}`: {err}");
    let who = actor.clone();
    let agent = matches!(actor, Actor::Thread { .. });
    // What a list or a page read asks of its view (Hill-Climb Wave 3).
    let mut index_page: Option<(Option<ReadView>, Vec<String>, Option<String>)> = None;
    let mut page_view: Option<ReadView> = None;
    // One heading's section of a page, as `wiki.read` asks it (WB-3C).
    let mut page_section: Option<String> = None;
    let answer = match name {
        "wiki.index" => {
            let asked: WikiIndexArgs = crate::tool_args::from_args(args).map_err(shape)?;
            crate::projection::parse_offset_cursor(asked.cursor.as_deref())?;
            index_page = Some((asked.view, asked.fields.clone(), asked.cursor.clone()));
            record.read(move |store| Ok((store.revision(), store.wiki_index(&who, &asked, now)))).await
        }
        "wiki.read" => {
            let asked: WikiReadArgs = crate::tool_args::from_args(args).map_err(shape)?;
            if let Some(raw) = asked.section.as_deref() {
                if raw.trim().is_empty() {
                    return Err("`section` must name a Markdown heading".into());
                }
                if asked.view == Some(ReadView::Brief) {
                    return Err("`section` cannot be combined with `view: \"brief\"`; omit `view` or pass `view: \"full\"`".into());
                }
            }
            page_view = asked.view;
            page_section = asked.section.clone();
            read_page(record, who, asked, now).await
        }
        "wiki.search" => {
            let asked: WikiSearchArgs = crate::tool_args::from_args(args).map_err(shape)?;
            record.read(move |store| Ok((store.revision(), store.wiki_search(&who, &asked, now)))).await
        }
        "wiki.history" => {
            let asked: WikiHistoryArgs = crate::tool_args::from_args(args).map_err(shape)?;
            record.read(move |store| Ok((store.revision(), store.wiki_history(&who, &asked)))).await
        }
        "wiki.asset_list" => {
            let asked: WikiAssetListArgs = crate::tool_args::from_args(args).map_err(shape)?;
            record.read(move |store| Ok((store.revision(), store.wiki_asset_list(&who, &asked)))).await
        }
        other => return Err(format!("`{other}` is not one of the wiki's reads")),
    };
    let (rev, answer) = answer.map_err(|err| err.to_string())?;
    let mut answer = answer.map_err(|err| err.to_string())?;
    // A thread is given no `null` field: a guard, as a page leaves out what
    // is not set already.
    if name == "wiki.read" && matches!(actor, Actor::Thread { .. }) {
        crate::reads::strip_nulls(&mut answer);
    }
    answer["rev"] = json!(rev);
    // One section asked: that heading through the next of its level or
    // higher, the page's headings beside it, saying what was left out.
    if let Some(section) = page_section.as_deref() {
        crate::projection::section_wiki_page(&mut answer, section)?;
    }
    // A page is read whole unless `brief` is asked: never cut unseen.
    if page_view == Some(ReadView::Brief) {
        crate::projection::brief_wiki_page(&mut answer);
        answer["view"] = json!(ReadView::Brief);
    }
    if let Some((view, fields, cursor)) = index_page {
        wiki_index_page(&mut answer, view, &fields, cursor.as_deref(), agent)?;
    }
    Ok(answer)
}

/// A wiki read's answer at the record's revision, or why it was not read.
type PageRead = Result<(pill_proto::Revision, Result<Value, pill_record::StoreError>), crate::record::RecordError>;

/// `wiki.read`'s page, on the point look-up readers (`Record::read_fast`):
/// a page by its key, its folder's slugs by their index when it is
/// missing, its caller by key, so a burst of long shared reads never holds
/// it up (#52771). A group's conversation, whose people are resolved from
/// every contact, is read on the shared readers instead; a refusal is
/// answered as it is, never read again there.
async fn read_page(record: &Record, who: Actor, asked: WikiReadArgs, now: Millis) -> PageRead {
    let (fast_who, fast_asked) = (who.clone(), asked.clone());
    let (rev, fast) = record.read_fast(move |store| Ok((store.revision(), store.wiki_read_if_fast(&fast_who, &fast_asked, now)))).await?;
    match fast {
        Ok(Some(page)) => Ok((rev, Ok(page))),
        Err(err) => Ok((rev, Err(err))),
        Ok(None) => record.read(move |store| Ok((store.revision(), store.wiki_read(&who, &asked, now)))).await,
    }
}

/// `wiki.index` as a thread's page (Hill-Climb Wave 3): from `cursor`'s
/// offset, each page `brief` ([`crate::projection::brief_wiki_entry`],
/// with no folders or schedule) unless it asks `full` or names `fields`,
/// only the `fields` it names, and (for a thread, or a member asking
/// `brief`) held near [`crate::projection::AGENT_READ_BYTE_CAP`] bytes, at
/// least one page kept, `next_cursor` saying where to read on. A member's
/// index with none of these is left whole. `fields` are held to an
/// entry's keys ([`wiki_entry_keys`]), an empty page too.
fn wiki_index_page(answer: &mut Value, view: Option<ReadView>, fields: &[String], cursor: Option<&str>, agent: bool) -> Result<(), String> {
    use crate::projection::{self, AGENT_READ_BYTE_CAP, NOTE_RESERVE};
    let picked = projection::has_fields(fields);
    if !agent && view.is_none() && !picked && cursor.is_none() {
        return Ok(());
    }
    let offset = projection::parse_offset_cursor(cursor)?;
    let view = projection::effective_view(view, agent, picked, false);
    // Several contact wikis at once (a group's own, or `all_contacts`):
    // each one's pages brief unless `full` is asked, the list whole.
    if answer.get("pages").is_none() {
        if let Some(Value::Array(contacts)) = answer.get_mut("contacts") {
            for contact in contacts.iter_mut() {
                if let Some(Value::Array(pages)) = contact.get_mut("pages") {
                    if view == ReadView::Brief {
                        let taken = std::mem::take(pages);
                        *pages = taken.into_iter().map(projection::brief_wiki_entry).collect();
                    }
                    if picked {
                        projection::check_fields(fields, &wiki_entry_keys(), view)?;
                        let taken = std::mem::take(pages);
                        *pages = taken.into_iter().map(|page| projection::select_fields(page, fields)).collect();
                    }
                }
                if view == ReadView::Brief {
                    if let Value::Object(map) = contact {
                        map.remove("folders");
                    }
                }
            }
            answer["view"] = json!(view);
            if agent || view == ReadView::Brief {
                hold_contacts_to_cap(answer);
            }
            return Ok(());
        }
    }
    let pages: Vec<Value> = match answer.get_mut("pages").map(Value::take) {
        Some(Value::Array(pages)) => pages,
        _ => Vec::new(),
    };
    let total = pages.len();
    let mut pages: Vec<Value> = pages.into_iter().skip(offset).collect();
    if view == ReadView::Brief {
        pages = pages.into_iter().map(projection::brief_wiki_entry).collect();
        if let Value::Object(map) = answer {
            map.remove("folders");
            map.remove("schedule");
        }
    }
    let mut checked = projection::FieldsCheck::default();
    if picked {
        checked = projection::check_fields(fields, &wiki_entry_keys(), view)?;
        pages = pages.into_iter().map(|page| projection::select_fields(page, fields)).collect();
    }
    answer["view"] = json!(view);
    answer["total"] = json!(total);
    answer["pages"] = json!([]);
    checked.mark(answer);
    let kept = if agent || view == ReadView::Brief {
        let overhead = projection::json_bytes(answer) + NOTE_RESERVE + checked.note_bytes();
        projection::cap_json_array(pages, AGENT_READ_BYTE_CAP, overhead).0
    } else {
        pages
    };
    let reached = offset + kept.len();
    if total > reached {
        let remaining = total - reached;
        let next = projection::offset_cursor(reached);
        answer["truncated"] = json!(true);
        answer["remaining"] = json!(remaining);
        answer["next_cursor"] = json!(next);
        // A thread's index is capped whatever its view: `view="full"`
        // reads on only for a member's brief one.
        let or_full = if agent { "" } else { "view=\"full\", or " };
        answer["note"] = json!(format!("{remaining} more pages; pass cursor=\"{next}\" (or {or_full}wiki_read a slug)"));
    }
    answer["pages"] = Value::Array(kept);
    checked.say(answer);
    Ok(())
}

/// Several contact wikis' index (a group's own, or `all_contacts`) held
/// near [`crate::projection::AGENT_READ_BYTE_CAP`] as a whole: each
/// wiki's pages to a fair share of it, each saying its `total` and, cut,
/// how many more there are and how to read them (`wiki_index` with that
/// `contact`); then the list of wikis itself, where even that is over. The
/// answer says its `total` pages and whether anything was left out.
fn hold_contacts_to_cap(answer: &mut Value) {
    use crate::projection::{self, AGENT_READ_BYTE_CAP, NOTE_RESERVE};
    let Some(Value::Array(contacts)) = answer.get_mut("contacts") else { return };
    let share = ((AGENT_READ_BYTE_CAP - NOTE_RESERVE) / contacts.len().max(1)).max(512);
    let (mut total, mut truncated) = (0usize, false);
    for contact in contacts.iter_mut() {
        let Some(Value::Array(pages)) = contact.get_mut("pages").map(Value::take) else {
            total += contact.get("page_count").and_then(Value::as_u64).unwrap_or(0) as usize;
            continue;
        };
        let count = pages.len();
        total += count;
        contact["pages"] = json!([]);
        let overhead = projection::json_bytes(contact) + NOTE_RESERVE / 2;
        let (kept, dropped) = projection::cap_json_array(pages, share, overhead);
        contact["pages"] = Value::Array(kept);
        contact["total"] = json!(count);
        if dropped > 0 {
            truncated = true;
            let id = contact.get("contact").and_then(Value::as_str).unwrap_or_default().to_owned();
            contact["truncated"] = json!(true);
            contact["note"] = json!(format!("{dropped} more pages: wiki_index(contact: \"{id}\")"));
        }
    }
    // Still over (many wikis): the list itself is cut, saying so.
    let listed = contacts.len();
    let whole = std::mem::take(contacts);
    let (kept, dropped) = projection::cap_json_array(whole, AGENT_READ_BYTE_CAP, NOTE_RESERVE);
    *contacts = kept;
    answer["total"] = json!(total);
    if dropped > 0 {
        truncated = true;
        answer["note"] = json!(format!("{dropped} more of {listed} contact wikis: read one with wiki_index(contact: \"ctc_…\")"));
    }
    if truncated {
        answer["truncated"] = json!(true);
    }
}

/// The keys of a page's entry in the wiki's index, as `fields` names them:
/// a full entry's are its type's own ([`pill_proto::WikiIndexEntry`]); a
/// brief one's, those [`crate::projection::brief_wiki_entry`] keeps.
pub fn wiki_entry_keys() -> crate::projection::EntryKeys {
    let (full, open) = pill_proto::reads::schema_keys::<pill_proto::WikiIndexEntry>();
    let mut keys = crate::projection::EntryKeys::new("a page's entry", &[], WIKI_BRIEF_KEYS);
    keys.full = full;
    keys.open = open;
    keys.unknown_hint = Some("A page's body is read by its slug with `wiki_read`".into());
    keys
}

/// What a brief entry of the wiki's index keeps
/// ([`crate::projection::brief_wiki_entry`]).
pub const WIKI_BRIEF_KEYS: &[&str] = &["slug", "title", "summary", "version", "freshness", "pinned", "archived", "stale_reason", "body_bytes", "over_soft_limit", "watch_paths"];

/// `wiki.asset_read`: a picture a project's wiki keeps, whole, in base64,
/// with the type its bytes say it is, for the member's app to draw it in a
/// page and for a thread to look at (a raster goes to it as an image,
/// `crate::tools::IMAGE_RESULT_TOOLS`). Read only through an asset the
/// record says the caller may see (with `project`, one of that project
/// alone), so another project's, or none, is refused alike.
///
/// With `max_px`, a PNG larger than that is answered as a thumbnail
/// ([`crate::visual_render::thumbnail`], as `attachment.picture` makes one):
/// `thumbnail: true`, the `size`, `width` and `height` of the PNG sent, and
/// neither `sha256` nor `immutable`, which are the kept file's. Anything
/// else is answered as kept.
///
/// An asset never changes: its id names the same bytes for good, so an app
/// may keep what it read for as long as it likes. It is drawn from a
/// `data:` address (an SVG never from a `blob:` one), never served from an
/// address of the hub's, so nothing in it runs where the app does.
pub async fn asset_read(way: Option<&crate::way_in::WayIn>, record: &Record, actor: &Actor, args: Value) -> Result<Value, String> {
    // A thread (a lazy tool since TP-2) reads only a picture of a wiki it
    // may read, as `wiki.asset_list` holds it (`scope_to_read`); a contact's
    // conversation is refused before (`reads::held_from_thread`).
    if !matches!(actor, Actor::Member { .. } | Actor::Hub | Actor::Thread { .. }) {
        return Err("a wiki's kept picture is read by a member or a thread".into());
    }
    let asked: WikiAssetReadArgs = crate::tool_args::from_args(if args.is_null() { json!({}) } else { args }).map_err(|err| format!("the arguments of `wiki.asset_read`: {err}"))?;
    let who = actor.clone();
    let max_px = asked.max_px.map(|px| px.clamp(THUMB_PX_LEAST, THUMB_PX_MOST));
    let fit = asked.fit.unwrap_or_default();
    let asset = record.read(move |store| store.wiki_asset(&who, &asked)).await.map_err(|err| err.to_string())?;
    let way = way.ok_or("a wiki's pictures are read on the hub")?;
    let (store, at, media_type) = (way.wiki_assets.clone(), asset.at.clone(), asset.media_type.clone());
    let kept = tokio::task::spawn_blocking(move || {
        // Its bytes gone from the disk, or no longer what was kept: as good
        // as none, and never sent as something else.
        let kept = store.get(&at).filter(|kept| kept.media_type == media_type)?;
        let small = max_px.filter(|_| kept.media_type == "image/png").and_then(|px| thumbnail(&kept.bytes, px, fit));
        Some((kept, small))
    })
    .await
    .map_err(|err| err.to_string())?;
    let (kept, small) = kept.ok_or_else(|| no_longer_kept(&asset))?;
    let mut answer = asset.listed();
    answer["project"] = json!(asset.project);
    if asset.contact.is_some() {
        answer["contact"] = json!(asset.contact);
    }
    match small {
        Some((png, width, height)) => {
            // Not the kept file's bytes: nothing said of those stands for
            // these.
            if let Some(answer) = answer.as_object_mut() {
                answer.remove("sha256");
            }
            answer["thumbnail"] = json!(true);
            answer["size"] = json!(png.len());
            answer["width"] = json!(width);
            answer["height"] = json!(height);
            answer["bytes_b64"] = json!(crate::pictures::base64_encode(&png));
        }
        None => {
            answer["bytes_b64"] = json!(crate::pictures::base64_encode(&kept.bytes));
            answer["immutable"] = json!(true);
        }
    }
    Ok(answer)
}

/// Why an asset the record holds is not read or saved: its bytes are gone
/// from the hub's disk, or are no longer those that were kept
/// ([`crate::wiki_assets::WikiAssets::get`]).
pub(crate) fn no_longer_kept(asset: &pill_proto::WikiAsset) -> String {
    format!("the picture of `{}` is no longer kept", asset.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record opened as the hub opens it, its owner, and a project whose
    /// wiki holds `body` at `guide` (version 1) and then `body` with a
    /// part added (version 2); the transcripts kept open beside it.
    async fn a_wiki(name: &str, body: &str) -> (Record, Actor, pill_proto::ProjectId, Millis, crate::transcripts::Transcripts) {
        use pill_proto::command::{Command, ProjectCreate};
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("pill-hub-wiki-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now: Millis = 1_800_000_000_000;
        let clock = Arc::new(crate::clock::ManualClock::at(now));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: std::time::Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let me = Actor::Member { member: owner };
        let apply = |id: &str, command: Command| record.apply(pill_proto::Envelope::new(id, me.clone(), command));
        let made = apply("p", Command::ProjectCreate(ProjectCreate { id: None, name: "Engineering".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).await.unwrap();
        let project: pill_proto::ProjectId = match made.output {
            pill_proto::Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        let write = |body: String, expected: Option<u32>| pill_proto::WikiWrite { project: Some(project.clone()), slug: "guide".into(), title: expected.is_none().then(|| "Guide".into()), summary: Some("How the service is set up and run".into()), body, expected_version: expected, change_summary: "Written".into(), ..Default::default() };
        apply("w1", Command::WikiWrite(write(body.to_owned(), None))).await.unwrap();
        apply("w2", Command::WikiWrite(write(format!("{body}\n## Later\nAdded.\n"), Some(1)))).await.unwrap();
        (record, me, project, now, transcripts)
    }

    /// The writer of a project's Rules page past 8,192 bytes is told that
    /// its readers may never see it whole, at any write that leaves it so;
    /// at or under, and on any other page, nothing is said. The read
    /// itself is never cut.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_long_rules_page_is_said_to_its_writer_and_never_cut_for_its_reader() {
        use pill_proto::{command::Command, WIKI_RULES_SLUG, WIKI_RULES_SPILL};
        assert_eq!(WIKI_RULES_SPILL, 8_192);
        let (record, me, project, now, _transcripts) = a_wiki("rules-spill", "# Guide\n").await;
        let write = |slug: &str, body: String, expected: Option<u32>| {
            let page = pill_proto::WikiWrite { project: Some(project.clone()), slug: slug.into(), title: Some("A page".into()), summary: Some("How we work".into()), body, expected_version: expected, change_summary: "Written".into(), ..Default::default() };
            let envelope = pill_proto::Envelope::new(format!("{slug}-{expected:?}"), me.clone(), Command::WikiWrite(page));
            let applied = record.apply(envelope);
            async move { serde_json::to_value(applied.await.unwrap().output).unwrap() }
        };
        let long = "é".repeat(WIKI_RULES_SPILL / 2);
        let at_most = write(WIKI_RULES_SLUG, long.clone(), Some(1)).await;
        assert!(at_most["version"] == 2 && at_most.get("note").is_none(), "{at_most}");
        let over = write(WIKI_RULES_SLUG, format!("{long}."), Some(2)).await;
        let note = over["note"].as_str().unwrap_or_else(|| panic!("{over}"));
        assert!(over["version"] == 3 && note.contains("8193 bytes, over 8 KiB") && note.contains("trim it or split it"), "{over}");
        let same = write(WIKI_RULES_SLUG, format!("{long}."), Some(3)).await;
        assert!(same["version"] == 3 && same["note"] == over["note"], "sent again unchanged: {same}");
        for slug in ["ops/rules", "handbook"] {
            let other = write(slug, format!("{long}."), None).await;
            assert!(other["version"] == 1 && other.get("note").is_none(), "{other}");
        }
        let whole = read(&record, &me, "wiki.read", json!({ "project": project, "slug": WIKI_RULES_SLUG }), now).await.unwrap();
        assert_eq!(whole["page"]["body"], json!(format!("{long}.")), "read whole");
    }

    /// WB-3C: `wiki.read` with `section` answers that heading's section
    /// of the page as it is now or of an earlier version, saying what it
    /// matched and how to read on; left out, the page is read whole as
    /// ever; blank, combined with `brief`, or naming no heading, refused.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn wiki_read_answers_one_section_and_the_whole_page_as_before() {
        let body = "# Guide\nIntro.\n\n## Overview\nWhat it is.\n\n### Detail\nDeeper.\n\n```\n## fenced\n```\n\n## Setup\nInstall it.\n";
        let (record, me, project, now, _transcripts) = a_wiki("section", body).await;
        let read_it = |args: Value| read(&record, &me, "wiki.read", args, now);
        // A body is kept without its trailing whitespace.
        let whole_body = format!("{body}\n## Later\nAdded.\n").trim_end().to_owned();

        let whole = read_it(json!({ "project": project, "slug": "guide" })).await.unwrap();
        assert_eq!(whole["page"]["body"], json!(whole_body), "{whole}");
        for key in ["section", "section_bytes", "headings"] {
            assert!(whole["page"].get(key).is_none(), "{key}: {whole}");
        }
        assert!(whole.get("note").is_none() && whole.get("view").is_none(), "{whole}");
        let full_view = read_it(json!({ "project": project, "slug": "guide", "view": "full" })).await.unwrap();
        assert_eq!(full_view["page"]["body"], whole["page"]["body"]);

        let overview = "## Overview\nWhat it is.\n\n### Detail\nDeeper.\n\n```\n## fenced\n```";
        for asked in [json!({ "project": project, "slug": "guide", "section": "## Overview" }), json!({ "project": project, "slug": "guide", "section": "overview", "view": "full" })] {
            let one = read_it(asked.clone()).await.unwrap();
            let page = &one["page"];
            assert_eq!(page["body"], json!(overview), "{asked}");
            assert_eq!((page["section"].clone(), page["section_bytes"].clone(), page["body_bytes"].clone()), (json!("## Overview"), json!(overview.len()), json!(whole_body.len())));
            assert_eq!(page["headings"], json!(["# Guide", "## Overview", "### Detail", "## Setup", "## Later"]));
            assert_eq!((page["version"].clone(), page["slug"].clone()), (json!(2), json!("guide")));
            assert!(one["rev"].as_u64().is_some() && one["note"].as_str().unwrap().starts_with("section `## Overview` ("), "{one}");
        }
        // An earlier version is sectioned as it was then.
        let old = read_it(json!({ "project": project, "slug": "guide", "version": 1, "section": "Setup" })).await.unwrap();
        assert_eq!((old["revision"]["body"].clone(), old["revision"]["version"].clone(), old["revision"]["body_bytes"].clone()), (json!("## Setup\nInstall it."), json!(1), json!(body.trim_end().len())), "{old}");
        let later = read_it(json!({ "project": project, "slug": "guide", "version": 1, "section": "Later" })).await.unwrap_err();
        assert!(later.starts_with("no section `Later` on this page; its headings: # Guide, ## Overview, ### Detail, ## Setup"), "{later}");

        for blank in ["", "   "] {
            let why = read_it(json!({ "project": project, "slug": "guide", "section": blank })).await.unwrap_err();
            assert_eq!(why, "`section` must name a Markdown heading", "{blank:?}");
        }
        let why = read_it(json!({ "project": project, "slug": "guide", "section": "Overview", "view": "brief" })).await.unwrap_err();
        assert_eq!(why, "`section` cannot be combined with `view: \"brief\"`; omit `view` or pass `view: \"full\"`");
        let why = read_it(json!({ "project": project, "slug": "guide", "section": "## fenced" })).await.unwrap_err();
        assert!(why.starts_with("no section `## fenced` on this page; its headings: # Guide,") && !why.contains("## fenced,"), "{why}");

        // A brief read is as before, its note naming `section` when cut.
        let brief = read_it(json!({ "project": project, "slug": "guide", "view": "brief" })).await.unwrap();
        assert_eq!(brief["view"], json!("brief"));
        assert_eq!(brief["page"]["headings"], json!(["# Guide", "## Overview", "### Detail", "## Setup", "## Later"]));
        assert!(brief.get("note").is_none(), "a short page is previewed whole: {brief}");
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    fn index(pages: usize) -> Value {
        let pages: Vec<Value> = (0..pages)
            .map(|n| json!({ "slug": format!("page-{n:03}"), "title": format!("Page {n}"), "summary": "s".repeat(150), "version": 1, "freshness": "fresh", "pinned": false, "archived": false, "updated_at": 1, "verified_at": 1, "updated_by": { "kind": "hub" } }))
            .collect();
        json!({ "project": "prj_1", "pages": pages, "folders": [], "schedule": null })
    }

    /// Contact Wikis S1a (P2-5): a group's index of its people's wikis is
    /// held near the agent cap as a whole, each wiki's pages to its share,
    /// saying each one's total and how to read the rest.
    #[test]
    fn a_groups_wiki_index_is_held_to_the_cap_and_says_how_to_read_on() {
        let member = |id: &str, pages: usize| {
            let pages: Vec<Value> = (0..pages)
                .map(|n| json!({ "slug": format!("page-{n:03}"), "title": format!("Page {n}"), "summary": "s".repeat(110), "version": 1, "freshness": "fresh", "pinned": false, "archived": false, "updated_at": 1, "verified_at": 1 }))
                .collect();
            json!({ "contact": id, "name": id, "writable": true, "pages": pages, "folders": [] })
        };
        let mut answer = json!({ "contacts": [member("ctc_a", 120), member("ctc_b", 3)] });
        wiki_index_page(&mut answer, None, &[], None, true).unwrap();
        assert!(crate::projection::json_bytes(&answer) <= crate::projection::AGENT_READ_BYTE_CAP + crate::projection::NOTE_RESERVE, "{}", crate::projection::json_bytes(&answer));
        assert_eq!(answer["total"], json!(123));
        assert_eq!(answer["truncated"], json!(true));
        let big = &answer["contacts"][0];
        assert_eq!((big["total"].clone(), big["truncated"].clone()), (json!(120), json!(true)));
        assert!(big["note"].as_str().unwrap().contains("wiki_index(contact: \"ctc_a\")"), "{big}");
        assert!(big["pages"].as_array().unwrap().len() < 120);
        let small = &answer["contacts"][1];
        assert_eq!((small["total"].clone(), small["pages"].as_array().unwrap().len()), (json!(3), 3));
        assert!(small.get("truncated").is_none());
    }

    /// MCP Surface follow-up: `wiki_index`'s `fields` are held to a page
    /// entry's keys. None a key: refused, an empty index too; some: said,
    /// the page under the cap with its note; a full entry's own in a brief
    /// read is said to want `view: "full"`.
    #[test]
    fn a_wiki_indexs_fields_are_held_to_an_entrys_keys() {
        let why = wiki_index_page(&mut index(40), None, &names(&["body", "headings"]), None, true).unwrap_err();
        assert!(why.contains("`body`, `headings` are no key of a page's entry") && why.contains("`slug`") && why.contains("`wiki_read`"), "{why}");
        let why = wiki_index_page(&mut index(0), None, &names(&["body"]), None, true).unwrap_err();
        assert!(why.contains("`body` is no key"), "an empty index is checked too: {why}");
        let why = wiki_index_page(&mut index(0), None, &names(&["body"]), None, false).unwrap_err();
        assert!(why.contains("`body` is no key"), "the member's reading too: {why}");

        let mut partly = index(80);
        wiki_index_page(&mut partly, None, &names(&["slug", "summary", "body"]), None, true).unwrap();
        assert_eq!(partly["unknown_fields"], json!(["body"]), "{partly}");
        let note = partly["note"].as_str().unwrap();
        assert!(note.starts_with("`body` is no key") && note.contains("pass cursor="), "the fields' note before the paging one: {partly}");
        assert!(partly["pages"].as_array().unwrap().iter().all(|page| page.as_object().unwrap().keys().map(String::as_str).eq(["slug", "summary"])), "{partly}");
        assert!(partly.to_string().len() <= crate::projection::AGENT_READ_BYTE_CAP, "{} B", partly.to_string().len());

        let mut brief = index(3);
        wiki_index_page(&mut brief, Some(ReadView::Brief), &names(&["slug", "updated_by"]), None, true).unwrap();
        assert_eq!(brief["note"], json!("`updated_by` is in a full entry only: ask `view: \"full\"`."), "{brief}");
        assert!(brief.get("unknown_fields").is_none(), "{brief}");

        let mut fine = index(3);
        wiki_index_page(&mut fine, None, &names(&["slug", "watch_paths"]), None, true).unwrap();
        assert!(fine.get("unknown_fields").is_none() && fine.get("note").is_none(), "a key no entry here holds is still a key: {fine}");

        // WB-4A: the paths that changed are no brief entry's, but asked for
        // by name they are given, with no `view` to say.
        let mut flagged = index(1);
        flagged["pages"][0]["review_paths"] = json!(["crates/hub/src/wiki.rs"]);
        let mut brief = flagged.clone();
        wiki_index_page(&mut brief, None, &[], None, true).unwrap();
        assert!(brief["pages"][0].get("review_paths").is_none(), "{brief}");
        wiki_index_page(&mut flagged, None, &names(&["slug", "review_paths"]), None, true).unwrap();
        assert_eq!(flagged["pages"][0], json!({ "slug": "page-000", "review_paths": ["crates/hub/src/wiki.rs"] }), "{flagged}");
        assert!(flagged.get("note").is_none(), "{flagged}");
    }

    /// A thread's index is held to the cap whatever its view, so its note
    /// never offers `view="full"` as a way on, a full read's least of all;
    /// a member's brief one (capped for being brief) still does.
    #[test]
    fn a_wiki_index_note_offers_a_full_view_only_to_a_members_brief_read() {
        for (agent, view, offers_full) in [(true, None, false), (true, Some(ReadView::Brief), false), (true, Some(ReadView::Full), false), (false, Some(ReadView::Brief), true)] {
            let case = format!("agent={agent} view={view:?}");
            let mut answer = index(80);
            wiki_index_page(&mut answer, view, &[], None, agent).unwrap();
            let kept = answer["pages"].as_array().unwrap().len();
            assert!(kept < 80, "{case}: {answer}");
            let next = answer["next_cursor"].as_str().unwrap();
            let or = if offers_full { "view=\"full\", or " } else { "" };
            assert_eq!(answer["note"], json!(format!("{} more pages; pass cursor=\"{next}\" (or {or}wiki_read a slug)", 80 - kept)), "{case}");
            assert!(answer.to_string().len() <= crate::projection::AGENT_READ_BYTE_CAP, "{case}: {} B", answer.to_string().len());
        }
        // A member's full read from a cursor is whole to its end: no note.
        let mut whole = index(80);
        wiki_index_page(&mut whole, Some(ReadView::Full), &[], Some("offset:10"), false).unwrap();
        assert!(whole.get("note").is_none() && whole["pages"].as_array().unwrap().len() == 70, "{whole}");
    }

    /// The keys `fields` is held to are a page entry's own, and a brief
    /// entry gives exactly [`WIKI_BRIEF_KEYS`].
    #[test]
    fn wiki_entry_keys_are_an_entrys_own() {
        let keys = wiki_entry_keys();
        assert!(!keys.open);
        for key in ["slug", "title", "summary", "version", "freshness", "pinned", "archived", "stale_reason", "review_paths", "watch_paths", "updated_at", "verified_at", "updated_by", "body_bytes", "over_soft_limit"] {
            assert!(keys.full.iter().any(|k| k == key), "{key}: {:?}", keys.full);
        }
        assert_eq!(keys.full.len(), 15, "{:?}", keys.full);
        let whole: serde_json::Map<String, Value> = keys.full.iter().map(|key| (key.clone(), if ["pinned", "archived", "over_soft_limit"].contains(&key.as_str()) { json!(true) } else { json!("x") })).collect();
        let brief = crate::projection::brief_wiki_entry(Value::Object(whole));
        let mut got: Vec<&str> = brief.as_object().unwrap().keys().map(String::as_str).collect();
        got.sort_unstable();
        let mut said = WIKI_BRIEF_KEYS.to_vec();
        said.sort_unstable();
        assert_eq!(got, said);
    }
    /// #52771: with every shared reader held by a long read and more
    /// waiting behind them, `wiki.read` is answered at once, on the short
    /// readers, for the member and a project's thread alike: a page, an
    /// earlier version of it, and a missing one with its folder's hint;
    /// `wiki.index` and `wiki.search` still wait their turn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn wiki_read_is_answered_while_every_shared_reader_is_held() {
        use pill_proto::command::Command;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        let (record, me, project, now, _transcripts) = a_wiki("fast-read", "# Guide\nIntro.\n").await;
        let write = pill_proto::WikiWrite { project: Some(project.clone()), slug: "ops/runbook".into(), title: Some("Runbook".into()), summary: Some("What to run".into()), body: "Run it.".into(), ..Default::default() };
        record.apply(pill_proto::Envelope::new("ops", me.clone(), Command::WikiWrite(write))).await.unwrap();
        let made = record.apply(pill_proto::Envelope::new("t", me.clone(), Command::ThreadCreate(serde_json::from_value(json!({ "project": project, "title": "Reads" })).unwrap()))).await.unwrap();
        let thread = match made.output {
            pill_proto::Output::Created { row } => pill_proto::ThreadId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        let agent = Actor::Thread { thread };

        let held = Arc::new(AtomicBool::new(true));
        let inside = Arc::new(AtomicUsize::new(0));
        let long: Vec<_> = (0..record.readers() * 2)
            .map(|_| {
                let (record, held, inside) = (record.clone(), held.clone(), inside.clone());
                tokio::spawn(async move {
                    record
                        .read(move |_| {
                            inside.fetch_add(1, Ordering::SeqCst);
                            while held.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Ok(())
                        })
                        .await
                })
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(5);
        // Both: the last of the reads may still be on their way into the
        // queue once every reader is held.
        while (inside.load(Ordering::SeqCst) < record.readers() || record.read_queue_depth() < record.readers()) && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(inside.load(Ordering::SeqCst), record.readers(), "every shared reader held");
        assert!(record.read_queue_depth() >= record.readers(), "and more waiting behind them");

        for who in [&me, &agent] {
            let named = |slug: &str| if matches!(who, Actor::Thread { .. }) { json!({ "slug": slug }) } else { json!({ "project": project, "slug": slug }) };
            let with = |slug: &str, extra: Value| {
                let mut args = named(slug);
                args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
                args
            };
            let at_once = |args: Value| {
                let record = &record;
                async move {
                    let began = Instant::now();
                    let answer = tokio::time::timeout(Duration::from_millis(1_000), read(record, who, "wiki.read", args.clone(), now)).await.unwrap_or_else(|_| panic!("{who:?} {args}: answered while every shared reader is held"));
                    assert!(began.elapsed() < Duration::from_millis(1_000), "{who:?}: {:?}", began.elapsed());
                    answer
                }
            };
            let page = at_once(named("guide")).await.unwrap();
            assert_eq!((page["page"]["version"].clone(), page["page"]["slug"].clone()), (json!(2), json!("guide")), "{who:?}: {page}");
            assert!(page["rev"].as_u64().is_some(), "{page}");
            let old = at_once(with("guide", json!({ "version": 1 }))).await.unwrap();
            assert_eq!(old["revision"]["version"], json!(1), "{who:?}: {old}");
            let none = at_once(with("guide", json!({ "version": 9 }))).await.unwrap_err();
            assert!(none.contains("has no version 9"), "{who:?}: {none}");
            let missing = at_once(named("ops/nope")).await.unwrap_err();
            assert!(missing.contains("has no page `ops/nope`") && missing.contains("; under `ops/`: `ops/runbook`"), "{who:?}: {missing}");
            let section = at_once(with("guide", json!({ "section": "Later" }))).await.unwrap();
            assert_eq!(section["page"]["body"], json!("## Later\nAdded."), "{who:?}: {section}");
        }
        assert_eq!(record.fast_read_queue_depth(), 0);
        for (name, args) in [("wiki.index", json!({ "project": project })), ("wiki.search", json!({ "project": project, "query": "guide" }))] {
            let waited = tokio::time::timeout(Duration::from_millis(300), read(&record, &me, name, args, now)).await;
            assert!(waited.is_err(), "{name} waits on the shared readers: {waited:?}");
        }

        held.store(false, Ordering::SeqCst);
        for read in long {
            read.await.unwrap().unwrap();
        }
    }
}
