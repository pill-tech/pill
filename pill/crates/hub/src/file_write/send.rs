//! `files_send_to_node` ([`SEND_TOOL`]): a file carried to one of the
//! owner's machines a chunk at a time, never through the thread's context,
//! the other way from `files_save_from_node`. Where it lands is held as
//! `files_write_on_node`'s is; what is sent is read as the read that shows
//! it to the thread reads it ([`Sent`]), at most [`SAVE_FILE_MOST`].
//!
//! In this order, each step failing closed:
//!
//! 1. The arguments: one source alone, each field with the source it is of.
//! 2. Who sends and where to ([`Writes::agent_may`],
//!    [`Writes::agent_target`]), and never a file named as a secret: before
//!    anything of the source is looked at.
//! 3. The source looked up ([`look`]): that the thread may read it, that it
//!    is not too large, nor (by its name) the file it would be sent over.
//!    Nothing of it stays open, and none of the few saves held whole at once
//!    is taken, for the member may be asked next: at most a live file's
//!    first piece is kept.
//! 4. The member's yes, where his approvals ask for one: to this file, sent
//!    this way, alone.
//! 5. Where he was asked, for this or for the source, the source looked up
//!    again and held to be the one he was asked about; then opened, before
//!    any folder is made for it; the thread and the machine looked at again.
//!    One read whole waits here for its place among the few held so at once,
//!    and is told when none comes free in time. Sent again after that, it
//!    asks the member again, as his yes is to one call alone: the place is
//!    never taken before he is asked, or a question left unanswered would
//!    keep it from every other save and send.
//! 6. The folder made, the file there read and its lease minted.
//! 7. Every chunk staged, its hash worked out as it goes and held to the
//!    record's where it names one; the stage dropped on any failure.
//! 8. The thread and the machine looked at once more, and the save put in
//!    place in one go over the version read in step 6, what it replaces
//!    kept first ([`Writes::agent_commit`]): a file changed, made or deleted
//!    there while the bytes came is left as it is, and the call refused.

use pill_proto::{AttachmentId, AttachmentMeta, ContactId, DeliverableId, DeliverableRevisionId, WikiAsset};
use serde_json::{json, Value};

use super::*;
use crate::deliverables::{Deliverables, Found, Picked, ToolError};
use crate::file_save::{kept_attachment, same_file_on, stage, too_large, wiki_picture, wiki_picture_source, SaveError, Source, WholeTo, SAVE_FILE_MOST};
use crate::files::{AgentPieces, HostGrant};
use crate::way_in::WayIn;

/// The most characters of a path sent from.
const FROM_CHARS_MOST: usize = 4_096;
/// Said of a source that is not, once the member was asked, what it was.
const SOURCE_CHANGED: &str = "what would be sent changed since it was looked at: nothing was sent; send it again";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SendArgs {
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    place: Option<PlaceId>,
    path: String,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    attachment: Option<AttachmentId>,
    #[serde(default)]
    wiki_asset: Option<String>,
    #[serde(default)]
    project: Option<ProjectId>,
    #[serde(default)]
    contact: Option<ContactId>,
    #[serde(default)]
    deliverable: Option<DeliverableId>,
    #[serde(default)]
    revision: Option<DeliverableRevisionId>,
    #[serde(default)]
    create_parents: bool,
    #[serde(default)]
    create_only: bool,
    #[serde(default)]
    expected_sha256: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

/// What a send names as its source.
#[derive(Clone, Debug, PartialEq)]
enum Sent {
    /// A file where the thread runs: its cloud sandbox, or its machine.
    Workspace(String),
    /// A file the hub keeps.
    Attachment(AttachmentId),
    /// A picture a wiki keeps.
    Wiki { asset: String, project: Option<ProjectId>, contact: Option<ContactId> },
    /// A deliverable's file, live or at a revision.
    Deliverable { deliverable: DeliverableId, revision: Option<DeliverableRevisionId> },
}

impl Sent {
    /// The one source `asked` names, and nothing said of another.
    fn of(asked: &SendArgs) -> Result<Sent, String> {
        let named = [asked.from.is_some(), asked.attachment.is_some(), asked.wiki_asset.is_some(), asked.deliverable.is_some()];
        if named.into_iter().filter(|named| *named).count() != 1 {
            return Err("name what to send once: exactly one of `from`, `attachment`, `wiki_asset` or `deliverable`".into());
        }
        if asked.wiki_asset.is_none() && (asked.project.is_some() || asked.contact.is_some()) {
            return Err("`project` and `contact` say whose wiki keeps a `wiki_asset`: leave them out".into());
        }
        if asked.deliverable.is_none() && asked.revision.is_some() {
            return Err("`revision` is one of a `deliverable`'s: leave it out".into());
        }
        if let Some(path) = &asked.from {
            return from_path(path).map(Sent::Workspace);
        }
        if let Some(attachment) = &asked.attachment {
            return Ok(Sent::Attachment(attachment.clone()));
        }
        if let Some(asset) = &asked.wiki_asset {
            return Ok(Sent::Wiki { asset: asset.clone(), project: asked.project.clone(), contact: asked.contact.clone() });
        }
        match &asked.deliverable {
            Some(deliverable) => Ok(Sent::Deliverable { deliverable: deliverable.clone(), revision: asked.revision.clone() }),
            None => Err("name what to send".into()),
        }
    }
}

/// `from`, checked as named: one line, a file's, never climbing out.
fn from_path(path: &str) -> Result<String, String> {
    if path.chars().any(char::is_control) || path.chars().count() > FROM_CHARS_MOST {
        return Err(format!("`from` is one line of at most {FROM_CHARS_MOST} characters"));
    }
    let path = path.trim();
    if path.is_empty() {
        return Err("name the file to send in `from`".into());
    }
    if path.ends_with(['/', '\\']) {
        return Err("`from` names a file, never a folder".into());
    }
    if path.split(['/', '\\']).any(|part| part == "..") {
        return Err("`from` may not climb out with `..`".into());
    }
    Ok(path.to_owned())
}

/// A source looked up ([`look`]): the thread may read it, and nothing of it
/// is open.
enum Looked<'a> {
    Workspace { pieces: Box<AgentPieces>, size: u64 },
    Attachment { uploads: std::path::PathBuf, meta: Box<AttachmentMeta> },
    Wiki(Box<WikiAsset>),
    Deliverable { picked: Box<Picked>, found: Found<'a> },
}

/// In a files tool's plain words: what a deliverable's refusal says.
fn said_plainly(err: ToolError) -> String {
    err.message
}

/// `from` looked up as `thread` reads it, by the very gate the tool that
/// shows or saves it holds it to. `grant`: the member's yes to a machine's
/// live file, where an earlier look in the same call was given it.
async fn look<'a>(way: &'a WayIn, files: &'a std::sync::Arc<Files>, thread: &ThreadId, from: &Sent, grant: Option<HostGrant>) -> Result<Looked<'a>, String> {
    match from {
        // No machine named: where the thread runs, and in a cloud sandbox
        // there alone, never on a machine of the owner's in its stead.
        Sent::Workspace(path) => {
            let actor = Actor::Thread { thread: thread.clone() };
            let (pieces, size) = Box::pin(files.agent_pieces(&way.record, &actor, &crate::registry::Machines::Any, path, None, None)).await?;
            Ok(Looked::Workspace { pieces: Box::new(pieces), size })
        }
        Sent::Attachment(attachment) => {
            let (uploads, meta) = Box::pin(kept_attachment(way, thread, attachment)).await?;
            Ok(Looked::Attachment { uploads, meta: Box::new(meta) })
        }
        Sent::Wiki { asset, project, contact } => Ok(Looked::Wiki(Box::new(wiki_picture(way, thread, asset.clone(), project.clone(), contact.clone()).await?))),
        Sent::Deliverable { deliverable, revision } => {
            let engine = way.deliverables.get().ok_or("this hub sends no deliverables yet")?;
            let picked = Deliverables::picked(&way.record, thread, deliverable, revision.as_ref()).await.map_err(said_plainly)?;
            let found = Box::pin(engine.found(way, files, thread, &picked, grant)).await.map_err(said_plainly)?;
            Ok(Looked::Deliverable { picked: Box::new(picked), found })
        }
    }
}

impl<'a> Looked<'a> {
    /// Its size, where it is known before it is read.
    fn size(&self) -> Option<u64> {
        match self {
            Looked::Workspace { size, .. } => Some(*size),
            Looked::Attachment { meta, .. } => Some(meta.size),
            Looked::Wiki(asset) => Some(asset.size),
            Looked::Deliverable { picked, found } => match found {
                Found::Kept { kept, .. } => Some(kept.size),
                Found::Live(live) => live.size(),
                Found::Whole => picked.revision.as_ref().map(|revision| revision.byte_size),
            },
        }
    }

    /// Whether it is, by its name, the very file at `path` on `node`.
    async fn is_at(&self, record: &Record, node: &NodeId, path: &str) -> bool {
        match self {
            Looked::Workspace { pieces, .. } => {
                let (at, from) = pieces.at();
                at == node && same_file_on(record, node, from, path).await
            }
            Looked::Deliverable { found, .. } => found.is_at(record, node, path).await,
            Looked::Attachment { .. } | Looked::Wiki(_) => false,
        }
    }

    /// Whether the member was asked for it, and so waited for, as it was
    /// looked up.
    fn asked(&self) -> bool {
        matches!(self, Looked::Deliverable { found: Found::Live(live), .. } if live.asked())
    }

    /// Refused where it is too large, or the file it would be sent over.
    async fn sends_to(&self, record: &Record, node: &NodeId, path: &str) -> Result<(), String> {
        if let Some(size) = self.size().filter(|size| *size > SAVE_FILE_MOST) {
            return Err(too_large(size));
        }
        if self.is_at(record, node, path).await {
            return Err(format!("{path} is the file it would be sent from: nothing was sent"));
        }
        Ok(())
    }

    /// Which file it is, for a yes to it to stand for no other: its kind,
    /// what names it, and its hash where the record has one, else its size.
    fn identity(&self) -> Vec<String> {
        let size = self.size().map(|size| size.to_string()).unwrap_or_default();
        match self {
            Looked::Workspace { pieces, .. } => {
                let (node, path) = pieces.at();
                vec!["workspace".into(), node.to_string(), path.to_owned(), size]
            }
            Looked::Attachment { meta, .. } => vec!["attachment".into(), meta.id.to_string(), size],
            Looked::Wiki(asset) => vec!["wiki_asset".into(), asset.id.to_string(), asset.sha256().to_owned(), size],
            Looked::Deliverable { picked, found } => {
                let (revision, sha256) = picked.revision.as_ref().map(|revision| (revision.id.to_string(), revision.sha256.clone())).unwrap_or_default();
                let (node, path) = match found {
                    Found::Live(live) => live.answered.clone().unwrap_or_default(),
                    // A kept file is never changed: its path is its own.
                    Found::Kept { kept, .. } => (String::new(), kept.path.clone()),
                    Found::Whole => Default::default(),
                };
                vec!["deliverable".into(), picked.deliverable.id.to_string(), revision, sha256, node, path, size]
            }
        }
    }

    /// What the thread is told it sent: what names it, never where the hub
    /// keeps it.
    fn said(&self) -> Value {
        match self {
            Looked::Workspace { pieces, .. } => json!({ "kind": "workspace", "path": pieces.at().1 }),
            Looked::Attachment { meta, .. } => json!({ "kind": "attachment", "attachment": meta.id, "name": meta.name }),
            Looked::Wiki(asset) => json!({ "kind": "wiki_asset", "asset": asset.id, "filename": asset.filename }),
            Looked::Deliverable { picked, .. } => {
                let mut said = json!({ "kind": "deliverable", "deliverable": picked.deliverable.id });
                if let Some(revision) = &picked.revision {
                    said["revision"] = json!(revision.id);
                }
                said
            }
        }
    }

    /// Let go of, but for the member's yes to a machine's live file.
    fn grant(self) -> Option<HostGrant> {
        match self {
            Looked::Deliverable { found: Found::Live(live), .. } => live.grant(),
            _ => None,
        }
    }

    /// Opened, to be read a chunk at a time, and the hash the record names
    /// for it, to be held to it before it is committed. Only here is one of
    /// the few saves held whole at once taken, where one is needed.
    async fn open(self, way: &WayIn, thread: &ThreadId) -> Result<(Source<'a>, Option<String>), String> {
        match self {
            Looked::Workspace { pieces, size } => Ok((Source::Own { pieces, size, read: 0 }, None)),
            Looked::Attachment { uploads, meta } => Ok((Source::kept(uploads, meta.path).await?, None)),
            Looked::Wiki(asset) => Ok((wiki_picture_source(way, &asset, WholeTo::Send).await?, Some(asset.sha256().to_owned()))),
            Looked::Deliverable { picked, found } => {
                let engine = way.deliverables.get().ok_or("this hub sends no deliverables yet")?;
                Box::pin(engine.opened(&way.record, thread, &picked, found, WholeTo::Send)).await.map_err(said_plainly)
            }
        }
    }
}

impl Writes<'_> {
    /// `files_send_to_node`: the file named carried to the machine named,
    /// in the order this module says.
    pub(super) async fn agent_send(&self, way: &WayIn, thread: &ThreadId, args: Value) -> Result<Value, String> {
        let asked: SendArgs = crate::tool_args::from_args(args).map_err(shape(SEND_TOOL))?;
        let from = Sent::of(&asked)?;
        replaces_ok(asked.create_only, asked.expected_sha256.as_deref())?;
        note_ok(asked.note.as_deref())?;

        // Who sends, and where to, before anything of the source.
        self.agent_may(way, thread).await?;
        let target = self.agent_target(way, thread, asked.node.as_deref(), asked.place.as_ref(), &[&asked.path]).await?;
        no_secret_named(&target.paths)?;

        // The source, looked up and not opened: no file, and no place among
        // the few held whole, is held while the member is asked.
        let files = way.files().ok_or("this hub reaches no machines")?;
        let mut looked = look(way, files, thread, &from, None).await?;
        looked.sends_to(&way.record, &target.node, &target.paths[0]).await?;
        let identity = looked.identity();

        let flags = [u8::from(asked.create_only), u8::from(asked.create_parents)];
        let mut parts: Vec<&[u8]> = vec![SEND_TOOL.as_bytes(), &flags, asked.expected_sha256.as_deref().unwrap_or_default().as_bytes()];
        parts.extend(identity.iter().map(String::as_bytes));
        let (target, waited) = self.agent_asked(way, thread, HostOp::Write, target, &change_of(&parts)).await?;

        // The member was waited for, by this ask or by the look's own: looked
        // up afresh. Read no more by the thread, or another file by now, it
        // is not sent. With no one waited for, the look just made stands.
        if waited || looked.asked() {
            looked = look(way, files, thread, &from, looked.grant()).await?;
            looked.sends_to(&way.record, &target.node, &target.paths[0]).await?;
            if looked.identity() != identity {
                return Err(SOURCE_CHANGED.into());
            }
        }
        let said = looked.said();
        let own = match &looked {
            Looked::Workspace { pieces, .. } => Some((pieces.at().0.to_string(), pieces.at().1.to_owned())),
            Looked::Deliverable { found: Found::Live(live), .. } => live.answered.clone(),
            _ => None,
        };
        // Before any folder is made or the file there is read, though one held
        // whole then keeps its place through both: only opening it tells that
        // it can be read, and one that cannot leaves no empty folder behind.
        let (mut source, expected_source) = looked.open(way, thread).await?;

        // Opening it may have waited: what the thread may write there now.
        let path = target.paths[0].clone();
        let target = self.agent_still(way, thread, &target.node, &path).await?;
        let who = Actor::Thread { thread: thread.clone() };
        let actor = session_actor_key(&who, None)?.ok_or("only a thread writes here")?;
        if asked.create_parents {
            if let Some(parent) = parent_named(&path) {
                self.agent_mkdir_on(&target.node, &actor, &target.authority, &parent, true).await?;
            }
        }
        let reply = self.agent_stat_to_write(&target, &path).await?;
        // By the path the machine resolved, too.
        if let Some((node, from)) = &own {
            if node == target.node.as_str() && same_file_on(&way.record, &target.node, from, &reply.path).await {
                return Err(format!("{} is the file it would be sent from: nothing was sent", reply.path));
            }
        }
        let created = !reply.version.exists;
        // Over the version read here whatever the call says of it: a large
        // file may take minutes to come, and one changed there meanwhile is
        // never replaced unseen (nor `created` said of one made meanwhile).
        let expected = expected_there(&reply, asked.create_only, asked.expected_sha256.as_deref())?.unwrap_or_else(|| reply.version.clone());
        let lease = self.agent_lease(&target, reply, who, actor)?;

        let mut token = None;
        let staged = self.send_staged(&lease, &mut source, expected_source.as_deref(), &mut token).await;
        // Its bytes, and its place among the few held whole, given back.
        drop(source);
        let (bytes, token) = match (staged, token) {
            (Ok(bytes), Some(token)) => (bytes, token),
            (staged, token) => {
                if let Some(token) = &token {
                    self.abort_quietly(&lease, token).await;
                }
                return Err(staged.err().unwrap_or_else(|| "nothing was staged".to_owned()));
            }
        };
        let note = asked.note.unwrap_or_else(|| SEND_TOOL.to_owned());
        let (new_version, snapshot_id) = self.agent_commit(way, thread, &lease, &path, &token, Some(expected), note).await?;
        Ok(json!({
            "node": lease.node,
            "path": lease.path,
            "bytes": bytes,
            "sha256": new_version.sha256,
            "size": new_version.size,
            "mtime_ns": new_version.mtime_ns,
            "snapshot_id": snapshot_id,
            "created": created,
            "source": said,
        }))
    }

    /// Every chunk of `source` staged under `lease`, its hash held to
    /// `expected` where the record names one: how many bytes. `token` is the
    /// stage's once its first chunk is in, for the caller to drop.
    async fn send_staged(&self, lease: &WriteLease, source: &mut Source<'_>, expected: Option<&str>, token: &mut Option<String>) -> Result<u64, String> {
        let (bytes, sha256) = stage(self, lease, source, token).await?;
        match expected.map(str::trim) {
            Some(expected) if !sha256.eq_ignore_ascii_case(expected) => Err(SaveError::Mismatch { expected: expected.to_ascii_lowercase() }.to_string()),
            _ => Ok(bytes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(args: Value) -> Result<Sent, String> {
        let mut args = args;
        args["path"] = json!("/srv/a.bin");
        Sent::of(&serde_json::from_value(args).unwrap())
    }

    /// One source, and each companion only with its own.
    #[test]
    fn a_send_names_one_source_and_nothing_of_another() {
        let (att, del) = ("att_01JD0000000000000000000001", "del_01JD0000000000000000000001");
        let (prj, ctc, rev) = ("prj_01JD0000000000000000000001", "ctc_01JD0000000000000000000001", "rev_01JD0000000000000000000001");
        assert_eq!(named(json!({ "from": " out/a.bin " })), Ok(Sent::Workspace("out/a.bin".into())));
        assert_eq!(named(json!({ "attachment": att })), Ok(Sent::Attachment(att.parse().unwrap())));
        assert_eq!(named(json!({ "wiki_asset": "was_1", "project": prj })), Ok(Sent::Wiki { asset: "was_1".into(), project: Some(prj.parse().unwrap()), contact: None }));
        assert_eq!(named(json!({ "deliverable": del, "revision": rev })), Ok(Sent::Deliverable { deliverable: del.parse().unwrap(), revision: Some(rev.parse().unwrap()) }));
        for args in [json!({}), json!({ "from": "a", "attachment": att }), json!({ "wiki_asset": "was_1", "deliverable": del }), json!({ "from": "a", "attachment": att, "wiki_asset": "was_1", "deliverable": del })] {
            let why = named(args.clone()).unwrap_err();
            for source in ["`from`", "`attachment`", "`wiki_asset`", "`deliverable`"] {
                assert!(why.contains(source), "{args}: {why}");
            }
        }
        for args in [json!({ "from": "a", "project": prj }), json!({ "attachment": att, "contact": ctc }), json!({ "deliverable": del, "project": prj })] {
            assert!(named(args.clone()).unwrap_err().contains("`wiki_asset`"), "{args}");
        }
        for args in [json!({ "from": "a", "revision": rev }), json!({ "wiki_asset": "was_1", "revision": rev })] {
            assert!(named(args.clone()).unwrap_err().contains("`deliverable`"), "{args}");
        }
        assert!(serde_json::from_value::<SendArgs>(json!({ "path": "/srv/a", "from": "a", "content": "x" })).is_err(), "no field of another tool's");
    }

    #[test]
    fn a_path_sent_from_is_one_files_and_never_climbs_out() {
        for ok in ["a.bin", "./out/a.bin", "/workspace/out/a.bin", "~/a.bin"] {
            assert_eq!(from_path(ok).as_deref(), Ok(ok));
        }
        for bad in ["", "  ", "../a", "a/../../b", "a\\..\\b", "out/", "a\nb", "a\u{7}b", &"a".repeat(FROM_CHARS_MOST + 1)] {
            assert!(from_path(bad).is_err(), "{bad:?}");
        }
    }

    /// A whole file's guards: that content, or none there, never both.
    #[test]
    fn what_is_replaced_is_what_the_call_says_it_is() {
        let sha = "a".repeat(64);
        assert!(replaces_ok(true, None).is_ok() && replaces_ok(false, Some(&sha)).is_ok() && replaces_ok(false, None).is_ok());
        assert!(replaces_ok(true, Some(&sha)).is_err() && replaces_ok(false, Some("abc")).is_err());
        let there = FileStatReply { path: "/srv/a".into(), version: FileVersion { sha256: sha.clone(), size: 1, mtime_ns: 1, exists: true }, writable: true, media_type: None, lease_epoch: None };
        let gone = FileStatReply { version: FileVersion::absent(), ..there.clone() };
        assert_eq!(expected_there(&there, false, None), Ok(None));
        assert_eq!(expected_there(&there, false, Some(&sha.to_uppercase())), Ok(Some(there.version.clone())));
        assert_eq!(expected_there(&gone, true, None), Ok(Some(FileVersion::absent())));
        assert!(expected_there(&there, true, None).unwrap_err().contains("there already"));
        assert!(expected_there(&there, false, Some(&"b".repeat(64))).unwrap_err().contains("no longer that content"));
        assert!(expected_there(&gone, false, Some(&sha)).unwrap_err().contains("no longer that content"));
    }
}
