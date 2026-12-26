//! A node's blocked OS permissions, put to the owner as an Inbox ask
//! ([`pill_proto::wire::NodeFrame::PermissionBlocked`]).
//!
//! A headless Mac whose node waits on a macOS privacy prompt (a folder
//! under `/Volumes` it may not read yet, a computer-use grant an update
//! dropped) has nobody at its screen to answer it. The node says so, and
//! the hub asks the owner: one open ask for each machine and issue
//! ([`OsPermissionAlert::key`]), however often the node says it again (a
//! reconnect, a retry, another folder on the same disk), and withdrawn as
//! soon as the node says the same issue is resolved.
//!
//! The ask is the hub's own, on no thread, addressed to the workspace's
//! owner. Where every permission it names is one computer use knows and
//! computer use is on for the machine, it is a `computer_use` part: the
//! owner gets the one-click setup card, and the machine's own report
//! answers it by itself once it is ready. Anything else (a folder's access,
//! removable volumes) is an `approve` part that says, in plain words, what
//! to allow and where.
//!
//! What is open is found by a part id made from the machine and the key
//! ([`part_id`]), so an ask raised before the hub last started is found
//! again in the record, never raised twice. Alerts are taken one at a time,
//! in the order they came ([`start`]): a quick "blocked" then "resolved"
//! never lands the other way round.

use std::collections::HashMap;

use pill_proto::ask::{Ask, AskState, Brief, NewPart, PartSpec};
use pill_proto::command::{AskRaise, AskWithdraw};
use pill_proto::wire::OsPermissionAlert;
use pill_proto::{Actor, AskId, Command, MemberId, MemberRole, NodeId, Output};
use tokio::sync::mpsc;

use crate::record::Record;

/// The app macOS asks about, where the node does not say.
const HOST_APP: &str = "Pill Node";

/// The folders an ask names by path, at most; the rest are counted.
const PATHS_SHOWN: usize = 3;

/// The most characters of the node's own reason an ask carries.
const REASON_MOST: usize = 600;

/// The most asks raised for one machine at once: past it an alert is said
/// in the log alone (a node gone wrong never fills the owner's Inbox).
pub const ASKS_PER_NODE_MOST: usize = 16;

/// What taking one alert did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    /// A new ask was raised.
    Raised(AskId),
    /// The ask for it is open already: nothing new.
    Open(AskId),
    /// The ask raised for it in this run was answered or dismissed: it is
    /// not raised again until the node says the issue is resolved.
    Settled(AskId),
    /// The node said it is resolved: these open asks were withdrawn.
    Withdrawn(Vec<AskId>),
    /// Nothing to do: resolved with nothing open, or no key.
    Nothing,
    /// The record refused, or could not be read.
    Failed(String),
}

/// The asks of one hub, raised and withdrawn one alert at a time.
pub struct Asker {
    record: Record,
    /// The ask raised for each machine and key in this run.
    raised: HashMap<(NodeId, String), AskId>,
    /// Commands sent, for their ids.
    sent: u64,
}

/// Starts the one task that takes every node's alerts, in order; what it
/// is sent on.
pub fn start(record: Record) -> mpsc::UnboundedSender<(NodeId, OsPermissionAlert)> {
    let (tx, mut rx) = mpsc::unbounded_channel::<(NodeId, OsPermissionAlert)>();
    tokio::spawn(async move {
        let mut asker = Asker::new(record);
        while let Some((node, alert)) = rx.recv().await {
            if let Taken::Failed(why) = asker.take(&node, &alert).await {
                eprintln!("pill-hub: what node {node} said of an OS permission ({}) was not put to the owner: {why}", alert.key);
            }
        }
    });
    tx
}

impl Asker {
    pub fn new(record: Record) -> Asker {
        Asker { record, raised: HashMap::new(), sent: 0 }
    }

    /// Takes one alert of `node`'s: raises its ask when blocked and none is
    /// open, or withdraws what is open when resolved.
    pub async fn take(&mut self, node: &NodeId, alert: &OsPermissionAlert) -> Taken {
        let key = alert.key.trim();
        if key.is_empty() {
            return Taken::Nothing;
        }
        let part = part_id(node, key);
        let slot = (node.clone(), key.to_owned());
        if !alert.active {
            return self.resolved(slot, &part).await;
        }
        // Raised in this run: open, or settled by the owner. Either way not
        // raised again until the node says it is resolved.
        if let Some(ask) = self.raised.get(&slot).cloned() {
            let id = ask.clone();
            match self.record.read(move |store| store.find::<Ask>(id.as_str())).await {
                Ok(Some(row)) if row.state == AskState::Open => return Taken::Open(ask),
                Ok(Some(_)) => return Taken::Settled(ask),
                Ok(None) => {
                    self.raised.remove(&slot);
                }
                Err(err) => return Taken::Failed(err.to_string()),
            }
        }
        // Raised before the hub last started, and still open.
        match self.open_asks(&part).await {
            Ok(open) => {
                if let Some(ask) = open.into_iter().next() {
                    self.raised.insert(slot, ask.clone());
                    return Taken::Open(ask);
                }
            }
            Err(why) => return Taken::Failed(why),
        }
        let looked = {
            let node = node.clone();
            self.record
                .read(move |store| {
                    let row = store.find::<pill_proto::Node>(node.as_str())?;
                    let owner = store
                        .all::<pill_proto::Member>()?
                        .into_iter()
                        .filter(|member| member.role == MemberRole::Owner && !member.revoked)
                        .map(|member| member.id)
                        .min_by(|a, b| a.as_str().cmp(b.as_str()));
                    Ok((row, owner))
                })
                .await
        };
        let (row, owner) = match looked {
            Ok(found) => found,
            Err(err) => return Taken::Failed(err.to_string()),
        };
        let Some(row) = row.filter(|row| !row.revoked) else {
            return Taken::Failed("the machine is not paired, or is revoked".to_owned());
        };
        // Computer use there is ready with all it names already (granted
        // before the hub started again, or since the node said it): no ask.
        if asks_computer_use(row.cua.enabled, &alert.permissions) && cua_ready(row.revoked, &row.cua, row.computer_use.as_ref(), &alert.permissions) {
            return Taken::Nothing;
        }
        if self.raised.keys().filter(|(on, _)| on == node).count() >= ASKS_PER_NODE_MOST {
            return Taken::Failed(format!("{ASKS_PER_NODE_MOST} asks are open for this machine already: this one is not raised"));
        }
        let raise = raise_of(node, &row.name, row.cua.enabled, owner.as_ref(), alert);
        self.sent += 1;
        let id = format!("os-permission:{part}:{}:{}", self.sent, crate::files::process_nonce());
        match self.record.hub(id, Command::AskRaise(raise)).await.map(|applied| applied.output) {
            Ok(Output::Raised { ask }) => {
                self.raised.insert(slot, ask.id.clone());
                Taken::Raised(ask.id)
            }
            Ok(other) => Taken::Failed(format!("the record answered {other:?}")),
            Err(err) => Taken::Failed(err.to_string()),
        }
    }

    /// The node says it is resolved: every open ask for it is withdrawn.
    async fn resolved(&mut self, slot: (NodeId, String), part: &str) -> Taken {
        let mut open = match self.open_asks(part).await {
            Ok(open) => open,
            Err(why) => return Taken::Failed(why),
        };
        if let Some(ask) = self.raised.remove(&slot) {
            let id = ask.clone();
            if !open.contains(&ask) && matches!(self.record.read(move |store| store.find::<Ask>(id.as_str())).await, Ok(Some(row)) if row.state == AskState::Open) {
                open.push(ask);
            }
        }
        if open.is_empty() {
            return Taken::Nothing;
        }
        let mut withdrawn = Vec::new();
        for ask in open {
            let note = "The machine says it has this permission now: nothing more to do.".to_owned();
            match self.record.hub(format!("os-permission-withdraw:{ask}"), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note })).await {
                Ok(_) => withdrawn.push(ask),
                // Answered or withdrawn meanwhile: nothing left open.
                Err(err) if err.to_string().contains("the ask is") => {}
                Err(err) => return Taken::Failed(err.to_string()),
            }
        }
        if withdrawn.is_empty() {
            Taken::Nothing
        } else {
            Taken::Withdrawn(withdrawn)
        }
    }

    /// The open asks the hub raised on no thread with a part `part`.
    async fn open_asks(&self, part: &str) -> Result<Vec<AskId>, String> {
        let part = part.to_owned();
        self.record
            .read(move |store| {
                Ok(store
                    .all::<Ask>()?
                    .into_iter()
                    .filter(|ask| ask.state == AskState::Open && ask.thread.is_none() && matches!(ask.raised.by, Actor::Hub) && ask.parts.iter().any(|p| p.id == part))
                    .map(|ask| ask.id)
                    .collect())
            })
            .await
            .map_err(|err| err.to_string())
    }
}

/// The id of the part an ask for `key` on `node` carries: the same for
/// the same machine and issue, whenever it is raised, so an open one is
/// found again by it. Short, whatever the key (a long path) is.
pub fn part_id(node: &NodeId, key: &str) -> String {
    // FNV-1a, 64 bits: stable across runs and builds, unlike std's hasher.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in node.as_str().bytes().chain(std::iter::once(b'\n')).chain(key.trim().bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("os-permission-{hash:016x}")
}

/// Whether the ask is a `computer_use` part: computer use is on for the
/// machine, and every permission named is one it knows.
pub fn asks_computer_use(cua_enabled: bool, permissions: &[String]) -> bool {
    cua_enabled && !permissions.is_empty() && permissions.iter().all(|name| pill_proto::cua::permission::known(name.trim()))
}

/// Whether computer use on a machine is ready with every permission in
/// `permissions`: on, not revoked, its driver available with no error,
/// every required permission granted and none waiting for a restart, and
/// each one named usable (as the record's `computer_use_ready` reads it,
/// a permission the machine does not report counting as not ready).
pub fn cua_ready(revoked: bool, settings: &pill_proto::cua::ComputerUseSettings, status: Option<&pill_proto::cua::ComputerUseStatus>, permissions: &[String]) -> bool {
    if revoked || !settings.enabled {
        return false;
    }
    let Some(status) = status else { return false };
    if !status.available || status.last_error.is_some() {
        return false;
    }
    let reported = &status.permissions;
    if !reported.all_required_granted() || reported.restart_required() {
        return false;
    }
    permissions.iter().all(|name| reported.get(name.trim()).is_some_and(|item| item.state.usable()))
}

/// A permission's name as System Settings says it.
fn permission_words(name: &str) -> String {
    match name.trim() {
        "accessibility" => "Accessibility".to_owned(),
        "screen_recording" => "Screen Recording".to_owned(),
        "automation" => "Automation".to_owned(),
        "full_disk_access" => "Full Disk Access".to_owned(),
        "removable_volumes" => "Removable Volumes".to_owned(),
        "folder_access" => "Files and Folders".to_owned(),
        other => other.replace('_', " "),
    }
}

/// Names joined in words: `A`, `A and B`, `A, B and C`.
fn joined(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The paths an ask names: the first few, and how many more.
fn paths_shown(paths: &[String]) -> String {
    let shown: Vec<String> = paths.iter().take(PATHS_SHOWN).cloned().collect();
    let more = paths.len().saturating_sub(PATHS_SHOWN);
    if more == 0 {
        joined(&shown)
    } else {
        format!("{} and {more} more", shown.join(", "))
    }
}

/// Text held to `most` characters, cut with an ellipsis.
fn clipped(text: &str, most: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(most.saturating_sub(1)).collect();
    cut.push('\u{2026}');
    cut
}

/// The ask for one alert of `node`'s (named `machine`), to `owner`.
pub fn raise_of(node: &NodeId, machine: &str, cua_enabled: bool, owner: Option<&MemberId>, alert: &OsPermissionAlert) -> AskRaise {
    let app = alert.host_app.as_deref().map(str::trim).filter(|app| !app.is_empty()).unwrap_or(HOST_APP);
    let machine = if machine.trim().is_empty() { "this machine" } else { machine.trim() };
    let words: Vec<String> = alert.permissions.iter().map(|name| permission_words(name)).collect();
    let paths: Vec<String> = alert.paths.iter().map(|path| path.trim().to_owned()).filter(|path| !path.is_empty()).collect();
    let again = if alert.post_update { " again" } else { "" };
    let reason = clipped(&alert.reason, REASON_MOST);
    let mut context = String::new();
    if alert.post_update {
        context.push_str(&format!("{app} on {machine} updated itself, and macOS now holds back something it needs. "));
    }
    let part = if asks_computer_use(cua_enabled, &alert.permissions) {
        context.push_str(&format!(
            "{app} on {machine} lacks {} in macOS, so computer use there cannot work. Nobody may be at that Mac's screen to allow it. Grant it there (System Settings \u{203a} Privacy & Security \u{203a} {}), turn {app} on, and this closes by itself once the machine says it is ready.",
            joined(&words),
            joined(&words),
        ));
        PartSpec::ComputerUse {
            node: Some(node.clone()),
            what: clipped(&format!("Let {app} use {}{again} on {machine}", joined(&words)), pill_proto::ask::CUA_WHAT_MOST),
            permissions: alert.permissions.iter().map(|name| name.trim().to_owned()).take(pill_proto::ask::CUA_PERMISSIONS_MOST).collect(),
        }
    } else {
        let what = if paths.is_empty() { joined(&words) } else { paths_shown(&paths) };
        let what = if what.is_empty() { "the folders it works in".to_owned() } else { what };
        let waiting = if alert.waiting { "A macOS prompt asking whether it may is likely open on that Mac, and nobody may be there to answer it. " } else { "" };
        context.push_str(&format!(
            "{app} on {machine} cannot read {what}: macOS keeps it out until someone allows it on that Mac. {waiting}Until then its threads, sessions and tools that use those folders wait. This closes by itself once the machine can read them; answer yes once you have allowed it."
        ));
        PartSpec::Approve {
            action: clipped(&format!("Allow {app} to read {what}"), 200),
            does: format!(
                "On {machine}: click Allow on the macOS prompt if one is open; else open System Settings \u{203a} Privacy & Security \u{203a} Files and Folders and turn {app} on for these folders (for a disk under /Volumes: Removable Volumes or Network Volumes), or give {app} Full Disk Access there."
            ),
            place: format!("System Settings on {machine}"),
            undo: format!("Turn {app} off there again"),
        }
    };
    if !reason.is_empty() {
        context.push_str(&format!(" The machine says: {reason}"));
    }
    let title = match (&part, paths.is_empty()) {
        (PartSpec::ComputerUse { .. }, _) | (_, true) => format!("{app} on {machine} needs {}{again}", if words.is_empty() { "a macOS permission".to_owned() } else { joined(&words) }),
        (_, false) => format!("Allow {app} to read {} on {machine}", paths_shown(&paths)),
    };
    AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: None,
        // The owner's alone: only they can allow it on the machine.
        to: owner.cloned(),
        title: clipped(&title, 200),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![NewPart { id: Some(part_id(node, &alert.key)), spec: part, required: true, recommended: None, on: None, blocks: Vec::new(), when: None }],
        together: false,
        brief: Brief { context: clipped(&context, pill_proto::ask::BRIEF_CONTEXT_MOST), ..Brief::default() },
        blocks: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::command::NodePair;
    use pill_proto::Envelope;
    use std::sync::Arc;

    fn node() -> NodeId {
        NodeId::parse("nod_01JD0000000000000000000001").unwrap()
    }

    fn alert(key: &str, active: bool, permissions: &[&str], paths: &[&str]) -> OsPermissionAlert {
        OsPermissionAlert {
            key: key.into(),
            active,
            waiting: true,
            post_update: false,
            permissions: permissions.iter().map(|p| (*p).to_owned()).collect(),
            paths: paths.iter().map(|p| (*p).to_owned()).collect(),
            host_app: Some("Pill Node".into()),
            reason: "reading the folder waits on this machine".into(),
            at: 1,
        }
    }

    /// The same machine and key give the same part id; another of either
    /// gives another; a key's spaces count for nothing.
    #[test]
    fn a_part_id_is_the_machine_and_key_and_short() {
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        let id = part_id(&node(), "folder:/Volumes/External");
        assert_eq!(id, part_id(&node(), " folder:/Volumes/External "));
        assert_ne!(id, part_id(&other, "folder:/Volumes/External"));
        assert_ne!(id, part_id(&node(), "folder:/Volumes/Other"));
        assert!(id.starts_with("os-permission-") && id.len() == "os-permission-".len() + 16, "{id}");
    }

    /// Computer use's own permissions, with it on, are a `computer_use`
    /// part on the machine; with it off, or a folder's access among them,
    /// an `approve` part naming the folders and where to allow them.
    #[test]
    fn computer_use_permissions_ask_with_its_card_and_folders_in_words() {
        let owner = MemberId::parse("mem_01JD0000000000000000000001").unwrap();
        let cua = raise_of(&node(), "MacBook Pro", true, Some(&owner), &OsPermissionAlert { post_update: true, ..alert("post_update_cua", true, &["accessibility", "screen_recording"], &[]) });
        assert_eq!((cua.thread.as_ref(), cua.to.as_ref(), cua.parts.len()), (None, Some(&owner), 1));
        assert_eq!(cua.parts[0].id.as_deref(), Some(part_id(&node(), "post_update_cua").as_str()));
        let PartSpec::ComputerUse { node: Some(on), what, permissions } = &cua.parts[0].spec else { panic!("{:?}", cua.parts[0].spec) };
        assert_eq!((on, permissions.as_slice()), (&node(), ["accessibility".to_owned(), "screen_recording".to_owned()].as_slice()));
        assert!(what.contains("Accessibility and Screen Recording again on MacBook Pro"), "{what}");
        assert!(cua.title.contains("MacBook Pro") && cua.title.ends_with("again"), "{}", cua.title);
        assert!(pill_proto::ask::check_parts(&cua.parts).is_empty(), "{:?}", pill_proto::ask::check_parts(&cua.parts));

        let off = raise_of(&node(), "MacBook Pro", false, Some(&owner), &alert("cua:accessibility", true, &["accessibility"], &[]));
        assert!(matches!(off.parts[0].spec, PartSpec::Approve { .. }), "computer use off: no card that never answers itself");

        let folder = raise_of(&node(), "MacBook Pro", true, Some(&owner), &alert("folder:/Volumes/External", true, &["removable_volumes", "folder_access"], &["/Volumes/External/pill"]));
        let PartSpec::Approve { action, does, place, undo } = &folder.parts[0].spec else { panic!("{:?}", folder.parts[0].spec) };
        assert_eq!(action, "Allow Pill Node to read /Volumes/External/pill");
        assert!(does.contains("Files and Folders") && does.contains("Removable Volumes") && does.contains("Full Disk Access"), "{does}");
        assert_eq!((place.as_str(), undo.as_str()), ("System Settings on MacBook Pro", "Turn Pill Node off there again"));
        assert_eq!(folder.title, "Allow Pill Node to read /Volumes/External/pill on MacBook Pro");
        assert!(folder.brief.context.contains("macOS prompt") && folder.brief.context.contains("reading the folder waits"), "{}", folder.brief.context);
        assert!(pill_proto::ask::check_parts(&folder.parts).is_empty());
        assert!(folder.brief.check().is_ok());

        // A node inside Pill.app is Pill in every line, as macOS lists it.
        let in_pill = OsPermissionAlert { host_app: Some("Pill".into()), ..alert("folder:/Volumes/External", true, &["removable_volumes"], &["/Volumes/External/pill"]) };
        let pill = raise_of(&node(), "MacBook Pro", true, Some(&owner), &in_pill);
        let PartSpec::Approve { action, does, undo, .. } = &pill.parts[0].spec else { panic!("{:?}", pill.parts[0].spec) };
        assert_eq!((action.as_str(), undo.as_str()), ("Allow Pill to read /Volumes/External/pill", "Turn Pill off there again"));
        assert_eq!(pill.title, "Allow Pill to read /Volumes/External/pill on MacBook Pro");
        assert!(does.contains("turn Pill on for these folders") && pill.brief.context.starts_with("Pill on MacBook Pro cannot read "), "{does} / {}", pill.brief.context);
        assert!(!format!("{pill:?}").contains("Pill Node"), "{pill:?}");
        let lost = OsPermissionAlert { host_app: Some("Pill".into()), post_update: true, ..alert("post_update_cua", true, &["accessibility"], &[]) };
        let pill = raise_of(&node(), "MacBook Pro", true, Some(&owner), &lost);
        let PartSpec::ComputerUse { what, .. } = &pill.parts[0].spec else { panic!("{:?}", pill.parts[0].spec) };
        assert_eq!(what, "Let Pill use Accessibility again on MacBook Pro");
        assert_eq!(pill.title, "Pill on MacBook Pro needs Accessibility again");
        assert!(pill.brief.context.contains("turn Pill on") && !format!("{pill:?}").contains("Pill Node"), "{pill:?}");

        let many = raise_of(&node(), "MacBook Pro", false, None, &alert("folder:/Volumes/X", true, &["folder_access"], &["/a", "/b", "/c", "/d", "/e"]));
        assert_eq!(many.title, "Allow Pill Node to read /a, /b, /c and 2 more on MacBook Pro");
    }

    /// Computer use ready with what an alert names: no ask; anything short
    /// of it (off, an error, a permission denied or not reported): one.
    #[test]
    fn computer_use_ready_already_asks_nothing() {
        use pill_proto::cua::{ComputerUseSettings, ComputerUseStatus, CuaPermission, CuaPermissionState, CuaPermissions};
        let required = |name: &str, state| CuaPermission { required: true, ..CuaPermission::new(name, state) };
        let status = |items| ComputerUseStatus { available: true, permissions: CuaPermissions { items, checked_at: Some(1), ..CuaPermissions::default() }, ..ComputerUseStatus::default() };
        let on = ComputerUseSettings { enabled: true, ..ComputerUseSettings::default() };
        let names = vec!["accessibility".to_owned()];
        let granted = status(vec![required("accessibility", CuaPermissionState::Granted), required("screen_recording", CuaPermissionState::Granted)]);
        assert!(cua_ready(false, &on, Some(&granted), &names));
        assert!(!cua_ready(true, &on, Some(&granted), &names), "revoked");
        assert!(!cua_ready(false, &ComputerUseSettings { enabled: false, ..on }, Some(&granted), &names), "off");
        assert!(!cua_ready(false, &on, None, &names), "never reported");
        assert!(!cua_ready(false, &on, Some(&ComputerUseStatus { last_error: Some("x".into()), ..granted.clone() }), &names));
        let denied = status(vec![required("accessibility", CuaPermissionState::Denied)]);
        assert!(!cua_ready(false, &on, Some(&denied), &names));
        assert!(!cua_ready(false, &on, Some(&granted), &["automation".to_owned()]), "not reported");
    }

    /// A real record: an alert raises one ask, the same alert again (and
    /// again after the hub starts over) raises none, and the node saying it
    /// is resolved withdraws it; blocked once more, a new one is raised.
    /// With computer use on, the ask is a `computer_use` card on the
    /// machine; a folder's, an `approve` part.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_alert_raises_one_ask_and_its_resolution_withdraws_it() {
        let dir = std::env::temp_dir().join(format!("pill-hub-os-permission-asks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let pair = NodePair { id: None, name: "MacBook Pro".into(), public_key: crate::keys::digest("os-permission-asks") };
        let mac = match hub.record.apply(Envelope::new("pair", Actor::Member { member: owner.clone() }, Command::NodePair(pair))).await.unwrap().output {
            Output::Created { row } => NodeId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        let row_of = |ask: AskId| {
            let record = hub.record.clone();
            async move { record.read(move |store| store.find::<Ask>(ask.as_str())).await.unwrap().unwrap() }
        };

        let mut asker = Asker::new(hub.record.clone());
        let folder = alert("folder:/Volumes/External", true, &["removable_volumes", "folder_access"], &["/Volumes/External/pill"]);
        let Taken::Raised(first) = asker.take(&mac, &folder).await else { panic!("raised") };
        let row = row_of(first.clone()).await;
        assert_eq!((row.state, row.thread.as_ref(), row.to.as_ref()), (AskState::Open, None, Some(&owner)));
        assert!(matches!(row.parts[0].spec, PartSpec::Approve { .. }));
        assert_eq!(row.title, "Allow Pill Node to read /Volumes/External/pill on MacBook Pro");
        // Said again, another folder of the same disk under the same key, or
        // after the hub starts over (nothing in memory): the same ask.
        assert_eq!(asker.take(&mac, &folder).await, Taken::Open(first.clone()));
        let mut fresh = Asker::new(hub.record.clone());
        assert_eq!(fresh.take(&mac, &OsPermissionAlert { paths: vec!["/Volumes/External/other".into()], ..folder.clone() }).await, Taken::Open(first.clone()));
        // Resolved: withdrawn, once.
        let resolved = OsPermissionAlert { active: false, ..folder.clone() };
        assert_eq!(asker.take(&mac, &resolved).await, Taken::Withdrawn(vec![first.clone()]));
        assert_eq!(row_of(first.clone()).await.state, AskState::Withdrawn);
        assert_eq!(fresh.take(&mac, &resolved).await, Taken::Nothing);
        // Blocked again: a new ask.
        let Taken::Raised(second) = asker.take(&mac, &folder).await else { panic!("raised again") };
        assert_ne!(second, first);

        // Computer use on (as a machine is paired): its own permissions are
        // its card on the machine.
        let cua = OsPermissionAlert { post_update: true, ..alert("post_update_cua", true, &["accessibility"], &[]) };
        let Taken::Raised(card) = asker.take(&mac, &cua).await else { panic!("raised") };
        let row = row_of(card.clone()).await;
        assert!(matches!(&row.parts[0].spec, PartSpec::ComputerUse { node: Some(on), .. } if on == &mac), "{:?}", row.parts[0].spec);
        assert_eq!(asker.take(&mac, &OsPermissionAlert { active: false, ..cua }).await, Taken::Withdrawn(vec![card]));
        // No key, nothing.
        assert_eq!(asker.take(&mac, &alert(" ", true, &[], &[])).await, Taken::Nothing);
        // Past the most open for one machine, none more is raised.
        let mut full = Asker::new(hub.record.clone());
        for n in 0..ASKS_PER_NODE_MOST {
            full.raised.insert((mac.clone(), format!("folder:/Volumes/D{n}")), second.clone());
        }
        assert!(matches!(full.take(&mac, &alert("folder:/Volumes/More", true, &["folder_access"], &["/Volumes/More"])).await, Taken::Failed(_)));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
