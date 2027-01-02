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
    // Whether a history's bodies were left out by a thread's default alone.
    let mut bodies_defaulted_off = false;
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
            let mut asked: WikiHistoryArgs = crate::tool_args::from_args(args).map_err(shape)?;
            // Said once, here: the record is always told which.
            bodies_defaulted_off = agent && asked.bodies.is_none();
            asked.bodies = Some(asked.bodies.unwrap_or(!agent));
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
    // is not set already. Of where a page came from it is given the newest,
    // whatever the view: the member's and the hub's own reads stay whole.
    if name == "wiki.read" && agent {
        crate::reads::strip_nulls(&mut answer);
        crate::projection::cap_wiki_read_provenance(&mut answer);
    }
    answer["rev"] = json!(rev);
    // One section asked: that heading through the next of its level or
    // higher, the page's headings beside it, saying what was left out.
    if let Some(section) = page_section.as_deref() {
        crate::projection::section_wiki_page(&mut answer, section)?;
    }
    // A page is read whole unless `brief` is asked, but for one read by a
    // thread that names no `view` and no `section`: past 8 KB as sent, with
    // two headings or more, it is given its outline (Hill-Climb Wave 24B).
    // Never cut unseen: an outline has no `body`, and says how to read on.
    let outlined = name == "wiki.read" && agent && page_view.is_none() && page_section.is_none() && crate::projection::outlined_for_a_thread(&answer);
    if agent && (outlined || page_view == Some(ReadView::Brief)) {
        crate::projection::brief_wiki_page_for_a_thread(&mut answer);
    } else if page_view == Some(ReadView::Brief) {
        crate::projection::brief_wiki_page(&mut answer);
        answer["view"] = json!(ReadView::Brief);
    }
    if let Some((view, fields, cursor)) = index_page {
        wiki_index_page(&mut answer, view, &fields, cursor.as_deref(), agent)?;
    }
    // A thread's alone: the member's and the hub's own reads stay whole.
    match name {
        "wiki.search" if agent => search_for_a_thread(&mut answer),
        "wiki.asset_list" if agent => assets_for_a_thread(&mut answer),
        "wiki.history" if agent => history_for_a_thread(&mut answer, bodies_defaulted_off),
        _ => {}
    }
    Ok(answer)
}

/// What a thread's cut search says.
const SEARCH_CUT_NOTE: &str = "Cut to stay under 4 KB, best matches kept: use a narrower `query` or `prefix`, or a lower `limit`.";

/// `wiki.search` as a thread reads it (Hill-Climb Wave 23B): each hit brief
/// ([`crate::projection::brief_wiki_entry`]) with its `snippet`, and in a
/// search of several contacts' wikis whose it is (`contact`, `name`); the
/// hits held to [`crate::projection::AGENT_READ_BYTE_CAP`], best first.
fn search_for_a_thread(answer: &mut Value) {
    use crate::projection::{self, AGENT_READ_BYTE_CAP};
    let Some(Value::Array(pages)) = answer.get_mut("pages") else { return };
    for page in pages.iter_mut() {
        let mut whole = page.take();
        let beside = ["contact", "name", "snippet"].map(|key| (key, whole.get_mut(key).map(Value::take)));
        *page = projection::brief_wiki_entry(whole);
        for (key, value) in beside {
            if let Some(value) = value {
                page[key] = value;
            }
        }
    }
    if projection::json_bytes(answer) <= AGENT_READ_BYTE_CAP {
        return;
    }
    // A flag's reason and a watched path are of any length, and a snippet's
    // word may be too.
    for page in answer["pages"].as_array_mut().into_iter().flatten() {
        projection::bound_text(page, "snippet");
        projection::bound_text(page, "stale_reason");
        projection::bound_names(page, "watch_paths");
    }
    projection::hold_list(answer, "pages", projection::Keep::First, 0, SEARCH_CUT_NOTE);
}

/// What a thread's cut list of pictures says.
const ASSETS_CUT_NOTE: &str = "Cut to stay under 4 KB, newest kept: pass `before` = `next_before` for the rest, or a narrower `query`.";
/// The bytes a cut list's `next_before` takes where the page had none.
const NEXT_BEFORE_BYTES: usize = 64;

/// `wiki.asset_list` as a thread reads it (Hill-Climb Wave 23B): held to
/// [`crate::projection::AGENT_READ_BYTE_CAP`], newest first. Cut, its
/// `next_before` is the last picture kept, the wiki's last page's too, so
/// reading on skips none; `remaining` counts this page's alone.
fn assets_for_a_thread(answer: &mut Value) {
    use crate::projection::{self, AGENT_READ_BYTE_CAP};
    if projection::json_bytes(answer) <= AGENT_READ_BYTE_CAP {
        return;
    }
    for asset in answer["assets"].as_array_mut().into_iter().flatten() {
        projection::bound_text(asset, "alt");
        projection::bound_text(asset, "caption");
    }
    if projection::hold_list(answer, "assets", projection::Keep::First, NEXT_BEFORE_BYTES, ASSETS_CUT_NOTE) > 0 {
        answer["next_before"] = answer["assets"].as_array().and_then(|kept| kept.last()).map_or(Value::Null, |last| last["id"].clone());
    }
}

/// What a thread's history says when it left `bodies` out.
const BODIES_OMITTED_NOTE: &str = "bodies omitted; pass `bodies: true`";
/// What a thread's cut history says: the way to the versions left off it.
const HISTORY_CUT_NOTE: &str = "Older ones left off to stay near 4 KB: pass `before` = `next_before` for them, or read one with `wiki_read` and its `version`.";
/// What a thread's history says when its `limit` alone left older versions.
const HISTORY_MORE_NOTE: &str = "Older versions remain: pass `before` = `next_before`.";

/// `wiki.history` as a thread reads it (Hill-Climb Wave 23C): a note when
/// its bodies were left out by default (`defaulted_off`), and its revisions
/// held to [`crate::projection::AGENT_READ_BYTE_CAP`], newest first, each
/// one kept whole: a body cut short would be compared or restored as the
/// page's own words. So the newest alone may be over the cap. With older
/// versions still to read, left off here or past the `limit`, its
/// `next_before` is the last one kept, so reading on skips none, and its
/// note says to pass it as `before`.
fn history_for_a_thread(answer: &mut Value, defaulted_off: bool) {
    use crate::projection;
    // What was left out by default, before what there is to read on.
    let noted = |note: &str| if defaulted_off { format!("{BODIES_OMITTED_NOTE}. {note}") } else { note.to_owned() };
    if defaulted_off {
        answer["note"] = json!(BODIES_OMITTED_NOTE);
    }
    let version = |one: Option<&Value>| one.and_then(|one| one["version"].as_u64()).unwrap_or(0);
    let Some(revisions) = answer["revisions"].as_array() else { return };
    let (many, newest, oldest) = (revisions.len() > 1, version(revisions.first()), version(revisions.last()));
    // A page's versions count up from 1. The newest stands in while the
    // answer is measured: no version kept is longer written out.
    if oldest > 1 {
        answer["next_before"] = json!(newest);
        answer["note"] = json!(noted(HISTORY_MORE_NOTE));
    }
    // One revision is never cut, so it never says it was.
    if many {
        projection::hold_list(answer, "revisions", projection::Keep::First, NEXT_BEFORE_BYTES, &noted(HISTORY_CUT_NOTE));
    }
    let last = version(answer["revisions"].as_array().and_then(|kept| kept.last()));
    if last > 1 {
        answer["next_before"] = json!(last);
    }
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

    /// Wave 24B: a thread that names no `view` and no `section` is given a
    /// page's outline past 8,192 bytes as sent with two headings or more,
    /// its note naming the ways to read on that do not answer it again;
    /// every other read of the page is as before.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_thread_is_given_a_long_pages_outline_and_reads_on_from_it() {
        use crate::job_output::AGENT_READ_ESCAPED;
        use crate::projection::json_bytes;
        let (record, me, project, now, _transcripts) = a_wiki("outline", "# Guide\n").await;
        let agent = a_thread(&record, &me, &project).await;
        // `opening`, then a line filled so the body is sent in `sent` bytes.
        let sized = |opening: &str, sent: usize| {
            let body = format!("{opening}{}", "w".repeat(sent - (json_bytes(&json!(opening)) - 2)));
            assert_eq!(json_bytes(&json!(body)) - 2, sent);
            body
        };
        let two = "# Guide\nIntro.\n\n## Setup\nInstall \"it\".\n\n## Run\n";
        let pages = [
            ("at", sized(two, AGENT_READ_ESCAPED), false),
            ("past", sized(two, AGENT_READ_ESCAPED + 1), true),
            ("large", sized(two, 5 * AGENT_READ_ESCAPED), true),
            ("none", sized("", 5 * AGENT_READ_ESCAPED), false),
            ("one", sized("# Guide\n", 5 * AGENT_READ_ESCAPED), false),
        ];
        for (slug, body, outlined) in &pages {
            done(&record, (*slug).into(), &me, "wiki.write", json!({ "project": project, "slug": slug, "title": "A page", "summary": "How it is run", "body": body, "change_summary": "Written" })).await;
            let read_it = |extra: Value| {
                let (record, agent) = (&record, &agent);
                let mut args = json!({ "slug": slug });
                args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
                async move { read(record, agent, "wiki.read", args, now).await.unwrap() }
            };
            let full = read_it(json!({ "view": "full" })).await;
            assert_eq!(full["page"]["body"], json!(body), "{slug}");
            assert!(full.get("view").is_none() && full.get("note").is_none(), "{slug}");
            let plain = read_it(json!({})).await;
            assert_eq!(read_it(json!({ "view": null })).await, plain, "{slug}");
            if !outlined {
                assert_eq!(plain, full, "{slug}: whole, as asked `full`");
                continue;
            }
            // The outline: no `body` to write back by mistake.
            let page = &plain["page"];
            assert!(page.get("body").is_none() && plain["view"] == json!("brief") && json_bytes(&plain) < 10_000, "{plain}");
            assert_eq!((&page["headings"], &page["body_bytes"], &page["preview_truncated"], &page["version"]), (&json!(["# Guide", "## Setup", "## Run"]), &json!(body.len()), &json!(true), &json!(1)));
            let note = plain["note"].as_str().unwrap();
            assert!(note.contains(&format!("{}-byte", body.len())) && note.contains("section=\"<heading>\"") && note.contains("view=\"full\""), "{note}");
            assert!(!note.contains("omit view") && !note.contains("default"), "{note}");
            // Asked `brief`, it is told the same: leaving `view` out is no
            // way to the body.
            assert_eq!(read_it(json!({ "view": "brief" })).await, plain, "{slug}");
            // A heading it lists is read as ever.
            for view in [json!({}), json!({ "view": "full" })] {
                let mut args = json!({ "section": page["headings"][1] });
                args.as_object_mut().unwrap().extend(view.as_object().unwrap().clone());
                let section = read_it(args).await;
                assert_eq!(section["page"]["body"], json!("## Setup\nInstall \"it\"."), "{section}");
                assert!(section.get("view").is_none() && section["note"].as_str().unwrap().starts_with("section `## Setup` ("), "{section}");
            }
        }
        // An earlier version stays whole unless `brief` is asked.
        done(&record, "again".into(), &me, "wiki.write", json!({ "project": project, "slug": "large", "body": "# Guide\nShort.", "expected_version": 1, "change_summary": "Cut" })).await;
        let old = read(&record, &agent, "wiki.read", json!({ "slug": "large", "version": 1 }), now).await.unwrap();
        assert_eq!(old["revision"]["body"], json!(pages[2].1), "whole");
        assert!(old.get("view").is_none() && old.get("note").is_none());
        drop(record);
    }

    /// Wave 23C minors: `view: "brief"` of an earlier version is that
    /// version's headings and preview, its note the way to read on in the
    /// same version, for a thread and a member alike; any other read of it
    /// is whole as before.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_earlier_version_is_brief_when_asked_and_reads_on_as_it_was() {
        use crate::projection::{json_bytes, AGENT_READ_BYTE_CAP, WIKI_PREVIEW_CHARS};
        let body = format!("# Guide\nIntro.\n\n## Setup\nInstall it.\n\n## Run\n{}", "é \"quoted\" ".repeat(2_000));
        let (record, me, project, now, _transcripts) = a_wiki("brief-version", &body).await;
        let agent = a_thread(&record, &me, &project).await;
        let was = json!(body.trim_end());
        for who in [&agent, &me] {
            let read_it = |more: Value| {
                let mut args = json!({ "project": project, "slug": "guide", "version": 1 });
                args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
                let record = &record;
                async move { read(record, who, "wiki.read", args, now).await.unwrap() }
            };
            let whole = read_it(json!({})).await;
            assert_eq!(whole["revision"]["body"], was, "{who:?}");
            assert!(whole.get("view").is_none() && whole.get("note").is_none(), "{who:?}");
            assert_eq!(read_it(json!({ "view": "full" })).await, whole, "{who:?}");

            let brief = read_it(json!({ "view": "brief" })).await;
            let one = &brief["revision"];
            assert!(one.get("body").is_none() && brief.get("page").is_none() && json_bytes(&brief) < AGENT_READ_BYTE_CAP, "{who:?}: {brief}");
            assert_eq!((&brief["view"], &brief["current_version"], &one["version"]), (&json!("brief"), &json!(2), &json!(1)), "{who:?}");
            assert_eq!((&one["headings"], &one["body_bytes"], &one["preview_truncated"]), (&json!(["# Guide", "## Setup", "## Run"]), &json!(body.trim_end().len()), &json!(true)), "{who:?}");
            assert_eq!(one["preview"].as_str().unwrap(), format!("{}...", body.chars().take(WIKI_PREVIEW_CHARS).collect::<String>()), "{who:?}");
            // All else is the version's own, as the whole read gives it.
            for (key, value) in whole["revision"].as_object().unwrap() {
                assert!(key == "body" || one[key] == *value, "{who:?}: {key}");
            }
            let note = brief["note"].as_str().unwrap();
            assert!(note.contains("version=1 with section=\"<heading>\"") && note.contains("view=\"full\"") && !note.contains("omit"), "{note}");
            // Read on as the note says, it is this version's words.
            assert_eq!(read_it(json!({ "section": one["headings"][1] })).await["revision"]["body"], json!("## Setup\nInstall it."), "{who:?}");
            // The version the page is at is its page.
            let current = read(&record, who, "wiki.read", json!({ "project": project, "slug": "guide", "version": 2, "view": "brief" }), now).await.unwrap();
            assert!(current["page"].get("body").is_none() && current["page"]["preview"].is_string() && current.get("revision").is_none(), "{who:?}: {current}");
        }
    }

    /// Wave 23C follow-up: a short page flagged at length, and a version that
    /// says at length what it changed, are cut in a thread's brief read with
    /// the way to read them whole; read so, every word is there.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_short_pages_long_words_are_cut_with_a_note_and_whole_when_full() {
        use crate::job_output::AGENT_READ_ESCAPED;
        use crate::projection::json_bytes;
        let (record, me, project, now, _transcripts) = a_wiki("short-cut", "# Guide\n").await;
        let agent = a_thread(&record, &me, &project).await;
        let long = "why it was so ".repeat(2_000).trim_end().to_owned();
        for (id, body, expected) in [("s1", "# Short\nOne.", None), ("s2", "# Short\nTwo.", Some(1))] {
            let mut args = json!({ "project": project, "slug": "short", "body": body, "change_summary": long });
            match expected {
                None => args.as_object_mut().unwrap().extend(json!({ "title": "Short", "summary": "A stub" }).as_object().unwrap().clone()),
                Some(version) => args["expected_version"] = json!(version),
            }
            done(&record, id.into(), &me, "wiki.write", args).await;
        }
        done(&record, "flag".into(), &me, "wiki.flag_stale", json!({ "project": project, "slug": "short", "reason": long })).await;
        for (version, key, text, note) in [
            (json!(null), "page", "stale_reason", "cut to fit: pass view=\"full\" for all of it"),
            (json!(1), "revision", "change_summary", "cut to fit: pass version=1 with view=\"full\" for all of it"),
        ] {
            let read_it = |view: &'static str| {
                let args = json!({ "slug": "short", "version": version, "view": view });
                let (record, agent) = (&record, &agent);
                async move { read(record, agent, "wiki.read", args, now).await.unwrap() }
            };
            let brief = read_it("brief").await;
            assert!(json_bytes(&brief) <= AGENT_READ_ESCAPED && brief[key][text].as_str().unwrap().ends_with('…'), "{text}: {brief}");
            assert_eq!((&brief["note"], brief[key].get("preview_truncated")), (&json!(note), None), "{text}");
            let full = read_it("full").await;
            assert_eq!(full[key][text], json!(long), "{text}");
            assert!(full[key]["body"].is_string() && full.get("note").is_none() && full.get("view").is_none(), "{text}");
        }
        drop(record);
    }

    /// Wave 24B: a member's `wiki.read` of a long page of many headings is
    /// byte for byte the record's own answer, and its `brief` as before.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_members_long_page_is_whole_byte_for_byte() {
        let body: String = (0..75).map(|n| format!("## Part {n}\n{}\n", "Words of it. ".repeat(40))).collect();
        assert!(body.len() > pill_proto::WIKI_BODY_SOFT);
        let (record, me, project, now, _transcripts) = a_wiki("member-long", &body).await;
        let (who, asked) = (me.clone(), WikiReadArgs { project: Some(project.clone()), slug: "guide".into(), ..Default::default() });
        let mut golden = record.read(move |store| Ok(store.wiki_read(&who, &asked, now))).await.unwrap().unwrap();
        for view in [json!(null), json!("full")] {
            let got = read(&record, &me, "wiki.read", json!({ "project": project, "slug": "guide", "view": view }), now).await.unwrap();
            golden["rev"] = got["rev"].clone();
            assert_eq!(got.to_string(), golden.to_string(), "{view}");
        }
        let bytes = golden["page"]["body"].as_str().unwrap().len();
        let brief = read(&record, &me, "wiki.read", json!({ "project": project, "slug": "guide", "view": "brief" }), now).await.unwrap();
        crate::projection::brief_wiki_page(&mut golden);
        golden["view"] = json!("brief");
        assert_eq!(brief.to_string(), golden.to_string());
        assert_eq!(brief["note"], json!(format!("oversized page ({bytes} bytes): read one heading at a time with section=\"<heading>\" (shown in headings), or omit view for the whole body")));
        drop(record);
    }

    /// Wave 29A: a thread is given the newest three of a page's source
    /// threads and commits in every view, its paths whole, so a page whose
    /// body fits is no longer pushed past what a harness keeps inline; the
    /// member and the hub are given them all, and what a thread was given,
    /// sent back in a write, takes none of the stored ones away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_thread_is_given_the_newest_of_a_pages_provenance_and_others_all() {
        use crate::job_output::AGENT_READ_ESCAPED;
        use crate::projection::json_bytes;
        let (record, me, project, now, _transcripts) = a_wiki("provenance", "# Guide\n").await;
        let agent = a_thread(&record, &me, &project).await;
        let threads: Vec<String> = (0..30).map(|n| format!("thr_01JD{n:022}")).collect();
        let commits: Vec<String> = (0..30).map(|n| format!("{n:040x}")).collect();
        let paths: Vec<String> = (0..12).map(|n| format!("crates/hub/src/part_{n}.rs")).collect();
        let body = |bytes: usize| {
            let opening = "# Guide\nIntro.\n\n## Setup\nInstall it.\n\n## Run\n";
            format!("{opening}{}", "w".repeat(bytes - opening.len()))
        };
        let (fits, long) = (body(7_500), body(3 * AGENT_READ_ESCAPED));
        for (slug, body) in [("fits", &fits), ("long", &long)] {
            done(&record, slug.into(), &me, "wiki.write", json!({ "project": project, "slug": slug, "title": "A page", "summary": "How it is run", "body": body, "change_summary": "Written", "watch_paths": paths, "source_threads": threads, "source_commits": commits })).await;
            // A change to what it watches: `review_paths`, and its commit last.
            done(&record, format!("{slug}-touched"), &Actor::Hub, "wiki.check_watch_paths", json!({ "project": project, "paths": [paths[0]], "commit": "f".repeat(40) })).await;
        }

        // The member's and the hub's: the record's own answer, all of it.
        for slug in ["fits", "long"] {
            for who in [&me, &Actor::Hub] {
                let (as_who, asked) = (who.clone(), WikiReadArgs { project: Some(project.clone()), slug: slug.into(), ..Default::default() });
                let mut golden = record.read(move |store| Ok(store.wiki_read(&as_who, &asked, now))).await.unwrap().unwrap();
                let got = read(&record, who, "wiki.read", json!({ "project": project, "slug": slug }), now).await.unwrap();
                golden["rev"] = got["rev"].clone();
                assert_eq!(got.to_string(), golden.to_string(), "{who:?} {slug}");
                for view in [json!({}), json!({ "view": "full" }), json!({ "section": "Setup" }), json!({ "view": "brief" })] {
                    let mut args = json!({ "project": project, "slug": slug });
                    args.as_object_mut().unwrap().extend(view.as_object().unwrap().clone());
                    let page = read(&record, who, "wiki.read", args, now).await.unwrap()["page"].take();
                    assert_eq!((&page["source_threads"], &page["source_commits"]), (&golden["page"]["source_threads"], &golden["page"]["source_commits"]), "{who:?} {view}");
                    assert!(page["source_threads"].as_array().unwrap().len() >= 30 && page["source_commits"].as_array().unwrap().len() >= 30, "the premise: {page}");
                    assert!(page.get("source_threads_omitted").is_none() && page.get("source_commits_omitted").is_none(), "{who:?} {view}");
                }
            }
        }

        // A thread's, in every view.
        for (slug, outlined) in [("fits", false), ("long", true)] {
            let whole = read(&record, &me, "wiki.read", json!({ "project": project, "slug": slug }), now).await.unwrap()["page"].take();
            assert!(!whole["review_paths"].as_array().unwrap().is_empty(), "the premise: {whole}");
            for view in [json!({}), json!({ "view": "full" }), json!({ "section": "Setup" }), json!({ "view": "brief" })] {
                let mut args = json!({ "slug": slug });
                args.as_object_mut().unwrap().extend(view.as_object().unwrap().clone());
                let got = read(&record, &agent, "wiki.read", args, now).await.unwrap();
                let page = &got["page"];
                for key in ["source_threads", "source_commits"] {
                    let all = whole[key].as_array().unwrap();
                    assert_eq!((&page[key], &page[format!("{key}_omitted")]), (&json!(all[all.len() - 3..]), &json!(all.len() - 3)), "{slug} {view} {key}");
                }
                for key in ["watch_paths", "review_paths"] {
                    assert_eq!((&page[key], page.get(format!("{key}_omitted"))), (&whole[key], None), "{slug} {view} {key}");
                }
                assert_eq!(page.get("body").is_none(), view["view"] == json!("brief") || (outlined && view == json!({})), "{slug} {view}");
            }
        }

        // What its provenance pushed over 10 KiB is whole, and under it.
        let before = json_bytes(&read(&record, &me, "wiki.read", json!({ "project": project, "slug": "fits" }), now).await.unwrap());
        let given = read(&record, &agent, "wiki.read", json!({ "slug": "fits" }), now).await.unwrap();
        assert!(before > 10_240 && json_bytes(&given) < 10_240, "{before} B, then {} B", json_bytes(&given));
        assert_eq!((&given["page"]["body"], given.get("view")), (&json!(fits), None));

        // Sent back as it was given: nothing stored is lost.
        let stored = || async { read(&record, &me, "wiki.read", json!({ "project": project, "slug": "fits" }), now).await.unwrap()["page"].take() };
        let had = stored().await;
        let mut echoed = given["page"].clone();
        echoed["body"] = json!(format!("{fits}\nMore."));
        echoed["expected_version"] = given["page"]["version"].clone();
        echoed["change_summary"] = json!("Said more");
        let write: pill_proto::WikiWrite = crate::tool_args::from_args(echoed).unwrap();
        record.apply(pill_proto::Envelope::new("echoed", agent.clone(), pill_proto::Command::WikiWrite(write))).await.unwrap();
        let has = stored().await;
        assert_eq!(has["version"], json!(2), "{has}");
        for key in ["source_threads", "source_commits"] {
            let now_has = has[key].as_array().unwrap();
            assert!(had[key].as_array().unwrap().iter().all(|one| now_has.contains(one)), "{key}: {had} then {has}");
        }
        drop(record);
    }

    /// Wave 29A: a page holding the most sources a page keeps, sent back as
    /// a thread was given it, loses none; a source added, or a writer it did
    /// not name yet, rolls off the oldest one alone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_full_pages_provenance_sent_back_loses_only_the_oldest_to_a_new_one() {
        use pill_proto::WIKI_LIST_MOST;
        let (record, me, project, now, _transcripts) = a_wiki("provenance-full", "# Guide\n").await;
        let agent = a_thread(&record, &me, &project).await;
        let other = done(&record, "writer".into(), &me, "thread.create", json!({ "project": project, "title": "Writes" })).await;
        let Actor::Thread { thread: writer } = &agent else { unreachable!() };
        // The writer is a source of its own, and the last one.
        let mut threads: Vec<String> = (1..WIKI_LIST_MOST).map(|n| format!("thr_01JD{n:022}")).collect();
        let mut commits: Vec<String> = (0..WIKI_LIST_MOST).map(|n| format!("{n:040x}")).collect();
        done(&record, "full".into(), &agent, "wiki.write", json!({ "project": project, "slug": "full", "title": "A page", "summary": "How it is run", "body": "# Full\n", "change_summary": "Written", "source_threads": threads, "source_commits": commits })).await;
        threads.push(writer.to_string());
        let stored = || async {
            let page = read(&record, &me, "wiki.read", json!({ "project": project, "slug": "full" }), now).await.unwrap()["page"].take();
            (page["source_threads"].clone(), page["source_commits"].clone())
        };
        assert_eq!(stored().await, (json!(threads), json!(commits)), "the premise");
        assert_eq!((threads.len(), commits.len()), (WIKI_LIST_MOST, WIKI_LIST_MOST), "the premise");

        // What `who` is given of it, sent back with `more` and a new body.
        let echo = |id: &'static str, who: Actor, more: Option<(String, String)>| {
            let record = &record;
            async move {
                let mut page = read(record, &who, "wiki.read", json!({ "slug": "full" }), now).await.unwrap()["page"].take();
                for key in ["source_threads", "source_commits"] {
                    assert_eq!((page[key].as_array().unwrap().len(), &page[format!("{key}_omitted")]), (3, &json!(WIKI_LIST_MOST - 3)), "{id}: {page}");
                }
                if let Some((thread, commit)) = more {
                    page["source_threads"].as_array_mut().unwrap().push(json!(thread));
                    page["source_commits"].as_array_mut().unwrap().push(json!(commit));
                }
                page["body"] = json!(format!("# Full\n{id}"));
                page["expected_version"] = page["version"].clone();
                page["change_summary"] = json!("Said more");
                let write: pill_proto::WikiWrite = crate::tool_args::from_args(page).unwrap();
                record.apply(pill_proto::Envelope::new(id, who, pill_proto::Command::WikiWrite(write))).await.unwrap();
            }
        };
        echo("same", agent.clone(), None).await;
        assert_eq!(stored().await, (json!(threads), json!(commits)), "nothing new: all kept, in order");

        let (thread, commit) = (format!("thr_01JD{:022}", 99), "a".repeat(40));
        echo("more", agent.clone(), Some((thread.clone(), commit.clone()))).await;
        threads.remove(0);
        threads.insert(WIKI_LIST_MOST - 2, thread);
        commits.remove(0);
        commits.push(commit);
        assert_eq!(stored().await, (json!(threads), json!(commits)), "one of each added: the oldest alone is gone");

        echo("other", Actor::Thread { thread: other.parse().unwrap() }, None).await;
        threads.remove(0);
        threads.push(other);
        assert_eq!(stored().await, (json!(threads), json!(commits)), "a writer not named yet: the oldest thread alone is gone");
        drop(record);
    }

    /// Applies `command` as `who`; the id of the row it made, if any.
    async fn done(record: &Record, id: String, who: &Actor, name: &str, args: Value) -> String {
        let command: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        match record.apply(pill_proto::Envelope::new(id, who.clone(), command)).await.unwrap_or_else(|why| panic!("{name}: {why:?}")).output {
            pill_proto::Output::Created { row } => row.id,
            _ => String::new(),
        }
    }

    /// A thread of `project`, as it reads.
    async fn a_thread(record: &Record, me: &Actor, project: &pill_proto::ProjectId) -> Actor {
        let id = done(record, "reader".into(), me, "thread.create", json!({ "project": project, "title": "Reads" })).await;
        Actor::Thread { thread: id.parse().unwrap() }
    }

    fn uncut(answer: &Value) -> bool {
        ["truncated", "remaining", "note"].iter().all(|key| answer.get(key).is_none())
    }

    /// Wave 23B: a member's `wiki.search` is byte for byte the record's own
    /// answer; a thread's is brief with its snippets, whole when it fits,
    /// else the best hits under the cap, counting only its own wiki's, one
    /// of any length bounded.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_threads_search_is_held_to_the_cap_and_a_members_is_whole() {
        use crate::projection::{json_bytes, AGENT_READ_BYTE_CAP, ENTRY_TEXT_BYTES};
        let (record, me, project, now, _transcripts) = a_wiki("search-cap", "# Guide\n").await;
        let agent = a_thread(&record, &me, &project).await;
        let other = done(&record, "other".into(), &me, "project.create", json!({ "name": "Elsewhere" })).await;
        for n in 0..40 {
            for (of, wiki) in [("own", project.to_string()), ("other", other.clone())] {
                let page = json!({ "project": wiki, "slug": format!("ops/page-{n:02}"), "title": format!("Page {n}"), "summary": "How the zephyrine service is run, in one line of the index", "body": "The zephyrine service is set up, run, watched and rolled back as said here, step by step.", "change_summary": "Written", "watch_paths": ["crates/hub/src/wiki.rs"] });
                done(&record, format!("{of}-{n}"), &me, "wiki.write", page).await;
            }
        }
        let asked = json!({ "project": project, "query": "zephyrine", "limit": 100 });
        let whole = read(&record, &me, "wiki.search", asked.clone(), now).await.unwrap();
        let (who, args) = (me.clone(), serde_json::from_value::<WikiSearchArgs>(asked).unwrap());
        let mut golden = record.read(move |store| Ok(store.wiki_search(&who, &args, now))).await.unwrap().unwrap();
        golden["rev"] = whole["rev"].clone();
        assert_eq!(whole.to_string(), golden.to_string());
        assert!(uncut(&whole) && whole["pages"].as_array().unwrap().len() == 40 && json_bytes(&whole) > 2 * AGENT_READ_BYTE_CAP);
        assert!(whole["pages"][0].get("updated_by").is_some(), "{}", whole["pages"][0]);

        let few = read(&record, &agent, "wiki.search", json!({ "query": "zephyrine", "limit": 3 }), now).await.unwrap();
        assert!(uncut(&few) && few["pages"].as_array().unwrap().len() == 3, "{few}");
        for (brief, full) in few["pages"].as_array().unwrap().iter().zip(whole["pages"].as_array().unwrap()) {
            let mut expected = crate::projection::brief_wiki_entry(full.clone());
            expected["snippet"] = full["snippet"].clone();
            assert_eq!((brief, brief["snippet"].as_str().unwrap().contains("**zephyrine**")), (&expected, true));
        }

        let cut = read(&record, &agent, "wiki.search", json!({ "query": "zephyrine", "limit": 100 }), now).await.unwrap();
        let kept = cut["pages"].as_array().unwrap();
        assert!(json_bytes(&cut) <= AGENT_READ_BYTE_CAP && kept.len() > 3, "{} B: {cut}", json_bytes(&cut));
        assert_eq!((cut["truncated"].clone(), cut["remaining"].clone(), cut["note"].clone()), (json!(true), json!(40 - kept.len()), json!(SEARCH_CUT_NOTE)));
        assert!(kept.iter().zip(whole["pages"].as_array().unwrap()).all(|(kept, full)| kept["slug"] == full["slug"]), "the best, in order: {cut}");

        // One hit of any length: a word, a flag's reason and watched paths.
        let word = format!("quillon{}", "é".repeat(20_000));
        let paths: Vec<String> = (0..32).map(|n| format!("crates/{}/{n}.rs", "deep/".repeat(60))).collect();
        done(&record, "giant".into(), &me, "wiki.write", json!({ "project": project, "slug": "giant", "title": "Giant", "summary": "One long word", "body": format!("quillon {word}"), "change_summary": "Written", "watch_paths": paths })).await;
        done(&record, "flag".into(), &me, "wiki.flag_stale", json!({ "project": project, "slug": "giant", "reason": "out of date ".repeat(5_000) })).await;
        let giant = read(&record, &agent, "wiki.search", json!({ "query": "quillon" }), now).await.unwrap();
        assert!(json_bytes(&giant) <= AGENT_READ_BYTE_CAP && uncut(&giant), "{} B", json_bytes(&giant));
        let hit = &giant["pages"][0];
        assert_eq!((hit["slug"].clone(), hit["watch_paths_omitted"].clone()), (json!("giant"), json!(32 - hit["watch_paths"].as_array().unwrap().len())), "{hit}");
        for key in ["snippet", "stale_reason"] {
            assert!(hit[key].as_str().unwrap().ends_with('…') && json_bytes(&hit[key]) <= ENTRY_TEXT_BYTES + 2, "{key}: {hit}");
        }
        drop(record);
    }

    /// Wave 23B: a thread's hit from several contacts' wikis still says
    /// whose it is.
    #[test]
    fn a_threads_search_of_contacts_says_whose_each_hit_is() {
        let entry = json!({ "slug": "about", "title": "About", "summary": "Who they are", "version": 1, "freshness": "fresh", "pinned": false, "archived": false, "updated_at": 1, "verified_at": 1, "updated_by": { "kind": "hub" }, "body_bytes": 9, "contact": "ctc_1", "name": "Ana", "snippet": "a **word**" });
        let mut answer = json!({ "query": "word", "pages": [entry], "rev": 1 });
        search_for_a_thread(&mut answer);
        assert_eq!(answer, json!({ "query": "word", "pages": [{ "slug": "about", "title": "About", "summary": "Who they are", "version": 1, "freshness": "fresh", "body_bytes": 9, "contact": "ctc_1", "name": "Ana", "snippet": "a **word**" }], "rev": 1 }));
    }

    /// Wave 23C: a member's `wiki.history` is byte for byte the record's own
    /// answer, with its bodies unless `bodies: false`, however long.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_members_history_is_whole_whatever_bodies_says() {
        use crate::projection::{json_bytes, AGENT_READ_BYTE_CAP};
        let body = format!("# Guide\n{}", "A line of it.\n".repeat(1_000));
        let (record, me, project, now, _transcripts) = a_wiki("history-member", &body).await;
        for (asked, bodies) in [(json!({}), true), (json!({ "bodies": null }), true), (json!({ "bodies": true }), true), (json!({ "bodies": false }), false)] {
            let mut args = json!({ "project": project, "slug": "guide" });
            args.as_object_mut().unwrap().extend(asked.as_object().unwrap().clone());
            let got = read(&record, &me, "wiki.history", args, now).await.unwrap();
            let (who, args) = (me.clone(), WikiHistoryArgs { project: Some(project.clone()), slug: "guide".into(), bodies: Some(bodies), ..Default::default() });
            let mut golden = record.read(move |store| Ok(store.wiki_history(&who, &args))).await.unwrap().unwrap();
            golden["rev"] = got["rev"].clone();
            assert_eq!(got.to_string(), golden.to_string(), "{asked}");
            // And what that answer is, said here and not by the record.
            let mut keys: Vec<&str> = got.as_object().unwrap().keys().map(String::as_str).collect();
            keys.sort_unstable();
            assert_eq!(keys, ["project", "rev", "revisions", "slug", "version"], "{asked}");
            let said: Vec<(Value, Value)> = got["revisions"].as_array().unwrap().iter().map(|one| (one["version"].clone(), one["body"].clone())).collect();
            let kept = |text: String| if bodies { json!(text.trim_end()) } else { json!("") };
            assert_eq!(said, [(json!(2), kept(format!("{body}\n## Later\nAdded.\n"))), (json!(1), kept(body.clone()))], "{asked}");
            assert!(!bodies || json_bytes(&got) > 2 * AGENT_READ_BYTE_CAP, "{asked}: the premise");
        }
    }

    /// Wave 23C: a thread's `wiki.history` leaves its bodies out unless
    /// asked, saying so only when it was not asked either way; it is held to
    /// the cap by whole revisions, newest first, never by a part of one, and
    /// says it was cut only when one was left off.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_threads_history_leaves_bodies_out_and_is_cut_by_whole_revisions() {
        use crate::projection::{json_bytes, AGENT_READ_BYTE_CAP};
        let (record, me, project, now, _transcripts) = a_wiki("history-thread", "# Guide\nShort.\n").await;
        let agent = a_thread(&record, &me, &project).await;
        let history = |who: &Actor, more: Value| {
            let mut args = json!({ "project": project, "slug": "guide" });
            args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let (record, who) = (&record, who.clone());
            async move { read(record, &who, "wiki.history", args, now).await.unwrap() }
        };
        let revisions = |answer: &Value| answer["revisions"].as_array().unwrap().clone();
        let bodiless = |answer: &Value| revisions(answer).iter().all(|one| one["body"] == "" && one["change_summary"] == "Written");

        // Short: nothing cut, and only the default is spoken of.
        for left_out in [json!({}), json!({ "bodies": null })] {
            let short = history(&agent, left_out).await;
            assert_eq!(short["note"], json!("bodies omitted; pass `bodies: true`"));
            assert!(short.get("truncated").is_none() && short.get("remaining").is_none(), "{short}");
            assert!(revisions(&short).len() == 2 && bodiless(&short), "{short}");
        }
        for bodies in [false, true] {
            let asked = history(&agent, json!({ "bodies": bodies })).await;
            assert!(uncut(&asked) && asked.get("next_before").is_none(), "{asked}");
            assert_eq!(asked, history(&me, json!({ "bodies": bodies })).await);
        }

        // Long: twenty versions, a kilobyte each.
        let write = |version: u32, body: String| {
            let args = json!({ "project": project, "slug": "guide", "body": body, "expected_version": version - 1, "change_summary": "Written" });
            let (record, me) = (&record, &me);
            async move { done(record, format!("v{version}"), me, "wiki.write", args).await }
        };
        for version in 3..=20 {
            write(version, format!("# Guide {version}\n{}", "é \"quoted\"\n".repeat(80))).await;
        }
        for (asked, note) in [(json!({}), format!("{BODIES_OMITTED_NOTE}. {HISTORY_CUT_NOTE}")), (json!({ "bodies": false }), HISTORY_CUT_NOTE.to_owned()), (json!({ "bodies": true }), HISTORY_CUT_NOTE.to_owned())] {
            let cut = history(&agent, asked.clone()).await;
            let kept = revisions(&cut);
            assert!(json_bytes(&cut) <= AGENT_READ_BYTE_CAP && kept.len() > 1, "{asked}: {} B, {} kept", json_bytes(&cut), kept.len());
            assert_eq!((&cut["truncated"], &cut["remaining"], &cut["note"]), (&json!(true), &json!(20 - kept.len()), &json!(note)), "{asked}");
            let whole = revisions(&history(&me, json!({ "bodies": asked["bodies"] == true })).await);
            assert_eq!(kept, whole[..kept.len()], "{asked}: the newest, each as the member reads it");
            assert_eq!(cut["next_before"], json!(21 - kept.len()), "{asked}: the last one kept");
            // Read on by `next_before` to its end, whatever the `limit`:
            // every version once, in order, each page under the cap.
            for limit in [None, Some(3), Some(1)] {
                let (mut read_on, mut before) = (Vec::new(), None::<Value>);
                loop {
                    let mut args = asked.clone();
                    args["limit"] = json!(limit);
                    args["before"] = json!(before);
                    let page = history(&agent, args).await;
                    assert!(json_bytes(&page) <= AGENT_READ_BYTE_CAP && !revisions(&page).is_empty(), "{asked} {limit:?} {before:?}: {} B", json_bytes(&page));
                    read_on.extend(revisions(&page));
                    before = page.get("next_before").cloned();
                    if before.is_none() {
                        assert!(page.get("truncated").is_none(), "{page}");
                        break;
                    }
                }
                assert_eq!(read_on, whole, "{asked} {limit:?}");
            }
            // The first one left off, read as the note says to.
            let next = 20 - kept.len();
            let older = read(&record, &agent, "wiki.read", json!({ "slug": "guide", "version": next }), now).await.unwrap();
            assert_eq!((older["revision"]["version"].clone(), older["revision"]["body"].as_str().is_some_and(|body| !body.is_empty())), (json!(next), true));
        }

        // The newest alone over the cap: whole all the same, and said to be
        // cut only where others were left off.
        let giant = "é".repeat(3 * AGENT_READ_BYTE_CAP);
        write(21, giant.clone()).await;
        let one = history(&agent, json!({ "bodies": true })).await;
        assert_eq!((revisions(&one).len(), &one["revisions"][0]["body"]), (1, &json!(giant)));
        assert_eq!((&one["truncated"], &one["remaining"], &one["note"], &one["next_before"]), (&json!(true), &json!(19), &json!(HISTORY_CUT_NOTE), &json!(21)));
        let alone = history(&agent, json!({ "bodies": true, "limit": 1 })).await;
        assert_eq!((revisions(&alone).len(), &alone["revisions"][0]["body"], &alone["note"], &alone["next_before"]), (1, &json!(giant), &json!(HISTORY_MORE_NOTE), &json!(21)));
        assert!(alone.get("truncated").is_none() && alone.get("remaining").is_none());

        // Held by `limit` alone: how to read on is said, after what was
        // left out by default, and never of the last page.
        for (asked, before) in [(json!({}), format!("{BODIES_OMITTED_NOTE}. ")), (json!({ "bodies": false }), String::new())] {
            let mut args = asked.clone();
            args["limit"] = json!(2);
            let some = history(&agent, args.clone()).await;
            assert_eq!((revisions(&some).len(), &some["next_before"], &some["note"]), (2, &json!(20), &json!(format!("{before}{HISTORY_MORE_NOTE}"))), "{asked}");
            assert!(some.get("truncated").is_none() && some.get("remaining").is_none(), "{some}");
            args["before"] = json!(3);
            let last = history(&agent, args).await;
            assert_eq!((revisions(&last).len(), last.get("next_before")), (2, None), "{asked}");
            assert_eq!(last.get("note"), (!before.is_empty()).then(|| json!(BODIES_OMITTED_NOTE)).as_ref(), "{asked}");
        }

        // A member's pages are the record's own: older than `before`, with
        // no `next_before`; nothing is older than the first.
        let theirs = history(&me, json!({ "before": 5, "limit": 2, "bodies": false })).await;
        assert_eq!(revisions(&theirs).iter().map(|one| one["version"].clone()).collect::<Vec<_>>(), [json!(4), json!(3)]);
        assert!(uncut(&theirs) && theirs.get("next_before").is_none(), "{theirs}");
        for who in [&agent, &me] {
            for first in [0, 1] {
                let none = history(who, json!({ "before": first, "bodies": false })).await;
                assert!(revisions(&none).is_empty() && uncut(&none) && none.get("next_before").is_none(), "{none}");
            }
        }
    }

    /// `wiki_history` as sent once Wave 23C merged: its name, description
    /// and input (710 before that wave).
    const HISTORY_SENT_BEFORE: usize = 705;

    /// Wave 23C: `bodies` left out is said in no more bytes than before, as
    /// a plain boolean; so is `before`, which a shorter description pays for.
    #[test]
    fn wiki_history_is_sent_in_no_more_bytes_than_before() {
        let tools = crate::tools::read_tools(None);
        let (tool, _) = tools.iter().find(|(tool, _)| tool.name == "wiki_history").expect("`wiki_history` is a tool");
        let sent = crate::projection::json_bytes(&json!({ "name": tool.name, "description": tool.description, "input": tool.input }));
        println!("wiki_history is sent in {sent} B (at most {HISTORY_SENT_BEFORE}): {} {}", tool.description, tool.input);
        assert!(sent <= HISTORY_SENT_BEFORE, "{sent} B, over the {HISTORY_SENT_BEFORE} B it was: {}", tool.input);
        assert_eq!(tool.input["properties"]["before"], json!({ "minimum": 0, "type": "integer" }));
        assert!(!tool.description.contains("body"), "a thread is given none by default: {}", tool.description);
        assert_eq!(tool.input["properties"]["bodies"], json!({ "description": "Include each revision's body (off by default for threads).", "type": "boolean" }));
        assert_eq!(tool.input["required"], json!(["slug"]));
    }

    /// Wave 23B: a member's `wiki.asset_list` is byte for byte the record's
    /// own answer; a thread's is that too when it fits, else the newest
    /// under the cap, `next_before` the last one kept, so reading on lists
    /// every picture once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_threads_pictures_are_held_to_the_cap_and_read_on_without_a_gap() {
        use crate::projection::{json_bytes, AGENT_READ_BYTE_CAP};
        let (record, me, project, now, _transcripts) = a_wiki("assets-cap", "# Guide\n").await;
        let agent = a_thread(&record, &me, &project).await;
        let upload = |n: usize, alt: String, caption: Option<String>| {
            let args = json!({ "project": project, "filename": format!("shot-{n:02}.png"), "alt": alt, "caption": caption, "at": format!("sha256:{n:064x}"), "media_type": "image/png", "size": 9 });
            let (record, me) = (&record, &me);
            async move { done(record, format!("up-{n}"), me, "wiki.asset_upload", args).await }
        };
        for n in 0..3 {
            upload(n, format!("Screen {n}"), None).await;
        }
        let few = read(&record, &agent, "wiki.asset_list", json!({}), now).await.unwrap();
        let mut theirs = read(&record, &me, "wiki.asset_list", json!({ "project": project }), now).await.unwrap();
        theirs["rev"] = few["rev"].clone();
        assert_eq!(few.to_string(), theirs.to_string(), "one that fits is as it was");
        assert!(uncut(&few) && few.get("next_before").is_none(), "{few}");

        for n in 3..30 {
            upload(n, format!("Screen {n}"), None).await;
        }
        let whole = read(&record, &me, "wiki.asset_list", json!({ "project": project }), now).await.unwrap();
        let (who, args) = (me.clone(), WikiAssetListArgs { project: Some(project.clone()), ..Default::default() });
        let mut golden = record.read(move |store| Ok(store.wiki_asset_list(&who, &args))).await.unwrap().unwrap();
        golden["rev"] = whole["rev"].clone();
        assert_eq!(whole.to_string(), golden.to_string());
        let all: Vec<Value> = whole["assets"].as_array().unwrap().clone();
        assert!(uncut(&whole) && all.len() == 30 && whole.get("next_before").is_none(), "the record's last page");

        // Of the page asked (30, then 20 with more past them), to its end.
        for limit in [None, Some(20)] {
            let (mut read_on, mut before) = (Vec::new(), None::<String>);
            loop {
                let page = read(&record, &agent, "wiki.asset_list", json!({ "limit": limit, "before": before }), now).await.unwrap();
                assert!(json_bytes(&page) <= AGENT_READ_BYTE_CAP, "{} B", json_bytes(&page));
                let kept = page["assets"].as_array().unwrap();
                let of_page = (30 - read_on.len()).min(limit.unwrap_or(50));
                read_on.extend(kept.iter().cloned());
                assert_eq!(page["total"], json!(30));
                if kept.len() < of_page {
                    assert_eq!((page["truncated"].clone(), page["remaining"].clone(), page["note"].clone()), (json!(true), json!(of_page - kept.len()), json!(ASSETS_CUT_NOTE)), "{page}");
                    assert_eq!(page["next_before"], kept.last().unwrap()["id"]);
                } else {
                    assert!(uncut(&page), "{page}");
                }
                match page["next_before"].as_str() {
                    Some(next) => before = Some(next.to_owned()),
                    None => break,
                }
            }
            assert_eq!(read_on, all, "each once, in order");
        }

        // The longest words a picture may have still leave one under the cap.
        for n in 30..33 {
            upload(n, "🚀".repeat(300), Some("🚀".repeat(300))).await;
        }
        let long = read(&record, &agent, "wiki.asset_list", json!({}), now).await.unwrap();
        assert!(json_bytes(&long) <= AGENT_READ_BYTE_CAP && !long["assets"].as_array().unwrap().is_empty(), "{} B", json_bytes(&long));
        assert_eq!(long["next_before"], long["assets"].as_array().unwrap().last().unwrap()["id"]);
        drop(record);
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
        use std::sync::atomic::Ordering;
        use std::time::Duration;

        let (record, me, project, now, _transcripts) = a_wiki("fast-read", "# Guide\nIntro.\n").await;
        let write = pill_proto::WikiWrite { project: Some(project.clone()), slug: "ops/runbook".into(), title: Some("Runbook".into()), summary: Some("What to run".into()), body: "Run it.".into(), ..Default::default() };
        record.apply(pill_proto::Envelope::new("ops", me.clone(), Command::WikiWrite(write))).await.unwrap();
        let made = record.apply(pill_proto::Envelope::new("t", me.clone(), Command::ThreadCreate(serde_json::from_value(json!({ "project": project, "title": "Reads" })).unwrap()))).await.unwrap();
        let thread = match made.output {
            pill_proto::Output::Created { row } => pill_proto::ThreadId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        let agent = Actor::Thread { thread };

        let (held, long) = record.hold_every_shared_reader().await;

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
                    tokio::time::timeout(Record::FAST_ANSWER, read(record, who, "wiki.read", args.clone(), now)).await.unwrap_or_else(|_| panic!("{who:?} {args}: answered while every shared reader is held"))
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
        record.wait_fast_read_queue_drained().await;
        for (name, args) in [("wiki.index", json!({ "project": project })), ("wiki.search", json!({ "project": project, "query": "guide" }))] {
            let waited = tokio::time::timeout(Duration::from_millis(300), read(&record, &me, name, args, now)).await;
            assert!(waited.is_err(), "{name} waits on the shared readers: {waited:?}");
        }

        held.store(false, Ordering::SeqCst);
        for read in long {
            read.await.unwrap().unwrap();
        }
    }

    /// #54267: a group's conversation, whose people are resolved from every
    /// contact, is answered by `wiki.read` through the shared readers when
    /// the short ones defer it: the page or the refusal `wiki_read` gives,
    /// at the record's revision, and only once a shared reader is free. A
    /// person's conversation on the same line is answered at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_groups_wiki_read_falls_back_to_the_shared_readers() {
        use pill_proto::command::{ChannelAdd, ChannelReceived, Command, NodePair, NodeVmReported, PlaceAdd, PluginInstall};
        use pill_proto::{vm, AccessChoice, AssistantRequest, ChannelAddress, Contact, ContactApprove, ContactId, Conversation, NodeId, Output, PlaceId, PluginOffers, RequestId, RunsAt, Thread, Tier};
        use std::sync::atomic::Ordering;
        use std::time::Duration;

        const OWNER: &str = "+15550100";
        const RORY: &str = "+15550122";
        const TARA: &str = "+15550111";
        let phone = |address: &str| ChannelAddress { kind: "phone".into(), address: address.into() };

        let (record, me, _project, now, _transcripts) = a_wiki("group-fallback", "# Guide\nIntro.\n").await;
        let sent = std::sync::atomic::AtomicUsize::new(0);
        let send = |actor: Actor, command: Command| record.apply(pill_proto::Envelope::new(format!("group-{}", sent.fetch_add(1, Ordering::SeqCst)), actor, command));

        // The owner's line, which answers groups too, and a place for guests.
        let plugin = PluginInstall {
            id: "dev.pill.sendblue".into(),
            name: "iMessage".into(),
            version: "1.0.0".into(),
            kind: "channel".into(),
            manifest_hash: "sha256:1".into(),
            source: pill_proto::PluginSource::BuiltIn,
            package: "/hub/plugins/dev.pill.sendblue".into(),
            permissions: Default::default(),
            offers: PluginOffers { audience: pill_proto::Audience::Groups, addresses: vec!["phone".into(), "group_id".into()], ..PluginOffers::default() },
        };
        send(Actor::Hub, Command::HubPluginBuiltIn(plugin)).await.unwrap();
        let line = ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(phone(OWNER)), ..ChannelAdd::default() };
        send(me.clone(), Command::ChannelAdd(line)).await.unwrap();
        let place = PlaceAdd {
            region: None,
            reach: None,
            kind: pill_proto::PlaceKind::Node,
            id: None,
            keeps_idle: None,
            updates: None,
            provider: String::new(),
            name: "Guests".into(),
            location: pill_proto::Where::Here,
            at_once: 4,
            when_full: pill_proto::WhenFull::Queue,
        };
        let place: PlaceId = match send(me.clone(), Command::PlaceAdd(place)).await.unwrap().output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };

        // A read-only one runs only isolated: in the Isolated VM of a machine.
        let pair = NodePair { id: None, name: "VM host".into(), public_key: crate::keys::digest("VM host") };
        let host: NodeId = match send(me.clone(), Command::NodePair(pair)).await.unwrap().output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        let report = vm::VmReport { available: true, reason: None, driver: vm::VmDriverKind::VirtualizationFramework, settings: vm::VmSettings::default(), active: Vec::new() };
        send(Actor::Hub, Command::HubNodeVmReported(NodeVmReported { node: host.clone(), report })).await.unwrap();

        // Rory (read only) and Tara (trusted), each in a conversation of
        // their own, then a read-only group of both and the owner.
        let approve = |request: RequestId, tier: Tier, name: &str| {
            let runs_at = match tier {
                Tier::ReadOnly => RunsAt::Vm(host.clone()),
                _ => RunsAt::Place(place.clone()),
            };
            let command = Command::AssistantContactApprove(ContactApprove {
                request,
                access: AccessChoice::preset(tier),
                runs_at: Some(runs_at),
                name: Some(name.to_owned()),
                contact: None,
                confirm_preapproval: false,
                preapproval: None,
                messages: Vec::new(),
                change_access: false,
            });
            let approved = send(me.clone(), command);
            async move {
                match approved.await.unwrap().output {
                    Output::Created { row } | Output::Audited { row: Some(row), .. } => row.id.parse::<ContactId>().unwrap(),
                    other => panic!("{other:?}"),
                }
            }
        };
        let request_of = |group: Option<&'static str>, address: &'static str| {
            let record = record.clone();
            async move {
                let all = record.read(|store| store.all::<AssistantRequest>()).await.unwrap();
                all.into_iter().find(|asked| asked.group_key() == group && (group.is_some() || asked.from.address == address)).expect("their request").id
            }
        };
        send(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", phone(RORY), "hi", 1))).await.unwrap();
        let rory = approve(request_of(None, RORY).await, Tier::ReadOnly, "Rory").await;
        send(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", phone(TARA), "hi", 1))).await.unwrap();
        let tara = approve(request_of(None, TARA).await, Tier::Trusted, "Tara").await;
        let mut said = ChannelReceived::text("imessage", phone(RORY), "hello", 1);
        said.conversation = Conversation::Group { key: "grp".into(), name: Some("grp".into()), participants: vec![phone(RORY), phone(OWNER), phone(TARA)] };
        send(Actor::Hub, Command::HubChannelReceived(said)).await.unwrap();
        let group = approve(request_of(Some("grp"), RORY).await, Tier::ReadOnly, "grp").await;
        assert!(record.read({ let group = group.clone(); move |store| store.find::<Contact>(group.as_str()) }).await.unwrap().unwrap().is_group());
        for (contact, body) in [(&rory, "Rory likes jazz."), (&tara, "Tara plays chess.")] {
            let write = pill_proto::WikiWrite { contact: Some(contact.clone()), slug: "notes".into(), title: Some("Notes".into()), summary: Some("What to know".into()), body: body.into(), ..Default::default() };
            send(me.clone(), Command::WikiWrite(write)).await.unwrap();
        }
        let threads = record.read(|store| store.all::<Thread>()).await.unwrap();
        let conversation = |contact: &ContactId| Actor::Thread { thread: threads.iter().find(|row| row.assistant.as_ref().is_some_and(|tag| tag.contact_id == *contact)).expect("their conversation").id.clone() };
        let (in_group, in_rorys) = (conversation(&group), conversation(&rory));

        // The premise: the short readers defer the group's every read, and
        // answer Rory's own.
        let asked = |contact: &ContactId, slug: &str| WikiReadArgs { contact: Some(contact.clone()), slug: slug.into(), ..Default::default() };
        let deferred = |who: &Actor, asked: WikiReadArgs| {
            let who = who.clone();
            record.read(move |store| Ok(matches!(store.wiki_read_if_fast(&who, &asked, now), Ok(None))))
        };
        assert!(deferred(&in_group, asked(&rory, "notes")).await.unwrap() && deferred(&in_group, asked(&tara, "notes")).await.unwrap());
        assert!(!deferred(&in_rorys, asked(&rory, "notes")).await.unwrap());

        // Joined at the hub: what `wiki_read` answers, page or refusal.
        let page = read(&record, &in_group, "wiki.read", json!({ "contact": rory, "slug": "notes" }), now).await.unwrap();
        assert_eq!(page["page"]["body"], json!("Rory likes jazz."), "{page}");
        assert!(page["rev"].as_u64().is_some(), "{page}");
        assert!(page["page"].get("updated_by").is_none(), "a conversation is never told who wrote it: {page}");
        for (contact, slug) in [(&tara, "notes"), (&rory, "nope")] {
            let whole = {
                let (who, asked) = (in_group.clone(), asked(contact, slug));
                record.read(move |store| Ok(store.wiki_read(&who, &asked, now).map_err(|err| err.to_string()))).await.unwrap().unwrap_err()
            };
            let refused = read(&record, &in_group, "wiki.read", json!({ "contact": contact, "slug": slug }), now).await.unwrap_err();
            assert_eq!(refused, whole, "{slug}");
        }

        // On the shared readers: it waits while they are held, as Rory's
        // own conversation does not, and is answered once they are free.
        let (held, long) = record.hold_every_shared_reader().await;
        let own = tokio::time::timeout(Record::FAST_ANSWER, read(&record, &in_rorys, "wiki.read", json!({ "contact": rory, "slug": "notes" }), now)).await.expect("a person's conversation is answered at once").unwrap();
        assert_eq!(own["page"]["body"], json!("Rory likes jazz."), "{own}");
        let waiting = tokio::spawn({
            let (record, in_group, rory) = (record.clone(), in_group.clone(), rory.clone());
            async move { read(&record, &in_group, "wiki.read", json!({ "contact": rory, "slug": "notes" }), now).await }
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!waiting.is_finished(), "a group's read waits on the shared readers");
        // And is in no short reader's queue meanwhile.
        record.wait_fast_read_queue_drained().await;
        held.store(false, Ordering::SeqCst);
        let answered = tokio::time::timeout(Duration::from_secs(5), waiting).await.expect("answered once they are free").unwrap().unwrap();
        assert_eq!(answered["page"]["body"], json!("Rory likes jazz."), "{answered}");
        for read in long {
            read.await.unwrap().unwrap();
        }
    }
}
