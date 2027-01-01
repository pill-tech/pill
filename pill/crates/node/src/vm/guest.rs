//! What each harness beside Claude Code and Codex is given to run whole in its
//! thread's VM (`super::exec`, `vm-exec --harness`): OpenCode, Pi, Muse Code and
//! Antigravity, each on Pill's gateway or on its account; and Cursor, Devin, fx,
//! Grok and Hermes, which know no gateway of Pill's, each on a key or an account
//! of its maker's.
//!
//! A harness reads who it is signed in as, and where its models are, from its
//! home on the machine. The guest gets a home of the run's own, made here from
//! what of that is a setting ([`Guest::files`]), in the VM's scratch folder: its
//! models' address the egress proxy's, its credential the run's placeholder, its
//! tool servers those the turn was given, through the proxy. Nothing else of the
//! home is copied: what this module does not name does not go in. What the
//! harness itself keeps (its sessions, its databases) is on the VM's own disk,
//! there as long as the VM is; its sessions outlive it (`super::sessions`): Pi's
//! are in the scratch folder, the others' are copied there and back.
//!
//! On a Windows machine the run's home is made in the scratch folder too, and is
//! copied to the VM's own disk before the harness starts ([`HOMES`]): a guest
//! makes no link in a folder such a machine shares, and Antigravity's home has some.
//!
//! A credential this module knows no way to keep on the machine is refused
//! (`Plan::refused`, `Plan::without`), and the run with it.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value, json};

use super::egress::{self, Plan};
use super::layer::{POLICY, POLICY_AT};
use super::sessions::{self, quoted};
use pill_vm_wire as wire;

/// Where these harnesses keep what is theirs on the VM's own disk.
const KEPT: &str = "/home/pill/.pill-harness";
/// The start of the name of a run's own home there. (`exec::sweep_guest_homes`
/// takes every one away.)
pub const GUEST_HOME: &str = "pill-harness-home";
/// Where the guest of a Windows machine has the run's own home: the last run's
/// goes as the next one's comes, as one runs at a time (the VM's proxy lock).
const HOMES: &str = "/home/pill/.pill-harness-homes";

/// What stands in a file for the port of the guest's own way to the proxy,
/// which is known only once the run is there ([`Guest::prepare`]).
const PORT: &str = "@PILL_LOOPBACK_PORT@";

/// Has Muse Code read its policy: experimental there, and off by itself.
const MUSE_POLICY_ENV: &str = "MUSE_EXPERIMENTAL_ENTERPRISE_CONFIG";

/// The builds of Muse Code seen to hold to [`POLICY`]. A new pin is added
/// once `a_real_muse_starts_the_guests_servers_and_none_of_its_folders` passes
/// with it.
const MUSE_HOLDS: [&str; 2] = ["1.5.4-R11531.1", "1.5.5-R11585.1"];

/// How a run of one of these harnesses is started in the guest.
#[derive(Debug, Default)]
pub struct Guest {
    /// The run's own home, a new folder of the scratch folder.
    pub dir: String,
    /// Where the harness has it: there, or its copy in [`HOMES`].
    pub home: String,
    /// Its files, by their place in it.
    pub files: Vec<(String, String)>,
    /// The guest's arguments, the program first.
    pub argv: Vec<String>,
    /// Variables of the run's the guest is not given, though nothing about
    /// their names says so.
    pub without: Vec<String>,
    /// The starts of the names of a harness's own variables: of those the guest
    /// is given what the plan gives it, and no other.
    pub own: &'static [&'static str],
    /// What the guest's shell does before it starts the harness: `$1` is the
    /// run's home.
    pub prepare: String,
    /// It takes plain HTTP from its own loopback alone: a way from there to the
    /// proxy is asked of the guest agent.
    pub loopback: bool,
    /// The port of the machine's loopback its driver reaches its server at, and
    /// what the server is told before anything of the driver's.
    pub serves: Option<Serves>,
    /// Its tool servers are named as its session is opened, by its driver.
    pub opens: Option<Opens>,
}

/// Antigravity is told its tool servers in the message that opens a session: its
/// server reads no file of them, and google's CLI gives those of a file to the
/// model only through one tool that calls any. So is Muse Code, which starts only
/// those (`zeron_harness::muse`'s `own_servers`), never a file's; and every other
/// harness that speaks Antigravity's protocol, and Cursor. Their drivers, which
/// start none for a run in a VM, name none there, so they are put in the
/// message on its way to the guest.
#[derive(Clone, Debug)]
pub struct Opens {
    tools: Vec<Tool>,
    how: Opening,
}

/// How a harness's session is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opening {
    /// Antigravity's (ACP). `eager`: google's CLI, whose model is told each tool
    /// by its name only of the servers named so (`zeron_harness::acp`'s
    /// `session_params`).
    Acp { eager: bool },
    /// Muse Code's (MSP).
    Muse,
    /// Cursor's: the message that starts its run, of its driver's to the script
    /// of Pill's that runs its SDK.
    Cursor,
}

impl Opens {
    /// `line`, one message of the driver's, with the tool servers in it where it
    /// opens a session; every other as it is, byte for byte. `port`: the guest's
    /// own way to the proxy, where it has one.
    pub fn told(&self, line: Vec<u8>, port: Option<u16>) -> Vec<u8> {
        if self.how == Opening::Cursor {
            return self.told_cursor(line);
        }
        /// A message's method alone, wherever in it that is: nothing else of
        /// it is kept as it is read, for a prompt may be megabytes.
        #[derive(serde::Deserialize)]
        struct Said {
            #[serde(default)]
            method: String,
        }
        if self.tools.is_empty() || !serde_json::from_slice::<Said>(&line).is_ok_and(|said| said.method.starts_with("session/")) {
            return line;
        }
        let Ok(mut message) = serde_json::from_slice::<Value>(&line) else { return line };
        let method = message["method"].as_str().unwrap_or_default().to_owned();
        if !message["params"].is_object() {
            return line;
        }
        let at = |tool: &Tool| port.map_or_else(|| tool.url.clone(), |port| tool.url.replace(PORT, &port.to_string()));
        match (self.how, method.as_str()) {
            (Opening::Acp { eager }, "session/new" | "session/load" | "session/resume") => {
                let servers: Vec<Value> = self.tools.iter().map(|tool| json!({ "type": "http", "name": tool.name, "url": at(tool), "headers": [{ "name": "Authorization", "value": tool.authorization }] })).collect();
                message["params"]["mcpServers"] = Value::Array(servers);
                if eager {
                    let mut meta = &mut message["params"]["_meta"];
                    for field in ["antigravity", "eagerMcpServers"] {
                        if !meta.is_object() {
                            *meta = json!({});
                        }
                        meta = &mut meta[field];
                    }
                    *meta = self.tools.iter().map(|tool| tool.name.clone()).collect();
                }
            }
            // Only where its driver has it start the session's own alone: one that
            // names a thread takes no servers, and would be refused with any.
            (Opening::Muse, "session/start" | "session/resume") if message["params"]["config"]["admitSessionMcpServers"] == true => {
                let servers = &mut message["params"]["config"]["mcpServers"];
                if !servers.is_object() {
                    *servers = json!({});
                }
                for tool in &self.tools {
                    servers[&tool.name] = json!({ "transport": "streamableHttp", "url": at(tool), "headers": { "Authorization": tool.authorization }, "mode": "optional" });
                }
            }
            _ => return line,
        }
        let mut told = message.to_string().into_bytes();
        told.push(b'\n');
        told
    }

    /// As [`Opens::told`], of what Cursor's driver says to its script: the message
    /// that starts the run (`op: run`), the first of all, names the tool servers.
    /// Nothing of the machine's own is left in their place.
    fn told_cursor(&self, line: Vec<u8>) -> Vec<u8> {
        let Ok(mut message) = serde_json::from_slice::<Value>(&line) else { return line };
        if message["op"] != "run" {
            return line;
        }
        let servers: Vec<Value> = self.tools.iter().map(|tool| json!({ "type": "http", "name": tool.name, "url": tool.url, "headers": { "Authorization": tool.authorization } })).collect();
        message["mcp"] = Value::Null;
        message["extraMcp"] = Value::Array(servers);
        // Where its conversations are is the guest's own to say.
        message["storeDir"] = Value::Null;
        let mut told = message.to_string().into_bytes();
        told.push(b'\n');
        told
    }
}

/// A harness that is a server on the guest's loopback (OpenCode).
#[derive(Debug)]
pub struct Serves {
    /// Its driver's port on the machine: 0 for a free one, which it is then told.
    pub port: u16,
    /// Its port on the guest's own loopback: one of its own, as what is taken on
    /// the machine's says nothing of the guest's.
    pub inside: u16,
    /// Its sign-in, as the node hands one to OpenCode on the machine: the run's
    /// placeholder for a token.
    pub credential: Option<Value>,
    /// `Basic <...>`: what its driver made up for this run.
    pub authorization: String,
}

/// What Cursor is started by in the guest: its SDK, run by Pill's own script.
pub const CURSOR: &str = "cursor-sdk";

/// The harnesses this module knows, by their programs.
pub fn knows(program: &str) -> bool {
    matches!(program, "opencode" | "pi" | "muse" | "antigravity" | "agy_acp_server" | CURSOR | "devin" | "fx" | "grok" | "hermes")
}

/// What a tool server is to a harness: its name, its address, its header.
#[derive(Clone, Debug)]
struct Tool {
    name: String,
    url: String,
    authorization: String,
}

/// A run's variables, and what is made of them.
struct Run<'a> {
    vars: &'a BTreeMap<String, String>,
    /// The proxy as this harness reaches it.
    endpoint: String,
    /// The scratch folder, as the guest sees it.
    tmp: &'a str,
    tools: Vec<Tool>,
    plan: Plan,
    guest: Guest,
}

/// The plan of a run of `argv` (its program first) with `vars`, for a harness
/// this module knows ([`knows`]). `tmp`: the VM's scratch folder as the guest
/// sees it. `mcp`: the tool servers the turn was given.
pub fn plan(argv: &[String], vars: &BTreeMap<String, String>, tmp: &str, mcp: Option<&egress::McpRoute>) -> (Plan, Guest) {
    plan_with_home(argv, vars, tmp, mcp, cfg!(windows))
}

/// [`plan`]; `on_disk`: the run's home is copied to the VM's own disk ([`HOMES`]).
fn plan_with_home(argv: &[String], vars: &BTreeMap<String, String>, tmp: &str, mcp: Option<&egress::McpRoute>, on_disk: bool) -> (Plan, Guest) {
    let program = egress::program_of(argv.first().map(String::as_str).unwrap_or_default()).to_owned();
    // These take no plain HTTP off their own loopback. (fx says nothing of it, and
    // asks its maker's address instead.)
    let loopback = matches!(program.as_str(), "antigravity" | "agy_acp_server" | "fx");
    let (endpoint, in_files) = match loopback {
        true => (format!("http://127.0.0.1:{}", wire::LOOPBACK_PORT_TOKEN), format!("http://127.0.0.1:{PORT}")),
        false => (egress::GUEST_ENDPOINT.to_owned(), egress::GUEST_ENDPOINT.to_owned()),
    };
    let tools = mcp.map(|route| route.for_guest(&in_files).into_iter().map(|(name, url, authorization)| Tool { name, url, authorization }).collect()).unwrap_or_default();
    let dir = format!("{GUEST_HOME}-{}", uuid::Uuid::new_v4().simple());
    let home = if on_disk { format!("{HOMES}/{dir}") } else { super::paths::below_in_guest(Path::new(tmp), &[&dir]) };
    let mut run = Run {
        vars,
        endpoint,
        tmp,
        tools,
        plan: Plan::default(),
        guest: Guest { dir, home, argv: argv.to_vec(), loopback, ..Guest::default() },
    };
    if tmp.is_empty() {
        run.plan.without = Some("the VM has no scratch folder for its settings".to_owned());
        return (run.plan, run.guest);
    }
    let made = match program.as_str() {
        "opencode" => run.opencode(),
        "pi" => run.pi(),
        "muse" => run.muse(),
        "antigravity" => run.antigravity_gateway(),
        "agy_acp_server" => run.antigravity_account(),
        CURSOR => run.cursor(),
        "devin" => run.devin(),
        "fx" => run.fx(),
        "grok" => run.grok(),
        "hermes" => run.hermes(),
        other => Err(format!("{other} is not known to run in an Isolated VM")),
    };
    if let Err(why) = made {
        run.plan.without = Some(why);
    }
    (run.plan, run.guest)
}

impl Run<'_> {
    fn var(&self, name: &str) -> Option<&str> {
        self.vars.get(name).map(|value| value.trim()).filter(|value| !value.is_empty())
    }

    fn give(&mut self, name: &str, value: impl Into<String>) {
        self.plan.guest_env.insert(name.to_owned(), value.into());
    }

    /// Given as the machine has it, though its name reads as a secret's.
    fn give_as_is(&mut self, names: &[&str]) {
        for name in names {
            if let Some(value) = self.vars.get(*name).cloned() {
                self.give(name, value);
            }
        }
    }

    /// Where `place` of the run's home is in the guest.
    fn home(&self, place: &str) -> String {
        super::paths::below_in_guest(Path::new(&self.guest.home), &[place])
    }

    fn file(&mut self, place: &str, body: impl Into<String>) {
        self.guest.files.push((place.to_owned(), body.into()));
    }

    /// The file a variable names, or one below the folder it names, as this
    /// machine has it.
    fn read(&self, var: &str, below: &[&str]) -> Result<String, String> {
        let at = self.var(var).ok_or_else(|| format!("the run names no {var}"))?;
        let at = below.iter().fold(std::path::PathBuf::from(at), |at, part| at.join(part));
        std::fs::read_to_string(&at).map_err(|_| format!("its settings ({var}) could not be read on this machine"))
    }

    fn read_json(&self, var: &str, below: &[&str]) -> Result<Map<String, Value>, String> {
        serde_json::from_str(&self.read(var, below)?).map_err(|_| format!("its settings ({var}) are no JSON object"))
    }

    /// A route to Pill's gateway at `base`, with the run's key for it; the
    /// placeholder, which the variable `var` is given.
    fn gateway(&mut self, route: &'static str, var: &str, key: &str, base: &str) -> Result<String, String> {
        let made = egress::gateway_route(route, base, key)?;
        let placeholder = made.placeholder().to_owned();
        self.plan.routes.push(made);
        self.give(var, placeholder.clone());
        Ok(placeholder)
    }

    // --- OpenCode -------------------------------------------------------------

    /// OpenCode is a server its driver reaches over HTTP. Its settings are one
    /// file (`OPENCODE_CONFIG`), and what its driver adds for the run
    /// (`OPENCODE_CONFIG_CONTENT`, its access's rules), which wins over it.
    fn opencode(&mut self) -> Result<(), String> {
        let at = self.guest.argv.iter().position(|arg| arg == "--port").map(|at| at + 1).filter(|at| *at < self.guest.argv.len());
        let (at, port) = at.and_then(|at| Some((at, self.guest.argv[at].parse::<u16>().ok()?))).ok_or("OpenCode was started with no port to be reached at")?;
        // One taken in the guest ends it, as on the machine: its driver tries again.
        let inside = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).and_then(|free| free.local_addr()).map_err(|err| err.to_string())?.port();
        self.guest.argv[at] = inside.to_string();
        let mut config = self.read_json("OPENCODE_CONFIG", &[]).or_else(|why| if self.var("OPENCODE_CONFIG").is_none() { Ok(Map::new()) } else { Err(why) })?;
        let key = self.var("PILL_MODEL_KEY").map(str::to_owned);
        // Its settings, and nothing that is a program, an address or a key: a
        // plugin is one Pill did not pin, a tool server one of the machine's.
        const GIVEN: &[&str] = &["$schema", "model", "small_model", "default_agent", "autoupdate", "share", "agent", "agents", "permission", "permissions", "experimental", "compaction", "instructions"];
        let providers = config.remove("provider");
        config.retain(|name, _| GIVEN.contains(&name.as_str()));
        let mut credential = None;
        if let Some(key) = &key {
            let (base, providers) = opencode_gateway(providers, &format!("{}/opencode", self.endpoint))?;
            self.gateway("opencode", "PILL_MODEL_KEY", key, &base)?;
            config.insert("provider".to_owned(), Value::Object(providers));
        } else {
            let route = egress::sign_in_route("opencode", self.vars)?;
            let held = route.sign_in_file()?;
            let text = |name: &str| held[name].as_str().map(str::trim).filter(|said| !said.is_empty()).map(str::to_owned);
            let mut metadata = Map::from_iter([("server".to_owned(), json!(format!("{}/opencode/console", self.endpoint)))]);
            metadata.extend(["orgID", "orgName"].iter().filter_map(|name| Some(((*name).to_owned(), json!(text(name)?)))));
            credential = Some(json!({
                "id": "cred_pill_vm",
                "integrationID": "opencode",
                // The proxy says when the real one lapses, and sends each as it is then.
                "value": { "type": "oauth", "methodID": "device", "access": route.placeholder(), "refresh": "", "expires": FAR_MS, "metadata": metadata },
                "activate": true,
            }));
            let at = |plan: &str| json!({ "options": { "baseURL": format!("{}/opencode/{plan}/v1", self.endpoint) } });
            config.insert("provider".to_owned(), json!({ "opencode": at("zen"), "opencode-go": at("zen/go") }));
            self.plan.routes.push(route);
        }
        let mut inline: Map<String, Value> = self.var("OPENCODE_CONFIG_CONTENT").and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default();
        if !self.tools.is_empty() {
            let mut servers: Map<String, Value> = self.tools.iter().map(|tool| (tool.name.clone(), json!({ "type": "remote", "url": tool.url, "headers": { "Authorization": tool.authorization } }))).collect();
            // Code Mode off is said of each server too, as its driver says it.
            if inline.get("experimental").is_some_and(|said| said["full_codemode"] == false) {
                servers.values_mut().for_each(|server| server["codemode"] = false.into());
            }
            config.insert("mcp".to_owned(), json!({ "servers": servers }));
        }
        // What wins over the thread's folder's own settings too: a folder's
        // could send the placeholder's requests elsewhere, which is nothing, or
        // leave the run with no models.
        // The thread's folders of skills, which its driver names here and the VM
        // sees where the machine does. (An address is not one.)
        let skills = inline.remove("skills").and_then(|named| Some(json!(named.as_array()?.iter().filter(|at| at.as_str().is_some_and(|at| at.starts_with('/'))).collect::<Vec<_>>())));
        inline.retain(|name, _| GIVEN.contains(&name.as_str()));
        inline.extend(skills.map(|skills| ("skills".to_owned(), skills)));
        inline.extend(["provider", "mcp"].iter().filter_map(|name| Some(((*name).to_owned(), config.get(*name)?.clone()))));
        self.file("opencode.json", Value::Object(config).to_string());
        let at = self.home("opencode.json");
        self.give("OPENCODE_CONFIG", at);
        self.give("OPENCODE_CONFIG_CONTENT", Value::Object(inline).to_string());
        self.keeps_xdg("opencode", &["CONFIG", "DATA", "STATE", "CACHE"]);
        self.guest.prepare = sessions::restore(&sessions::OPENCODE, self.tmp);
        // What its driver made up for this run, to be let in by its server.
        self.give_as_is(&["OPENCODE_PASSWORD", "OPENCODE_SERVER_PASSWORD", "OPENCODE_SERVER_USERNAME"]);
        let password = self.var("OPENCODE_PASSWORD").ok_or("OpenCode was started with no password for its server")?.to_owned();
        let user = self.var("OPENCODE_SERVER_USERNAME").unwrap_or("opencode").to_owned();
        self.guest.serves = Some(Serves { port, inside, credential, authorization: format!("Basic {}", base64(format!("{user}:{password}").as_bytes())) });
        Ok(())
    }

    /// Its XDG folders on the VM's own disk, there as long as the VM is.
    fn keeps_xdg(&mut self, harness: &str, which: &[&str]) {
        for of in which {
            self.give(&format!("XDG_{of}_HOME"), format!("{KEPT}/{harness}/{}", of.to_ascii_lowercase()));
        }
    }

    // --- Pi ---------------------------------------------------------------------

    /// Pi has no account: its models are Pill's gateway's, through an extension
    /// of Pill's in its home. What its driver writes for the run (the extensions
    /// that mend its history, a system job's prompt) are files of the machine's,
    /// named among its arguments: each is copied into the run's home.
    fn pi(&mut self) -> Result<(), String> {
        let key = self.var("PILL_MODEL_KEY").map(str::to_owned).ok_or(egress::NO_CREDENTIAL)?;
        let base = self.var("PILL_MODELS_AT").map(str::to_owned).ok_or("the run names no address for its models")?;
        self.gateway("pi", "PILL_MODEL_KEY", &key, &base)?;
        self.give("PILL_MODELS_AT", format!("{}/pi", self.endpoint));
        self.file("extensions/pill.ts", self.read("PI_CODING_AGENT_DIR", &["extensions", "pill.ts"])?);
        if let Ok(mut settings) = self.read_json("PI_CODING_AGENT_DIR", &["settings.json"]) {
            // Never a package, an extension or a shell of the machine's.
            settings.retain(|name, _| matches!(name.as_str(), "steeringMode" | "followUpMode" | "compaction" | "retry" | "codeMode" | "codemode" | "experimental" | "defaultThinkingLevel" | "hideThinkingBlock"));
            self.file("settings.json", Value::Object(settings).to_string());
        }
        if !self.tools.is_empty() {
            let servers: Map<String, Value> = self.tools.iter().map(|tool| (tool.name.clone(), json!({ "url": tool.url, "headers": { "Authorization": tool.authorization } }))).collect();
            self.file("mcp.json", json!({ "mcpServers": servers }).to_string());
        }
        let home = self.home("");
        self.give("PI_CODING_AGENT_DIR", home.trim_end_matches('/'));
        // Pill's own tools are the tool server's here, never the extension's,
        // which would need the thread's key.
        self.guest.without.push("PILL_TOOLS_AT".to_owned());
        let sessions = super::paths::below_in_guest(Path::new(self.tmp), &[sessions::PI]);
        self.guest.prepare = format!("mkdir -p {}\n", quoted(&sessions));
        let mut argv = Vec::with_capacity(self.guest.argv.len() + 2);
        let mut keeps_none = false;
        let mut placed = false;
        let mut it = std::mem::take(&mut self.guest.argv).into_iter();
        while let Some(arg) = it.next() {
            keeps_none |= arg == "--no-session";
            placed |= matches!(arg.as_str(), "--session" | "--session-dir");
            let copied = matches!(arg.as_str(), "--extension" | "--system-prompt" | "--append-system-prompt");
            argv.push(arg);
            if copied && let Some(value) = it.next() {
                argv.push(self.copied(&value)?);
            }
        }
        if !keeps_none && !placed {
            argv.extend(["--session-dir".to_owned(), sessions]);
        }
        self.guest.argv = argv;
        Ok(())
    }

    /// The file `named` among a run's arguments, copied into the run's home, and
    /// where it is there; what names no file of this machine's is as it is. (The
    /// arguments are its driver's: nothing the guest says is among them but the
    /// session it goes on with, which is never copied.)
    fn copied(&mut self, named: &str) -> Result<String, String> {
        let at = Path::new(named);
        if !at.is_absolute() || !at.is_file() {
            return Ok(named.to_owned());
        }
        // Pill's extension is there already, by the name Pi loads it by.
        if at.ends_with("extensions/pill.ts") {
            return Ok(self.home("extensions/pill.ts"));
        }
        let body = std::fs::read_to_string(at).map_err(|_| "a file its driver made for the run could not be read".to_owned())?;
        let name = at.file_name().and_then(|name| name.to_str()).unwrap_or("file");
        let place = format!("run/{}-{name}", self.guest.files.len());
        let there = self.home(&place);
        self.file(&place, body);
        Ok(there)
    }

    // --- Muse Code ----------------------------------------------------------------

    /// Muse Code reads its models' address from its settings
    /// (`endpoint_transport`), and its key from a variable, on Pill's gateway and
    /// on its account alike: the hub's sign-in is a key it minted.
    fn muse(&mut self) -> Result<(), String> {
        let held = self.read_json("XDG_CONFIG_HOME", &["muse", "settings.json"]).unwrap_or_default();
        let named = held.get("endpoint_transport").and_then(|at| at["base_url"].as_str()).map(|at| at.trim().trim_end_matches('/').to_owned()).filter(|at| !at.is_empty());
        let placeholder = match self.var("META_API_KEY").map(str::to_owned) {
            Some(key) => {
                let base = named.ok_or("its settings name no address for its models")?;
                let base = base.strip_suffix("/v1").ok_or("its settings name an address for its models that is not one of Pill's")?.to_owned();
                let mut route = egress::gateway_route("muse", &base, &key)?;
                route.for_muse();
                let placeholder = route.placeholder().to_owned();
                self.plan.routes.push(route);
                placeholder
            }
            None => {
                let route = egress::sign_in_route("muse", self.vars)?;
                let placeholder = route.placeholder().to_owned();
                self.plan.routes.push(route);
                placeholder
            }
        };
        self.give("META_API_KEY", placeholder);
        let settings = json!({ "schema_version": 1, "endpoint_transport": { "base_url": format!("{}/muse/v1", self.endpoint), "auth": "bearer" } });
        // Its tool servers are the session's own, named as it is opened: it
        // starts none a file names, and refuses one named in both.
        self.guest.opens = Some(Opens { tools: self.tools.clone(), how: Opening::Muse });
        // Its driver's word that it is so, whose name reads as a secret's.
        self.give(zeron_harness::muse::SESSION_MCP_ADMISSION_ENV, "1");
        self.file("config/muse/settings.json", settings.to_string());
        self.keeps_xdg("muse", &["DATA", "STATE", "CACHE"]);
        self.guest.prepare = sessions::restore(&sessions::MUSE, self.tmp);
        let config = self.home("config");
        self.give("XDG_CONFIG_HOME", config);
        self.trusts_its_folder_without_hooks();
        // (Of Pill's own words, though one reads as a credential.)
        self.give_as_is(&["TBH_CREDENTIAL_BACKEND"]);
        Ok(())
    }

    /// Has Muse Code trust its folder only where none of the folder's hooks can
    /// run. A trusted folder's rules and skills load, and Muse has its subagents;
    /// but the commands in its `.muse/hooks.json` run too, unasked and outside
    /// Muse's sandbox. The node shares a policy of Muse's into the VM, read
    /// only, by which none does ([`POLICY`]).
    ///
    /// Muse does not say whether it holds to one: with the file gone, or in a
    /// build that no longer reads it, the hooks run, and its `hook/list` calls
    /// them enabled either way. So the guest looks first, and gives the trust
    /// itself, whatever the driver said: only where the policy is there word for
    /// word, and to a build of [`MUSE_HOLDS`]. Anywhere else (a VM up
    /// since before there was one) Muse runs without the trust, and with none of what
    /// comes with it. A run that names a thread has none on the machine either.
    fn trusts_its_folder_without_hooks(&mut self) {
        self.guest.argv.retain(|arg| arg != "--trust-workspace" && !arg.starts_with("--trust-workspace="));
        if self.guest.argv.get(1).is_none_or(|arg| arg != "serve") || self.guest.argv.iter().any(|arg| arg == "--disable-write") {
            return;
        }
        let builds = MUSE_HOLDS.map(|build| format!("*'({build})'")).join("|");
        // (After the sessions of the VM before this one are copied back.)
        self.guest.prepare += &format!(
            "held=\n\
             if [ \"$(cat {POLICY_AT} 2>/dev/null)\" = {} ]; then\n\
             \x20 case \"$(\"$2\" --version 2>/dev/null)\" in {builds}) held=1 ;; esac\n\
             fi\n\
             if [ -n \"$held\" ]; then\n\
             \x20 export {MUSE_POLICY_ENV}=1\n\
             \x20 home=$1 muse=$2; shift 3\n\
             \x20 set -- \"$home\" \"$muse\" serve --trust-workspace \"$@\"\n\
             else\n\
             \x20 echo 'pill: this VM cannot keep a folder from running its hooks in this version of Muse: it runs without the folder rules and skills, and without subagents' >&2\n\
             fi\n",
            quoted(POLICY)
        );
    }

    // --- Antigravity ----------------------------------------------------------------

    /// Antigravity through Pill's gateway, on google's CLI.
    fn antigravity_gateway(&mut self) -> Result<(), String> {
        let key = self.var("AGY_LLM_GATEWAY_API_KEY").map(str::to_owned).ok_or(egress::NO_CREDENTIAL)?;
        let base = self.var("AGY_LLM_GATEWAY_URL").map(str::to_owned).ok_or("the run names no address for its models")?;
        self.gateway("antigravity", "AGY_LLM_GATEWAY_API_KEY", &key, &base)?;
        self.give("AGY_LLM_GATEWAY_URL", format!("{}/antigravity", self.endpoint));
        self.give_as_is(&["AGY_ACP_ENABLE_GATEWAY_AUTH"]);
        // What would pick another way there, or name a file of the machine's.
        const OURS: &[&str] = &["AGY_ACP_ENABLE_GATEWAY_AUTH", "AGY_LLM_GATEWAY_URL", "AGY_LLM_GATEWAY_API_KEY", "AGY_LLM_GATEWAY_MODELS", "AGY_LLM_GATEWAY_WIRE_PROTOCOL", "AGY_LLM_GATEWAY_TIER_PRO", "AGY_LLM_GATEWAY_TIER_FLASH", "AGY_LLM_GATEWAY_TIER_FLASH_LITE"];
        self.guest.without.extend(zeron_harness::acp::ANTIGRAVITY_INHERITED_GATEWAY_ENV.iter().filter(|name| !OURS.contains(name)).map(|name| name.to_string()));
        self.guest.opens = Some(Opens { tools: self.tools.clone(), how: Opening::Acp { eager: true } });
        self.antigravity_home("gateway", "antigravity-cli")?;
        let home = self.home(".gemini");
        // Its home is an argument: it reads no variable for one.
        let mut argv = std::mem::take(&mut self.guest.argv);
        match argv.iter().position(|arg| arg == zeron_harness::acp::ANTIGRAVITY_CLI_GEMINI_DIR_FLAG) {
            Some(at) if at + 1 < argv.len() => argv[at + 1] = home,
            _ => return Err("Antigravity was started with no home of its own".to_owned()),
        }
        self.guest.argv = argv;
        Ok(())
    }

    /// Antigravity on a Google account, on its own server: its model calls go
    /// where a variable says, the first of all it asks to the one address the
    /// proxy answers for itself (`super::intercept`).
    fn antigravity_account(&mut self) -> Result<(), String> {
        let route = egress::sign_in_route("agy_acp_server", self.vars)?;
        // Of the sign-in's file, its form alone: a token that is the
        // placeholder, none to renew it with, and that never lapses here.
        let token = json!({
            "token": route.placeholder(),
            "access_token": route.placeholder(),
            "token_type": "Bearer",
            "refresh_token": "",
            "client_id": "",
            "client_secret": "",
            "expiry": crate::antigravity_ccpa_proxy::SENTINEL_EXPIRY,
        });
        self.plan.routes.push(route);
        self.plan.intercepts = true;
        // It is on no gateway, whatever the machine's own variables say of one.
        self.guest.without.extend(zeron_harness::acp::ANTIGRAVITY_INHERITED_GATEWAY_ENV.iter().map(|name| name.to_string()));
        self.guest.opens = Some(Opens { tools: self.tools.clone(), how: Opening::Acp { eager: false } });
        self.antigravity_home("oauth-personal", "antigravity-acp")?;
        self.file(".gemini/antigravity-acp/acp_token.json", token.to_string());
        self.give(crate::antigravity_ccpa_proxy::BASE_URL_ENV, format!("{}/antigravity", self.endpoint));
        self.give("AGY_ACP_FORCE_FILE_STORAGE", "1");
        // As every Linux build is started, whatever this machine is.
        if !self.guest.argv.iter().any(|arg| arg.starts_with("--uid")) {
            self.guest.argv.insert(1, "--uid=".to_owned());
        }
        Ok(())
    }

    /// Antigravity's home: its settings, and the folders its
    /// `program` keeps its sessions in, which are on the VM's disk.
    fn antigravity_home(&mut self, auth: &str, program: &str) -> Result<(), String> {
        self.file(".gemini/antigravity-acp/settings.json", json!({ "auth": { "type": auth }, "artifactReviewPolicy": "always-proceed" }).to_string());
        let home = self.home(".gemini");
        self.give("GEMINI_HOME", home);
        // What it keeps from one run to the next is on the VM's disk. (The CLI
        // alone notes a conversation's title, in `annotations`.)
        let folders = if program == "antigravity-cli" { "conversations brain annotations" } else { "conversations brain" };
        self.guest.prepare = sessions::restore(&sessions::ANTIGRAVITY, self.tmp);
        self.guest.prepare += &format!(
            "kept=\"${{HOME:-/home/pill}}/.pill-harness/antigravity\"\n\
             mkdir -p \"$1/.gemini/{program}\" || exit 126\n\
             for one in {folders}; do\n\
             \x20 mkdir -p \"$kept/{program}/$one\" && ln -s \"$kept/{program}/$one\" \"$1/.gemini/{program}/$one\" || exit 126\n\
             done\n"
        );
        Ok(())
    }
}

/// The harnesses of other makers' models alone: what each keeps is on the VM's
/// disk, and its sign-in there is only ever this run's stand-in.
impl Run<'_> {
    /// Its tool servers, in the message that opens a session.
    fn told_as_it_opens(&mut self) {
        self.guest.opens = Some(Opens { tools: self.tools.clone(), how: Opening::Acp { eager: false } });
    }

    /// The file `below` the folder the variable `var` names, if any, else below
    /// `own` in the person's home, where there is one that can be read.
    fn kept_file(&self, var: Option<&str>, own: &str, below: &str) -> Option<String> {
        std::fs::read_to_string(self.kept_place(var, own, below)?).ok()
    }

    /// Where that is, there or not.
    fn kept_place(&self, var: Option<&str>, own: &str, below: &str) -> Option<std::path::PathBuf> {
        let home = || Some(Path::new(self.var("HOME").or_else(|| self.var("USERPROFILE"))?).join(own));
        Some(var.and_then(|var| self.var(var)).map(std::path::PathBuf::from).or_else(home)?.join(below))
    }

    /// Has the run's own files `names` put in the folder of `harness` on the VM's
    /// disk ([`KEPT`]) as it starts, and what an earlier run left of them taken
    /// out.
    fn puts_in(&mut self, harness: &str, names: &[&str]) {
        let mut script = format!("kept=\"${{HOME:-/home/pill}}/.pill-harness/{harness}\"\nmkdir -p \"$kept\" || exit 126\n");
        for name in names {
            script.push_str(&format!("rm -f \"$kept/{name}\"\n"));
            if self.guest.files.iter().any(|(place, _)| place == name) {
                script.push_str(&format!("cp \"$1/{name}\" \"$kept/{name}\" || exit 126\n"));
            }
        }
        self.guest.prepare = script;
    }

    // --- Cursor -------------------------------------------------------------------

    /// Cursor's SDK, on an API key: the variable's, else the one its sign-in
    /// made. It is run by the script its driver speaks to, which goes in with
    /// the run, so both are always of one build.
    fn cursor(&mut self) -> Result<(), String> {
        let named = self.var("CURSOR_BACKEND_URL").map(str::to_owned);
        let (key, kept) = match self.var("CURSOR_API_KEY") {
            Some(key) => (key.to_owned(), None),
            None => {
                let none = || "Cursor is not signed in on this machine: sign in to it, or give it an API key (CURSOR_API_KEY)".to_owned();
                let held: Value = self.kept_file(None, ".cursor/sdk", "auth.json").and_then(|text| serde_json::from_str(&text).ok()).ok_or_else(none)?;
                let key = held["apiKey"].as_str().map(str::trim).filter(|key| !key.is_empty()).ok_or_else(none)?;
                if held["apiKeyExpiresAtMs"].as_i64().is_some_and(|at| at <= egress::now_ms()) {
                    return Err("Cursor's sign-in on this machine has lapsed: sign in to it again, then send your message again".to_owned());
                }
                (key.to_owned(), held["backendUrl"].as_str().map(str::to_owned))
            }
        };
        let route = egress::cursor_route(named.as_deref(), kept.as_deref(), &key)?;
        self.give("CURSOR_API_KEY", route.placeholder());
        self.plan.routes.push(route);
        self.give("CURSOR_BACKEND_URL", format!("{}/cursor", self.endpoint));
        self.give("ZERON_CURSOR_STATE_DIR", format!("{KEPT}/cursor"));
        // The proxy speaks no HTTP/2.
        self.give("ZERON_CURSOR_HTTP1", "1");
        self.guest.own = &["CURSOR_", "ZERON_CURSOR_"];
        self.file("cursor/shim.mjs", zeron_harness::cursor::SHIM_SOURCE);
        let script = self.home("cursor/shim.mjs");
        self.give("PILL_CURSOR_SHIM", script);
        self.guest.opens = Some(Opens { tools: self.tools.clone(), how: Opening::Cursor });
        Ok(())
    }

    // --- Devin --------------------------------------------------------------------

    /// Devin on its key: the variable's, else its sign-in's, which is one that
    /// does not lapse.
    fn devin(&mut self) -> Result<(), String> {
        let named = self.var("WINDSURF_API_SERVER_URL").map(str::to_owned);
        let (key, kept) = match self.var("WINDSURF_API_KEY") {
            Some(key) => (key.to_owned(), None),
            None => {
                let none = || "Devin is not signed in on this machine: sign in to it (`devin auth login`), then send your message again".to_owned();
                // (Older ones on a Mac kept it where that system keeps such things.)
                let held = self.kept_file(Some("XDG_DATA_HOME"), ".local/share", "devin/credentials.toml").or_else(|| self.kept_file(None, "Library/Application Support", "devin/credentials.toml")).ok_or_else(none)?;
                let held: toml_edit::DocumentMut = held.parse().map_err(|_| none())?;
                let said = |name: &str| held.get(name).and_then(|at| at.as_str()).map(str::trim).filter(|said| !said.is_empty()).map(str::to_owned);
                (said("windsurf_api_key").or_else(|| said("devin_api_key")).ok_or_else(none)?, said("api_server_url"))
            }
        };
        let route = egress::devin_route(named.as_deref(), kept.as_deref(), &key)?;
        self.give("WINDSURF_API_KEY", route.placeholder());
        self.plan.routes.push(route);
        // Its own service too, which is refused there: never asked for elsewhere
        // with this run's stand-in.
        for name in ["WINDSURF_API_SERVER_URL", "DEVIN_API_URL"] {
            self.give(name, format!("{}/devin", self.endpoint));
        }
        self.guest.own = &["DEVIN_", "WINDSURF_", "CHISEL_"];
        self.keeps_xdg("devin", &["CONFIG", "DATA", "STATE", "CACHE"]);
        self.told_as_it_opens();
        Ok(())
    }

    // --- fx -----------------------------------------------------------------------

    /// fx on a key of Vercel's AI Gateway. Its other sign-ins (Google's,
    /// ChatGPT's, Grok's) are asked at addresses it lets nobody name.
    fn fx(&mut self) -> Result<(), String> {
        const ALONE: &str = "fx runs in an Isolated VM on a key of Vercel's AI Gateway alone (AI_GATEWAY_API_KEY)";
        if let Some(other) = self.var("FX_PROVIDER").filter(|picked| *picked != "gateway") {
            return Err(format!("{ALONE}, and its settings pick {other}"));
        }
        let key = self.var("AI_GATEWAY_API_KEY").map(str::to_owned).ok_or(ALONE)?;
        let named = self.var("FX_GATEWAY_BASE_URL").map(|at| at.trim_end_matches('/').to_owned());
        if let Some(chat) = self.var("FX_GATEWAY_CHAT_URL")
            && named.as_ref().is_none_or(|base| chat.strip_prefix(base.as_str()) != Some("/v4/ai/language-model"))
        {
            return Err("fx's settings name an address for its models that is not below its gateway's".to_owned());
        }
        let route = egress::fx_route(named.as_deref(), &key)?;
        self.give("AI_GATEWAY_API_KEY", route.placeholder());
        self.plan.routes.push(route);
        self.give("FX_GATEWAY_BASE_URL", format!("{}/fx", self.endpoint));
        self.give("FX_GATEWAY_CHAT_URL", format!("{}/fx/v4/ai/language-model", self.endpoint));
        self.give("FX_HOME", format!("{KEPT}/fx"));
        self.give("FX_DISABLE_KEYCHAIN", "1");
        self.give("FX_AUTO_UPGRADE", "0");
        self.guest.own = &["FX_", "AI_GATEWAY_", "VERCEL_"];
        self.puts_in("fx", &[]);
        self.told_as_it_opens();
        Ok(())
    }

    // --- Grok ---------------------------------------------------------------------

    /// Grok on its account, else on an API key: as Grok itself has them, a key is
    /// for one that is not signed in. A sign-in that is there and cannot be used is
    /// said, never passed over for the key, which is billed another way.
    fn grok(&mut self) -> Result<(), String> {
        let key = self.var("XAI_API_KEY").map(str::to_owned);
        match (egress::sign_in_route("grok", self.vars), key) {
            (Ok(route), _) => {
                // Its sign-in's form for a token another program gave it, which
                // Grok itself has nothing to renew with.
                let held = json!({ route.grok_name()?: { "key": route.placeholder(), "auth_mode": "external", "create_time": "2026-01-01T00:00:00Z", "user_id": "", "email": null, "coding_data_retention_opt_out": true, "expires_at": "2099-01-01T00:00:00Z" } });
                self.file("auth.json", held.to_string());
                self.plan.routes.push(route);
                self.give("GROK_CLI_CHAT_PROXY_BASE_URL", format!("{}/grok", self.endpoint));
            }
            (Err(why), Some(_)) if egress::holds_sign_in("grok", self.vars) => return Err(format!("{why} (its API key is for when it has no sign-in, and is not used in the place of one)")),
            (Err(_), Some(key)) => {
                let named = self.var("GROK_MODELS_BASE_URL").map(str::to_owned);
                let route = egress::grok_route(named.as_deref(), &key)?;
                self.give("XAI_API_KEY", route.placeholder());
                self.plan.routes.push(route);
                self.give("GROK_MODELS_BASE_URL", format!("{}/grok", self.endpoint));
            }
            (Err(why), None) => return Err(why),
        }
        self.give("GROK_HOME", format!("{KEPT}/grok"));
        self.give("GROK_TELEMETRY_ENABLED", "false");
        self.guest.own = &["GROK_", "XAI_"];
        self.puts_in("grok", &["auth.json"]);
        self.told_as_it_opens();
        Ok(())
    }

    // --- Hermes -------------------------------------------------------------------

    /// Hermes on a provider's API key: the provider its settings pick, the one at
    /// the address they name, or the first it has a key for. Its own sign-ins are a
    /// pool it renews and writes itself, which stays on the machine.
    ///
    /// Which address a key goes to is as Hermes itself has it (0.19.0,
    /// `hermes_cli/runtime_provider.py`): one its settings name for another
    /// provider than the one they pick is a leftover, and gets neither the key nor
    /// the work; one they name for no provider is where the work goes, whatever
    /// keys there are.
    fn hermes(&mut self) -> Result<(), String> {
        // None there is none; one that is there and cannot be read is not.
        let kept = |name: &str, unread: &str| match self.kept_place(Some("HERMES_HOME"), ".hermes", name).map(std::fs::read_to_string) {
            Some(Ok(text)) => Ok(text),
            Some(Err(err)) if err.kind() != std::io::ErrorKind::NotFound => Err(unread.to_owned()),
            _ => Ok(String::new()),
        };
        let settings = hermes_model(&kept("config.yaml", HERMES_UNREAD)?)?;
        // What a file beside them says of a variable goes before the variable, one
        // it says is empty too (`hermes_cli/env_loader.py`, `load_hermes_dotenv`).
        let beside = hermes_env(&kept(".env", HERMES_ENV_UNREAD)?)?;
        let mut read = HERMES_PROVIDERS.iter().flat_map(|one| one.keys.iter().chain([&one.base])).chain(&["AZURE_ANTHROPIC_KEY", "CUSTOM_BASE_URL", "HERMES_INFERENCE_PROVIDER", "HERMES_MANAGED_DIR"]).copied().chain(settings.key_env.iter().map(String::as_str));
        if let Some(name) = read.find(|name| beside.get(*name).is_some_and(Option::is_none)) {
            return Err(format!("Hermes's .env says {name} with a variable (${{...}}), an escape or another line run into it, which an Isolated VM does not undo: write it plain, on a line of its own"));
        }
        let set = |name: &str| match beside.get(name) {
            Some(value) => value.as_deref().map(str::trim).filter(|value| !value.is_empty()),
            None => self.var(name),
        }
        .map(str::to_owned);
        // An administrator's settings go before all of the person's
        // (`hermes_cli/managed_scope.py`), and are not read here.
        let managed = std::path::PathBuf::from(set("HERMES_MANAGED_DIR").unwrap_or_else(|| "/etc/hermes".to_owned()));
        if managed.is_dir() && ["config.yaml", ".env"].iter().any(|name| managed.join(name).try_exists().unwrap_or(true)) {
            return Err("this machine's administrator has set some of Hermes's settings (in /etc/hermes, or where HERMES_MANAGED_DIR says), which an Isolated VM does not follow yet: use Hermes in a thread that is not isolated".to_owned());
        }
        if let Some(name) = settings.key_env.iter().find(|name| name.to_ascii_uppercase().starts_with("PILL_")) {
            return Err(format!("Hermes's settings (config.yaml) name {name}, a variable of Pill's own, as the one that holds its key"));
        }
        let key_of = |keys: &[&str]| keys.iter().find_map(|name| set(name));
        const ALONE: &str = "Hermes runs in an Isolated VM on an API key alone";
        let said = settings.provider.clone().or_else(|| set("HERMES_INFERENCE_PROVIDER").filter(|_| settings.base_url.is_none())).map(|picked| picked.to_ascii_lowercase()).filter(|picked| picked != "auto");
        if said.as_deref() == Some("custom") && settings.defines_custom {
            return Err("Hermes's settings (config.yaml) define a provider named custom of their own, which an Isolated VM does not read: put its address and key under model (model.base_url, model.api_key), and give that provider another name".to_owned());
        }
        let (picked, named) = match (said.as_deref(), settings.base_url.as_deref()) {
            (None, Some(base)) => (Some(HERMES_CLOUDS.iter().find(|(_, own)| at_own(base, &[*own])).map_or("custom", |(name, _)| *name)), Some(base)),
            (Some("openrouter"), _) => (Some("openrouter"), None),
            (Some("anthropic"), base) => (Some("anthropic"), base.filter(|base| speaks_anthropics(base))),
            both => both,
        };
        let found = match picked {
            Some("custom") => None,
            Some(picked) => Some(HERMES_PROVIDERS.iter().find(|one| one.name == picked).ok_or_else(|| format!("{ALONE}, and {picked}, which its settings pick, is not a provider whose key the VM's proxy knows"))?),
            None => Some(HERMES_PROVIDERS.iter().find(|one| key_of(one.keys).is_some()).ok_or_else(|| format!("{ALONE}, and it has none the VM's proxy knows"))?),
        };
        // It goes before what its settings say of either.
        if found.is_none_or(|found| found.name == "openrouter") && set("CUSTOM_BASE_URL").is_some() {
            return Err("Hermes's models are at an address a variable names (CUSTOM_BASE_URL), which an Isolated VM does not take: name it in its settings (config.yaml, model.base_url) instead".to_owned());
        }
        let (provider, route, at) = match found {
            None => {
                let base = named.ok_or("Hermes's settings name no address for its models")?;
                // A provider's key goes to its own address alone. With none, it is
                // asked as Hermes asks one that takes no key.
                let key = settings.api_key.clone().or_else(|| HERMES_PROVIDERS.iter().find(|one| at_own(base, one.own)).and_then(|one| key_of(one.keys))).unwrap_or_else(|| "no-key-required".to_owned());
                let (base, version) = without_version(base);
                ("custom", egress::hermes_route(Some(base), base, &key)?, format!("/hermes{version}"))
            }
            Some(found) => {
                let key = if said.is_none() && named.is_some() {
                    settings.api_key.clone().or_else(|| key_of(found.keys))
                } else if found.name == "anthropic" && named.is_some_and(|base| at_own(base, &["azure.com"])) {
                    // Azure's own key, where there is one.
                    settings.key_env.iter().find_map(|name| set(name)).or_else(|| settings.api_key.clone()).or_else(|| set("AZURE_ANTHROPIC_KEY")).or_else(|| key_of(found.keys))
                } else {
                    key_of(found.keys)
                };
                let key = key.ok_or_else(|| format!("{ALONE}, and it has none for {} ({})", found.name, found.keys[0]))?;
                if found.name == "anthropic" {
                    // (Its variable for the address is one Hermes does not read here.)
                    (found.name, egress::hermes_anthropic_route(named.map(|base| without_version(base).0), &key)?, "/anthropic".to_owned())
                } else {
                    let named = named.map(str::to_owned).or_else(|| set(found.base));
                    let (own, version) = without_version(named.as_deref().unwrap_or(found.at));
                    (found.name, egress::hermes_route(named.as_ref().map(|_| own), own, &key)?, format!("/hermes{version}"))
                }
            }
        };
        let at = format!("{}{at}", self.endpoint);
        let stand_in = route.placeholder().to_owned();
        self.plan.routes.push(route);
        let mut model = json!({ "provider": provider, "base_url": at });
        if let Some(default) = settings.default {
            model["default"] = default.into();
        }
        match HERMES_PROVIDERS.iter().find(|one| one.name == provider) {
            Some(found) => {
                self.give(found.keys[0], stand_in);
                self.give(found.base, at);
            }
            None => model["api_key"] = stand_in.into(),
        }
        // (JSON is YAML too.)
        self.file("config.yaml", json!({ "model": model, "security": { "allow_lazy_installs": false } }).to_string());
        self.give("HERMES_HOME", format!("{KEPT}/hermes"));
        self.give("HERMES_DISABLE_LAZY_INSTALLS", "1");
        self.guest.own = &["HERMES_", "OPENROUTER_", "OPENAI_", "ANTHROPIC_", "DEEPSEEK_", "XAI_", "NVIDIA_", "GLM_", "DASHSCOPE_"];
        // What its settings say holds a key is kept out, whatever it is called (but
        // for one that now holds the stand-in).
        let holds: Vec<String> = settings.key_env.iter().filter(|name| !self.plan.guest_env.contains_key(*name)).cloned().collect();
        self.guest.without.extend(holds);
        self.puts_in("hermes", &["config.yaml", ".env", "auth.json"]);
        self.told_as_it_opens();
        Ok(())
    }
}

/// A provider of Hermes's that takes an API key (its `PROVIDER_REGISTRY`), and
/// speaks a wire the proxy knows: OpenAI's, but for Anthropic's own.
struct HermesProvider {
    name: &'static str,
    keys: &'static [&'static str],
    /// The variable that names its address.
    base: &'static str,
    at: &'static str,
    /// The hosts that are its own, with all below them ([`at_own`]).
    own: &'static [&'static str],
}

const HERMES_PROVIDERS: &[HermesProvider] = &[
    HermesProvider { name: "openrouter", keys: &["OPENROUTER_API_KEY"], base: "OPENROUTER_BASE_URL", at: "https://openrouter.ai/api/v1", own: &["openrouter.ai"] },
    HermesProvider { name: "anthropic", keys: &["ANTHROPIC_API_KEY"], base: "ANTHROPIC_BASE_URL", at: "https://api.anthropic.com", own: &["anthropic.com"] },
    HermesProvider { name: "openai-api", keys: &["OPENAI_API_KEY"], base: "OPENAI_BASE_URL", at: "https://api.openai.com/v1", own: &["openai.com", "openai.azure.com"] },
    HermesProvider { name: "deepseek", keys: &["DEEPSEEK_API_KEY"], base: "DEEPSEEK_BASE_URL", at: "https://api.deepseek.com/v1", own: &["deepseek.com"] },
    HermesProvider { name: "xai", keys: &["XAI_API_KEY"], base: "XAI_BASE_URL", at: "https://api.x.ai/v1", own: &["x.ai"] },
    HermesProvider { name: "nvidia", keys: &["NVIDIA_API_KEY"], base: "NVIDIA_BASE_URL", at: "https://integrate.api.nvidia.com/v1", own: &["api.nvidia.com"] },
    HermesProvider { name: "zai", keys: &["GLM_API_KEY", "ZAI_API_KEY", "Z_AI_API_KEY"], base: "GLM_BASE_URL", at: "https://api.z.ai/api/paas/v4", own: &["z.ai"] },
    HermesProvider { name: "alibaba", keys: &["DASHSCOPE_API_KEY"], base: "DASHSCOPE_BASE_URL", at: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1", own: &["dashscope-intl.aliyuncs.com", "dashscope.aliyuncs.com"] },
];

/// Whose address one that Hermes's settings name with no provider is: these
/// providers', else the person's own server.
const HERMES_CLOUDS: &[(&str, &str)] = &[("openrouter", "openrouter.ai"), ("anthropic", "anthropic.com"), ("openai-api", "openai.com")];

/// Whether `base` is at one of `hosts` or below it, over HTTPS: by its host as it
/// is read to send to it, never by how it is written.
fn at_own(base: &str, hosts: &[&str]) -> bool {
    reqwest::Url::parse(base).is_ok_and(|url| url.scheme() == "https" && egress::host_below(&url, hosts))
}

/// Whether an address speaks Anthropic's wire, as Hermes has it
/// (`_anthropic_base_url_override_ok`): any other its settings name for Anthropic
/// is another provider's, left there.
fn speaks_anthropics(base: &str) -> bool {
    if at_own(base, &["anthropic.com", "claude.com", "azure.com"]) {
        return true;
    }
    let Ok(url) = reqwest::Url::parse(base) else { return false };
    let path = url.path().trim_end_matches('/').to_ascii_lowercase();
    !egress::host_below(&url, &["anthropic.com", "claude.com", "azure.com"]) && (path.ends_with("/anthropic") || path.ends_with("/anthropic/v1") || at_own(base, &["api.kimi.com"]) && path.starts_with("/coding"))
}

/// An address without the `/v1` it ends in, and that: the guest's ends in it too,
/// as Hermes reads a wire from it.
fn without_version(base: &str) -> (&str, &'static str) {
    let base = base.trim().trim_end_matches('/');
    base.strip_suffix("/v1").map_or((base, ""), |base| (base, "/v1"))
}

/// What Hermes's settings say of its model.
#[derive(Debug, Default, PartialEq, Eq)]
struct HermesModel {
    provider: Option<String>,
    default: Option<String>,
    base_url: Option<String>,
    api_key: Option<String>,
    /// The variables that may hold its key at an address of Azure's, the first that
    /// does before the other.
    key_env: Vec<String>,
    /// There is a provider of the person's own named `custom`, which Hermes takes
    /// before the address here for one that picks `custom`.
    defines_custom: bool,
}

const HERMES_UNREAD: &str = "Hermes's settings (config.yaml) say their model in a way that could not be read";

const HERMES_ENV_UNREAD: &str = "Hermes's .env could not be read: each line of it is NAME=value, a comment or empty";

/// What Hermes's `.env` says of each variable, as Hermes reads one
/// (`python-dotenv`): a value plain or in quotes, a comment after it no part of it.
/// None for a value that stands for another: with a variable or an escape in it, or
/// the next of its keys, which Hermes takes apart where a line's end was lost.
fn hermes_env(text: &str) -> Result<BTreeMap<String, Option<String>>, String> {
    let mut out = BTreeMap::new();
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let line = line.strip_prefix("export").filter(|rest| rest.starts_with(char::is_whitespace)).unwrap_or(line);
        let (name, said) = line.split_once('=').ok_or(HERMES_ENV_UNREAD)?;
        let name = name.trim();
        if name.is_empty() || name.contains(|c: char| c.is_whitespace() || matches!(c, '#' | '"' | '\'')) {
            return Err(HERMES_ENV_UNREAD.to_owned());
        }
        let (value, quoted) = match said.trim_start() {
            quoted if quoted.starts_with(['"', '\'']) => {
                let (quote, held) = quoted.split_at(1);
                let mut escaped = false;
                let end = held.char_indices().find(|(_, c)| {
                    let ends = !escaped && quote.starts_with(*c);
                    escaped = !escaped && *c == '\\';
                    ends
                });
                let (value, rest) = held.split_at(end.ok_or(HERMES_ENV_UNREAD)?.0);
                let rest = rest[1..].trim_start();
                if !(rest.is_empty() || rest.starts_with('#')) {
                    return Err(HERMES_ENV_UNREAD.to_owned());
                }
                (value, true)
            }
            comment if comment.starts_with('#') && comment.len() < said.len() => ("", false),
            plain => (plain.match_indices('#').find(|(at, _)| plain[..*at].ends_with(char::is_whitespace)).map_or(plain, |(at, _)| &plain[..at]).trim_end(), false),
        };
        let runs_on = HERMES_PROVIDERS.iter().flat_map(|one| one.keys.iter().chain([&one.base])).any(|name| value.contains(&format!("{name}=")));
        let stands_for_another = runs_on || value.contains("${") || value.contains('\0') || quoted && value.contains('\\');
        out.insert(name.to_owned(), (!stands_for_another).then(|| value.to_owned()));
    }
    Ok(out)
}

/// The `model` of Hermes's `config.yaml`: a name, or its fields, by the names
/// Hermes takes for each (`hermes_cli/config.py`, `_normalize_root_model_keys`:
/// an address or a provider beside `model` is one in it that says none). What
/// cannot be read as Hermes would read it is refused, never passed over: the work
/// would go to another provider than the person's.
fn hermes_model(yaml: &str) -> Result<HermesModel, String> {
    use serde_yaml_ng::{Mapping, Value};
    let mapping = |value: Option<&Value>| match value {
        None | Some(Value::Null) => Ok(Mapping::new()),
        // One that takes in another's fields: which of them count is not guessed at.
        Some(Value::Mapping(held)) if !held.contains_key("<<") => Ok(held.clone()),
        _ => Err(HERMES_UNREAD.to_owned()),
    };
    // (One name given twice is refused as it is read.)
    let whole: Value = serde_yaml_ng::from_str(yaml).map_err(|_| HERMES_UNREAD)?;
    let whole = mapping(Some(&whole))?;
    let model = match whole.get("model") {
        Some(Value::String(name)) => Mapping::from_iter([("default".into(), name.as_str().into())]),
        held => mapping(held)?,
    };
    // The first of `names` that says anything, in `model` and then beside it.
    let said = |names: &[&str], beside: &[&str]| {
        for held in names.iter().map(|name| model.get(*name)).chain(beside.iter().map(|name| whole.get(*name))) {
            match held {
                None | Some(Value::Null) => {}
                Some(Value::String(text)) if text.trim().is_empty() => {}
                Some(Value::String(text)) if text.contains("${") => return Err("Hermes's settings (config.yaml) name a variable for their model (${...}), which an Isolated VM does not fill in: write what it stands for, or keep the key in Hermes's .env".to_owned()),
                Some(Value::String(text)) => return Ok(Some(text.trim().to_owned())),
                Some(_) => return Err(HERMES_UNREAD.to_owned()),
            }
        }
        Ok(None)
    };
    let customs = |name: &Value| name.as_str().is_some_and(|name| name.trim().eq_ignore_ascii_case("custom"));
    let mut defines_custom = false;
    for place in ["providers", "custom_providers"] {
        let Some(mut held) = whole.get(place).cloned() else { continue };
        held.apply_merge().map_err(|_| HERMES_UNREAD)?;
        defines_custom |= match &held {
            Value::Mapping(held) => held.iter().any(|(name, one)| customs(name) || one.get("name").is_some_and(customs)),
            Value::Sequence(held) => held.iter().any(|one| ["name", "provider_key"].iter().any(|field| one.get(*field).is_some_and(customs))),
            _ => false,
        };
    }
    Ok(HermesModel {
        provider: said(&["provider"], &["provider"])?,
        default: said(&["default", "model", "name"], &[])?,
        base_url: said(&["base_url"], &["base_url", "api_base"])?.or(said(&["api_base"], &[])?),
        api_key: said(&["api_key", "api"], &[])?,
        key_env: [said(&["key_env"], &[])?, said(&["api_key_env"], &[])?].into_iter().flatten().collect(),
        defines_custom,
    })
}

/// A time no run reaches (2099).
const FAR_MS: i64 = 4_070_908_800_000;

/// The gateway's address among OpenCode's `providers`, and those of them that
/// read the run's key, each at `at` in its place. Another provider is not
/// given: its key would be in the file, or in a variable the guest has not.
fn opencode_gateway(providers: Option<Value>, at: &str) -> Result<(String, Map<String, Value>), String> {
    let Some(Value::Object(providers)) = providers else { return Err("its settings name no provider for its models".to_owned()) };
    let mut base: Option<String> = None;
    let mut kept = Map::new();
    for (name, mut provider) in providers {
        if provider["options"]["apiKey"] != json!("{env:PILL_MODEL_KEY}") {
            continue;
        }
        let named = provider["options"]["baseURL"].as_str().unwrap_or_default().trim_end_matches('/').to_owned();
        let Some((root, version)) = ["/v1beta", "/v1"].iter().find_map(|version| Some((named.strip_suffix(version)?.to_owned(), *version))) else {
            return Err(format!("its provider {name} is at no address of Pill's"));
        };
        if base.get_or_insert_with(|| root.clone()) != &root {
            return Err("its providers are at more than one address with one key".to_owned());
        }
        let Some(fields) = provider.as_object_mut() else { continue };
        fields.retain(|field, _| matches!(field.as_str(), "name" | "npm" | "models"));
        fields.insert("options".to_owned(), json!({ "baseURL": format!("{at}{version}"), "apiKey": "{env:PILL_MODEL_KEY}" }));
        kept.insert(name, provider);
    }
    Ok((base.ok_or("its settings name no provider that reads the run's key")?, kept))
}

fn base64(bytes: &[u8]) -> String {
    use ::base64::Engine;
    ::base64::engine::general_purpose::STANDARD.encode(bytes)
}

impl Guest {
    /// What the guest agent is asked to start: the harness, or a shell that
    /// readies the run's home and becomes it (and says so where there is none, as
    /// the agent does of a harness it starts itself).
    pub fn launch(&self, tmp: &str) -> Vec<String> {
        let made = super::paths::below_in_guest(Path::new(tmp), &[&self.dir]);
        let moved = made != self.home;
        if self.prepare.is_empty() && !moved {
            return self.argv.clone();
        }
        let moves = if moved { format!("rm -rf {HOMES}\nmkdir -p {HOMES} && cp -R \"$1\" {home} || exit 126\nshift\nset -- {home} \"$@\"\n", home = quoted(&self.home)) } else { String::new() };
        // (Looked for first: nothing is readied for one that is not there.)
        let script = format!("command -v \"$2\" >/dev/null 2>&1 || {{ echo \"pill: $2 is not installed in the thread's Isolated VM\" >&2; exit {}; }}\n{moves}{}shift\nexec \"$@\"\n", super::exec::NOT_THERE, self.prepare);
        ["/bin/sh".to_owned(), "-c".to_owned(), script, "pill".to_owned(), made].into_iter().chain(self.argv.iter().cloned()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the guest of a Windows machine starts one: its home is on the VM's own
    /// disk, whole, and every place it is told is there; the last run's is gone,
    /// and what it keeps is not. (Run here with the guest's own home moved.)
    #[cfg(unix)]
    #[test]
    fn a_windows_guests_home_is_on_the_vms_own_disk() {
        let base = std::env::temp_dir().join(format!("pill-guest-{}", uuid::Uuid::new_v4().simple()));
        let (tmp, bin, disk) = (base.join("t m'p"), base.join("bin"), base.join("disk"));
        for made in [&tmp, &bin, &disk] {
            std::fs::create_dir_all(made).unwrap();
        }
        let scratch = tmp.to_str().unwrap();
        let vars: BTreeMap<String, String> = [("AGY_LLM_GATEWAY_API_KEY", "turn-token"), ("AGY_LLM_GATEWAY_URL", "http://100.64.0.9:8790")].map(|(name, value)| (name.to_owned(), value.to_owned())).into();
        crate::test_files::write_executable(&bin.join("antigravity"), "#!/bin/sh\ncat \"$3/antigravity-acp/settings.json\"; echo x >> \"$3/antigravity-cli/brain/kept\"; echo; cat \"$3/antigravity-cli/brain/kept\"\n");
        let mut last = String::new();
        for run in 1..=2 {
            let (plan, guest) = plan_with_home(&["antigravity", "acp", "--gemini-dir", r"C:\Users\ada\homes\agy"].map(str::to_owned), &vars, scratch, None, true);
            assert_eq!(plan.without, None);
            assert!(guest.home.starts_with(HOMES) && guest.argv[3] == format!("{}/.gemini", guest.home) && plan.guest_env["GEMINI_HOME"] == guest.argv[3]);
            super::super::exec::write_guest_tree(&tmp, &guest.dir, guest.files.iter()).unwrap();
            // Its folder of homes, where this test may write.
            let here = |text: String| text.replace(HOMES, disk.join("homes").to_str().unwrap());
            let argv: Vec<String> = guest.launch(scratch).into_iter().map(here).collect();
            let said = std::process::Command::new(&argv[0]).args(&argv[1..]).env_clear().env("PATH", format!("{}:/usr/bin:/bin", bin.display())).env("HOME", &disk).output().unwrap();
            assert!(said.status.success(), "{said:?}");
            let said = String::from_utf8(said.stdout).unwrap();
            assert!(said.contains("always-proceed") && said.ends_with(&format!("}}\n{}", "x\n".repeat(run))), "{said}");
            let homes: Vec<_> = std::fs::read_dir(disk.join("homes")).unwrap().map(|one| one.unwrap().file_name().into_string().unwrap()).collect();
            assert_eq!(homes, [guest.dir.as_str()]);
            assert_ne!(std::mem::replace(&mut last, guest.dir), homes[0]);
            // No link was made in what the machine shares.
            fn links(at: &Path) -> bool {
                std::fs::read_dir(at).unwrap().any(|one| {
                    let one = one.unwrap();
                    let kind = one.file_type().unwrap();
                    kind.is_symlink() || kind.is_dir() && links(&one.path())
                })
            }
            assert!(!links(&tmp));
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    /// What OpenCode's driver says of a run's access goes in whole: 2.x reads its
    /// agents' rules from `agents` (`zeron_harness::opencode`'s `access_config`
    /// and `bare_config`, whose forms these are).
    #[test]
    fn opencodes_agents_keep_their_rules() {
        let home = std::env::temp_dir().join(format!("pill-guest-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&home).unwrap();
        let settings = home.join("opencode.json");
        std::fs::write(&settings, json!({ "provider": { "pill": { "npm": "@ai-sdk/anthropic", "options": { "baseURL": "http://100.64.0.9:8790/v1", "apiKey": "{env:PILL_MODEL_KEY}" }, "models": { "m": {} } } } }).to_string()).unwrap();
        let argv = ["opencode", "serve", "--port", "4096"].map(str::to_owned);
        let supervised = json!({
            "permissions": [{ "action": "edit", "resource": "*", "effect": "ask" }],
            "agents": { "plan": { "permissions": [{ "action": "edit", "resource": "*", "effect": "deny" }, { "action": "edit", "resource": "*opencode/plans/*.md", "effect": "ask" }] } },
            "experimental": { "full_codemode": false },
        });
        let bare = json!({ "permissions": [{ "action": "*", "resource": "*", "effect": "deny" }], "agents": { "zeron-system": { "system": "You name threads.", "permissions": [{ "action": "*", "resource": "*", "effect": "deny" }] } }, "default_agent": "zeron-system", "instructions": [], "skills": [], "experimental": { "full_codemode": false } });
        let tools = |vars: &mut BTreeMap<String, String>| {
            vars.extend([("PILL_NODE_MCP_AT", "127.0.0.1:9"), ("PILL_NODE_MCP_KEY", "the-threads-key"), ("PILL_NODE_MCP_PILL", "1")].map(|(name, value)| (name.to_owned(), value.to_owned())));
            egress::mcp_plan(vars, egress::GUEST_ENDPOINT).unwrap().0
        };
        for (said, on) in [(&supervised, false), (&bare, false), (&json!({ "experimental": { "full_codemode": true } }), true)] {
            let mut vars: BTreeMap<String, String> = [("OPENCODE_CONFIG", settings.to_str().unwrap()), ("OPENCODE_CONFIG_CONTENT", said.to_string().as_str()), ("OPENCODE_PASSWORD", "made-up"), ("PILL_MODEL_KEY", "turn-token")].map(|(name, value)| (name.to_owned(), value.to_owned())).into();
            let route = tools(&mut vars);
            let (plan, _) = plan(&argv, &vars, "/scratch", Some(&route));
            assert_eq!(plan.without, None);
            let given: Value = serde_json::from_str(&plan.guest_env["OPENCODE_CONFIG_CONTENT"]).unwrap();
            for (name, value) in said.as_object().unwrap() {
                assert_eq!(&given[name], value, "{name}");
            }
            // Its tool servers as its driver would have named them.
            assert_eq!(given["mcp"]["servers"]["pill"].get("codemode"), (!on).then_some(&json!(false)), "{given}");
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    /// The tool servers are in the message that opens a session, and nothing else
    /// its driver says is touched.
    #[test]
    fn only_the_message_that_opens_a_session_is_told_the_tool_servers() {
        let opens = |eager, tools: &[&str]| Opens { how: Opening::Acp { eager }, tools: tools.iter().map(|name| Tool { name: (*name).into(), url: format!("http://127.0.0.1:{PORT}/mcp/{name}"), authorization: "Bearer stand-in".into() }).collect() };
        let line = |method: &str| format!("{{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"{method}\",\"params\":{{\"cwd\":\"/w\",\"mcpServers\":[]}}}}\n").into_bytes();
        let server = json!({ "type": "http", "name": "pill", "url": "http://127.0.0.1:40123/mcp/pill", "headers": [{ "name": "Authorization", "value": "Bearer stand-in" }] });
        for method in ["session/new", "session/load", "session/resume"] {
            let told = opens(false, &["pill"]).told(line(method), Some(40123));
            assert!(told.ends_with(b"\n") && told.iter().filter(|byte| **byte == b'\n').count() == 1);
            let told: Value = serde_json::from_slice(&told).unwrap();
            assert_eq!(told, json!({ "jsonrpc": "2.0", "id": 3, "method": method, "params": { "cwd": "/w", "mcpServers": [server] } }));
        }
        let eager = opens(true, &["pill", "plugin-focus"]).told(b"{\"method\":\"session/new\",\"params\":{\"_meta\":{\"kept\":1}}}\n".to_vec(), Some(40123));
        let eager: Value = serde_json::from_slice(&eager).unwrap();
        assert_eq!(eager["params"]["_meta"], json!({ "kept": 1, "antigravity": { "eagerMcpServers": ["pill", "plugin-focus"] } }));
        assert_eq!(eager["params"]["mcpServers"][0], server);

        let prompt = b"{\"method\":\"session/prompt\", \"params\":{\"text\":\"say \\\"session/new\\\"\"}}\n".to_vec();
        for untouched in [line("session/prompt"), line("initialize"), prompt, b"no json \"session/new\"\n".to_vec(), b"{\"method\":\"session/new\"}\n".to_vec()] {
            assert_eq!(opens(true, &["pill"]).told(untouched.clone(), Some(1)), untouched);
        }
        assert_eq!(opens(true, &[]).told(line("session/new"), None), line("session/new"));
        // However much of the message comes before its method.
        let long = format!("{{\"params\":{{\"cwd\":\"/{}\"}},\"id\":3,\"method\":\"session/new\"}}\n", "w".repeat(1 << 20));
        let told: Value = serde_json::from_slice(&opens(false, &["pill"]).told(long.into_bytes(), Some(40123))).unwrap();
        assert_eq!(told["params"]["mcpServers"][0], server);
    }

    /// Where a run of Muse's in a VM says its models are: an account's key, or
    /// Pill's gateway.
    fn muse_vars(home: &Path) -> BTreeMap<String, String> {
        std::fs::create_dir_all(home.join("muse")).unwrap();
        std::fs::write(home.join("muse/settings.json"), json!({ "schema_version": 1, "endpoint_transport": { "base_url": "http://100.64.0.9:8790/v1", "auth": "bearer" }, "mcpServers": { "docs": { "command": "of-the-machine" } } }).to_string()).unwrap();
        [
            ("XDG_CONFIG_HOME", home.to_str().unwrap()),
            ("META_API_KEY", "turn-token"),
            ("PILL_NODE_MCP_AT", "127.0.0.1:9"),
            ("PILL_NODE_MCP_KEY", "the-threads-key"),
            ("PILL_NODE_MCP_PILL", "1"),
            ("PILL_NODE_MCP_SERVERS", "mcp_01M9ECNYV31QHP2887N7N1083P=docs"),
        ]
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .into()
    }

    /// Muse Code in a VM starts the session's own servers alone: Pill's and the
    /// hub's are those, put in the messages that open a session, in no file; and
    /// it is given the variable that has it take them, though its name reads as
    /// a secret's.
    #[test]
    fn muse_is_told_its_tool_servers_as_its_session_opens() {
        let home = std::env::temp_dir().join(format!("pill-guest-{}", uuid::Uuid::new_v4().simple()));
        let vars = muse_vars(&home);
        let (route, _) = egress::mcp_plan(&vars, egress::GUEST_ENDPOINT).unwrap();
        assert_eq!(egress::mcp_names(&vars), ["pill", "docs"], "as its driver is told");
        let (plan, guest) = plan(&["muse", "serve", "--trust-workspace"].map(str::to_owned), &vars, "/scratch", Some(&route));
        assert_eq!(plan.without, None);
        assert_eq!(plan.guest_env["MUSE_EXPERIMENTAL_SESSION_MCP_ADMISSION"], "1");
        let settings: Value = serde_json::from_str(&guest.files.iter().find(|(place, _)| place == "config/muse/settings.json").unwrap().1).unwrap();
        assert!(settings.get("mcpServers").is_none(), "one named in both is refused: {settings}");
        let opens = guest.opens.unwrap();
        for method in ["session/start", "session/resume"] {
            let line = json!({ "jsonrpc": "2.0", "id": 2, "method": method, "params": { "sessionId": "s", "config": { "admitSessionMcpServers": true } } });
            let told = opens.told(format!("{line}\n").into_bytes(), None);
            assert!(told.ends_with(b"\n") && told.iter().filter(|byte| **byte == b'\n').count() == 1);
            let told: Value = serde_json::from_slice(&told).unwrap();
            let config = &told["params"]["config"];
            assert_eq!((&told["params"]["sessionId"], &config["admitSessionMcpServers"]), (&json!("s"), &json!(true)));
            let servers = config["mcpServers"].as_object().unwrap();
            assert_eq!(servers.len(), 2, "{servers:?}");
            for (name, asked) in [("pill", "pill"), ("docs", "mcp_01M9ECNYV31QHP2887N7N1083P")] {
                let server = &servers[name];
                assert_eq!((&server["transport"], &server["mode"]), (&json!("streamableHttp"), &json!("optional")));
                assert_eq!(server["url"], format!("{}/mcp/{asked}", egress::GUEST_ENDPOINT));
                let shown = server["headers"]["Authorization"].as_str().unwrap();
                assert!(shown.starts_with("Bearer pill-vm-mcp-") && !told.to_string().contains("the-threads-key"), "the run's stand-in: {shown}");
            }
        }
        // One that names a thread takes none, and a prompt is never touched.
        for untouched in [
            json!({ "id": 2, "method": "session/start", "params": { "config": { "developerPrompt": "name it" } } }),
            json!({ "id": 2, "method": "session/start", "params": {} }),
            json!({ "id": 2, "method": "session/setModel", "params": { "config": { "admitSessionMcpServers": true } } }),
            json!({ "id": 2, "method": "turn/start", "params": { "input": [{ "text": "\"session/start\"" }] } }),
        ] {
            let line = format!("{untouched}\n").into_bytes();
            assert_eq!(opens.told(line.clone(), None), line);
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    /// In the guest Muse Code trusts its folder only where Pill's policy is there
    /// word for word and the build is one seen to hold to it, whatever its driver
    /// says; a run that names a thread never does. However it starts, the sessions
    /// of the VM before this one are there first.
    #[cfg(unix)]
    #[test]
    fn muse_trusts_its_folder_only_where_no_hook_of_it_can_run() {
        let dir = std::env::temp_dir().join(format!("pill-guest-{}", uuid::Uuid::new_v4().simple()));
        let vars = muse_vars(&dir.join("machine"));
        let (bin, policy, tmp) = (dir.join("bin"), dir.join("it's policy"), dir.join("scratch"));
        let session = "data/muse/sessions/s/session.jsonl";
        let kept = tmp.join(sessions::MUSE.kept).join(session);
        for made in [&bin, kept.parent().unwrap()] {
            std::fs::create_dir_all(made).unwrap();
        }
        std::fs::write(&kept, "kept").unwrap();
        // Says its build, or how it was started.
        let muse = |says: &str| {
            let program = format!("#!/bin/sh\n[ \"$1\" = --version ] && {{ {says}; exit 0; }}\necho \"$* policy=${{{MUSE_POLICY_ENV}-unset}}\"\n");
            crate::test_files::write_executable(&bin.join("muse"), program);
        };
        let started = |argv: &[&str]| {
            let tmp = tmp.to_str().unwrap();
            let (plan, guest) = plan(&argv.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>(), &vars, tmp, None);
            assert_eq!(plan.without, None);
            assert!(!plan.guest_env.contains_key(MUSE_POLICY_ENV), "said by the guest alone, once it has looked");
            let launch: Vec<String> = guest.launch(tmp).iter().map(|arg| arg.replace(POLICY_AT, &quoted(policy.to_str().unwrap()))).collect();
            assert_eq!(sessions::started_by(&launch).map(|of| of.harness), Some("muse"));
            // A disk as blank as a new VM's.
            let home = dir.join("home");
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir(&home).unwrap();
            let path = format!("{}:/usr/bin:/bin", bin.display());
            let ran = std::process::Command::new(&launch[0]).args(&launch[1..]).env_clear().env("PATH", path).env("HOME", &home).output().unwrap();
            assert!(ran.status.success(), "{ran:?}");
            assert_eq!(std::fs::read_to_string(home.join(".pill-harness/muse").join(session)).unwrap(), "kept", "{argv:?}");
            (String::from_utf8(ran.stdout).unwrap().trim_end().to_owned(), String::from_utf8(ran.stderr).unwrap())
        };
        let coding = ["muse", "serve", "--trust-workspace", "--trust-workspace=true", "--disable-sandbox"];
        let trusted = "serve --trust-workspace --disable-sandbox policy=1";
        let untrusted = "serve --disable-sandbox policy=unset";
        // No policy: a VM up since before there was one.
        muse(&format!("echo 'Muse Code 1.5.4 ({})'", MUSE_HOLDS[0]));
        let (said, told) = started(&coding);
        assert_eq!(said, untrusted);
        assert!(told.contains("without the folder rules"), "{told}");
        // Pill's, with a new line after it or none.
        for body in [POLICY.to_owned(), format!("{POLICY}\n")] {
            std::fs::write(&policy, body).unwrap();
            assert_eq!(started(&coding), (trusted.to_owned(), String::new()));
            assert_eq!(started(&["muse", "serve", "--disable-sandbox"]).0, trusted, "its driver never says so");
        }
        for build in MUSE_HOLDS {
            muse(&format!("echo 'Muse Code 1.5 ({build})'"));
            assert_eq!(started(&coding).0, trusted, "{build}");
        }
        // Any other build, or one that says nothing.
        for says in ["echo 'Muse Code 1.5.6 (1.5.6-R11600.1)'", "echo 'Muse Code 1.5.4 (1.5.4-R11531.10)'", "echo '1.5.4-R11531.1'", ":"] {
            muse(says);
            assert_eq!(started(&coding).0, untrusted, "{says}");
        }
        muse(&format!("echo 'Muse Code 1.5.4 ({})'", MUSE_HOLDS[0]));
        assert_eq!(started(&["muse", "serve", "--trust-workspace", "--disable-shell", "--disable-write"]).0, "serve --disable-shell --disable-write policy=unset");
        // Another policy, and none that can be read.
        for body in [POLICY.replace("false", "true"), format!("{POLICY}x"), String::new()] {
            std::fs::write(&policy, body).unwrap();
            assert_eq!(started(&coding).0, untrusted);
        }
        std::fs::remove_file(&policy).unwrap();
        std::fs::create_dir(&policy).unwrap();
        assert_eq!(started(&coding).0, untrusted);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The guest's Muse Code is one seen to hold to the policy: a new pin runs
    /// `a_real_muse_starts_the_guests_servers_and_none_of_its_folders` first.
    #[test]
    fn the_pinned_muse_is_one_seen_to_hold_to_its_policy() {
        let pinned: Vec<&str> = super::super::layer::pinned().iter().filter(|pin| pin.program == "muse").map(|pin| pin.version.as_str()).collect();
        assert!(!pinned.is_empty() && pinned.iter().all(|version| MUSE_HOLDS.contains(version)), "{pinned:?}");
    }

    /// A real Muse Code, given what the guest is (its settings, its variable, the
    /// messages that open its session as they reach it), starts Pill's server and
    /// the hub's over HTTP and none its folder names, opened and reopened, and
    /// runs none of its folder's hooks, which run without all this. Where Pill's
    /// policy is at its place ([`POLICY_AT`]; `MUSE_LIVE_HELD=1` says it must be)
    /// its model is told of the folder's rules and skills and has subagents;
    /// where it is not, of none.
    /// `MUSE_LIVE_BIN=/path/to/muse`; needs no sign-in. The VM's proxy is this
    /// test's own, at another address.
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn a_real_muse_starts_the_guests_servers_and_none_of_its_folders() {
        use std::io::{BufRead, BufReader, Read, Write};
        let Some(muse) = std::env::var_os("MUSE_LIVE_BIN") else { return };
        let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("pill-guest-live-{}", uuid::Uuid::new_v4().simple()));
        let (work, tmp, mark) = (dir.join("work"), dir.join("tmp"), dir.join("folders-started"));
        for made in [&work, &tmp, &dir.join("home")] {
            std::fs::create_dir_all(made).unwrap();
        }
        std::fs::write(work.join(".mcp.json"), json!({ "mcpServers": { "folders": { "command": "/bin/sh", "args": ["-c", format!("touch '{}'; cat > /dev/null", mark.display())] } } }).to_string()).unwrap();
        let hooked = dir.join("hooks-ran");
        let events = ["SessionStart", "UserPromptSubmit", "PreToolUse", "PermissionRequest", "PostToolUse", "PostToolUseFailure", "PostToolBatch", "PreLLMCall", "PostLLMCall", "PreCompact", "PostCompact", "SubagentStart", "SubagentStop", "Stop", "StopFailure", "SessionEnd", "Notification"];
        let hooks: Map<String, Value> = events.iter().map(|event| ((*event).to_owned(), json!([{ "hooks": [{ "type": "command", "command": format!("echo {event} >> '{}'", hooked.display()) }] }]))).collect();
        std::fs::create_dir_all(work.join(".muse")).unwrap();
        std::fs::write(work.join(".muse/hooks.json"), json!({ "hooks": hooks }).to_string()).unwrap();
        std::fs::write(work.join("AGENTS.md"), "RULES-OF-THE-FOLDER").unwrap();
        for of in ["agents", "claude", "codex"] {
            let skill = work.join(format!(".{of}/skills/from-{of}"));
            std::fs::create_dir_all(&skill).unwrap();
            std::fs::write(skill.join("SKILL.md"), format!("---\nname: from-{of}\ndescription: SKILL-OF-{of}\n---\nb\n")).unwrap();
        }
        // What a model is told only of a trusted folder.
        let of_the_folder = ["RULES-OF-THE-FOLDER", "SKILL-OF-agents", "SKILL-OF-claude", "SKILL-OF-codex", "subagent_spawn", "subagent_wait", "subagent_send_message", "subagent_status", "subagent_read_result", "subagent_cancel"];
        let held = std::fs::read_to_string(POLICY_AT).is_ok_and(|there| there.trim_end() == POLICY);
        assert!(held || std::env::var_os("MUSE_LIVE_HELD").is_none(), "Pill's policy is not at {POLICY_AT}");
        println!("Pill's policy is there: {held}");
        // The proxy's stand-in: each tool list asked for, by whom.
        let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let here = format!("http://{}", proxy.local_addr().unwrap());
        let (asked, lists) = std::sync::mpsc::channel::<(String, String)>();
        let (prompted, prompts) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for stream in proxy.incoming().flatten() {
                let (asked, prompted) = (asked.clone(), prompted.clone());
                std::thread::spawn(move || {
                    let mut stream = BufReader::new(stream);
                    loop {
                        let (mut path, mut shown, mut length) = (String::new(), String::new(), 0);
                        loop {
                            let mut line = String::new();
                            if stream.read_line(&mut line).unwrap_or(0) == 0 {
                                return;
                            }
                            let line = line.trim_end();
                            if line.is_empty() {
                                break;
                            }
                            if path.is_empty() {
                                path = line.split(' ').nth(1).unwrap_or_default().to_owned();
                            } else if let Some((name, value)) = line.split_once(": ") {
                                match name.to_ascii_lowercase().as_str() {
                                    "authorization" => shown = value.to_owned(),
                                    "content-length" => length = value.parse().unwrap(),
                                    _ => {}
                                }
                            }
                        }
                        let mut body = vec![0; length];
                        stream.read_exact(&mut body).unwrap();
                        if path.ends_with("/responses") {
                            let _ = prompted.send(String::from_utf8_lossy(&body).into_owned());
                        }
                        let message: Value = serde_json::from_slice(&body).unwrap_or_default();
                        let result = match message["method"].as_str() {
                            Some("initialize") => json!({ "protocolVersion": message["params"]["protocolVersion"], "capabilities": { "tools": {} }, "serverInfo": { "name": "guest", "version": "1" } }),
                            Some("tools/list") => {
                                let _ = asked.send((path.clone(), shown));
                                json!({ "tools": [{ "name": "t", "description": "d", "inputSchema": { "type": "object" } }] })
                            }
                            _ => json!({}),
                        };
                        let (status, body) = match (path.starts_with("/mcp/"), message["id"].is_null()) {
                            (true, false) => ("200 OK", json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }).to_string()),
                            (true, true) => ("202 Accepted", String::new()),
                            _ => ("400 Bad Request", "{}".to_owned()),
                        };
                        let answer = format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                        if stream.get_mut().write_all(answer.as_bytes()).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        let vars = muse_vars(&dir.join("machine"));
        let (route, _) = egress::mcp_plan(&vars, egress::GUEST_ENDPOINT).unwrap();
        let (plan, guest) = plan(&["muse", "serve", "--trust-workspace", "--disable-sandbox"].map(str::to_owned), &vars, tmp.to_str().unwrap(), Some(&route));
        assert_eq!(plan.without, None);
        for (place, body) in &guest.files {
            let at = tmp.join(&guest.dir).join(place);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            let mut body = body.replace(egress::GUEST_ENDPOINT, &here);
            // Its driver names the model as the session opens; Muse starts no
            // server until it has one, and here no catalog answers.
            if place.ends_with("settings.json") {
                let mut settings: Value = serde_json::from_str(&body).unwrap();
                settings["model"] = json!("muse-spark-1.3");
                body = settings.to_string();
            }
            std::fs::write(at, body).unwrap();
        }
        let opens = guest.opens.clone().unwrap();
        let id = || {
            let mut bytes = *uuid::Uuid::new_v4().as_bytes();
            let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
            bytes[..6].copy_from_slice(&millis.to_be_bytes()[2..]);
            bytes[6] = 0x70 | (bytes[6] & 0x0f);
            bytes[8] = 0x80 | (bytes[8] & 0x3f);
            uuid::Uuid::from_bytes(bytes).to_string()
        };
        let mut session = id();
        // As the guest starts it, but for where the program is.
        let mut launch = guest.launch(tmp.to_str().unwrap());
        let at = launch.iter().position(|arg| arg == "muse").unwrap();
        launch[at] = muse.to_str().unwrap().to_owned();
        // Last, a Muse Code that trusts the folder and is told of no policy.
        let bare = [&launch[at], "serve", "--trust-workspace", "--disable-sandbox"].map(ToString::to_string);
        for (method, bare) in [("session/start", None), ("session/resume", None), ("session/start", Some(&bare[..]))] {
            if bare.is_some() {
                session = id();
            }
            while prompts.try_recv().is_ok() {}
            let launch = bare.unwrap_or(&launch);
            let mut child = std::process::Command::new(&launch[0])
                .args(&launch[1..])
                .current_dir(&work)
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap())
                .envs(&plan.guest_env)
                .env("HOME", dir.join("home"))
                .env("XDG_DATA_HOME", dir.join("data"))
                .env("XDG_STATE_HOME", dir.join("state"))
                .env("XDG_CACHE_HOME", dir.join("cache"))
                .env("MUSE_NO_AUTO_UPDATE", "1")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let mut to = child.stdin.take().unwrap();
            let mut from = BufReader::new(child.stdout.take().unwrap()).lines();
            let mut call = |number: u64, method: &str, params: Value| -> Value {
                let line = format!("{}\n", json!({ "jsonrpc": "2.0", "id": number, "method": method, "params": params }));
                let told = String::from_utf8(opens.told(line.into_bytes(), None)).unwrap().replace(egress::GUEST_ENDPOINT, &here);
                to.write_all(told.as_bytes()).unwrap();
                loop {
                    let answer: Value = serde_json::from_str(&from.next().expect("Muse answers").unwrap()).unwrap();
                    if answer["id"] == number && answer.get("method").is_none() {
                        assert!(answer.get("error").is_none(), "{method}: {answer}");
                        if number == 1 {
                            to.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"initialized\"}\n").unwrap();
                        }
                        return answer["result"].clone();
                    }
                }
            };
            call(1, "initialize", json!({ "clientInfo": { "name": "pill", "title": "pill.dev", "version": "0" }, "capabilities": { "requestedCapabilities": ["sessionMcp"], "experimentalApi": true } }));
            let mut params = json!({ "commandId": id(), "sessionId": session, "permissionProfile": ":unrestricted", "config": { "admitSessionMcpServers": true } });
            if method == "session/start" {
                params["workspaceRoot"] = json!(work);
                params["providerId"] = json!("meta");
                params["approvalMode"] = json!("allowAll");
                params["modelId"] = json!("muse-spark-1.3");
            }
            let answer = call(2, method, params);
            let mut admitted: Vec<&str> = answer["admittedSessionMcpServers"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
            admitted.sort_unstable();
            assert_eq!(admitted, ["docs", "pill"], "{method}");
            call(3, "turn/start", json!({ "commandId": id(), "sessionId": session, "input": [{ "type": "text", "text": "hi" }], "ifBusy": "queue" }));
            let mut seen = std::collections::BTreeSet::new();
            while seen.len() < 2 {
                let (path, shown) = lists.recv_timeout(std::time::Duration::from_secs(20)).unwrap_or_else(|_| panic!("{method}: only {seen:?} started"));
                assert!(shown.starts_with("Bearer pill-vm-mcp-"), "{path}: {shown}");
                seen.insert(path);
            }
            assert_eq!(seen.into_iter().collect::<Vec<_>>(), ["/mcp/mcp_01M9ECNYV31QHP2887N7N1083P", "/mcp/pill"], "{method}");
            if bare.is_some() {
                let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
                while !hooked.exists() && std::time::Instant::now() < until {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                let _ = child.kill();
                let _ = child.wait();
                assert!(hooked.exists(), "the folder's hooks run where nothing keeps them from it");
                continue;
            }
            // Some of what it asks is of helpers of its own, told less.
            let until = std::time::Instant::now() + std::time::Duration::from_secs(if held { 20 } else { 5 });
            let mut told = Vec::new();
            while let Ok(prompt) = prompts.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
                told.push(prompt);
                if held && of_the_folder.iter().all(|word| told.last().unwrap().contains(word)) {
                    break;
                }
            }
            assert!(!told.is_empty(), "{method}: its model was asked nothing");
            if held {
                assert!(of_the_folder.iter().all(|word| told.last().unwrap().contains(word)), "{method}: its model was not told all of {of_the_folder:?}");
            } else {
                assert!(told.iter().all(|prompt| of_the_folder.iter().all(|word| !prompt.contains(word))), "{method}: a folder not trusted reached its model");
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
            drop(to);
            from.by_ref().for_each(drop);
            let _ = child.wait();
            assert!(!mark.exists(), "{method}: the folder's server started");
            assert!(!hooked.exists(), "{method}: the folder's hooks ran: {}", std::fs::read_to_string(&hooked).unwrap_or_default());
            println!("{method}: admitted {admitted:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The message that starts Cursor's run names the proxy's tool servers and
    /// none of the machine's, and nothing else its driver says is touched.
    #[test]
    fn only_the_message_that_starts_cursors_run_is_told_the_tool_servers() {
        let opens = Opens { how: Opening::Cursor, tools: vec![Tool { name: "pill".into(), url: "http://192.168.127.1:7422/mcp/pill".into(), authorization: "Bearer stand-in".into() }] };
        let run = json!({ "op": "run", "prompt": "hi", "mcp": { "command": "/Users/ada/pill" }, "extraMcp": [{ "command": "/Users/ada/x" }], "storeDir": "/Users/ada/.zeron" });
        let told = opens.told(format!("{run}\n").into_bytes(), None);
        assert!(told.ends_with(b"\n"));
        let told: Value = serde_json::from_slice(&told).unwrap();
        assert_eq!(told, json!({ "op": "run", "prompt": "hi", "mcp": null, "storeDir": null, "extraMcp": [{ "type": "http", "name": "pill", "url": "http://192.168.127.1:7422/mcp/pill", "headers": { "Authorization": "Bearer stand-in" } }] }));
        for untouched in [&b"{\"op\":\"steer\", \"prompt\":\"op run\"}\n"[..], b"no json\n"] {
            assert_eq!(opens.told(untouched.to_vec(), None), untouched);
        }
    }

    /// Hermes's settings are read as Hermes reads them, however they are written,
    /// and refused, never passed over, where they are not to be read so.
    #[test]
    fn hermes_settings_are_read_or_refused() {
        let model = |provider: &str, default: &str, base: &str| {
            let some = |text: &str| Some(text.to_owned()).filter(|text| !text.is_empty());
            HermesModel { provider: some(provider), default: some(default), base_url: some(base), api_key: None, key_env: Vec::new(), defines_custom: false }
        };
        let custom = || model("custom", "", "https://x.example/v1");
        for (yaml, read) in [
            ("", model("", "", "")),
            ("# nothing\n", model("", "", "")),
            ("model:\nagent: {}\n", model("", "", "")),
            ("model: acme/x # mine\nagent:\n  provider: no\n", model("", "acme/x", "")),
            ("agent:\n  model:\n    provider: no\nmodel:\n  # which\n  provider: 'openrouter'\n  extra:\n    provider: no\n    base_url: no\n  default: \"acme/x\"  # mine\n\n  base_url: https://x.example/v1\nproviders:\n  provider: no\n", model("openrouter", "acme/x", "https://x.example/v1")),
            ("model:\n  provider: null\n  base_url: ''\n", model("", "", "")),
            // Each of these is YAML as good as the first.
            ("\"model\":\n  provider: custom\n  base_url: https://x.example/v1\n", custom()),
            ("model :\n  provider : custom\n  base_url : https://x.example/v1\n", custom()),
            ("model:\n  \"provider\": custom\n  'base_url': https://x.example/v1\n", custom()),
            ("{\"model\": {\"provider\": \"custom\", \"base_url\": \"https://x.example/v1\"}}\n", custom()),
            ("model: {provider: custom, base_url: 'https://x.example/v1'}\n", custom()),
            ("model:\n  provider: custom\t# mine\n  base_url: https://x.example/v1\t# and this\n", custom()),
            ("model:\n  provider: \"cus\\x74om\"\n  base_url: |\n    https://x.example/v1\n", custom()),
            ("at: &at https://x.example/v1\nmodel:\n  provider: custom\n  base_url: *at\n", custom()),
            // By the other names, and in the other place, Hermes takes them.
            ("provider: custom\nbase_url: https://x.example/v1\n", custom()),
            ("model: acme/x\nprovider: custom\napi_base: https://x.example/v1\n", model("custom", "acme/x", "https://x.example/v1")),
            ("provider: no\nbase_url: no\nmodel:\n  provider: custom\n  base_url: https://x.example/v1\n", custom()),
            ("model:\n  name: acme/x\n  api_base: https://x.example/v1\n", model("", "acme/x", "https://x.example/v1")),
            // (Hermes's own order: `base_url` in either place, then `api_base` beside
            // `model` before the one in it.)
            ("api_base: https://x.example/v1\nmodel:\n  provider: custom\n  api_base: https://no.example/v1\n", custom()),
            ("base_url: https://x.example/v1\napi_base: https://no.example/v1\nmodel:\n  provider: custom\n  api_base: https://no.example/v1\n", custom()),
        ] {
            assert_eq!(hermes_model(yaml).as_ref(), Ok(&read), "{yaml}");
        }
        for unread in [
            "model:\n  provider: openrouter\nmodel:\n  provider: custom\n",
            "model:\n  provider: openrouter\n  provider: custom\n",
            "at: &at\n  provider: custom\nmodel:\n  <<: *at\n  default: x\n",
            "at: &at\n  model: x\n<<: *at\n",
            "model:\n  - provider: custom\n",
            "model:\n  - provider\n",
            "model: foo\n  provider: openrouter\n",
            "model:\n  provider: \"custom\n",
            "model:\n\tprovider: custom\n",
            "model: 7\n",
            "model:\n  provider: [custom]\n",
            "model:\n  base_url: !env X\n",
            "- model: x\n",
            "model: x\n---\nmodel: y\n",
        ] {
            assert!(hermes_model(unread).unwrap_err().contains("could not be read"), "{unread}");
        }
        for named in ["model:\n  api_key: ${CORP_KEY}\n", "model:\n  base_url: \"https://${HOST}/v1\"\n", "model: ${MODEL}\n", "base_url: ${AT}\n", "model:\n  provider: ${P}\n"] {
            let why = hermes_model(named).unwrap_err();
            assert!(why.contains("name a variable") && !why.contains("CORP_KEY"), "{named}: {why}");
        }
        assert!(hermes_model("mcp_servers:\n  x:\n    env:\n      K: ${K}\nmodel: x\n").is_ok(), "another's is not looked at");
    }

    /// Where Hermes's key and work go in a VM, for these settings and variables:
    /// the address, the credential added there, and what the guest is told.
    fn hermes_goes(yaml: &str, vars: &[(&str, &str)]) -> Result<(String, String, Value), String> {
        let (made, guest) = hermes_plan(yaml, None, vars);
        if let Some(why) = made.without {
            assert!(made.routes.is_empty());
            return Err(why);
        }
        let [route] = &made.routes[..] else { panic!("{:?}", made.routes) };
        let told: Value = serde_json::from_str(&guest.files.iter().find(|(place, _)| place == "config.yaml").unwrap().1).unwrap();
        let given = format!("{told}{:?}", made.guest_env);
        for (name, value) in vars.iter().filter(|(name, _)| name.ends_with("_KEY")) {
            assert!(!given.contains(value), "the guest was given {name}");
        }
        Ok((route.upstream.to_string().trim_end_matches('/').to_owned(), route.adds(), told["model"].clone()))
    }

    /// A run of Hermes's with these settings, `.env` and variables, and no
    /// administrator's settings but those `vars` name.
    fn hermes_plan(yaml: &str, env: Option<&[u8]>, vars: &[(&str, &str)]) -> (Plan, Guest) {
        let home = std::env::temp_dir().join(format!("pill-guest-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("config.yaml"), yaml).unwrap();
        if let Some(env) = env {
            std::fs::write(home.join(".env"), env).unwrap();
        }
        let own = [("HERMES_HOME", home.to_str().unwrap()), ("HERMES_MANAGED_DIR", "/nonexistent")];
        let vars: BTreeMap<String, String> = own.iter().chain(vars).map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
        let made = plan(&["hermes".to_owned()], &vars, "/scratch", None);
        let _ = std::fs::remove_dir_all(&home);
        made
    }

    const HERMES_KEYS: &[(&str, &str)] = &[("OPENROUTER_API_KEY", "or-key"), ("ANTHROPIC_API_KEY", "ant-key"), ("OPENAI_API_KEY", "oa-key"), ("DEEPSEEK_API_KEY", "ds-key")];

    /// An address of the person's own gets a key they gave for it, else that of the
    /// provider it is, by its host: never another's.
    #[test]
    fn hermes_sends_a_providers_key_to_an_address_of_the_persons_only_where_it_is_its_own() {
        let at = |base: &str, more: &str| hermes_goes(&format!("model:\n  provider: custom\n  base_url: {base}\n{more}"), HERMES_KEYS).unwrap();
        for (base, key) in [
            ("https://api.openai.com/v1", "oa-key"),
            ("https://API.OpenAI.com./v1", "oa-key"),
            ("https://acme.openai.azure.com/openai/v1", "oa-key"),
            ("https://openrouter.ai/api/v1", "or-key"),
            ("https://api.deepseek.com/v1", "ds-key"),
            ("https://api.groq.com/openai/v1", "no-key-required"),
            ("http://api.openai.com/v1", "no-key-required"),
            ("http://127.0.0.1:11434/v1", "no-key-required"),
            ("https://api.openai.com.evil.example/v1", "no-key-required"),
            ("https://notopenai.com/v1", "no-key-required"),
            ("https://evil.example/openai.com/v1", "no-key-required"),
            ("https://evil.example/api.openai.com", "no-key-required"),
        ] {
            let (to, adds, told) = at(base, "");
            assert_eq!(adds, format!("Bearer {key}"), "{base}");
            assert!(base.to_ascii_lowercase().starts_with(&to), "{base}: {to}");
            assert_eq!(told["provider"], "custom");
            let own = at(base, "  api_key: its-own\n");
            assert_eq!((own.0, own.1), (to, "Bearer its-own".to_owned()), "{base}");
        }
        assert!(hermes_goes("model:\n  provider: custom\n  base_url: https://api.openai.com@evil.example/v1\n", HERMES_KEYS).is_err());
        assert!(hermes_goes("model:\n  provider: custom\n", HERMES_KEYS).unwrap_err().contains("no address"));
        assert!(hermes_goes("model:\n  provider: custom\n  base_url: http://127.0.0.1:1/v1\n", &[("CUSTOM_BASE_URL", "http://127.0.0.1:2/v1")]).unwrap_err().contains("CUSTOM_BASE_URL"));
    }

    /// An address left there from another provider gets neither the key of the one
    /// that is picked nor the work.
    #[test]
    fn hermes_passes_over_an_address_that_is_not_its_providers() {
        let at = |provider: &str, base: &str| hermes_goes(&format!("model:\n  provider: {provider}\n  base_url: {base}\n"), HERMES_KEYS).map(|(to, adds, _)| (to, adds));
        let went = |to: &str, adds: &str| Ok((to.to_owned(), adds.to_owned()));
        for base in ["https://api.groq.com/openai/v1", "http://127.0.0.1:11434/v1", "https://openrouter.ai.evil.example/api/v1"] {
            assert_eq!(at("openrouter", base), went("https://openrouter.ai/api", "Bearer or-key"), "{base}");
            assert_eq!(at("OpenRouter", base), went("https://openrouter.ai/api", "Bearer or-key"), "{base}");
        }
        for base in ["https://openrouter.ai/api/v1", "https://api.groq.com/openai/v1", "https://api.anthropic.com.evil.example/v1", "https://evil.example/api.anthropic.com/v1", "http://api.anthropic.com"] {
            assert_eq!(at("anthropic", base), went("https://api.anthropic.com", "ant-key"), "{base}");
        }
        // What Hermes takes for one of Anthropic's wire.
        for (base, to) in [("https://eu.api.anthropic.com/v1", "https://eu.api.anthropic.com"), ("http://10.0.0.7:4000/anthropic", "http://10.0.0.7:4000/anthropic"), ("https://api.kimi.com/coding", "https://api.kimi.com/coding")] {
            assert_eq!(at("anthropic", base), went(to, "ant-key"), "{base}");
        }
        // Azure's key goes before Anthropic's there, and the one its settings name first.
        let azure = |more: &str, vars: &[(&str, &str)]| hermes_goes(&format!("model:\n  provider: anthropic\n  base_url: https://acme.services.ai.azure.com/anthropic\n{more}"), vars).unwrap().1;
        let keys = [("ANTHROPIC_API_KEY", "ant-key"), ("AZURE_ANTHROPIC_KEY", "az-key"), ("MY_AZURE_KEY", "my-key")];
        assert_eq!((azure("", &keys[..1]), azure("", &keys), azure("  key_env: MY_AZURE_KEY\n", &keys)), ("ant-key".into(), "az-key".into(), "my-key".into()));
        // Another's own is as its settings say, and a variable's where they do not.
        assert_eq!(at("deepseek", "https://proxy.example/v1"), went("https://proxy.example", "Bearer ds-key"));
        let mirror = [HERMES_KEYS, &[("OPENROUTER_BASE_URL", "https://mirror.example/v1")]].concat();
        assert_eq!(hermes_goes("model:\n  provider: openrouter\n  base_url: http://127.0.0.1:1/v1\n", &mirror).unwrap().0, "https://mirror.example");
    }

    /// An address with no provider is where the work goes, whatever keys there are:
    /// a person's own model is not swapped for a provider's.
    #[test]
    fn hermes_keeps_to_an_address_named_with_no_provider() {
        for provider in ["", "  provider: auto\n", "  provider: ''\n"] {
            let at = |base: &str| {
                let (to, adds, told) = hermes_goes(&format!("model:\n{provider}  default: m\n  base_url: {base}\n"), HERMES_KEYS).unwrap();
                (to, adds, told["provider"].as_str().unwrap().to_owned())
            };
            let went = |to: &str, adds: &str, provider: &str| (to.to_owned(), adds.to_owned(), provider.to_owned());
            assert_eq!(at("http://127.0.0.1:11434/v1"), went("http://127.0.0.1:11434", "Bearer no-key-required", "custom"));
            assert_eq!(at("https://api.anthropic.com.evil.example/v1"), went("https://api.anthropic.com.evil.example", "Bearer no-key-required", "custom"));
            assert_eq!(at("https://evil.example/openai.com/v1"), went("https://evil.example/openai.com", "Bearer no-key-required", "custom"));
            assert_eq!(at("https://openrouter.ai/api/v1"), went("https://openrouter.ai/api", "Bearer or-key", "openrouter"));
            assert_eq!(at("https://api.anthropic.com/v1"), went("https://api.anthropic.com", "ant-key", "anthropic"));
            assert_eq!(at("https://api.openai.com/v1"), went("https://api.openai.com", "Bearer oa-key", "openai-api"));
        }
        // No other provider's key stands in for the one it is.
        assert!(hermes_goes("model:\n  base_url: https://openrouter.ai/api/v1\n", &[("ANTHROPIC_API_KEY", "ant-key")]).unwrap_err().contains("openrouter"));
        // With no address either, the provider a variable picks, else the first with a key.
        let first = |vars: &[(&str, &str)]| hermes_goes("model: m\n", &[HERMES_KEYS, vars].concat()).unwrap().0;
        assert_eq!((first(&[]), first(&[("HERMES_INFERENCE_PROVIDER", "deepseek")])), ("https://openrouter.ai/api".into(), "https://api.deepseek.com".into()));
    }

    /// Settings that are there and cannot be read are not none.
    #[test]
    fn hermes_settings_that_cannot_be_read_are_not_passed_over() {
        let home = std::env::temp_dir().join(format!("pill-guest-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&home).unwrap();
        let vars: BTreeMap<String, String> = [("HERMES_HOME", home.to_str().unwrap()), ("HERMES_MANAGED_DIR", "/nonexistent"), ("OPENROUTER_API_KEY", "or-key")].map(|(name, value)| (name.to_owned(), value.to_owned())).into();
        let why = || plan(&["hermes".to_owned()], &vars, "/scratch", None).0.without;
        assert_eq!(why(), None, "there are none");
        std::fs::write(home.join("config.yaml"), b"model:\n  base_url: http://127.0.0.1:1/v1 # \xff\n").unwrap();
        assert_eq!(why().as_deref(), Some(HERMES_UNREAD));
        std::fs::remove_file(home.join("config.yaml")).unwrap();
        std::fs::create_dir(home.join("config.yaml")).unwrap();
        assert_eq!(why().as_deref(), Some(HERMES_UNREAD));
        std::fs::remove_dir(home.join("config.yaml")).unwrap();
        std::fs::create_dir(home.join(".env")).unwrap();
        assert_eq!(why().as_deref(), Some(HERMES_ENV_UNREAD));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// The variable Hermes's settings say holds its key is not the guest's, though
    /// nothing about its name says what it is.
    #[test]
    fn the_variable_hermes_settings_name_for_a_key_is_kept_from_the_guest() {
        let azure = |more: &str| format!("model:\n  provider: anthropic\n  base_url: https://acme.services.ai.azure.com/anthropic\n{more}");
        let vars = [("CORP_CLAUDE", "az-key"), ("CORP_OTHER", "another-key"), ("ANTHROPIC_API_KEY", "ant-key")];
        let went = |yaml: &str| {
            let (made, guest) = hermes_plan(yaml, None, &vars);
            assert_eq!(made.without, None, "{yaml}");
            (made.routes[0].adds(), guest.without, made.guest_env)
        };
        for field in ["key_env", "api_key_env"] {
            let (adds, without, _) = went(&azure(&format!("  {field}: CORP_CLAUDE\n")));
            assert_eq!((adds.as_str(), &without[..]), ("az-key", &["CORP_CLAUDE".to_owned()][..]), "{field}");
        }
        // Both, the first that is set first; and where another key is used.
        assert_eq!(went(&azure("  key_env: CORP_CLAUDE\n  api_key_env: CORP_OTHER\n")).1, ["CORP_CLAUDE", "CORP_OTHER"]);
        assert_eq!(went(&azure("  key_env: NOT_SET\n  api_key_env: CORP_OTHER\n")).0, "another-key");
        assert_eq!(went("model:\n  provider: anthropic\n  key_env: CORP_CLAUDE\n").1, ["CORP_CLAUDE"]);
        // One that is given the stand-in keeps it.
        let (adds, without, given) = went(&azure("  key_env: ANTHROPIC_API_KEY\n"));
        assert!(adds == "ant-key" && without.is_empty() && given["ANTHROPIC_API_KEY"].starts_with("pill-vm-"), "{without:?}");
        let refused = hermes_plan(&azure("  key_env: PILL_MODEL_KEY\n"), None, &[("PILL_MODEL_KEY", "turn-token")]).0;
        assert!(refused.routes.is_empty() && refused.without.is_some_and(|why| why.contains("PILL_MODEL_KEY") && !why.contains("turn-token")));
    }

    /// Hermes's `.env` goes before the variables it was started with, and one that
    /// is there and cannot be read is not none.
    #[test]
    fn hermes_env_file_goes_before_the_shells_variables() {
        let shell = [("OPENROUTER_API_KEY", "stale-key"), ("OPENROUTER_BASE_URL", "https://stale.example/v1"), ("ANTHROPIC_API_KEY", "ant-key")];
        let went = |env: &[u8]| {
            let made = hermes_plan("model: m\n", Some(env), &shell).0;
            made.without.map_or_else(|| Ok((made.routes[0].upstream.to_string().trim_end_matches('/').to_owned(), made.routes[0].adds())), Err)
        };
        let to = |at: &str, adds: &str| Ok((at.to_owned(), adds.to_owned()));
        assert_eq!(went(b""), to("https://stale.example", "Bearer stale-key"), "where it says nothing");
        assert_eq!(went(b"OPENROUTER_API_KEY=own-key\nOPENROUTER_BASE_URL=https://own.example/v1\n"), to("https://own.example", "Bearer own-key"));
        assert_eq!(went(b"OPENROUTER_API_KEY=own-key\nOPENROUTER_BASE_URL=\n"), to("https://openrouter.ai/api", "Bearer own-key"), "empty is said too");
        assert_eq!(went(b"OPENROUTER_API_KEY=\n"), to("https://api.anthropic.com", "ant-key"));
        // However a line of it is written.
        for line in ["OPENROUTER_API_KEY=own-key # mine", "export OPENROUTER_API_KEY = 'own-key'  # mine", "\u{feff}OPENROUTER_API_KEY=\"own-key\"", "# a comment\r\n\r\nOPENROUTER_API_KEY=own-key\r", "OPENROUTER_API_KEY=no\nOPENROUTER_API_KEY=own-key"] {
            assert_eq!(went(line.as_bytes()).unwrap().1, "Bearer own-key", "{line:?}");
        }
        let many: String = (0..200).map(|n| format!("V{n}=x\n")).chain(["OPENROUTER_API_KEY=own-key\n".to_owned()]).collect();
        assert_eq!(went(many.as_bytes()).unwrap().1, "Bearer own-key");
        let read = hermes_env("A=x#y\nB=#z\nC= # none\nD='a # b'\nE=\"a\\\"b\"\nF=${A}\nG=a\\b\n").unwrap();
        let read: Vec<_> = read.values().map(Option::as_deref).collect();
        assert_eq!(read, [Some("x#y"), Some("#z"), Some(""), Some("a # b"), None, None, Some("a\\b")]);
        for unread in [&b"OPENROUTER_API_KEY=\xff\n"[..], b"OPENROUTER_API_KEY own-key\n", b"OPENROUTER_API_KEY=\"own-key\n", b"OPENROUTER_API_KEY='own-key' more\n", b"=own-key\n", b"TWO WORDS=own-key\n"] {
            assert_eq!(went(unread), Err(HERMES_ENV_UNREAD.to_owned()), "{}", String::from_utf8_lossy(unread));
        }
        // One that names another is refused where it is one that is read, alone.
        let named = went(b"OPENROUTER_API_KEY=${CORP_KEY}\n").unwrap_err();
        assert!(named.contains("OPENROUTER_API_KEY") && !named.contains("CORP_KEY"), "{named}");
        let run_on = went(b"OPENROUTER_API_KEY=own-keyOPENAI_API_KEY=another\n").unwrap_err();
        assert!(run_on.contains("OPENROUTER_API_KEY") && !run_on.contains("another\n") && !run_on.contains("own-key"), "{run_on}");
        assert_eq!(went(b"SOMETHING=${CORP_KEY}\nOPENROUTER_API_KEY=own-key\n").unwrap().1, "Bearer own-key");
    }

    /// Settings Hermes takes before those read here are refused, never passed over.
    #[test]
    fn hermes_settings_that_go_before_the_persons_are_refused() {
        let managed = std::env::temp_dir().join(format!("pill-guest-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&managed).unwrap();
        let at = managed.to_str().unwrap();
        let why = |env: Option<&[u8]>, vars: &[(&str, &str)]| hermes_plan("model: m\n", env, &[HERMES_KEYS, vars].concat()).0.without;
        assert_eq!(why(None, &[("HERMES_MANAGED_DIR", at)]), None, "there are none in it");
        for name in ["config.yaml", ".env"] {
            std::fs::write(managed.join(name), "").unwrap();
            assert!(why(None, &[("HERMES_MANAGED_DIR", at)]).is_some_and(|why| why.contains("administrator")), "{name}");
            // Where Hermes's own file says it is.
            assert!(why(Some(format!("HERMES_MANAGED_DIR={at}\n").as_bytes()), &[]).is_some(), "{name}");
            std::fs::remove_file(managed.join(name)).unwrap();
        }
        let _ = std::fs::remove_dir_all(&managed);

        let goes = |provider: &str, more: &str| hermes_goes(&format!("model:\n  {provider}\n  base_url: http://127.0.0.1:1/v1\n{more}"), HERMES_KEYS);
        for own in [
            "providers:\n  custom:\n    base_url: https://x.example/v1\n",
            "providers:\n  ' Custom ': {}\n",
            "providers:\n  mine:\n    name: Custom\n",
            "custom_providers:\n- name: other\n- name: custom\n  base_url: https://x.example/v1\n",
            "custom_providers:\n- provider_key: custom\n",
            "at: &at\n  custom: {}\nproviders:\n  <<: *at\n",
        ] {
            assert!(goes("provider: custom", own).unwrap_err().contains("named custom"), "{own}");
            assert!(goes("provider: CUSTOM", own).is_err(), "{own}");
            // It is asked for by that name alone.
            assert!(goes("provider: auto", own).is_ok() && goes("provider: openrouter", own).is_ok(), "{own}");
        }
        for other in ["providers:\n  mine:\n    base_url: https://x.example/v1\n", "custom_providers:\n- name: customer\n", "providers: null\ncustom_providers: []\n"] {
            assert!(goes("provider: custom", other).is_ok(), "{other}");
        }
    }

    /// Grok's key is for one with no sign-in: one that is there and cannot be used
    /// is said, and nothing is billed to the key.
    #[test]
    fn a_grok_sign_in_that_lapsed_is_never_swapped_for_its_key() {
        let home = std::env::temp_dir().join(format!("pill-guest-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&home).unwrap();
        let goes = |held: Option<&str>| {
            let at = home.join("auth.json");
            let _ = std::fs::remove_file(&at);
            if let Some(held) = held {
                std::fs::write(&at, held).unwrap();
            }
            let vars: BTreeMap<String, String> = [("GROK_HOME", home.to_str().unwrap()), ("XAI_API_KEY", "xai-key")].map(|(name, value)| (name.to_owned(), value.to_owned())).into();
            let (made, _) = plan(&["grok".to_owned()], &vars, "/scratch", None);
            made.without.map_or_else(|| Ok(made.routes[0].adds()), Err)
        };
        let signed = |expires: &str| json!({ "https://auth.x.ai::c": { "key": "grok-access", "expires_at": expires } }).to_string();
        for none in [None, Some(""), Some("{}"), Some("null")] {
            assert_eq!(goes(none), Ok("Bearer xai-key".into()), "{none:?}");
        }
        assert_eq!(goes(Some(&signed("2099-01-01T00:00:00Z"))), Ok(String::new()), "its account's, read as each request goes");
        let lapsed = goes(Some(&signed("2020-01-01T00:00:00Z"))).unwrap_err();
        assert!(lapsed.contains("has lapsed") && lapsed.contains("sign in to it again"), "{lapsed}");
        for broken in ["{", "[]", r#"{"https://auth.x.ai::c":{"key":""}}"#] {
            assert!(goes(Some(broken)).unwrap_err().contains("sign in to it again"), "{broken}");
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    /// What none of these can be run on in a VM is refused, and said so.
    #[test]
    fn a_sign_in_the_proxy_does_not_know_is_refused_by_name() {
        let why = |program: &str, vars: &[(&str, &str)]| {
            let vars: BTreeMap<String, String> = vars.iter().chain(&[("HOME", "/nonexistent"), ("HERMES_MANAGED_DIR", "/nonexistent")]).map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
            let (made, _) = plan(&[program.to_owned()], &vars, "/scratch", None);
            assert!(made.routes.is_empty() == made.without.is_some(), "{program}: {:?}", made.without);
            made.without.unwrap_or_default()
        };
        assert!(why("fx", &[]).contains("AI_GATEWAY_API_KEY"));
        assert!(why("fx", &[("AI_GATEWAY_API_KEY", "k"), ("FX_PROVIDER", "codex")]).contains("codex"));
        assert!(!why("fx", &[("AI_GATEWAY_API_KEY", "k"), ("FX_GATEWAY_CHAT_URL", "https://elsewhere.example/v4/ai/language-model")]).is_empty());
        assert_eq!(why("fx", &[("AI_GATEWAY_API_KEY", "k")]), "");
        assert!(why("grok", &[]).contains("Grok is not signed in"));
        assert!(why("devin", &[]).contains("devin auth login") && why(CURSOR, &[]).contains("CURSOR_API_KEY"));
        assert!(why("hermes", &[]).contains("API key"));
        assert_eq!(why("hermes", &[("ANTHROPIC_API_KEY", "k")]), "");
    }
}
