//! The rows of accounts, harnesses, connections, sources and Git, and what each reaches.

use super::*;

// ------------------------------------------------------ account and harness

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    SignIn,
    Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccountState {
    Ok,
    /// It needs signing in again.
    SignIn,
    Limited,
    Off,
}

/// A model an account cannot serve for now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelLock {
    pub model: String,
    pub until: Millis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WindowKind {
    Short,
    Week,
    /// A limit on some models only.
    Scoped {
        #[serde(default)]
        models: Vec<String>,
    },
}

/// One limit on an account, as its provider reports it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Window {
    pub name: String,
    pub kind: WindowKind,
    /// How much is used, as a share of the limit from 0 to 1.
    pub used: f64,
    #[serde(default)]
    pub resets_at: Option<Millis>,
    /// When the provider was last read.
    #[serde(default)]
    pub read_at: Option<Millis>,
    /// The last error, if the last read failed. The figures above are then
    /// the last good reading.
    #[serde(default)]
    pub error: Option<String>,
    /// A limit on some models within the week's own: its share of the week
    /// (Claude's Fable allowance, 0 to 1). Left out where it is a limit of
    /// its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowance: Option<f64>,
}

/// An hour, in ms.
pub const HOUR_MS: Millis = 3_600_000;
/// A week, in ms.
pub const WEEK_MS: Millis = 7 * 24 * HOUR_MS;

impl Window {
    /// How long one of its cycles is: five hours, a day or a week, by its
    /// kind and, for a limit on some models, by its name (`gemini-5h`,
    /// `3p-week`, `five_hour`, `seven_day`, `fable-week`).
    pub fn span_ms(&self) -> Millis {
        match &self.kind {
            WindowKind::Short => 5 * HOUR_MS,
            WindowKind::Week => WEEK_MS,
            WindowKind::Scoped { .. } => {
                let name = self.name.to_ascii_lowercase();
                if name.ends_with("5h") || name.contains("five_hour") || name.ends_with("-session") {
                    5 * HOUR_MS
                } else if name.ends_with("-day") || name.ends_with("daily") || name.ends_with("1d") {
                    24 * HOUR_MS
                } else {
                    WEEK_MS
                }
            }
        }
    }

    /// Whether it limits `model`.
    pub fn applies_to(&self, model: &str) -> bool {
        match &self.kind {
            WindowKind::Short | WindowKind::Week => true,
            WindowKind::Scoped { models } => models.iter().any(|m| m == model),
        }
    }
}

/// Why a saved reset cannot be spent now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ResetIneligibleReason {
    /// Too little of what it clears is used yet (Antigravity, Codex): more
    /// use unlocks it.
    UsageBelowThreshold,
    /// Only spent while the window it clears is used up (Claude's
    /// `use_requires_limit`).
    RequiresLimit,
    /// Resets cool down on the account until `cooldown_until`.
    Cooldown,
    Paused,
    /// Not before `starts_at`.
    NotStarted,
    /// The provider's own words.
    Other(String),
}

impl ResetIneligibleReason {
    /// Whether more use of the account is what unlocks it.
    pub fn wants_use(&self) -> bool {
        matches!(self, ResetIneligibleReason::UsageBelowThreshold | ResetIneligibleReason::RequiresLimit)
    }
}

/// What the hub's planner advises for one saved reset, as of its last
/// reading of the account. Figures are rounded so a reading that changes
/// nothing writes nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum ResetAdvice {
    /// Spend it at `at` (now, when `at` is the reading's hour).
    Spend {
        at: Millis,
        /// The share of what it clears it gives back then, 0 to 1.
        restores: f64,
        /// About how many hours of the pool's use that is.
        hours: f64,
        /// When what it clears would have reset by itself.
        #[serde(default)]
        natural_reset_at: Option<Millis>,
        /// Where the week starts again from the spend (Codex).
        #[serde(default)]
        restarts_week: bool,
        /// What another reset of the account that clears less would give
        /// back at the same moment (a Fable reset beside an all-model one).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        narrower: Option<f64>,
    },
    /// Keep it: a better moment is likely. (Older rows also say whether
    /// a pool was covered: read and let go.)
    Hold {},
    /// It lapses soon and is not in the plan: the best hour before it does.
    Expiring {
        at: Millis,
        restores: f64,
    },
    /// It lapses soon and too little is used to claim it: more use of the
    /// account unlocks it. (Older rows say whether routing prioritized it:
    /// read and let go; nothing routes between accounts now.)
    Unlock {},
}

/// A reset the provider has granted and the account has not yet spent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SavedReset {
    /// The provider's id for it (Antigravity's `resetId`, Claude's
    /// `grant_id`, Codex's `credit_id`). Empty in rows kept before ids.
    #[serde(default)]
    pub id: String,
    /// The provider's name for it.
    #[serde(default)]
    pub label: String,
    /// The window it clears, by name: the first of `clears_windows`.
    pub clears: String,
    /// Every window it clears, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clears_windows: Vec<String>,
    /// The models it covers, by the account's names. Empty: all of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    /// `all`, or the family or model it is for (`gemini`, `3p`, `fable`).
    #[serde(default)]
    pub scope: String,
    /// Whether spending it also starts the week again.
    #[serde(default)]
    pub restarts_week: bool,
    /// How many are left.
    pub left: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_at: Option<Millis>,
    #[serde(default)]
    pub expires_at: Option<Millis>,
    /// Whether it can be spent now.
    #[serde(default)]
    pub usable: bool,
    /// Why it cannot, where the provider says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ineligible_reason: Option<ResetIneligibleReason>,
    /// The share of what it clears that must be used before it can be
    /// spent (Codex: 0.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_usage_to_claim: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<Millis>,
    /// The hub is to spend it at the time it advises.
    #[serde(default)]
    pub when_best: bool,
    /// What the planner advises, as of the last reading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<ResetAdvice>,
}

/// Within this long of lapsing a saved reset is expiring soon.
pub const EXPIRING_SOON_MS: Millis = 72 * HOUR_MS;

impl SavedReset {
    /// Every window it clears.
    pub fn cleared(&self) -> Vec<&str> {
        if self.clears_windows.is_empty() {
            vec![self.clears.as_str()]
        } else {
            self.clears_windows.iter().map(String::as_str).collect()
        }
    }

    /// Whether this is the reset named by `id` or, for one with no id, by
    /// the window it clears.
    pub fn named(&self, id: Option<&str>, clears: &str) -> bool {
        match id.filter(|id| !id.is_empty()) {
            Some(id) => self.id == id,
            None => !clears.is_empty() && self.clears == clears,
        }
    }

    /// Whether it lapses at or before `now`.
    pub fn expired(&self, now: Millis) -> bool {
        self.expires_at.is_some_and(|at| at <= now)
    }

    /// Whether it waits on more use to be claimed, and is still to be had.
    pub fn wants_use(&self, now: Millis) -> bool {
        self.left > 0 && !self.usable && !self.expired(now) && self.ineligible_reason.as_ref().is_some_and(ResetIneligibleReason::wants_use)
    }
}

/// How an account's key is put on a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyIn {
    /// `authorization: Bearer <key>`.
    Bearer,
    /// A header of this name holding the key alone.
    Header(String),
    /// No key at all: the hub's views of a pill-router whose model
    /// endpoints take none (`crate::api::PILL_ROUTER_GATEWAY_ACCOUNTS`).
    /// Never an account row's: `account.add` refuses it, so no agent is
    /// offered it either (left out of the schema).
    #[serde(rename = "none")]
    #[schemars(skip)]
    None,
}

/// The gateway's name for a request format, from the names it is also
/// given: `anthropic` is Anthropic's Messages API (`messages`), and
/// `openai` OpenAI's Responses API (`responses`). Any other name is kept as
/// it is.
pub fn request_format(name: &str) -> String {
    let name = name.trim();
    match name.to_ascii_lowercase().as_str() {
        "anthropic" | "messages" => "messages".into(),
        "openai" | "responses" => "responses".into(),
        "gemini" | "google" => "gemini".into(),
        _ => name.to_owned(),
    }
}

/// Which turns an account serves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Serves {
    /// Any turn, through the hub's gateway.
    #[default]
    Any,
    /// Retired: every account goes through the hub. Kept so a command naming it is refused in
    /// words and an older record reads.
    ///
    /// Retired: every account goes through the hub. Kept so a command that
    /// still names it is refused in words, and an older record reads; the
    /// hub takes such an account over when it starts. Once: only a turn that started from a member's own message,
    /// run by `harness` on `node`, which held the sign-in itself. An opt-in for
    /// any subscription the member wants kept on one machine (one whose
    /// terms allow only one person's interactive use, or one whose harness
    /// cannot be pointed at the gateway). The hub and the gateway never
    /// hold or read its credential, and the gateway never picks it.
    OwnTurns { node: NodeId, harness: String },
}

impl Serves {
    pub fn own_turns(&self) -> bool {
        matches!(self, Serves::OwnTurns { .. })
    }
}

/// The cause an account an older record kept as held by a node is left
/// with when the hub takes it over: the hub never held its sign-in.
pub const SIGN_IN_AGAIN_FOR_THE_HUB: &str = "Sign in again so the hub can use this account";

impl Account {
    /// An account an older record kept as held by a node (`serves:
    /// own_turns`), taken over by the hub: it serves any turn through the
    /// hub from now on, and when the hub holds no credential for it, it
    /// needs signing in again, saying why, rather than sending turns to an
    /// empty credential. Whether anything changed.
    pub fn retire_node_held(&mut self) -> bool {
        if !self.serves.own_turns() {
            return false;
        }
        self.serves = Serves::Any;
        if self.credential.trim().is_empty() {
            self.state = AccountState::SignIn;
            self.cause = Some(SIGN_IN_AGAIN_FOR_THE_HUB.to_owned());
            self.until = None;
        }
        true
    }
}

/// The provider id Antigravity's Google sign-in is under.
pub const ANTIGRAVITY_PROVIDER: &str = "google-antigravity";
/// Where Antigravity's sign-in is reached, in the `gemini` format.
pub const ANTIGRAVITY_ADDRESS: &str = "https://daily-cloudcode-pa.googleapis.com";

/// An Antigravity sign-in as an older record or demo kept it: provider
/// `Google` spoken in `acp`, or at antigravity.google, from when a node
/// held the sign-in. It matches no provider, so it had no browser sign-in
/// and no model refresh.
pub fn legacy_antigravity(provider: &str, format: &str, address: &str) -> bool {
    let provider = provider.trim();
    if provider.eq_ignore_ascii_case(ANTIGRAVITY_PROVIDER) {
        return false;
    }
    let google = provider.eq_ignore_ascii_case("google") || provider.eq_ignore_ascii_case("antigravity");
    let acp = format.trim().eq_ignore_ascii_case("acp");
    let at_antigravity = address.to_ascii_lowercase().contains("antigravity.google");
    (google && acp) || at_antigravity
}

impl Account {
    /// A legacy Antigravity sign-in ([`legacy_antigravity`]) taken onto the
    /// `google-antigravity` provider: its format and address are that
    /// provider's, and with no credential the hub holds, it needs signing
    /// in again. Whether anything changed.
    pub fn adopt_legacy_antigravity(&mut self) -> bool {
        if self.kind != AccountKind::SignIn || !legacy_antigravity(&self.provider, &self.format, &self.address) {
            return false;
        }
        self.provider = ANTIGRAVITY_PROVIDER.to_owned();
        self.format = "gemini".to_owned();
        self.address = ANTIGRAVITY_ADDRESS.to_owned();
        if self.credential.trim().is_empty() {
            self.state = AccountState::SignIn;
            self.cause = Some(SIGN_IN_AGAIN_FOR_THE_HUB.to_owned());
            self.until = None;
        }
        true
    }
}

/// One sign-in or key with a model provider, keyed by its name. The secret
/// stays in the hub and is in no row: a row holds the name it is kept under.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Account {
    pub name: String,
    /// The provider plugin it belongs to.
    #[serde(default)]
    pub provider: String,
    pub kind: AccountKind,
    /// Its plan, as the provider names it.
    #[serde(default)]
    pub plan: String,
    /// The request format its address speaks, by the format's name. An
    /// account speaks one, so a provider reached in two formats is two
    /// accounts.
    pub format: String,
    /// Where it is reached: everything before the format's own paths.
    pub address: String,
    /// The name of its credential in the hub's store. Never the value.
    /// Empty until there is one.
    #[serde(default)]
    pub credential: String,
    /// How its key is put on a request. None: the way its format does.
    #[serde(default)]
    pub key_in: Option<KeyIn>,
    /// The models it serves: each model's name, and its name there (empty: what the model's
    /// names say its provider calls it, else its own name).
    ///
    /// The models it serves: each model's name, and its name there.
    #[serde(default)]
    pub models: BTreeMap<String, String>,
    pub state: AccountState,
    /// Why it is in that state, where there is a reason.
    #[serde(default)]
    pub cause: Option<String>,
    /// When that state ends, where it has an end.
    #[serde(default)]
    pub until: Option<Millis>,
    /// The models it cannot serve for now.
    #[serde(default)]
    pub locks: Vec<ModelLock>,
    /// Its limits, as its provider reports them.
    #[serde(default)]
    pub windows: Vec<Window>,
    /// Billed by use: an API provider's key.
    #[serde(default)]
    pub billed_by_use: bool,
    /// The resets its provider has granted (banked resets). Older rows
    /// also carry an order and caps among accounts: read and let go.
    #[serde(default)]
    pub saved_resets: Vec<SavedReset>,
    /// Whether a small request is sent just after a window ends, so that
    /// the next one starts early.
    #[serde(default)]
    pub warm_up: bool,
    /// Which turns it serves: any, through the hub. Every account goes
    /// through the hub; one an older record kept as held by a node
    /// (`own_turns`) is taken over when the hub starts
    /// ([`Account::retire_node_held`]) and serves nothing until then.
    #[serde(default)]
    pub serves: Serves,
    /// Who may use it. New: everywhere.
    #[serde(default)]
    pub reach: Reach,
    /// What makes a key account an API provider: its preset, label, wire
    /// and linked harnesses. None: a sign-in, or a key account of old.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<crate::api::ApiProvider>,
    /// Its models as a catalog: found at its subscription or named by
    /// hand, each on or off, with what it can do. `models` is what of it
    /// is on. Empty: an account of old, its `models` alone.
    #[serde(default, skip_serializing_if = "crate::catalog::Catalog::is_empty")]
    pub catalog: crate::catalog::Catalog,
    /// Leased turn by turn from pill-router's grant broker: Antigravity's
    /// account where the hub is told of one. The hub holds no credential of
    /// it (`credential` stays empty), renews nothing, reads no limits of it
    /// and sends nothing on it through the gateway; the hub alone makes it
    /// and takes it away (`hub.antigravity_broker`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leased: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// One account as whatever picks an account for a thread sees it: its row,
/// and what is worked out beside it. It has no secret and no place for one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountView {
    pub name: String,
    /// The provider plugin it belongs to.
    #[serde(default)]
    pub provider: String,
    pub kind: AccountKind,
    /// The request format its address speaks, by the format's name.
    pub format: String,
    /// Where it is reached: everything before the format's own paths.
    pub address: String,
    /// The name of its credential. Never the value.
    #[serde(default)]
    pub credential: String,
    /// How its key is put on a request. None: the way its format does.
    #[serde(default)]
    pub key_in: Option<KeyIn>,
    /// The models it serves: each model's name, and its name there (empty: what the model's
    /// names say its provider calls it, else its own name).
    ///
    /// The models it serves: each model's name, and its name there.
    #[serde(default)]
    pub models: BTreeMap<String, String>,
    pub state: AccountState,
    #[serde(default)]
    pub cause: Option<String>,
    #[serde(default)]
    pub until: Option<Millis>,
    /// The models it cannot serve for now.
    #[serde(default)]
    pub locks: Vec<ModelLock>,
    /// Its limits, as its provider reports them.
    #[serde(default)]
    pub windows: Vec<Window>,
    /// Billed by use: an API provider's key.
    #[serde(default)]
    pub billed_by_use: bool,
    /// How many threads are bound to it now.
    #[serde(default)]
    pub threads: u32,
    /// The revision its row was made at: an account removed and added
    /// again under the same name is another account, and whatever was held
    /// for the one before (its credential, above all) is not its own.
    #[serde(default, skip_serializing_if = "Revision::is_zero")]
    pub created_rev: Revision,
    /// How long before its credential lapses the gateway renews it, where
    /// its provider asks for longer than the gateway's own lead. Filled by
    /// the hub from the provider's descriptor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renew_lead_ms: Option<i64>,
    /// The harnesses whose auth is this account
    /// ([`crate::api::harness_auth`]). An API provider serves their
    /// requests and no other harness's. A sign-in serves no request through
    /// the gateway: these run straight on it, and its models are up only
    /// while one does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub harnesses: Vec<String>,
    /// `harnesses` is the whole of what it serves, as the hub works it out
    /// from each harness's auth: empty, it serves none. Off (a gateway run
    /// alone, given its accounts by hand): empty serves any.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_harnesses: bool,
    /// The models it serves that a harness of `harnesses` may not run, by
    /// the harness's id ([`crate::api::harness_id`]): another maker's model
    /// in a maker's harness, or one whose names leave that harness out
    /// ([`crate::api::provider_model_runs_in`]). The gateway sends no
    /// request for one from that harness here. Empty: nothing is withheld
    /// (a gateway run alone, given its accounts by hand).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub withheld: BTreeMap<String, Vec<String>>,
    /// Leased from pill-router's grant broker ([`Account::leased`]): the
    /// hub holds no credential of it, so none is read, renewed or used.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leased: bool,
    /// What each model it serves can do, by its name here, as far as it is
    /// known: told to a harness on the gateway's `GET /v1/models`. Filled
    /// by the hub from the account's catalog and the workspace's models.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_caps: BTreeMap<String, crate::catalog::GatewayModelCaps>,
}

impl AccountView {
    /// Whether the hub keeps this account up: renews its credential, reads
    /// its limits and asks for its models. False for a direct sign-in of a
    /// harness pill ships ([`crate::api::has_account_harness`]) that no
    /// added harness runs on (`harnesses` worked out by the hub and empty:
    /// each is on pill-router or an API provider), so nothing races
    /// pill-router for its single-use refresh token and no member is asked
    /// to sign it in again. True for every other: an API key, one leased
    /// (never renewed or read anyway), one of a provider pill knows no
    /// harness of, and one whose `harnesses` were not worked out
    /// (`only_harnesses` off: a gateway run alone).
    pub fn sign_in_in_use(&self) -> bool {
        !(self.kind == AccountKind::SignIn
            && !self.leased
            && self.only_harnesses
            && crate::api::has_account_harness(&self.provider)
            && self.harnesses.is_empty())
    }
}

impl Account {
    /// The account as a picker sees it, with what was worked out for it.
    pub fn view(&self, threads: u32) -> AccountView {
        AccountView {
            name: self.name.clone(),
            provider: self.provider.clone(),
            kind: self.kind,
            format: self.format.clone(),
            address: self.address.clone(),
            credential: self.credential.clone(),
            key_in: self.key_in.clone(),
            models: self.models.clone(),
            state: self.state,
            cause: self.cause.clone(),
            until: self.until,
            locks: self.locks.clone(),
            windows: self.windows.clone(),
            billed_by_use: self.billed_by_use,
            threads,
            created_rev: self.created_rev,
            renew_lead_ms: None,
            harnesses: Vec::new(),
            only_harnesses: false,
            withheld: Default::default(),
            leased: self.leased,
            model_caps: BTreeMap::new(),
        }
    }
}

/// What was learned about an account from a provider's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "learned", rename_all = "snake_case")]
pub enum Learned {
    /// It cannot serve this model until then.
    Locked {
        model: String,
        until: Millis,
        cause: String,
    },
    /// It is limited as a whole. `until` is empty when no end is known.
    Limited {
        #[serde(default)]
        until: Option<Millis>,
        cause: String,
    },
    /// Its credential was refused, and a new one could not be had.
    SignIn { cause: String },
}

/// How a sign-in is carried out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignInShape {
    /// The person signs in anywhere and pastes back what the provider
    /// shows.
    Paste,
    /// The person enters a short code on the provider's site.
    DeviceCode,
    /// The provider sends the browser back to the machine it is on, where
    /// a helper catches it.
    LocalReturn,
    /// The harness on the account's node signs in itself and keeps the sign-in there; the hub
    /// only relays the address to open. Nothing is handed in through the hub.
    ///
    /// The harness on the account's node signs in itself and keeps the
    /// sign-in there. The node gives the hub the address to open, which the
    /// hub holds and sends to the member's devices as for any sign-in, and
    /// says how it ended. Nothing is handed in through the hub.
    OnNode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignInState {
    /// Waiting for the person, or for the helper.
    Waiting,
    /// What was pasted or caught is with the provider.
    Checking,
    Done,
    Failed,
    Lapsed,
}

/// What catches a local return on the machine the browser is on, and
/// passes it to the hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SignInHelper {
    /// A node on that machine.
    Node { node: NodeId },
    /// The desktop shell on that machine.
    Device { device: DeviceId },
}

/// A sign-in in progress for an account, keyed by the account's name. It
/// lets one device start and another finish.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SignIn {
    /// The account, by name.
    pub account: String,
    pub shape: SignInShape,
    pub state: SignInState,
    pub lapses_at: Millis,
    /// The helper the member named when they started the sign-in. The hub
    /// finishes it for that helper; nobody else but a member may.
    #[serde(default)]
    pub helper: Option<SignInHelper>,
    /// Why it failed, when it did.
    #[serde(default)]
    pub cause: Option<String>,
    pub started: Stamp,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl SignIn {
    /// The link a member opens to finish an account's sign-in: a client
    /// shows the sign-in it names.
    pub fn link(account: &str) -> String {
        let mut out = String::from("pill://sign-in/");
        for byte in account.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                out.push(byte as char);
            } else {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
        out
    }
}

/// Whether a harness is the workspace's yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HarnessStatus {
    /// Shipped as a default and not added: setup offers it, and nothing
    /// installs it or runs in it.
    Available,
    /// A member added it.
    #[default]
    Added,
}

/// A harness the workspace runs, keyed by its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Harness {
    pub name: String,
    /// Available or added. A row from before this field is added.
    #[serde(default)]
    pub state: HarnessStatus,
    /// Its picture, by where it is kept. Given when the harness is added;
    /// the product ships no harness and no picture.
    #[serde(default)]
    pub icon: Option<String>,
    /// The version every node should have.
    pub version: String,
    /// Where it comes from.
    #[serde(default)]
    pub from: String,
    /// What a node writes before a run: the hub's address, how long to
    /// wait, the names of models.
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    /// Why a harness pill no longer runs could not be taken out at the
    /// hub's start (tried again at the next one). None otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retire_failed: Option<String>,
    pub rev: Revision,
    pub created_rev: Revision,
}

// -------------------------------------------------- connection and source

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ConnectionState {
    /// It runs in test first, and after its reader changes.
    Test,
    Ok,
    Failing {
        since: Millis,
    },
    SignIn,
    /// The reader itself fails and a thread must repair it.
    Broken,
}

/// Where a connection's reader runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum RunsOn {
    Node {
        node: NodeId,
    },
    /// Any node of a kind, as a free string.
    Kind {
        kind: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReaderVersion {
    pub number: u32,
    /// Where the harness's text is kept.
    pub blob: String,
    pub by: Actor,
    pub at: Millis,
}

/// A small program that reads from or acts on an outside tool, kept in
/// versions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reader {
    #[serde(default)]
    pub versions: Vec<ReaderVersion>,
    pub runs_on: RunsOn,
}

/// An option a person may set on something a connection reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReadOption {
    pub name: String,
    /// The choices it offers. Empty means free text.
    #[serde(default)]
    pub choices: Vec<String>,
}

/// One thing a connection can read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Readable {
    pub what: String,
    #[serde(default)]
    pub options: Vec<ReadOption>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RequirementKind {
    SignIn,
    Secret,
    /// A tool on the node.
    Tool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Requirement {
    pub kind: RequirementKind,
    #[serde(default)]
    pub name: String,
}

/// What a connection says about itself. The interface draws a connection's
/// options from this and knows nothing else about the tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Declares {
    /// Whether its reader answers `health()`. Every connection does: one
    /// that does not cannot be added.
    #[serde(default = "answers_health")]
    pub health: bool,
    /// What it can read.
    #[serde(default)]
    pub reads: Vec<Readable>,
    /// The kinds of thing it reports.
    #[serde(default)]
    pub things: Vec<String>,
    /// The kinds of event it reports.
    #[serde(default)]
    pub events: Vec<String>,
    /// What it can do, such as send a message or change a state.
    #[serde(default)]
    pub does: Vec<String>,
    /// What it needs.
    #[serde(default)]
    pub needs: Vec<Requirement>,
}

fn answers_health() -> bool {
    true
}

impl Default for Declares {
    fn default() -> Self {
        Declares {
            health: true,
            reads: Vec::new(),
            things: Vec::new(),
            events: Vec::new(),
            does: Vec::new(),
            needs: Vec::new(),
        }
    }
}

/// How an integration runs and is health-checked on its node.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ConnectionBackend {
    /// A versioned reader script (for routine reads/polling and actions).
    #[default]
    Reader,
    /// An already-installed CLI program on the node.
    Cli {
        /// Executable name or path on the node (non-empty).
        program: String,
        /// Optional argv health probe executed directly without a shell
        /// (e.g. `["tool", "status"]`). Empty falls back to executable lookup.
        #[serde(default)]
        health_cmd: Vec<String>,
        /// Optional skill name associated with this CLI on the node.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        skill: Option<String>,
    },
    /// An MCP server configured on the node (stdio or HTTP).
    Mcp {
        /// MCP server name (matching the node's MCP config).
        server: String,
        /// Optional tool name to probe (empty -> initialize + tools/list check).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        health_tool: Option<String>,
    },
}

impl ConnectionBackend {
    /// Whether it runs a versioned reader script.
    pub fn is_reader(&self) -> bool {
        matches!(self, ConnectionBackend::Reader)
    }
}

/// A way to read from or act on an outside tool. None ships with the
/// product: a thread makes one when it is needed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Connection {
    pub id: ConnectionId,
    pub name: String,
    /// Its versions and where it runs. A CLI or MCP integration keeps a
    /// version marker here too, so a check is fenced to its latest version.
    pub reader: Reader,
    /// How it runs and is health-checked: a reader script, a CLI or an MCP
    /// server on its node.
    #[serde(default)]
    pub backend: ConnectionBackend,
    /// One line on what it is for, shown to threads choosing a tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// When to use it, in plain words (over which other integration, when
    /// to avoid it, or only when asked), shown to threads choosing a tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_when: Option<String>,
    /// When the hub last checked it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked: Option<Millis>,
    /// Why its last check was not `ok`, as the hub said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reason: Option<String>,
    #[serde(default)]
    pub declares: Declares,
    /// The name of a credential in the hub's store. Never the value.
    #[serde(default)]
    pub credential: Option<String>,
    /// The thread that made it.
    #[serde(default)]
    pub made_by: Option<ThreadId>,
    pub state: ConnectionState,
    /// Who may use it. New: its project, when a project's thread made it;
    /// else everywhere.
    #[serde(default)]
    pub reach: Reach,
    /// What kind of integration it is (`email`, `calendar`), as declared
    /// when it was made or updated: two of one kind compete for a thread.
    /// Empty, its kind is worked out from what it declares.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Connection {
    /// Its kind among integrations: the declared one; else, by what it
    /// reads, reports and does, so two that declare the same are of one
    /// kind; one that declares nothing is like no other.
    pub fn integration_kind(&self) -> String {
        if let Some(kind) = self
            .kind
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
        {
            return kind.to_lowercase();
        }
        let mut said: Vec<String> = self
            .declares
            .reads
            .iter()
            .map(|read| format!("reads {}", read.what.trim().to_lowercase()))
            .collect();
        said.extend(
            self.declares
                .things
                .iter()
                .map(|thing| format!("reports {}", thing.trim().to_lowercase())),
        );
        said.extend(
            self.declares
                .does
                .iter()
                .map(|does| format!("does {}", does.trim().to_lowercase())),
        );
        said.sort();
        said.dedup();
        if said.is_empty() {
            return format!("connection {}", self.id);
        }
        format!("connection: {}", said.join(", "))
    }
}

// -------------------------------------------------------------------- reach

/// Which projects a resource reaches.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProjectReach {
    /// No project.
    None,
    /// Every project, except those in a sealed compartment.
    #[default]
    All,
    /// These projects, sealed or not.
    Only {
        #[serde(default)]
        projects: Vec<ProjectId>,
    },
    /// Every project in these compartments, now and later, sealed or not.
    Compartments {
        #[serde(default)]
        compartments: Vec<CompartmentId>,
    },
}

/// Which threads a resource reaches beside those of the projects it reaches.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ThreadReach {
    /// None beyond its projects'.
    None,
    /// Every thread outside projects.
    #[default]
    AllOutside,
    /// These threads, by their root: a thread's helpers and handoffs are
    /// reached with it. Never into a sealed compartment.
    Only {
        #[serde(default)]
        threads: Vec<ThreadId>,
    },
}

/// Who may use it (new: everywhere). A sealed compartment's project is reached only by a reach
/// naming it or its compartment; `All`, a thread or a line never.
///
/// Who may use a resource: an account, a place, a connection, a Git
/// account, a line or something only so many may hold. New: everywhere. A project in a sealed compartment
/// is reached only by a reach that names its compartment or the project
/// itself; `All`, a thread or a line never reaches into it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reach {
    #[serde(default)]
    pub projects: ProjectReach,
    #[serde(default)]
    pub threads: ThreadReach,
    /// Assistant lines, by the channel's name: a thread replying on one is
    /// reached.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    /// Projects never reached, whatever else says.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<ProjectId>,
}

/// What a reach is asked about: a thread, or a project's work, seen from
/// its root thread. Helpers and handoffs carry their root's, so none
/// escapes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReachCtx {
    /// The root thread's project. None: outside projects.
    pub project: Option<ProjectId>,
    /// That project's compartment.
    pub compartment: Option<CompartmentId>,
    /// Whether that compartment is sealed.
    pub sealed: bool,
    /// The root thread, where a thread is asked about.
    pub root: Option<ThreadId>,
    /// The line the root thread replies on, by the channel's name.
    pub line: Option<String>,
}

impl ReachCtx {
    /// Work of a project, or outside projects, with no thread.
    pub fn project(project: Option<&Project>, compartment: Option<&Compartment>) -> ReachCtx {
        ReachCtx {
            project: project.map(|p| p.id.clone()),
            compartment: compartment.map(|c| c.id.clone()),
            sealed: compartment.is_some_and(|c| c.sealed),
            root: None,
            line: None,
        }
    }

    /// Where this work is, in words: its compartment and project.
    pub fn key(&self) -> String {
        match (&self.compartment, &self.project) {
            (Some(compartment), _) => format!("compartment:{compartment}"),
            (None, Some(project)) => format!("project:{project}"),
            (None, None) => "outside".into(),
        }
    }
}

impl Reach {
    /// Every project not sealed off, and every thread outside projects.
    pub fn everywhere() -> Reach {
        Reach::default()
    }

    /// Nothing at all: the resource is kept from every thread.
    pub fn nowhere() -> Reach {
        Reach {
            projects: ProjectReach::None,
            threads: ThreadReach::None,
            lines: Vec::new(),
            except: Vec::new(),
        }
    }

    pub fn is_everywhere(&self) -> bool {
        *self == Reach::everywhere()
    }

    /// Whether it names this project, or its compartment, outright.
    pub fn names(&self, project: &ProjectId, compartment: Option<&CompartmentId>) -> bool {
        if self.except.contains(project) {
            return false;
        }
        match &self.projects {
            ProjectReach::Only { projects } => projects.contains(project),
            ProjectReach::Compartments { compartments } => {
                compartment.is_some_and(|c| compartments.contains(c))
            }
            _ => false,
        }
    }

    /// Whether the work may use it.
    pub fn covers(&self, ctx: &ReachCtx) -> bool {
        if let Some(project) = &ctx.project {
            if self.except.contains(project) {
                return false;
            }
            if self.names(project, ctx.compartment.as_ref()) {
                return true;
            }
            // Sealed: nothing broader, no thread and no line, reaches in.
            if ctx.sealed {
                return false;
            }
            if self.projects == ProjectReach::All {
                return true;
            }
        } else if ctx.sealed {
            // Sealed outside every project (a root that could not be
            // found): nothing names it, so nothing reaches it.
            return false;
        } else if self.threads == ThreadReach::AllOutside {
            return true;
        }
        if let (ThreadReach::Only { threads }, Some(root)) = (&self.threads, &ctx.root) {
            if threads.contains(root) {
                return true;
            }
        }
        ctx.line
            .as_ref()
            .is_some_and(|line| self.lines.iter().any(|l| l == line))
    }

    /// Whether it covers the work by naming it, rather than by reaching
    /// everything: of one kind, such a resource wins over a broad one.
    pub fn names_ctx(&self, ctx: &ReachCtx) -> bool {
        if !self.covers(ctx) {
            return false;
        }
        if let Some(project) = &ctx.project {
            if self.names(project, ctx.compartment.as_ref()) {
                return true;
            }
        }
        if let (ThreadReach::Only { threads }, Some(root)) = (&self.threads, &ctx.root) {
            if threads.contains(root) {
                return true;
            }
        }
        ctx.line
            .as_ref()
            .is_some_and(|line| self.lines.iter().any(|l| l == line))
    }

    /// The same reach with its lists sorted and without repeats.
    pub fn tidy(mut self) -> Reach {
        match &mut self.projects {
            ProjectReach::Only { projects } => {
                projects.sort();
                projects.dedup();
            }
            ProjectReach::Compartments { compartments } => {
                compartments.sort();
                compartments.dedup();
            }
            _ => {}
        }
        if let ThreadReach::Only { threads } = &mut self.threads {
            threads.sort();
            threads.dedup();
        }
        self.lines.sort();
        self.lines.dedup();
        self.except.sort();
        self.except.dedup();
        self
    }
}

/// A thread as a reach sees it: as itself, as every project its parents
/// sit in, and as its root thread. A resource serves it only when it covers
/// all of them, so a helper or a handoff never reaches past any thread it
/// came from, a sealed one between it and its root included.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reaching {
    pub own: ReachCtx,
    pub root: ReachCtx,
    /// The work of the parents between it and its root that sit in a
    /// project, each project once, nearest first; none that `own` or
    /// `root` already is.
    pub between: Vec<ReachCtx>,
}

impl Reaching {
    /// Work with no thread: a project's, or outside projects.
    pub fn work(ctx: ReachCtx) -> Reaching {
        Reaching {
            own: ctx.clone(),
            root: ctx,
            between: Vec::new(),
        }
    }

    /// Every side a reach must cover: itself, its parents', its root's.
    pub fn sides(&self) -> impl Iterator<Item = &ReachCtx> {
        std::iter::once(&self.own)
            .chain(self.between.iter())
            .chain(std::iter::once(&self.root))
    }

    pub fn covers(&self, reach: &Reach) -> bool {
        self.sides().all(|side| reach.covers(side))
    }

    /// Whether any side is in a sealed compartment.
    pub fn sealed(&self) -> bool {
        self.sides().any(|side| side.sealed)
    }

    /// Whether any side is sealed in no known compartment: a parent named
    /// but not found, or past `ROOT_DEPTH`, which `reaching_of` reads as a
    /// sealed root outside every project. Which wall the work is on is not
    /// known, so whatever is kept or shown by compartment must fail closed:
    /// `compartment()` and `sealed_in` alone miss this side.
    pub fn unknown_wall(&self) -> bool {
        self.sides().any(|side| side.sealed && side.compartment.is_none())
    }

    /// Whether it covers this by naming it, not only broadly.
    pub fn named_by(&self, reach: &Reach) -> bool {
        self.covers(reach) && self.sides().any(|side| reach.names_ctx(side))
    }

    /// The compartment a usage record is kept under: the root's when it is
    /// sealed, else the nearest sealed side's (so sealed work below an open
    /// root is never counted under the open compartment), else the root's,
    /// else the thread's own.
    pub fn compartment(&self) -> Option<&CompartmentId> {
        if self.root.sealed && self.root.compartment.is_some() {
            return self.root.compartment.as_ref();
        }
        self.sides()
            .find(|side| side.sealed && side.compartment.is_some())
            .and_then(|side| side.compartment.as_ref())
            .or(self.root.compartment.as_ref())
            .or(self.own.compartment.as_ref())
    }

    /// The side to name when nothing covers it: the nearest sealed one,
    /// else the thread's own.
    pub fn blocker(&self) -> &ReachCtx {
        self.sides().find(|side| side.sealed).unwrap_or(&self.own)
    }
}

/// How a reach finds the rows it reads: the record's store, or the hub's
/// copy of it.
pub trait ReachLookup {
    type Error;
    fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, Self::Error>;
    fn project(&self, id: &ProjectId) -> Result<Option<Project>, Self::Error>;
    fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, Self::Error>;
}

/// The line a thread replies on: the channel its last channel message came
/// from, else the channel it came from.
pub fn line_of(thread: &Thread) -> Option<String> {
    thread
        .reply_on
        .as_ref()
        .map(|on| on.channel.clone())
        .or_else(|| match &thread.origin {
            ThreadOrigin::Channel { channel, .. } => Some(channel.clone()),
            _ => None,
        })
}

/// The most parents a thread's root is looked for through.
pub const ROOT_DEPTH: usize = 64;

/// A thread's root: its parent's root, through helpers and handoffs, walked
/// as `reaching_of` and `lineage_depth` walk it (at most `ROOT_DEPTH`
/// parents). `None` when the root cannot be known: a parent named but not
/// found, a parent still named once `ROOT_DEPTH` parents are found, or a
/// lineage that loops back on itself. A caller fails closed on `None`.
/// `reaching_of` reads a missing parent, and a lineage past `ROOT_DEPTH`
/// (a loop longer than that among them), as a sealed root in no compartment
/// (`Reaching::unknown_wall`); a shorter loop it roots at its last distinct
/// thread instead, so `root_of` is stricter there than `reaching_of`.
pub fn root_of<L: ReachLookup>(thread: &Thread, look: &L) -> Result<Option<Thread>, L::Error> {
    let mut seen = vec![thread.id.clone()];
    let mut at = thread.clone();
    loop {
        let Some(parent) = at.parent.as_ref().map(|p| p.thread.clone()) else {
            return Ok(Some(at));
        };
        if seen.contains(&parent) || seen.len() > ROOT_DEPTH {
            return Ok(None);
        }
        match look.thread(&parent)? {
            Some(up) => {
                seen.push(parent);
                at = up;
            }
            None => return Ok(None),
        }
    }
}

/// How many parents a thread has above it, through helpers and handoffs,
/// counted to `ROOT_DEPTH` as `reaching_of` walks them. `None` when:
///
/// - a parent is still named once `ROOT_DEPTH` parents are found, whether
///   or not that next parent exists (as `reaching_of` peeks past its last
///   step and reads its root as missing, sealed in no compartment);
/// - the lineage loops back on itself. Here `reaching_of` differs: it
///   stops at the last distinct thread and takes it as the root. Only a
///   damaged record holds a loop; no command makes one.
///
/// Within `ROOT_DEPTH`, a parent named but not found ends the walk: the
/// parents found are counted, and `reaching_of` reads the missing one as
/// sealed.
pub fn lineage_depth<L: ReachLookup>(thread: &Thread, look: &L) -> Result<Option<usize>, L::Error> {
    let mut seen = vec![thread.id.clone()];
    let mut at = thread.clone();
    loop {
        let Some(parent) = at.parent.as_ref().map(|p| p.thread.clone()) else {
            return Ok(Some(seen.len() - 1));
        };
        if seen.contains(&parent) || seen.len() > ROOT_DEPTH {
            return Ok(None);
        }
        match look.thread(&parent)? {
            Some(up) => {
                seen.push(parent);
                at = up;
            }
            None => return Ok(Some(seen.len() - 1)),
        }
    }
}

/// What a reach is asked about for work of a project, or outside one.
pub fn reach_ctx_of<L: ReachLookup>(
    project: Option<&ProjectId>,
    look: &L,
) -> Result<ReachCtx, L::Error> {
    let Some(project) = project else {
        return Ok(ReachCtx::default());
    };
    let compartment = match look.project(project)?.and_then(|p| p.compartment) {
        Some(id) => look.compartment(&id)?,
        None => None,
    };
    Ok(ReachCtx {
        project: Some(project.clone()),
        compartment: compartment.as_ref().map(|c| c.id.clone()),
        sealed: compartment.is_some_and(|c| c.sealed),
        root: None,
        line: None,
    })
}

/// A thread as a reach sees it. Its parents are walked to its root (at
/// most `ROOT_DEPTH`): a thread outside projects is the work of its nearest
/// parent in a project, and every parent in a project between it and its
/// root is a side the reach must cover too, so a sealed thread in the middle
/// of a chain is never skipped.
///
/// A parent named but absent, or one still named past `ROOT_DEPTH`, makes
/// the root an unknown wall: `ReachCtx { sealed: true, project: None,
/// compartment: None }`. Then `sealed()` and `unknown_wall()` hold while
/// `sealed_in` and `compartment()` may say nothing, so a caller that keeps
/// or shows anything by wall checks `sealed()` or `unknown_wall()`, never
/// `sealed_in` or `compartment()` alone.
pub fn reaching_of<L: ReachLookup>(thread: &Thread, look: &L) -> Result<Reaching, L::Error> {
    // The chain from the thread up to its root, the thread first.
    let mut chain = vec![thread.clone()];
    // A parent named but not found, or past `ROOT_DEPTH`: the root is not
    // known, so it is read as sealed in no compartment and nothing reaches it.
    let mut missing_parent: Option<ThreadId> = None;
    let next_parent = |at: &Thread, chain: &[Thread]| {
        at.parent
            .as_ref()
            .map(|p| p.thread.clone())
            .filter(|parent| !chain.iter().any(|t| t.id == *parent))
    };
    for _ in 0..ROOT_DEPTH {
        let at = chain.last().expect("the thread itself");
        let Some(parent) = next_parent(at, &chain) else {
            break;
        };
        match look.thread(&parent)? {
            Some(up) => chain.push(up),
            None => {
                missing_parent = Some(parent);
                break;
            }
        }
    }
    if missing_parent.is_none() {
        // The walk ran out of steps with a parent still to look for.
        missing_parent = next_parent(chain.last().expect("the thread itself"), &chain);
    }
    let root = chain.last().expect("the thread itself").clone();
    let root_id = missing_parent.clone().unwrap_or_else(|| root.id.clone());
    // A helper outside projects works for its nearest parent in a project.
    let own_project = chain.iter().find_map(|t| t.project.clone());
    let mut own = reach_ctx_of(own_project.as_ref(), look)?;
    own.root = Some(root_id.clone());
    own.line = line_of(thread);
    let of_root = match &missing_parent {
        Some(missing) => ReachCtx {
            project: None,
            compartment: None,
            sealed: true,
            root: Some(missing.clone()),
            line: None,
        },
        None => {
            let mut of_root = reach_ctx_of(root.project.as_ref(), look)?;
            of_root.root = Some(root_id.clone());
            of_root.line = line_of(&root);
            of_root
        }
    };
    let mut between: Vec<ReachCtx> = Vec::new();
    // The parents strictly between the thread and its root: none for a
    // root, or a thread whose parent is its root. With the root missing,
    // every parent found is between.
    let found_between = if missing_parent.is_some() {
        chain.len().saturating_sub(1)
    } else {
        chain.len().saturating_sub(2)
    };
    for up in chain.iter().skip(1).take(found_between) {
        let Some(project) = &up.project else {
            continue;
        };
        if own.project.as_ref() == Some(project)
            || of_root.project.as_ref() == Some(project)
            || between.iter().any(|b| b.project.as_ref() == Some(project))
        {
            continue;
        }
        let mut side = reach_ctx_of(Some(project), look)?;
        side.root = Some(root_id.clone());
        side.line = line_of(up);
        between.push(side);
    }
    Ok(Reaching {
        own,
        root: of_root,
        between,
    })
}

/// A company's or a client's projects, kept together. Sealed, its
/// projects use only what names it or them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Compartment {
    pub id: CompartmentId,
    pub name: String,
    #[serde(default)]
    pub sealed: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// Something a reach is set on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReachTarget {
    Account { account: String },
    Place { place: PlaceId },
    Connection { connection: ConnectionId },
    GitAccount { git_account: GitAccountId },
    /// A line: the threads that may send on it.
    Channel { channel: String },
    /// Something only so many threads may hold at once.
    Resource { resource: ResourceId },
    /// A machine's Isolated VM (`vm:<node>`), apart from the machine.
    NodeVm { node: NodeId },
    /// A sandbox provider (`sandbox:<provider>`).
    SandboxProvider { provider: SandboxProviderId },
}

impl ReachTarget {
    /// The row it names.
    pub fn row(&self) -> RowRef {
        match self {
            ReachTarget::Account { account } => RowRef::new(RowKind::Account, account.clone()),
            ReachTarget::Place { place } => RowRef::new(RowKind::Place, place.to_string()),
            ReachTarget::Connection { connection } => {
                RowRef::new(RowKind::Connection, connection.to_string())
            }
            ReachTarget::GitAccount { git_account } => {
                RowRef::new(RowKind::GitAccount, git_account.to_string())
            }
            ReachTarget::Channel { channel } => RowRef::new(RowKind::Channel, channel.clone()),
            ReachTarget::Resource { resource } => RowRef::new(RowKind::Resource, resource.to_string()),
            ReachTarget::NodeVm { node } => RowRef::new(RowKind::Node, node.to_string()),
            // A provider is kept on the workspace's row.
            ReachTarget::SandboxProvider { .. } => RowRef::new(RowKind::Workspace, WORKSPACE_KEY),
        }
    }
}

impl From<&Integration> for ReachTarget {
    fn from(integration: &Integration) -> ReachTarget {
        match integration {
            Integration::Connection { connection } => ReachTarget::Connection {
                connection: connection.clone(),
            },
            Integration::GitAccount { git_account } => ReachTarget::GitAccount {
                git_account: git_account.clone(),
            },
        }
    }
}

/// An integration, by its row.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Integration {
    Connection { connection: ConnectionId },
    GitAccount { git_account: GitAccountId },
}

impl Integration {
    /// Its row's id: `con_…` or `gac_…`.
    pub fn id(&self) -> &str {
        match self {
            Integration::Connection { connection } => connection.as_str(),
            Integration::GitAccount { git_account } => git_account.as_str(),
        }
    }
}

/// One integration a thread might be offered: its row, its kind (an
/// inbox, a forge), and its reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub integration: Integration,
    pub kind: String,
    pub reach: Reach,
}

/// What a thread is offered: only the integrations whose reach covers it,
/// never one borrowed from elsewhere. Of one kind, one whose reach names
/// the thread's project, compartment, root thread or line wins over one
/// that reaches it only broadly; two still level are both returned, and
/// the thread may use either until the member chooses one
/// (`thread.integration_choose`).
pub fn offered(offers: &[Offer], reaching: &Reaching) -> Vec<Integration> {
    let covered: Vec<&Offer> = offers
        .iter()
        .filter(|offer| reaching.covers(&offer.reach))
        .collect();
    let mut out: Vec<Integration> = covered
        .iter()
        .filter(|offer| {
            reaching.named_by(&offer.reach)
                || !covered
                    .iter()
                    .any(|other| other.kind == offer.kind && reaching.named_by(&other.reach))
        })
        .map(|offer| offer.integration.clone())
        .collect();
    out.sort();
    out
}

/// How the sessions in a source are written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceFormat {
    /// A harness's own, read by that harness's entry.
    Harness { harness: String },
    /// pill.dev's session format, in `sessions-format.md`.
    Open,
}

/// Where reading a source stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceState {
    /// Its sessions are being indexed.
    #[default]
    Indexing,
    Ready,
    /// Its node is not connected.
    Offline,
    Failed {
        reason: String,
    },
}

/// A folder of past sessions on a node, read in place. Keyed by node and
/// path. A session in a source is not a thread and has no index row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionSource {
    pub node: NodeId,
    pub path: String,
    #[serde(default)]
    pub name: String,
    pub format: SourceFormat,
    /// The project its sessions belong to, so that they follow its memory
    /// switch; none, the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// How many sessions it holds, and how many are indexed.
    #[serde(default)]
    pub sessions: u64,
    #[serde(default)]
    pub indexed: u64,
    /// How many of them the hub holds whole, entries and all, so they are
    /// read and recalled on the hub even when the node is away.
    #[serde(default)]
    pub ingested: u64,
    /// How many its node could not read whole: read from the node when
    /// opened, and tried again.
    #[serde(default)]
    pub unreadable: u64,
    /// How many folders (or entries) under it its node could not read: the
    /// sessions in them are not read until it can.
    #[serde(default)]
    pub unreadable_folders: u64,
    #[serde(default)]
    pub state: SourceState,
    /// When the hub last read it.
    #[serde(default)]
    pub last_read: Option<Millis>,
    pub rev: Revision,
    pub created_rev: Revision,
}

// ---------------------------------------------------------------------- git

/// The forge a Git account is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Forge {
    Github,
    Gitlab,
    Forgejo,
    /// Another forge, reached at its `base_url`.
    Other,
}

impl Forge {
    pub fn as_str(self) -> &'static str {
        match self {
            Forge::Github => "github",
            Forge::Gitlab => "gitlab",
            Forge::Forgejo => "forgejo",
            Forge::Other => "other",
        }
    }

    /// Its own host, where it has one.
    pub fn host(self) -> Option<&'static str> {
        match self {
            Forge::Github => Some("github.com"),
            Forge::Gitlab => Some("gitlab.com"),
            Forge::Forgejo | Forge::Other => None,
        }
    }

    /// The CLI a node signs in to it with, where there is a usual one.
    pub fn program(self) -> Option<&'static str> {
        match self {
            Forge::Github => Some("gh"),
            Forge::Gitlab => Some("glab"),
            Forge::Forgejo => Some("fj"),
            Forge::Other => None,
        }
    }
}

/// How a Git account signs in. Either way pill.dev never holds a token's
/// value: a CLI keeps its own, and an app sign-in names the secret kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GitSignIn {
    /// A CLI already signed in on a node (`gh`, `glab`, `fj`): that node
    /// uses its own login for the account's work.
    Cli {
        node: NodeId,
        /// The CLI. Left out, the forge's usual one.
        #[serde(default)]
        program: String,
    },
    /// Signed in through pill.dev: the name of its kept secret, and `how` it was got (a pasted
    /// token, an OAuth sign-in, or the forge's single sign-on).
    ///
    /// Signed in through pill.dev: the name of the secret kept for it, and
    /// how that secret was got (`how`): a token pasted in, an OAuth sign-in,
    /// or a single sign-on through the forge. Written `token` too.
    #[serde(alias = "token")]
    App {
        /// Left empty with a pasted token (`token` on the command): the hub
        /// names the secret it keeps it under.
        #[serde(default)]
        secret_ref: String,
        #[serde(default, skip_serializing_if = "GitAuth::is_token")]
        how: GitAuth,
    },
}

/// How an app sign-in's secret was got. The forge is asked who it is the
/// same way for each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GitAuth {
    /// A personal access token, pasted in.
    #[default]
    Token,
    /// An OAuth sign-in with the forge.
    Oauth,
    /// A single sign-on through the forge's organisation.
    Sso,
}

impl GitAuth {
    pub fn is_token(&self) -> bool {
        *self == GitAuth::Token
    }

    pub fn as_str(self) -> &'static str {
        match self {
            GitAuth::Token => "token",
            GitAuth::Oauth => "oauth",
            GitAuth::Sso => "sso",
        }
    }
}

/// How a Git account was last found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GitAccountState {
    #[default]
    Unchecked,
    Ok,
    Failing,
}

/// An account on a Git forge, for a project's repositories, its pull
/// requests and their checks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GitAccount {
    pub id: GitAccountId,
    pub forge: Forge,
    /// Such as `github.com`, or a self-hosted forge's host.
    pub host: String,
    /// Where the forge is reached, for one that is not at its host's root
    /// or is `other`. Empty: `https://` and the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    pub login: String,
    pub sign_in: GitSignIn,
    /// Who may use it. New: everywhere.
    #[serde(default)]
    pub reach: Reach,
    #[serde(default)]
    pub state: GitAccountState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The member's own forge profile it moved onto, not one made for it.
    ///
    /// Set once by `hub.integration_migrate_git`, so the account never
    /// moves again, even once that profile is removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_onto: Option<IntegrationProfileId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl GitAccount {
    /// Its kind among integrations: its forge's host, so two accounts on
    /// one host, which could serve the same repository, are of one kind.
    pub fn integration_kind(&self) -> String {
        format!("git: {}", self.host.trim().to_lowercase())
    }
}

/// Where a pull request stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PrState {
    #[default]
    Open,
    Draft,
    Merged,
    Closed,
}

impl PrState {
    /// Still open to work on.
    pub fn open(self) -> bool {
        matches!(self, PrState::Open | PrState::Draft)
    }
}

/// Where a check stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Queued,
    Running,
    Passed,
    Failed,
    Skipped,
    Cancelled,
}

/// A note on a line of a file: a failing test or lint, or a review comment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LineNote {
    pub path: String,
    pub line: u32,
    /// Where it ends, for a note on more than one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    pub text: String,
}

/// One of a pull request's checks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PrCheck {
    pub name: String,
    pub state: CheckState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The failing lines, where the forge gives them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<LineNote>,
}

/// What a reviewer said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewVerdict {
    Approved,
    ChangesRequested,
    Commented,
}

/// A review, or a comment in one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PrReview {
    /// Who, by their login on the forge.
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<ReviewVerdict>,
    #[serde(default)]
    pub text: String,
    /// Its place in the diff, for a comment on a line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<LineNote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Millis>,
}

/// The wall a project-less pull request's tie (`PrLink.project == None`)
/// was made on, pinned so moving its item, its thread, or an ancestor
/// thread across a sealed wall never carries the tie across. A tie in a
/// project is pinned by that project instead (`PrLink.project`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WallPin {
    /// Outside every sealed compartment.
    Open,
    /// Wholly inside one sealed compartment.
    Sealed { compartment: CompartmentId },
    /// Across a wall: seen by nobody but the member.
    Straddle,
}

impl From<crate::registry::Wall> for WallPin {
    fn from(wall: crate::registry::Wall) -> WallPin {
        match wall {
            crate::registry::Wall::Open => WallPin::Open,
            crate::registry::Wall::Sealed(compartment) => WallPin::Sealed { compartment },
            crate::registry::Wall::Straddle => WallPin::Straddle,
        }
    }
}

impl From<&crate::registry::Wall> for WallPin {
    fn from(wall: &crate::registry::Wall) -> WallPin {
        WallPin::from(wall.clone())
    }
}

/// A pull request tied to an item or a thread, with its checks and
/// reviews as the hub last read them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PrLink {
    pub id: PrLinkId,
    pub git_account: GitAccountId,
    /// `owner/name` on the account's forge.
    pub repo: String,
    pub number: u64,
    #[serde(default)]
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The project of its item or thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// In no project, the wall its item and thread were on when it was
    /// tied (or, for one tied before walls were pinned, when it was first
    /// moved): it is seen only from that wall. Always none in a project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<WallPin>,
    #[serde(default)]
    pub title: String,
    /// Its head branch's name, as the forge last said: a name in its head
    /// repository, which is `repo` only when `fork` is `Some(false)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Whether its head branch is in another repository than `repo`, the
    /// one it merges into (a fork's pull request), as the forge last said;
    /// none while it has not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<bool>,
    #[serde(default)]
    pub state: PrState,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<PrCheck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<PrReview>,
    /// When the hub last read it from the forge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<Millis>,
    pub rev: Revision,
    pub created_rev: Revision,
}
