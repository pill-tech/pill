//! Files saved into a thread's own folder, never through its context:
//! `attachment_save` (a file the hub keeps), `files_save_from_node` (a file
//! on a connected machine, or among the hub's kept files),
//! `wiki_asset_save` (a picture a wiki keeps) and, through
//! `crate::deliverables`, `deliverable_save` (a deliverable's file, live or
//! at a revision). The bytes go from where they are to the thread's folder
//! as the hub's `file.stat`, `file.stage` (at most
//! [`STAGE_CHUNK_MOST`] a chunk) and `file.commit` orders; the thread is
//! answered with the file's path, size and SHA-256 alone, never its bytes.
//!
//! - **Where:** the folder the thread works in, where it may write
//!   ([`crate::file_write::writable_roots`]), else the one its machine gave
//!   it of its own; in a cloud sandbox, the sandbox's workspace on its link,
//!   never a machine of the owner's in its stead. A thread in an Isolated
//!   VM, archived, that only reads, or a contact's conversation saves
//!   nothing. Checked before any byte of the file is read
//!   ([`Dest::of`]), and again just before the save is committed.
//! - **What:** read as the read the tool stands for reads it, held to the
//!   same walls: `attachment.file`'s (a file the thread may send),
//!   `files.read_from_node`'s (every piece through
//!   [`crate::files::Files::agent_read`]), `wiki.asset_read`'s (a picture
//!   of a wiki the thread may read), a deliverable's own
//!   (`deliverables.get`). At most [`SAVE_FILE_MOST`].
//! - **How:** a stage on the folder's machine, fed a chunk at a time while
//!   its hash is worked out, never the whole file held at once (a kept
//!   file, a deliverable's kept file or revision included: only a revision
//!   replayed from inline patches, one a byte source gives whole alone, or
//!   a wiki's picture, at most 8 MiB, is), that hash held to the record's
//!   where it names one ([`SaveError::Mismatch`]), the stage dropped on any failure
//!   ([`pill_proto::wire::FileAbortStages`]). A file held whole is held by
//!   at most [`WHOLE_SAVES_MOST`] saves at once ([`WholeSaves`]).
//!
//! `files_send_to_node` ([`crate::file_write::SEND_TOOL`]) reads what it
//! sends through the same sources, held to the same walls
//! ([`kept_attachment`], [`wiki_picture`], [`Source`]), and stages it with
//! the same [`stage`]; only where it lands, a machine the thread names, is
//! its own.

use pill_proto::node_files::{FileCommitOutcome, STAGE_CHUNK_MOST};
use pill_proto::wire::{write_path_refused, FilePiece, ToolSpec, WriteAuthority};
use pill_proto::{Actor, AttachmentId, ContactId, NodeId, PlaceId, ProjectId, Thread, ThreadId, ThreadState, WikiAssetReadArgs};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::file_write::{WriteLease, Writes};
use crate::files::Files;
use crate::way_in::WayIn;

/// The largest file saved into a thread's folder: as large as a
/// deliverable's revision is read ([`crate::deliverables::BYTES_MOST`]),
/// well within what a node stages ([`pill_proto::node_files::STAGE_SIZE_MOST`]).
pub const SAVE_FILE_MOST: u64 = 64 << 20;
const _: () = assert!(SAVE_FILE_MOST <= pill_proto::node_files::STAGE_SIZE_MOST, "a save must fit one stage");
const _: () = assert!(SAVE_FILE_MOST == crate::deliverables::BYTES_MOST, "a deliverable's revision is read whole up to the same bound");

/// The most characters of a path saved to.
const PATH_CHARS_MOST: usize = 4_096;

pub const ATTACHMENT_SAVE: &str = "attachment_save";
pub const FILES_SAVE_FROM_NODE: &str = "files_save_from_node";
pub const WIKI_ASSET_SAVE: &str = "wiki_asset_save";

/// The three done here; `deliverable_save` is `crate::deliverables`' own.
pub const TOOLS: [&str; 3] = [ATTACHMENT_SAVE, FILES_SAVE_FROM_NODE, WIKI_ASSET_SAVE];

pub fn is_tool(name: &str) -> bool {
    TOOLS.contains(&name)
}

/// The name each goes by where a hub's configuration names what it offers.
pub fn configured_name(tool: &str) -> String {
    tool.replacen('_', ".", 1)
}

fn to_field() -> Value {
    json!({ "type": "string", "description": "Where in your folder: a path inside it (relative to it), or a full path within it. Its folder must be there." })
}

/// The three, as `tool_find` gives them: none core.
pub fn specs() -> Vec<ToolSpec> {
    let compact = crate::tools::compact_schema;
    vec![
        ToolSpec {
            name: ATTACHMENT_SAVE.to_owned(),
            description: format!("Save a file the hub keeps (`att_...`) into your folder, never into your context: answers its path, size and SHA-256. One you may send alone; at most {} MiB.", SAVE_FILE_MOST >> 20),
            input: compact(json!({
                "type": "object",
                "properties": {
                    "attachment": { "type": "string", "description": "The kept file (`att_...`)." },
                    "to": to_field(),
                },
                "required": ["attachment", "to"],
            })),
            label: Some("Save a kept file to the folder".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: FILES_SAVE_FROM_NODE.to_owned(),
            description: format!(
                "Save a file from a connected machine (`node`, or `place`), or the hub's kept files (`node: hub`), into your folder, never into your context: answers its path, size and SHA-256. Read as `files_read_from_node` reads it; at most {} MiB.",
                SAVE_FILE_MOST >> 20
            ),
            input: compact(json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The file there (absolute, or under ~)." },
                    "to": to_field(),
                    "node": { "type": "string", "description": "The machine (id or name), or `hub` for the hub's kept files." },
                    "place": { "type": "string", "description": "A place, instead of `node`." },
                },
                "required": ["path", "to"],
            })),
            label: Some("Save a machine's file to the folder".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: WIKI_ASSET_SAVE.to_owned(),
            description: "Save a picture a wiki keeps (`was_...`, any kind, SVG too) into your folder, whole and never into your context: answers its path, size and SHA-256. Only one `wiki_asset_read` shows you; at most 8 MiB.".to_owned(),
            input: compact(json!({
                "type": "object",
                "properties": {
                    "asset": { "type": "string", "description": "Its id or `pill-wiki-asset://` link." },
                    "to": to_field(),
                    "project": { "type": "string", "pattern": "^prj_[0-9A-HJKMNP-TV-Z]{26}$", "description": "The project whose wiki keeps it. Left out: your own." },
                    "contact": { "type": "string", "pattern": "^ctc_[0-9A-HJKMNP-TV-Z]{26}$" },
                },
                "required": ["asset", "to"],
            })),
            label: Some("Save a wiki picture to the folder".to_owned()),
            reads: false,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachmentSaveArgs {
    attachment: AttachmentId,
    to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeSaveArgs {
    path: String,
    to: String,
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    place: Option<PlaceId>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WikiAssetSaveArgs {
    asset: String,
    to: String,
    #[serde(default)]
    project: Option<ProjectId>,
    // A contact's wiki instead of a project's, as `wiki.asset_read` takes it.
    #[serde(default)]
    contact: Option<ContactId>,
}

/// One call of [`TOOLS`] by `thread`: its answer or error, and whether the
/// error is its arguments' shape.
pub async fn call(way: &WayIn, thread: &ThreadId, tool: &str, args: &Value) -> (String, Option<String>, bool) {
    let args = if args.is_null() { json!({}) } else { args.clone() };
    let done = match tool {
        ATTACHMENT_SAVE => match crate::tool_args::from_args::<AttachmentSaveArgs>(args) {
            Ok(asked) => Box::pin(attachment_save(way, thread, asked)).await,
            Err(err) => return (String::new(), Some(format!("the arguments of `{tool}`: {err}")), true),
        },
        FILES_SAVE_FROM_NODE => match crate::tool_args::from_args::<NodeSaveArgs>(args) {
            Ok(asked) => Box::pin(files_save_from_node(way, thread, asked)).await,
            Err(err) => return (String::new(), Some(format!("the arguments of `{tool}`: {err}")), true),
        },
        WIKI_ASSET_SAVE => match crate::tool_args::from_args::<WikiAssetSaveArgs>(args) {
            Ok(asked) => Box::pin(wiki_asset_save(way, thread, asked)).await,
            Err(err) => return (String::new(), Some(format!("the arguments of `{tool}`: {err}")), true),
        },
        other => Err(format!("`{other}` is not a save to a thread's folder")),
    };
    match done {
        Ok(answer) => (answer.to_string(), None, false),
        Err(why) => (String::new(), Some(why), false),
    }
}

// ----------------------------------------------------------- destination

/// Where a thread's save lands, worked out before anything is read: the
/// machine (or its cloud sandbox's link), what it may write there, the
/// folder a path not absolute is in, and whether a commit keeps the version
/// it replaces.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Dest {
    pub node: NodeId,
    pub authority: WriteAuthority,
    /// The folder a path not absolute is in: none on a machine where the
    /// thread may write no folder of its own beyond the one its machine
    /// gave it (that machine puts the path there).
    pub folder: Option<String>,
    /// In a cloud sandbox: its files are its own, nothing kept aside.
    pub without_snapshot: bool,
}

/// What a thread's row says of where it may save, read in one go.
enum Runs {
    Refused(&'static str),
    Sandbox,
    Machine { node: Option<NodeId>, roots: Vec<String> },
}

pub const IN_VM: &str = "a thread in an Isolated VM saves no files into a folder here";
pub const SANDBOX_GONE: &str = "this thread's cloud sandbox is not running: nothing is saved until it is";
pub const SANDBOX_AWAY: &str = "this thread's cloud sandbox is not connected now: try again once it is";
/// Why a thread that only reads saves nothing: its role's say, looked at
/// before anything is read and again just before the commit.
pub const READS_ONLY: &str = "a thread that only reads saves no files";
const SANDBOX_OLD: &str = "this thread's cloud sandbox runs a pill.dev from before saving files: nothing is saved there";
pub const MACHINE_OLD: &str = "this thread's machine runs a pill.dev from before saving files: update it, then retry";

impl Dest {
    /// Where `thread` saves now, or why it saves nothing: never a
    /// contact's conversation, an archived thread or one that only reads;
    /// a thread in a cloud sandbox (its own, or a helper over its link) in
    /// its sandbox's workspace alone, never on a machine of the owner's; a
    /// thread in an Isolated VM nowhere; a thread on a machine there, in
    /// the folders it may write ([`crate::file_write::writable_roots`]).
    pub(crate) async fn of(way: &WayIn, files: &Files, thread: &ThreadId) -> Result<Dest, String> {
        let actor = Actor::Thread { thread: thread.clone() };
        if let crate::attachments::Sender::Contact(_) = way.sender_of(&actor).await {
            return Err("this conversation saves no files".into());
        }
        let id = thread.clone();
        let runs = way
            .record
            .read(move |store| {
                let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(Runs::Refused("a thread the record does not hold saves no files")) };
                if crate::reads::a_contacts_conversation(&row) {
                    return Ok(Runs::Refused("this conversation saves no files"));
                }
                if row.state == ThreadState::Archived {
                    return Ok(Runs::Refused("an archived thread saves no files"));
                }
                if crate::runner::reads_only_of(store, &row)? {
                    return Ok(Runs::Refused(READS_ONLY));
                }
                if crate::file_write::runs_in_vm(store, &row)? {
                    return Ok(Runs::Refused(IN_VM));
                }
                Ok(match crate::file_write::isolated_kind(store, &row)? {
                    Some(_) => Runs::Sandbox,
                    None => {
                        let place = match &row.place {
                            Some(place) => store.find::<pill_proto::Place>(place.as_str())?,
                            None => None,
                        };
                        let node = row.node.clone().or_else(|| place.and_then(|place| place.node));
                        Runs::Machine { node, roots: crate::file_write::writable_roots(store, &row)? }
                    }
                })
            })
            .await
            .map_err(|err| err.to_string())?;
        // What runs it decides, never its row: a helper over another
        // thread's sandbox link saves in that sandbox alone.
        let runs = match runs {
            Runs::Refused(why) => return Err(why.into()),
            _ if files.helps_in_sandbox(thread) => Runs::Sandbox,
            other => other,
        };
        match runs {
            Runs::Refused(why) => Err(why.into()),
            Runs::Sandbox => {
                let sb = files.sandbox_of(thread).ok_or(SANDBOX_GONE)?;
                if !files.line_open(&sb.link) {
                    return Err(SANDBOX_AWAY.into());
                }
                if !files.sandbox_saves_files(&sb.link) {
                    return Err(SANDBOX_OLD.into());
                }
                let workspace = sb.workspace.filter(|w| !w.trim().is_empty()).ok_or(SANDBOX_GONE)?;
                Ok(Dest { node: sb.link, authority: WriteAuthority::Scoped { roots: vec![workspace.clone()], thread: Some(thread.clone()) }, folder: Some(workspace), without_snapshot: true })
            }
            Runs::Machine { node, roots } => {
                let node = node.ok_or("this thread runs on no machine yet: it saves files on the machine it runs on alone")?;
                // Its line open, and an Agent-Managed server its project's,
                // as a machine's save asks it (`Writes::node_for`): one that
                // is not reads as one no longer paired.
                files.reachable_for(&way.record, &actor, &node).await.map_err(str::to_owned)?;
                if !files.writes().state.saves_files(&node) {
                    return Err(MACHINE_OLD.into());
                }
                let folder = roots.first().cloned();
                Ok(Dest { node, authority: WriteAuthority::Scoped { roots, thread: Some(thread.clone()) }, folder, without_snapshot: false })
            }
        }
    }

    /// `to` as saved to: checked, a path not absolute in the thread's
    /// folder, and never one no one saves.
    pub(crate) fn path(&self, to: &str) -> Result<String, String> {
        let to = to.trim();
        if to.is_empty() {
            return Err("name where in your folder to save it: `to`".into());
        }
        if to.chars().count() > PATH_CHARS_MOST || to.chars().any(char::is_control) {
            return Err(format!("`to` is one line of at most {PATH_CHARS_MOST} characters"));
        }
        let bare = to.strip_prefix("file://").unwrap_or(to);
        if bare.ends_with(['/', '\\']) {
            return Err(format!("{to} names a folder: name the file"));
        }
        if bare.starts_with('~') {
            return Err("`to` is a path in your folder, not under ~".into());
        }
        if bare.split(['/', '\\']).any(|part| part == "..") {
            return Err("`to` may not climb out with `..`".into());
        }
        let path = match &self.folder {
            Some(folder) => crate::files::in_folder(bare, folder),
            None => bare.to_owned(),
        };
        if let Some(why) = write_path_refused(&path) {
            return Err(format!("{path} is never saved: {why}"));
        }
        Ok(path)
    }
}

// ---------------------------------------------------------------- source

/// Where a save's bytes come from, a chunk of at most
/// [`STAGE_CHUNK_MOST`] at a time ([`Source::next`]).
pub(crate) enum Source<'a> {
    /// A file the hub keeps, opened ([`crate::visual_render::kept_file`]).
    Kept { file: Option<std::fs::File>, read: u64 },
    /// Bytes read whole already: a deliverable's revision not kept as a
    /// file (an inline patch replayed, a machine's file standing in for its
    /// snapshot), one its byte source gives whole alone, or a wiki's
    /// picture. Made by [`Source::whole`] alone, holding one of
    /// [`WholeSaves`]' permits for as long as it holds the bytes.
    Bytes { bytes: Vec<u8>, at: usize, _held: WholePermit },
    /// A file on a machine, or among the hub's kept files, read a piece at
    /// a time as `files.read_from_node` reads it.
    Node(Box<NodeSource<'a>>),
    /// A file where the thread runs (its cloud sandbox, or its own machine),
    /// read a piece at a time, its walls held again for every piece
    /// ([`crate::files::Files::agent_pieces`]): `size` bytes of it.
    Own { pieces: Box<crate::files::AgentPieces>, size: u64, read: u64 },
}

/// A file read a piece at a time through
/// [`crate::files::Files::agent_read`], its walls held again for every
/// piece: the first pins the machine that answered, and every later one
/// must be of the same file, at the size the first said.
pub(crate) struct NodeSource<'a> {
    way: &'a WayIn,
    files: &'a Files,
    actor: Actor,
    node: Option<String>,
    place: Option<PlaceId>,
    path: String,
    offset: u64,
    size: Option<u64>,
    done: bool,
    held: Vec<u8>,
    /// The member's yes to this file, where he was asked for it: once for
    /// all its pieces ([`crate::files::Files::agent_read_with`]).
    granted: Option<crate::files::HostGrant>,
    /// The machine that answered the first piece, and the path its piece
    /// named (`FilePiece.path`: the path as the read was asked it, `~`
    /// and all, never resolved, canonicalized or followed through a link).
    pub answered: Option<(String, String)>,
}

impl<'a> NodeSource<'a> {
    pub(crate) fn new(way: &'a WayIn, files: &'a Files, thread: &ThreadId, node: Option<String>, place: Option<PlaceId>, path: String) -> NodeSource<'a> {
        NodeSource { way, files, actor: Actor::Thread { thread: thread.clone() }, node, place, path, offset: 0, size: None, done: false, held: Vec::new(), granted: None, answered: None }
    }

    /// With the member's yes to this very file, given to an earlier look at
    /// it in the same call ([`NodeSource::grant`]): he is asked once a call.
    /// A yes is to one call and never outlives it: where a send
    /// ([`crate::file_write::SEND_TOOL`]) then waits too long for his yes to
    /// the write, the same send made again asks him for this file again, and
    /// waits on the ask of the write still open.
    pub(crate) fn granted(mut self, grant: Option<crate::files::HostGrant>) -> NodeSource<'a> {
        self.granted = grant;
        self
    }

    /// Let go of, but for the member's yes to its file, if he was asked.
    pub(crate) fn grant(self) -> Option<crate::files::HostGrant> {
        self.granted
    }

    /// Whether the member was asked for its file, and so waited for.
    pub(crate) fn asked(&self) -> bool {
        self.granted.as_ref().is_some_and(crate::files::HostGrant::asked)
    }

    /// Its size, once its first piece is read ([`NodeSource::first`]).
    pub(crate) fn size(&self) -> Option<u64> {
        self.size
    }

    /// Its first piece, read before anything is staged: the machine that
    /// answered and the path its piece named ([`NodeSource::answered`]), for
    /// a caller to refuse a file saved over itself; one too large refused.
    pub(crate) async fn first(&mut self) -> Result<(), String> {
        if self.answered.is_some() {
            return Ok(());
        }
        self.piece().await
    }

    /// The next piece, read and checked: of the file the first was, where
    /// the last ended, and within [`SAVE_FILE_MOST`].
    async fn piece(&mut self) -> Result<(), String> {
        let mut args = json!({ "path": self.path, "offset": self.offset, "length": pill_proto::NODE_READ_MOST });
        match &self.answered {
            Some((node, _)) => args["node"] = json!(node),
            None => {
                if let Some(node) = &self.node {
                    args["node"] = json!(node);
                }
                if let Some(place) = &self.place {
                    args["place"] = json!(place);
                }
            }
        }
        let answer = Box::pin(self.files.agent_read_with(&self.way.record, Some(self.way), &self.actor, &crate::registry::Machines::Any, "files.read_from_node", args, Some(&mut self.granted))).await?;
        let node = answer.get("node").and_then(Value::as_str).unwrap_or_default().to_owned();
        let piece: FilePiece = serde_json::from_value(answer.get("piece").cloned().unwrap_or(Value::Null)).map_err(|_| "the machine answered something else".to_owned())?;
        if let Some(why) = piece.error {
            return Err(why);
        }
        match (&self.answered, self.size) {
            (None, _) => {
                if piece.size > SAVE_FILE_MOST {
                    return Err(too_large(piece.size));
                }
                self.answered = Some((node, piece.path.clone()));
                self.size = Some(piece.size);
            }
            (Some((first, _)), Some(size)) if *first != node || piece.size != size => return Err("the file changed while it was read: nothing was saved".into()),
            _ => {}
        }
        if piece.offset != self.offset {
            return Err("the machine answered another piece of the file: nothing was saved".into());
        }
        let bytes = match (piece.text, piece.base64) {
            (Some(text), _) => text.into_bytes(),
            (None, Some(b64)) => crate::pictures::base64_decode(&b64)?,
            (None, None) => Vec::new(),
        };
        let size = self.size.unwrap_or(0);
        if bytes.is_empty() && self.offset < size {
            return Err("the file ended before its size: nothing was saved".into());
        }
        self.offset += bytes.len() as u64;
        if self.offset > SAVE_FILE_MOST {
            return Err(too_large(self.offset));
        }
        self.done = bytes.is_empty() || self.offset >= size;
        self.held.extend_from_slice(&bytes);
        Ok(())
    }
}

/// The most saves and sends at once that hold a file whole in the hub's
/// memory ([`Source::Bytes`], up to [`SAVE_FILE_MOST`] each): a few, so a
/// burst of them never holds more than a few hundred MiB at once.
pub(crate) const WHOLE_SAVES_MOST: usize = 4;
/// How long a save waits for one of [`WHOLE_SAVES_MOST`], then is told to
/// try again: it holds its folder's lease as it waits. Well inside the
/// 600 s a node waits for a save (its `tools::SAVE_TO_FOLDER_WAIT`), the
/// rest of it left for the read and the save.
pub(crate) const WHOLE_SAVE_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// What a file read whole is for, as said to a thread no permit came free
/// for ([`WholeSaves::permit`]).
#[derive(Clone, Copy, Debug)]
pub(crate) enum WholeTo {
    /// Saved into the thread's own folder.
    Save,
    /// Sent to a machine (`files_send_to_node`).
    Send,
}

/// The permits for saves and sends of bytes held whole ([`Source::Bytes`]):
/// one is taken ([`WholeSaves::permit`]) before the bytes are read, held by
/// the source they make ([`Source::whole`]) until it is dropped, the save
/// done or failed; dropped at once if the read fails. A save waits for one
/// while [`WHOLE_SAVES_MOST`] are held, [`WHOLE_SAVE_WAIT`] at most. Never a
/// lock held across a wait.
#[derive(Clone)]
pub(crate) struct WholeSaves(std::sync::Arc<tokio::sync::Semaphore>);

/// One of [`WholeSaves`]' permits, given back when dropped.
pub(crate) struct WholePermit {
    _held: tokio::sync::OwnedSemaphorePermit,
}

impl WholeSaves {
    pub(crate) fn new(most: usize) -> WholeSaves {
        WholeSaves(std::sync::Arc::new(tokio::sync::Semaphore::new(most)))
    }

    /// A permit, once one is free; none within [`WHOLE_SAVE_WAIT`] is said,
    /// of the save or the send it was wanted for, its place in the line given
    /// up.
    pub(crate) async fn permit(&self, to: WholeTo) -> Result<WholePermit, String> {
        match tokio::time::timeout(WHOLE_SAVE_WAIT, self.0.clone().acquire_owned()).await {
            Ok(Ok(held)) => Ok(WholePermit { _held: held }),
            Ok(Err(_)) => Err("the hub is stopping".to_owned()),
            Err(_) => {
                let (this, done) = match to {
                    WholeTo::Save => ("save", "saved"),
                    WholeTo::Send => ("send", "sent"),
                };
                Err(format!("the hub is busy with other saves and sends: after {} s this {this} had not begun, and nothing was {done}. Try again in a moment", WHOLE_SAVE_WAIT.as_secs()))
            }
        }
    }

    /// How many are free now.
    #[cfg(test)]
    fn free(&self) -> usize {
        self.0.available_permits()
    }

    /// How many hold one or wait for one: each has the semaphore for as
    /// long, as these permits themselves do.
    #[cfg(test)]
    pub(crate) fn at(&self) -> usize {
        std::sync::Arc::strong_count(&self.0) - 1
    }
}

pub(crate) fn too_large(size: u64) -> String {
    format!("that file is {} bytes: at most {} MiB is saved at once", size, SAVE_FILE_MOST >> 20)
}

impl Source<'_> {
    /// Bytes read whole, under `held` ([`WholeSaves::permit`], taken before
    /// they were read): given back once the source is dropped.
    pub(crate) fn whole(bytes: Vec<u8>, held: WholePermit) -> Source<'static> {
        Source::Bytes { bytes, at: 0, _held: held }
    }

    /// A file the hub keeps, at `path` among its uploads: opened as
    /// `attachment.file` opens it, at most [`SAVE_FILE_MOST`].
    pub(crate) async fn kept(uploads: std::path::PathBuf, path: String) -> Result<Source<'static>, String> {
        let (file, size) = tokio::task::spawn_blocking(move || crate::visual_render::kept_file(&uploads, &path)).await.map_err(|err| err.to_string())??;
        if size > SAVE_FILE_MOST {
            return Err(too_large(size));
        }
        Ok(Source::Kept { file: Some(file), read: 0 })
    }

    /// Up to [`STAGE_CHUNK_MOST`] more bytes, or none at the end.
    async fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
        let chunk = STAGE_CHUNK_MOST as usize;
        match self {
            Source::Bytes { bytes, at, .. } => {
                if *at >= bytes.len() {
                    return Ok(None);
                }
                let end = (*at + chunk).min(bytes.len());
                let out = bytes[*at..end].to_vec();
                *at = end;
                Ok(Some(out))
            }
            Source::Kept { file, read } => {
                let Some(mut open) = file.take() else { return Ok(None) };
                let (open, got) = tokio::task::spawn_blocking(move || {
                    use std::io::Read;
                    let mut buf = vec![0u8; chunk];
                    let mut filled = 0;
                    while filled < chunk {
                        match open.read(&mut buf[filled..]) {
                            Ok(0) => break,
                            Ok(n) => filled += n,
                            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                            Err(_) => return (open, Err("the kept file could not be read".to_owned())),
                        }
                    }
                    buf.truncate(filled);
                    (open, Ok(buf))
                })
                .await
                .map_err(|err| err.to_string())?;
                let got = got?;
                if got.is_empty() {
                    return Ok(None);
                }
                *read += got.len() as u64;
                if *read > SAVE_FILE_MOST {
                    return Err(too_large(*read));
                }
                *file = Some(open);
                Ok(Some(got))
            }
            Source::Node(node) => {
                while node.held.len() < chunk && !node.done {
                    node.piece().await?;
                }
                if node.held.is_empty() {
                    return Ok(None);
                }
                let take = node.held.len().min(chunk);
                let rest = node.held.split_off(take);
                Ok(Some(std::mem::replace(&mut node.held, rest)))
            }
            Source::Own { pieces, size, read } => {
                use crate::file_stream::PieceReader;
                if *read >= *size {
                    return Ok(None);
                }
                let want = (*size - *read).min(STAGE_CHUNK_MOST);
                let got = pieces.piece(*read, want).await?;
                // Its size is the first look's, or the piece was refused
                // ([`crate::files::FILE_CHANGED`]).
                if got.is_empty() || got.len() as u64 > want {
                    return Err("the machine answered another piece of the file: nothing was saved".into());
                }
                *read += got.len() as u64;
                Ok(Some(got))
            }
        }
    }
}

// ------------------------------------------------------------------ save

/// A save landed: where, how large, and its SHA-256.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Saved {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Where `thread` saves now and the file's lease there, worked out before
/// any byte of the source is read: the folder ([`Dest::of`]), `to` in it
/// ([`Dest::path`]), and the file's version said by its machine
/// ([`Writes::stat_as`]), which must let the thread write it.
pub(crate) async fn prepare(way: &WayIn, files: &Files, thread: &ThreadId, to: &str) -> Result<(Dest, WriteLease), String> {
    let dest = Dest::of(way, files, thread).await?;
    let path = dest.path(to)?;
    let writes = files.writes();
    let reply = writes.stat_as(&dest.node, &dest.authority, path).await.map_err(|err| err.message)?;
    let lease = writes.lease_as(dest.node.clone(), reply, thread, dest.authority.clone()).map_err(|err| err.message)?;
    Ok((dest, lease))
}

/// Why a save landed nothing.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SaveError {
    /// Refused, or failed on the way: in words.
    Failed(String),
    /// The bytes read were not those the record says they are
    /// (`expected_sha256`): nothing committed.
    Mismatch { expected: String },
}

impl From<String> for SaveError {
    fn from(why: String) -> SaveError {
        SaveError::Failed(why)
    }
}

impl From<&str> for SaveError {
    fn from(why: &str) -> SaveError {
        SaveError::Failed(why.to_owned())
    }
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Failed(why) => f.write_str(why),
            SaveError::Mismatch { expected } => write!(f, "the file read is not the one its record names (SHA-256 {expected}): nothing was saved"),
        }
    }
}

/// `source` saved under `lease` (from [`prepare`]): staged a chunk at a
/// time while its hash is worked out, that hash held to `expected_sha256`
/// where the record names one, and the thread's folder looked at again
/// ([`Dest::of`], the same machine and authority), both just before it is
/// committed; the stage dropped on any failure.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn save(way: &WayIn, files: &Files, thread: &ThreadId, dest: &Dest, lease: &WriteLease, source: &mut Source<'_>, expected_sha256: Option<&str>) -> Result<Saved, SaveError> {
    let writes = files.writes();
    let mut token: Option<String> = None;
    let done = staged_and_committed(way, files, thread, dest, lease, source, expected_sha256, &mut token).await;
    if done.is_err() {
        if let Some(token) = &token {
            writes.abort_stage(lease, token).await;
        }
    }
    done
}

/// [`save`]'s work, `token` the stage's once its first chunk is in (for
/// [`save`] to drop on any failure).
#[allow(clippy::too_many_arguments)]
async fn staged_and_committed(way: &WayIn, files: &Files, thread: &ThreadId, dest: &Dest, lease: &WriteLease, source: &mut Source<'_>, expected_sha256: Option<&str>, token: &mut Option<String>) -> Result<Saved, SaveError> {
    let writes = files.writes();
    let (bytes, sha256) = stage(&writes, lease, source, token).await?;
    let staged = token.clone().ok_or("nothing was staged")?;
    // Read a chunk at a time, never held whole: its hash, worked out as it
    // came, is the record's or nothing is committed.
    if let Some(expected) = expected_sha256 {
        if !sha256.eq_ignore_ascii_case(expected.trim()) {
            return Err(SaveError::Mismatch { expected: expected.trim().to_ascii_lowercase() });
        }
    }
    // Who may write what, looked at again: a thread archived, made a
    // reader, its sandbox gone or its folder taken back while the bytes
    // came saves nothing.
    if Dest::of(way, files, thread).await? != *dest {
        return Err("this thread's folder changed while the file came: nothing was saved".into());
    }
    let note = Some("saved into the thread's folder".to_owned());
    match writes.commit_as(&way.record, lease, &staged, Some(lease.version().clone()), note, dest.without_snapshot, dest.authority.clone()).await.map_err(|err| err.message)? {
        FileCommitOutcome::Committed { .. } => Ok(Saved { path: lease.path().to_owned(), bytes, sha256 }),
        FileCommitOutcome::Conflict { .. } => Err(format!("{} changed while the file came: nothing was saved; save it again", lease.path()).into()),
        // Dropped on its machine already; dropped again harmlessly.
        FileCommitOutcome::StaleLease { .. } => Err(format!("{} was saved by someone else meanwhile: nothing was saved; save it again", lease.path()).into()),
    }
}

/// Every chunk of `source` staged under `lease`, in order (each waited
/// for: a node takes each order on its own), the last naming the whole
/// file's SHA-256; `token` the stage's once the first is in. How many bytes,
/// and their hash.
pub(crate) async fn stage(writes: &Writes<'_>, lease: &WriteLease, source: &mut Source<'_>, token: &mut Option<String>) -> Result<(u64, String), String> {
    let mut hasher = Sha256::new();
    let mut offset = 0u64;
    let mut current = source.next().await?.unwrap_or_default();
    loop {
        let next = if current.is_empty() { None } else { source.next().await?.filter(|next| !next.is_empty()) };
        let last = next.is_none();
        if offset + current.len() as u64 > SAVE_FILE_MOST {
            return Err(too_large(offset + current.len() as u64));
        }
        hasher.update(&current);
        let sha = last.then(|| hex(&hasher.clone().finalize()));
        let reply = writes.stage_chunk(lease, token.as_deref(), offset, &current, last, sha.as_deref()).await.map_err(|err| err.message)?;
        offset = reply.received;
        *token = Some(reply.token);
        match next {
            Some(next) => current = next,
            None => return Ok((offset, sha.unwrap_or_default())),
        }
    }
}

// ----------------------------------------------------------------- tools

/// A file the hub keeps that `thread` may save or send: only one it may
/// send (as `attachment.file` holds it, refused in the same words as one not
/// kept), never one kept on another machine nor over [`SAVE_FILE_MOST`].
/// Where the hub keeps its uploads, and the file's own record there.
pub(crate) async fn kept_attachment(way: &WayIn, thread: &ThreadId, attachment: &AttachmentId) -> Result<(std::path::PathBuf, pill_proto::AttachmentMeta), String> {
    const NOT_KEPT: &str = "no file is kept under that id";
    let actor = Actor::Thread { thread: thread.clone() };
    crate::reads::held_from_thread(&way.record, &actor, "attachment.save", crate::reads::Held::Sealed).await?;
    let stores = way.stores.get().ok_or(NOT_KEPT)?;
    let uploads = stores.uploads.clone();
    let with = crate::registry::ReadWith { now: way.clock.now(), transcripts: None, past: None, places: None, way: Some(way), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    // Read by the thread itself: held as `attachment.file` holds it
    // (`by_thread`), never one carried into a project it does not see.
    crate::visual_render::shown_in(&with, &uploads, attachment, Some(thread), true, NOT_KEPT).await?;
    let (dir, id) = (uploads.clone(), attachment.clone());
    let meta = tokio::task::spawn_blocking(move || crate::attachments::recall(&dir, &id)).await.map_err(|err| err.to_string())?.ok_or(NOT_KEPT)?;
    if meta.runs_at.is_some() {
        return Err("that file is kept on another machine".into());
    }
    if meta.size > SAVE_FILE_MOST {
        return Err(too_large(meta.size));
    }
    Ok((uploads, meta))
}

/// `attachment_save`: a file the hub keeps ([`kept_attachment`]).
async fn attachment_save(way: &WayIn, thread: &ThreadId, asked: AttachmentSaveArgs) -> Result<Value, String> {
    let (uploads, meta) = kept_attachment(way, thread, &asked.attachment).await?;
    let files = way.files.get().ok_or("this hub saves no files yet")?;
    let (dest, lease) = prepare(way, files, thread, &asked.to).await?;
    let mut source = Source::kept(uploads, meta.path.clone()).await?;
    let saved = save(way, files, thread, &dest, &lease, &mut source, None).await.map_err(|err| err.to_string())?;
    Ok(json!({
        "attachment": asked.attachment,
        "name": meta.name,
        "media_type": meta.mime,
        "path": saved.path,
        "bytes": saved.bytes,
        "sha256": saved.sha256,
    }))
}

/// `files_save_from_node`: a file on a connected machine, or among the
/// hub's kept files (`node: "hub"`), read as `files.read_from_node` reads
/// it, its walls held again for every piece; never a file saved over
/// itself.
async fn files_save_from_node(way: &WayIn, thread: &ThreadId, asked: NodeSaveArgs) -> Result<Value, String> {
    let files = way.files.get().ok_or("this hub saves no files yet")?;
    let path = asked.path.trim().to_owned();
    if path.is_empty() {
        return Err("name the file to save: `path`".into());
    }
    let hub = files.names_hub(asked.node.as_deref());
    let (dest, lease) = prepare(way, files, thread, &asked.to).await?;
    let mut node = NodeSource::new(way, files, thread, asked.node.clone(), asked.place.clone(), path.clone());
    // Its first piece read before anything is staged: the machine that
    // answered and the path its piece named (as asked, never resolved), so
    // a file is never saved over itself by the same name.
    node.first().await?;
    let (source_node, named) = node.answered.clone().unwrap_or_default();
    if !hub && source_node == dest.node.as_str() && same_file_on(&way.record, &dest.node, &named, lease.path()).await {
        return Err(format!("{} is the file it would be saved from: nothing was saved", lease.path()));
    }
    let mut source = Source::Node(Box::new(node));
    let saved = save(way, files, thread, &dest, &lease, &mut source, None).await.map_err(|err| err.to_string())?;
    // The hub's own kept files are named as asked, never where it keeps them.
    let source_path = if hub { path } else { named };
    Ok(json!({
        "source_node": source_node,
        "source_path": source_path,
        "path": saved.path,
        "bytes": saved.bytes,
        "sha256": saved.sha256,
    }))
}

/// A picture a wiki keeps that `thread` may save or send: only one
/// `wiki.asset_read` answers it (its own project's, or one of a wiki it may
/// read; another's refused in the same words as none).
pub(crate) async fn wiki_picture(way: &WayIn, thread: &ThreadId, asset: String, project: Option<ProjectId>, contact: Option<ContactId>) -> Result<pill_proto::WikiAsset, String> {
    let actor = Actor::Thread { thread: thread.clone() };
    crate::reads::held_from_thread(&way.record, &actor, "wiki.asset_save", crate::reads::Held::Contacts).await?;
    let read = WikiAssetReadArgs { project, contact, asset, ..WikiAssetReadArgs::default() };
    let asset = way.record.read(move |store| store.wiki_asset(&actor, &read)).await.map_err(|err| err.to_string())?;
    if asset.size > SAVE_FILE_MOST {
        return Err(too_large(asset.size));
    }
    Ok(asset)
}

/// `asset`'s bytes, held to the hash the record names as they are read
/// ([`crate::wiki_assets::WikiAssets::get`]). Read whole, as its kind is
/// found from its bytes: once one of the few held whole at once may, `to`
/// save or to send it.
pub(crate) async fn wiki_picture_source(way: &WayIn, asset: &pill_proto::WikiAsset, to: WholeTo) -> Result<Source<'static>, String> {
    let deliverables = way.deliverables.get().ok_or("this hub saves no files yet")?;
    let held = deliverables.whole_save(to).await?;
    let (store, at) = (way.wiki_assets.clone(), asset.at.clone());
    let kept = tokio::task::spawn_blocking(move || store.get(&at)).await.map_err(|err| err.to_string())?;
    let kept = kept.filter(|kept| kept.media_type == asset.media_type).ok_or_else(|| crate::wiki::no_longer_kept(asset))?;
    Ok(Source::whole(kept.bytes, held))
}

/// `wiki_asset_save`: a picture a wiki keeps ([`wiki_picture`]), its bytes
/// held to the record's hash as they are read and again just before they are
/// committed.
async fn wiki_asset_save(way: &WayIn, thread: &ThreadId, asked: WikiAssetSaveArgs) -> Result<Value, String> {
    let WikiAssetSaveArgs { asset, to, project, contact } = asked;
    let asset = wiki_picture(way, thread, asset, project, contact).await?;
    let files = way.files.get().ok_or("this hub saves no files yet")?;
    let (dest, lease) = prepare(way, files, thread, &to).await?;
    let mut source = wiki_picture_source(way, &asset, WholeTo::Save).await?;
    let saved = save(way, files, thread, &dest, &lease, &mut source, Some(asset.sha256())).await.map_err(|err| err.to_string())?;
    Ok(json!({
        "asset": asset.id,
        "uri": asset.uri(),
        "filename": asset.filename,
        "media_type": asset.media_type,
        "path": saved.path,
        "bytes": saved.bytes,
        "sha256": saved.sha256,
    }))
}

/// Whether two paths name one file as written: the same, `file://` and a
/// trailing separator aside (neither resolved nor followed through a link).
fn same_file(a: &str, b: &str) -> bool {
    let norm = |p: &str| bare(p).trim_end_matches(['/', '\\']).to_owned();
    norm(a) == norm(b)
}

/// A path as named, `file://` aside.
fn bare(path: &str) -> &str {
    let path = path.trim();
    path.strip_prefix("file://").unwrap_or(path)
}

/// Whether two paths name one file on `node`: as written ([`same_file`]), or
/// with `~` written out as the home folder that machine said is its own
/// ([`pill_proto::same_folder`]). Never guessed: with none said, `~/a` is
/// not told to be `/Users/ana/a`, and a save of the one over the other goes
/// on, whole and what it replaces kept.
pub(crate) async fn same_file_on(record: &crate::record::Record, node: &NodeId, a: &str, b: &str) -> bool {
    if same_file(a, b) {
        return true;
    }
    let (a, b) = (bare(a), bare(b));
    if !a.starts_with('~') && !b.starts_with('~') {
        return false;
    }
    let id = node.clone();
    let home = record.read_fast(move |store| Ok(store.find::<pill_proto::Node>(id.as_str())?.and_then(|row| row.home))).await.ok().flatten();
    home.is_some_and(|home| pill_proto::same_folder(a, b, &home))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dest(folder: Option<&str>) -> Dest {
        let thread = ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        Dest { node: pill_proto::IdGen::new().id(1), authority: WriteAuthority::Scoped { roots: folder.into_iter().map(str::to_owned).collect(), thread: Some(thread) }, folder: folder.map(str::to_owned), without_snapshot: false }
    }

    /// `to` is a path in the folder: one not absolute is put in it (or,
    /// with no folder of its own beyond its machine's, left for its
    /// machine to put in the one it gave); a folder, `..`, `~`, a control
    /// character, an empty or overlong one, or one never saved is refused.
    #[test]
    fn a_save_path_is_held_to_the_threads_folder() {
        let at = dest(Some("/work/proj"));
        assert_eq!(at.path("out/a.png").unwrap(), "/work/proj/out/a.png");
        assert_eq!(at.path("./a.png").unwrap(), "/work/proj/a.png");
        assert_eq!(at.path("  /work/proj/b.bin ").unwrap(), "/work/proj/b.bin");
        assert_eq!(at.path("file://c.txt").unwrap(), "/work/proj/c.txt");
        assert_eq!(dest(None).path("a.png").unwrap(), "a.png", "its machine puts it in the folder it gave the thread");
        for bad in ["", "   ", "out/", "out\\", "../a", "a/../../b", "~/a", "file://~/a", "a\nb", "a\u{7}b", ".git/config"] {
            assert!(at.path(bad).is_err(), "{bad:?}");
        }
        assert!(at.path(&"a".repeat(PATH_CHARS_MOST + 1)).is_err());
    }

    #[test]
    fn the_same_file_is_told_apart_from_another() {
        assert!(same_file("/a/b.txt", "/a/b.txt") && same_file("file:///a/b.txt", " /a/b.txt"));
        assert!(!same_file("/a/b.txt", "/a/c.txt"));
        assert!(!same_file("~/b.txt", "/Users/ana/b.txt"), "`~` is told by a home alone (`same_file_on`)");
    }

    /// A kept file is read a chunk of at most 1 MiB at a time, and bytes
    /// read whole are cut the same way; an empty one gives nothing.
    #[tokio::test]
    async fn sources_give_chunks_of_at_most_a_stage_chunk() {
        let dir = std::env::temp_dir().join(format!("pill-save-source-{}", std::process::id()));
        let other = std::env::temp_dir().join(format!("pill-save-other-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let path = dir.join("kept.bin");
        let data: Vec<u8> = (0..(STAGE_CHUNK_MOST as usize * 2 + 77)).map(|n| (n % 251) as u8).collect();
        std::fs::write(&path, &data).unwrap();
        let mut kept = Source::kept(dir.clone(), path.to_string_lossy().into_owned()).await.unwrap();
        let mut got = Vec::new();
        let mut sizes = Vec::new();
        while let Some(chunk) = kept.next().await.unwrap() {
            sizes.push(chunk.len());
            got.extend(chunk);
        }
        assert_eq!(got, data);
        assert_eq!(sizes, vec![STAGE_CHUNK_MOST as usize, STAGE_CHUNK_MOST as usize, 77]);
        let saves = WholeSaves::new(1);
        let mut whole = Source::whole(data.clone(), saves.permit(WholeTo::Save).await.unwrap());
        let mut again = Vec::new();
        while let Some(chunk) = whole.next().await.unwrap() {
            assert!(chunk.len() as u64 <= STAGE_CHUNK_MOST);
            again.extend(chunk);
        }
        assert_eq!(again, data);
        drop(whole);
        assert!(Source::whole(Vec::new(), saves.permit(WholeTo::Save).await.unwrap()).next().await.unwrap().is_none());
        // Outside the uploads folder: refused as one not kept.
        assert!(Source::kept(other.clone(), path.to_string_lossy().into_owned()).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other);
    }

    /// At most so many saves hold a file whole at once: one more waits,
    /// reading nothing, until a source is dropped, whether its save was
    /// done (read to its end) or failed part way; a read that fails before
    /// its source is made gives its permit back at once.
    #[tokio::test]
    async fn saves_held_whole_wait_for_a_permit_and_give_it_back() {
        use futures_util::FutureExt;
        let saves = WholeSaves::new(2);
        let mut done = Source::whole(vec![1; 10], saves.permit(WholeTo::Save).await.unwrap());
        let mut failed = Source::whole(vec![2; (STAGE_CHUNK_MOST as usize) + 1], saves.permit(WholeTo::Save).await.unwrap());
        assert_eq!(saves.free(), 0);
        // A third waits, while both are held, for as long as they are.
        let mut third = Box::pin(saves.permit(WholeTo::Save));
        assert!((&mut third).now_or_never().is_none(), "a third is let in while two are held");
        tokio::task::yield_now().await;
        assert!((&mut third).now_or_never().is_none(), "a third is let in while two are held");
        // One read to its end: held until its source is dropped.
        while done.next().await.unwrap().is_some() {}
        assert!((&mut third).now_or_never().is_none(), "given back before its source is dropped");
        drop(done);
        let third = third.now_or_never().expect("let in once one is given back").unwrap();
        // One failed part way (its first chunk staged, the rest never
        // read): given back when its save drops it.
        assert!(failed.next().await.unwrap().is_some());
        let mut fourth = Box::pin(saves.permit(WholeTo::Save));
        assert!((&mut fourth).now_or_never().is_none());
        drop(failed);
        let fourth = fourth.now_or_never().expect("let in once a failed one is dropped").unwrap();
        drop((third, fourth));
        assert_eq!(saves.free(), 2, "every permit given back");
        // A read that fails once its permit is taken: given back at once.
        let read = |saves: WholeSaves, fails: bool| async move {
            let held = saves.permit(WholeTo::Save).await?;
            let bytes: Result<Vec<u8>, String> = if fails { Err("its bytes could not be read".into()) } else { Ok(vec![3; 10]) };
            Ok::<_, String>(Source::whole(bytes?, held))
        };
        assert!(read(saves.clone(), true).await.is_err());
        assert_eq!(saves.free(), 2, "a failed read holds none");
        let held = read(saves.clone(), false).await.unwrap();
        assert_eq!(saves.free(), 1);
        drop(held);
        assert_eq!(saves.free(), 2);
    }

    /// A save that no permit comes free for is told to try again once
    /// [`WHOLE_SAVE_WAIT`] is over, never left waiting; it holds no place
    /// in the line after, so the next one is let in as soon as one is free.
    #[tokio::test(start_paused = true)]
    async fn a_save_held_whole_waits_for_its_permit_only_so_long() {
        let saves = WholeSaves::new(WHOLE_SAVES_MOST);
        let mut held = Vec::new();
        for _ in 0..WHOLE_SAVES_MOST {
            held.push(saves.permit(WholeTo::Save).await.unwrap());
        }
        let began = tokio::time::Instant::now();
        let why = saves.permit(WholeTo::Save).await.err().expect("let in while every permit is held");
        assert_eq!(began.elapsed(), WHOLE_SAVE_WAIT);
        assert!(why.contains("busy") && why.contains("this save ") && why.contains("nothing was saved") && why.contains("Try again") && why.len() <= 160, "{why}");
        // A send is told of itself, never of a save.
        let why = saves.permit(WholeTo::Send).await.err().expect("let in while every permit is held");
        assert!(why.contains("busy") && why.contains("this send ") && why.contains("nothing was sent") && !why.contains("was saved") && why.contains("Try again") && why.len() <= 160, "{why}");
        // One given back before its time is up lets a waiting one in.
        let began = tokio::time::Instant::now();
        let last = held.pop();
        let (let_in, ()) = tokio::join!(saves.permit(WholeTo::Save), async {
            tokio::time::sleep(WHOLE_SAVE_WAIT / 2).await;
            drop(last);
        });
        assert!(let_in.is_ok());
        assert_eq!(began.elapsed(), WHOLE_SAVE_WAIT / 2);
        drop((let_in, held));
        assert_eq!(saves.free(), WHOLE_SAVES_MOST, "every permit given back");
    }
}
