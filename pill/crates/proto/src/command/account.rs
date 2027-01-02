//! Commands on accounts, harnesses, connections, sources and Git.

use super::*;

// ------------------------------------------------------ account and harness

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountAdd {
    pub name: String,
    /// The provider plugin it belongs to.
    #[serde(default, deserialize_with = "null_as_default")]
    pub provider: String,
    pub kind: AccountKind,
    /// Its plan, as the provider names it.
    #[serde(default, deserialize_with = "null_as_default")]
    pub plan: String,
    /// The request format its address speaks, by the format's name.
    pub format: String,
    /// Where it is reached: everything before the format's own paths.
    pub address: String,
    /// The name its credential is kept under in the hub's store, never the value. A key account
    /// names one; a sign-in account gets one when signed in.
    ///
    /// The name its credential is kept under in the hub's store. Never the
    /// value: a key is handed to the hub's store, not to the record. A key
    /// account names one; a sign-in account gets one when it is signed in.
    #[serde(default, deserialize_with = "null_as_default")]
    pub credential: String,
    /// How its key is put on a request. Left out, the way its format does.
    #[serde(default)]
    pub key_in: Option<KeyIn>,
    /// The models it serves: each model's name, and its name there (empty: what the model's
    /// names say its provider calls it, else its own name).
    ///
    /// The models it serves: each model's name, and its name there. A name
    /// left empty is what the model's names say its provider calls it, or
    /// else the model's own name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub models: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub billed_by_use: bool,
    /// Which turns it serves: left out, any, through the hub. Every
    /// account goes through the hub; `own_turns` (held by a node) is
    /// refused.
    #[serde(default, deserialize_with = "null_as_default")]
    pub serves: Serves,
    /// The account's key, as the member pasted it in Settings. The hub takes
    /// it out before the command is applied, tries it and keeps it under
    /// `credential`: it is never written (not serialized), not in the schema
    /// (no tool sends it) and not shown by `Debug`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
}

/// `harness.set_auth`: how one harness is signed in: its own sign-in (the
/// hub's account for Claude Code, Codex, Antigravity and Muse Code, or the
/// node's own for Muse Code before the hub holds one, or a harness a member
/// added), one API provider, or pill-router.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSetAuth {
    /// The harness, by id (`claude-code`, `codex`, `opencode`).
    pub harness: String,
    pub mode: crate::api::AuthMode,
    /// The API provider, by its account's name: named for `api`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

/// `harness.set_sources`: OpenCode or Pi on several sources at once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSetSources {
    /// `opencode` or `pi`.
    pub harness: String,
    /// Its own account (OpenCode alone).
    #[serde(default, deserialize_with = "null_as_default")]
    pub account: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub pill_router: bool,
    /// API providers by name, in the order turns try them.
    #[serde(default, deserialize_with = "null_as_default")]
    pub providers: Vec<String>,
}

/// `harness.set_model`: one model on or off for one harness alone, on one
/// of the sources it can run on. The source's own switch (an account's
/// catalog, pill-router's models) is shared by every harness on it and is
/// left as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSetModel {
    /// The harness, by id (`claude-code`, `opencode`, `pi`).
    pub harness: String,
    /// `account` (its own sign-in), `pill_router`, or `api:<provider>` (an
    /// API provider, by its account's name). Left out: the one it runs on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The model, by its name on that source (pill-router's canonical id).
    pub model: String,
    /// On or off for this harness; `null` clears its word on the model, so
    /// it goes by the source's own switch again.
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// `harness.set_models`: several models on or off for one harness alone,
/// on one source, all or none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSetModels {
    /// The harness, by id.
    pub harness: String,
    /// As `harness.set_model`'s: left out, the one it runs on now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Each model, by its name on that source, on (`true`), off (`false`),
    /// or back to the source's own switch (`null`).
    pub models: BTreeMap<String, Option<bool>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnAccount {
    pub account: String,
}

/// What the hub learned about an account from a provider's answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountLearned {
    pub account: String,
    #[serde(flatten)]
    pub learned: Learned,
}

/// What an account's provider reported when the hub read its usage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountRead {
    pub account: String,
    /// Its plan, as the provider names it. Left out, the plan stays.
    #[serde(default)]
    pub plan: Option<String>,
    /// Its limits. Left out, they stay as they were.
    #[serde(default)]
    pub windows: Option<Vec<Window>>,
    /// Its saved resets. Left out, they stay as they were. Whether each is
    /// to be spent at the best time is the member's choice and is kept.
    #[serde(default)]
    pub saved_resets: Option<Vec<SavedReset>>,
    /// A limit of its that had no known end is over.
    #[serde(default, deserialize_with = "null_as_default")]
    pub back: bool,
}

/// How a sign-in ended, once the provider had what was handed in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SignInResult {
    pub account: String,
    /// The name the new credential is kept under in the hub's store. Never
    /// the value.
    #[serde(default)]
    pub credential: Option<String>,
    /// Its plan, as the provider names it.
    #[serde(default)]
    pub plan: Option<String>,
    /// Why it failed. Left out, the account is signed in.
    #[serde(default)]
    pub failed: Option<String>,
}

/// A thread put on an account. With `from` set it is a move.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadBound {
    pub thread: ThreadId,
    pub account: String,
    #[serde(default)]
    pub from: Option<String>,
    /// Why, in a word or a line.
    #[serde(default, deserialize_with = "null_as_default")]
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountSignIn {
    pub account: String,
    /// How to sign in. Left out, the provider's first choice.
    #[serde(default)]
    pub shape: Option<SignInShape>,
    /// The helper that will catch a local return and may then finish this
    /// sign-in. Left out, only a member finishes it.
    #[serde(default)]
    pub helper: Option<SignInHelper>,
    /// The loopback port (1024 or above) the caller listens on for the
    /// browser's return, where the provider takes any port.
    ///
    /// Taken only where the provider's client accepts any loopback port
    /// (RFC 8252); elsewhere the provider's own address stays. Where that
    /// address names this very port (Codex's 1455), the caller is taken to
    /// listen there, and no other machine is asked to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_port: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountFinishSignIn {
    pub account: String,
    /// What the person pasted back.
    #[serde(default)]
    pub pasted: Option<String>,
    /// What a helper caught when the provider sent the browser back.
    #[serde(default)]
    pub caught: Option<String>,
    /// For a sign-in the hub holds: the token that renews what was pasted,
    /// where the provider gave one. Kept by the hub with it; in no row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// When what was pasted stops working, in ms since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Millis>,
    /// Where the provider renews it (OAuth `token` endpoint).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
    /// The OAuth client it was issued to, sent when it is renewed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

/// One saved reset, spent: named by its provider's id (`reset_id`), or by
/// the window it clears where it has none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountSpendReset {
    pub account: String,
    /// The saved reset's id, as `accounts.list` gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_id: Option<String>,
    /// The window the saved reset clears, by name: for one with no id.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clears: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountSpendWhenBest {
    pub account: String,
    /// The saved reset's id, as `accounts.list` gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_id: Option<String>,
    /// The window the saved reset clears, by name: for one with no id.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clears: String,
    #[serde(default = "on", deserialize_with = "null_as_on")]
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountWarmUp {
    pub account: String,
    pub on: bool,
}

/// Changes an account's plan, address, format, the name its credential is
/// kept under, or the models it serves. Each left out stays as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountUpdate {
    pub account: String,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub address: Option<String>,
    /// The name its credential is kept under on the hub. Never the value.
    #[serde(default)]
    pub credential: Option<String>,
    /// Every model it serves, each with its name there (empty: the same):
    /// the whole list, which takes the place of the one it has.
    #[serde(default)]
    pub models: Option<BTreeMap<String, String>>,
    /// Billed by use: taken only when no other is left, unless ordered.
    #[serde(default)]
    pub billed_by_use: Option<bool>,
}

/// `api_provider.add`: an API provider, as a key account the gateway
/// routes to. Its key is pasted (`key`): the hub tries it at the base URL
/// (unless `verify` is off), keeps it in its own store under a name it
/// picks (`credential`, filled by the hub; anything sent there is
/// replaced), and only that name reaches the record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiProviderAdd {
    /// Its account name: what routing and models name it by.
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub preset: crate::api::ApiPreset,
    /// The name it is shown by. Left out, the preset's.
    #[serde(default)]
    pub label: Option<String>,
    /// A custom provider's base URL: `https://`, or plain `http://` to
    /// `127.0.0.1`, `localhost` or a `.tail` name. A preset has its own and
    /// takes no other.
    #[serde(default)]
    pub base_url: Option<String>,
    /// The wire it speaks. Left out, the preset's first; a custom provider
    /// names one.
    #[serde(default)]
    pub wire: Option<crate::api::ApiWire>,
    /// The models it serves: each model's name, and its id at the provider
    /// (empty: the same). A model the workspace does not have yet is added.
    #[serde(default, deserialize_with = "null_as_default")]
    pub models: BTreeMap<String, String>,
    /// What each model can do, by its name, where its id does not say
    /// (defaulted from the id and wire, see `catalog::default_caps`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "BTreeMap::is_empty")]
    pub caps: BTreeMap<String, crate::catalog::ModelCapsPatch>,
    /// The harnesses it serves, by id. Left out, the preset's; empty, any.
    #[serde(default)]
    pub harnesses: Option<Vec<String>>,
    /// Whether the hub tries the key before it is kept. Left out: yes.
    #[serde(default = "yes", deserialize_with = "null_as_yes")]
    pub verify: bool,
    /// The name the key is kept under: the hub's to fill.
    #[serde(default, deserialize_with = "null_as_default")]
    pub credential: String,
    /// The provider's API key, as the member pasted it. Taken out by the
    /// hub before the command is applied: never written, not in the schema,
    /// not shown by `Debug`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    /// The key named by a kept secret this thread reaches, never its value.
    /// Left out, the member is asked to paste the key with the change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<String>,
}

pub(super) fn yes() -> bool {
    true
}

/// `api_provider.update`: what is given changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiProviderUpdate {
    pub name: String,
    #[serde(default)]
    pub label: Option<String>,
    /// A custom provider's new base URL.
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub wire: Option<crate::api::ApiWire>,
    /// The whole list of models it serves, in place of the one it has.
    #[serde(default)]
    pub models: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub harnesses: Option<Vec<String>>,
    /// Whether a new key is tried before it is kept. Left out: yes.
    #[serde(default = "yes", deserialize_with = "null_as_yes")]
    pub verify: bool,
    /// The name a new key is kept under: the hub's to fill.
    #[serde(default)]
    pub credential: Option<String>,
    /// A new key (a rotation), as the member pasted it: kept by the hub, in
    /// place of the old, never written.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    /// A new key named by the secret kept under it, never its value (a
    /// rotation a thread asks for). Not with a pasted key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<String>,
}

/// `api_provider.set_model`: a model it serves, added or given a new id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiProviderSetModel {
    pub name: String,
    /// The model's name in the workspace. One it does not have is added.
    pub model: String,
    /// Its id at the provider. Empty: the model's name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub id: String,
    /// What it can do, where its id does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<crate::catalog::ModelCapsPatch>,
}

/// `account.set_model`: one model of an account's catalog turned on or
/// off, given what it can do, or added by hand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountSetModel {
    pub account: String,
    /// The model's name in the workspace. One the catalog does not have is
    /// added, named by hand.
    pub model: String,
    /// Its id at the provider. Left out: as it is (a new one: its name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// On or off. Left out: as it is (a new one: on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// What it can do: what is given is set, and kept when it is found
    /// again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<crate::catalog::ModelCapsPatch>,
    /// What people see it called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

/// `account.remove_model`: a model named by hand, taken out of the catalog.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountRemoveModel {
    pub account: String,
    pub model: String,
}

/// `hub.models_discovered`: what an account's subscription or provider
/// listed, or why it could not be asked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelsDiscovered {
    pub account: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub models: Vec<crate::catalog::FoundModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The models a subscription listed as hidden from its pickers (Codex's
    /// `visibility: hide`), by name: its plan serves them, though none is
    /// offered ([`crate::catalog::Discovery::hidden`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
}

/// `hub.harness_models_discovered`: the models a harness signed in on a
/// node's own machine listed
/// ([`crate::api::NODE_MODEL_DISCOVERY_HARNESSES`]: Muse Code, Codex and
/// Claude Code), as the node sent them
/// ([`crate::wire::NodeFrame::HarnessModels`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessModelsDiscovered {
    /// The harness, as written anywhere ([`crate::api::harness_id`]).
    pub harness: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub models: Vec<crate::wire::DiscoveredHarnessModel>,
    /// Keep the harness's own models this list leaves out: the hub has not
    /// heard from every node yet since it started, and a model only one not
    /// back yet lists is not to go and come back.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub keep_unlisted: bool,
    /// No node lists any model of the harness: none has for as long as the
    /// hub keeps a list, or the last that did lost its access. `models` is
    /// not read, and every model of the harness's own goes. Without it, an
    /// empty `models` changes nothing.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub none_listed: bool,
}

/// `api_provider.remove_model`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiProviderRemoveModel {
    pub name: String,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnApiProvider {
    pub name: String,
}

/// How a provider's key fared when the hub tried it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiProviderTested {
    pub name: String,
    pub ok: bool,
    #[serde(default)]
    pub cause: Option<String>,
    /// Model ids it serves that the provider's list did not have.
    #[serde(default, deserialize_with = "null_as_default")]
    pub missing: Vec<String>,
}

/// `pill_router.connect`: the workspace's pill-router, at `url`. Its key,
/// where it takes one, is pasted (`key`): the hub keeps it in its own store
/// (`pill-router:key`), never the record, which is told only whether there
/// is one (`has_key`, the hub's to fill). Connected again at the same
/// address with no key, the key kept stays; at another address it goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterConnect {
    /// Its address: `https://`, or plain `http://` to this machine, a
    /// private network or the tailnet.
    pub url: String,
    /// Left out: on.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Whether the hub looks at it once it is connected. Left out: yes.
    #[serde(default = "yes", deserialize_with = "null_as_yes")]
    pub verify: bool,
    /// Whether the hub holds a key for it: the hub's to fill.
    #[serde(default, deserialize_with = "null_as_default")]
    pub has_key: bool,
    /// Its key, as the member pasted it. Taken out by the hub before the
    /// command is applied: never written, not in the schema, not shown by
    /// `Debug`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    /// Its key named by the secret kept under it, never its value: a
    /// thread's way to connect one that takes a key. Not with a pasted key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<String>,
}

/// `pill_router.update`: what is given changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterUpdate {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Let the key the hub holds go. Not with a new `key`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear_key: bool,
    /// Whether the hub looks at it again. Left out: yes.
    #[serde(default = "yes", deserialize_with = "null_as_yes")]
    pub verify: bool,
    /// Whether the hub holds a key for it after the change, where it
    /// changes: the hub's to fill.
    #[serde(default)]
    pub has_key: Option<bool>,
    /// A new key (a rotation), as the member pasted it: kept by the hub in
    /// place of the old, never written.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    /// A new key named by the secret kept under it, never its value. Not
    /// with a pasted key or `clear_key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<String>,
}

/// As `{}` reads: nothing changes, and pill-router is looked at again.
impl Default for PillRouterUpdate {
    fn default() -> PillRouterUpdate {
        PillRouterUpdate { url: None, enabled: None, clear_key: false, verify: true, has_key: None, key: None, secret_ref: None }
    }
}

/// `pill_router.sync`: look at pill-router now and sync its models.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterSync {}

/// `pill_router.set_model`: a model pill-router routes, on or off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterSetModel {
    /// Its canonical id at pill-router.
    pub model: String,
    pub enabled: bool,
}

/// `pill_router.disconnect`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterDisconnect {}

/// `hub.pill_router_synced`: how pill-router answered, and what it routes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubPillRouterSynced {
    pub status: crate::api::PillRouterStatus,
    #[serde(default, deserialize_with = "null_as_default")]
    pub models: Vec<crate::api::PillRouterModel>,
    /// The address it looked at, and whether it sent the key the hub keeps:
    /// a look at an address or a key since changed is never kept. Left out
    /// (an older hub's): not checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_key: Option<bool>,
}

/// A node's skills: the whole list, which takes the place of the one it
/// has. The node is a paired node (`node`) or a place that is a node
/// (`place`): one of the two.
///
/// Deprecated by the skills the hub keeps (`skill.*`,
/// `architecture/centralized-skills-and-mcp`): kept working until a node
/// lays out the hub's skills (Slice 2) and the unified Settings draws them,
/// which retire it, its delivery and its screen together. No migration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSetSkills {
    #[serde(default)]
    pub node: Option<NodeId>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    pub skills: Vec<NodeSkill>,
}

/// A node's MCP servers: the whole list, as [`NodeSetSkills`] has it.
///
/// Deprecated by the MCP servers the hub keeps (`mcp_server.*`): kept
/// working until nodes host and proxy them (Slice 3) and the unified
/// Settings draws them, which retire it with its delivery and screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSetMcpServers {
    #[serde(default)]
    pub node: Option<NodeId>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    pub servers: Vec<McpServer>,
}

/// Moves the hub to another server, or with `to` left out calls off a move
/// under way.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubMoveTo {
    /// The server's https address. For a move to a new machine it may be
    /// left out: the machine says where it is when it takes the hub over.
    #[serde(default)]
    pub to: Option<String>,
    /// Keep the machine the hub leaves as a node. On when left out. Older
    /// callers only: `old_node` says more.
    #[serde(default)]
    pub keep_node: Option<bool>,
    /// Where the hub goes: a node's machine, or a new machine. With neither
    /// `to` nor `dest`, a move under way is called off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dest: Option<MoveDest>,
    /// What becomes of the node on the machine the hub leaves. Keep when
    /// left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_node: Option<OldNode>,
    /// The digest of the token a new machine takes the hub over with.
    /// Filled by the hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub digest: String,
}

/// Switches the node on the hub's machine on or off. The hub itself runs
/// no thread either way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubSetNode {
    pub on: bool,
    /// Its name, when switching it on makes it. Left out: `This machine`.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessAdd {
    pub name: String,
    /// Its picture, by where it is kept.
    #[serde(default)]
    pub icon: Option<String>,
    /// The version every node should have.
    pub version: String,
    /// Where it comes from.
    #[serde(default, deserialize_with = "null_as_default")]
    pub from: String,
    /// What a node writes before a run.
    #[serde(default, deserialize_with = "null_as_default")]
    pub settings: BTreeMap<String, String>,
    /// Only available: offered by setup, neither installed nor run until added. Adding one
    /// makes it added, its settings kept beneath those given.
    ///
    /// Only available: shipped as a default, offered by setup, and neither
    /// installed nor run in until it is added. Adding a harness that is
    /// available makes it added, its settings kept beneath those given.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub available: bool,
}

/// Sets a harness's settings, merged into what it has: a key given an empty
/// value is removed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSet {
    pub harness: String,
    pub settings: BTreeMap<String, String>,
}

/// The model a project made with none is given, and its effort.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetDefaultModel {
    /// Empty clears it: the hub picks one again.
    pub model: String,
    #[serde(default)]
    pub harness: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// The speed (service tier) it runs at, one it offers; left out or empty:
    /// `standard`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
}

/// How close together drafts to one person are merged into one ask.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetDraftsWindow {
    /// In milliseconds. Zero: never merged.
    pub window: Millis,
}

/// The least inactivity auto-settle may be set to: a minute.
pub const AUTO_SETTLE_LEAST_MS: Millis = 60_000;
/// The most inactivity auto-settle may be set to: 365 days.
pub const AUTO_SETTLE_MOST_MS: Millis = 365 * 24 * 3_600_000;

/// How long a quiet discussion or thread waits before it is settled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetAutoSettle {
    /// Inactivity in ms, a minute to 365 days. Null: off. Left out is refused.
    ///
    /// So is a misspelt one: never read as off.
    #[serde(deserialize_with = "explicit_millis")]
    #[schemars(required)]
    pub after_ms: Option<Millis>,
}

/// `workspace.set_idle_compact`: whether idle threads not settled are
/// compacted shortly before their prompt cache expires, across every
/// harness. `mode` is required; `lead_ms` and `min_tokens` left out (or
/// null) take their defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetIdleCompact {
    /// `off` (default), `waiting` (on background work) or `idle` (all).
    pub mode: crate::rows::IdleCompactMode,
    /// How long before expiry: 10 to 180 seconds, in milliseconds. Left
    /// out: 30 seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_ms: Option<Millis>,
    /// The fewest context tokens in use worth compacting: 10,000 or more.
    /// Left out: 30,000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_tokens: Option<u64>,
}

/// A field that must be there, null or a number: with `deserialize_with`,
/// serde no longer reads a missing `Option` as `None`.
fn explicit_millis<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<Millis>, D::Error> {
    Option::<Millis>::deserialize(de)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSetIcon {
    pub harness: String,
    /// Its picture, by where it is kept. Left out, the picture is cleared.
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSetVersion {
    pub harness: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnHarness {
    pub harness: String,
}

/// What `harness.sign_in` does to a harness's own account on one machine.
/// How it stands is read, never a command (`harness_sign_in`'s `status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HarnessSignInStep {
    /// Start the harness's own device-code sign-in.
    Start,
    /// Call off a sign-in that waits.
    Cancel,
    /// Sign the harness out.
    Logout,
}

/// A harness's own account on one of the member's machines (Muse Code): a
/// sign-in started or called off, or a sign-out. The hub does it on the
/// machine once the record took it; nothing of the account is kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSignInChange {
    /// The harness, by its id (`muse`).
    pub harness: String,
    /// The machine.
    pub node: NodeId,
    pub action: HarnessSignInStep,
}

/// What `harness.update` does to a harness's CLI on one machine. How it
/// stands, or a look for its newest release, is read, never a command
/// (`harness_updates`' `status` and `check`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HarnessUpdateStep {
    /// Update it to its newest release.
    Apply,
    /// Call off an update under way.
    Cancel,
}

/// An installed harness's CLI on one of the member's machines: updated to
/// its newest release, or its update called off. The hub does it on the
/// machine once the record took it, for the workspace's owner alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessUpdateChange {
    /// The harness, by its id (`claude-code`).
    pub harness: String,
    /// The machine.
    pub node: NodeId,
    pub action: HarnessUpdateStep,
}

/// One of the member's own sign-ins for Views let go: a View's own
/// (`page`), or every View's (`scope: workspace`). The hub drops it from
/// where it keeps it sealed; the record keeps nothing of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SidebarPageAuthDisconnect {
    /// The View, for its own sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<SidebarPageId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub scope: crate::sidebar_page::PageAuthScope,
    /// The provider (`github`).
    pub provider: String,
}

// ---------------------------------------------------- connection and source

/// A new integration: a reader script, a CLI or an MCP server on a node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectionMake {
    #[serde(default)]
    pub id: Option<ConnectionId>,
    pub name: String,
    /// Its `#!` text, or where it is kept. Needed for a reader; a CLI or
    /// an MCP server may leave it out.
    #[serde(default, deserialize_with = "null_as_default")]
    pub reader: String,
    pub runs_on: RunsOn,
    /// What it can read, report and do, and what it needs.
    #[serde(default, deserialize_with = "null_as_default")]
    pub declares: Declares,
    /// The name of a credential in the hub's store. Never the value.
    #[serde(default)]
    pub credential: Option<String>,
    /// What kind of integration it is (`email`, `calendar`). Left out, it
    /// is worked out from what it declares.
    #[serde(default)]
    pub kind: Option<String>,
    /// How it runs: a reader script (left out), a CLI (preferred) or an MCP server.
    #[serde(default, deserialize_with = "null_as_default")]
    pub backend: ConnectionBackend,
    /// One line on what it is for.
    #[serde(default)]
    pub summary: Option<String>,
    /// When to use it, in plain words: propose it with the integration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_when: Option<String>,
    /// Who may use it. Left out: a project thread's project, else everywhere. Wider asks the
    /// member; `threads` left out is `all_outside`: name `threads: {kind: none}`.
    ///
    /// Who may use it. Left out: a project's thread makes it for its
    /// project alone; the member, or a thread wholly outside projects, for
    /// everywhere. Named by a project's thread, a reach beyond its project
    /// is asked of the member. A reach's `threads` left out is
    /// `all_outside` (every thread outside projects), which is beyond a
    /// project: name `threads: {kind: none}` to keep it to the project.
    #[serde(default)]
    pub reach: Option<Reach>,
    /// The reader's text, word for word, beside its kept `reader`
    /// (`sha256:`): set by the hub alone, as it keeps the text, so the
    /// member's ask on a thread's reader leads with what would run. Never
    /// kept in a row or a replay; anything a caller sends here is dropped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub reader_text: Option<String>,
}

/// A new version of an integration: a new reader, backend or description.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectionUpdate {
    pub connection: ConnectionId,
    /// Its `#!` text, or where it is kept. Needed for a reader; a CLI or
    /// an MCP server may leave it out.
    #[serde(default, deserialize_with = "null_as_default")]
    pub reader: String,
    #[serde(default)]
    pub declares: Option<Declares>,
    #[serde(default)]
    pub runs_on: Option<RunsOn>,
    /// A new kind; empty, it is worked out from what it declares again.
    #[serde(default)]
    pub kind: Option<String>,
    /// A new backend: a reader script, a CLI or an MCP server.
    #[serde(default)]
    pub backend: Option<ConnectionBackend>,
    /// A new one-line summary; empty clears it.
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_when: Option<String>,
    /// The reader's text, word for word, beside its kept `reader`
    /// (`sha256:`): set by the hub alone, as it keeps the text, so the
    /// member's ask on a thread's reader leads with what would run. Never
    /// kept in a row or a replay; anything a caller sends here is dropped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub reader_text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnConnection {
    pub connection: ConnectionId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SourceAdd {
    pub node: NodeId,
    pub path: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    pub format: SourceFormat,
    /// The project its sessions belong to, so that they follow its memory
    /// switch; none, the workspace's.
    #[serde(default)]
    pub project: Option<ProjectId>,
}

/// Memory answered a question. The hub writes it down.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Recalled {
    #[serde(default)]
    pub id: Option<RecallId>,
    pub question: String,
    /// The member, or a thread.
    pub by: Actor,
    pub answer: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub from: Vec<RecalledFrom>,
}

/// What the hub found when it read a source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SourceRead {
    pub node: NodeId,
    pub path: String,
    pub sessions: u64,
    pub indexed: u64,
    pub state: SourceState,
    /// How many of its sessions the hub holds whole, entries and all; none,
    /// as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ingested: Option<u64>,
    /// How many its node could not read whole: they are read from the node
    /// when opened, and tried again; none, as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable: Option<u64>,
    /// How many folders (or entries) under it its node could not read (a
    /// permission it lacks, a read interrupted twice): the sessions in them
    /// are not read; none, as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable_folders: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SourceRemove {
    pub node: NodeId,
    pub path: String,
}

/// Read a folder of past sessions again, as it is now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SourceRescan {
    pub node: NodeId,
    pub path: String,
    /// Every file read again, not only those whose size or time changed.
    #[serde(default, deserialize_with = "null_as_default")]
    pub full: bool,
}

// ---------------------------------------------------------------------- git

/// An account on a Git forge. A CLI keeps its own token on its node, and an
/// app sign-in names the secret kept for it; a token pasted in Settings
/// (`token`) is kept by the hub, never written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GitAccountAdd {
    #[serde(default)]
    pub id: Option<GitAccountId>,
    pub forge: Forge,
    /// Left out, the forge's own (`github.com`, `gitlab.com`); a Forgejo
    /// or other forge names it, or gives `base_url`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub host: String,
    /// For a forge not at its host's root, or `other`: its https address.
    #[serde(default)]
    pub base_url: Option<String>,
    pub login: String,
    pub sign_in: GitSignIn,
    /// The forge's token, as the member pasted it in Settings, for an app
    /// sign-in. The hub takes it out before the command is applied, keeps
    /// it under a `git:` name it picks and names that in `sign_in`: it is
    /// never written (not serialized), not in the schema (no tool sends it)
    /// and not shown by `Debug`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub token: Option<crate::dictation::PastedKey>,
}

/// What is given changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GitAccountUpdate {
    pub git_account: GitAccountId,
    #[serde(default)]
    pub login: Option<String>,
    #[serde(default)]
    pub sign_in: Option<GitSignIn>,
    /// A new token, pasted in Settings: kept by the hub as for
    /// `git_account.add`, never written.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub token: Option<crate::dictation::PastedKey>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnGitAccount {
    pub git_account: GitAccountId,
}

/// Ties a pull request to an item or a thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PrLinkAdd {
    #[serde(default)]
    pub id: Option<PrLinkId>,
    /// `owner/name`.
    pub repo: String,
    pub number: u64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub url: String,
    /// Left out, the account the project links the repo to.
    #[serde(default)]
    pub git_account: Option<GitAccountId>,
    #[serde(default)]
    pub item: Option<ItemId>,
    /// Left out with no item: the thread that sends it.
    #[serde(default)]
    pub thread: Option<ThreadId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnPrLink {
    pub pr_link: PrLinkId,
}
