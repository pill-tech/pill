//! The hub's side of the skills it keeps (`skill.*`;
//! `architecture/centralized-skills-and-mcp`).
//!
//! A command that carries a skill's files (`skill.create`,
//! `skill.put_files`) has them checked and kept here
//! ([`crate::skill_blobs`]) before the record sees it; the record is given
//! each file's path, hash, size and executable bit (`kept`), never the
//! bytes. `kept` is the hub's to fill: what a thread says of it is
//! blanked, so a thread always sends the bytes; the member's yes to a
//! thread's ask sends it again with `kept` alone, taken only when every
//! file it names is still kept whole.
//!
//! A new skill is checked for what the record would refuse of it whatever
//! its files (its slug, id, the workspace's cap, its access) before any
//! file is kept; a file kept for a command refused anyway is let go by the
//! sweep ([`collect_skill_blobs`]) once past its grace.
//!
//! `skill.get_file` reads one file back, whole: the member any skill's, a
//! thread only one that is on, whose audience reaches its work and whose
//! runtime lets it be used where the thread runs
//! ([`crate::access_policy::allows`]); another, or none, is refused in the
//! same words.

use std::collections::{HashMap, HashSet};

use pill_proto::{skill_bundle_check, skill_description_check, skill_files_merged, skill_name_check, skill_path_check, skill_slug_check, Actor, Command, Rejected, RowKind, RowRef, SkillFileEntry, SkillFileRead, SkillGetFileArgs, SkillRow, SKILLS_MOST, SKILL_FILES_MOST};
use serde_json::Value;

use crate::record::Record;
use crate::skill_blobs::{prepare, SKILL_BLOB_GRACE};
use crate::way_in::WayIn;

/// The description a command carries, which the hub fills in: a new
/// skill's (its `SKILL.md`'s when none is said), or a change's (the
/// `SKILL.md` it sends, when that says one).
enum Said<'a> {
    Create(&'a mut Option<String>),
    PutFiles(&'a mut Option<String>),
}

/// What the files sent make the whole skill of: themselves (a new one),
/// or the skill as kept with them put in.
enum Whole {
    New,
    Merged { current: Vec<SkillFileEntry>, deletes: Vec<String>, replace_all: bool },
}

fn failed(err: impl std::fmt::Display) -> Rejected {
    Rejected::Failed { error: err.to_string() }
}

impl WayIn {
    /// Keeps the files a `skill.create` or `skill.put_files` carries and
    /// fills in `kept` (and a new skill's description from its
    /// `SKILL.md`, when none is given; a change's from the `SKILL.md` it
    /// sends, when that says one); or, with no files sent, checks the
    /// member's `kept` names files kept whole. Anyone but the member has
    /// `kept` (and a change's description) blanked first.
    ///
    /// A command told again (its id, `id`, taken already) is filled in as
    /// it was the first time, from the files it carries alone, so the
    /// record answers it with its first result, or refuses an id reused
    /// for other files: nothing the skills are now (the skill gone since,
    /// its files changed, its slug taken by itself) is asked of it, and no
    /// file is written for it.
    pub(crate) async fn keep_skill_files(&self, id: &str, actor: &Actor, command: &mut Command) -> Result<(), Rejected> {
        let sent = match command {
            Command::SkillCreate(create) => create.files.len(),
            Command::SkillPutFiles(put) => put.upserts.len(),
            _ => return Ok(()),
        };
        // More files than a skill may hold, sent at once (each upsert a path
        // of its own in the skill): refused before anything is read,
        // scanned or decoded.
        if sent > SKILL_FILES_MOST {
            return Err(Rejected::invalid(format!("a skill holds at most {SKILL_FILES_MOST} files")));
        }
        let cmd_id = id.to_owned();
        let again = self.record.read(move |store| store.recorded(&cmd_id)).await.map_err(failed)?;
        // The skill a change is of, as kept now: what the files sent are
        // put into, to refuse before anything is written what the record
        // would refuse. Told again, the skill may be gone since: the
        // record answers that.
        let current = match command {
            Command::SkillPutFiles(put) if !put.upserts.is_empty() => {
                let id = put.id.clone();
                let row = self.record.read(move |store| store.find::<SkillRow>(id.as_str())).await.map_err(failed)?;
                match row {
                    Some(row) => Some(row),
                    None if again => None,
                    None => return Err(Rejected::not_found(RowRef::new(RowKind::Skill, put.id.as_str()))),
                }
            }
            _ => None,
        };
        let member = matches!(actor, Actor::Member { .. });
        let (files, kept, description, whole) = match command {
            Command::SkillCreate(create) => {
                // An id only a member (or the hub) may choose, refused as
                // the record refuses it (`Ctx::new_id`) before anything is
                // read: whether the id is taken, removed or free is never
                // told to anyone else.
                if !again && create.id.is_some() && !matches!(actor, Actor::Member { .. } | Actor::Hub) {
                    return Err(Rejected::invalid(pill_record::CHOSEN_ID_REFUSED));
                }
                // What the record checks of a new skill but its files,
                // before any file is kept: a refused one leaves none behind.
                let slug = skill_slug_check(&create.slug).map_err(Rejected::invalid)?;
                skill_name_check(&create.name).map_err(Rejected::invalid)?;
                if let Some(description) = create.description.as_deref() {
                    skill_description_check(description).map_err(Rejected::invalid)?;
                }
                if !create.files.is_empty() && !again {
                    let (id, access) = (create.id.clone(), create.access.clone());
                    if let Some(refused) = self.record.read(move |store| new_skill_refused(store, &slug, id.as_ref(), access.as_ref())).await.map_err(failed)? {
                        return Err(refused);
                    }
                }
                (&mut create.files, &mut create.kept, Said::Create(&mut create.description), Whole::New)
            }
            Command::SkillPutFiles(put) => {
                if !member {
                    put.description = None;
                }
                let whole = match &current {
                    Some(row) => {
                        // A file sent with no word of whether it runs keeps
                        // the bit of the file of that path it replaces.
                        // Told again late (that file's bit changed since,
                        // the path gone, or the skill deleted: nothing to
                        // take it from), the bit filled in is not the first
                        // time's: the record refuses the id as reused,
                        // nothing written and nothing changed. A known
                        // limit: it keeps the first command's hash, not its
                        // body.
                        let runs: HashMap<&str, bool> = row.files.iter().map(|kept| (kept.path.as_str(), kept.executable)).collect();
                        for file in put.upserts.iter_mut().filter(|file| file.executable.is_none()) {
                            file.executable = runs.get(file.path.as_str()).copied();
                        }
                        Whole::Merged { current: row.files.clone(), deletes: put.deletes.clone(), replace_all: put.replace_all }
                    }
                    None => Whole::New,
                };
                (&mut put.upserts, &mut put.kept, Said::PutFiles(&mut put.description), whole)
            }
            _ => return Ok(()),
        };
        if !member {
            kept.clear();
        }
        if !files.is_empty() {
            let sent = std::mem::take(files);
            let blobs = self.skill_blobs.clone();
            // A new skill's description is its `SKILL.md`'s when none is said.
            let from_md = matches!(&description, Said::Create(said) if said.as_deref().is_none_or(|said| said.trim().is_empty()));
            let ready = tokio::task::spawn_blocking(move || {
                let ready = prepare(&sent)?;
                if from_md {
                    skill_description_check(ready.description.as_deref().unwrap_or_default())?;
                }
                // A change's description anew, when the `SKILL.md` it sends
                // says one.
                let refreshed = match ready.description.as_deref().filter(|said| !said.trim().is_empty()) {
                    Some(said) => Some(skill_description_check(said)?),
                    None => None,
                };
                if again {
                    // Told again: filled in as the first time, nothing
                    // written; the record says whether it is the same.
                    return Ok::<_, String>((ready, refreshed));
                }
                // The whole skill as it would be, checked before a file is
                // written: a refused one leaves nothing behind.
                let after = match whole {
                    Whole::New => ready.entries.clone(),
                    Whole::Merged { current, deletes, replace_all } => skill_files_merged(&current, &ready.entries, &deletes, replace_all)?,
                };
                skill_bundle_check(&after)?;
                for bytes in &ready.bytes {
                    blobs.put(bytes)?;
                }
                Ok((ready, refreshed))
            })
            .await
            .map_err(failed)?
            .map_err(Rejected::invalid)?;
            let (ready, refreshed) = ready;
            *kept = ready.entries;
            match description {
                Said::Create(said) => {
                    if said.as_deref().is_none_or(|said| said.trim().is_empty()) {
                        *said = ready.description;
                    }
                }
                Said::PutFiles(said) => *said = refreshed,
            }
            return Ok(());
        }
        if again {
            // Told again with the member's `kept`: the record says whether
            // it is the same command; nothing is asked of the files now.
            return Ok(());
        }
        let named = kept.clone();
        let blobs = self.skill_blobs.clone();
        let whole = tokio::task::spawn_blocking(move || named.iter().all(|entry| blobs.holds(&entry.sha256, entry.size))).await.map_err(failed)?;
        if !whole {
            return Err(Rejected::invalid("the skill's files are no longer kept on the hub: send them again"));
        }
        Ok(())
    }

    /// Lets go of the files no live skill and no open ask names, once past
    /// their grace. Answers how many went.
    pub(crate) async fn collect_skill_blobs(&self) -> usize {
        collect_skill_blobs(&self.record, &self.skill_blobs).await
    }
}

/// Lets go of the files no live skill names, nor any open ask (a thread's
/// `skill.create` or `skill.put_files` waiting on the member's yes, whose
/// `kept` the record applies as it stands), once past their grace. Run
/// after a change that leaves files behind, at the hub's start and on a
/// timer (so a file kept for a command the record then refused goes too).
/// Answers how many went.
pub async fn collect_skill_blobs(record: &Record, blobs: &crate::skill_blobs::SkillBlobs) -> usize {
    let named = record
        .read(|store| {
            let mut named: HashSet<String> = store.all::<SkillRow>()?.into_iter().flat_map(|row| row.files.into_iter().map(|file| file.sha256)).collect();
            for ask in store.open_asks()? {
                if let Ok(parts) = serde_json::to_value(&ask.parts) {
                    kept_hashes(&parts, &mut named);
                }
            }
            Ok(named)
        })
        .await;
    // Unread, nothing is let go: a file a skill names is never guessed at.
    let Ok(named) = named else { return 0 };
    let blobs = blobs.clone();
    tokio::task::spawn_blocking(move || blobs.collect(&named, SKILL_BLOB_GRACE)).await.unwrap_or(0)
}

/// Sweeps the skills' files on a task of its own, after a change that
/// leaves files behind: a burst of changes runs one sweep at a time, and
/// one more after it for the changes made while it ran.
pub(crate) fn sweep_skill_blobs_soon(record: &Record, blobs: &crate::skill_blobs::SkillBlobs) {
    if !blobs.sweep_asked() {
        return;
    }
    let (record, blobs) = (record.clone(), blobs.clone());
    tokio::spawn(async move {
        loop {
            blobs.sweep_starting();
            collect_skill_blobs(&record, &blobs).await;
            if !blobs.sweep_ended() {
                break;
            }
        }
    });
}

/// Every hash a `kept` list anywhere in `value` names.
fn kept_hashes(value: &Value, named: &mut HashSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                if let (true, Value::Array(entries)) = (key == "kept", inner) {
                    named.extend(entries.iter().filter_map(|entry| entry["sha256"].as_str()).map(str::to_owned));
                }
                kept_hashes(inner, named);
            }
        }
        Value::Array(items) => items.iter().for_each(|inner| kept_hashes(inner, named)),
        _ => {}
    }
}

/// Why the record would refuse a new skill whatever its files: its slug a
/// live skill's, its id one taken (a removed skill's too, as the record
/// counts it), the workspace at its most skills, its access naming a
/// project or node the record has not. Asked before any of its files is
/// kept, so a refused skill leaves none behind (the record asks again,
/// and has the last word).
fn new_skill_refused(store: &pill_record::SqliteStore, slug: &str, id: Option<&pill_proto::SkillId>, access: Option<&pill_proto::AccessPolicy>) -> Result<Option<Rejected>, pill_record::StoreError> {
    let rows = store.all::<SkillRow>()?;
    if rows.iter().any(|row| row.slug == slug) {
        return Ok(Some(Rejected::invalid(format!("a skill named `{slug}` is kept already"))));
    }
    if rows.len() >= SKILLS_MOST {
        return Ok(Some(Rejected::invalid(format!("the workspace keeps at most {SKILLS_MOST} skills"))));
    }
    if let Some(id) = id {
        if store.id_taken(RowKind::Skill, id.as_str())? {
            return Ok(Some(Rejected::Exists { row: RowRef::new(RowKind::Skill, id.as_str()) }));
        }
    }
    let Some(access) = access else { return Ok(None) };
    for project in access.projects() {
        if store.find::<pill_proto::Project>(project.as_str())?.is_none() {
            return Ok(Some(Rejected::invalid(format!("no project {project}"))));
        }
    }
    for node in access.nodes() {
        match store.find::<pill_proto::Node>(node.as_str())? {
            Some(row) if !row.revoked && row.sandbox.is_none() => {}
            _ => return Ok(Some(Rejected::invalid(format!("no node {node} to name")))),
        }
    }
    Ok(None)
}

/// `skill.get_file`: one file of a skill, whole, for the member or a
/// thread the skill's audience reaches.
pub async fn get_file(way: Option<&WayIn>, record: &Record, actor: &Actor, args: Value) -> Result<Value, String> {
    let asked: SkillGetFileArgs = serde_json::from_value(args).map_err(|err| format!("the arguments of `skill.get_file`: {err}"))?;
    skill_path_check(&asked.path)?;
    let (who, id) = (actor.clone(), asked.id.clone());
    let row = record
        .read(move |store| {
            let Some(row) = store.find::<SkillRow>(id.as_str())? else { return Ok(None) };
            let seen = match &who {
                Actor::Member { .. } | Actor::Hub => true,
                // A thread: the skill on, its audience reaching the
                // thread's work, its runtime letting it be used where the
                // thread runs.
                Actor::Thread { thread } => match store.find::<pill_proto::Thread>(thread.as_str())? {
                    Some(at) => {
                        let audience = crate::access_policy::audience_of_row(store, &at)?;
                        let runtime = crate::access_policy::runtime_of(store, &at)?;
                        crate::access_policy::allows(row.on, &row.access, &audience, runtime.as_ref())
                    }
                    None => false,
                },
                _ => false,
            };
            Ok(seen.then_some(row))
        })
        .await
        .map_err(|err| err.to_string())?
        .ok_or_else(|| format!("no skill {}", asked.id))?;
    let entry = row.files.iter().find(|file| file.path == asked.path).cloned().ok_or_else(|| format!("`{}` is not in the skill", asked.path))?;
    let way = way.ok_or("a skill's files are read on the hub")?;
    let (blobs, sha256) = (way.skill_blobs.clone(), entry.sha256.clone());
    let bytes = tokio::task::spawn_blocking(move || blobs.get(&sha256))
        .await
        .map_err(|err| err.to_string())?
        .ok_or_else(|| format!("`{}` is no longer kept on the hub", entry.path))?;
    let (utf8, base64) = match String::from_utf8(bytes) {
        Ok(text) => (Some(text), None),
        Err(err) => (None, Some(crate::pictures::base64_encode(err.as_bytes()))),
    };
    let read = SkillFileRead { path: entry.path, sha256: entry.sha256, size: entry.size, executable: entry.executable, utf8, base64 };
    serde_json::to_value(read).map_err(|err| err.to_string())
}

/// How long a node is given to list its own skill folders.
pub const DETECT_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// The most skill folders a node's list is taken with.
pub const DETECTED_MOST: usize = 1000;

/// `node.detect_local_skills`: the member's alone, of a node paired and
/// connected that takes the hub's skills
/// (`pill_proto::wire::HUB_SKILLS_FEATURE`). The node reads the skill
/// folders on its own disk, never changing them, and answers within
/// [`DETECT_WAIT`]; each is said with whether the hub keeps a live skill of
/// its slug already (`already_on_hub`).
pub(crate) async fn detect_local_skills(way: Option<&crate::way_in::WayIn>, record: &Record, actor: &Actor, machines: &crate::registry::Machines, args: Value) -> Result<Value, String> {
    let asked: pill_proto::DetectLocalSkillsArgs = serde_json::from_value(args).map_err(|err| format!("the arguments of `node.detect_local_skills`: {err}"))?;
    // A thread (a lazy tool since TP-2) is held before it gets here: never
    // a contact's conversation, nor one with a side of its work in a sealed
    // compartment (`reads::held_from_thread`). It only reads.
    if !matches!(actor, Actor::Member { .. } | Actor::Thread { .. }) {
        return Err("a node's own skill folders are read by a member or a thread".into());
    }
    machines.allow(&asked.node)?;
    let node = asked.node.clone();
    let paired = record.read(move |store| Ok(store.find::<pill_proto::Node>(node.as_str())?.is_some_and(|n| !n.revoked && n.sandbox.is_none()))).await.map_err(|err| err.to_string())?;
    // A machine a thread is not told of (TP-2: no place it may see runs on
    // it) is as one not paired.
    let seen = crate::files::nodes_seen(record, actor).await?;
    if !paired || !crate::files::node_told(seen.as_ref(), &asked.node) {
        return Err(format!("no node {}", asked.node));
    }
    let files = way.and_then(|way| way.files.get()).ok_or("a node's own skill folders are read through the hub")?;
    if !files.takes_hub_skills(&asked.node) {
        return Err(format!("{} is not connected, or runs a pill.dev from before the hub's skills: update this machine's pill.dev, then retry", asked.node));
    }
    let id = files.order_id("skills");
    let order = pill_proto::wire::HubFrame::DetectLocalSkills(pill_proto::DetectLocalSkills { id: id.clone() });
    let found = match files.ask_within(&asked.node, id, order, DETECT_WAIT).await? {
        pill_proto::wire::NodeFrame::LocalSkillsDetected(found) => found,
        _ => return Err("the machine answered something else".into()),
    };
    if let Some(why) = found.error {
        return Err(why);
    }
    let mut skills = found.skills;
    skills.truncate(DETECTED_MOST);
    // Which are kept on the hub already: of those the caller may use alone
    // (a thread, TP-2: as `skill.get_file` holds it), so no skill's slug
    // reaches a thread its audience leaves out.
    let who = actor.clone();
    let kept: HashSet<String> = record
        .read(move |store| {
            let rows = store.all::<SkillRow>()?;
            let Actor::Thread { thread } = &who else { return Ok(rows.into_iter().map(|row| row.slug).collect()) };
            let Some(at) = store.find::<pill_proto::Thread>(thread.as_str())? else { return Ok(HashSet::new()) };
            let audience = crate::access_policy::audience_of_row(store, &at)?;
            let runtime = crate::access_policy::runtime_of(store, &at)?;
            Ok(rows.into_iter().filter(|row| crate::access_policy::allows(row.on, &row.access, &audience, runtime.as_ref())).map(|row| row.slug).collect())
        })
        .await
        .map_err(|err| err.to_string())?;
    for skill in &mut skills {
        skill.already_on_hub = kept.contains(&skill.slug);
    }
    Ok(serde_json::json!({ "node": asked.node, "skills": skills }))
}
