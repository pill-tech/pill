//! What a node is sent for each harness.
//!
//! The record says it, in its `harness` rows: for each harness, values for
//! its environment, files to write in the harness's own folder, and the
//! names of models. The hub adds what is the same for every harness: the one
//! address for model requests and the set times.
//!
//! Two things are filled in where a value asks for them. The address
//! (`{address}`) is the hub's own, and goes with the settings. The thread's
//! token (`{token}`) goes with each turn and never with the settings: the
//! node puts it into the one process that runs that thread.
//!
//! The same settings go to every node, and again whenever a harness's row
//! changes. Their id is made from what they hold and from the change that
//! made them ([`NodeSettings`]): a node sent the same ones twice, with
//! nothing changed between, writes them once, and settings changed back to
//! ones a node took before (`A → B → A`) come under an id it never noted
//! done, so a node that passes over an id it did once still takes them.
//!
//! A node takes whichever settings reach it last, so the ones it is sent are
//! read and put in its queue as one step ([`NodeSettings::send_as`]): the
//! only way to send them, whoever does. So are the orders to install a
//! harness ([`NodeSettings::send_orders`]), and one for a version the row
//! changed to comes under an id of its own, as settings do.
//!
//! [`table_of`] is the one place that reads a harness's row. Until the row
//! holds its settings in the shape a node is sent them, it is a flat list of
//! names and values, read by the name's first part:
//!
//! - `env.NAME`: a variable `NAME` for the harness's process;
//! - `file.PATH`: a file at `PATH`, with the value as its body;
//! - `models.NAME`: the name of a model, under the name the settings use
//!   for it (`default` is the model of a thread that names none);
//! - `model_in_run`: `true` gives the thread's model to the engine with
//!   each run as well; `model_in_run_as`, how it is named there
//!   (`pill/{model}`).
//! - `sessions`, `setup`, `tools`: JSON objects, read as they are: where
//!   the harness keeps its sessions, how it is installed, and where it
//!   reads MCP servers and skills.
//! - `background_compaction`: `true` or `false`, whether the harness
//!   compacts its context in the background. Unset, its default: on for a
//!   harness that can ([`pill_proto::wire::supports_background_compaction`]).
//! - `code_mode`: `true` or `false`, whether the harness runs its native
//!   Code Mode (a script that calls its tools). Unset, its default: on for
//!   a harness that has it ([`pill_proto::wire::supports_code_mode`]).
//!
//! A name of any other shape is not sent.
//!
//! A harness's row also says which harnesses a node should have. A node
//! says which harnesses it knows and whether each is installed; one the
//! record names that a node knows and has not installed is ordered
//! installed ([`NodeSettings::send_orders`]), from where its row says it
//! comes.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

use pill_proto::wire::{Carries, HarnessOrder, HarnessSettings, HubFrame, Settings, SettingsFile};
use pill_proto::{Account, Harness, McpServer, Model, Node, NodeId, NodeSkill, Place, Project, ProjectState};
use sha2::{Digest, Sha256};

use crate::outbox::Outbox;

/// What every harness's settings share.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Base {
    /// The one address for model requests, as a node reaches it.
    pub address: Option<String>,
    /// How long an idle thread keeps its processes.
    pub idle_ms: Option<u64>,
    /// How long a running turn may show nothing new before it is reported.
    pub quiet_after_ms: Option<u64>,
    /// How long a node waits to hear whether a helper may start.
    pub helper_wait_ms: Option<u64>,
    /// How long a node waits for the answer to a call of one of the hub's
    /// tools.
    pub tool_wait_ms: Option<u64>,
}

/// One harness's table, from its row.
pub fn table_of(harness: &Harness) -> HarnessSettings {
    let mut table = HarnessSettings { harness: harness.name.clone(), ..HarnessSettings::default() };
    for (name, value) in &harness.settings {
        if let Some(variable) = name.strip_prefix("env.") {
            table.env.insert(variable.to_owned(), value.clone());
        } else if let Some(path) = name.strip_prefix("file.") {
            table.files.push(SettingsFile { path: path.to_owned(), body: value.clone() });
        } else if let Some(model) = name.strip_prefix("models.") {
            table.models.insert(model.to_owned(), value.clone());
        } else if name == "model_in_run" {
            table.model_in_run = value.trim() == "true";
        } else if name == "model_in_run_as" {
            table.model_in_run_as = Some(value.clone()).filter(|value| !value.trim().is_empty());
        } else if name == "sessions" {
            // Where the harness keeps its sessions and how one is read, as
            // a JSON object. One that cannot be read is left out.
            table.sessions = serde_json::from_str(value).ok();
        } else if name == "setup" {
            // How the harness is found on a machine and installed, as a
            // JSON object. One that cannot be read is left out.
            table.setup = serde_json::from_str(value).ok();
        } else if name == "tools" {
            // Where the harness reads MCP servers and skills, as a JSON
            // object. One that cannot be read is left out.
            table.tools = serde_json::from_str(value).ok();
        } else if name == "home" {
            // The harness's own folder inside the node's, as a JSON object.
            // One that cannot be read is left out.
            table.home = serde_json::from_str(value).ok();
        } else if name == "account" {
            // How its settings differ on its own account, as a JSON
            // object. One that cannot be read is left out.
            table.account = serde_json::from_str(value).ok();
        } else if name == "background_compaction" {
            // The member's word on compacting in the background: `true` or
            // `false`. Anything else is no word, and the harness's default
            // stands (on, where it can).
            table.background_compaction = match value.trim() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            };
        } else if name == "code_mode" {
            // The member's word on Code Mode: `true` or `false`. Anything
            // else is no word, and the harness's default stands (on, where
            // it has it).
            table.code_mode = match value.trim() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            };
        }
    }
    table
}

/// The request format each model is served in, by its name and by every
/// name a harness has for it: the format of the accounts the gateway routes
/// it to (a sign-in that serves its harness's own turns is not one). Where
/// its accounts speak more than one, the Messages format, else the first by
/// name: a harness speaks one format for one model. The workspace's
/// pill-router, while it is connected and on and a harness that reaches it
/// through the gateway is put on it (`routing`: the gateway's views of it are
/// made for those alone), serves each model the member left on, or one of
/// those harnesses turned on for itself alone, in the format pill-router's
/// own rule gives it ([`pill_proto::PillRouterModel::format`]: Messages or
/// Responses before chat completions, but chat completions where every
/// upstream behind it speaks nothing else); with none on it, it tells no
/// harness anything.
pub fn formats_of(accounts: &[Account], models: &[Model], pill_router: Option<&pill_proto::PillRouter>, routing: &pill_proto::Routing) -> BTreeMap<String, String> {
    let on_it = pill_proto::api::pill_router_gateway_harnesses(routing);
    let pill_router = pill_router.filter(|_| !on_it.is_empty());
    let mut spoken: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for account in accounts.iter().filter(|a| !a.serves.own_turns()) {
        let format = pill_proto::request_format(&account.format);
        if format.trim().is_empty() {
            continue;
        }
        for model in account.models.keys() {
            spoken.entry(model.clone()).or_default().insert(format.clone());
        }
    }
    if let Some(pr) = pill_router.filter(|pr| pr.enabled) {
        let served = |id: &str| on_it.iter().any(|harness| pill_proto::api::pill_router_serves_for(Some(pr), id, harness, routing));
        for model in pr.models.values().filter(|m| m.enabled || served(&m.id)) {
            if let Some(format) = model.format() {
                spoken.entry(model.id.clone()).or_default().insert(format.to_owned());
            }
        }
    }
    let mut formats: BTreeMap<String, String> = spoken
        .into_iter()
        .filter_map(|(model, formats)| {
            let one = if formats.contains("messages") { Some("messages".to_owned()) } else { formats.into_iter().next() };
            one.map(|format| (model, format))
        })
        .collect();
    for model in models {
        let Some(format) = formats.get(&model.name).cloned() else { continue };
        for name in &model.names.harnesses {
            formats.entry(name.name.clone()).or_insert_with(|| format.clone());
        }
    }
    formats
}

/// The settings for every node: `None` while there is nothing to send.
pub fn build(base: &Base, harnesses: &[Harness]) -> Option<Settings> {
    build_with(base, harnesses, &BTreeMap::new())
}

/// The same, with the format each model is served in.
pub fn build_with(base: &Base, harnesses: &[Harness], formats: &BTreeMap<String, String>) -> Option<Settings> {
    if harnesses.is_empty() && base.address.is_none() {
        return None;
    }
    let mut harnesses: Vec<HarnessSettings> = harnesses.iter().map(table_of).collect();
    harnesses.sort_by(|a, b| a.harness.cmp(&b.harness));
    let mut settings = Settings {
        vm: None,
        computer_use: None,
        remote_commands: false,
        id: String::new(),
        address: base.address.clone(),
        harnesses,
        idle_ms: base.idle_ms,
        quiet_after_ms: base.quiet_after_ms,
        helper_wait_ms: base.helper_wait_ms,
        tool_wait_ms: base.tool_wait_ms,
        skills: Vec::new(),
        mcp_servers: Vec::new(),
        model_formats: formats.clone(),
        retention: Default::default(),
        spotlight: Default::default(),
        spotlight_project_folders: Vec::new(),
    };
    let held = serde_json::to_vec(&settings).unwrap_or_default();
    let digest = Sha256::digest(&held);
    let short: String = digest.iter().take(8).map(|byte| format!("{byte:02x}")).collect();
    settings.id = format!("settings:{short}");
    Some(settings)
}

/// The orders for one node: every harness the record names that the node
/// knows and has not installed. The order's id is made from what it asks
/// and from what the node has, so a node that is sent the same one twice
/// carries it out once, and one whose build is too old to count as
/// installed (the version it says it has) is sent a new one even where it
/// carried out an order for that harness before.
pub fn orders_of(harnesses: &[Harness], carries: &Carries) -> Vec<HarnessOrder> {
    let filled = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
    // A row that names no particular version installs the newest.
    let wanted = |text: &str| filled(text).filter(|version| version != LATEST);
    harnesses
        .iter()
        // A harness that is only available is installed by nobody.
        .filter(|harness| !is_available(harness))
        .filter_map(|harness| {
            let state = carries.harnesses.iter().find(|state| state.name == harness.name && !state.installed)?;
            let has = state.version.as_deref().and_then(filled);
            Some(HarnessOrder {
                id: match has {
                    Some(has) => format!("harness:{}:{}:from:{has}", harness.name, harness.version),
                    None => format!("harness:{}:{}", harness.name, harness.version),
                },
                harness: harness.name.clone(),
                version: wanted(&harness.version),
                source: filled(&harness.from),
            })
        })
        .collect()
}

/// What a harness's row last asked nodes to install.
struct Asked {
    version: String,
    from: String,
    /// The generation at which that changed to what it is now. None: as it
    /// was when this run of the hub first read it.
    changed_at: Option<u64>,
}

#[derive(Default)]
struct Held {
    base: Base,
    harnesses: Vec<Harness>,
    /// What each harness's row asks nodes to install, by its name.
    asked: HashMap<String, Asked>,
    /// Under the id of what they hold alone: [`Held::stamped`] adds the
    /// change.
    built: Option<Settings>,
    /// The last change's generation: strictly growing, and never below the
    /// wall clock's microseconds at the change, so one made after the hub
    /// starts again is never one made before it.
    generation: u64,
    /// The generation at which `built` last changed.
    built_at: u64,
    /// The generation at which each node's tools last changed, kept after
    /// they are gone (their going is a change too).
    tools_at: HashMap<NodeId, u64>,
    /// What each node last said it carries.
    carried: HashMap<NodeId, Carries>,
    /// Each node's own skills and MCP servers, those switched on.
    tools: HashMap<NodeId, NodeTools>,
    /// The format each model is served in.
    formats: BTreeMap<String, String>,
    /// The address for model requests of a node that reaches the gateway
    /// by one of its own: an Agent-Managed server, through its SSH tunnel
    /// (`crate::agent_managed_nodes`), on its own loopback.
    addresses: HashMap<NodeId, String>,
    /// The nodes whose present connection speaks of Spotlight exclusions.
    speak_spotlight: std::collections::HashSet<NodeId>,
}

/// A node's own skills and MCP servers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeTools {
    pub skills: Vec<NodeSkill>,
    pub mcp_servers: Vec<McpServer>,
    /// Its Isolated VM's settings, where a member set them otherwise than
    /// the defaults.
    pub vm: Option<pill_proto::vm::VmSettings>,
    /// Its computer use's settings, as its row has them (on by default).
    pub computer_use: Option<pill_proto::cua::ComputerUseSettings>,
    /// Whether the member lets threads at other places run commands on it
    /// (`Node::remote_commands`): the node refuses a remote job otherwise.
    pub remote_commands: bool,
    /// How its member set its retention sweep (`Node::retention`): taken
    /// over its environment's at once.
    pub retention: pill_proto::storage::NodeRetentionSettings,
    /// Which of a Mac's folders its member keeps out of Spotlight
    /// (`Node::spotlight`), and, while that is on, the folders the
    /// workspace's projects have there. Sent only to a Mac whose connection
    /// speaks of it ([`NodeSettings::note_spotlight`]).
    pub spotlight: pill_proto::spotlight::NodeSpotlightSettings,
    pub spotlight_project_folders: Vec<String>,
}

/// The folders the workspace's projects have on `node`, each once: those a
/// thread there would read (`SentFolder::read_on`), none of an archived
/// project's.
fn project_folders_on(node: &NodeId, projects: &[Project]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for project in projects.iter().filter(|project| project.state != ProjectState::Archived) {
        for path in pill_proto::sent_folder_paths_on_node(&project.settings.sent.folders, Some(node)) {
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
    // Whatever order the projects are read in, the same folders are the
    // same settings.
    out.sort();
    out
}

/// A node's Spotlight settings, as it is sent them: a Mac of the workspace's
/// own has some, no provider's sandbox, Agent-Managed server or other system.
fn spotlight_of(node: &Node) -> pill_proto::spotlight::NodeSpotlightSettings {
    if node.is_machine() && node.is_mac() { node.spotlight.clone() } else { Default::default() }
}

/// The rows [`tools_of`] reads: places, nodes, and (when a Mac sends them)
/// projects.
pub type ToolRows = (Vec<Place>, Vec<Node>, Vec<Project>);

/// The rows [`tools_of`] reads. The projects, which may be many, are read
/// only while a Mac is sent their folders: none else is told of them.
pub fn tool_rows(store: &pill_record::SqliteStore) -> Result<ToolRows, pill_record::StoreError> {
    let nodes = store.all::<Node>()?;
    let projects = if nodes.iter().any(|node| spotlight_of(node).enabled) { store.all::<Project>()? } else { Vec::new() };
    Ok((store.all::<Place>()?, nodes, projects))
}

/// Each paired node's skills and MCP servers, switched on, from the record:
/// those of the place that names the node (the hub's own machine), else its
/// own row's. A node with none is left out.
pub fn tools_of(places: &[Place], nodes: &[Node], projects: &[Project]) -> HashMap<NodeId, NodeTools> {
    let mut out = HashMap::new();
    for node in nodes.iter().filter(|node| !node.revoked) {
        let (skills, servers) = match places.iter().find(|place| place.node.as_ref() == Some(&node.id)) {
            Some(place) => (&place.skills, &place.mcp_servers),
            None => (&node.skills, &node.mcp_servers),
        };
        let spotlight = spotlight_of(node);
        let tools = NodeTools {
            skills: skills.iter().filter(|skill| skill.on).cloned().collect(),
            // One reached at an address with a user part (cut at the hub's
            // start, `***@`) is never sent: a node from before it refused
            // one would write it into its harnesses' files as an address
            // that cannot be reached, and a node of now refuses it anyway.
            mcp_servers: servers.iter().filter(|server| server.on && !pill_proto::userinfo::mcp_address_has_userinfo(&server.target)).cloned().collect(),
            vm: (node.vm != pill_proto::vm::VmSettings::default()).then_some(node.vm),
            computer_use: Some(node.cua),
            remote_commands: node.remote_commands && node.is_machine(),
            // A provider's sandbox's disk goes with it: never set.
            retention: if node.sandbox.is_none() { node.retention.clone() } else { Default::default() },
            spotlight_project_folders: if spotlight.enabled { project_folders_on(&node.id, projects) } else { Vec::new() },
            spotlight,
        };
        if tools != NodeTools::default() {
            out.insert(node.id.clone(), tools);
        }
    }
    out
}

impl Held {
    /// A new change's generation ([`Held::generation`]).
    fn next_generation(&mut self) -> u64 {
        self.generation = (self.generation + 1).max(wall_us());
        self.generation
    }

    /// Notes what the harnesses' rows ask nodes to install, and when that
    /// changed.
    fn note_asked(&mut self) {
        for at in 0..self.harnesses.len() {
            let Harness { name, version, from, .. } = &self.harnesses[at];
            let changed = match self.asked.get(name) {
                Some(asked) if asked.version == *version && asked.from == *from => continue,
                had => had.is_some(),
            };
            let (name, version, from) = (name.clone(), version.clone(), from.clone());
            let changed_at = changed.then(|| self.next_generation());
            self.asked.insert(name, Asked { version, from, changed_at });
        }
    }

    /// The orders for `node` ([`orders_of`]), by what it last said it
    /// carries. One for a harness whose row changed says the change in its
    /// id: the same id until the row changes again, and a new one whenever
    /// it does, even back to what it was. A node still installing the first
    /// of `A → B → A` passes over an order under that one's id as the one
    /// under way, and would be left on `B`.
    fn orders_for(&self, node: &NodeId) -> Vec<HarnessOrder> {
        let Some(carries) = self.carried.get(node) else { return Vec::new() };
        let mut orders = orders_of(&self.harnesses, carries);
        for order in &mut orders {
            if let Some(at) = self.asked.get(&order.harness).and_then(|asked| asked.changed_at) {
                order.id = format!("{}:at:{at}", order.id);
            }
        }
        orders
    }

    /// `tools` as `node` is sent them: with nothing of Spotlight, unless its
    /// connection speaks of it.
    fn sent<'a>(&self, node: &NodeId, tools: &'a NodeTools) -> std::borrow::Cow<'a, NodeTools> {
        if tools.spotlight.is_default() || self.speak_spotlight.contains(node) {
            return std::borrow::Cow::Borrowed(tools);
        }
        std::borrow::Cow::Owned(NodeTools { spotlight: Default::default(), spotlight_project_folders: Vec::new(), ..tools.clone() })
    }

    /// What one node is sent: the settings, with its own skills and MCP
    /// servers.
    fn read_for(&self, node: &NodeId) -> Option<Settings> {
        // One that does not speak of Spotlight is sent nothing of it. Left
        // out before the settings' id is made, so they come under another
        // once it does.
        let tools = self.tools.get(node).map(|tools| self.sent(node, tools));
        let tools = tools.as_deref();
        let settings = match &self.built {
            Some(built) => Some(with_tools(built, tools)),
            // No harness and no address yet: the tools are sent on their own.
            None => tools.map(|tools| with_tools(&bare(&self.base), Some(tools))),
        };
        settings.map(|mut settings| {
            // A node that reaches the gateway by an address of its own is
            // told that one, wherever the others reach it.
            if let (Some(own), Some(_)) = (self.addresses.get(node), settings.address.as_ref()) {
                settings.address = Some(own.clone());
            }
            self.stamped(settings, Some(node))
        })
    }

    /// `settings` under an id that also says the change that made them for
    /// `node` (none: every node's, with no node's tools): the same id until
    /// what that node is sent changes, and a new one whenever it does, even
    /// back to what it was.
    fn stamped(&self, mut settings: Settings, node: Option<&NodeId>) -> Settings {
        let at = node.and_then(|node| self.tools_at.get(node)).copied().unwrap_or(0).max(self.built_at);
        settings.id = format!("{}:{at}", settings.id);
        settings
    }
}

/// The wall clock, in microseconds since the epoch: where a hub that starts
/// again takes its generations up from (a run would have to make more than
/// a million changes a second to reach one its next run starts at).
fn wall_us() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| u64::try_from(since.as_micros()).unwrap_or(u64::MAX)).unwrap_or(0)
}

/// The settings with one node's tools in them, under an id of their own.
fn with_tools(built: &Settings, tools: Option<&NodeTools>) -> Settings {
    let mut settings = built.clone();
    let Some(tools) = tools else { return settings };
    settings.skills = tools.skills.clone();
    settings.mcp_servers = tools.mcp_servers.clone();
    settings.vm = tools.vm;
    settings.computer_use = tools.computer_use;
    settings.remote_commands = tools.remote_commands;
    settings.retention = tools.retention.clone();
    settings.spotlight = tools.spotlight.clone();
    settings.spotlight_project_folders = tools.spotlight_project_folders.clone();
    settings.id = String::new();
    let held = serde_json::to_vec(&settings).unwrap_or_default();
    let digest = Sha256::digest(&held);
    let short: String = digest.iter().take(8).map(|byte| format!("{byte:02x}")).collect();
    settings.id = format!("settings:{short}");
    settings
}

/// The settings as they are now, shared by whatever welcomes a node and
/// whatever hears that they changed.
#[derive(Clone, Default)]
pub struct NodeSettings {
    held: Arc<Mutex<Held>>,
    /// Held from reading a node's settings, or its orders to install a
    /// harness, until they are in its queue ([`NodeSettings::send_read`]).
    /// Taken before `held`, never after it.
    sending: Arc<Mutex<()>>,
}

/// The settings of `base` alone: no harness, no tools.
fn bare(base: &Base) -> Settings {
    Settings {
        address: base.address.clone(),
        idle_ms: base.idle_ms,
        quiet_after_ms: base.quiet_after_ms,
        helper_wait_ms: base.helper_wait_ms,
        tool_wait_ms: base.tool_wait_ms,
        ..Settings::default()
    }
}

impl NodeSettings {
    pub fn new(base: Base) -> NodeSettings {
        let built = build(&base, &[]);
        let mut held = Held { base, built, ..Held::default() };
        held.built_at = held.next_generation();
        NodeSettings { held: Arc::new(Mutex::new(held)), sending: Arc::default() }
    }

    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What a node is sent when it is welcomed, with no node's tools.
    pub fn current(&self) -> Option<Settings> {
        let held = self.lock();
        held.built.clone().map(|built| held.stamped(built, None))
    }

    /// Sends a node its settings as they are now, on the connection it has.
    /// `false` when there are none, or it has no connection.
    pub fn send(&self, outbox: &Outbox, node: &NodeId) -> bool {
        self.send_as(outbox, node, None, |settings| settings)
    }

    /// [`NodeSettings::send`], on connection `conn` alone
    /// ([`Outbox::send_on`]).
    pub fn send_on(&self, outbox: &Outbox, node: &NodeId, conn: u64) -> bool {
        self.send_as(outbox, node, Some(conn), |settings| settings)
    }

    /// Sends a node what `made` makes of its settings as they are now, on
    /// connection `only` alone where one is given. Read and queued as one
    /// step, one sender at a time.
    ///
    /// `made` runs while every other sender waits: it never blocks, and
    /// never calls a `send*` of these settings (it would wait for itself)
    /// nor anything of `outbox`.
    pub fn send_as(&self, outbox: &Outbox, node: &NodeId, only: Option<u64>, made: impl FnOnce(Option<Settings>) -> Option<Settings>) -> bool {
        self.send_read(outbox, node, only, || made(self.read_for(node)).map(HubFrame::Settings).into_iter().collect())
    }

    /// [`NodeSettings::send_as`], on connection `conn` alone: where there is
    /// nothing for the node, `made` is given the hub's address and its waits
    /// alone, with no harness and no node's tools.
    pub(crate) fn send_or_base(&self, outbox: &Outbox, node: &NodeId, conn: u64, made: impl FnOnce(Settings) -> Settings) -> bool {
        self.send_read(outbox, node, Some(conn), || {
            let settings = {
                let held = self.lock();
                held.read_for(node).unwrap_or_else(|| bare(&held.base))
            };
            vec![HubFrame::Settings(made(settings))]
        })
    }

    /// Orders a node to install the harnesses it lacks, by what it last said
    /// it carries, on connection `only` alone where one is given. Read and
    /// queued as one step, one sender at a time.
    pub fn send_orders(&self, outbox: &Outbox, node: &NodeId, only: Option<u64>) {
        self.send_orders_as(outbox, node, only, |orders| orders);
    }

    /// [`NodeSettings::send_orders`], of what `made` makes of them, which
    /// keeps to what [`NodeSettings::send_as`]'s does.
    fn send_orders_as(&self, outbox: &Outbox, node: &NodeId, only: Option<u64>, made: impl FnOnce(Vec<HarnessOrder>) -> Vec<HarnessOrder>) {
        self.send_read(outbox, node, only, || made(self.read_orders(node)).into_iter().map(HubFrame::Harness).collect());
    }

    /// Sends a node the frames `read` gives, in their order. `false` when
    /// there are none, or one could not be queued.
    ///
    /// Read and queued as one step, one sender at a time: a welcome's, read
    /// before a change, never go behind the runner's, read after it, which
    /// would leave the node on the older settings until the next change, or
    /// have it install the older version of a harness last.
    fn send_read(&self, outbox: &Outbox, node: &NodeId, only: Option<u64>, read: impl FnOnce() -> Vec<HubFrame>) -> bool {
        let _sending = self.sending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let frames = read();
        !frames.is_empty()
            && frames.iter().all(|frame| match only {
                Some(conn) => outbox.send_on(node, conn, frame),
                None => outbox.send(node, frame),
            })
    }

    /// Tests only: what a node would be sent now. The hub sends them with
    /// [`NodeSettings::send_as`], never read here and queued after.
    #[cfg(test)]
    pub(crate) fn for_node(&self, node: &NodeId) -> Option<Settings> {
        self.read_for(node)
    }

    /// What one node is sent now ([`Held::read_for`]).
    fn read_for(&self, node: &NodeId) -> Option<Settings> {
        self.lock().read_for(node)
    }

    /// Sets (or, with none, takes back) the address one node reaches the
    /// gateway by. Whether it changed: the node is then sent its settings
    /// again, under a new id.
    pub fn set_node_address(&self, node: &NodeId, address: Option<String>) -> bool {
        let mut held = self.lock();
        if held.addresses.get(node) == address.as_ref() {
            return false;
        }
        match address {
            Some(address) => held.addresses.insert(node.clone(), address),
            None => held.addresses.remove(node),
        };
        let at = held.next_generation();
        held.tools_at.insert(node.clone(), at);
        true
    }

    /// Takes every node's skills and MCP servers as the record has them.
    /// Gives the nodes whose tools changed, as they are sent them: they are
    /// sent their settings again.
    pub fn tools(&self, tools: HashMap<NodeId, NodeTools>) -> Vec<NodeId> {
        let mut held = self.lock();
        let mut changed: Vec<NodeId> = tools.iter().filter(|(node, now)| held.tools.get(*node) != Some(*now)).map(|(node, _)| node.clone()).collect();
        changed.extend(held.tools.keys().filter(|node| !tools.contains_key(*node)).cloned());
        // Of one that does not speak of Spotlight, a change of that alone is
        // none it is sent.
        let unsaid: Vec<NodeId> = changed.iter().filter(|node| matches!((held.tools.get(*node), tools.get(*node)), (Some(had), Some(now)) if held.sent(node, had) == held.sent(node, now))).cloned().collect();
        held.tools = tools;
        if !changed.is_empty() {
            let at = held.next_generation();
            for node in &changed {
                held.tools_at.insert(node.clone(), at);
            }
        }
        changed.retain(|node| !unsaid.contains(node));
        changed
    }

    /// Whether `node`'s connection, as it is put, speaks of Spotlight
    /// exclusions: noted before its settings are sent on it.
    pub fn note_spotlight(&self, node: &NodeId, speaks: bool) {
        let mut held = self.lock();
        if speaks {
            held.speak_spotlight.insert(node.clone());
        } else {
            held.speak_spotlight.remove(node);
        }
    }

    /// Whether `node`'s connection speaks of Spotlight exclusions.
    #[cfg(test)]
    pub(crate) fn speaks_spotlight(&self, node: &NodeId) -> bool {
        self.lock().speak_spotlight.contains(node)
    }

    /// Whether any Mac is sent the projects' folders: only then does a
    /// project's change change a node's settings.
    pub fn sends_project_folders(&self) -> bool {
        self.lock().tools.values().any(|tools| tools.spotlight.enabled)
    }

    /// The nodes whose skills and MCP servers are held here.
    pub fn tooled(&self) -> Vec<NodeId> {
        self.lock().tools.keys().cloned().collect()
    }

    fn rebuilt(held: &mut Held) -> Option<Settings> {
        let built = build_with(&held.base, &held.harnesses, &held.formats);
        if built == held.built {
            return None;
        }
        held.built = built.clone();
        held.built_at = held.next_generation();
        built.map(|built| held.stamped(built, None))
    }

    /// Takes the harnesses as the record has them. Gives the settings when
    /// that changed them: they are then sent to every connected node.
    pub fn harnesses(&self, harnesses: Vec<Harness>) -> Option<Settings> {
        let mut held = self.lock();
        held.harnesses = harnesses;
        held.note_asked();
        Self::rebuilt(&mut held)
    }

    /// Takes the format each model is served in, as the accounts say now.
    /// Gives the settings when that changed them.
    pub fn formats(&self, formats: BTreeMap<String, String>) -> Option<Settings> {
        let mut held = self.lock();
        held.formats = formats;
        Self::rebuilt(&mut held)
    }

    /// Takes what a node says it carries: what it is ordered to install is
    /// made from it ([`NodeSettings::send_orders`]).
    pub fn carried(&self, node: &NodeId, carries: Carries) {
        self.lock().carried.insert(node.clone(), carries);
    }

    /// Tests only: what a node would be ordered to install now. The hub
    /// orders it with [`NodeSettings::send_orders`], never read here and
    /// queued after.
    #[cfg(test)]
    pub(crate) fn orders(&self, node: &NodeId) -> Vec<HarnessOrder> {
        self.read_orders(node)
    }

    /// The harnesses a node is to install, by what it last said it carries.
    fn read_orders(&self, node: &NodeId) -> Vec<HarnessOrder> {
        self.lock().orders_for(node)
    }

    /// Takes the address for model requests. Gives the settings when that
    /// changed them.
    pub fn address(&self, address: Option<String>) -> Option<Settings> {
        let mut held = self.lock();
        held.base.address = address;
        Self::rebuilt(&mut held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::Revision;
    use std::collections::BTreeMap;

    /// pill-router's models, connected and on: each the member left on is
    /// served in its first HTTP wire's format, beside the accounts' own.
    #[test]
    fn pill_routers_models_are_served_in_their_wires_format() {
        use pill_proto::PillRouterWire::*;
        let model = |id: &str, wires: &[pill_proto::PillRouterWire], enabled: bool| pill_proto::PillRouterModel {
            id: id.into(),
            aliases: Vec::new(),
            wires: wires.to_vec(),
            harnesses: Vec::new(),
            available: true,
            http_tools_supported: true,
            enabled,
            efforts: Vec::new(),
            speeds: Vec::new(),
            default_speed: None,
            input: None,
            tier_kinds: Vec::new(),
        };
        let mut pr = pill_proto::PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: BTreeMap::new() };
        for m in [model("claude-opus-5-5", &[OpenaiChat, Anthropic], true), model("gpt-6-sol", &[OpenaiChat, OpenaiResponses], true), model("glm-5", &[OpenaiChat], true), model("gemini-4-neon", &[AntigravityGrant], true), model("off", &[Anthropic], false)] {
            pr.models.insert(m.id.clone(), m);
        }
        let mut on_it = pill_proto::Routing::default();
        on_it.harnesses.insert("opencode".into(), pill_proto::api::HarnessAuth { mode: pill_proto::api::AuthMode::PillRouter, provider: None });
        let formats = formats_of(&[], &[], Some(&pr), &on_it);
        assert_eq!(formats.get("claude-opus-5-5").map(String::as_str), Some("messages"));
        assert_eq!(formats.get("gpt-6-sol").map(String::as_str), Some("responses"));
        assert_eq!(formats.get("glm-5").map(String::as_str), Some("chat"));
        assert!(!formats.contains_key("gemini-4-neon") && !formats.contains_key("off"));
        // Muse Code alone on it reaches it through the gateway, as OpenCode
        // does: pill-router's models are served (each in its own format;
        // which Muse may send is the gateway's to say by its seat).
        let mut muse = pill_proto::Routing::default();
        muse.harnesses.insert("muse".into(), pill_proto::api::HarnessAuth { mode: pill_proto::api::AuthMode::PillRouter, provider: None });
        assert_eq!(formats_of(&[], &[], Some(&pr), &muse), formats_of(&[], &[], Some(&pr), &on_it));
        // No harness on it through the gateway (none at all, Antigravity on
        // a lease): nothing of pill-router's.
        let mut leased = pill_proto::Routing::default();
        leased.harnesses.insert("antigravity".into(), pill_proto::api::HarnessAuth { mode: pill_proto::api::AuthMode::PillRouter, provider: None });
        assert!(formats_of(&[], &[], Some(&pr), &pill_proto::Routing::default()).is_empty());
        assert!(formats_of(&[], &[], Some(&pr), &leased).is_empty());
        pr.enabled = false;
        assert!(formats_of(&[], &[], Some(&pr), &on_it).is_empty());
        assert!(formats_of(&[], &[], None, &on_it).is_empty());
    }

    /// A model whose every upstream speaks chat completions alone is told as
    /// that, though pill-router serves it in every wire; one a subscription
    /// serves besides, in its first wire's format.
    #[test]
    fn a_model_served_from_chat_upstreams_alone_is_told_as_chat() {
        let model = |id: &str, tiers: serde_json::Value| serde_json::json!({ "id": id, "wires": ["anthropic", "openai_responses", "openai_chat"], "input": { "modalities": ["text"], "tiers": tiers } });
        let chat = serde_json::json!({ "kind": "api", "provider": "api:openai_chat", "dialect": "openai_chat", "source": "static" });
        let sub = serde_json::json!({ "kind": "subscription", "provider": "claude_code", "source": "probe" });
        let pr: pill_proto::PillRouter = serde_json::from_value(serde_json::json!({ "url": "http://127.0.0.1:8317", "models": { "glm-5": model("glm-5", serde_json::json!([chat])), "mixed": model("mixed", serde_json::json!([sub, chat])) } })).unwrap();
        for harness in ["opencode", "pi"] {
            let mut routing = pill_proto::Routing::default();
            routing.harnesses.insert(harness.into(), pill_proto::api::HarnessAuth { mode: pill_proto::api::AuthMode::PillRouter, provider: None });
            let formats = formats_of(&[], &[], Some(&pr), &routing);
            assert_eq!((formats["glm-5"].as_str(), formats["mixed"].as_str()), ("chat", "messages"), "{harness}");
        }
    }

    /// A model the member has off on pill-router and a harness has on for
    /// itself is told its format as any other (its node would send it
    /// Messages, told none); no harness's word, or off it, is told none.
    #[test]
    fn a_model_on_for_one_harness_alone_is_told_its_format() {
        let chat = serde_json::json!({ "kind": "api", "provider": "api:openai_chat", "dialect": "openai_chat", "source": "static" });
        let pr: pill_proto::PillRouter = serde_json::from_value(serde_json::json!({ "url": "http://127.0.0.1:8317", "models": { "glm-5": { "id": "glm-5", "enabled": false, "wires": ["openai_responses", "openai_chat"], "tier_kinds": ["api"], "input": { "modalities": ["text"], "tiers": [chat] } } } })).unwrap();
        assert!(!pr.models["glm-5"].enabled);
        let mut routing = pill_proto::Routing::default();
        routing.harnesses.insert("pi".into(), pill_proto::api::HarnessAuth { mode: pill_proto::api::AuthMode::PillRouter, provider: None });
        let told = |routing: &pill_proto::Routing| formats_of(&[], &[], Some(&pr), routing).get("glm-5").cloned();
        assert_eq!(told(&routing), None, "off for all");
        let mut word = |harness: &str, on: bool| {
            routing.harness_models = BTreeMap::from([(harness.to_owned(), BTreeMap::from([(pill_proto::api::SOURCE_PILL_ROUTER.to_owned(), BTreeMap::from([("glm-5".to_owned(), on)]))]))]);
            told(&routing)
        };
        assert_eq!(word("pi", true).as_deref(), Some("chat"));
        assert_eq!(word("pi", false), None);
        assert_eq!(word("opencode", true), None, "a harness not on pill-router");
    }

    /// An API provider's harness keeps the format its provider serves a
    /// model in while pill-router, routing the same model in another, has no
    /// harness on it through the gateway.
    #[test]
    fn a_providers_harness_keeps_its_format_beside_an_unused_pill_router() {
        let provider: Account = serde_json::from_value(serde_json::json!({
            "name": "compatible", "provider": "api-custom", "kind": "key", "plan": "", "format": "responses",
            "address": "https://router.example", "credential": "api:compatible", "models": { "claude-opus-5-5": "claude-opus-5-5" },
            "state": "ok", "rev": 1, "created_rev": 1,
        }))
        .unwrap();
        let mut pr = pill_proto::PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: BTreeMap::new() };
        pr.models.insert(
            "claude-opus-5-5".into(),
            pill_proto::PillRouterModel { id: "claude-opus-5-5".into(), aliases: Vec::new(), wires: vec![pill_proto::PillRouterWire::Anthropic], harnesses: Vec::new(), available: true, http_tools_supported: true, enabled: true, efforts: Vec::new(), tier_kinds: Vec::new(), speeds: Vec::new(), default_speed: None, input: None },
        );
        let mut routing = pill_proto::Routing::default();
        routing.harnesses.insert("opencode".into(), pill_proto::api::HarnessAuth { mode: pill_proto::api::AuthMode::Api, provider: Some("compatible".into()) });
        routing.harnesses.insert("antigravity".into(), pill_proto::api::HarnessAuth { mode: pill_proto::api::AuthMode::PillRouter, provider: None });
        let formats = formats_of(std::slice::from_ref(&provider), &[], Some(&pr), &routing);
        assert_eq!(formats.get("claude-opus-5-5").map(String::as_str), Some("responses"), "the provider's own format");
    }

    pub(super) fn harness(name: &str, settings: &[(&str, &str)]) -> Harness {
        Harness {
            name: name.into(),
            state: Default::default(),
            icon: None,
            version: "1".into(),
            from: String::new(),
            settings: settings.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect::<BTreeMap<_, _>>(),
            retire_failed: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        }
    }

    #[test]
    fn a_harnesses_row_becomes_its_table() {
        let row = harness(
            "a-harness",
            &[
                ("env.MODELS_AT", "{address}/v1"),
                ("env.KEY", "{token}"),
                ("file.~/.a-harness/settings", "updates = false\n"),
                ("models.default", "a-model"),
                ("models.small", "a-small-model"),
                ("model_in_run", "true"),
                ("something else", "is not sent"),
            ],
        );
        let table = table_of(&row);
        assert_eq!(table.harness, "a-harness");
        assert_eq!(table.env.get("MODELS_AT").map(String::as_str), Some("{address}/v1"));
        assert_eq!(table.env.get("KEY").map(String::as_str), Some("{token}"), "the token is the node's to fill in, turn by turn");
        assert_eq!(table.files, vec![SettingsFile { path: "~/.a-harness/settings".into(), body: "updates = false\n".into() }]);
        assert_eq!(table.models.len(), 2);
        assert!(table.model_in_run);
        assert_eq!(table.env.len(), 2);
    }

    /// `background_compaction` on a harness's row is the member's word on
    /// compacting in the background: `true`/`false` read as said, anything
    /// else (or nothing) as no word, the harness's default standing. Turning
    /// it changes the settings' id, so every node writes them again at once.
    #[test]
    fn a_harnesses_background_compaction_is_read_from_its_row_and_changes_the_settings() {
        let unset = table_of(&harness("codex", &[]));
        assert_eq!(unset.background_compaction, None);
        assert!(unset.effective_background_compaction(), "on by default for codex");
        let off = table_of(&harness("codex", &[("background_compaction", "false")]));
        assert_eq!(off.background_compaction, Some(false));
        assert!(!off.effective_background_compaction());
        let on = table_of(&harness("claude-code", &[("background_compaction", " true ")]));
        assert_eq!(on.background_compaction, Some(true));
        let junk = table_of(&harness("claude-code", &[("background_compaction", "maybe")]));
        assert_eq!(junk.background_compaction, None, "no word: the default stands");
        assert!(junk.effective_background_compaction());
        let opencode = table_of(&harness("opencode", &[]));
        assert!(opencode.effective_background_compaction(), "on by default for opencode");
        let opencode_off = table_of(&harness("opencode", &[("background_compaction", "false")]));
        assert!(!opencode_off.effective_background_compaction());
        let cannot = table_of(&harness("pi", &[("background_compaction", "true")]));
        assert!(!cannot.effective_background_compaction(), "pi cannot yet, whatever the row says");

        let base = Base { address: Some("http://hub:1".into()), ..Base::default() };
        let default = build(&base, &[harness("codex", &[])]).unwrap();
        let turned_off = build(&base, &[harness("codex", &[("background_compaction", "false")])]).unwrap();
        let turned_on = build(&base, &[harness("codex", &[("background_compaction", "true")])]).unwrap();
        assert_ne!(default.id, turned_off.id, "turning it off is new settings");
        assert_ne!(turned_off.id, turned_on.id, "turning it back on is new settings");
        assert_eq!(build(&base, &[harness("codex", &[("background_compaction", "false")])]).unwrap().id, turned_off.id, "the same word, the same settings");
        let opencode_default = build(&base, &[harness("opencode", &[])]).unwrap();
        let opencode_off = build(&base, &[harness("opencode", &[("background_compaction", "false")])]).unwrap();
        assert_ne!(opencode_default.id, opencode_off.id, "turning opencode's off is new settings");
    }

    /// `code_mode` on a harness's row is the member's word on Code Mode,
    /// read as `background_compaction` is: `true`/`false` as said, anything
    /// else (or nothing) the harness's default; turning it is new settings.
    #[test]
    fn a_harnesses_code_mode_is_read_from_its_row_and_changes_the_settings() {
        for name in ["pi", "opencode", "codex", "codex-security", "claude-code"] {
            let unset = table_of(&harness(name, &[]));
            assert_eq!(unset.code_mode, None, "{name}");
            assert!(unset.effective_code_mode(), "{name}: on by default");
            let off = table_of(&harness(name, &[("code_mode", "false")]));
            assert_eq!(off.code_mode, Some(false), "{name}");
            assert!(!off.effective_code_mode(), "{name}");
        }
        let on = table_of(&harness("pi", &[("code_mode", " true ")]));
        assert_eq!(on.code_mode, Some(true));
        let junk = table_of(&harness("codex", &[("code_mode", "maybe")]));
        assert_eq!(junk.code_mode, None, "no word: the default stands");
        assert!(junk.effective_code_mode());
        let cannot = table_of(&harness("antigravity", &[("code_mode", "true")]));
        assert!(!cannot.effective_code_mode(), "antigravity has none, whatever the row says");

        let base = Base { address: Some("http://hub:1".into()), ..Base::default() };
        let default = build(&base, &[harness("pi", &[])]).unwrap();
        let turned_off = build(&base, &[harness("pi", &[("code_mode", "false")])]).unwrap();
        let turned_on = build(&base, &[harness("pi", &[("code_mode", "true")])]).unwrap();
        assert_ne!(default.id, turned_off.id, "turning it off is new settings");
        assert_ne!(turned_off.id, turned_on.id, "turning it back on is new settings");
        assert_eq!(build(&base, &[harness("pi", &[("code_mode", "false")])]).unwrap().id, turned_off.id, "the same word, the same settings");
    }

    /// A node is sent its skills and MCP servers with the projects each is
    /// named for: the node keeps a project's own out of every harness's
    /// shared folder and gives them to that project's threads alone.
    #[test]
    fn a_nodes_tools_keep_the_projects_they_are_named_for() {
        let project = pill_proto::ProjectId::parse("prj_00000000000000000000000001").unwrap();
        let node: Node = serde_json::from_value(serde_json::json!({
            "id": "nod_00000000000000000000000001",
            "name": "studio", "public_key": "k", "rev": 0, "created_rev": 0,
            "skills": [
                {"name": "clean-copy", "from": "~/skills/clean-copy"},
                {"name": "review-kit", "from": "~/skills/review-kit", "projects": [project.as_str()]},
                {"name": "off", "from": "~/skills/off", "on": false, "projects": [project.as_str()]},
            ],
            "mcp_servers": [
                {"name": "github", "target": "gh-mcp"},
                {"name": "tracker", "target": "https://mcp.example/tracker", "projects": [project.as_str()]},
            ],
        }))
        .unwrap();
        let tools = tools_of(&[], std::slice::from_ref(&node), &[]);
        let sent = &tools[&node.id];
        assert_eq!(sent.skills.iter().map(|skill| (skill.name.as_str(), skill.projects.clone())).collect::<Vec<_>>(), [
            ("clean-copy", Vec::new()),
            ("review-kit", vec![project.clone()]),
        ]);
        assert_eq!(sent.mcp_servers.iter().map(|server| (server.name.as_str(), server.projects.clone())).collect::<Vec<_>>(), [
            ("github", Vec::new()),
            ("tracker", vec![project.clone()]),
        ]);
        // And as the node reads them off the wire.
        let settings = with_tools(&Settings::default(), Some(sent));
        let read: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(read.skills, sent.skills);
        assert_eq!(read.mcp_servers, sent.mcp_servers);
    }

    /// An Agent-Managed server reaches the gateway through its tunnel: it
    /// alone is told the address it does, under a new id; taken back, it is
    /// told the one every node is again.
    #[test]
    fn a_node_with_an_address_of_its_own_is_told_that_one_alone() {
        let shared = NodeSettings::new(Base { address: Some("http://100.64.0.2:7802".into()), ..Base::default() });
        let (vps, mac) = (NodeId::parse("nod_01JD0000000000000000000001").unwrap(), NodeId::parse("nod_01JD0000000000000000000002").unwrap());
        let before = shared.for_node(&vps).unwrap();
        assert!(shared.set_node_address(&vps, Some("http://127.0.0.1:41000".into())));
        assert!(!shared.set_node_address(&vps, Some("http://127.0.0.1:41000".into())), "the same again: no change");
        let own = shared.for_node(&vps).unwrap();
        assert_eq!(own.address.as_deref(), Some("http://127.0.0.1:41000"));
        assert_ne!(own.id, before.id, "a new id: the node takes it");
        assert_eq!(shared.for_node(&mac).unwrap().address.as_deref(), Some("http://100.64.0.2:7802"), "no other node's");
        assert!(shared.set_node_address(&vps, None));
        assert_eq!(shared.for_node(&vps).unwrap().address.as_deref(), Some("http://100.64.0.2:7802"));
    }

    /// An MCP server whose address has a user part (one a hub kept from
    /// before they were refused, cut at start to `***@`, or one not cut
    /// yet) is never sent to its node: an older node would write it into
    /// its harnesses' files. The node's other servers are sent as before.
    #[test]
    fn a_node_is_never_sent_an_mcp_address_with_a_user_part() {
        let node: Node = serde_json::from_value(serde_json::json!({
            "id": "nod_00000000000000000000000001",
            "name": "studio", "public_key": "k", "rev": 0, "created_rev": 0,
            "mcp_servers": [
                {"name": "github", "target": "gh-mcp --stdio"},
                {"name": "cut", "target": "https://***@mcp.example/mcp"},
                {"name": "cut-parsed", "target": "https://\\/***@mcp.example/mcp"},
                {"name": "whole", "target": "https://user:hunter2@mcp.example/mcp"},
                {"name": "docs", "target": "https://mcp.example/mcp?key=abc"},
            ],
        }))
        .unwrap();
        let tools = tools_of(&[], std::slice::from_ref(&node), &[]);
        let sent: Vec<&str> = tools[&node.id].mcp_servers.iter().map(|server| server.name.as_str()).collect();
        assert_eq!(sent, ["github", "docs"]);
        let wire = serde_json::to_string(&with_tools(&Settings::default(), Some(&tools[&node.id]))).unwrap();
        assert!(!wire.contains("hunter2") && !wire.contains("***@"), "{wire}");
    }

    #[test]
    fn every_shipped_harness_writes_only_in_its_own_home_inside_the_node() {
        for (file, text) in crate::config::HarnessDefaults::Shipped.files().unwrap() {
            let value: serde_json::Value = serde_json::from_str(&text).unwrap();
            let (name, _, settings) = harness_defaults(&value).unwrap_or_else(|| panic!("{file} reads"));
            let table = table_of(&harness(&name, &settings.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>()));
            let home = table.home.as_ref().unwrap_or_else(|| panic!("{name} declares its home"));
            assert!(!home.env.is_empty(), "{name} tells its harness where its home is");
            let mut written: Vec<String> = table.files.iter().map(|file| file.path.clone()).collect();
            if let Some(tools) = &table.tools {
                written.extend(tools.skills.clone());
                written.extend(tools.mcp.as_ref().map(|mcp| mcp.path.clone()));
            }
            written.extend(table.sessions.as_ref().and_then(|shape| shape.place_in.clone()));
            written.extend(table.sessions.as_ref().and_then(|shape| shape.usage_in.clone()));
            assert!(!written.is_empty(), "{name}");
            for path in &written {
                assert!(path.starts_with("{home}/"), "{name} writes {path} outside its home");
            }
            for value in home.env.values() {
                assert!(!value.contains("~"), "{name}: {value}");
            }
        }
    }

    #[test]
    fn a_harness_a_node_knows_and_has_not_installed_is_ordered() {
        use pill_proto::wire::HarnessState;
        let shared = NodeSettings::new(Base::default());
        shared.harnesses(vec![harness("here", &[]), harness("to-come", &[]), harness("unknown-there", &[])]);
        let node = NodeId::parse("nod_00000000000000000000000001").expect("a node's id");
        let state = |name: &str, installed: bool| HarnessState { name: name.into(), installed, version: None };
        let carries = Carries { harnesses: vec![state("here", true), state("to-come", false), state("not-in-the-record", false)], ..Carries::default() };
        shared.carried(&node, carries);
        let orders = shared.orders(&node);
        assert_eq!(orders.len(), 1, "{orders:?}");
        assert_eq!((orders[0].harness.as_str(), orders[0].id.as_str()), ("to-come", "harness:to-come:1"));
        assert_eq!((orders[0].version.as_deref(), orders[0].source.as_deref()), (Some("1"), None));
        assert_eq!(shared.orders(&node), orders, "the same order until the node says it is installed");
        let now = Carries { harnesses: vec![state("here", true), state("to-come", true)], ..Carries::default() };
        shared.carried(&node, now);
        assert!(shared.orders(&node).is_empty());
    }

    /// M1: a node that installed Antigravity through an earlier order
    /// (`harness:antigravity:latest`, done in its inbox) and now says its
    /// 1.2.1 is too old is sent an order with another id, which it carries
    /// out; once it has the new build, none.
    #[test]
    fn a_build_too_old_to_count_is_ordered_again_under_a_new_id() {
        use pill_proto::wire::HarnessState;
        let shared = NodeSettings::new(Base::default());
        shared.harnesses(vec![harness("antigravity", &[])]);
        let node = NodeId::parse("nod_00000000000000000000000002").expect("a node's id");
        shared.carried(&node, Carries { harnesses: vec![HarnessState { name: "antigravity".into(), installed: false, version: None }], ..Carries::default() });
        let first = shared.orders(&node);
        shared.carried(&node, Carries { harnesses: vec![HarnessState { name: "antigravity".into(), installed: false, version: Some("1.2.1".into()) }], ..Carries::default() });
        let old = shared.orders(&node);
        assert_eq!(old.len(), 1);
        assert_ne!(old[0].id, first[0].id, "the inbox's done order does not stand for this one");
        assert!(old[0].id.contains("1.2.1"), "{}", old[0].id);
        shared.carried(&node, Carries { harnesses: vec![HarnessState { name: "antigravity".into(), installed: false, version: Some("1.3.0".into()) }], ..Carries::default() });
        let newer = shared.orders(&node);
        assert_ne!(newer[0].id, old[0].id, "a later pin moves it again");
        shared.carried(&node, Carries { harnesses: vec![HarnessState { name: "antigravity".into(), installed: true, version: Some("1.3.0".into()) }], ..Carries::default() });
        assert!(shared.orders(&node).is_empty());
    }

    #[test]
    fn the_settings_change_only_when_what_they_hold_does() {
        let shared = NodeSettings::new(Base::default());
        assert_eq!(shared.current(), None, "nothing to send yet");
        let first = shared.harnesses(vec![harness("b", &[]), harness("a", &[("env.X", "1")])]).expect("they changed");
        assert_eq!(first.harnesses.iter().map(|table| table.harness.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(first.id.starts_with("settings:"));
        // The same rows in another order are the same settings.
        assert_eq!(shared.harnesses(vec![harness("a", &[("env.X", "1")]), harness("b", &[])]), None);
        // The address is the hub's own, and changes them.
        let with = shared.address(Some("http://127.0.0.1:1".into())).expect("they changed");
        assert_ne!(with.id, first.id);
        assert_eq!(with.address.as_deref(), Some("http://127.0.0.1:1"));
        assert_eq!(shared.current(), Some(with));
    }

    fn generation_of(settings: &Settings) -> u64 {
        settings.id.rsplit(':').next().and_then(|at| at.parse().ok()).unwrap_or_else(|| panic!("no generation in {}", settings.id))
    }

    /// GC-2: how the member set a machine's retention sweep goes out in its
    /// settings, a change of it is a change of the node's tools (so it is
    /// sent again at once), and a provider's sandbox is never sent any.
    #[test]
    fn a_nodes_retention_goes_out_with_its_settings() {
        let mut row: Node = serde_json::from_value(serde_json::json!({ "id": "nod_00000000000000000000000001", "name": "mac", "public_key": "sha256:00", "rev": 1, "created_rev": 1 })).unwrap();
        let shared = NodeSettings::new(Base { address: Some("http://127.0.0.1:1".into()), ..Base::default() });
        shared.tools(tools_of(&[], std::slice::from_ref(&row), &[]));
        let before = shared.for_node(&row.id).unwrap();
        assert!(before.retention.is_default());
        row.retention = pill_proto::storage::NodeRetentionSettings { enabled: Some(false), harness_max_mb: Some(1024), ..Default::default() };
        let tools = tools_of(&[], std::slice::from_ref(&row), &[]);
        assert_eq!(tools[&row.id].retention, row.retention);
        assert_eq!(shared.tools(tools), std::slice::from_ref(&row.id), "a change of the node's tools");
        let after = shared.for_node(&row.id).unwrap();
        assert_eq!(after.retention, row.retention);
        assert_ne!(after.id, before.id);
        row.sandbox = Some("sbx_01JD0000000000000000000000".parse().unwrap());
        assert!(tools_of(&[], std::slice::from_ref(&row), &[]).get(&row.id).is_none_or(|tools| tools.retention.is_default()));
    }

    /// A Mac's Spotlight exclusions go out in its settings once its
    /// connection speaks of them, with the folders its projects have there
    /// while they are on; to no other machine, whatever its row holds.
    #[test]
    fn a_macs_spotlight_exclusions_go_out_with_its_settings() {
        let mut row: Node = serde_json::from_value(serde_json::json!({ "id": "nod_00000000000000000000000001", "name": "mac", "os": "macOS 27", "public_key": "sha256:00", "rev": 1, "created_rev": 1 })).unwrap();
        let other = NodeId::parse("nod_00000000000000000000000002").unwrap();
        let project = |n: u8, state: &str, folders: serde_json::Value| -> Project {
            serde_json::from_value(serde_json::json!({ "id": format!("prj_{n:026}"), "name": "p", "rank": "100000", "state": state, "settings": { "sent": { "folders": folders } }, "rev": 1, "created_rev": 1 })).unwrap()
        };
        let mut projects = vec![
            project(1, "active", serde_json::json!(["~/work/b", { "path": "/Volumes/Studio/a", "node": row.id }])),
            project(2, "paused", serde_json::json!(["~/work/b", { "path": "~/not-here", "node": other }])),
            project(3, "archived", serde_json::json!(["~/work/old"])),
        ];
        let shared = NodeSettings::new(Base { address: Some("http://127.0.0.1:1".into()), ..Base::default() });
        shared.tools(tools_of(&[], std::slice::from_ref(&row), &projects));
        shared.note_spotlight(&row.id, true);
        let before = shared.for_node(&row.id).unwrap();
        assert!(before.spotlight.is_default() && before.spotlight_project_folders.is_empty(), "never set: nothing, not even the folders");
        assert!(!shared.sends_project_folders());

        row.spotlight = pill_proto::spotlight::NodeSpotlightSettings { enabled: true, rev: 1, ..Default::default() };
        assert_eq!(shared.tools(tools_of(&[], std::slice::from_ref(&row), &projects)), std::slice::from_ref(&row.id));
        let on = shared.for_node(&row.id).unwrap();
        assert_eq!(on.spotlight, row.spotlight);
        assert_eq!(on.spotlight_project_folders, ["/Volumes/Studio/a", "~/work/b"], "each once, none of another machine's or an archived project's");
        assert!(shared.sends_project_folders());

        // On a Pill from before it: nothing of it, under another id.
        shared.note_spotlight(&row.id, false);
        let old = shared.for_node(&row.id).unwrap();
        assert!(old.spotlight.is_default() && old.spotlight_project_folders.is_empty());
        assert_ne!(old.id, on.id, "updated, it takes the settings as new ones");
        // A change of it alone is not sent there again, and one of anything
        // else is.
        row.spotlight.rev = 2;
        assert!(shared.tools(tools_of(&[], std::slice::from_ref(&row), &projects)).is_empty());
        row.remote_commands = !row.remote_commands;
        assert_eq!(shared.tools(tools_of(&[], std::slice::from_ref(&row), &projects)), std::slice::from_ref(&row.id));
        shared.note_spotlight(&row.id, true);

        projects[0].settings.sent.folders.clear();
        assert_eq!(shared.tools(tools_of(&[], std::slice::from_ref(&row), &projects)), std::slice::from_ref(&row.id), "a project's folder let go is a change of the Mac's settings");
        assert_eq!(shared.for_node(&row.id).unwrap().spotlight_project_folders, ["~/work/b"]);

        // Off again: said, its rev with it, so the Mac gives them back.
        row.spotlight = pill_proto::spotlight::NodeSpotlightSettings { rev: 2, ..Default::default() };
        shared.tools(tools_of(&[], std::slice::from_ref(&row), &projects));
        let off = shared.for_node(&row.id).unwrap();
        assert!(off.spotlight.rev == 2 && !off.spotlight.enabled && off.spotlight_project_folders.is_empty());

        row.spotlight.enabled = true;
        for (os, sandbox) in [("Ubuntu 24.04", None), ("", None), ("macOS 27", Some("sbx_01JD0000000000000000000000".parse().unwrap()))] {
            let row = Node { os: os.into(), sandbox, ..row.clone() };
            assert!(tools_of(&[], std::slice::from_ref(&row), &projects).get(&row.id).is_none_or(|tools| tools.spotlight.is_default() && tools.spotlight_project_folders.is_empty()), "{os:?}");
        }
        // An Agent-Managed Mac is no machine of the workspace's own.
        row.agent_managed = Some(serde_json::from_value(serde_json::json!({ "integration_id": "hetzner-cloud", "integration_name": "Hetzner Cloud", "profile_id": "ipf_01JD0000000000000000000000", "label": "Build Mac", "created_at": 1 })).unwrap());
        assert!(spotlight_of(&row).is_default() && tools_of(&[], std::slice::from_ref(&row), &projects)[&row.id].spotlight_project_folders.is_empty());
    }

    /// itm_01M9WJFWDFS60Y1ZD7Q7PFK1KP: a node's computer use turned off and
    /// on again (`A → B → A`) is sent under an id it never took before,
    /// though the settings are the very ones it took first: a node that
    /// passes over an id it noted done never drops the change back. With
    /// nothing changed between, a node is sent the same id again.
    #[test]
    fn settings_changed_back_come_under_a_new_id_and_unchanged_ones_under_the_same() {
        let shared = NodeSettings::new(Base { address: Some("http://127.0.0.1:1".into()), ..Base::default() });
        let node = NodeId::parse("nod_00000000000000000000000001").unwrap();
        let other = NodeId::parse("nod_00000000000000000000000002").unwrap();
        let tools = |pip: bool| NodeTools { computer_use: Some(pill_proto::cua::ComputerUseSettings { pip_enabled: pip, ..Default::default() }), ..NodeTools::default() };
        assert_eq!(shared.tools(HashMap::from([(node.clone(), tools(true))])), std::slice::from_ref(&node));
        let a = shared.for_node(&node).unwrap();
        assert!(a.id.starts_with("settings:"), "{}", a.id);
        assert_eq!(shared.for_node(&node), Some(a.clone()), "nothing changed: the same id");
        let other_before = shared.for_node(&other).unwrap();

        assert_eq!(shared.tools(HashMap::from([(node.clone(), tools(false))])), std::slice::from_ref(&node));
        let b = shared.for_node(&node).unwrap();
        assert_ne!(b.id, a.id);
        assert_eq!(shared.tools(HashMap::from([(node.clone(), tools(false))])), Vec::<NodeId>::new(), "the same tools again are no change");
        assert_eq!(shared.for_node(&node), Some(b.clone()));

        assert_eq!(shared.tools(HashMap::from([(node.clone(), tools(true))])), std::slice::from_ref(&node));
        let back = shared.for_node(&node).unwrap();
        assert_eq!(Settings { id: String::new(), ..back.clone() }, Settings { id: String::new(), ..a.clone() }, "the settings it took first");
        assert_ne!(back.id, a.id, "under an id it never took");
        assert_ne!(back.id, b.id);
        assert!(generation_of(&a) < generation_of(&b) && generation_of(&b) < generation_of(&back));
        assert_eq!(shared.for_node(&node), Some(back.clone()), "and the same id while nothing changes");
        // Another node's own tools changing leaves this one's id alone.
        assert_eq!(shared.for_node(&other), Some(other_before), "a node whose tools never changed keeps its id");

        // Its tools gone is a change too, and back again a new one still.
        assert_eq!(shared.tools(HashMap::new()), std::slice::from_ref(&node));
        let bare = shared.for_node(&node).unwrap();
        assert_ne!(bare.id, back.id);
        assert_eq!(shared.tools(HashMap::from([(node.clone(), tools(true))])), std::slice::from_ref(&node));
        assert_ne!(shared.for_node(&node).unwrap().id, back.id);
    }

    /// Every node's settings changed back (`A → B → A` on a harness's row)
    /// come under a new id too, for every node and for the welcome's.
    #[test]
    fn every_nodes_settings_changed_back_come_under_a_new_id() {
        let shared = NodeSettings::new(Base::default());
        let node = NodeId::parse("nod_00000000000000000000000001").unwrap();
        let a = shared.harnesses(vec![harness("a", &[("env.X", "1")])]).expect("they changed");
        assert_eq!(shared.current(), Some(a.clone()));
        let for_node = shared.for_node(&node).unwrap();
        assert_eq!(for_node.id, a.id, "a node with no tools of its own is sent every node's");
        let b = shared.harnesses(vec![harness("a", &[("env.X", "2")])]).expect("they changed");
        let back = shared.harnesses(vec![harness("a", &[("env.X", "1")])]).expect("changed back");
        assert_ne!(back.id, a.id);
        assert_ne!(back.id, b.id);
        assert_eq!(shared.current().unwrap().id, back.id);
        assert_eq!(shared.for_node(&node).unwrap().id, back.id);
        assert_eq!(shared.harnesses(vec![harness("a", &[("env.X", "1")])]), None, "the same rows: no change");
        assert_eq!(shared.current().unwrap().id, back.id);
    }

    /// `itm_01MAJ51SYTACMPM2HSX7HWZNTN`: a node's welcome reads its settings,
    /// and a harness's row changes before they are queued. The runner's,
    /// read after the change, wait for the welcome's: the node, which takes
    /// whichever come last, ends on the newer ones.
    #[test]
    fn settings_read_before_a_change_never_go_behind_those_read_after_it() {
        let shared = NodeSettings::new(Base::default());
        let row = |x: &str| vec![harness("a", &[("env.X", x)])];
        shared.harnesses(row("older"));
        let node = NodeId::parse("nod_00000000000000000000000001").unwrap();
        let outbox = Outbox::default();
        let (line, mut queued) = outbox.line();
        outbox.put(&node, 1, line);

        let (read, was_read) = std::sync::mpsc::channel();
        let (sent, was_sent) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|scope| {
            let (shared, outbox, node) = (&shared, &outbox, &node);
            let welcome = scope.spawn(move || {
                shared.send_as(outbox, node, Some(1), |settings| {
                    read.send(()).unwrap();
                    // The runner's go ahead here if anything lets them; held
                    // back, as they must be, they are waited for in vain.
                    let _ = was_sent.recv_timeout(std::time::Duration::from_millis(500));
                    settings
                })
            });
            was_read.recv().unwrap();
            assert!(shared.harnesses(row("newer")).is_some(), "a change waits for no send");
            assert!(shared.send(outbox, node));
            let _ = sent.send(());
            assert!(welcome.join().unwrap());
        });

        let mut got = Vec::new();
        while let Ok(out) = queued.try_recv() {
            let crate::outbox::Out::Frame(text) = out else { panic!("only frames were queued") };
            let Ok(HubFrame::Settings(settings)) = serde_json::from_str(&text) else { panic!("only settings were sent: {text}") };
            got.push(settings);
        }
        assert_eq!(got.iter().map(|settings| settings.harnesses[0].env["X"].as_str()).collect::<Vec<_>>(), ["older", "newer"]);
        assert!(generation_of(&got[0]) < generation_of(&got[1]));
        assert_eq!(got.last(), shared.for_node(&node).as_ref(), "it ends on the settings as they are");
    }

    /// `itm_01MATTQX7TDE2BF9QD68GKPEQZ`: a node's welcome reads what it is to
    /// install, and the harness's row names another version before that is
    /// queued. What the runner sends then, its settings and its orders, waits
    /// for the welcome's: the node is never ordered the older version last.
    #[test]
    fn orders_read_before_a_change_never_go_behind_those_read_after_it() {
        use pill_proto::wire::HarnessState;
        let shared = NodeSettings::new(Base::default());
        let row = |version: &str| vec![Harness { version: version.into(), ..harness("a", &[("env.X", version)]) }];
        shared.harnesses(row("1"));
        let node = NodeId::parse("nod_00000000000000000000000001").unwrap();
        shared.carried(&node, Carries { harnesses: vec![HarnessState { name: "a".into(), installed: false, version: None }], ..Carries::default() });
        let outbox = Outbox::default();
        let (line, mut queued) = outbox.line();
        outbox.put(&node, 1, line);

        let (read, was_read) = std::sync::mpsc::channel();
        let (sent, was_sent) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|scope| {
            let (shared, outbox, node) = (&shared, &outbox, &node);
            scope.spawn(move || {
                shared.send_orders_as(outbox, node, Some(1), |orders| {
                    read.send(()).unwrap();
                    // As for the settings above: waited for in vain.
                    let _ = was_sent.recv_timeout(std::time::Duration::from_millis(500));
                    orders
                });
            });
            was_read.recv().unwrap();
            assert!(shared.harnesses(row("2")).is_some(), "a change waits for no send");
            assert!(shared.send(outbox, node));
            shared.send_orders(outbox, node, None);
            let _ = sent.send(());
        });

        let mut got = Vec::new();
        while let Ok(out) = queued.try_recv() {
            let crate::outbox::Out::Frame(text) = out else { panic!("only frames were queued") };
            got.push(match serde_json::from_str(&text) {
                Ok(HubFrame::Harness(order)) => order.id,
                Ok(HubFrame::Settings(settings)) => format!("settings:{}", settings.harnesses[0].env["X"]),
                _ => panic!("only settings and orders were sent: {text}"),
            });
        }
        assert_eq!(got.len(), 3, "{got:?}");
        assert_eq!((got[0].as_str(), got[1].as_str()), ("harness:a:1", "settings:2"));
        assert!(got[2].starts_with("harness:a:2:at:"), "{got:?}");
    }

    /// `itm_01MAXAAWY5CSSZ6AVWQSHCN44W`: a harness's version changed and
    /// changed back (`A → B → A`) while a node still installs the first is
    /// ordered a third time under an id the node has not seen, or it would
    /// pass over it as the one under way and install `B` last. Nothing but
    /// such a change gives an order another id.
    #[test]
    fn a_version_changed_back_is_ordered_under_an_id_of_its_own() {
        use pill_proto::wire::HarnessState;
        let shared = NodeSettings::new(Base::default());
        let row = |version: &str, from: &str| Harness { version: version.into(), from: from.into(), ..harness("a", &[]) };
        let node = NodeId::parse("nod_00000000000000000000000001").unwrap();
        shared.carried(&node, Carries { harnesses: vec![HarnessState { name: "a".into(), installed: false, version: None }], ..Carries::default() });
        let ordered = |rows: Vec<Harness>| {
            shared.harnesses(rows);
            let orders = shared.orders(&node);
            assert_eq!(orders.len(), 1, "{orders:?}");
            assert_eq!(shared.orders(&node), orders, "sent again, it is the same order");
            orders.into_iter().next().unwrap()
        };
        let first = ordered(vec![row("latest", "")]);
        assert_eq!(first.id, "harness:a:latest");
        let second = ordered(vec![row("1.2.0", "")]);
        let third = ordered(vec![row("latest", "")]);
        assert_eq!((second.version.as_deref(), third.version.as_deref()), (Some("1.2.0"), None));
        assert!(first.id != second.id && first.id != third.id && second.id != third.id, "{first:?} {second:?} {third:?}");
        // Another setting of the row's, or the row gone and back, asks for
        // nothing new.
        let set = Harness { settings: harness("a", &[("env.X", "1")]).settings, ..row("latest", "") };
        assert_eq!(ordered(vec![set]), third);
        shared.harnesses(Vec::new());
        assert!(shared.orders(&node).is_empty());
        assert_eq!(ordered(vec![row("latest", "")]), third);
        // Where it comes from is part of what is asked.
        let elsewhere = ordered(vec![row("latest", "https://harnesses.example/a")]);
        let back = ordered(vec![row("latest", "")]);
        assert!(elsewhere.id != third.id && back.id != third.id && back.id != elsewhere.id, "{third:?} {elsewhere:?} {back:?}");
    }

    /// Orders go on the connection they are for alone, and one with nothing
    /// to install is sent none.
    #[test]
    fn orders_go_on_their_own_connection_alone() {
        use pill_proto::wire::HarnessState;
        let shared = NodeSettings::new(Base::default());
        shared.harnesses(vec![harness("a", &[])]);
        let node = NodeId::parse("nod_00000000000000000000000001").unwrap();
        let carries = |installed: bool| Carries { harnesses: vec![HarnessState { name: "a".into(), installed, version: None }], ..Carries::default() };
        let outbox = Outbox::default();
        let (line, mut queued) = outbox.line();
        outbox.put(&node, 2, line);
        shared.send_orders(&outbox, &node, Some(2));
        assert!(queued.try_recv().is_err(), "it has said nothing of what it carries");
        shared.carried(&node, carries(false));
        shared.send_orders(&outbox, &node, Some(1));
        assert!(queued.try_recv().is_err(), "a connection before this one");
        shared.send_orders(&outbox, &node, Some(2));
        assert!(queued.try_recv().is_ok());
        shared.carried(&node, carries(true));
        shared.send_orders(&outbox, &node, Some(2));
        assert!(queued.try_recv().is_err(), "it is installed");
    }

    /// A link there is nothing for is still sent an order it answers: the
    /// hub's waits, and no harness. One there is something for is sent that.
    #[test]
    fn a_link_with_nothing_of_its_own_is_sent_the_base() {
        let shared = NodeSettings::new(Base { idle_ms: Some(7), ..Base::default() });
        let link = NodeId::parse("nod_00000000000000000000000001").unwrap();
        let outbox = Outbox::default();
        let (line, mut queued) = outbox.line();
        outbox.put(&link, 1, line);
        let mut sent = || {
            assert!(shared.send_or_base(&outbox, &link, 1, |settings| Settings { id: "barrier".into(), ..settings }));
            let Ok(crate::outbox::Out::Frame(text)) = queued.try_recv() else { panic!("one frame is queued") };
            let Ok(HubFrame::Settings(settings)) = serde_json::from_str(&text) else { panic!("settings: {text}") };
            settings
        };
        assert_eq!(shared.for_node(&link), None);
        let base = sent();
        assert_eq!((base.id.as_str(), base.idle_ms, base.harnesses.len()), ("barrier", Some(7), 0));
        shared.harnesses(vec![harness("a", &[("env.X", "1")])]);
        assert_eq!(sent().harnesses.len(), 1);
        assert!(!shared.send_or_base(&outbox, &link, 2, |settings| settings), "another connection");
    }

    /// A hub that starts again takes its generations up from the wall
    /// clock: never at or below one an earlier run of it sent a node.
    #[test]
    fn a_hub_started_again_never_sends_an_id_of_an_earlier_run() {
        let before = wall_us();
        let shared = NodeSettings::new(Base { address: Some("http://127.0.0.1:1".into()), ..Base::default() });
        let first = shared.current().unwrap();
        assert!(generation_of(&first) >= before, "{} < {before}", first.id);
        // Strictly growing, even ahead of the clock (changes faster than it
        // ticks): never the same generation twice.
        let mut held = Held { generation: wall_us() + 60_000_000, ..Held::default() };
        let ahead = held.generation;
        assert_eq!(held.next_generation(), ahead + 1);
        assert_eq!(held.next_generation(), ahead + 2);
        // Behind the clock (a run started later): up to the clock.
        let mut later = Held::default();
        let now = wall_us();
        assert!(later.next_generation() >= now);
    }
}

/// A harness row's settings from a harness's default file: the same keys
/// [`table_of`] reads back. The file is data: `harness`, and any of `env`,
/// `files`, `models`, `model_in_run`, `model_in_run_as`, `sessions`, `setup`, `tools`, `home`, `account`, `version`.
/// Gives the harness's name, its version and its settings.
pub fn harness_defaults(file: &serde_json::Value) -> Option<(String, String, std::collections::BTreeMap<String, String>)> {
    let name = file["harness"].as_str().filter(|name| !name.trim().is_empty())?.to_owned();
    let mut settings = std::collections::BTreeMap::new();
    if let Some(env) = file["env"].as_object() {
        for (variable, value) in env {
            settings.insert(format!("env.{variable}"), value.as_str()?.to_owned());
        }
    }
    if let Some(files) = file["files"].as_array() {
        for one in files {
            settings.insert(format!("file.{}", one["path"].as_str()?), one["body"].as_str()?.to_owned());
        }
    }
    if let Some(models) = file["models"].as_object() {
        for (model, value) in models {
            settings.insert(format!("models.{model}"), value.as_str()?.to_owned());
        }
    }
    if let Some(on) = file["model_in_run"].as_bool() {
        settings.insert("model_in_run".into(), on.to_string());
    }
    if let Some(name) = file["model_in_run_as"].as_str() {
        settings.insert("model_in_run_as".into(), name.to_owned());
    }
    for key in ["sessions", "setup", "tools", "home", "account"] {
        if file[key].is_object() {
            settings.insert(key.into(), file[key].to_string());
        }
    }
    let version = file["version"].as_str().filter(|version| !version.trim().is_empty()).unwrap_or(LATEST).to_owned();
    Some((name, version, settings))
}

/// The row is only available: shipped as a default, and no member has
/// added it.
pub fn is_available(harness: &Harness) -> bool {
    harness.state == pill_proto::HarnessStatus::Available
}

/// The version a harness's row names when its defaults name none: the
/// newest, whichever that is when a node installs it.
pub const LATEST: &str = "latest";

/// The settings a shipped harness's defaults give it, by its name, from
/// `defaults` (a harness no longer supported has none). None where no
/// defaults file names it, or the defaults cannot be read.
pub fn shipped_settings(defaults: &crate::config::HarnessDefaults, name: &str) -> Option<BTreeMap<String, String>> {
    let name = name.trim();
    if name.is_empty() || pill_proto::api::harness_retired(name) {
        return None;
    }
    defaults.files().ok()?.into_iter().find_map(|(_, text)| {
        let file = serde_json::from_str::<serde_json::Value>(&text).ok()?;
        let (found, _, settings) = harness_defaults(&file)?;
        (found == name).then_some(settings)
    })
}

/// What a row of a shipped harness that holds nothing of its own (no
/// settings, and no source of its own in `from`) is given: the shipped
/// settings whole, as a row seeded from them has. A harness added bare
/// (`harness.add` with no settings, and no row it was available in) would
/// otherwise never run with its home, tools or install, which the
/// upgrades ([`harness_upgrades`]) only ever add to a row that has them.
/// A row with any setting of its own, or a source of its own, is a
/// member's: none.
pub fn bare_row_hydration(have: &BTreeMap<String, String>, from: &str, shipped: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    if !have.is_empty() || !from.trim().is_empty() {
        return BTreeMap::new();
    }
    shipped.iter().filter(|(_, value)| !value.is_empty()).map(|(key, value)| (key.clone(), value.clone())).collect()
}

/// Whether a `harness.add` finds nothing of a member's in `row`, the
/// record's row of the harness it names: no row (never added, or removed),
/// or one only available that holds no setting and no source of its own.
/// An available row with settings keeps them (the record puts an add's
/// beneath none of them, but over them all), and an added one is refused.
pub fn harness_add_finds_bare(row: Option<&Harness>) -> bool {
    row.is_none_or(|row| row.state == pill_proto::HarnessStatus::Available && row.settings.is_empty() && row.from.trim().is_empty())
}

/// A member's `harness.add` of a shipped harness with no source of its own
/// (`from`), where the record holds nothing of a member's for it
/// (`finds_bare`, [`harness_add_finds_bare`]): the shipped settings beneath
/// those given (each given one, even an empty one, stays as given). An add
/// with a source of its own, or where the record holds a member's row, is
/// left as it is. Whether it changed.
pub fn hydrate_harness_add(add: &mut pill_proto::command::HarnessAdd, finds_bare: bool, shipped: Option<&BTreeMap<String, String>>) -> bool {
    if !finds_bare || !add.from.trim().is_empty() {
        return false;
    }
    let Some(shipped) = shipped else { return false };
    let mut settings: BTreeMap<String, String> = shipped.iter().filter(|(_, value)| !value.is_empty()).map(|(key, value)| (key.clone(), value.clone())).collect();
    settings.extend(add.settings.iter().map(|(key, value)| (key.clone(), value.clone())));
    if settings == add.settings {
        return false;
    }
    add.settings = settings;
    true
}


/// Where Codex reads its settings, as its row names the file.
const CODEX_CONFIG: &str = "file.{home}/config.toml";
/// The line Codex's `config.toml` began with until the model was given on
/// each run (`model_in_run`).
const MODEL_LINE: &str = "model = \"{models.default}\"\n";
/// Codex's `config.toml` as it shipped before its analytics, feedback and
/// telemetry were switched off.
const CODEX_CONFIG_FIRST: &str = "model = \"{models.default}\"\nmodel_provider = \"pill\"\nmodel_reasoning_effort = \"low\"\nservice_tier = \"default\"\n\n[model_providers.pill]\nname = \"OpenAI\"\nbase_url = \"{address}/v1\"\nenv_key = \"PILL_MODEL_KEY\"\nwire_api = \"responses\"\nrequires_openai_auth = false\nsupports_websockets = false\n";

/// Codex's `config.toml` and `account` as they shipped with telemetry off,
/// before the built-ins that compete with pill (its goals, memories,
/// plugin suggestions and the plugins that draw, publish or manage plugins
/// outside pill) were switched off.
const CODEX_CONFIG_BUILT_INS_ON: &str = "model_provider = \"pill\"\nmodel_reasoning_effort = \"low\"\nservice_tier = \"default\"\ncheck_for_update_on_startup = false\n\n[analytics]\nenabled = false\n\n[feedback]\nenabled = false\n\n[otel]\nexporter = \"none\"\nlog_user_prompt = false\n\n[model_providers.pill]\nname = \"OpenAI\"\nbase_url = \"{address}/v1\"\nenv_key = \"PILL_MODEL_KEY\"\nwire_api = \"responses\"\nrequires_openai_auth = false\nsupports_websockets = false\n";
const CODEX_ACCOUNT_BUILT_INS_ON: &str = r#"{"drop_env":["PILL_MODEL_KEY"],"files":[{"path":"{home}/config.toml","body":"model_provider = \"openai\"\ncli_auth_credentials_store = \"file\"\nforced_login_method = \"chatgpt\"\nmodel_reasoning_effort = \"low\"\nservice_tier = \"default\"\ncheck_for_update_on_startup = false\n\n[analytics]\nenabled = false\n\n[feedback]\nenabled = false\n\n[otel]\nexporter = \"none\"\nlog_user_prompt = false\n"}]}"#;

/// Codex's `config.toml` and `account` as they shipped with its competing
/// built-ins off, before `model_reasoning_effort = "low"` was taken out of
/// them: a thread's effort is now its role's or its own, given on each
/// turn, and Codex's own default where it has none.
const CODEX_CONFIG_EFFORT_LOW: &str = "model_provider = \"pill\"\nmodel_reasoning_effort = \"low\"\nservice_tier = \"default\"\ncheck_for_update_on_startup = false\n\n[analytics]\nenabled = false\n\n[feedback]\nenabled = false\n\n[otel]\nexporter = \"none\"\nlog_user_prompt = false\n\n[features]\ngoals = false\nmemories = false\ntool_suggest = false\n\n[memories]\ngenerate_memories = false\nuse_memories = false\n\n[plugins.\"visualize@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"visualize@openai-bundled\"]\nenabled = false\n\n[plugins.\"sites@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"sites@openai-bundled\"]\nenabled = false\n\n[plugins.\"pages@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"work-pets@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"plugin-management@openai-curated-remote\"]\nenabled = false\n\n[apps.connector_openai_visualize]\nenabled = false\n\n[apps.connector_20205bf7d4e99a89d7154bb849718324]\nenabled = false\n\n[apps.connector_openai_pages]\nenabled = false\n\n[apps.connector_openai_chatgpt_pets]\nenabled = false\n\n[apps.connector_openai_plugin_management]\nenabled = false\n\n[model_providers.pill]\nname = \"OpenAI\"\nbase_url = \"{address}/v1\"\nenv_key = \"PILL_MODEL_KEY\"\nwire_api = \"responses\"\nrequires_openai_auth = false\nsupports_websockets = false\n";
const CODEX_ACCOUNT_EFFORT_LOW: &str = r#"{"drop_env":["PILL_MODEL_KEY"],"files":[{"path":"{home}/config.toml","body":"model_provider = \"openai\"\ncli_auth_credentials_store = \"file\"\nforced_login_method = \"chatgpt\"\nmodel_reasoning_effort = \"low\"\nservice_tier = \"default\"\ncheck_for_update_on_startup = false\n\n[analytics]\nenabled = false\n\n[feedback]\nenabled = false\n\n[otel]\nexporter = \"none\"\nlog_user_prompt = false\n\n[features]\ngoals = false\nmemories = false\ntool_suggest = false\n\n[memories]\ngenerate_memories = false\nuse_memories = false\n\n[plugins.\"visualize@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"visualize@openai-bundled\"]\nenabled = false\n\n[plugins.\"sites@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"sites@openai-bundled\"]\nenabled = false\n\n[plugins.\"pages@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"work-pets@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"plugin-management@openai-curated-remote\"]\nenabled = false\n\n[apps.connector_openai_visualize]\nenabled = false\n\n[apps.connector_20205bf7d4e99a89d7154bb849718324]\nenabled = false\n\n[apps.connector_openai_pages]\nenabled = false\n\n[apps.connector_openai_chatgpt_pets]\nenabled = false\n\n[apps.connector_openai_plugin_management]\nenabled = false\n"}]}"#;

/// Codex's `config.toml` as it shipped (for `codex` and `codex-security`
/// alike) before `request_max_retries = 0` was added to its pill provider:
/// Codex 0.178.0 ignores `x-should-retry: false` and nests its request
/// retries inside its stream retries, sending pill-router's deterministic
/// empty-completion 502 up to 30 times a turn.
const CODEX_CONFIG_REQUEST_RETRIES_DEFAULT: &str = "model_provider = \"pill\"\nservice_tier = \"default\"\ncheck_for_update_on_startup = false\n\n[analytics]\nenabled = false\n\n[feedback]\nenabled = false\n\n[otel]\nexporter = \"none\"\nlog_user_prompt = false\n\n[features]\ngoals = false\nmemories = false\ntool_suggest = false\n\n[memories]\ngenerate_memories = false\nuse_memories = false\n\n[plugins.\"visualize@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"visualize@openai-bundled\"]\nenabled = false\n\n[plugins.\"sites@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"sites@openai-bundled\"]\nenabled = false\n\n[plugins.\"pages@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"work-pets@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"plugin-management@openai-curated-remote\"]\nenabled = false\n\n[apps.connector_openai_visualize]\nenabled = false\n\n[apps.connector_20205bf7d4e99a89d7154bb849718324]\nenabled = false\n\n[apps.connector_openai_pages]\nenabled = false\n\n[apps.connector_openai_chatgpt_pets]\nenabled = false\n\n[apps.connector_openai_plugin_management]\nenabled = false\n\n[model_providers.pill]\nname = \"OpenAI\"\nbase_url = \"{address}/v1\"\nenv_key = \"PILL_MODEL_KEY\"\nwire_api = \"responses\"\nrequires_openai_auth = false\nsupports_websockets = false\n";

/// Codex's `config.toml` and `account` as they shipped with no effort named
/// and `request_max_retries = 0` under its pill provider, before its remote
/// feature gates were switched off (`[features]`: from Codex 0.180.0 they
/// are on unless the config says otherwise, and fetch flag values from a
/// third-party feature-flag service).
const CODEX_CONFIG_GATES_ON: &str = "model_provider = \"pill\"\nservice_tier = \"default\"\ncheck_for_update_on_startup = false\n\n[analytics]\nenabled = false\n\n[feedback]\nenabled = false\n\n[otel]\nexporter = \"none\"\nlog_user_prompt = false\n\n[features]\ngoals = false\nmemories = false\ntool_suggest = false\n\n[memories]\ngenerate_memories = false\nuse_memories = false\n\n[plugins.\"visualize@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"visualize@openai-bundled\"]\nenabled = false\n\n[plugins.\"sites@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"sites@openai-bundled\"]\nenabled = false\n\n[plugins.\"pages@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"work-pets@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"plugin-management@openai-curated-remote\"]\nenabled = false\n\n[apps.connector_openai_visualize]\nenabled = false\n\n[apps.connector_20205bf7d4e99a89d7154bb849718324]\nenabled = false\n\n[apps.connector_openai_pages]\nenabled = false\n\n[apps.connector_openai_chatgpt_pets]\nenabled = false\n\n[apps.connector_openai_plugin_management]\nenabled = false\n\n[model_providers.pill]\nname = \"OpenAI\"\nbase_url = \"{address}/v1\"\nenv_key = \"PILL_MODEL_KEY\"\nwire_api = \"responses\"\nrequires_openai_auth = false\nsupports_websockets = false\nrequest_max_retries = 0\n";
const CODEX_ACCOUNT_GATES_ON: &str = r#"{"drop_env":["PILL_MODEL_KEY"],"files":[{"path":"{home}/config.toml","body":"model_provider = \"openai\"\ncli_auth_credentials_store = \"file\"\nforced_login_method = \"chatgpt\"\nservice_tier = \"default\"\ncheck_for_update_on_startup = false\n\n[analytics]\nenabled = false\n\n[feedback]\nenabled = false\n\n[otel]\nexporter = \"none\"\nlog_user_prompt = false\n\n[features]\ngoals = false\nmemories = false\ntool_suggest = false\n\n[memories]\ngenerate_memories = false\nuse_memories = false\n\n[plugins.\"visualize@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"visualize@openai-bundled\"]\nenabled = false\n\n[plugins.\"sites@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"sites@openai-bundled\"]\nenabled = false\n\n[plugins.\"pages@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"work-pets@openai-curated-remote\"]\nenabled = false\n\n[plugins.\"plugin-management@openai-curated-remote\"]\nenabled = false\n\n[apps.connector_openai_visualize]\nenabled = false\n\n[apps.connector_20205bf7d4e99a89d7154bb849718324]\nenabled = false\n\n[apps.connector_openai_pages]\nenabled = false\n\n[apps.connector_openai_chatgpt_pets]\nenabled = false\n\n[apps.connector_openai_plugin_management]\nenabled = false\n"}]}"#;

/// The `[features]` line before those that switched off the built-ins Codex
/// 0.177 turned on, in each of its shipped configs.
const CODEX_FEATURES_BEFORE_GATES: &str = "tool_suggest = false\n";

/// One of Codex's `config.toml` bodies from before its remote feature gates
/// were switched off (`before`: [`CODEX_CONFIG_GATES_ON`], or its account's)
/// with the one line that switches them off: as it shipped next, before the
/// built-ins Codex 0.177 turned on that compete with pill (its pets and pet
/// creation, and importing another agent's memories into its own) were
/// switched off. The line is read from `shipped`, today's config: only
/// Codex's harness file may name the service behind those gates. None: a
/// shipped config without it.
fn with_gates_off(before: &str, shipped: &str) -> Option<String> {
    let line = shipped.lines().find(|line| line.ends_with(GATES_OFF))?;
    Some(before.replacen(CODEX_FEATURES_BEFORE_GATES, &format!("{CODEX_FEATURES_BEFORE_GATES}{line}\n"), 1))
}

/// How the line that switches Codex's remote feature gates off ends, in its
/// shipped configs.
const GATES_OFF: &str = "_gates = false";

/// The name of the switch for Codex's remote feature gates, read from
/// `shipped`, today's config, as [`with_gates_off`] reads its line.
fn gates_switch(shipped: &str) -> Option<&str> {
    shipped.lines().find(|line| line.ends_with(GATES_OFF))?.split(" = ").next()
}

/// A Codex `config.toml` a member changed (`body`) with its remote feature
/// gates switched off under `[features]`, where it says nothing of them:
/// from Codex 0.180.0 a config that is silent has them on, and they fetch
/// from a third party, which only the member may choose. The rest stays as
/// they wrote it: a `[features]` it lacks goes last, after any comments the
/// file ends with. None: nothing to add (the config says on or off itself,
/// or `shipped` names no switch). An error: why `body` cannot be checked,
/// in words that quote none of it (it may hold a key).
fn with_gates_unsaid_off(body: &str, shipped: &str) -> Result<Option<String>, String> {
    let Some(switch) = gates_switch(shipped) else { return Ok(None) };
    if body.starts_with(pill_proto::wire::VERBATIM) {
        return Err(format!("it begins with `{}`", pill_proto::wire::VERBATIM));
    }
    let mut config: toml_edit::DocumentMut = body.parse().map_err(|err: toml_edit::TomlError| {
        let line = err.span().and_then(|at| body.get(..at.start)).map(|before| before.matches('\n').count() + 1);
        line.map_or_else(|| err.message().to_owned(), |line| format!("line {line}: {}", err.message()))
    })?;
    if !config.contains_key("features") {
        let mut features = toml_edit::Table::new();
        // Last, wherever the tables before it were written.
        features.set_position(Some(isize::MAX));
        let ending = config.trailing().as_str().unwrap_or_default().to_owned();
        if !ending.trim().is_empty() {
            let gap = if ending.ends_with("\n\n") { "" } else if ending.ends_with('\n') { "\n" } else { "\n\n" };
            features.decor_mut().set_prefix(format!("{ending}{gap}"));
            config.set_trailing("");
        }
        config.insert("features", toml_edit::Item::Table(features));
    }
    let features = config.get_mut("features").and_then(toml_edit::Item::as_table_like_mut).ok_or("its `features` is not a table")?;
    if features.contains_key(switch) {
        return Ok(None);
    }
    features.insert(switch, toml_edit::value(false));
    Ok(Some(config.to_string()))
}

/// The settings of a Codex row that hold a `config.toml`, each with what a
/// member knows it by: its config, and how it runs on a sign-in.
const CODEX_CONFIGS: [(&str, &str); 2] = [(CODEX_CONFIG, "config.toml"), ("account", "account config.toml")];

/// One of [`CODEX_CONFIGS`] (`key`) as a member has it (`value`), with its
/// `config.toml`'s remote feature gates switched off where it says nothing
/// of them ([`with_gates_unsaid_off`]). None: nothing to add, as for an
/// empty value (it takes the setting out) or an account with no
/// `config.toml` of its own (it runs on the config).
fn codex_setting_gates_off(key: &str, value: &str, shipped: &str) -> Result<Option<String>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    if key != "account" {
        return with_gates_unsaid_off(value, shipped);
    }
    let mut unread = None;
    let off = with_account_config(value, |body| with_gates_unsaid_off(body, shipped).unwrap_or_else(|why| {
        unread = Some(why);
        None
    }));
    unread.map_or(Ok(off), Err)
}

/// What to say of each `config.toml` in the `settings` of the harness
/// `name` that cannot be checked for Codex's remote feature gates, so that
/// they may be on with nobody told: one line each, quoting none of it.
/// Empty for any other harness, and where `shipped` names no switch.
pub fn codex_gates_unread(name: &str, settings: &BTreeMap<String, String>, shipped: &BTreeMap<String, String>) -> Vec<String> {
    let Some(now) = shipped.get(CODEX_CONFIG).filter(|_| name == "codex") else { return Vec::new() };
    let Some(switch) = gates_switch(now) else { return Vec::new() };
    let unread = |(key, called): (&str, &str)| {
        let why = codex_setting_gates_off(key, settings.get(key)?, now).err()?;
        Some(format!("harness codex's {called} could not be checked for its remote feature gates ({why}): ChatGPT has them on unless it says `{switch} = false` under `[features]`"))
    };
    CODEX_CONFIGS.into_iter().filter_map(unread).collect()
}

/// A `harness.set` of Codex's `config.toml`, or its account's, with its
/// remote feature gates switched off where the one saved says nothing of
/// them: from the save on, not from the hub's next start
/// ([`harness_upgrades`]). Every other setting, and any other harness's, is
/// left as given. Whether it changed.
pub fn switch_codex_gates_off(set: &mut pill_proto::command::HarnessSet, shipped: &BTreeMap<String, String>) -> bool {
    let Some(now) = shipped.get(CODEX_CONFIG).filter(|_| set.harness == "codex") else { return false };
    let mut changed = false;
    for (key, _) in CODEX_CONFIGS {
        if let Some(value) = set.settings.get_mut(key) {
            if let Ok(Some(off)) = codex_setting_gates_off(key, value, now) {
                *value = off;
                changed = true;
            }
        }
    }
    changed
}

/// What of a harness row's settings is brought up to the defaults it ships
/// with now, for a row a hub seeded before them: only settings that are
/// missing, or that are still exactly what an earlier hub shipped. A setting
/// a member changed is never touched, with one exception: what a harness
/// needs to run is added where it is missing, even where a member took it
/// out (where its tools read a project's skills, `with_project_skills`; the
/// keys its shipped MCP file must hold at its top, `with_mcp_defaults`, only
/// where the row's MCP file is still the shipped one; the folders its home
/// is made with, `with_home_dirs`; the versions its setup passes over,
/// `with_unsupported`; where Antigravity's runs' usage is read,
/// `with_antigravity_usage_in`), as is the switch that keeps Codex from
/// fetching feature flags from a third party (`with_gates_unsaid_off`) and
/// the list that keeps OpenCode's runs through the gateway on its providers
/// (`with_gateway_providers_alone`, in place of one of a member's own), and
/// nothing else of that setting changes,
/// save that `with_antigravity_usage_in` also brings an Antigravity
/// `sessions` whose folder is still the first shipped one up to today's
/// (its folder and `folder_else`, as below). Empty: nothing to change.
///
/// - `codex`: its `config.toml` as shipped before the model was given on
///   each run becomes today's (no `model` line), with `model_in_run`; its
///   `account` (how it runs on a sign-in) is added where missing, and the
///   earlier shipped one is replaced, in the same shape as its config.
/// - `antigravity`: `model_in_run`, so the thread's model reaches it, where
///   the row has none (an earlier hub shipped none; a member's `false` is
///   kept); its `sessions`, where a row an earlier hub seeded has none
///   (where it has them but names no `usage_in` or `place_in`, the shipped
///   `usage_in` is added so its runs' usage is read, and where its folder
///   is still the first shipped one, ACP's alone, today's CLI folder and
///   `folder_else`; the rest of its shape, and a member's own `usage_in`,
///   `place_in` or folder, stay); and
///   its API route (agy's gateway sign-in: the gateway's
///   address, the thread's token and its provider's models, its
///   `settings.json`, and the `account` that drops them), where its
///   `account` is still one shipped before: the empty one, or the one of
///   the Gemini API key route, whose key and base URL go. Its
///   `settings.json` and account still as shipped before agy's own artifact
///   review gate was turned off become today's. Its `home` is given the
///   folders shipped since it was seeded (agy's `antigravity-cli/skills`,
///   its commands' default working folder, which the node makes
///   read-only), the row's own kept; and its `env`'s
///   `AGY_CLI_DISABLE_AUTO_UPDATE` where it has none or still the `"1"`
///   shipped before, which agy 1.6.1 and earlier ignore, as `"true"` (a
///   member's own value stays).
/// - `codex`, again: its config and account still as shipped before the
///   built-ins that compete with pill were switched off, or still as
///   shipped with `model_reasoning_effort = "low"` (before a thread's
///   effort was left to its role, its own, or Codex's default), or still as
///   shipped before Codex 0.177's pets, pet creation and import of another
///   agent's memories were switched off, become
///   today's (with the model line kept where a member turned
///   `model_in_run` off). A config or account a member changed (their own
///   effort, their own provider, their own `[features]`) stays theirs, with
///   its remote feature gates switched off where it says nothing of them
///   (a member's own word on them, on or off, stays). Its
///   config still as shipped before `request_max_retries = 0` (pill-router's
///   empty-completion 502 sent up to 30 times a turn), or its config and
///   account still as shipped before its remote feature gates were
///   switched off (on by default from Codex 0.180.0), become today's in
///   the same way.
/// - `codex-security`: its config still exactly as shipped before
///   `request_max_retries = 0` becomes today's; a member's own stays.
/// - `claude-code`: its `settings.json` still as first shipped becomes
///   today's (its competing built-ins off), with the variable that keeps
///   its official plugin marketplace from being added. The variables
///   shipped since (`CLAUDE_LATER_KEYS`: restoring a damaged
///   `.claude.json` from its newest backup) where the row has none; a
///   member's own value (`"0"`) stays.
/// - `pi`: a row seeded before Pi's defaults shipped (no gateway in its
///   environment) is given what it lacks of them; pill's extension is
///   brought up to date where the row's copy still carries its
///   `// pill-extension:` line (a member's own copy, the line taken out,
///   stays theirs).
/// - `muse`: its install run through `bash` where it is still the earlier
///   `| sh` one, which fails where `/bin/sh` is dash; the rest of its
///   `setup` stays as the row has it. Its tools' `mcp.defaults`
///   (`schema_version: 1`, without which Muse 1.4.28 reads none of its
///   `settings.json`) where the row's lack them (`with_mcp_defaults`). Its
///   API route (`META_API_KEY`, `MUSE_WEB_SEARCH_MODE`, the `settings.json`
///   naming the gateway, and the account that drops them) all at once, and
///   only to a row an earlier hub seeded with its own home, holding none of
///   them. The settings shipped since (`MUSE_LATER_KEYS`: its telemetry
///   and contributor mode off, and `model_in_run`, so the thread's model
///   reaches it) where the row has none; a member's own value stays.
/// - `opencode`: only OpenCode 2.x runs. Its install (`run` and
///   `run_version`), each where still an earlier one, which installs 1.x
///   (or refuses 2.x's pre-releases); the versions its runs no longer take
///   (`setup.unsupported`) where it names none or still the one shipped
///   when OpenCode 1 alone was passed over (now everything before 2.3.1,
///   which knows `compaction.background`); `OPENCODE_DISABLE_CLAUDE_CODE`
///   where the row has none, so it reads none of Claude Code's `CLAUDE.md`
///   (a member's own value stays); in the config its home names, the
///   gateway's providers shipped since, and `enabled_providers` naming the
///   gateway's alone, whatever it said (a provider of a member's own is
///   added in Pill, never there; its account's config stays as it is); and
///   its `sessions` where
///   still an earlier one (1.x's, read through commands 2.x no longer has,
///   or 2.x's through its background service), or where a row seeded
///   before they were read has none.
pub fn harness_upgrades(name: &str, have: &BTreeMap<String, String>, shipped: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    match name {
        "codex" => {
            let mut in_run = have.get("model_in_run").map(String::as_str) == Some("true");
            let ships_in_run = shipped.get("model_in_run").map(String::as_str) == Some("true");
            // A config with no model line needs the model given on each
            // run: never where a member set `model_in_run` otherwise.
            let may_run_in = ships_in_run && (in_run || !have.contains_key("model_in_run"));
            if let Some(new) = shipped.get(CODEX_CONFIG).filter(|_| may_run_in) {
                let current = have.get(CODEX_CONFIG);
                let earlier = [
                    format!("{MODEL_LINE}{new}"),
                    CODEX_CONFIG_FIRST.to_owned(),
                    format!("{MODEL_LINE}{CODEX_CONFIG_BUILT_INS_ON}"),
                    CODEX_CONFIG_BUILT_INS_ON.to_owned(),
                    format!("{MODEL_LINE}{CODEX_CONFIG_EFFORT_LOW}"),
                    CODEX_CONFIG_EFFORT_LOW.to_owned(),
                    format!("{MODEL_LINE}{CODEX_CONFIG_REQUEST_RETRIES_DEFAULT}"),
                    CODEX_CONFIG_REQUEST_RETRIES_DEFAULT.to_owned(),
                    format!("{MODEL_LINE}{CODEX_CONFIG_GATES_ON}"),
                    CODEX_CONFIG_GATES_ON.to_owned(),
                ];
                let pets_on = with_gates_off(CODEX_CONFIG_GATES_ON, new);
                let was_pets_on = |config: &str| pets_on.as_deref().is_some_and(|pets_on| config.strip_prefix(MODEL_LINE).unwrap_or(config) == pets_on);
                let upgraded = current.is_some_and(|config| config != new && (earlier.contains(config) || was_pets_on(config)));
                if upgraded {
                    out.insert(CODEX_CONFIG.to_owned(), new.clone());
                }
                if !in_run && (upgraded || current == Some(new)) {
                    out.insert("model_in_run".to_owned(), "true".to_owned());
                    in_run = true;
                }
            } else if let Some(new) = shipped.get(CODEX_CONFIG) {
                // A member turned `model_in_run` off: the config keeps
                // naming the model, and is otherwise brought up to today's.
                let earlier = [
                    format!("{MODEL_LINE}{CODEX_CONFIG_BUILT_INS_ON}"),
                    format!("{MODEL_LINE}{CODEX_CONFIG_EFFORT_LOW}"),
                    format!("{MODEL_LINE}{CODEX_CONFIG_REQUEST_RETRIES_DEFAULT}"),
                    format!("{MODEL_LINE}{CODEX_CONFIG_GATES_ON}"),
                ];
                let pets_on = with_gates_off(CODEX_CONFIG_GATES_ON, new).map(|pets_on| format!("{MODEL_LINE}{pets_on}"));
                let today = format!("{MODEL_LINE}{new}");
                if have.get(CODEX_CONFIG).is_some_and(|config| *config != today && (earlier.contains(config) || pets_on.as_ref() == Some(config))) {
                    out.insert(CODEX_CONFIG.to_owned(), today);
                }
            }
            if let Some(account) = shipped.get("account") {
                // The shipped account as it was while the config named the
                // model: what a row that still does gets, and what an
                // earlier hub put in.
                let earlier = with_model_line(account);
                // The one shipped before Codex 0.177's pets were switched off.
                let pets_on = shipped.get(CODEX_CONFIG).and_then(|now| with_account_config(CODEX_ACCOUNT_GATES_ON, |body| with_gates_off(body, now)));
                let pets_on_named = pets_on.as_deref().and_then(with_model_line);
                match have.get("account") {
                    None => {
                        let add = if in_run { Some(account.clone()) } else { earlier };
                        if let Some(add) = add {
                            out.insert("account".to_owned(), add);
                        }
                    }
                    Some(current) if in_run && !same_json(current, account) && {
                        let before = [
                            earlier.clone(),
                            Some(CODEX_ACCOUNT_BUILT_INS_ON.to_owned()),
                            with_model_line(CODEX_ACCOUNT_BUILT_INS_ON),
                            Some(CODEX_ACCOUNT_EFFORT_LOW.to_owned()),
                            with_model_line(CODEX_ACCOUNT_EFFORT_LOW),
                            Some(CODEX_ACCOUNT_GATES_ON.to_owned()),
                            with_model_line(CODEX_ACCOUNT_GATES_ON),
                            pets_on.clone(),
                            pets_on_named.clone(),
                        ];
                        before.iter().flatten().any(|before| same_json(current, before))
                    } =>
                    {
                        out.insert("account".to_owned(), account.clone());
                    }
                    Some(current)
                        if !in_run
                            && !earlier.as_deref().is_some_and(|earlier| same_json(current, earlier))
                            && [with_model_line(CODEX_ACCOUNT_BUILT_INS_ON), with_model_line(CODEX_ACCOUNT_EFFORT_LOW), with_model_line(CODEX_ACCOUNT_GATES_ON), pets_on_named.clone()]
                                .iter()
                                .flatten()
                                .any(|before| same_json(current, before)) =>
                    {
                        if let Some(earlier) = earlier {
                            out.insert("account".to_owned(), earlier);
                        }
                    }
                    Some(_) => {}
                }
            }
            // What is left is a member's own, and stays so, but for the
            // remote feature gates where it says nothing of them.
            if let Some(now) = shipped.get(CODEX_CONFIG) {
                // One that cannot be checked stays, and is said
                // (`codex_gates_unread`).
                for (key, _) in CODEX_CONFIGS {
                    if out.contains_key(key) {
                        continue;
                    }
                    if let Some(Ok(Some(off))) = have.get(key).map(|value| codex_setting_gates_off(key, value, now)) {
                        out.insert(key.to_owned(), off);
                    }
                }
            }
        }
        "codex-security" => {
            // Its `config.toml` still exactly as shipped before
            // `request_max_retries = 0`: today's. A member's own stays.
            if let Some(new) = shipped.get(CODEX_CONFIG) {
                if have.get(CODEX_CONFIG).is_some_and(|config| config != new && config == CODEX_CONFIG_REQUEST_RETRIES_DEFAULT) {
                    out.insert(CODEX_CONFIG.to_owned(), new.clone());
                }
            }
        }
        "antigravity" => {
            if let (None, Some(on)) = (have.get("model_in_run"), shipped.get("model_in_run").filter(|on| on.as_str() == "true")) {
                out.insert("model_in_run".to_owned(), on.clone());
            }
            // Its API route: agy's own gateway sign-in (`auth.type:
            // gateway`) with the gateway's address, the thread's token and
            // its provider's models; on its account, none of it. Brought in
            // together, and only where its `account` is still one an
            // earlier hub shipped (none, the empty one, or the one that
            // dropped the Gemini API key route): an account a member wrote
            // is theirs, and the API settings without the account that
            // drops them would break it. The Gemini API key route an
            // earlier hub shipped goes, where it is still as shipped.
            let earlier_account = match have.get("account") {
                None => true,
                Some(account) => same_json(account, "{}") || ANTIGRAVITY_EARLIER_ACCOUNTS.iter().any(|earlier| same_json(account, earlier)),
            };
            if let Some(account) = shipped.get("account").filter(|account| earlier_account && !same_json(account, "{}")) {
                if !have.get("account").is_some_and(|have| same_json(have, account)) {
                    out.insert("account".to_owned(), account.clone());
                }
                // Key by key: a row an earlier hub seeded with some of them
                // gets the ones it lacks.
                for key in ANTIGRAVITY_API_KEYS {
                    let earlier = have.get(*key).is_none_or(|value| *key == ANTIGRAVITY_SETTINGS && value == ANTIGRAVITY_GEMINI_KEY_SETTINGS);
                    if let (true, Some(value)) = (earlier, shipped.get(*key)) {
                        if have.get(*key) != Some(value) {
                            out.insert((*key).to_owned(), value.clone());
                        }
                    }
                }
                for (key, value) in ANTIGRAVITY_GEMINI_KEY_ENV {
                    if have.get(*key).is_some_and(|have| have == value) && !shipped.contains_key(*key) {
                        // An empty value takes the setting away.
                        out.insert((*key).to_owned(), String::new());
                    }
                }
            }
            // Its sessions, read since the hub knew where agy keeps them: a
            // row an earlier hub seeded (its tools, and no sessions) is
            // given them. A row given them before its runs' usage was read
            // from them gets where that is (`usage_in`) unless it names its
            // own, and today's folders where its are still the first
            // shipped; the rest of its shape stays.
            if let (None, true, Some(now)) = (have.get("sessions"), have.contains_key("tools"), shipped.get("sessions")) {
                out.insert("sessions".to_owned(), now.clone());
            } else if let Some(sessions) = with_antigravity_usage_in(have.get("sessions"), shipped.get("sessions")) {
                out.insert("sessions".to_owned(), sessions);
            }
            // Its `settings.json` and its account's, each still as shipped
            // before agy's own artifact review was left to pill's: today's.
            if let (Some(current), Some(now)) = (have.get(ANTIGRAVITY_SETTINGS), shipped.get(ANTIGRAVITY_SETTINGS)) {
                if current == ANTIGRAVITY_SETTINGS_REVIEW_ON && current != now && !out.contains_key(ANTIGRAVITY_SETTINGS) {
                    out.insert(ANTIGRAVITY_SETTINGS.to_owned(), now.clone());
                }
            }
            if let (Some(current), Some(now)) = (have.get("account"), shipped.get("account")) {
                if [ANTIGRAVITY_ACCOUNT_REVIEW_ON, ANTIGRAVITY_ACCOUNT_GATEWAY_TIERS].iter().any(|before| same_json(current, before)) && !same_json(current, now) {
                    out.insert("account".to_owned(), now.clone());
                }
            }
            // The folders its home is made with: the ones shipped since the
            // row was seeded (agy's own skills folder, which it gives as
            // the default working folder of its commands and fails on where
            // it is missing; the node makes it read-only, as every thread
            // shares it) are added; the row's own folders and the rest of
            // its home stay as they are.
            // And agy's own updater switched off as agy reads it: its
            // variable added where the home has none, and the "1" shipped
            // before (which agy 1.6.1 and earlier ignore: only "true" stops
            // them) made today's; a member's own value stays. One pass with
            // the folders above, either or both.
            let dirs = with_home_dirs(have.get("home"), shipped.get("home"));
            if let Some(home) = with_agy_auto_update_off(dirs.as_ref().or(have.get("home")), shipped.get("home")).or(dirs) {
                out.insert("home".to_owned(), home);
            }
        }
        "claude-code" => {
            // Its `settings.json` still as an earlier hub shipped it: today's.
            // From before the built-ins that compete with pill were switched
            // off, with the variable that goes with it where the row has
            // none; from before `pill_cua`'s tools were allowed unasked,
            // as it is.
            if let (Some(current), Some(now)) = (have.get(CLAUDE_SETTINGS), shipped.get(CLAUDE_SETTINGS)) {
                let built_ins_on = same_json(current, CLAUDE_SETTINGS_BUILT_INS_ON);
                if (built_ins_on || same_json(current, CLAUDE_SETTINGS_PILL_ONLY)) && !same_json(current, now) {
                    out.insert(CLAUDE_SETTINGS.to_owned(), now.clone());
                    if let (true, None, Some(value)) = (built_ins_on, have.get(CLAUDE_MARKETPLACE_ENV), shipped.get(CLAUDE_MARKETPLACE_ENV)) {
                        out.insert(CLAUDE_MARKETPLACE_ENV.to_owned(), value.clone());
                    }
                }
            }
            // The variables shipped since, key by key, where the row has
            // none: a member's own value stays.
            for key in CLAUDE_LATER_KEYS {
                if let (false, Some(value)) = (have.contains_key(*key), shipped.get(*key)) {
                    out.insert((*key).to_owned(), value.clone());
                }
            }
        }
        "pi" => {
            // A row seeded before Pi's defaults were shipped (no gateway in
            // its environment): what it lacks of them. Pill's extension,
            // where the row's copy still carries its marker (one a member
            // changed and took the marker out of is theirs) and differs.
            if !have.contains_key("env.PILL_MODELS_AT") {
                for (key, value) in shipped {
                    if !have.contains_key(key) {
                        out.insert(key.clone(), value.clone());
                    }
                }
            } else {
                // A row seeded with them: the ones shipped since, key by key.
                for key in PI_LATER_KEYS {
                    if let (false, Some(value)) = (have.contains_key(*key), shipped.get(*key)) {
                        out.insert((*key).to_owned(), value.clone());
                    }
                }
            }
            if let (Some(now), Some(current)) = (shipped.get(PI_EXTENSION), have.get(PI_EXTENSION)) {
                if current != now && has_pi_extension_marker(current) {
                    out.insert(PI_EXTENSION.to_owned(), now.clone());
                }
            }
            // Its sessions as first shipped (read as one line of messages,
            // not along the branch): today's. A member's own stay.
            if let (Some(now), Some(sessions)) = (shipped.get("sessions"), have.get("sessions")) {
                if same_json(sessions, PI_SESSIONS_1) && !same_json(sessions, now) {
                    out.insert("sessions".to_owned(), now.clone());
                }
            }
        }
        "muse" => {
            // Its API route (`endpoint_transport` at the gateway, with the
            // thread's token as `META_API_KEY` and Meta's hosted web tools
            // off) and the account that takes it away again: all of it at
            // once, and only to a row an earlier hub seeded that holds none
            // of it. A row holding any one of them is a member's or half
            // made: given none, as the token without the file that points
            // Muse at the gateway would go to `api.meta.ai`. So would one
            // whose home reads its settings elsewhere: only a row whose home
            // has Muse read `{home}/xdg/config` is given it.
            let seeded = have
                .get("home")
                .and_then(|home| serde_json::from_str::<serde_json::Value>(home).ok())
                .is_some_and(|home| home["env"]["XDG_CONFIG_HOME"].as_str() == Some(MUSE_CONFIG_HOME));
            if seeded && MUSE_API_KEYS.iter().all(|key| !have.contains_key(*key)) {
                if let Some(all) = MUSE_API_KEYS.iter().map(|key| shipped.get(*key).map(|value| ((*key).to_owned(), value.clone()))).collect::<Option<Vec<_>>>() {
                    out.extend(all);
                }
            }
            // The settings shipped since, key by key, where the row has
            // none: a member's own value stays. A bare row is the
            // hydration's (given its shipped settings whole), not this.
            if !have.is_empty() {
                for key in MUSE_LATER_KEYS {
                    if let (false, Some(value)) = (have.contains_key(*key), shipped.get(*key)) {
                        out.insert((*key).to_owned(), value.clone());
                    }
                }
            }
        }
        "opencode" => {
            if let Some(setup) = with_unsupported(have.get("setup").map(String::as_str), shipped.get("setup"), OPENCODE_EARLIER_UNSUPPORTED) {
                out.insert("setup".to_owned(), setup);
            }
            if let Some(now) = shipped.get("sessions") {
                let earlier = match have.get("sessions") {
                    Some(sessions) => OPENCODE_EARLIER_SESSIONS.iter().any(|earlier| same_json(sessions, earlier)) && !same_json(sessions, now),
                    // A row an earlier hub seeded before OpenCode's sessions
                    // were read: its setup, and no sessions.
                    None => have.contains_key("setup"),
                };
                if earlier {
                    out.insert("sessions".to_owned(), now.clone());
                }
            }
            // Its providers shipped since its config was seeded: `pill-chat`
            // (OpenAI's chat completions, for a model a pill-router serves in
            // them alone) added where the row's config has none, and the
            // providers a run through the gateway may use, the gateway's
            // alone; every other part of it, a member's own included, as it
            // is. In the file the row's OpenCode reads, wherever its home
            // names it, and in each where the row spells its path more than
            // one way. Never in its `account`'s.
            for (key, config) in opencode_configs(have) {
                let now = shipped.get(OPENCODE_CONFIG);
                let added = with_providers(Some(config), now, OPENCODE_LATER_PROVIDERS);
                if let Some(config) = with_gateway_providers_alone(added.as_ref().unwrap_or(config), now).or(added) {
                    out.insert(key.clone(), config);
                }
            }
            // Its variables shipped since it was seeded (that it reads none
            // of Claude Code's `CLAUDE.md`, skills or settings), each where
            // the row has none: a member's own value stays.
            for key in OPENCODE_LATER_KEYS {
                if let (false, Some(value)) = (have.contains_key(*key), shipped.get(*key)) {
                    out.insert((*key).to_owned(), value.clone());
                }
            }
        }
        _ => {}
    }
    // Its install, where still one an earlier hub shipped (a `curl | sh`
    // script or `npm install -g`): today's pinned, digest-checked
    // `pill-node install-harness`, with its named-version run added where
    // the row had none. A member's own install stays.
    // And what it tells of a version its runs no longer take, where still
    // an earlier shipped text (one naming that script).
    if let Some((runs, run_versions)) = earlier_installs(name) {
        let setup = out.get("setup").or(have.get("setup")).cloned();
        let upgraded = setup.as_deref().and_then(|setup| with_install_run(setup, runs, run_versions, shipped.get("setup")?));
        let current = upgraded.clone().or(setup);
        let told = current.as_deref().and_then(|setup| with_unsupported_why(setup, earlier_whys(name), shipped.get("setup")?));
        if let Some(setup) = told.or(upgraded) {
            out.insert("setup".to_owned(), setup);
        }
    }
    // Where it reads a project's own skills, shipped after its tools were:
    // a row whose tools name none is given today's, and the rest of its
    // tools (a member's own included) stay as they are. So are the keys its
    // MCP file is written with at its top (Muse's `schema_version`, without
    // which it reads none of the file): each the row's MCP file lacks.
    let tools = with_project_skills(have.get("tools"), shipped.get("tools"));
    let tools = with_mcp_defaults(tools.as_ref().or(have.get("tools")), shipped.get("tools")).or(tools);
    if let Some(tools) = tools {
        out.insert("tools".to_owned(), tools);
    }
    out
}

/// The file `have`, an OpenCode row, has its runs through the gateway read
/// their settings from, with its key: the one its home's `OPENCODE_CONFIG`
/// names, else the shipped one. Of several, their paths spaced differently,
/// every one, in the row's order: the node reads them all before such a run,
/// and leaves the last in place. Empty: the row writes no such file, and the
/// node starts no run on it.
fn opencode_configs(have: &BTreeMap<String, String>) -> Vec<(&String, &String)> {
    let home = have.get("home").and_then(|home| serde_json::from_str::<serde_json::Value>(home).ok());
    let named = home.as_ref().and_then(|home| home["env"]["OPENCODE_CONFIG"].as_str());
    let path = named.or(OPENCODE_CONFIG.strip_prefix("file.")).map(str::trim);
    have.iter().filter(|(key, _)| key.strip_prefix("file.").is_some_and(|file| Some(file.trim()) == path)).collect()
}

/// The `opencode.jsonc` that `have`, an OpenCode row, writes in the shared home
/// for both its modes, with its key: the one the node reads for what it denies
/// before a run through the gateway (its `shared_jsonc`). None: the row writes
/// none, or one for a mode alone, as the file its home's `OPENCODE_CONFIG` names
/// ([`opencode_configs`]) and one its account has its own of are. Of several,
/// their paths spaced differently, the last its account has none of, by its path
/// as it is spelled: as the node has it.
fn opencode_jsonc(have: &BTreeMap<String, String>) -> Option<(&String, &String)> {
    let path = |key: &str| key.strip_prefix("file.").map(|file| file.trim().to_owned());
    if opencode_configs(have).iter().any(|(config, _)| path(config).as_deref() == Some(OPENCODE_JSONC)) {
        return None;
    }
    let account = have.get("account").and_then(|own| serde_json::from_str::<pill_proto::wire::AccountSettings>(own).ok());
    let accounts = |key: &str| account.as_ref().is_some_and(|own| own.files.iter().any(|file| Some(file.path.as_str()) == key.strip_prefix("file.")));
    have.iter().rfind(|(key, _)| path(key).as_deref() == Some(OPENCODE_JSONC) && !accounts(key))
}

/// Why `command`, a `harness.set` or `harness.add` of OpenCode over `row`, its
/// row now, is refused: it would leave the runs through the gateway a settings
/// file ([`opencode_configs`], each of them) that is not one JSON object or
/// whose policies are no list of rules ([`policies_unread`]), or an
/// `opencode.jsonc` ([`opencode_jsonc`]) that is no object once its comments and
/// trailing commas are gone, on which the node starts none of them. Said as it
/// is saved, not when a run fails.
///
/// None: any other command, a save that leaves those files as they were (one
/// already wrong keeps nobody from changing the rest), one that takes them out,
/// and whatever its account's own file holds, which the node leaves to OpenCode.
/// Where its account has no file of its own in a file's place, its runs on the
/// account read the gateway's: an edit of that one is held to this even where
/// nothing ever runs through the gateway.
pub fn opencode_config_refused(command: &pill_proto::Command, row: Option<&Harness>) -> Option<String> {
    use pill_proto::Command;
    let (name, given) = match command {
        Command::HarnessSet(set) => (&set.harness, &set.settings),
        Command::HarnessAdd(add) => (&add.name, &add.settings),
        _ => return None,
    };
    if pill_proto::api::harness_id(name) != "opencode" {
        return None;
    }
    let had = row.map(|row| row.settings.clone()).unwrap_or_default();
    let mut have = had.clone();
    have.extend(given.clone());
    // An empty value takes a setting out of a row, and is kept in an add.
    if matches!(command, Command::HarnessSet(_)) {
        have.retain(|_, value| !value.is_empty());
    }
    let named = |key: &str| key.strip_prefix("file.").unwrap_or(key).trim().to_owned();
    let before = opencode_configs(&had);
    for (key, body) in opencode_configs(&have).into_iter().filter(|now| !before.contains(now)) {
        let config = match json_object(body) {
            Ok(config) => config,
            Err(why) => return Some(format!("OpenCode's settings file `{}` {why}. Its runs through Pill's gateway start only on one JSON object, with no comments or trailing commas", named(key))),
        };
        if let Some(policies) = policies_unread(&config) {
            return Some(format!("`{policies}` in OpenCode's settings file `{}` is not a list of rules. Its runs through Pill's gateway start only where it is one, each rule a JSON object, or is left out", named(key)));
        }
    }
    let (key, body) = opencode_jsonc(&have).filter(|now| opencode_jsonc(&had) != Some(*now))?;
    if pill_proto::jsonc::object(&filled_blank(body)).is_some() {
        return None;
    }
    Some(format!("OpenCode's settings file `{}` is not a JSON object. Its runs through Pill's gateway start only on one, though comments and trailing commas are fine in it", named(key)))
}

/// `body`, a settings file as a harness's row holds it, as the JSON object it
/// is once a node has filled it in. An error where it is none: why, in words
/// that quote none of it (it may hold a key).
fn json_object(body: &str) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    match serde_json::from_str::<serde_json::Value>(&filled_blank(body)) {
        Ok(serde_json::Value::Object(object)) => Ok(object),
        Ok(_) => Err("is not a JSON object".to_owned()),
        Err(err) => Err(format!("is not JSON ({err})")),
    }
}

/// Which of the policies `config`, an OpenCode config, has is no list of rules,
/// each a JSON object: the node (its `gateway_policies`) cannot keep those to
/// the gateway's providers, and starts no run through it. None: each it has is
/// one.
fn policies_unread(config: &serde_json::Map<String, serde_json::Value>) -> Option<&'static str> {
    let unread = |policies: Option<&serde_json::Value>| policies.is_some_and(|policies| policies.as_array().is_none_or(|rules| !rules.iter().all(serde_json::Value::is_object)));
    if unread(config.get("policies")) {
        return Some("policies");
    }
    unread(config.get("experimental").and_then(|experimental| experimental.get("policies"))).then_some("experimental.policies")
}

/// `body`, a settings file as a harness's row holds it, as a node writes it,
/// with nothing in the places it fills in ([`with_places_blank`]).
fn filled_blank(body: &str) -> String {
    match body.strip_prefix(pill_proto::wire::VERBATIM) {
        Some(as_it_is) => as_it_is.to_owned(),
        None => with_places_blank(body),
    }
}

/// `body` with each place a node fills in (`{address}`, `{mcp_servers}`,
/// `{models.…}`; the node's `Fill`) as `{}`: JSON wherever what goes there may
/// be, in a string or as a value of its own.
fn with_places_blank(body: &str) -> String {
    const PLACES: [&str; 12] = ["address", "mcp_servers", "skills", "home", "data", "token", "model", "model_format", "model_provider", "api_models", "tools_at", "tools_key"];
    let mut parts = body.split('{');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push('{');
        out.push_str(match part.split_once('}') {
            Some((name, _)) if PLACES.contains(&name) || name.starts_with("models.") => &part[name.len()..],
            _ => part,
        });
    }
    out
}

/// `have`, an OpenCode config, with the providers its runs may use
/// (`enabled_providers`) as `shipped` names them: the gateway's alone,
/// whatever it said. OpenCode keeps its sign-ins in one store for both its
/// modes, and without the list a run through the gateway has every provider
/// signed in there too. The rest of `have` as it is. None: it says so
/// already, or a config (the row's or the shipped one) that is not a JSON
/// object, which the node starts no run through the gateway on.
fn with_gateway_providers_alone(have: &str, shipped: Option<&String>) -> Option<String> {
    const KEY: &str = "enabled_providers";
    let mut config: serde_json::Map<String, serde_json::Value> = serde_json::from_str(have).ok()?;
    let shipped: serde_json::Map<String, serde_json::Value> = serde_json::from_str(shipped?).ok()?;
    let now = shipped.get(KEY)?;
    if config.get(KEY) == Some(now) {
        return None;
    }
    config.insert(KEY.to_owned(), now.clone());
    let end = if have.ends_with('\n') { "\n" } else { "" };
    Some(format!("{}{end}", serde_json::Value::Object(config)))
}

/// `have`'s OpenCode config with each of `names` the shipped one has among
/// its `provider`s and `have`'s lacks added, as shipped; the rest of
/// `have` (its other providers, a member's own edits) as it is. None:
/// nothing to add, or a config (the row's or the shipped one) that is not
/// JSON with a `provider` object: a member's own, left alone.
fn with_providers(have: Option<&String>, shipped: Option<&String>, names: &[&str]) -> Option<String> {
    let text = have?;
    let mut have: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text).ok()?;
    let shipped: serde_json::Value = serde_json::from_str(shipped?).ok()?;
    let providers = have.get_mut("provider")?.as_object_mut()?;
    let mut added = false;
    for name in names {
        if providers.contains_key(*name) {
            continue;
        }
        if let Some(provider) = shipped["provider"].get(*name) {
            providers.insert((*name).to_owned(), provider.clone());
            added = true;
        }
    }
    if !added {
        return None;
    }
    let mut body = serde_json::Value::Object(have).to_string();
    if text.ends_with('\n') {
        body.push('\n');
    }
    Some(body)
}

/// `have`'s tools with the shipped `project_skills` added, where `have`
/// names none and today's does. None: nothing to add.
fn with_project_skills(have: Option<&String>, shipped: Option<&String>) -> Option<String> {
    const KEY: &str = "project_skills";
    let mut have: serde_json::Map<String, serde_json::Value> = serde_json::from_str(have?).ok()?;
    let shipped: serde_json::Map<String, serde_json::Value> = serde_json::from_str(shipped?).ok()?;
    if have.contains_key(KEY) {
        return None;
    }
    let now = shipped.get(KEY).filter(|now| now.as_str().is_some_and(|now| !now.trim().is_empty()))?;
    have.insert(KEY.to_owned(), now.clone());
    Some(serde_json::Value::Object(have).to_string())
}

/// `have`'s tools with each key the shipped `mcp.defaults` names and
/// `have`'s lacks added, as shipped; every other part of `have` (its own
/// defaults among them) as it is. None: nothing to add, tools (the row's or
/// the shipped) that cannot be read, a row with no MCP file (none is
/// written), a row whose MCP file is not the shipped one (another path or
/// format: the member's own file, whose keys are theirs), or a row's
/// `defaults` that is not an object (the member's own, left as it is).
fn with_mcp_defaults(have: Option<&String>, shipped: Option<&String>) -> Option<String> {
    let mut have: serde_json::Map<String, serde_json::Value> = serde_json::from_str(have?).ok()?;
    let shipped: serde_json::Value = serde_json::from_str(shipped?).ok()?;
    let now = shipped["mcp"]["defaults"].as_object().filter(|now| !now.is_empty())?;
    let mcp = have.get_mut("mcp")?.as_object_mut()?;
    // The shipped file alone: the same path, and the same format (one left
    // out is JSON, as the node reads it).
    let same_path = mcp.get("path").is_some_and(|path| Some(path) == shipped["mcp"].get("path"));
    let same_format = mcp.get("format").and_then(serde_json::Value::as_str).unwrap_or("json") == shipped["mcp"]["format"].as_str().unwrap_or("json");
    if !same_path || !same_format {
        return None;
    }
    let defaults = mcp.entry("defaults").or_insert_with(|| serde_json::Value::Object(serde_json::Map::new())).as_object_mut()?;
    let mut added = false;
    for (key, value) in now {
        if !defaults.contains_key(key) {
            defaults.insert(key.clone(), value.clone());
            added = true;
        }
    }
    if !added {
        return None;
    }
    Some(serde_json::Value::Object(have).to_string())
}

/// `have`'s home with every folder the shipped home names and `have`'s
/// lacks added after its own, in the shipped order. None: nothing to add,
/// a home (the row's or the shipped one) that cannot be read, or a row's
/// `dirs` that is not a list (the member's own, left as it is).
fn with_home_dirs(have: Option<&String>, shipped: Option<&String>) -> Option<String> {
    let mut have: serde_json::Map<String, serde_json::Value> = serde_json::from_str(have?).ok()?;
    let shipped: serde_json::Value = serde_json::from_str(shipped?).ok()?;
    let same = |dir: &str| dir.trim().trim_matches('/').to_owned();
    let mut dirs = match have.get("dirs") {
        None => Vec::new(),
        Some(serde_json::Value::Array(dirs)) => dirs.clone(),
        // Not a list: the member's own, left as it is.
        Some(_) => return None,
    };
    let held: Vec<String> = dirs.iter().filter_map(|dir| dir.as_str()).map(same).collect();
    let missing: Vec<serde_json::Value> = shipped["dirs"]
        .as_array()?
        .iter()
        .filter_map(|dir| dir.as_str())
        .filter(|dir| !same(dir).is_empty() && !held.contains(&same(dir)))
        .map(|dir| serde_json::Value::String(dir.to_owned()))
        .collect();
    if missing.is_empty() {
        return None;
    }
    dirs.extend(missing);
    have.insert("dirs".to_owned(), serde_json::Value::Array(dirs));
    Some(serde_json::Value::Object(have).to_string())
}

/// The variable that stops agy's own updater, and the value an earlier hub
/// shipped it with, which agy 1.6.1 and earlier ignore (they stop only on
/// `"true"`; 1.6.2 takes both).
const AGY_NO_AUTO_UPDATE: &str = "AGY_CLI_DISABLE_AUTO_UPDATE";
const AGY_NO_AUTO_UPDATE_1: &str = "1";

/// `have`'s home with its `env`'s [`AGY_NO_AUTO_UPDATE`] as the shipped
/// home has it, where `have`'s has none or still the earlier shipped
/// [`AGY_NO_AUTO_UPDATE_1`]; the rest of the home stays as it is. None:
/// nothing to change, a home (the row's or the shipped one) that cannot be
/// read, a shipped home that names no value, a row's `env` that is not an
/// object (the member's own, left as it is; no `env` at all is an empty
/// one), or a value of the member's own (`"0"`, `"false"`).
fn with_agy_auto_update_off(have: Option<&String>, shipped: Option<&String>) -> Option<String> {
    let mut have: serde_json::Map<String, serde_json::Value> = serde_json::from_str(have?).ok()?;
    let shipped: serde_json::Value = serde_json::from_str(shipped?).ok()?;
    let now = shipped["env"][AGY_NO_AUTO_UPDATE].as_str()?;
    let env = have.entry("env").or_insert_with(|| serde_json::Value::Object(serde_json::Map::new())).as_object_mut()?;
    match env.get(AGY_NO_AUTO_UPDATE) {
        None => {}
        Some(serde_json::Value::String(current)) if current == AGY_NO_AUTO_UPDATE_1 && current != now => {}
        Some(_) => return None,
    }
    env.insert(AGY_NO_AUTO_UPDATE.to_owned(), serde_json::Value::String(now.to_owned()));
    Some(serde_json::Value::Object(have).to_string())
}

/// Where Antigravity's sessions were first shipped as read from: its ACP
/// server's folder alone, before agy 1.5's CLI folder came first.
const ANTIGRAVITY_SESSIONS_FOLDER_1: &str = "~/.gemini/antigravity-acp/conversations";

/// Antigravity's `sessions` as the row has them, given what of today's
/// they lack: where its runs' `.db` files are read for usage (`usage_in`),
/// where the row names neither that nor `place_in` (a member's own stays),
/// and today's folders, where the row's are still the first shipped one
/// alone. The rest of the row's shape stays as it is. None: nothing to add,
/// or not an object (a member's own, left as it is).
fn with_antigravity_usage_in(have: Option<&String>, shipped: Option<&String>) -> Option<String> {
    let mut have: serde_json::Map<String, serde_json::Value> = serde_json::from_str(have?).ok()?;
    let shipped: serde_json::Value = serde_json::from_str(shipped?).ok()?;
    let named = |key: &str| have.get(key).and_then(serde_json::Value::as_str).is_some_and(|at| !at.trim().is_empty());
    let mut changed = false;
    if !named("usage_in") && !named("place_in") {
        if let Some(usage_in) = shipped.get("usage_in").filter(|at| at.as_str().is_some_and(|at| !at.trim().is_empty())) {
            have.insert("usage_in".to_owned(), usage_in.clone());
            changed = true;
        }
    }
    let first_folder = have.get("folder").and_then(serde_json::Value::as_str) == Some(ANTIGRAVITY_SESSIONS_FOLDER_1);
    if let (true, false, Some(folder), Some(folder_else)) = (first_folder, have.contains_key("folder_else"), shipped.get("folder").filter(|folder| folder.is_string()), shipped.get("folder_else")) {
        if folder.as_str() != Some(ANTIGRAVITY_SESSIONS_FOLDER_1) {
            have.insert("folder".to_owned(), folder.clone());
            have.insert("folder_else".to_owned(), folder_else.clone());
            changed = true;
        }
    }
    changed.then(|| serde_json::Value::Object(have).to_string())
}

/// Pi's settings shipped after its first defaults, which a row seeded with
/// those lacks.
const PI_LATER_KEYS: &[&str] = &["env.PI_SKIP_VERSION_CHECK"];

/// Pi's `sessions` as the hub first shipped them.
const PI_SESSIONS_1: &str = include_str!("pi_sessions_1.json");

/// Where Pi's row names pill's extension, and the line that marks a copy
/// as pill's own (kept up to date) rather than one a member changed.
const PI_EXTENSION: &str = "file.{home}/agent/extensions/pill.ts";
const PI_EXTENSION_MARKER: &str = "// pill-extension:";

/// What a copy of pill's extension for Pi needs to run on the gateway as
/// pill ships it today, each by a name only a copy that has it holds, and
/// what a person loses without it. A member's own copy (its marker taken
/// out) is never replaced: one that lacks any of these is said so
/// ([`pi_extension_behind`]). Add one here whenever the extension takes on
/// something a run cannot do without.
pub const PI_EXTENSION_NEEDS: &[(&str, &str)] = &[
    ("openai-responses", "models served over the Responses API"),
    ("openai-completions", "models served over chat completions"),
    ("fetchGatewayCaps", "each model's limits, as the gateway gives them"),
];

/// Whether a copy of pill's extension for Pi is pill's own (kept up to
/// date by the hub): it has a `// pill-extension:` line, the first one too
/// where the body is marked to be written as it is
/// ([`pill_proto::wire::VERBATIM`]).
fn has_pi_extension_marker(body: &str) -> bool {
    let body = body.strip_prefix(pill_proto::wire::VERBATIM).unwrap_or(body);
    body.lines().any(|line| line.trim_start().starts_with(PI_EXTENSION_MARKER))
}

/// Pi's row's copy of pill's extension, where it has one.
pub fn pi_extension_of(have: &BTreeMap<String, String>) -> Option<&str> {
    have.get(PI_EXTENSION).map(String::as_str)
}

/// What Pi's row's copy of pill's extension lacks of what today's needs
/// ([`PI_EXTENSION_NEEDS`]), where the copy is a member's own (its
/// `// pill-extension:` line taken out, so never brought up to date) and
/// what is shipped has it. Empty for pill's own copy, for a row with no
/// copy at all, and for a copy with all of it.
pub fn pi_extension_behind(have: &BTreeMap<String, String>, shipped: &BTreeMap<String, String>) -> Vec<&'static str> {
    let (Some(current), Some(now)) = (have.get(PI_EXTENSION), shipped.get(PI_EXTENSION)) else {
        return Vec::new();
    };
    if has_pi_extension_marker(current) {
        return Vec::new();
    }
    PI_EXTENSION_NEEDS.iter().filter(|(name, _)| now.contains(name) && !current.contains(name)).map(|(_, what)| *what).collect()
}

/// What a member is told of a copy [`pi_extension_behind`] found behind:
/// what it lacks and what that costs, and the two ways to fix it: the line
/// that makes it pill's own again, as shipped (taken at the hub's next
/// start, where its harness defaults are refreshed), or their own copy
/// changed on Pi's row (read by the next run).
pub fn pi_extension_behind_notice(missing: &[&str], shipped: &BTreeMap<String, String>) -> String {
    let marker = shipped
        .get(PI_EXTENSION)
        .and_then(|now| now.lines().map(str::trim).find(|line| line.starts_with(PI_EXTENSION_MARKER)))
        .unwrap_or(PI_EXTENSION_MARKER);
    let lacks = |wire: bool| PI_EXTENSION_NEEDS.iter().filter(|(name, _)| name.starts_with("openai-") == wire).any(|(_, what)| missing.contains(what));
    let mut costs = Vec::new();
    if lacks(true) {
        costs.push("Pi threads on models served over those APIs fail on every turn until it has them.");
    }
    if lacks(false) {
        costs.push("Pi guesses what each model can take rather than reading it from the gateway.");
    }
    format!(
        "Your own copy of pill.dev's extension for Pi (agent/extensions/pill.ts) is not kept up to date, and it lacks what this version needs: {}. {} To take pill.dev's copy, put its `{marker}` line back: pill-hub restores the shipped copy on its next restart. Or bring your copy up to date: change `{PI_EXTENSION}` on the pi harness (harness.set, or ask your Home assistant); new runs use it straight away.",
        missing.join("; "),
        costs.join(" ")
    )
}

/// Where Antigravity's row names its `settings.json`.
const ANTIGRAVITY_SETTINGS: &str = "file.{home}/.gemini/antigravity-acp/settings.json";
/// The settings of Antigravity's API route (agy's gateway sign-in) that an
/// earlier hub shipped none of.
const ANTIGRAVITY_API_KEYS: &[&str] = &[
    "env.AGY_ACP_ENABLE_GATEWAY_AUTH",
    "env.AGY_LLM_GATEWAY_URL",
    "env.AGY_LLM_GATEWAY_API_KEY",
    "env.AGY_LLM_GATEWAY_MODELS",
    // Since its API turns run on google's CLI: the wire it speaks to the
    // gateway, and the run's model for its helper calls too.
    "env.AGY_LLM_GATEWAY_WIRE_PROTOCOL",
    "env.AGY_LLM_GATEWAY_TIER_PRO",
    "env.AGY_LLM_GATEWAY_TIER_FLASH",
    "env.AGY_LLM_GATEWAY_TIER_FLASH_LITE",
    ANTIGRAVITY_SETTINGS,
];
/// Antigravity's `account` as earlier hubs shipped it: the one that dropped
/// the Gemini API key route, and the first of agy's gateway sign-in, which
/// dropped fewer of the gateway's variables than the account now does.
const ANTIGRAVITY_EARLIER_ACCOUNTS: &[&str] = &[ANTIGRAVITY_GEMINI_KEY_ACCOUNT, ANTIGRAVITY_GATEWAY_ACCOUNT_1];
const ANTIGRAVITY_GATEWAY_ACCOUNT_1: &str = r#"{"drop_env":["AGY_ACP_ENABLE_GATEWAY_AUTH","AGY_LLM_GATEWAY_URL","AGY_LLM_GATEWAY_API_KEY","AGY_LLM_GATEWAY_HEADERS","AGY_LLM_GATEWAY_MODELS","GEMINI_API_KEY","GOOGLE_GEMINI_BASE_URL"],"files":[{"path":"{home}/.gemini/antigravity-acp/settings.json","body":"{\"auth\":{\"type\":\"oauth-personal\"}}\n"}]}"#;
/// Antigravity's API route as a hub shipped it before agy's gateway sign-in:
/// the thread's token as a Gemini API key, the gateway as Gemini's base URL
/// (which agy 1.2.1 never read), and the `settings.json` and `account` that
/// went with them.
const ANTIGRAVITY_GEMINI_KEY_ENV: &[(&str, &str)] = &[("env.GEMINI_API_KEY", "{token}"), ("env.GOOGLE_GEMINI_BASE_URL", "{address}")];
const ANTIGRAVITY_GEMINI_KEY_SETTINGS: &str = "{\"auth\":{\"type\":\"gemini-api-key\"}}\n";
const ANTIGRAVITY_GEMINI_KEY_ACCOUNT: &str = r#"{"drop_env":["GEMINI_API_KEY","GOOGLE_GEMINI_BASE_URL"],"files":[{"path":"{home}/.gemini/antigravity-acp/settings.json","body":"{\"auth\":{\"type\":\"oauth-personal\"}}\n"}]}"#;
/// Antigravity's `settings.json` and `account` as shipped with its gateway
/// sign-in, before agy's own artifact review gate was turned off.
const ANTIGRAVITY_SETTINGS_REVIEW_ON: &str = "{\"auth\":{\"type\":\"gateway\"}}\n";
const ANTIGRAVITY_ACCOUNT_REVIEW_ON: &str = r#"{"drop_env":["AGY_ACP_ENABLE_GATEWAY_AUTH","AGY_LLM_GATEWAY_URL","AGY_LLM_GATEWAY_API_KEY","AGY_LLM_GATEWAY_HEADERS","AGY_LLM_GATEWAY_MODELS","GEMINI_API_KEY","GOOGLE_GEMINI_BASE_URL"],"files":[{"path":"{home}/.gemini/antigravity-acp/settings.json","body":"{\"auth\":{\"type\":\"oauth-personal\"}}\n"}]}"#;
/// Its `account` as another hub shipped it, with the gateway's tiers, wire,
/// proxy and certificate dropped too, also before the review gate was off.
const ANTIGRAVITY_ACCOUNT_GATEWAY_TIERS: &str = r#"{"drop_env":["AGY_ACP_ENABLE_GATEWAY_AUTH","AGY_LLM_GATEWAY_URL","AGY_LLM_GATEWAY_API_KEY","AGY_LLM_GATEWAY_HEADERS","AGY_LLM_GATEWAY_MODELS","AGY_LLM_GATEWAY_WIRE_PROTOCOL","AGY_LLM_GATEWAY_TIER_PRO","AGY_LLM_GATEWAY_TIER_FLASH","AGY_LLM_GATEWAY_TIER_FLASH_LITE","AGY_LLM_GATEWAY_PROXY_URL","AGY_LLM_GATEWAY_CA_CERT","AGY_GATEWAY_URL","AGY_GATEWAY_API_KEY","AGY_GATEWAY_HEADERS","AGY_CA_CERT","GEMINI_API_KEY","GOOGLE_GEMINI_BASE_URL"],"files":[{"path":"{home}/.gemini/antigravity-acp/settings.json","body":"{\"auth\":{\"type\":\"oauth-personal\"}}\n"}]}"#;

/// Where Claude Code's row names its `settings.json`, that file as an
/// earlier hub shipped it (before its auto memory, Artifact tool, claude.ai
/// connectors and synced plugins and skills were switched off), and the
/// variable that keeps its official plugin marketplace from being added.
const CLAUDE_SETTINGS: &str = "file.{home}/.claude/settings.json";
const CLAUDE_SETTINGS_BUILT_INS_ON: &str = "{\"permissions\":{\"allow\":[\"mcp__pill\"]}}\n";
/// That file as the hub shipped it next, with the built-ins off but only
/// pill's own tools allowed unasked: before `pill_cua`'s were too.
const CLAUDE_SETTINGS_PILL_ONLY: &str = "{\"permissions\":{\"allow\":[\"mcp__pill\"]},\"autoMemoryEnabled\":false,\"enableArtifact\":false,\"disableClaudeAiConnectors\":true,\"syncClaudeAiPlugins\":false,\"syncClaudeAiSkills\":false}\n";
const CLAUDE_MARKETPLACE_ENV: &str = "env.CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL";

/// Claude Code's variables shipped after a row was seeded, which such a row
/// lacks: `CLAUDE_CODE_RESTORE_CONFIG_FROM_BACKUP` has Claude Code (2.1.348
/// on) restore a damaged `.claude.json` from its newest good backup rather
/// than exit.
const CLAUDE_LATER_KEYS: &[&str] = &[CLAUDE_RESTORE_ENV];
const CLAUDE_RESTORE_ENV: &str = "env.CLAUDE_CODE_RESTORE_CONFIG_FROM_BACKUP";

/// Muse's install as an earlier hub shipped it: Meta's script, which needs
/// bash, run by `sh`.
const MUSE_INSTALL_SH: &str = "curl -fsSL https://dev.meta.ai/install.sh | sh";
/// Muse's install as hubs shipped it next: Meta's script run by `bash`.
const MUSE_INSTALL_BASH: &str = "curl -fsSL https://dev.meta.ai/install.sh | bash";
/// Muse's settings shipped after a row was seeded, which such a row
/// lacks: its own telemetry off (`TBH_DISABLE_TELEMETRY`) and its
/// contributor mode off (`MUSE_CONTRIBUTOR_MODE`), on the gateway and its
/// account alike (neither is in `account.drop_env`); and `model_in_run`,
/// without which Muse is never told the thread's model and runs on a
/// default of its own.
const MUSE_LATER_KEYS: &[&str] = &["env.TBH_DISABLE_TELEMETRY", "env.MUSE_CONTRIBUTOR_MODE", "model_in_run"];

/// Muse's settings for its API route and the account that drops it, given
/// to an earlier row all together or not at all.
const MUSE_API_KEYS: &[&str] = &["env.META_API_KEY", "env.MUSE_WEB_SEARCH_MODE", MUSE_SETTINGS, "account"];
/// Where Muse reads its settings in its home: the root its `settings.json`
/// path is in.
const MUSE_CONFIG_HOME: &str = "{home}/xdg/config";
/// Muse's `settings.json`: `endpoint_transport` at the gateway in API mode,
/// none on its account; its MCP servers are written into it besides.
const MUSE_SETTINGS: &str = "file.{home}/xdg/config/muse/settings.json";

/// OpenCode's install as hubs shipped it before only 2.x ran: its 1.x
/// installer, which installs 1.x and refuses a 2.x `--version`.
/// OpenCode's config, written into its home on each node.
const OPENCODE_CONFIG: &str = "file.{home}/xdg/config/opencode/opencode.json";
/// Where OpenCode's other config is, beside it, as a row names a file: none is
/// shipped, and a member may add one.
const OPENCODE_JSONC: &str = "{home}/xdg/config/opencode/opencode.jsonc";
/// The providers OpenCode's config has shipped with since the first:
/// `pill-chat`, OpenAI's chat completions through the gateway.
const OPENCODE_LATER_PROVIDERS: &[&str] = &["pill-chat"];
/// OpenCode's settings shipped after its first defaults, which a row seeded
/// with those lacks: `OPENCODE_DISABLE_CLAUDE_CODE`, so it reads none of
/// Claude Code's `CLAUDE.md`, skills or settings, through the gateway and on
/// its own account alike.
const OPENCODE_LATER_KEYS: &[&str] = &["env.OPENCODE_DISABLE_CLAUDE_CODE"];
/// The versions OpenCode's runs no longer take (`setup.unsupported`) as
/// earlier hubs shipped them: OpenCode 1 alone, before 2.3.1 was needed for
/// its `compaction.background`.
const OPENCODE_EARLIER_UNSUPPORTED: &[&str] = &[
    r#"{"versions":["0.*","1.*"],"except":["0.0.0-*"],"why":"OpenCode 2.x is required, and {path} is OpenCode {version}. Install 2.x with `curl -fsSL https://opencode.ai/v2/install | bash`, or remove the OpenCode 1 found first.","homebrew":"That one is Homebrew's: `brew upgrade opencode` (or `brew uninstall opencode`)."}"#,
    r#"{"versions":["0.*","1.*"],"except":["0.0.0-*"],"why":"OpenCode 2.x is required, and {path} is OpenCode {version}. Install 2.x from Settings (`pill-node install-harness opencode`), or remove the OpenCode 1 found first.","homebrew":"That one is Homebrew's: `brew upgrade opencode` (or `brew uninstall opencode`)."}"#,
];
const OPENCODE_1_INSTALL: &str = "curl -fsSL https://opencode.ai/install | bash";
/// OpenCode 2.x's installer script, as hubs shipped it before `pill-node
/// install-harness`.
const OPENCODE_2_INSTALL: &str = "curl -fsSL https://opencode.ai/v2/install | bash";
/// OpenCode's install of a given version as earlier hubs shipped it: the 1.x
/// installer, then 2.x's with a guard that refused 2.x's pre-releases
/// (`0.0.0-beta-…`) as 1.x ones.
const OPENCODE_EARLIER_INSTALL_VERSIONS: &[&str] = &[
    "curl -fsSL https://opencode.ai/install | bash -s -- --version {version}",
    "case '{version}' in 0.*|1.*|v0.*|v1.*) echo 'OpenCode 2.x is required: {version} is an OpenCode 1 release' >&2; exit 1;; esac; curl -fsSL https://opencode.ai/v2/install | bash -s -- --version {version}",
    "case '{version}' in 0.0.0-*|v0.0.0-*) ;; 0.*|1.*|v0.*|v1.*) echo 'OpenCode 2.x is required: {version} is an OpenCode 1 release' >&2; exit 1;; esac; curl -fsSL https://opencode.ai/v2/install | bash -s -- --version {version}",
];
/// OpenCode's `sessions` as earlier hubs shipped them: for 1.x, then for 2.x
/// read through its background service (which a read then started in the
/// person's home and left running).
const OPENCODE_EARLIER_SESSIONS: &[&str] = &[include_str!("opencode_sessions_1x.json"), include_str!("opencode_sessions_2x_service.json")];

/// The installs (`run`, `run_version`) earlier hubs shipped for a
/// harness, before each was `pill-node install-harness`.
fn earlier_installs(name: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    Some(match name {
        "claude-code" => (&["curl -fsSL https://claude.ai/install.sh | bash"], &["curl -fsSL https://claude.ai/install.sh | bash -s {version}"]),
        "codex" => (&["curl -fsSL https://chatgpt.com/codex/install.sh | sh"], &[]),
        "codex-security" => (&["npm install -g @openai/codex-security"], &["npm install -g @openai/codex-security@{version}"]),
        "opencode" => (&[OPENCODE_1_INSTALL, OPENCODE_2_INSTALL], OPENCODE_EARLIER_INSTALL_VERSIONS),
        "pi" => (&["curl -fsSL https://pi.dev/install.sh | sh"], &[]),
        "muse" => (&[MUSE_INSTALL_SH, MUSE_INSTALL_BASH], &[]),
        _ => return None,
    })
}

/// A harness's `setup` (JSON) with its install `run` and `run_version` as
/// `shipped` (JSON) has them, each where the row's is still exactly one of
/// the `earlier` ones; where its `run` is so brought up to date and it has
/// no `run_version` while `shipped` has one, that one is added. `None`:
/// nothing to change.
fn with_install_run(setup: &str, earlier_runs: &[&str], earlier_run_versions: &[&str], shipped: &str) -> Option<String> {
    let mut value: serde_json::Value = serde_json::from_str(setup).ok()?;
    let shipped: serde_json::Value = serde_json::from_str(shipped).ok()?;
    let mut changed = false;
    let mut run_upgraded = false;
    for (key, earlier) in [("run", earlier_runs), ("run_version", earlier_run_versions)] {
        let Some(have) = value["install"][key].as_str() else { continue };
        if !earlier.contains(&have) {
            continue;
        }
        if let Some(now) = shipped["install"][key].as_str().filter(|now| *now != have) {
            value["install"][key] = serde_json::Value::String(now.to_owned());
            changed = true;
            run_upgraded |= key == "run";
        }
    }
    if run_upgraded && value["install"].get("run_version").is_none() {
        if let (Some(now), Some(install)) = (shipped["install"]["run_version"].as_str(), value["install"].as_object_mut()) {
            install.insert("run_version".to_owned(), serde_json::Value::String(now.to_owned()));
        }
    }
    changed.then(|| value.to_string())
}

/// What earlier hubs shipped a harness's `setup.unsupported.why` as, naming
/// an install script it no longer runs.
fn earlier_whys(name: &str) -> &'static [&'static str] {
    match name {
        "opencode" => &["OpenCode 2.x is required, and {path} is OpenCode {version}. Install 2.x with `curl -fsSL https://opencode.ai/v2/install | bash`, or remove the OpenCode 1 found first."],
        "pi" => &["Pi 1.x is required, and {path} is Pi {version}. Install 1.x with `curl -fsSL https://pi.dev/install.sh | sh`."],
        _ => &[],
    }
}

/// A harness's `setup` (JSON) with its `unsupported.why` as `shipped`
/// (JSON) has it, where the row's is still exactly one of the `earlier`
/// ones and it names today's versions; the rest of the rule as it is. With
/// versions of a member's own, today's words would say others: theirs stay.
/// `None`: nothing to change.
fn with_unsupported_why(setup: &str, earlier: &[&str], shipped: &str) -> Option<String> {
    let mut value: serde_json::Value = serde_json::from_str(setup).ok()?;
    let shipped: serde_json::Value = serde_json::from_str(shipped).ok()?;
    let have = value["unsupported"]["why"].as_str()?;
    let now = shipped["unsupported"]["why"].as_str()?;
    if have == now || !earlier.contains(&have) || value["unsupported"]["versions"] != shipped["unsupported"]["versions"] {
        return None;
    }
    value["unsupported"]["why"] = serde_json::Value::String(now.to_owned());
    Some(value.to_string())
}

/// A harness's `setup` (JSON) with the versions its runs no longer take as
/// `shipped` (JSON) names them, where it names none or still exactly one of
/// the `earlier` shipped rules (JSON); a rule of a member's own stays.
/// `None`: nothing to change.
fn with_unsupported(setup: Option<&str>, shipped: Option<&String>, earlier: &[&str]) -> Option<String> {
    let mut value: serde_json::Value = serde_json::from_str(setup?).ok()?;
    let shipped: serde_json::Value = serde_json::from_str(shipped?).ok()?;
    let rule = shipped.get("unsupported")?.clone();
    if let Some(have) = value.get("unsupported") {
        let was_shipped = earlier.iter().any(|earlier| serde_json::from_str::<serde_json::Value>(earlier).is_ok_and(|earlier| *have == earlier));
        if !was_shipped || *have == rule {
            return None;
        }
    }
    value.as_object_mut()?.insert("unsupported".to_owned(), rule);
    Some(value.to_string())
}

/// A harness's `account` settings (JSON) with its `config.toml` beginning
/// with the model line again.
fn with_model_line(account: &str) -> Option<String> {
    with_account_config(account, |body| Some(format!("{MODEL_LINE}{body}")))
}

/// A harness's `account` settings (JSON) with its `config.toml` as `change`
/// makes it. None: no such file in it, or nothing `change` gives.
fn with_account_config(account: &str, change: impl FnOnce(&str) -> Option<String>) -> Option<String> {
    let mut value: serde_json::Value = serde_json::from_str(account).ok()?;
    let files = value.get_mut("files")?.as_array_mut()?;
    let config = files.iter_mut().find(|file| file["path"].as_str() == Some("{home}/config.toml"))?;
    let body = change(config["body"].as_str()?)?;
    config["body"] = serde_json::Value::String(body);
    Some(value.to_string())
}

/// Whether two JSON texts say the same, whatever their spacing or order.
fn same_json(a: &str, b: &str) -> bool {
    match (serde_json::from_str::<serde_json::Value>(a), serde_json::from_str::<serde_json::Value>(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod upgrade_tests {
    use super::*;

    fn shipped(text: &str) -> BTreeMap<String, String> {
        let read = |from: &str| crate::config::SHIPPED_ASSETS.iter().find(|(name, _)| *name == from).map(|(_, body)| (*body).to_owned());
        let text = crate::config::with_bodies(text, &read);
        harness_defaults(&serde_json::from_str(&text).unwrap()).unwrap().2
    }

    const PI: &str = include_str!("../../../harnesses/pi.json");

    #[test]
    fn pi_ships_on_the_gateway_with_pills_extension_and_its_thread_tools() {
        let now = shipped(PI);
        assert_eq!(now["env.PILL_MODELS_AT"], "{address}");
        assert_eq!(now["env.PILL_MODEL_KEY"], "{token}");
        assert_eq!(now["env.PILL_API_MODELS"], "{api_models}");
        assert_eq!(now["env.PILL_TOOLS_AT"], "{tools_at}");
        assert_eq!(now["env.PILL_TOOLS_KEY"], "{tools_key}");
        assert_eq!(now["model_in_run_as"], "pill/{model}");
        let extension = &now[PI_EXTENSION];
        assert!(extension.contains("// pill-extension: 2") && extension.contains("registerProvider") && extension.contains("thread_ask_peer"));
        assert!(extension.contains(r#"apiKey: "$PILL_MODEL_KEY""#), "the key is read from the run's environment, never written in");
        let table = table_of(&super::tests::harness("pi", &now.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>()));
        assert_eq!(table.model_in_run_as.as_deref(), Some("pill/{model}"));
        assert_eq!(table.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["{home}/agent/extensions/pill.ts"]);
        let setup = table.setup.as_ref().unwrap();
        assert_eq!(setup.command, "pi");
        assert_eq!(setup.unsupported.as_ref().unwrap().versions, ["0.*"]);
        assert!(table.sessions.is_some());
    }

    #[test]
    fn an_earlier_pi_row_is_given_its_defaults_and_its_extension_kept_up_to_date_until_a_member_changes_it() {
        let now = shipped(PI);
        // A row seeded before the defaults: what it lacks; its own values stay.
        let bare = BTreeMap::from([("env.MINE".to_owned(), "1".to_owned()), ("model_in_run".to_owned(), "false".to_owned())]);
        let changes = harness_upgrades("pi", &bare, &now);
        assert_eq!(changes["env.PILL_MODELS_AT"], "{address}");
        assert_eq!(changes[PI_EXTENSION], now[PI_EXTENSION]);
        assert!(!changes.contains_key("model_in_run") && !changes.contains_key("env.MINE"), "{changes:?}");
        // Today's row: nothing.
        assert!(harness_upgrades("pi", &now, &now).is_empty());
        // An earlier extension, still marked: replaced.
        let mut row = now.clone();
        row.insert(PI_EXTENSION.into(), "// pill-extension: 0\nexport default function () {}\n".into());
        assert_eq!(harness_upgrades("pi", &row, &now), BTreeMap::from([(PI_EXTENSION.to_owned(), now[PI_EXTENSION].clone())]));
        // The copy that guessed each model's caps by its family, still
        // marked: today's, which asks the gateway.
        assert!(now[PI_EXTENSION].contains("fetchGatewayCaps") && !now[PI_EXTENSION].contains("FAMILIES"));
        row.insert(PI_EXTENSION.into(), "// pill-extension: 1\nconst FAMILIES = [];\nexport default function () {}\n".into());
        assert_eq!(harness_upgrades("pi", &row, &now), BTreeMap::from([(PI_EXTENSION.to_owned(), now[PI_EXTENSION].clone())]));
        // A member's own copy (the marker taken out): kept.
        row.insert(PI_EXTENSION.into(), "export default function mine() {}\n".into());
        assert!(harness_upgrades("pi", &row, &now).is_empty());
        // A key a member took out of a row with the gateway: not put back.
        let mut row = now.clone();
        row.remove("env.PI_TELEMETRY");
        assert!(harness_upgrades("pi", &row, &now).is_empty());
        // One shipped since a row was seeded with the gateway: added, key by key.
        let mut row = now.clone();
        row.remove("env.PI_SKIP_VERSION_CHECK");
        assert_eq!(harness_upgrades("pi", &row, &now), BTreeMap::from([("env.PI_SKIP_VERSION_CHECK".to_owned(), "1".to_owned())]));
        // Sessions as first shipped: today's, once; a member's own stay.
        let mut row = now.clone();
        row.insert("sessions".into(), PI_SESSIONS_1.to_owned());
        assert_eq!(harness_upgrades("pi", &row, &now), BTreeMap::from([("sessions".to_owned(), now["sessions"].clone())]));
        assert!(serde_json::from_str::<serde_json::Value>(&now["sessions"]).unwrap().get("tree").is_some(), "today's reads along the branch");
        row.insert("sessions".into(), r#"{"folder":"~/mine","files":"*/{id}.jsonl"}"#.into());
        assert!(harness_upgrades("pi", &row, &now).is_empty(), "a member's own stays");
    }

    #[test]
    fn a_members_own_pi_extension_that_lacks_what_today_s_needs_is_said_so_never_replaced() {
        let now = shipped(PI);
        // Today's shipped copy has every need, so none is ever said of it.
        for (name, _) in PI_EXTENSION_NEEDS {
            assert!(now[PI_EXTENSION].contains(name), "the shipped extension has {name}");
        }
        // Pill's own copy, behind or not: brought up to date, never said behind.
        assert!(pi_extension_behind(&now, &now).is_empty());
        let mut row = now.clone();
        row.insert(PI_EXTENSION.into(), "// pill-extension: 1\nexport default function () {}\n".into());
        assert!(pi_extension_behind(&row, &now).is_empty());
        // A member's own copy of today's (the marker taken out): nothing lacking.
        let own_today: String = now[PI_EXTENSION].lines().filter(|line| !line.trim_start().starts_with(PI_EXTENSION_MARKER)).map(|line| format!("{line}\n")).collect();
        row.insert(PI_EXTENSION.into(), own_today.clone());
        assert!(pi_extension_behind(&row, &now).is_empty());
        assert!(harness_upgrades("pi", &row, &now).is_empty(), "never replaced");
        // One taken before chat completions and the gateway's caps: both said, in order.
        let before_chat = own_today.replace("openai-completions", "anthropic-messages").replace("fetchGatewayCaps", "guessCaps");
        row.insert(PI_EXTENSION.into(), before_chat);
        let missing = pi_extension_behind(&row, &now);
        assert_eq!(missing, ["models served over chat completions", "each model's limits, as the gateway gives them"]);
        assert!(harness_upgrades("pi", &row, &now).is_empty(), "said, never replaced");
        let notice = pi_extension_behind_notice(&missing, &now);
        assert!(notice.contains("chat completions") && notice.contains("`// pill-extension: 2`") && notice.contains("pill.dev"), "{notice}");
        // Where to fix it, as it is: the hub's next restart, or Pi's row; no editor that is not there.
        assert!(notice.contains("next restart") && notice.contains("`file.{home}/agent/extensions/pill.ts`") && notice.contains("harness.set"), "{notice}");
        assert!(!notice.contains("Settings → Harnesses"), "{notice}");
        assert!(notice.contains("fail on every turn") && notice.contains("reading it from the gateway"), "{notice}");
        // Only the gateway's caps lacking: no turn fails for it, and none is said to.
        let caps_only = pi_extension_behind_notice(&["each model's limits, as the gateway gives them"], &now);
        assert!(!caps_only.contains("fail") && caps_only.contains("reading it from the gateway"), "{caps_only}");
        // Only a wire lacking: nothing said of limits.
        let wire_only = pi_extension_behind_notice(&["models served over the Responses API"], &now);
        assert!(wire_only.contains("fail on every turn") && !wire_only.contains("reading it from the gateway"), "{wire_only}");
        // The marker on the first line of a body written as it is: still pill's own.
        let mut marked = now.clone();
        marked.insert(PI_EXTENSION.into(), format!("{}// pill-extension: 1\nexport default function () {{}}\n", pill_proto::wire::VERBATIM));
        assert!(has_pi_extension_marker(&marked[PI_EXTENSION]));
        assert!(pi_extension_behind(&marked, &now).is_empty());
        assert_eq!(harness_upgrades("pi", &marked, &now).get(PI_EXTENSION), Some(&now[PI_EXTENSION]), "pill's own, behind: brought up to date");
        assert!(!has_pi_extension_marker(&format!("{}export default function mine() {{}}\n", pill_proto::wire::VERBATIM)));
        // A row with no copy at all (a member took it out): nothing to say.
        row.remove(PI_EXTENSION);
        assert!(pi_extension_behind(&row, &now).is_empty());
        // What is shipped lacks it too: nothing to say of it.
        let mut row = now.clone();
        row.insert(PI_EXTENSION.into(), "export default function mine() {}\n".into());
        let mut old_shipped = now.clone();
        old_shipped.insert(PI_EXTENSION.into(), "// pill-extension: 1\nexport default function () {}\n".into());
        assert!(pi_extension_behind(&row, &old_shipped).is_empty());
        assert_eq!(pi_extension_behind(&row, &now).len(), PI_EXTENSION_NEEDS.len());
    }

    const CODEX: &str = include_str!("../../../harnesses/codex.json");

    /// The codex row a hub seeded from the defaults before the model was
    /// given on each run.
    fn codex_before(now: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let mut row = now.clone();
        row.remove("model_in_run");
        row.insert(CODEX_CONFIG.into(), format!("{MODEL_LINE}{}", now[CODEX_CONFIG]));
        row.insert("account".into(), with_model_line(&now["account"]).unwrap());
        row
    }

    #[test]
    fn an_earlier_shipped_codex_row_is_brought_up_to_today() {
        let now = shipped(CODEX);
        let row = codex_before(&now);
        let changes = harness_upgrades("codex", &row, &now);
        assert_eq!(changes.get(CODEX_CONFIG), now.get(CODEX_CONFIG));
        assert_eq!(changes.get("model_in_run").map(String::as_str), Some("true"));
        assert!(same_json(&changes["account"], &now["account"]));
        let mut after = row.clone();
        after.extend(changes);
        assert!(harness_upgrades("codex", &after, &now).is_empty(), "once is enough");
        // The very first shipped config, with no account at all.
        let mut first = row.clone();
        first.insert(CODEX_CONFIG.into(), CODEX_CONFIG_FIRST.into());
        first.remove("account");
        let changes = harness_upgrades("codex", &first, &now);
        assert_eq!((changes.get(CODEX_CONFIG), changes.get("model_in_run").map(String::as_str)), (now.get(CODEX_CONFIG), Some("true")));
        assert_eq!(changes.get("account"), now.get("account"));
    }

    /// But for its remote feature gates, switched off where it says nothing
    /// of them.
    #[test]
    fn a_codex_row_a_member_changed_is_left_as_it_is() {
        let now = shipped(CODEX);
        let mut row = codex_before(&now);
        let mine = format!("{MODEL_LINE}model_provider = \"mine\"\n");
        row.insert(CODEX_CONFIG.into(), mine.clone());
        let custom_account = r#"{"files":[{"path":"{home}/config.toml","body":"model = \"o9\"\n"}]}"#;
        row.insert("account".into(), custom_account.into());
        let changes = harness_upgrades("codex", &row, &now);
        let gates_off = format!("\n[features]\n{}", gates_off_line(&now));
        assert_eq!(changes.keys().collect::<Vec<_>>(), ["account", CODEX_CONFIG]);
        assert_eq!(changes[CODEX_CONFIG], format!("{mine}{gates_off}"));
        assert_eq!(account_body(&changes["account"]), format!("model = \"o9\"\n{gates_off}"));
        row.extend(changes);
        assert!(harness_upgrades("codex", &row, &now).is_empty(), "once is enough");
        // Its config changed but no account: the earlier account, which
        // still names the model the config does.
        row.remove("account");
        let changes = harness_upgrades("codex", &row, &now);
        assert_eq!(changes.keys().collect::<Vec<_>>(), ["account"]);
        assert!(same_json(&changes["account"], &with_model_line(&now["account"]).unwrap()));
        // A member who turned model_in_run off keeps it off, and the
        // config that names the model with it.
        let mut off = codex_before(&now);
        off.insert("model_in_run".into(), "false".into());
        assert!(harness_upgrades("codex", &off, &now).is_empty());
    }

    /// Every shipped harness names where it reads a project's own skills; a
    /// row seeded before that is given it, the rest of its tools kept.
    #[test]
    fn a_row_whose_tools_name_no_project_skills_is_given_todays() {
        for (name, text) in [("codex", CODEX), ("claude-code", include_str!("../../../harnesses/claude-code.json")), ("pi", PI)] {
            let now = shipped(text);
            let table = table_of(&super::tests::harness(name, &now.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>()));
            let shipped_folder = table.tools.as_ref().and_then(|tools| tools.project_skills.clone()).expect(name);
            assert!(!shipped_folder.starts_with('/') && !shipped_folder.contains(".."), "{name}: inside the working folder");
            assert!(harness_upgrades(name, &now, &now).is_empty(), "{name}: today's row has nothing to add");
            // An earlier row: its own skills folder, no project skills.
            let mut tools: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&now["tools"]).unwrap();
            tools.remove("project_skills");
            tools.insert("skills".into(), "{home}/mine".into());
            let mut row = now.clone();
            row.insert("tools".into(), serde_json::Value::Object(tools).to_string());
            let changes = harness_upgrades(name, &row, &now);
            let given: serde_json::Value = serde_json::from_str(&changes["tools"]).unwrap();
            assert_eq!(given["project_skills"].as_str(), Some(shipped_folder.as_str()), "{name}");
            assert_eq!(given["skills"].as_str(), Some("{home}/mine"), "{name}: a member's own stays");
            row.extend(changes);
            assert!(!harness_upgrades(name, &row, &now).contains_key("tools"), "{name}: once is enough");
            // A member who set their own keeps it.
            let mut own: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&now["tools"]).unwrap();
            own.insert("project_skills".into(), ".mine/skills".into());
            row.insert("tools".into(), serde_json::Value::Object(own).to_string());
            assert!(!harness_upgrades(name, &row, &now).contains_key("tools"), "{name}");
        }
    }

    #[test]
    fn a_harness_with_no_upgrades_and_a_retired_one_get_none() {
        let now = shipped(CODEX);
        assert!(harness_upgrades("opencode", &BTreeMap::new(), &now).is_empty(), "no row an earlier hub seeded");
        assert!(harness_upgrades("acp.gemini", &BTreeMap::new(), &now).is_empty());
    }

    const ANTIGRAVITY: &str = include_str!("../../../harnesses/antigravity.json");
    const MUSE: &str = include_str!("../../../harnesses/muse.json");

    /// A Muse row added bare (no settings, no source of its own), as live
    /// `muse` was: given its shipped settings whole, which then give the
    /// node its home, tools (with its MCP file's `schema_version`) and
    /// install. A row with any setting of its own, or a source of its own,
    /// is a member's and is given none of them this way.
    #[test]
    fn a_bare_shipped_row_is_given_its_shipped_settings_whole_and_a_members_row_none() {
        let now = shipped(MUSE);
        let healed = bare_row_hydration(&BTreeMap::new(), "", &now);
        assert_eq!(healed, now);
        assert!(bare_row_hydration(&BTreeMap::new(), "  ", &now) == now, "a blank source is none");
        let table = table_of(&super::tests::harness("muse", &healed.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>()));
        assert!(table.home.is_some() && table.setup.is_some(), "{table:?}");
        assert_eq!(table.env.get("DO_NOT_TRACK").map(String::as_str), Some("1"));
        let mcp = table.tools.and_then(|tools| tools.mcp).expect("its MCP file");
        assert_eq!(mcp.defaults.get("schema_version"), Some(&serde_json::json!(1)));
        // Once whole, nothing more: today's row has nothing to add.
        assert!(bare_row_hydration(&healed, "", &now).is_empty());
        assert!(harness_upgrades("muse", &healed, &now).is_empty());
        // A member's own: one setting, or a source of their own.
        let own = BTreeMap::from([("env.MINE".to_owned(), "1".to_owned())]);
        assert!(bare_row_hydration(&own, "", &now).is_empty());
        assert!(bare_row_hydration(&BTreeMap::new(), "https://example.com/muse.git", &now).is_empty());
        // The upgrades alone still give a bare row nothing, as before.
        assert!(harness_upgrades("muse", &BTreeMap::new(), &now).is_empty());
    }

    /// `harness.add` of a shipped harness with no source of its own, where
    /// the record holds nothing of a member's (no row, as removed then added
    /// again; or a bare available row), is given the shipped settings
    /// beneath those it names; any other add is left as it came.
    #[test]
    fn a_shipped_harness_added_with_no_row_is_given_its_defaults_beneath_those_given() {
        use pill_proto::command::HarnessAdd;
        let now = shipped(MUSE);
        let add = |settings: &[(&str, &str)]| HarnessAdd {
            name: "muse".into(),
            icon: None,
            version: LATEST.into(),
            from: String::new(),
            settings: settings.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
            available: false,
        };
        let mut bare = add(&[]);
        assert!(hydrate_harness_add(&mut bare, true, Some(&now)));
        assert_eq!(bare.settings, now);
        // A caller's own value stays over the shipped one; the rest is shipped.
        let mut own = add(&[("env.DO_NOT_TRACK", "0"), ("env.MINE", "1")]);
        assert!(hydrate_harness_add(&mut own, true, Some(&now)));
        assert_eq!(own.settings["env.DO_NOT_TRACK"], "0");
        assert_eq!(own.settings["env.MINE"], "1");
        assert_eq!(own.settings["tools"], now["tools"]);
        assert_eq!(own.settings["home"], now["home"]);
        // Only available, where nothing is there: the same as a seeded row.
        let mut available = HarnessAdd { available: true, ..add(&[]) };
        assert!(hydrate_harness_add(&mut available, true, Some(&now)));
        assert_eq!(available.settings, now);
        // Left as it came: a member's row there, a source of its own, no
        // defaults.
        let mut there = add(&[]);
        assert!(!hydrate_harness_add(&mut there, false, Some(&now)));
        assert!(there.settings.is_empty());
        let mut from = HarnessAdd { from: "https://example.com/muse.git".into(), ..add(&[]) };
        assert!(!hydrate_harness_add(&mut from, true, Some(&now)));
        assert!(from.settings.is_empty());
        let mut unknown = add(&[]);
        assert!(!hydrate_harness_add(&mut unknown, true, None));
        assert!(unknown.settings.is_empty());
        // Already whole: nothing changes.
        let mut whole = add(&[]);
        whole.settings = now.clone();
        assert!(!hydrate_harness_add(&mut whole, true, Some(&now)));
    }

    /// What of a row is a member's, to an add: none where there is no row,
    /// or only an available one with no setting and no source of its own;
    /// an available row with a setting or a source, or an added one, is.
    #[test]
    fn an_add_finds_bare_only_no_row_or_an_available_one_with_nothing_of_its_own() {
        let available = |settings: &[(&str, &str)], from: &str| Harness { state: pill_proto::HarnessStatus::Available, from: from.into(), ..super::tests::harness("muse", settings) };
        assert!(harness_add_finds_bare(None));
        assert!(harness_add_finds_bare(Some(&available(&[], ""))));
        assert!(harness_add_finds_bare(Some(&available(&[], "  "))));
        assert!(!harness_add_finds_bare(Some(&available(&[("env.MINE", "1")], ""))), "a member's setting");
        assert!(!harness_add_finds_bare(Some(&available(&[], "https://example.com/muse.git"))), "a source of its own");
        let added = Harness { state: pill_proto::HarnessStatus::Added, ..available(&[], "") };
        assert!(!harness_add_finds_bare(Some(&added)), "added: the record refuses it");
    }

    /// The shipped settings are found by the harness's name; a harness no
    /// defaults name, or one no longer supported, has none.
    #[test]
    fn shipped_settings_are_found_by_name() {
        let defaults = crate::config::HarnessDefaults::Shipped;
        assert_eq!(shipped_settings(&defaults, "muse"), Some(shipped(MUSE)));
        assert_eq!(shipped_settings(&defaults, " muse "), Some(shipped(MUSE)));
        assert_eq!(shipped_settings(&defaults, "codex"), Some(shipped(CODEX)));
        assert_eq!(shipped_settings(&defaults, "a-harness"), None);
        assert_eq!(shipped_settings(&defaults, "acp.gemini"), None);
        assert_eq!(shipped_settings(&defaults, ""), None);
    }

    #[test]
    fn the_shipped_defaults_give_antigravity_its_model_and_install_muse_pinned() {
        assert_eq!(shipped(ANTIGRAVITY).get("model_in_run").map(String::as_str), Some("true"), "Antigravity is given the thread's model on each run");
        let setup: serde_json::Value = serde_json::from_str(&shipped(MUSE)["setup"]).unwrap();
        let run = setup["install"]["run"].as_str().unwrap();
        assert_eq!(run, "\"${PILL_NODE:-pill-node}\" install-harness muse");
        assert!(setup["install"].get("run_version").is_none(), "Muse installs its pinned build alone");
    }

    /// Every shipped CLI harness installs through `pill-node install-harness`
    /// (pinned, digest-checked): no `curl | sh` and no `npm install -g`.
    /// A row an earlier hub seeded with one of those is brought up to it,
    /// its named-version run added where it had none; once; and a member's
    /// own install stays.
    #[test]
    fn every_earlier_shipped_install_becomes_the_pinned_installer() {
        const ALL: &[(&str, &str)] = &[
            ("claude-code", include_str!("../../../harnesses/claude-code.json")),
            ("codex", include_str!("../../../harnesses/codex.json")),
            ("codex-security", include_str!("../../../harnesses/codex-security.json")),
            ("opencode", include_str!("../../../harnesses/opencode.json")),
            ("pi", include_str!("../../../harnesses/pi.json")),
            ("muse", include_str!("../../../harnesses/muse.json")),
        ];
        for (name, text) in ALL {
            assert!(!text.contains("curl ") && !text.contains("npm install -g") && !text.contains("| sh") && !text.contains("| bash"), "{name}");
            let now = shipped(text);
            let today: serde_json::Value = serde_json::from_str(&now["setup"]).unwrap();
            let run = today["install"]["run"].as_str().unwrap();
            assert_eq!(run, format!("\"${{PILL_NODE:-pill-node}}\" install-harness {name}"));
            if *name != "muse" {
                assert_eq!(today["install"]["run_version"].as_str().unwrap(), format!("{run} --version {{version}}"));
            }
            let (runs, run_versions) = earlier_installs(name).unwrap();
            for earlier in runs.iter() {
                let mut setup = today.clone();
                setup["install"]["run"] = (*earlier).into();
                setup["install"].as_object_mut().unwrap().remove("run_version");
                if let Some(old) = run_versions.first() {
                    setup["install"]["run_version"] = (*old).into();
                }
                setup["places"] = serde_json::json!(["~/mine"]);
                let mut row = now.clone();
                row.insert("setup".into(), setup.to_string());
                let changes = harness_upgrades(name, &row, &now);
                let upgraded: serde_json::Value = serde_json::from_str(&changes["setup"]).unwrap_or_else(|_| panic!("{name}: {earlier}"));
                assert_eq!(upgraded["install"]["run"], today["install"]["run"], "{name}: {earlier}");
                assert_eq!(upgraded["install"].get("run_version"), today["install"].get("run_version"), "{name}: {earlier}");
                assert_eq!(upgraded["places"], serde_json::json!(["~/mine"]), "the rest of its setup stays");
                row.extend(changes);
                assert!(!harness_upgrades(name, &row, &now).contains_key("setup"), "{name}: once is enough");
            }
            // What it tells of a version its runs no longer take, where
            // still an earlier shipped text: today's; a member's own stays.
            for earlier in earlier_whys(name) {
                let mut setup = today.clone();
                setup["unsupported"]["why"] = (*earlier).into();
                let mut row = now.clone();
                row.insert("setup".into(), setup.to_string());
                let changes = harness_upgrades(name, &row, &now);
                let upgraded: serde_json::Value = serde_json::from_str(&changes["setup"]).unwrap();
                assert_eq!(upgraded, today, "{name}: only its why changes");
                row.extend(changes);
                assert!(!harness_upgrades(name, &row, &now).contains_key("setup"), "{name}: once is enough");
                setup["unsupported"]["why"] = "my own words".into();
                row.insert("setup".into(), setup.to_string());
                assert!(!harness_upgrades(name, &row, &now).contains_key("setup"), "{name}: a member's own why stays");
                // Beside versions a member changed, today's words would say
                // others than the rule does: the row's stay.
                setup["unsupported"]["why"] = (*earlier).into();
                setup["unsupported"]["versions"] = serde_json::json!(["0.*", "0.1.*"]);
                row.insert("setup".into(), setup.to_string());
                assert!(!harness_upgrades(name, &row, &now).contains_key("setup"), "{name}: a why beside a member's own versions stays");
            }
            assert_eq!(!earlier_whys(name).is_empty(), today.get("unsupported").is_some(), "{name}");
            // A member's own install is theirs, run_version and all.
            let mut setup = today.clone();
            setup["install"]["run"] = "brew install mine".into();
            setup["install"].as_object_mut().unwrap().remove("run_version");
            let mut row = now.clone();
            row.insert("setup".into(), setup.to_string());
            assert!(!harness_upgrades(name, &row, &now).contains_key("setup"), "{name}");
        }
    }

    #[test]
    fn muse_ships_its_settings_schema_version_for_its_mcp_file() {
        let now = shipped(MUSE);
        let tools: serde_json::Value = serde_json::from_str(&now["tools"]).unwrap();
        assert_eq!(tools["mcp"]["defaults"]["schema_version"], serde_json::json!(1));
        let table = table_of(&super::tests::harness("muse", &now.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>()));
        let mcp = table.tools.and_then(|tools| tools.mcp).expect("muse names its MCP file");
        assert_eq!(mcp.path, "{home}/xdg/config/muse/settings.json");
        assert_eq!(mcp.defaults.get("schema_version"), Some(&serde_json::json!(1)));
        assert!(harness_upgrades("muse", &now, &now).is_empty(), "today's row has nothing to add");
    }

    /// A Muse row seeded before its MCP file's defaults shipped is given
    /// them, alone or with its project skills, and a member's own keys stay.
    #[test]
    fn an_earlier_muse_row_is_given_its_mcp_defaults_and_a_members_own_stay() {
        let now = shipped(MUSE);
        let today: serde_json::Value = serde_json::from_str(&now["tools"]).unwrap();
        let row_with = |tools: serde_json::Value| {
            let mut row = now.clone();
            row.insert("tools".into(), tools.to_string());
            row
        };
        let given = |row: &BTreeMap<String, String>| -> serde_json::Value { serde_json::from_str(&harness_upgrades("muse", row, &now)["tools"]).unwrap() };

        // No defaults: today's, and the rest of its tools as the row has them.
        let mut earlier = today.clone();
        earlier["mcp"].as_object_mut().unwrap().remove("defaults");
        earlier["skills"] = "{home}/mine".into();
        earlier["mcp"]["at"] = "servers".into();
        let row = row_with(earlier.clone());
        let tools = given(&row);
        assert_eq!(tools["mcp"]["defaults"], serde_json::json!({"schema_version": 1}));
        assert_eq!(tools["skills"], "{home}/mine");
        assert_eq!(tools["mcp"]["at"], "servers");
        assert_eq!(tools["project_skills"], today["project_skills"]);
        let mut row = row;
        row.insert("tools".into(), tools.to_string());
        assert!(harness_upgrades("muse", &row, &now).is_empty(), "once is enough");

        // No defaults and no project skills: both, together.
        let mut both = earlier.clone();
        both.as_object_mut().unwrap().remove("project_skills");
        let tools = given(&row_with(both));
        assert_eq!(tools["mcp"]["defaults"], serde_json::json!({"schema_version": 1}));
        assert_eq!(tools["project_skills"], today["project_skills"]);
        assert_eq!(tools["skills"], "{home}/mine");

        // Project skills alone: its defaults stay as they are.
        let mut skills_only = today.clone();
        skills_only.as_object_mut().unwrap().remove("project_skills");
        let tools = given(&row_with(skills_only));
        assert_eq!(tools["project_skills"], today["project_skills"]);
        assert_eq!(tools["mcp"]["defaults"], serde_json::json!({"schema_version": 1}));

        // A member's own defaults: theirs kept, only the missing key added.
        let mut own = today.clone();
        own["mcp"]["defaults"] = serde_json::json!({"theme": "dark"});
        let tools = given(&row_with(own));
        assert_eq!(tools["mcp"]["defaults"], serde_json::json!({"theme": "dark", "schema_version": 1}));
        let mut own = today.clone();
        own["mcp"]["defaults"] = serde_json::json!({"schema_version": 2});
        assert!(harness_upgrades("muse", &row_with(own), &now).is_empty(), "a member's own value stays");

        // The member's own MCP file (another path, or another format): its
        // keys are theirs, left alone. A format left out is the shipped JSON.
        let mut moved = earlier.clone();
        moved["mcp"]["path"] = "{home}/mine/settings.json".into();
        assert!(harness_upgrades("muse", &row_with(moved), &now).is_empty());
        let mut toml = earlier.clone();
        toml["mcp"]["format"] = "toml".into();
        assert!(harness_upgrades("muse", &row_with(toml), &now).is_empty());
        let mut pathless = earlier.clone();
        pathless["mcp"].as_object_mut().unwrap().remove("path");
        assert!(harness_upgrades("muse", &row_with(pathless), &now).is_empty());
        let mut unnamed = earlier.clone();
        unnamed["mcp"].as_object_mut().unwrap().remove("format");
        assert_eq!(given(&row_with(unnamed))["mcp"]["defaults"], serde_json::json!({"schema_version": 1}));

        // No MCP file, or defaults that are not an object: left alone.
        let mut none = today.clone();
        none.as_object_mut().unwrap().remove("mcp");
        assert!(harness_upgrades("muse", &row_with(none), &now).is_empty());
        let mut odd = today.clone();
        odd["mcp"]["defaults"] = "mine".into();
        assert!(harness_upgrades("muse", &row_with(odd), &now).is_empty());
    }

    #[test]
    fn an_earlier_muse_row_is_given_its_model_and_a_members_choice_stays() {
        let now = shipped(MUSE);
        assert_eq!(now.get("model_in_run").map(String::as_str), Some("true"), "Muse is given the thread's model on each run");
        let mut row = now.clone();
        row.remove("model_in_run");
        row.insert("env.MINE".into(), "1".into());
        let changes = harness_upgrades("muse", &row, &now);
        assert_eq!(changes, BTreeMap::from([("model_in_run".to_owned(), "true".to_owned())]));
        row.extend(changes);
        assert!(harness_upgrades("muse", &row, &now).is_empty(), "once is enough");
        row.insert("model_in_run".into(), "false".into());
        assert!(harness_upgrades("muse", &row, &now).is_empty(), "a member who turned it off keeps it off");
    }

    #[test]
    fn an_earlier_antigravity_row_is_given_its_model_and_a_members_choice_stays() {
        let now = shipped(ANTIGRAVITY);
        let mut row = now.clone();
        row.remove("model_in_run");
        row.insert("env.MINE".into(), "1".into());
        let changes = harness_upgrades("antigravity", &row, &now);
        assert_eq!(changes, BTreeMap::from([("model_in_run".to_owned(), "true".to_owned())]));
        row.extend(changes);
        assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "once is enough");
        row.insert("model_in_run".into(), "false".into());
        assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "a member who turned it off keeps it off");
    }

    #[test]
    fn an_earlier_antigravity_row_is_given_its_api_route_and_a_members_account_stays() {
        let now = shipped(ANTIGRAVITY);
        // As an earlier hub shipped it: an empty account, no API route.
        let mut row = now.clone();
        row.insert("account".into(), "{}".into());
        for key in ANTIGRAVITY_API_KEYS {
            assert!(row.remove(*key).is_some(), "{key} ships today");
        }
        row.insert("env.MINE".into(), "1".into());
        let changes = harness_upgrades("antigravity", &row, &now);
        let mut keys: Vec<&str> = changes.keys().map(String::as_str).collect();
        keys.sort();
        let mut wanted = vec!["account"];
        wanted.extend(ANTIGRAVITY_API_KEYS);
        wanted.sort();
        assert_eq!(keys, wanted);
        assert_eq!(changes["env.AGY_ACP_ENABLE_GATEWAY_AUTH"], "1");
        assert_eq!(changes["env.AGY_LLM_GATEWAY_URL"], "{address}");
        assert_eq!(changes["env.AGY_LLM_GATEWAY_API_KEY"], "{token}");
        assert_eq!(changes["env.AGY_LLM_GATEWAY_MODELS"], "{api_models}");
        assert_eq!(changes[ANTIGRAVITY_SETTINGS], now[ANTIGRAVITY_SETTINGS]);
        assert!(now[ANTIGRAVITY_SETTINGS].contains("\"type\":\"gateway\""));
        let account: serde_json::Value = serde_json::from_str(&changes["account"]).unwrap();
        for gone in ["AGY_ACP_ENABLE_GATEWAY_AUTH", "AGY_LLM_GATEWAY_URL", "AGY_LLM_GATEWAY_API_KEY", "AGY_LLM_GATEWAY_HEADERS", "AGY_LLM_GATEWAY_MODELS", "GEMINI_API_KEY", "GOOGLE_GEMINI_BASE_URL"] {
            assert!(account["drop_env"].as_array().unwrap().iter().any(|name| name == gone), "{gone} is dropped on the account");
        }
        assert!(account["files"][0]["body"].as_str().unwrap().contains("oauth-personal"), "a Google sign-in stays one");
        row.extend(changes);
        assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "once is enough");
        // A row with no account at all is brought up the same way; a value a member set stays.
        let mut bare = row.clone();
        bare.remove("account");
        bare.insert("env.AGY_LLM_GATEWAY_URL".into(), "https://mine.example".into());
        let changes = harness_upgrades("antigravity", &bare, &now);
        assert!(changes.contains_key("account") && !changes.contains_key("env.AGY_LLM_GATEWAY_URL"));
        // An account a member wrote: nothing of the API route is added.
        let mut mine = row.clone();
        mine.insert("account".into(), r#"{"env":{"MINE":"2"}}"#.into());
        for key in ANTIGRAVITY_API_KEYS {
            mine.remove(*key);
        }
        assert!(harness_upgrades("antigravity", &mine, &now).is_empty());
    }

    /// A row an earlier hub seeded, before Antigravity's sessions were read:
    /// today's are added once; a member's own shape stays.
    #[test]
    fn an_antigravity_row_seeded_before_its_sessions_were_read_is_given_them() {
        let now = shipped(ANTIGRAVITY);
        let shape: pill_proto::wire::SessionShape = serde_json::from_str(&now["sessions"]).unwrap();
        assert_eq!(shape.files, "{id}.db");
        assert!(shape.rows.as_ref().is_some_and(|rows| rows.protobuf == ["step"]), "its steps are protocol buffers");
        let mut row = now.clone();
        row.remove("sessions");
        assert_eq!(harness_upgrades("antigravity", &row, &now), BTreeMap::from([("sessions".to_owned(), now["sessions"].clone())]));
        row.insert("sessions".into(), now["sessions"].clone());
        assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "once is enough");
        // A member's own shape stays theirs; only where its runs' usage is
        // read is added.
        row.insert("sessions".into(), r#"{"folder":"~/mine","files":"{id}.db"}"#.into());
        let changes = harness_upgrades("antigravity", &row, &now);
        assert_eq!(changes.keys().collect::<Vec<_>>(), ["sessions"]);
        assert!(same_json(&changes["sessions"], r#"{"folder":"~/mine","files":"{id}.db","usage_in":"{home}/.gemini/antigravity-acp/conversations"}"#), "{}", changes["sessions"]);
        row.extend(changes);
        assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "once is enough");
    }

    /// Antigravity's `sessions` as each earlier hub shipped them, pinned as
    /// they shipped: the first (ACP's folder alone, before 52e2265a9) and
    /// agy 1.5's (its CLI's folder first, 52e2265a9 until W8a). Neither says
    /// where its runs' usage is read.
    const ANTIGRAVITY_EARLIER_SESSIONS: [&str; 2] = [include_str!("antigravity_sessions_1.json"), include_str!("antigravity_sessions_1_5.json")];

    /// A row given its sessions before its runs' usage was read from them
    /// (every hub before W8a): it is given today's, exactly, once; and they
    /// reach the node saying where its usage is read.
    #[test]
    fn an_antigravity_row_with_sessions_from_before_usage_was_read_is_given_usage_in() {
        let now = shipped(ANTIGRAVITY);
        for earlier in ANTIGRAVITY_EARLIER_SESSIONS {
            let mut row = now.clone();
            row.insert("sessions".into(), earlier.to_owned());
            assert!(table_of(&super::tests::harness("antigravity", &row.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>())).sessions.unwrap().usage_in.is_none(), "read nowhere: {earlier}");
            let changes = harness_upgrades("antigravity", &row, &now);
            assert_eq!(changes.keys().collect::<Vec<_>>(), ["sessions"], "{earlier}");
            assert!(same_json(&changes["sessions"], &now["sessions"]), "today's, exactly: {}", changes["sessions"]);
            row.extend(changes);
            let table = table_of(&super::tests::harness("antigravity", &row.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>()));
            let shape = table.sessions.unwrap();
            assert_eq!(shape.usage_in.as_deref(), Some("{home}/.gemini/antigravity-acp/conversations"));
            assert_eq!((shape.folder.as_str(), shape.folder_else.as_slice()), ("~/.gemini/antigravity-cli/conversations", ["~/.gemini/antigravity-acp/conversations".to_owned()].as_slice()));
            assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "once is enough");
        }
    }

    /// What a member set in their sessions stays: their own `usage_in` or
    /// `place_in` (none is added), their own folder (not moved), and a
    /// `folder_else` of their own beside the first shipped folder.
    #[test]
    fn a_members_own_antigravity_usage_in_place_in_and_folders_stay() {
        let now = shipped(ANTIGRAVITY);
        let [first, _] = ANTIGRAVITY_EARLIER_SESSIONS;
        let with = |key: &str, value: serde_json::Value| {
            let mut sessions: serde_json::Value = serde_json::from_str(first).unwrap();
            sessions[key] = value;
            let mut row = now.clone();
            row.insert("sessions".into(), sessions.to_string());
            row
        };
        for (key, value) in [("usage_in", "{home}/mine"), ("place_in", "{home}/.gemini/antigravity-acp/conversations")] {
            let row = with(key, value.into());
            let changes = harness_upgrades("antigravity", &row, &now);
            let sessions: serde_json::Value = serde_json::from_str(&changes["sessions"]).unwrap();
            assert_eq!(sessions[key], value, "{key}: theirs");
            assert!(sessions.get(if key == "usage_in" { "place_in" } else { "usage_in" }).is_none(), "{key}: nothing added beside it");
            assert_eq!(sessions["folder"], "~/.gemini/antigravity-cli/conversations", "{key}: the first folder still moves");
        }
        // An own `folder_else` beside the first folder: the folders stay, usage_in is added.
        let row = with("folder_else", serde_json::json!(["~/elsewhere"]));
        let sessions: serde_json::Value = serde_json::from_str(&harness_upgrades("antigravity", &row, &now)["sessions"]).unwrap();
        assert_eq!((&sessions["folder"], &sessions["folder_else"]), (&serde_json::json!(ANTIGRAVITY_SESSIONS_FOLDER_1), &serde_json::json!(["~/elsewhere"])));
        assert_eq!(sessions["usage_in"], "{home}/.gemini/antigravity-acp/conversations");
        // An own `usage_in` and folder: nothing.
        let mut row = with("usage_in", "{home}/mine".into());
        row.insert("sessions".into(), r#"{"folder":"~/mine","files":"{id}.db","usage_in":"{home}/mine"}"#.into());
        assert!(harness_upgrades("antigravity", &row, &now).is_empty());
        // Not an object: the member's own, left as it is.
        row.insert("sessions".into(), "[]".into());
        assert!(harness_upgrades("antigravity", &row, &now).is_empty());
    }

    /// A row the first gateway sign-in's hub seeded (agy 1.3.0): the CLI's
    /// wire and helper-model keys it lacks, and the account that drops them
    /// and the rest of the gateway's variables; a member's own value stays.
    #[test]
    fn a_first_gateway_antigravity_row_gets_the_clis_keys_one_by_one() {
        let now = shipped(ANTIGRAVITY);
        let later = ["env.AGY_LLM_GATEWAY_WIRE_PROTOCOL", "env.AGY_LLM_GATEWAY_TIER_PRO", "env.AGY_LLM_GATEWAY_TIER_FLASH", "env.AGY_LLM_GATEWAY_TIER_FLASH_LITE"];
        let mut row = now.clone();
        for key in later {
            assert!(row.remove(key).is_some(), "{key} ships today");
        }
        row.insert("account".into(), ANTIGRAVITY_GATEWAY_ACCOUNT_1.into());
        row.insert("env.AGY_LLM_GATEWAY_TIER_PRO".into(), "my-pro".into());
        let changes = harness_upgrades("antigravity", &row, &now);
        let mut keys: Vec<&str> = changes.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["account", "env.AGY_LLM_GATEWAY_TIER_FLASH", "env.AGY_LLM_GATEWAY_TIER_FLASH_LITE", "env.AGY_LLM_GATEWAY_WIRE_PROTOCOL"]);
        assert_eq!(changes["env.AGY_LLM_GATEWAY_WIRE_PROTOCOL"], "{model_format}");
        assert_eq!(changes["env.AGY_LLM_GATEWAY_TIER_FLASH_LITE"], "{model}");
        assert!(same_json(&changes["account"], &now["account"]));
        row.extend(changes);
        assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "once is enough");
        // Every variable of the API route is dropped on the account.
        let account: serde_json::Value = serde_json::from_str(&now["account"]).unwrap();
        let dropped: Vec<&str> = account["drop_env"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        for key in ANTIGRAVITY_API_KEYS.iter().filter_map(|key| key.strip_prefix("env.")) {
            assert!(dropped.contains(&key), "{key} is dropped on the account");
        }
        for key in ["AGY_LLM_GATEWAY_PROXY_URL", "AGY_LLM_GATEWAY_CA_CERT", "AGY_GATEWAY_URL", "AGY_GATEWAY_API_KEY", "AGY_GATEWAY_HEADERS", "AGY_CA_CERT"] {
            assert!(dropped.contains(&key), "{key} is dropped on the account");
        }
    }

    /// A row as the hub that ran Antigravity on a Gemini API key shipped it
    /// (agy 1.2.1 never read that base URL): its key and base URL go, its
    /// `settings.json` signs in with the gateway, its account drops it all.
    #[test]
    fn a_gemini_key_antigravity_row_moves_to_the_gateway_sign_in() {
        let now = shipped(ANTIGRAVITY);
        let mut row = now.clone();
        for key in ANTIGRAVITY_API_KEYS {
            row.remove(*key);
        }
        row.insert("env.GEMINI_API_KEY".into(), "{token}".into());
        row.insert("env.GOOGLE_GEMINI_BASE_URL".into(), "{address}".into());
        row.insert(ANTIGRAVITY_SETTINGS.into(), ANTIGRAVITY_GEMINI_KEY_SETTINGS.into());
        row.insert("account".into(), ANTIGRAVITY_GEMINI_KEY_ACCOUNT.into());
        let changes = harness_upgrades("antigravity", &row, &now);
        assert_eq!(changes["env.GEMINI_API_KEY"], "", "taken away");
        assert_eq!(changes["env.GOOGLE_GEMINI_BASE_URL"], "", "taken away");
        assert_eq!(changes[ANTIGRAVITY_SETTINGS], now[ANTIGRAVITY_SETTINGS]);
        assert!(same_json(&changes["account"], &now["account"]));
        // Applied as the record applies it: an empty value removes the key.
        for (key, value) in &changes {
            if value.is_empty() {
                row.remove(key);
            } else {
                row.insert(key.clone(), value.clone());
            }
        }
        assert_eq!(row, now, "today's row, exactly");
        assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "once is enough");
        // A member's own key or settings stay theirs.
        let mut kept = now.clone();
        for key in ANTIGRAVITY_API_KEYS {
            kept.remove(*key);
        }
        kept.insert("env.GEMINI_API_KEY".into(), "my-own-key".into());
        kept.insert(ANTIGRAVITY_SETTINGS.into(), "{\"auth\":{\"type\":\"agent-platform\"}}\n".into());
        kept.insert("account".into(), ANTIGRAVITY_GEMINI_KEY_ACCOUNT.into());
        let changes = harness_upgrades("antigravity", &kept, &now);
        assert!(!changes.contains_key("env.GEMINI_API_KEY") && !changes.contains_key(ANTIGRAVITY_SETTINGS), "{changes:?}");
    }

    /// agy gives `$GEMINI_HOME/antigravity-cli/skills` as its commands'
    /// default working folder: today's defaults make it, and a row seeded
    /// with only `config/skills` is given it once, its own folders and the
    /// rest of its home kept.
    #[test]
    fn an_antigravity_home_seeded_before_its_cli_skills_folder_is_given_it() {
        const CLI_SKILLS: &str = ".gemini/antigravity-cli/skills";
        let now = shipped(ANTIGRAVITY);
        let home: serde_json::Value = serde_json::from_str(&now["home"]).unwrap();
        let dirs: Vec<&str> = home["dirs"].as_array().unwrap().iter().filter_map(|dir| dir.as_str()).collect();
        assert_eq!(dirs, [".gemini/config/skills", CLI_SKILLS], "today's defaults make agy's skills folders");
        assert!(harness_upgrades("antigravity", &now, &now).is_empty(), "today's row needs nothing");

        // As an earlier hub seeded it, with a member's own folder and variable.
        let mut row = now.clone();
        let mut earlier = home.clone();
        earlier["dirs"] = serde_json::json!([".gemini/config/skills", "mine/"]);
        earlier["env"]["MINE"] = serde_json::json!("1");
        row.insert("home".into(), earlier.to_string());
        let changes = harness_upgrades("antigravity", &row, &now);
        assert_eq!(changes.keys().collect::<Vec<_>>(), ["home"]);
        let upgraded: serde_json::Value = serde_json::from_str(&changes["home"]).unwrap();
        assert_eq!(upgraded["dirs"], serde_json::json!([".gemini/config/skills", "mine/", CLI_SKILLS]));
        assert_eq!(upgraded["env"]["MINE"], "1", "the rest of the home stays");
        assert_eq!(upgraded["env"]["GEMINI_HOME"], home["env"]["GEMINI_HOME"]);
        // What the node reads back makes the folder.
        let table: pill_proto::wire::HarnessHome = serde_json::from_value(upgraded).unwrap();
        assert!(table.dirs.iter().any(|dir| dir == CLI_SKILLS));
        row.extend(changes);
        assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "once is enough");

        // Already named, however written: nothing. A home with no folders
        // gets today's; one that cannot be read, or folders that are not a
        // list, are the member's and stay.
        let mut spelled = home.clone();
        spelled["dirs"] = serde_json::json!(["/.gemini/config/skills/", ".gemini/antigravity-cli/skills/"]);
        row.insert("home".into(), spelled.to_string());
        assert!(harness_upgrades("antigravity", &row, &now).is_empty());
        let mut none = home.clone();
        none.as_object_mut().unwrap().remove("dirs");
        row.insert("home".into(), none.to_string());
        let given: serde_json::Value = serde_json::from_str(&harness_upgrades("antigravity", &row, &now)["home"]).unwrap();
        assert_eq!(given["dirs"], home["dirs"]);
        let mut not_a_list = home.clone();
        not_a_list["dirs"] = serde_json::json!("mine");
        for theirs in ["not json".to_owned(), not_a_list.to_string()] {
            row.insert("home".into(), theirs.clone());
            assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "{theirs}");
        }
    }

    /// agy 1.6.1 and earlier stop their own updater only on `"true"`: a
    /// home seeded with the `"1"` shipped before, or with none, is given
    /// today's `"true"` once, with its folders in the same pass where they
    /// are behind too; a member's own value, and the rest of the home, stay.
    #[test]
    fn an_antigravity_home_seeded_with_the_auto_update_switch_agy_ignores_is_given_the_one_it_reads() {
        let now = shipped(ANTIGRAVITY);
        let home: serde_json::Value = serde_json::from_str(&now["home"]).unwrap();
        assert_eq!(home["env"][AGY_NO_AUTO_UPDATE], "true", "today's defaults switch agy's updater off as agy reads it");
        assert!(harness_upgrades("antigravity", &now, &now).is_empty(), "today's row needs nothing");

        let upgraded = |row: &BTreeMap<String, String>| -> serde_json::Value {
            let changes = harness_upgrades("antigravity", row, &now);
            assert_eq!(changes.keys().collect::<Vec<_>>(), ["home"], "{changes:?}");
            serde_json::from_str(&changes["home"]).unwrap()
        };

        // The "1" shipped before, beside a member's own variable: "true".
        let mut row = now.clone();
        let mut earlier = home.clone();
        earlier["env"][AGY_NO_AUTO_UPDATE] = AGY_NO_AUTO_UPDATE_1.into();
        earlier["env"]["MINE"] = "1".into();
        row.insert("home".into(), earlier.to_string());
        let given = upgraded(&row);
        assert_eq!(given["env"][AGY_NO_AUTO_UPDATE], "true");
        assert_eq!(given["env"]["MINE"], "1", "the rest of the home stays");
        assert_eq!(given["env"]["GEMINI_HOME"], home["env"]["GEMINI_HOME"]);
        assert_eq!(given["dirs"], home["dirs"]);
        let table: pill_proto::wire::HarnessHome = serde_json::from_value(given.clone()).unwrap();
        assert_eq!(table.env.get(AGY_NO_AUTO_UPDATE).map(String::as_str), Some("true"));
        row.insert("home".into(), given.to_string());
        assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "once is enough");

        // None at all: added.
        let mut missing = home.clone();
        missing["env"].as_object_mut().unwrap().remove(AGY_NO_AUTO_UPDATE);
        row.insert("home".into(), missing.to_string());
        let given = upgraded(&row);
        assert_eq!(given["env"][AGY_NO_AUTO_UPDATE], "true");
        assert_eq!(given["env"]["SSH_CONNECTION"], home["env"]["SSH_CONNECTION"]);

        // No `env` at all: one with the switch alone, the rest as it was.
        let mut no_env = home.clone();
        no_env.as_object_mut().unwrap().remove("env");
        row.insert("home".into(), no_env.to_string());
        let given = upgraded(&row);
        assert_eq!(given["env"], serde_json::json!({ AGY_NO_AUTO_UPDATE: "true" }));
        assert_eq!(given["dirs"], home["dirs"]);
        row.insert("home".into(), given.to_string());
        assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "once is enough");

        // Neither `env` nor folders: one pass gives both.
        row.insert("home".into(), "{}".into());
        let given = upgraded(&row);
        assert_eq!(given, serde_json::json!({ "dirs": home["dirs"], "env": { AGY_NO_AUTO_UPDATE: "true" } }));

        // Behind on both its folders and the switch: one pass gives both.
        let mut both = home.clone();
        both["dirs"] = serde_json::json!([".gemini/config/skills"]);
        both["env"][AGY_NO_AUTO_UPDATE] = AGY_NO_AUTO_UPDATE_1.into();
        row.insert("home".into(), both.to_string());
        let given = upgraded(&row);
        assert_eq!(given["dirs"], home["dirs"]);
        assert_eq!(given["env"][AGY_NO_AUTO_UPDATE], "true");
        row.insert("home".into(), given.to_string());
        assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "once is enough");

        // Behind on its folders alone: the switch stays as the row has it.
        let mut dirs_only = home.clone();
        dirs_only["dirs"] = serde_json::json!([".gemini/config/skills"]);
        dirs_only["env"][AGY_NO_AUTO_UPDATE] = "false".into();
        row.insert("home".into(), dirs_only.to_string());
        let given = upgraded(&row);
        assert_eq!(given["dirs"], home["dirs"]);
        assert_eq!(given["env"][AGY_NO_AUTO_UPDATE], "false", "a member's own value stays");

        // A member's own value, or a home whose env is not an object: stays.
        for theirs in [serde_json::json!("0"), serde_json::json!("false"), serde_json::json!(1)] {
            let mut own = home.clone();
            own["env"][AGY_NO_AUTO_UPDATE] = theirs.clone();
            row.insert("home".into(), own.to_string());
            assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "{theirs}");
        }
        for theirs in [serde_json::json!("mine"), serde_json::Value::Null] {
            let mut odd = home.clone();
            odd["env"] = theirs.clone();
            row.insert("home".into(), odd.to_string());
            assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "{theirs}");
        }

        // A shipped home that names no value gives none.
        let mut bare_now = now.clone();
        let mut bare_home = home.clone();
        bare_home["env"].as_object_mut().unwrap().remove(AGY_NO_AUTO_UPDATE);
        bare_now.insert("home".into(), bare_home.to_string());
        row.insert("home".into(), bare_home.to_string());
        assert!(harness_upgrades("antigravity", &row, &bare_now).is_empty());
    }

    /// Muse's API route ships as one: the thread's token as `META_API_KEY`,
    /// Meta's hosted web tools off, `settings.json` pointing Muse at the
    /// gateway, and the account that takes all of it away again.
    #[test]
    fn muse_ships_its_api_route_and_the_account_that_drops_it() {
        let now = shipped(MUSE);
        assert_eq!(now["env.META_API_KEY"], "{token}");
        assert_eq!(now["env.MUSE_WEB_SEARCH_MODE"], "off");
        let api: serde_json::Value = serde_json::from_str(&now[MUSE_SETTINGS]).unwrap();
        assert_eq!(api, serde_json::json!({"schema_version": 1, "endpoint_transport": {"base_url": "{address}/v1", "auth": "bearer"}}));
        let account: serde_json::Value = serde_json::from_str(&now["account"]).unwrap();
        assert_eq!(account["drop_env"], serde_json::json!(["META_API_KEY", "MUSE_WEB_SEARCH_MODE"]));
        assert_eq!(account["files"][0]["path"], "{home}/xdg/config/muse/settings.json");
        let own: serde_json::Value = serde_json::from_str(account["files"][0]["body"].as_str().unwrap()).unwrap();
        assert_eq!(own, serde_json::json!({"schema_version": 1}), "no endpoint_transport on its account");
        for key in MUSE_API_KEYS {
            assert!(now.contains_key(*key), "{key}");
        }
    }

    /// A Muse row seeded before its telemetry and contributor-mode switches
    /// shipped is given each it lacks, key by key; a member's own value
    /// stays, and once is enough. Neither is dropped on its account. A bare
    /// row is the hydration's, not this.
    #[test]
    fn an_earlier_muse_row_is_given_its_telemetry_switches_and_a_members_own_stay() {
        let now = shipped(MUSE);
        assert_eq!(now["env.TBH_DISABLE_TELEMETRY"], "1");
        assert_eq!(now["env.MUSE_CONTRIBUTOR_MODE"], "0");
        let account: serde_json::Value = serde_json::from_str(&now["account"]).unwrap();
        for name in ["TBH_DISABLE_TELEMETRY", "MUSE_CONTRIBUTOR_MODE"] {
            assert!(!account["drop_env"].as_array().unwrap().iter().any(|dropped| dropped == name), "{name} kept on its account");
        }

        let mut row = now.clone();
        for key in MUSE_LATER_KEYS {
            row.remove(*key);
        }
        let changes = harness_upgrades("muse", &row, &now);
        let later: BTreeMap<String, String> = MUSE_LATER_KEYS.iter().map(|key| ((*key).to_owned(), now[*key].clone())).collect();
        assert_eq!(changes, later);
        row.extend(changes);
        assert!(harness_upgrades("muse", &row, &now).is_empty(), "once is enough");

        // A member's own value stays; only the one they lack is given.
        let mut own = now.clone();
        own.remove("env.TBH_DISABLE_TELEMETRY");
        own.insert("env.MUSE_CONTRIBUTOR_MODE".into(), "1".into());
        let changes = harness_upgrades("muse", &own, &now);
        assert_eq!(changes, BTreeMap::from([("env.TBH_DISABLE_TELEMETRY".to_owned(), "1".to_owned())]));

        // Seeded before its API route too: both upgrades at once.
        let mut oldest = row.clone();
        for key in MUSE_API_KEYS.iter().chain(MUSE_LATER_KEYS) {
            oldest.remove(*key);
        }
        let changes = harness_upgrades("muse", &oldest, &now);
        assert_eq!(changes.len(), MUSE_API_KEYS.len() + MUSE_LATER_KEYS.len(), "{changes:?}");
        assert!(harness_upgrades("muse", &BTreeMap::new(), &now).is_empty(), "a bare row: the hydration's");
    }

    /// A Muse row an earlier hub seeded (before its API route shipped) is
    /// given all four of its API settings at once; once given, nothing more.
    #[test]
    fn an_earlier_muse_row_is_given_its_api_route_whole() {
        let now = shipped(MUSE);
        let mut row = now.clone();
        for key in MUSE_API_KEYS {
            row.remove(*key);
        }
        row.insert("env.MINE".into(), "1".into());
        let changes = harness_upgrades("muse", &row, &now);
        for key in MUSE_API_KEYS {
            assert_eq!(changes.get(*key), now.get(*key), "{key}");
        }
        assert_eq!(changes.len(), MUSE_API_KEYS.len(), "{changes:?}");
        row.extend(changes);
        assert!(harness_upgrades("muse", &row, &now).is_empty(), "once is enough");
        assert_eq!(row.get("env.MINE").map(String::as_str), Some("1"), "a member's own stays");
        // The row the node is told: the gateway in API mode, none of it on
        // its account.
        let table = table_of(&super::tests::harness("muse", &row.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>()));
        assert_eq!(table.env.get("META_API_KEY").map(String::as_str), Some("{token}"));
        let account = table.account.expect("its account");
        assert!(account.drop_env.contains(&"META_API_KEY".to_owned()) && account.drop_env.contains(&"MUSE_WEB_SEARCH_MODE".to_owned()));
    }

    /// A Muse row holding any one of its API settings is a member's or half
    /// made: given none of them, so the thread's token never goes out as
    /// `META_API_KEY` without the file that points Muse at the gateway.
    #[test]
    fn a_muse_row_holding_any_api_setting_is_never_given_the_rest() {
        let now = shipped(MUSE);
        let mut bare = now.clone();
        for key in MUSE_API_KEYS {
            bare.remove(*key);
        }
        for kept in MUSE_API_KEYS {
            let mut row = bare.clone();
            row.insert((*kept).to_owned(), "a member's own".into());
            let changes = harness_upgrades("muse", &row, &now);
            for key in MUSE_API_KEYS {
                assert!(!changes.contains_key(*key), "{kept} held: {key} given");
            }
        }
        // A token of the member's alone, with no file: still nothing.
        let mut token_only = bare.clone();
        token_only.insert("env.META_API_KEY".into(), "{token}".into());
        assert!(harness_upgrades("muse", &token_only, &now).is_empty());
        // Every one but the file (half made the other way): nothing.
        let mut no_file = now.clone();
        no_file.remove(MUSE_SETTINGS);
        assert!(harness_upgrades("muse", &no_file, &now).is_empty());
        // A row no earlier hub seeded (bare): the hydration's, not this.
        assert!(harness_upgrades("muse", &BTreeMap::new(), &now).is_empty());
    }

    /// A Muse row whose home has it read its settings anywhere but
    /// `{home}/xdg/config` (a member's own home, none, or one that cannot be
    /// read) is never given the API route: the thread's token would go to
    /// `api.meta.ai` with no `settings.json` naming the gateway read.
    #[test]
    fn a_muse_row_whose_home_reads_its_settings_elsewhere_is_never_given_the_api_route() {
        let now = shipped(MUSE);
        let mut bare = now.clone();
        for key in MUSE_API_KEYS {
            bare.remove(*key);
        }
        let mut home: serde_json::Value = serde_json::from_str(&now["home"]).unwrap();
        assert_eq!(home["env"]["XDG_CONFIG_HOME"], MUSE_CONFIG_HOME, "today's home reads it there");
        home["env"]["XDG_CONFIG_HOME"] = "{home}/elsewhere".into();
        let mut moved = bare.clone();
        moved.insert("home".into(), home.to_string());
        let mut no_home = bare.clone();
        no_home.remove("home");
        let mut odd = bare.clone();
        odd.insert("home".into(), "not json".into());
        for (what, row) in [("moved", moved), ("no home", no_home), ("odd", odd)] {
            let changes = harness_upgrades("muse", &row, &now);
            for key in MUSE_API_KEYS {
                assert!(!changes.contains_key(*key), "{what}: {key}");
            }
        }
        // Its own home as shipped: given it.
        assert!(MUSE_API_KEYS.iter().all(|key| harness_upgrades("muse", &bare, &now).contains_key(*key)));
    }

    #[test]
    fn an_earlier_muse_install_runs_with_bash_and_a_members_install_stays() {
        let now = shipped(MUSE);
        let mut setup: serde_json::Value = serde_json::from_str(&now["setup"]).unwrap();
        setup["install"]["run"] = MUSE_INSTALL_SH.into();
        setup["places"] = serde_json::json!(["~/.local/bin", "~/my/bin"]);
        let mut row = now.clone();
        row.insert("setup".into(), setup.to_string());
        let changes = harness_upgrades("muse", &row, &now);
        let upgraded: serde_json::Value = serde_json::from_str(&changes["setup"]).unwrap();
        let today: serde_json::Value = serde_json::from_str(&now["setup"]).unwrap();
        assert_eq!(upgraded["install"]["run"], today["install"]["run"]);
        assert_eq!(upgraded["places"], serde_json::json!(["~/.local/bin", "~/my/bin"]), "the rest of the row's setup stays");
        row.extend(changes);
        assert!(harness_upgrades("muse", &row, &now).is_empty(), "once is enough");
        // An install a member wrote is theirs.
        setup["install"]["run"] = "curl -fsSL https://example.com/muse.sh | sh".into();
        row.insert("setup".into(), setup.to_string());
        assert!(harness_upgrades("muse", &row, &now).is_empty());
    }

    const OPENCODE: &str = include_str!("../../../harnesses/opencode.json");
    const OPENCODE_DISABLE_CLAUDE_CODE: &str = "env.OPENCODE_DISABLE_CLAUDE_CODE";

    /// OpenCode kept from Claude Code's `CLAUDE.md`: a row seeded without
    /// `OPENCODE_DISABLE_CLAUDE_CODE` gains it as shipped, a member's own
    /// value stays. Its versions passed over: a row still with the rule
    /// shipped when OpenCode 1 alone was (or none) gets today's, which takes
    /// nothing before 2.3.1; a rule of a member's own stays. Once is enough.
    #[test]
    fn an_opencode_row_gains_claude_md_isolation_and_todays_versions_passed_over() {
        let now = shipped(OPENCODE);
        assert_eq!(now[OPENCODE_DISABLE_CLAUDE_CODE], "1");
        let today: serde_json::Value = serde_json::from_str(&now["setup"]).unwrap();
        assert_eq!(today["unsupported"]["versions"], serde_json::json!(["0.*", "1.*", "2.0.*", "2.1.*", "2.2.*", "2.3.0"]));
        assert_eq!(today["unsupported"]["except"], serde_json::json!(["0.0.0-*"]));
        let rule: pill_proto::wire::UnsupportedVersions = serde_json::from_value(today["unsupported"].clone()).unwrap();
        for (said, out) in [("2.2.9", true), ("2.3.0", true), ("1.18.21", true), ("0.0.0-beta-1", false), ("2.3.1", false), ("2.5.1", false), ("3.0.0", false)] {
            assert_eq!(rule.rules_out(said), out, "{said}");
        }
        let mut row = now.clone();
        for rule in OPENCODE_EARLIER_UNSUPPORTED {
            let mut earlier = today.clone();
            earlier["unsupported"] = serde_json::from_str(rule).unwrap();
            assert_ne!(earlier, today);
            row.remove(OPENCODE_DISABLE_CLAUDE_CODE);
            row.insert("setup".into(), earlier.to_string());
            let changes = harness_upgrades("opencode", &row, &now);
            assert_eq!(changes.keys().map(String::as_str).collect::<Vec<_>>(), [OPENCODE_DISABLE_CLAUDE_CODE, "setup"]);
            assert_eq!(changes[OPENCODE_DISABLE_CLAUDE_CODE], "1");
            assert!(same_json(&changes["setup"], &now["setup"]), "{}", changes["setup"]);
            row.extend(changes);
            assert!(harness_upgrades("opencode", &row, &now).is_empty(), "once is enough");
        }

        // A setup naming no versions passed over gets today's too.
        let mut none = today.clone();
        none.as_object_mut().unwrap().remove("unsupported");
        row.insert("setup".into(), none.to_string());
        assert!(same_json(&harness_upgrades("opencode", &row, &now)["setup"], &now["setup"]));

        // A member's own word on either stays.
        let mut mine = today.clone();
        mine["unsupported"]["versions"] = serde_json::json!(["0.*"]);
        row.insert("setup".into(), mine.to_string());
        row.insert(OPENCODE_DISABLE_CLAUDE_CODE.into(), "0".into());
        assert!(harness_upgrades("opencode", &row, &now).is_empty(), "a member's own stays");
    }

    /// OpenCode's sessions: a row seeded before they were read gets today's,
    /// as does one still with an earlier shipped block; a member's own stays.
    #[test]
    fn opencode_sessions_missing_or_as_an_earlier_hub_shipped_them_become_todays() {
        let now = shipped(OPENCODE);
        let today = now["sessions"].clone();
        let isolated = (OPENCODE_DISABLE_CLAUDE_CODE.to_owned(), now[OPENCODE_DISABLE_CLAUDE_CODE].clone());
        let mut row = BTreeMap::from([("setup".to_owned(), now["setup"].clone()), isolated]);
        assert_eq!(harness_upgrades("opencode", &row, &now), BTreeMap::from([("sessions".to_owned(), today.clone())]), "seeded with no sessions");
        for earlier in OPENCODE_EARLIER_SESSIONS {
            row.insert("sessions".into(), (*earlier).to_owned());
            assert_eq!(harness_upgrades("opencode", &row, &now).get("sessions"), Some(&today));
        }
        // Today's reads 2.x without its background service.
        let commands: serde_json::Value = serde_json::from_str(&today).unwrap();
        for command in ["list", "read", "read_home", "import", "delete"] {
            assert!(commands["commands"][command].as_array().unwrap().iter().any(|word| word == "--standalone"), "{command}");
        }
        row.insert("sessions".into(), today);
        assert!(harness_upgrades("opencode", &row, &now).is_empty(), "once is enough");
        row.insert("sessions".into(), r#"{"folder":"~/mine","files":"*/{id}.json"}"#.into());
        assert!(harness_upgrades("opencode", &row, &now).is_empty(), "a member's own stays");
    }

    /// OpenCode's config as the hub before `pill-chat` seeded it (at
    /// `246affe60`).
    const OPENCODE_CONFIG_BEFORE_CHAT: &str = concat!(
        r#"{"$schema":"https://opencode.ai/config.json","model":"{env:PILL_MODEL_PROVIDER}/{env:PILL_MODEL}","small_model":"{env:PILL_MODEL_PROVIDER}/{env:PILL_MODEL}","autoupdate":false,"share":"disabled","provider":{"pill":{"name":"pill","npm":"@ai-sdk/anthropic","options":{"baseURL":"{address}/v1","apiKey":"{env:PILL_MODEL_KEY}"},"models":{"{env:PILL_MODEL}":{"name":"{env:PILL_MODEL}"}}},"pill-google":{"name":"pill (Google)","npm":"@ai-sdk/google","options":{"baseURL":"{address}/v1beta","apiKey":"{env:PILL_MODEL_KEY}"},"models":{"{env:PILL_MODEL}":{"name":"{env:PILL_MODEL}"}}},"pill-openai":{"name":"pill (OpenAI)","npm":"@ai-sdk/openai","options":{"baseURL":"{address}/v1","apiKey":"{env:PILL_MODEL_KEY}"},"models":{"{env:PILL_MODEL}":{"name":"{env:PILL_MODEL}"}}}},"agent":{"build":{"model":"{env:PILL_MODEL_PROVIDER}/{env:PILL_MODEL}"},"plan":{"model":"{env:PILL_MODEL_PROVIDER}/{env:PILL_MODEL}"}}}"#,
        "\n"
    );

    /// An OpenCode row seeded before `pill-chat` gains it, as shipped, and
    /// the list of the gateway's providers, and nothing else of its config
    /// changes (a member's own edits included); one that has both, or a
    /// config that is not JSON, is left alone.
    #[test]
    fn an_opencode_row_from_before_pill_chat_gains_it_and_nothing_else() {
        let now = shipped(OPENCODE);
        let today: serde_json::Value = serde_json::from_str(&now[OPENCODE_CONFIG]).unwrap();
        assert!(today["provider"].get("pill-chat").is_some(), "shipped today");
        // As seeded at 246affe60, and with a member's own edit beside it.
        let mut edited: serde_json::Value = serde_json::from_str(OPENCODE_CONFIG_BEFORE_CHAT).unwrap();
        edited["provider"]["pill"]["options"]["timeout"] = serde_json::json!(600000);
        edited["provider"]["mine"] = serde_json::json!({ "npm": "@ai-sdk/openai-compatible", "options": { "baseURL": "http://127.0.0.1:1234/v1" } });
        edited["theme"] = serde_json::json!("dark");
        for before in [OPENCODE_CONFIG_BEFORE_CHAT.to_owned(), format!("{edited}\n")] {
            let row = BTreeMap::from([
                ("setup".to_owned(), now["setup"].clone()),
                ("sessions".to_owned(), now["sessions"].clone()),
                (OPENCODE_DISABLE_CLAUDE_CODE.to_owned(), now[OPENCODE_DISABLE_CLAUDE_CODE].clone()),
                (OPENCODE_CONFIG.to_owned(), before.clone()),
            ]);
            let upgrades = harness_upgrades("opencode", &row, &now);
            assert_eq!(upgrades.keys().collect::<Vec<_>>(), [OPENCODE_CONFIG], "only the config");
            let after = &upgrades[OPENCODE_CONFIG];
            assert!(after.ends_with('\n'));
            let mut after: serde_json::Value = serde_json::from_str(after).unwrap();
            assert_eq!(after["provider"]["pill-chat"], today["provider"]["pill-chat"], "as shipped");
            after["provider"].as_object_mut().unwrap().remove("pill-chat");
            assert_eq!(after.as_object_mut().unwrap().remove("enabled_providers").as_ref(), Some(&today["enabled_providers"]));
            assert_eq!(after, serde_json::from_str::<serde_json::Value>(&before).unwrap(), "nothing else changes");
            // Upgraded again: nothing to do.
            let mut again = row.clone();
            again.insert(OPENCODE_CONFIG.to_owned(), upgrades[OPENCODE_CONFIG].clone());
            assert!(harness_upgrades("opencode", &again, &now).is_empty(), "once is enough");
        }
        // Today's, or a config that is not a JSON object: alone.
        for config in [now[OPENCODE_CONFIG].clone(), "not json".to_owned(), "[]".to_owned()] {
            let row = BTreeMap::from([
                ("setup".to_owned(), now["setup"].clone()),
                ("sessions".to_owned(), now["sessions"].clone()),
                (OPENCODE_DISABLE_CLAUDE_CODE.to_owned(), now[OPENCODE_DISABLE_CLAUDE_CODE].clone()),
                (OPENCODE_CONFIG.to_owned(), config),
            ]);
            assert!(harness_upgrades("opencode", &row, &now).is_empty());
        }
    }

    /// OpenCode's runs through the gateway may use its providers alone: the
    /// shipped config names every one it defines, and its account's none.
    #[test]
    fn opencode_ships_kept_to_the_gateways_providers_and_its_account_to_none() {
        let now = shipped(OPENCODE);
        let config: serde_json::Value = serde_json::from_str(&now[OPENCODE_CONFIG]).unwrap();
        let names = |list: Vec<&str>| list.into_iter().map(str::to_owned).collect::<std::collections::BTreeSet<_>>();
        let listed = names(config["enabled_providers"].as_array().unwrap().iter().map(|name| name.as_str().unwrap()).collect());
        assert_eq!(listed, names(config["provider"].as_object().unwrap().keys().map(String::as_str).collect()));
        assert_eq!(listed, names(vec!["pill", "pill-google", "pill-openai", "pill-chat"]));
        assert!(!now["account"].contains("enabled_providers"), "{}", now["account"]);
    }

    /// An OpenCode row saved before its runs through the gateway were kept to
    /// the gateway's providers gains the list, in the config file its home
    /// names, in place of one of a member's own; every other part of the row
    /// (its account, Code Mode, MCP servers, compaction) stays. Once.
    #[test]
    fn an_opencode_row_is_kept_to_the_gateways_providers_in_the_config_it_reads() {
        let now = shipped(OPENCODE);
        let today: serde_json::Value = serde_json::from_str(&now[OPENCODE_CONFIG]).unwrap();
        let mut before = today.clone();
        before.as_object_mut().unwrap().remove("enabled_providers");
        let mut edited = before.clone();
        edited["provider"]["mine"] = serde_json::json!({ "options": { "baseURL": "http://127.0.0.1:1234/v1" } });
        edited["mcp"] = serde_json::json!({ "docs": { "type": "remote", "url": "https://docs.example/mcp" } });
        edited["experimental"] = serde_json::json!({ "full_codemode": false });
        edited["compaction"] = serde_json::json!({ "background": false });
        let mut listed = edited.clone();
        listed["enabled_providers"] = serde_json::json!(["pill", "anthropic"]);
        let bare = serde_json::json!({ "model": "x" });
        let shipped_home = now["home"].clone();
        let mut own_home: serde_json::Value = serde_json::from_str(&shipped_home).unwrap();
        own_home["env"]["OPENCODE_CONFIG"] = " {home}/mine/settings.json ".into();
        let mut silent_home = own_home.clone();
        silent_home["env"].as_object_mut().unwrap().remove("OPENCODE_CONFIG");
        for (home, key) in [(shipped_home, OPENCODE_CONFIG), (silent_home.to_string(), OPENCODE_CONFIG), (own_home.to_string(), "file.{home}/mine/settings.json")] {
            for (config, end) in [(&before, "\n"), (&edited, ""), (&listed, "\n"), (&bare, "")] {
                let mut row = now.clone();
                row.remove(OPENCODE_CONFIG);
                row.insert("home".into(), home.clone());
                row.insert(key.into(), format!("{config}{end}"));
                let changes = harness_upgrades("opencode", &row, &now);
                assert_eq!(changes.keys().collect::<Vec<_>>(), [key], "only the config it reads");
                assert_eq!(changes[key].ends_with('\n'), !end.is_empty());
                let mut wanted = config.clone();
                wanted["enabled_providers"] = today["enabled_providers"].clone();
                assert_eq!(serde_json::from_str::<serde_json::Value>(&changes[key]).unwrap(), wanted, "nothing else changes");
                row.extend(changes);
                assert!(harness_upgrades("opencode", &row, &now).is_empty(), "once is enough");
            }
        }

        // A file of its own from before `pill-chat` too gains both at once.
        let own = "file.{home}/mine/settings.json";
        let mut row = now.clone();
        row.remove(OPENCODE_CONFIG);
        row.insert("home".into(), own_home.to_string());
        row.insert(own.into(), OPENCODE_CONFIG_BEFORE_CHAT.to_owned());
        let changes = harness_upgrades("opencode", &row, &now);
        assert_eq!(serde_json::from_str::<serde_json::Value>(&changes[own]).unwrap(), today);
        // So does each, its path written more than once and spaced
        // differently, one that is no JSON object left as it is.
        let (before_it, after_it) = ("file. {home}/mine/settings.json", "file.{home}/mine/settings.json ");
        let mut twice = row.clone();
        twice.insert(before_it.into(), "[]".into());
        twice.insert(after_it.into(), format!("{edited}\n"));
        let changes = harness_upgrades("opencode", &twice, &now);
        assert_eq!(changes.keys().collect::<Vec<_>>(), [own, after_it]);
        assert_eq!(serde_json::from_str::<serde_json::Value>(&changes[own]).unwrap(), today);
        let mut wanted = edited.clone();
        wanted["enabled_providers"] = today["enabled_providers"].clone();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&changes[after_it]).unwrap(), wanted);
        twice.extend(changes);
        assert!(harness_upgrades("opencode", &twice, &now).is_empty(), "once is enough");
        // One its home names and the row does not write: nothing to change.
        row.remove(own);
        assert!(harness_upgrades("opencode", &row, &now).is_empty());
    }

    /// A codex row as shipped before its competing built-ins were switched
    /// off, with and without the model line, becomes today's; once.
    #[test]
    fn a_codex_row_from_before_the_built_ins_were_switched_off_is_brought_up_to_today() {
        let now = shipped(CODEX);
        assert_ne!(now[CODEX_CONFIG], CODEX_CONFIG_BUILT_INS_ON, "today's config differs from the one before");
        // Today's model-in-run row, its config and account as they were.
        let mut row = now.clone();
        row.insert(CODEX_CONFIG.into(), CODEX_CONFIG_BUILT_INS_ON.into());
        row.insert("account".into(), CODEX_ACCOUNT_BUILT_INS_ON.into());
        let changes = harness_upgrades("codex", &row, &now);
        assert_eq!(changes.get(CODEX_CONFIG), now.get(CODEX_CONFIG));
        assert!(same_json(&changes["account"], &now["account"]));
        assert!(!changes.contains_key("model_in_run"), "already on");
        row.extend(changes);
        assert!(harness_upgrades("codex", &row, &now).is_empty(), "once is enough");
        // The row an earlier hub seeded with the model line still in it.
        let mut row = now.clone();
        row.remove("model_in_run");
        row.insert(CODEX_CONFIG.into(), format!("{MODEL_LINE}{CODEX_CONFIG_BUILT_INS_ON}"));
        row.insert("account".into(), with_model_line(CODEX_ACCOUNT_BUILT_INS_ON).unwrap());
        let changes = harness_upgrades("codex", &row, &now);
        assert_eq!(changes.get(CODEX_CONFIG), now.get(CODEX_CONFIG));
        assert_eq!(changes.get("model_in_run").map(String::as_str), Some("true"));
        assert!(same_json(&changes["account"], &now["account"]));
        // A member who turned model_in_run off keeps the model line, and
        // gets the rest of today's.
        let mut off = row.clone();
        off.insert("model_in_run".into(), "false".into());
        let changes = harness_upgrades("codex", &off, &now);
        assert_eq!(changes[CODEX_CONFIG], format!("{MODEL_LINE}{}", now[CODEX_CONFIG]));
        assert!(same_json(&changes["account"], &with_model_line(&now["account"]).unwrap()));
        off.extend(changes);
        assert!(harness_upgrades("codex", &off, &now).is_empty(), "once is enough");
    }

    /// Codex's config and account as they shipped before Codex 0.177's pets,
    /// pet creation and import of another agent's memories were switched
    /// off: today's (`now`) without those three lines.
    fn codex_pets_on(now: &BTreeMap<String, String>) -> (String, String) {
        const PETS_OFF: &str = "pets = false\npets_creation = false\nexternal_agent_memory_import = false\n";
        let without = |body: &str| {
            assert_eq!(body.matches(PETS_OFF).count(), 1, "{body}");
            body.replacen(PETS_OFF, "", 1)
        };
        (without(&now[CODEX_CONFIG]), with_account_config(&now["account"], |body| Some(without(body))).unwrap())
    }

    /// Codex as it shipped before Codex 0.177's pets, pet creation and import
    /// of another agent's memories were switched off, its config and account,
    /// with and without the model line, becomes today's; once. A member's
    /// own stays.
    #[test]
    fn a_codex_row_from_before_its_pets_were_switched_off_is_brought_up_to_today() {
        let now = shipped(CODEX);
        let pets_off = "tool_suggest = false\npets = false\npets_creation = false\nexternal_agent_memory_import = false\n";
        assert!(now[CODEX_CONFIG].contains(pets_off) && now["account"].contains("pets = false\\npets_creation = false\\nexternal_agent_memory_import = false"));
        // The one before today's: today's without the three lines, and the
        // one before that with its remote feature gates switched off.
        let (config_before, account_before) = codex_pets_on(&now);
        assert_eq!(with_gates_off(CODEX_CONFIG_GATES_ON, &now[CODEX_CONFIG]).as_deref(), Some(config_before.as_str()));
        assert!(same_json(&with_account_config(CODEX_ACCOUNT_GATES_ON, |body| with_gates_off(body, &now[CODEX_CONFIG])).unwrap(), &account_before));
        assert_ne!(config_before, CODEX_CONFIG_GATES_ON);
        // Model in run.
        let mut row = now.clone();
        row.insert(CODEX_CONFIG.into(), config_before.clone());
        row.insert("account".into(), account_before.clone());
        let changes = harness_upgrades("codex", &row, &now);
        assert_eq!(changes.get(CODEX_CONFIG), now.get(CODEX_CONFIG));
        assert!(same_json(&changes["account"], &now["account"]));
        assert!(!changes.contains_key("model_in_run"), "already on");
        row.extend(changes);
        assert!(harness_upgrades("codex", &row, &now).is_empty(), "once is enough");
        // Seeded with the model line, model_in_run unset.
        let mut row = now.clone();
        row.remove("model_in_run");
        row.insert(CODEX_CONFIG.into(), format!("{MODEL_LINE}{config_before}"));
        row.insert("account".into(), with_model_line(&account_before).unwrap());
        let changes = harness_upgrades("codex", &row, &now);
        assert_eq!(changes.get(CODEX_CONFIG), now.get(CODEX_CONFIG));
        assert_eq!(changes.get("model_in_run").map(String::as_str), Some("true"));
        assert!(same_json(&changes["account"], &now["account"]));
        // model_in_run turned off by a member: the model line kept, the rest today's.
        let mut off = row.clone();
        off.insert("model_in_run".into(), "false".into());
        let changes = harness_upgrades("codex", &off, &now);
        assert_eq!(changes[CODEX_CONFIG], format!("{MODEL_LINE}{}", now[CODEX_CONFIG]));
        assert!(same_json(&changes["account"], &with_model_line(&now["account"]).unwrap()));
        off.extend(changes);
        assert!(harness_upgrades("codex", &off, &now).is_empty(), "once is enough");
        // A member who turned a pet back on, or changed anything else: theirs.
        let mine = config_before.replace("tool_suggest = false\n", "tool_suggest = false\npets = true\n");
        let my_account = account_before.replace("service_tier", "my_tier");
        let mut row = now.clone();
        row.insert(CODEX_CONFIG.into(), mine);
        row.insert("account".into(), my_account);
        assert!(harness_upgrades("codex", &row, &now).is_empty(), "a member's own stays");
    }

    /// Codex as it shipped with `model_reasoning_effort = "low"`, its
    /// config and account, with and without the model line, becomes
    /// today's, which names no effort; once. A member's own stays.
    #[test]
    fn a_codex_row_that_ran_every_thread_at_low_effort_is_brought_up_to_today() {
        let now = shipped(CODEX);
        assert!(!now[CODEX_CONFIG].contains("model_reasoning_effort"), "today's config names no effort");
        assert!(!now["account"].contains("model_reasoning_effort"), "nor its account");
        assert!(CODEX_CONFIG_EFFORT_LOW.contains("model_reasoning_effort = \"low\"\n") && CODEX_ACCOUNT_EFFORT_LOW.contains("model_reasoning_effort"));
        // The one after it: with the effort line taken out, and before
        // `request_max_retries = 0` (today's).
        assert_eq!(CODEX_CONFIG_EFFORT_LOW.replace("model_reasoning_effort = \"low\"\n", ""), CODEX_CONFIG_REQUEST_RETRIES_DEFAULT);
        // Its account: the one before its remote feature gates were
        // switched off, with the effort line taken out.
        assert!(same_json(&CODEX_ACCOUNT_EFFORT_LOW.replace("model_reasoning_effort = \\\"low\\\"\\n", ""), CODEX_ACCOUNT_GATES_ON));
        // Model in run (today's row, its config and account as they were).
        let mut row = now.clone();
        row.insert(CODEX_CONFIG.into(), CODEX_CONFIG_EFFORT_LOW.into());
        row.insert("account".into(), CODEX_ACCOUNT_EFFORT_LOW.into());
        let changes = harness_upgrades("codex", &row, &now);
        assert_eq!(changes.get(CODEX_CONFIG), now.get(CODEX_CONFIG));
        assert!(same_json(&changes["account"], &now["account"]));
        assert!(!changes.contains_key("model_in_run"), "already on");
        row.extend(changes);
        assert_eq!(row, now, "today's row, exactly");
        assert!(harness_upgrades("codex", &row, &now).is_empty(), "once is enough");
        // A row seeded with the model line still in it, model_in_run unset.
        let mut row = now.clone();
        row.remove("model_in_run");
        row.insert(CODEX_CONFIG.into(), format!("{MODEL_LINE}{CODEX_CONFIG_EFFORT_LOW}"));
        row.insert("account".into(), with_model_line(CODEX_ACCOUNT_EFFORT_LOW).unwrap());
        let changes = harness_upgrades("codex", &row, &now);
        assert_eq!(changes.get(CODEX_CONFIG), now.get(CODEX_CONFIG));
        assert_eq!(changes.get("model_in_run").map(String::as_str), Some("true"));
        assert!(same_json(&changes["account"], &now["account"]));
        // A member who turned model_in_run off keeps the model line, and
        // loses only the effort.
        let mut off = row.clone();
        off.insert("model_in_run".into(), "false".into());
        let changes = harness_upgrades("codex", &off, &now);
        assert_eq!(changes[CODEX_CONFIG], format!("{MODEL_LINE}{}", now[CODEX_CONFIG]));
        assert!(same_json(&changes["account"], &with_model_line(&now["account"]).unwrap()));
        off.extend(changes);
        assert!(harness_upgrades("codex", &off, &now).is_empty(), "once is enough");
        // A member's own effort, or own provider: theirs, but for the
        // remote feature gates it says nothing of.
        for (config, account) in [
            (CODEX_CONFIG_EFFORT_LOW.replace("model_reasoning_effort = \"low\"", "model_reasoning_effort = \"high\""), CODEX_ACCOUNT_EFFORT_LOW.replace("model_reasoning_effort = \\\"low\\\"", "model_reasoning_effort = \\\"xhigh\\\"")),
            (CODEX_CONFIG_EFFORT_LOW.replace("model_provider = \"pill\"", "model_provider = \"mine\""), CODEX_ACCOUNT_EFFORT_LOW.replace("cli_auth_credentials_store", "my_store")),
        ] {
            assert_ne!(config, CODEX_CONFIG_EFFORT_LOW);
            assert!(!same_json(&account, CODEX_ACCOUNT_EFFORT_LOW));
            let mut row = now.clone();
            row.insert(CODEX_CONFIG.into(), config.clone());
            row.insert("account".into(), account.clone());
            gains_only_the_gates_line(&row, &now);
            let mut off = row.clone();
            off.insert("model_in_run".into(), "false".into());
            off.insert(CODEX_CONFIG.into(), format!("{MODEL_LINE}{config}"));
            off.insert("account".into(), with_model_line(&account).unwrap());
            gains_only_the_gates_line(&off, &now);
        }
    }


    /// Codex's config as shipped before `request_max_retries = 0` is
    /// today's but for that line, under its pill provider alone.
    #[test]
    fn todays_codex_configs_send_no_request_retries_to_pill() {
        // codex's next one switched its remote feature gates off (today's).
        for (text, next) in [(CODEX, CODEX_CONFIG_GATES_ON.to_owned()), (CODEX_SECURITY, shipped(CODEX_SECURITY)[CODEX_CONFIG].clone())] {
            let now = shipped(text);
            assert_eq!(next, format!("{CODEX_CONFIG_REQUEST_RETRIES_DEFAULT}request_max_retries = 0\n"));
            assert!(now[CODEX_CONFIG].contains("[model_providers.pill]\n"));
            assert!(!now["account"].contains("request_max_retries"), "a sign-in's provider is Codex's own");
        }
    }

    /// A codex row whose config is still the one shipped before
    /// `request_max_retries = 0`, with or without the model line and with
    /// `model_in_run` on, off or unset, is brought up to today's once; a
    /// member's own stays.
    #[test]
    fn a_codex_row_from_before_request_retries_were_off_is_brought_up_to_today() {
        let now = shipped(CODEX);
        let today_named = format!("{MODEL_LINE}{}", now[CODEX_CONFIG]);
        for (in_run, line) in [(Some("true"), false), (Some("true"), true), (None, false), (None, true), (Some("false"), true)] {
            let mut row = now.clone();
            match in_run {
                Some(on) => row.insert("model_in_run".into(), on.into()),
                None => row.remove("model_in_run"),
            };
            let config = if line { format!("{MODEL_LINE}{CODEX_CONFIG_REQUEST_RETRIES_DEFAULT}") } else { CODEX_CONFIG_REQUEST_RETRIES_DEFAULT.to_owned() };
            row.insert(CODEX_CONFIG.into(), config.clone());
            if in_run == Some("false") {
                row.insert("account".into(), with_model_line(&now["account"]).unwrap());
            }
            let changes = harness_upgrades("codex", &row, &now);
            let want = if in_run == Some("false") { &today_named } else { &now[CODEX_CONFIG] };
            assert_eq!(changes.get(CODEX_CONFIG), Some(want), "{in_run:?} {line}");
            assert!(changes[CODEX_CONFIG].ends_with("request_max_retries = 0\n"), "{in_run:?} {line}");
            row.extend(changes);
            assert!(harness_upgrades("codex", &row, &now).is_empty(), "{in_run:?} {line}: once is enough");
            // A member's own edit of it stays theirs (its remote feature
            // gates, of which it says nothing, switched off).
            let mut mine = row.clone();
            let own = config.replace("supports_websockets = false\n", "supports_websockets = false\nstream_max_retries = 1\n");
            mine.insert(CODEX_CONFIG.into(), own.clone());
            let gates_off = own.replacen(CODEX_FEATURES_BEFORE_GATES, &format!("{CODEX_FEATURES_BEFORE_GATES}{}", gates_off_line(&now)), 1);
            assert_eq!(harness_upgrades("codex", &mine, &now), BTreeMap::from([(CODEX_CONFIG.to_owned(), gates_off)]), "{in_run:?} {line}: theirs");
        }
    }

    const CODEX_SECURITY: &str = include_str!("../../../harnesses/codex-security.json");

    /// The same for codex-security: its config still exactly as shipped
    /// before is today's once; a member's own, or today's, stays.
    #[test]
    fn a_codex_security_row_from_before_request_retries_were_off_is_brought_up_to_today() {
        let now = shipped(CODEX_SECURITY);
        assert!(harness_upgrades("codex-security", &now, &now).is_empty(), "today's row");
        let mut row = now.clone();
        row.insert(CODEX_CONFIG.into(), CODEX_CONFIG_REQUEST_RETRIES_DEFAULT.into());
        let changes = harness_upgrades("codex-security", &row, &now);
        assert_eq!(changes, BTreeMap::from([(CODEX_CONFIG.to_owned(), now[CODEX_CONFIG].clone())]));
        row.extend(changes);
        assert_eq!(row, now);
        assert!(harness_upgrades("codex-security", &row, &now).is_empty(), "once is enough");
        let mut mine = now.clone();
        mine.insert(CODEX_CONFIG.into(), CODEX_CONFIG_REQUEST_RETRIES_DEFAULT.replace("service_tier = \"default\"", "service_tier = \"flex\""));
        assert!(harness_upgrades("codex-security", &mine, &now).is_empty(), "theirs");
    }

    /// The `config.toml` body of a Codex `account`.
    fn account_body(account: &str) -> String {
        let account: serde_json::Value = serde_json::from_str(account).unwrap();
        account["files"][0]["body"].as_str().unwrap().to_owned()
    }

    /// The line that switches Codex's remote feature gates off, as shipped.
    fn gates_off_line(now: &BTreeMap<String, String>) -> String {
        format!("{}\n", now[CODEX_CONFIG].lines().find(|line| line.ends_with(GATES_OFF)).unwrap())
    }

    /// A row whose config and account are a member's own and silent on
    /// Codex's remote feature gates: each gains the one line that switches
    /// them off, after its last `[features]` line shipped then, and nothing
    /// else changes; once.
    fn gains_only_the_gates_line(row: &BTreeMap<String, String>, now: &BTreeMap<String, String>) {
        let line = gates_off_line(now);
        let with_line = |body: &str| {
            let last = body[body.find("[features]\n").unwrap()..].split("\n\n").next().unwrap();
            body.replacen(last, &format!("{last}\n{}", line.trim_end()), 1)
        };
        let config = with_line(&row[CODEX_CONFIG]);
        let changes = harness_upgrades("codex", row, now);
        assert_eq!(changes.keys().collect::<Vec<_>>(), ["account", CODEX_CONFIG], "{}", row[CODEX_CONFIG]);
        assert_eq!(changes[CODEX_CONFIG], config);
        assert_eq!(account_body(&changes["account"]), with_line(&account_body(&row["account"])));
        let same_but_config = |account: &str| with_account_config(account, |_| Some(String::new())).unwrap();
        assert!(same_json(&same_but_config(&changes["account"]), &same_but_config(&row["account"])), "the rest of the account stays");
        let mut after = row.clone();
        after.extend(changes);
        assert!(harness_upgrades("codex", &after, now).is_empty(), "once is enough");
    }

    /// What `now` holds that `before` does not, line by line.
    fn lines_added<'a>(before: &str, now: &'a str) -> Vec<&'a str> {
        now.lines().filter(|line| !before.lines().any(|was| was == *line)).collect()
    }

    /// Codex as it shipped before its remote feature gates were switched
    /// off (on by default from Codex 0.180.0), its config and account, with
    /// and without the model line, becomes today's: the one line that
    /// switches them off, under `[features]` (and those shipped since); once. A member's own stays, with
    /// the gates off where it says nothing of them.
    #[test]
    fn a_codex_row_from_before_its_remote_feature_gates_were_switched_off_is_brought_up_to_today() {
        let now = shipped(CODEX);
        // The one after it (before its pets were switched off too): the one
        // `[features]` line more.
        let (next_config, next_account) = codex_pets_on(&now);
        for (before, today) in [(CODEX_CONFIG_GATES_ON.to_owned(), next_config.clone()), (account_body(CODEX_ACCOUNT_GATES_ON), account_body(&next_account))] {
            let added = lines_added(&before, &today);
            assert_eq!(added.len(), 1, "one line added: {added:?}");
            assert!(added[0].ends_with("_gates = false"), "{added:?}");
            let features = today.find("[features]\n").unwrap();
            let line = today.find(&format!("\n{}\n", added[0])).unwrap();
            assert!(features < line && !today[features..line].contains("\n["), "under [features]: {today}");
            assert_eq!(today.replacen(&format!("{}\n", added[0]), "", 1), before);
        }
        // Model in run (today's row, its config and account as they were).
        let mut row = now.clone();
        row.insert(CODEX_CONFIG.into(), CODEX_CONFIG_GATES_ON.into());
        row.insert("account".into(), CODEX_ACCOUNT_GATES_ON.into());
        let changes = harness_upgrades("codex", &row, &now);
        assert_eq!(changes.get(CODEX_CONFIG), now.get(CODEX_CONFIG));
        assert!(same_json(&changes["account"], &now["account"]));
        assert!(!changes.contains_key("model_in_run"), "already on");
        row.extend(changes);
        assert_eq!(row, now, "today's row, exactly");
        assert!(harness_upgrades("codex", &row, &now).is_empty(), "once is enough");
        // A row seeded with the model line still in it, model_in_run unset.
        let mut row = now.clone();
        row.remove("model_in_run");
        row.insert(CODEX_CONFIG.into(), format!("{MODEL_LINE}{CODEX_CONFIG_GATES_ON}"));
        row.insert("account".into(), with_model_line(CODEX_ACCOUNT_GATES_ON).unwrap());
        let changes = harness_upgrades("codex", &row, &now);
        assert_eq!(changes.get(CODEX_CONFIG), now.get(CODEX_CONFIG));
        assert_eq!(changes.get("model_in_run").map(String::as_str), Some("true"));
        assert!(same_json(&changes["account"], &now["account"]));
        let mut upgraded = row.clone();
        upgraded.extend(changes);
        assert_eq!(upgraded, now, "today's row, exactly");
        assert!(harness_upgrades("codex", &upgraded, &now).is_empty(), "once is enough");
        // A member who turned model_in_run off keeps the model line, and
        // gets the gates switched off.
        let mut off = row.clone();
        off.insert("model_in_run".into(), "false".into());
        let changes = harness_upgrades("codex", &off, &now);
        assert_eq!(changes[CODEX_CONFIG], format!("{MODEL_LINE}{}", now[CODEX_CONFIG]));
        assert!(same_json(&changes["account"], &with_model_line(&now["account"]).unwrap()));
        assert!(!changes.contains_key("model_in_run"), "a member's off stays");
        off.extend(changes);
        assert!(harness_upgrades("codex", &off, &now).is_empty(), "once is enough");
        // A member's own `[features]` that says nothing of the gates: theirs,
        // with the gates switched off. One that leaves them on by their own
        // hand: untouched.
        let gates = lines_added(CODEX_CONFIG_GATES_ON, &next_config)[0].to_owned();
        let on = gates.replace("= false", "= true");
        for (config, account, says) in [
            (CODEX_CONFIG_GATES_ON.replace("tool_suggest = false\n", "tool_suggest = false\nfast_mode = true\n"), CODEX_ACCOUNT_GATES_ON.replace("tool_suggest = false\\n", "tool_suggest = false\\nfast_mode = true\\n"), false),
            (now[CODEX_CONFIG].replace(&gates, &on), now["account"].replace(&gates, &on), true),
        ] {
            assert_ne!(config, CODEX_CONFIG_GATES_ON);
            assert_ne!(config, now[CODEX_CONFIG]);
            assert!(!same_json(&account, CODEX_ACCOUNT_GATES_ON) && !same_json(&account, &now["account"]));
            let check = |row: &BTreeMap<String, String>| match says {
                true => assert!(harness_upgrades("codex", row, &now).is_empty(), "{config}"),
                false => gains_only_the_gates_line(row, &now),
            };
            let mut row = now.clone();
            row.insert(CODEX_CONFIG.into(), config.clone());
            row.insert("account".into(), account.clone());
            check(&row);
            let mut unset = row.clone();
            unset.remove("model_in_run");
            unset.insert(CODEX_CONFIG.into(), format!("{MODEL_LINE}{config}"));
            unset.insert("account".into(), with_model_line(&account).unwrap());
            check(&unset);
            let mut off = unset.clone();
            off.insert("model_in_run".into(), "false".into());
            check(&off);
        }
    }

    /// A save that would leave OpenCode's runs through the gateway a settings
    /// file that is no JSON object, or whose policies are no list of rules, is
    /// refused, wherever its home names it and whichever of the two changed;
    /// anything else is saved as before.
    #[test]
    fn a_save_of_an_opencode_config_the_gateway_cannot_run_on_is_refused() {
        use pill_proto::{command::{HarnessAdd, HarnessSet}, Command};
        const OWN: &str = "file.{home}/mine/settings.json";
        const SPACED: [&str; 2] = ["file. {home}/xdg/config/opencode/opencode.json", "file.{home}/xdg/config/opencode/opencode.json "];
        let now = shipped(include_str!("../../../harnesses/opencode.json"));
        let row = |settings: &BTreeMap<String, String>| -> Harness {
            serde_json::from_value(serde_json::json!({ "name": "opencode", "state": "added", "version": "latest", "settings": settings, "rev": 1, "created_rev": 1 })).unwrap()
        };
        let set = |harness: &str, settings: &[(&str, &str)]| Command::HarnessSet(HarnessSet {
            harness: harness.into(),
            settings: settings.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect(),
        });
        let home = |named: &str| {
            let mut home: serde_json::Value = serde_json::from_str(&now["home"]).unwrap();
            home["env"]["OPENCODE_CONFIG"] = named.into();
            home.to_string()
        };
        let mine = home("{home}/mine/settings.json");
        let have = row(&now);
        let add = |settings: BTreeMap<String, String>| Command::HarnessAdd(HarnessAdd { name: "opencode".into(), icon: None, version: LATEST.into(), from: String::new(), settings, available: false });

        let wrong = ["// sk-mine\n{}", "{\"a\": 1, /* sk-mine */ \"b\": 2}", "{\"a\": [1,],}", "{\"sk-mine\": ", "[]", "\"sk-mine\"", "null", " \n", "{verbatim}// sk-mine\n{}", "{verbatim}{\"mcp\": {mcp_servers}}"];
        // Nor on policies that are no list of rules, in either place.
        let policies = ["{}", "null", "\"sk-mine\"", "true", "{\"action\": \"sk-mine\"}", "[\"sk-mine\"]", "[null]", "[[]]", "[{\"action\": \"provider.use\"}, \"sk-mine\"]"];
        let policies: Vec<(&str, String)> = policies
            .iter()
            .flat_map(|said| {
                [
                    ("`policies`", format!("{{\"policies\": {said}}}")),
                    ("`policies`", format!("{{\"policies\": {said}, \"experimental\": {{\"policies\": []}}}}")),
                    ("`experimental.policies`", format!("{{\"policies\": [], \"experimental\": {{\"policies\": {said}}}}}")),
                    ("`experimental.policies`", format!("{{verbatim}}{{\"experimental\": {{\"policies\": {said}}}}}")),
                ]
            })
            .collect();
        for (named, body) in &policies {
            let refused = opencode_config_refused(&set("opencode", &[(OPENCODE_CONFIG, body)]), Some(&have)).unwrap_or_else(|| panic!("saved: {body}"));
            assert!(refused.starts_with(named) && refused.contains("not a list of rules"), "{body}: {refused}");
        }
        for body in wrong.into_iter().chain(policies.iter().map(|(_, body)| body.as_str())) {
            let refused = opencode_config_refused(&set("opencode", &[(OPENCODE_CONFIG, body)]), Some(&have)).unwrap_or_else(|| panic!("saved: {body}"));
            assert!(refused.contains("`{home}/xdg/config/opencode/opencode.json`") && refused.contains("Pill's gateway") && !refused.contains("sk-mine"), "{refused}");
            assert!(opencode_config_refused(&set("OpenCode", &[(OPENCODE_CONFIG, body)]), Some(&have)).is_some(), "however it is named");
            // Where its home names another file: that one, saved with the
            // name, before it or after it.
            assert!(opencode_config_refused(&set("opencode", &[("home", &mine), (OWN, body)]), Some(&have)).unwrap().contains("`{home}/mine/settings.json`"));
            assert_eq!(opencode_config_refused(&set("opencode", &[(OWN, body)]), Some(&have)), None, "a file its runs do not read");
            let mut settings = now.clone();
            settings.insert(OWN.into(), body.into());
            assert!(opencode_config_refused(&set("opencode", &[("home", &mine)]), Some(&row(&settings))).is_some(), "{body}");
            settings.insert("home".into(), mine.clone());
            assert_eq!(opencode_config_refused(&set("opencode", &[(OPENCODE_CONFIG, body)]), Some(&row(&settings))), None, "nor does it read the shipped one now");
            // One already so keeps nothing else from being saved, or itself
            // from being taken out or put right.
            for saved in [&[("code_mode", "false")] as &[(&str, &str)], &[(OWN, body)], &[(OWN, "")], &[(OWN, "{}")], &[("home", now["home"].as_str())]] {
                assert_eq!(opencode_config_refused(&set("opencode", saved), Some(&row(&settings))), None, "{saved:?}");
            }
            // Written again with its path spaced differently, before it in
            // the row's order or after it: the node reads both.
            for spaced in SPACED {
                let refused = opencode_config_refused(&set("opencode", &[(spaced, body)]), Some(&have)).unwrap_or_else(|| panic!("saved: {spaced:?} {body}"));
                assert!(refused.contains("`{home}/xdg/config/opencode/opencode.json`") && !refused.contains("sk-mine"), "{refused}");
                assert!(opencode_config_refused(&set("opencode", &[(spaced, "{}"), (OPENCODE_CONFIG, body)]), Some(&have)).is_some(), "{spaced:?} {body}");
                let mut twice = now.clone();
                twice.insert(spaced.into(), body.into());
                assert!(opencode_config_refused(&add(twice.clone()), None).is_some(), "{spaced:?} {body}");
                // One already so keeps nothing else from being saved, the
                // other of the two included, or itself from being put right.
                for saved in [&[("code_mode", "false")] as &[(&str, &str)], &[(OPENCODE_CONFIG, "{}")], &[(spaced, body)], &[(spaced, "")], &[(spaced, "{}")]] {
                    assert_eq!(opencode_config_refused(&set("opencode", saved), Some(&row(&twice))), None, "{saved:?}");
                }
                assert!(opencode_config_refused(&set("opencode", &[(OPENCODE_CONFIG, body)]), Some(&row(&twice))).is_some(), "nor is the other made so too");
                // Its home naming another file, neither is read, until it
                // names theirs again.
                twice.insert("home".into(), mine.clone());
                twice.insert(OWN.into(), "{}".into());
                assert_eq!(opencode_config_refused(&set("opencode", &[(spaced, "[ ]")]), Some(&row(&twice))), None, "{spaced:?} {body}");
                assert!(opencode_config_refused(&set("opencode", &[("home", &now["home"])]), Some(&row(&twice))).is_some(), "{spaced:?} {body}");
            }
            // Its account's own file, and any other harness's.
            let account = serde_json::json!({ "files": [{ "path": "{home}/xdg/config/opencode/opencode.json", "body": body }] }).to_string();
            assert_eq!(opencode_config_refused(&set("opencode", &[("account", &account)]), Some(&have)), None);
            assert_eq!(opencode_config_refused(&set("codex", &[(OPENCODE_CONFIG, body)]), Some(&have)), None);
            // An add, with no row or over an available one.
            let given = BTreeMap::from([(OPENCODE_CONFIG.to_owned(), body.to_owned())]);
            assert!(opencode_config_refused(&add(given.clone()), None).is_some() && opencode_config_refused(&add(given), Some(&have)).is_some(), "{body}");
            assert_eq!(opencode_config_refused(&add(now.clone()), None), None);
            assert_eq!(opencode_config_refused(&add(BTreeMap::new()), None), None);
        }
        for body in [
            now[OPENCODE_CONFIG].as_str(),
            "{}",
            "",
            "{\"theme\": \"// not a comment, {address}\"}\n",
            "{\"mcp\": {mcp_servers}, \"skills\": {skills}, \"n\": {models.count}, \"x\": {\"y\": \"{env:HOME}\"}}",
            "{verbatim}{\"theme\": \"dark\"}",
            "{\"policies\": [], \"experimental\": {\"policies\": [{}]}}",
            "{\"policies\": [{\"action\": \"provider.use\", \"resource\": \"*\", \"effect\": \"deny\"}, {\"action\": 1}]}",
            // Policies the node looks for nowhere else.
            "{\"experimental\": [], \"agent\": {\"policies\": {}}}",
            "{\"experimental\": null}",
        ] {
            assert_eq!(opencode_config_refused(&set("opencode", &[(OPENCODE_CONFIG, body)]), Some(&have)), None, "{body}");
        }
    }

    /// A save that would leave OpenCode an `opencode.jsonc` its runs through the
    /// gateway cannot start on is refused, by the node's own reading of it:
    /// comments and trailing commas are fine, and so is nothing at all. One that
    /// is not read for them, or was so already, is saved as before.
    #[test]
    fn a_save_of_an_opencode_jsonc_the_gateway_cannot_run_on_is_refused() {
        use pill_proto::{command::{HarnessAdd, HarnessSet}, Command};
        const JSONC: &str = "file.{home}/xdg/config/opencode/opencode.jsonc";
        // The same path, before it in the row's order.
        const SPACED: &str = "file. {home}/xdg/config/opencode/opencode.jsonc";
        let now = shipped(include_str!("../../../harnesses/opencode.json"));
        let with = |more: &[(&str, &str)]| {
            let mut settings = now.clone();
            settings.extend(more.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())));
            settings
        };
        let row = |settings: &BTreeMap<String, String>| -> Harness {
            serde_json::from_value(serde_json::json!({ "name": "opencode", "state": "added", "version": "latest", "settings": settings, "rev": 1, "created_rev": 1 })).unwrap()
        };
        let set = |settings: &[(&str, &str)]| Command::HarnessSet(HarnessSet {
            harness: "opencode".into(),
            settings: settings.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect(),
        });
        let add = |settings: BTreeMap<String, String>| Command::HarnessAdd(HarnessAdd { name: "opencode".into(), icon: None, version: LATEST.into(), from: String::new(), settings, available: false });
        let have = row(&now);
        // Its home naming it as the file its runs read their settings from.
        let mut home: serde_json::Value = serde_json::from_str(&now["home"]).unwrap();
        home["env"]["OPENCODE_CONFIG"] = JSONC.strip_prefix("file.").unwrap().into();
        let home = home.to_string();
        // Its account having its own of it, beside what it has shipped.
        let mut account: serde_json::Value = serde_json::from_str(&now["account"]).unwrap();
        account["files"].as_array_mut().unwrap().push(serde_json::json!({ "path": JSONC.strip_prefix("file.").unwrap(), "body": "{}" }));
        let account = account.to_string();

        let endless = "/* sk-mine ".repeat(50_000);
        for body in ["[]", "null", "\"sk-mine\"", "{\"sk-mine\": ", "{} /* sk-mine", "{\"a\": 'sk-mine'}", "{\"a\": 1/**/2}", "[1,,]", "{verbatim}{\"mcp\": {mcp_servers}}", &endless] {
            let refused = opencode_config_refused(&set(&[(JSONC, body)]), Some(&have)).unwrap_or_else(|| panic!("saved: {body}"));
            assert!(refused.contains("`{home}/xdg/config/opencode/opencode.jsonc`") && refused.contains("Pill's gateway") && !refused.contains("sk-mine"), "{refused}");
            assert!(opencode_config_refused(&set(&[("file. {home}/xdg/config/opencode/opencode.jsonc ", body)]), Some(&have)).is_some(), "however it is spaced");
            assert!(opencode_config_refused(&set(&[(OPENCODE_CONFIG, "{}"), (JSONC, body)]), Some(&have)).is_some(), "beside a config that is fine");
            assert!(opencode_config_refused(&add(with(&[(JSONC, body)])), None).is_some(), "{body}");
            // One already so keeps nothing else from being saved, or itself
            // from being taken out or put right.
            let bad = row(&with(&[(JSONC, body)]));
            for saved in [&[("code_mode", "false")] as &[(&str, &str)], &[(JSONC, body)], &[(JSONC, "")], &[(JSONC, "// mine\n{}")], &[(OPENCODE_CONFIG, "{}")]] {
                assert_eq!(opencode_config_refused(&set(saved), Some(&bad)), None, "{saved:?}");
            }
            assert!(opencode_config_refused(&set(&[(JSONC, "[ ]")]), Some(&bad)).is_some(), "nor is it changed for another");
            // One its account has its own of is each mode's, and not read for
            // the gateway's runs, until its account has none again.
            let apart = row(&with(&[("account", &account)]));
            assert_eq!(opencode_config_refused(&set(&[(JSONC, body)]), Some(&apart)), None, "{body}");
            let apart = row(&with(&[("account", &account), (JSONC, body)]));
            assert!(opencode_config_refused(&set(&[("account", &now["account"])]), Some(&apart)).is_some(), "{body}");
            // Written twice, its path spaced differently, and its account
            // having its own of the last alone: the other is the one read.
            assert!(opencode_config_refused(&set(&[(SPACED, body), (JSONC, "{}"), ("account", &account)]), Some(&have)).is_some(), "{body}");
            assert_eq!(opencode_config_refused(&set(&[(SPACED, "{}"), (JSONC, body), ("account", &account)]), Some(&have)), None, "{body}");
            let twice = row(&with(&[(SPACED, body), (JSONC, "{}")]));
            assert_eq!(opencode_config_refused(&set(&[("code_mode", "false")]), Some(&twice)), None, "{body}");
            assert!(opencode_config_refused(&set(&[("account", &account)]), Some(&twice)).is_some(), "{body}");
        }
        for body in ["", " \n", "// mine\n", "/* mine */ // {", "{}", "\u{feff}{\"a\": [1, 2,], /* two */ }", "{\"mcp\": {mcp_servers}, // {address}\n}", "{verbatim}// mine\n{\"theme\": \"dark\",}"] {
            assert_eq!(opencode_config_refused(&set(&[(JSONC, body)]), Some(&have)), None, "{body}");
            assert_eq!(opencode_config_refused(&add(with(&[(JSONC, body)])), None), None, "{body}");
        }
        // Named as its config, it is held to plain JSON.
        let refused = opencode_config_refused(&set(&[("home", &home), (JSONC, "// mine\n{}")]), Some(&have)).unwrap();
        assert!(refused.contains("no comments or trailing commas"), "{refused}");
        assert_eq!(opencode_config_refused(&set(&[("home", &home), (JSONC, "{}")]), Some(&have)), None);
        // So are its policies, which the node only reads for what they deny
        // where it is not.
        let policies = "{\"policies\": {}}";
        assert_eq!(opencode_config_refused(&set(&[(JSONC, policies)]), Some(&have)), None);
        assert!(opencode_config_refused(&set(&[("home", &home), (JSONC, policies)]), Some(&have)).unwrap().starts_with("`policies` in"));
        assert!(opencode_config_refused(&set(&[("home", &home)]), Some(&row(&with(&[(JSONC, policies)])))).is_some());
    }

    /// However a member wrote their Codex config, its remote feature gates
    /// are switched off where it says nothing of them, and every other line,
    /// comments too, stays. What it says itself stays, on or off, and so
    /// does what cannot be read.
    #[test]
    fn a_members_codex_config_silent_on_its_remote_feature_gates_has_them_off() {
        let now = shipped(CODEX);
        let line = gates_off_line(&now);
        let switch = line.strip_suffix(" = false\n").unwrap();
        for (body, want) in [
            ("", format!("[features]\n{line}")),
            ("model = \"o9\"\n", format!("model = \"o9\"\n\n[features]\n{line}")),
            ("# mine\nmodel = \"{models.default}\" # why\n\n[otel]\nexporter = \"none\"\n", format!("# mine\nmodel = \"{{models.default}}\" # why\n\n[otel]\nexporter = \"none\"\n\n[features]\n{line}")),
            ("[features]\ngoals = true # keep\n\n# next\n[memories]\nuse_memories = true\n", format!("[features]\ngoals = true # keep\n{line}\n# next\n[memories]\nuse_memories = true\n")),
            ("features.goals = true\nmodel = \"o9\"\n", format!("features.goals = true\nfeatures.{line}model = \"o9\"\n")),
            ("features = {}\n", format!("features = {{ {} }}\n", line.trim_end())),
            ("[features.mine]\nenabled = true\n", format!("[features]\n{line}[features.mine]\nenabled = true\n")),
            // Comments the file ends with stay where they were, above the
            // new table and not in it.
            ("# mine\n", format!("# mine\n\n[features]\n{line}")),
            ("model = \"o9\"\n# end\n", format!("model = \"o9\"\n# end\n\n[features]\n{line}")),
            ("model = \"o9\"\n\n# end\n\n", format!("model = \"o9\"\n\n# end\n\n[features]\n{line}")),
            ("[otel]\nexporter = \"none\"\n# end", format!("[otel]\nexporter = \"none\"\n# end\n\n[features]\n{line}")),
            ("[otel]\r\nexporter = \"none\"\r\n# end\r\n", format!("[otel]\nexporter = \"none\"\n# end\n\n[features]\n{line}")),
            ("[a.x]\n[b]\n[a.y]\n# end\n", format!("[a.x]\n[b]\n[a.y]\n# end\n\n[features]\n{line}")),
            ("[features]\ngoals = true\n# end\n", format!("[features]\ngoals = true\n{line}# end\n")),
        ] {
            assert_eq!(with_gates_unsaid_off(body, &now[CODEX_CONFIG]), Ok(Some(want.clone())), "{body}");
            assert_eq!(with_gates_unsaid_off(&want, &now[CODEX_CONFIG]), Ok(None), "once is enough: {want}");
        }
        for theirs in [
            format!("[features]\n{switch} = true\n"),
            format!("[features]\n{switch} = false\n"),
            format!("[features]\n\"{switch}\"=true\n"),
            format!("features.{switch} = true\n"),
            format!("features = {{ {switch} = true }}\n"),
        ] {
            assert_eq!(with_gates_unsaid_off(&theirs, &now[CODEX_CONFIG]), Ok(None), "{theirs}");
        }
        // Defaults that do not name the switch give nothing to add.
        assert_eq!(with_gates_unsaid_off("model = \"o9\"\n", CODEX_CONFIG_GATES_ON), Ok(None));
        // The config and the account each on its own: one that speaks for
        // itself stays, the other is switched off. An account with no
        // `config.toml` of its own runs on the config, and stays.
        let mut row = now.clone();
        row.insert(CODEX_CONFIG.into(), format!("[features]\n{switch} = true\n"));
        row.insert("account".into(), r#"{"files":[{"path":"{home}/config.toml","body":"model = \"o9\"\n"}]}"#.into());
        let changes = harness_upgrades("codex", &row, &now);
        assert_eq!(changes.keys().collect::<Vec<_>>(), ["account"]);
        assert_eq!(account_body(&changes["account"]), format!("model = \"o9\"\n\n[features]\n{line}"));
        row.insert(CODEX_CONFIG.into(), "model = \"o9\"\n".into());
        row.insert("account".into(), r#"{"drop_env":["MINE"]}"#.into());
        let changes = harness_upgrades("codex", &row, &now);
        assert_eq!(changes, BTreeMap::from([(CODEX_CONFIG.to_owned(), format!("model = \"o9\"\n\n[features]\n{line}"))]));
    }

    /// A Codex config that cannot be checked for its remote feature gates
    /// stays as it is and is said, by which it is and why, with nothing it
    /// holds quoted; one that can, and any other harness's, is not.
    #[test]
    fn a_codex_config_that_cannot_be_checked_for_its_remote_feature_gates_is_said() {
        let now = shipped(CODEX);
        for (body, why) in [
            ("key = \"sk-mine\"\nn = {models.count}\n", "(line 2: "),
            ("key = \"sk-mine\"\nkey = \"sk-mine\"\n", "(line 2: duplicate key)"),
            ("sk-mine [\n", "(line 1: "),
            ("{verbatim}key = \"sk-mine\"\n", "(it begins with `{verbatim}`)"),
            ("features = \"sk-mine\"\n", "(its `features` is not a table)"),
        ] {
            let account = serde_json::json!({ "files": [{ "path": "{home}/config.toml", "body": body }] }).to_string();
            for (key, value, called) in [(CODEX_CONFIG, body, "codex's config.toml "), ("account", &account, "codex's account config.toml ")] {
                let mut row = now.clone();
                row.insert(key.into(), value.into());
                let said = codex_gates_unread("codex", &row, &now);
                assert_eq!(said.len(), 1, "{key} {body}: {said:?}");
                assert!(said[0].contains(called) && said[0].contains(why) && said[0].contains(gates_off_line(&now).trim_end()), "{key} {body}: {said:?}");
                assert!(!said[0].contains("sk-mine"), "quotes none of it: {said:?}");
                assert!(harness_upgrades("codex", &row, &now).is_empty(), "stays: {body}");
                let mut set = pill_proto::command::HarnessSet { harness: "codex".into(), settings: BTreeMap::from([(key.to_owned(), value.to_owned())]) };
                assert!(!switch_codex_gates_off(&mut set, &now), "saved as given: {body}");
                assert_eq!(set.settings[key], value);
                assert!(codex_gates_unread("codex-security", &row, &now).is_empty());
            }
        }
        assert!(codex_gates_unread("codex", &now, &now).is_empty());
        let silent = BTreeMap::from([(CODEX_CONFIG.to_owned(), "model = \"o9\"\n".to_owned()), ("account".to_owned(), "{}".to_owned())]);
        assert!(codex_gates_unread("codex", &silent, &now).is_empty(), "silent is not unread");
    }

    /// A save of Codex's config or account has its remote feature gates
    /// switched off where it says nothing of them; a setting taken out, any
    /// other one, and any other harness's are saved as given.
    #[test]
    fn a_save_of_a_codex_config_silent_on_its_remote_feature_gates_switches_them_off() {
        let now = shipped(CODEX);
        let line = gates_off_line(&now);
        let set = |harness: &str, settings: &[(&str, &str)]| pill_proto::command::HarnessSet {
            harness: harness.into(),
            settings: settings.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect(),
        };
        let silent = "# mine\nmodel = \"o9\" # why\n";
        let account = serde_json::json!({ "drop_env": ["MINE"], "files": [{ "path": "{home}/config.toml", "body": silent }] }).to_string();
        let off = format!("{silent}\n[features]\n{line}");
        let mut both = set("codex", &[(CODEX_CONFIG, silent), ("account", &account), ("models.default", "o9")]);
        assert!(switch_codex_gates_off(&mut both, &now));
        assert_eq!(both.settings[CODEX_CONFIG], off);
        assert_eq!(account_body(&both.settings["account"]), off);
        assert!(both.settings["account"].contains("MINE"));
        assert_eq!(both.settings["models.default"], "o9");
        assert_eq!(both.settings.len(), 3);
        assert!(!switch_codex_gates_off(&mut both, &now), "once is enough");
        let on = format!("[features]\n{}", line.replace("= false", "= true"));
        for as_given in [
            set("codex", &[(CODEX_CONFIG, ""), ("account", "")]),
            set("codex", &[(CODEX_CONFIG, &on)]),
            set("codex", &[("account", r#"{"drop_env":["MINE"]}"#), ("models.default", "o9")]),
            set("codex-security", &[(CODEX_CONFIG, silent)]),
        ] {
            let mut saved = as_given.clone();
            assert!(!switch_codex_gates_off(&mut saved, &now), "{as_given:?}");
            assert_eq!(saved.settings, as_given.settings);
        }
        assert!(!switch_codex_gates_off(&mut set("codex", &[(CODEX_CONFIG, silent)]), &BTreeMap::new()), "no shipped config, no switch");
    }

    const CLAUDE: &str = include_str!("../../../harnesses/claude-code.json");

    #[test]
    fn a_claude_code_row_from_before_the_built_ins_were_switched_off_is_brought_up_to_today() {
        let now = shipped(CLAUDE);
        let mut row = now.clone();
        row.insert(CLAUDE_SETTINGS.into(), CLAUDE_SETTINGS_BUILT_INS_ON.into());
        row.remove(CLAUDE_MARKETPLACE_ENV);
        let changes = harness_upgrades("claude-code", &row, &now);
        assert_eq!(changes.keys().map(String::as_str).collect::<Vec<_>>(), [CLAUDE_MARKETPLACE_ENV, CLAUDE_SETTINGS]);
        assert_eq!(changes[CLAUDE_SETTINGS], now[CLAUDE_SETTINGS]);
        assert_eq!(changes[CLAUDE_MARKETPLACE_ENV], "1");
        row.extend(changes);
        assert_eq!(row, now, "today's row, exactly");
        assert!(harness_upgrades("claude-code", &row, &now).is_empty(), "once is enough");
        // Settings a member wrote stay theirs, and the variable is not added.
        let mut mine = now.clone();
        mine.insert(CLAUDE_SETTINGS.into(), "{\"permissions\":{\"allow\":[\"mcp__pill\",\"Bash\"]}}\n".into());
        mine.remove(CLAUDE_MARKETPLACE_ENV);
        assert!(harness_upgrades("claude-code", &mine, &now).is_empty());
    }

    /// A row still holding the file as shipped before `pill_cua`'s tools
    /// were allowed unasked is given today's; one a member changed stays.
    #[test]
    fn a_claude_code_row_from_before_computer_use_allows_its_tools() {
        let now = shipped(CLAUDE);
        let today: serde_json::Value = serde_json::from_str(&now[CLAUDE_SETTINGS]).unwrap();
        assert_eq!(today["permissions"]["allow"], serde_json::json!(["mcp__pill", "mcp__pill_cua"]));
        let mut before: serde_json::Value = serde_json::from_str(CLAUDE_SETTINGS_PILL_ONLY).unwrap();
        before["permissions"]["allow"] = today["permissions"]["allow"].clone();
        assert_eq!(before, today, "the shipped file before differs only in what it allows");
        let mut row = now.clone();
        row.insert(CLAUDE_SETTINGS.into(), CLAUDE_SETTINGS_PILL_ONLY.into());
        let changes = harness_upgrades("claude-code", &row, &now);
        assert_eq!(changes.keys().map(String::as_str).collect::<Vec<_>>(), [CLAUDE_SETTINGS]);
        row.extend(changes);
        assert_eq!(row, now, "today's row, exactly");
        assert!(harness_upgrades("claude-code", &row, &now).is_empty(), "once is enough");
        // The member's own variable left out stays left out.
        let mut without = now.clone();
        without.insert(CLAUDE_SETTINGS.into(), CLAUDE_SETTINGS_PILL_ONLY.into());
        without.remove(CLAUDE_MARKETPLACE_ENV);
        assert_eq!(harness_upgrades("claude-code", &without, &now).keys().map(String::as_str).collect::<Vec<_>>(), [CLAUDE_SETTINGS]);
        // A member's own change of it stays theirs.
        let mut mine = now.clone();
        mine.insert(CLAUDE_SETTINGS.into(), CLAUDE_SETTINGS_PILL_ONLY.replace("\"mcp__pill\"]", "\"mcp__pill\",\"Bash\"]"));
        assert!(harness_upgrades("claude-code", &mine, &now).is_empty());
    }

    /// Claude Code restores a damaged `.claude.json` from its newest
    /// backup on every route (gateway and own account alike); a row seeded
    /// before that shipped is given the variable, a member's own value
    /// stays, and the telemetry switches are untouched.
    #[test]
    fn a_claude_code_row_from_before_backup_restore_is_given_it() {
        let now = shipped(CLAUDE);
        assert_eq!(now[CLAUDE_RESTORE_ENV], "1");
        let table: serde_json::Value = serde_json::from_str(CLAUDE).unwrap();
        let dropped: Vec<&str> = table["account"]["drop_env"].as_array().unwrap().iter().filter_map(serde_json::Value::as_str).collect();
        assert!(!dropped.contains(&"CLAUDE_CODE_RESTORE_CONFIG_FROM_BACKUP"), "kept on the member's own account: {dropped:?}");
        let mut row = now.clone();
        row.remove(CLAUDE_RESTORE_ENV);
        let changes = harness_upgrades("claude-code", &row, &now);
        assert_eq!(changes, BTreeMap::from([(CLAUDE_RESTORE_ENV.to_owned(), "1".to_owned())]));
        row.extend(changes);
        assert_eq!(row, now, "today's row, exactly");
        assert!(harness_upgrades("claude-code", &row, &now).is_empty(), "once is enough");
        // A member who turned it off keeps it off.
        let mut off = now.clone();
        off.insert(CLAUDE_RESTORE_ENV.into(), "0".into());
        assert!(harness_upgrades("claude-code", &off, &now).is_empty());
        // Together with an earlier settings file: both, and nothing else.
        let mut earlier = now.clone();
        earlier.remove(CLAUDE_RESTORE_ENV);
        earlier.insert(CLAUDE_SETTINGS.into(), CLAUDE_SETTINGS_PILL_ONLY.into());
        let changes = harness_upgrades("claude-code", &earlier, &now);
        assert_eq!(changes.keys().map(String::as_str).collect::<Vec<_>>(), [CLAUDE_RESTORE_ENV, CLAUDE_SETTINGS]);
        for key in ["CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "DISABLE_TELEMETRY", "DISABLE_ERROR_REPORTING", "DO_NOT_TRACK"] {
            assert_eq!(now[&format!("env.{key}")], "1", "{key}");
            assert!(!changes.contains_key(&format!("env.{key}")), "{key}: untouched");
        }
    }

    #[test]
    fn an_antigravity_row_from_before_its_review_gate_was_turned_off_is_brought_up_to_today() {
        let now = shipped(ANTIGRAVITY);
        let mut row = now.clone();
        row.insert(ANTIGRAVITY_SETTINGS.into(), ANTIGRAVITY_SETTINGS_REVIEW_ON.into());
        row.insert("account".into(), ANTIGRAVITY_ACCOUNT_REVIEW_ON.into());
        let changes = harness_upgrades("antigravity", &row, &now);
        assert_eq!(changes.keys().map(String::as_str).collect::<Vec<_>>(), ["account", ANTIGRAVITY_SETTINGS]);
        row.extend(changes);
        assert_eq!(row, now, "today's row, exactly");
        assert!(harness_upgrades("antigravity", &row, &now).is_empty(), "once is enough");
    }

    #[test]
    fn an_antigravity_account_as_the_other_hub_shipped_it_is_brought_up_to_today() {
        let now = shipped(ANTIGRAVITY);
        let mut row = now.clone();
        row.insert("account".into(), ANTIGRAVITY_ACCOUNT_GATEWAY_TIERS.into());
        let changes = harness_upgrades("antigravity", &row, &now);
        assert_eq!(changes.get("account"), now.get("account"));
        row.extend(changes);
        assert_eq!(row, now, "today's row, exactly");
        // One a member wrote stays theirs.
        let mut mine = now.clone();
        mine.insert("account".into(), ANTIGRAVITY_ACCOUNT_GATEWAY_TIERS.replace("AGY_CA_CERT\",", ""));
        assert!(!harness_upgrades("antigravity", &mine, &now).contains_key("account"));
    }
}
