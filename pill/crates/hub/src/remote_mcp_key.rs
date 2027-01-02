//! A hosted MCP server's API key (`api_key_guided` on a `remote_mcp`
//! integration: Browser Use Cloud's).
//!
//! A hosted server is called by the hub itself (`hub_direct`), so its key
//! is kept where a hosted server's OAuth sign-in is kept: sealed in the
//! hub's key store under the profile's sign-in key
//! ([`crate::remote_mcp::token_key`]), as a [`RemoteMcpTokens`] whose access
//! token is the key and which never renews. Nothing reaches a machine.
//! From there it is used as any sign-in is ([`crate::mcp_proxy`]): sent in
//! its manifest's allowlisted header ([`crate::remote_mcp::McpAuth`]) over
//! public HTTPS to the profile's own server alone (and, to check it, to its
//! service's own fixed address where the hub knows one, [`site_check`]),
//! never across a redirect, scrubbed from whatever the server says, and let go with its
//! profile or connection ([`crate::remote_mcp_oauth::sign_in_keys`]).
//!
//! The owner's setup commands for such a profile are answered here, never
//! sent to a machine ([`setup`]):
//! - `integration.profile_secret_set`: the key checked (one printable
//!   line, at most [`KEY_MOST`] bytes) and kept;
//! - `integration.profile_secret_clear`: let go, and the profile signed out
//!   quietly (the member's own doing: no health alert);
//! - `integration.profile_test`: the server called with it, `initialize`,
//!   `tools/list` and the manifest's one read-only `test_mcp_tool`
//!   ([`crate::remote_mcp_oauth::probe_session`]), since a server may list
//!   its tools to anyone; then its service's own check, where it has one
//!   (RentCast's: no free tool of its server reads the key). Where nothing
//!   read the key (`auth.remote_mcp_api_key.test_reaches_only`), the answer
//!   says the server was reached, never that it took the key
//!   ([`Tested::Reached`]). A key the server refuses outright (`401`) is let
//!   go at once, if it is still the one kept, and the profile signed out
//!   (the health check tells of it), so no thread is ever offered it. Any
//!   other failure says nothing sure of the key, so it is kept and a thread
//!   testing it never signs a profile out: a `403` (a firewall, a plan or
//!   billing say it too), a check tool that failed in its own words, a
//!   server out of reach ([`Tested`]);
//! - `integration.profile_secrets_status`: whether it is kept, by name.

use std::time::Duration;

use pill_plugin::integration::{AuthFlow, RemoteMcpApiKey, RuntimeMode};
use pill_proto::integrations_exec::{http_probe_check, http_probe_said, HttpProbe, HTTP_PROBE_BODY_MOST};
use pill_proto::{Actor, CapabilityTier, IntegrationProfileId, IntegrationProfileRow, Output, Rejected};
use serde_json::{json, Value};

use crate::integrations::{Entry, SECRET_CLEAR_COMMAND, SECRET_SET_COMMAND, TEST_COMMAND};
use crate::remote_mcp::{canonical_resource, failure, scrub_text, shown, HttpRequest, KeptGrant, McpAuth, PostFailure, RemoteMcpTokenStore, RemoteMcpTokens, ToolPolicy, Transport};
use crate::way_in::WayIn;

/// The longest key kept, in bytes.
pub const KEY_MOST: usize = 4096;
/// How long a key's test may take, all its calls together.
pub const TEST_WITHIN: Duration = Duration::from_secs(30);
/// What a kept key's `token_type` says: never a bearer token from a
/// sign-in, never renewed.
pub const KEY_TOKEN_TYPE: &str = "ApiKey";

/// A profile of a hosted server that takes an API key, found for a setup
/// command.
pub struct KeyTarget {
    pub entry: Entry,
    pub row: IntegrationProfileRow,
    /// Where `row` stood as it was read, for a test of its key.
    pub at: pill_proto::IntegrationCheckedAt,
    pub key: RemoteMcpApiKey,
}

/// Whether a key may be kept: one line of printable ASCII (a header value
/// never holds a line break), 1 to [`KEY_MOST`] bytes. The error never
/// repeats it.
pub fn check_key(value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > KEY_MOST {
        return Err(format!("the API key is empty or longer than {KEY_MOST} bytes"));
    }
    if !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("the API key holds a space, a line break or a character outside plain ASCII: paste it again".into());
    }
    Ok(())
}

/// The key as the hub keeps it: its access token, for the server at `url`
/// alone (its `resource`, [`RemoteMcpTokens::signed_in_for`]), never
/// renewed.
pub fn kept_key(key: &str, url: &str) -> Result<RemoteMcpTokens, String> {
    Ok(RemoteMcpTokens {
        access_token: key.to_owned(),
        refresh_token: None,
        expires_at_ms: None,
        token_type: KEY_TOKEN_TYPE.to_owned(),
        granted_scope: KeptGrant::Unsaid,
        signed_in_scopes: Vec::new(),
        issuer: String::new(),
        token_endpoint: String::new(),
        revocation_endpoint: None,
        client_id: String::new(),
        client_secret: None,
        auth_method: pill_plugin::integration::TokenEndpointAuthMethod::None,
        resource: canonical_resource(url)?,
        token_audiences: Vec::new(),
        allow_issuer_subdomain_audiences: false,
        allow_named_audiences: false,
        allow_resource_origin_audiences: false,
        allow_uuid_audiences: false,
        sibling_audiences: Vec::new(),
        registered_redirect: None,
        registered_scopes: Vec::new(),
        bundle_resources: Vec::new(),
        confidential: None,
    })
}

/// The owner's refusal of a step on a profile named by its id, as a thread's
/// ask is pinned to it, that is there no more. "no profile" is what the app
/// reads as nothing left to forget (`NOTHING_KEPT` in its integrations'
/// `api.ts`, those already installed too): keep those words in it.
pub(crate) const PROFILE_REMOVED: &str = "that profile was removed, so there is no profile to use: ask again";

/// What an owner's setup step on a profile that is not there is told: `named`
/// not found, or, for a thread (`by`), not seen by it either, told alike. Named
/// by its id it was there once, so the owner is told it was removed: an id is
/// never said to him, and without it the rest says there is none at all.
pub(crate) fn no_profile(integration: &str, named: &str, by: Option<&pill_proto::ThreadId>) -> Rejected {
    if by.is_none() && named.parse::<IntegrationProfileId>().is_ok() {
        return Rejected::invalid(PROFILE_REMOVED);
    }
    Rejected::invalid(format!("{integration} has no profile {named:?}"))
}

/// Whether `row`, a profile of `entry`'s, signs in to a hosted server with an
/// API key: the hub keeps it, and no machine is asked for it.
pub(crate) fn hub_keeps_key_of(entry: &Entry, row: &IntegrationProfileRow) -> Result<bool, Rejected> {
    if entry.manifest.runtime.mode != RuntimeMode::RemoteMcp || !entry.manifest.auth.uses(AuthFlow::ApiKeyGuided) {
        return Ok(false);
    }
    Ok(entry.manifest.way(row.provider.as_deref()).map_err(Rejected::invalid)?.flow == AuthFlow::ApiKeyGuided)
}

/// The profile `args` names (`integration_id`, `profile_id`), where its
/// integration is a hosted server and its way in an API key: `None` for any
/// other, left to the machine that keeps it. Asked for a thread (`by`), a
/// plugin still in test is told as one that is not there
/// ([`crate::remote_mcp_oauth::known_to`]), and so is a profile the thread
/// does not see ([`crate::reads::thread_sees_integration_profile`]), looked
/// at in the read that finds it, before anything of its way in is told.
pub async fn key_target(way: &WayIn, args: &Value, by: Option<&pill_proto::ThreadId>) -> Result<Option<KeyTarget>, Rejected> {
    let Some(integration) = crate::integrations::opt_text(args, "integration_id")?.map(|id| id.to_lowercase()) else { return Ok(None) };
    let Some(entry) = crate::remote_mcp_oauth::known_to(way, by).get(&integration).cloned() else { return Ok(None) };
    if entry.manifest.runtime.mode != RuntimeMode::RemoteMcp || !entry.manifest.auth.uses(AuthFlow::ApiKeyGuided) {
        return Ok(None);
    }
    let Some(named) = crate::integrations::opt_text(args, "profile_id")? else { return Err(Rejected::invalid("name the `profile_id`")) };
    let (of, thread) = (entry.clone(), by.cloned());
    let (row, at) = way
        .record
        .read(move |store| {
            let Some(row) = store.integration_profiles_of(&of.id)?.into_iter().find(|p| p.id.as_str() == named || p.slug == named) else { return Ok(None) };
            if let Some(thread) = &thread {
                if !crate::reads::thread_sees_integration_profile(store, thread, &row)? {
                    return Ok(None);
                }
            }
            let at = crate::integrations::health::checked_at(store, &of, &row)?;
            Ok(Some((row, at)))
        })
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })?
        .ok_or_else(|| no_profile(entry.name(), &crate::integrations::opt_text(args, "profile_id").ok().flatten().unwrap_or_default(), by))?;
    if !hub_keeps_key_of(&entry, &row)? {
        return Ok(None);
    }
    let key = entry.manifest.remote_mcp_api_key(row.provider.as_deref()).map_err(Rejected::invalid)?;
    Ok(Some(KeyTarget { entry, row, at, key }))
}

fn store(way: &WayIn) -> RemoteMcpTokenStore {
    RemoteMcpTokenStore::new(way.keys.clone())
}

fn sign_in_key(target: &KeyTarget) -> String {
    crate::remote_mcp::token_key(&target.entry.id, Some(target.row.id.as_str()))
}

/// The owner's setup command `name` for a hosted server's API-key profile,
/// answered at the hub; `None` for any other profile, left to its machine.
/// The owner alone (checked by the caller).
pub async fn setup(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Result<Option<Output>, Rejected> {
    setup_by(way, actor, None, name, args).await
}

/// [`setup`] for a thread's step run for the owner (`by`), the profile looked
/// up as the thread sees it ([`key_target`]), or his own screen's (none).
pub async fn setup_by(way: &WayIn, _actor: &Actor, by: Option<&pill_proto::ThreadId>, name: &str, args: &Value) -> Result<Option<Output>, Rejected> {
    if ![SECRET_SET_COMMAND, SECRET_CLEAR_COMMAND, TEST_COMMAND].contains(&name) {
        return Ok(None);
    }
    let Some(target) = key_target(way, args, by).await? else { return Ok(None) };
    let output = match name {
        SECRET_SET_COMMAND => {
            let Some(Value::Object(given)) = args.get("secrets") else { return Err(Rejected::invalid("`secrets` is an object of each secret's name to its value")) };
            let mut value = None;
            for (name, given) in given {
                if *name != target.key.secret && *name != target.key.env {
                    return Err(Rejected::invalid(format!("{name:?} is not a secret {} signs in with", target.entry.name())));
                }
                let Value::String(given) = given else { return Err(Rejected::invalid(format!("{name:?}'s value is text"))) };
                value = Some(given.clone());
            }
            let Some(value) = value else { return Err(Rejected::invalid("give the API key to keep")) };
            check_key(&value).map_err(Rejected::invalid)?;
            let url = target.entry.remote_mcp_url(target.row.provider.as_deref(), &target.entry.kept_fields(Some(&target.row))).map_err(Rejected::invalid)?;
            let kept = kept_key(&value, &url).map_err(Rejected::invalid)?;
            let key = sign_in_key(&target);
            // Until its profile is known to be there still.
            let _writing = way.vault_writing().await?;
            store(way).save(&key, &kept, way.clock.now()).map_err(|why| Rejected::Failed { error: scrub_text(&why, std::slice::from_ref(&value)) })?;
            // Its profile removed meanwhile (a sheet's cancel, a remove from
            // another screen): let go again, so no key outlives its profile
            // (as a hosted server's OAuth sign-in is kept).
            if !profile_kept(way, &target).await {
                let _ = store(way).remove(&key);
                return Err(Rejected::invalid("that profile was removed while its key was kept"));
            }
            Output::IntegrationSecretsSaved { ok: true, saved_keys: vec![target.key.secret.clone()] }
        }
        SECRET_CLEAR_COMMAND => {
            let cleared = let_go(way, &sign_in_key(&target)).map_err(|error| Rejected::Failed { error })?;
            // The member's own doing: signed out quietly, no health alert.
            if cleared {
                crate::remote_mcp_oauth::mark_signed_out(way, &target.row.id, "API key cleared").await;
            }
            Output::IntegrationSecretsCleared { ok: true, cleared_keys: if cleared { vec![target.key.secret.clone()] } else { Vec::new() } }
        }
        _ => test(way, &target).await,
    };
    Ok(Some(output))
}

/// Whether `target`'s profile is still in the record.
async fn profile_kept(way: &WayIn, target: &KeyTarget) -> bool {
    let id = target.row.id.clone();
    matches!(way.record.read(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await, Ok(Some(_)))
}

/// A kept key let go, with every session the hub holds under it ended (as a
/// lowered OAuth sign-in's): whether one was kept.
fn let_go(way: &WayIn, key: &str) -> Result<bool, String> {
    let removed = store(way).remove(key)?;
    if removed {
        sessions_ended(way, key);
    }
    Ok(removed)
}

/// As [`let_go`], only if what is kept is still `version`, the key tested:
/// a refusal of a key put in another's place meanwhile never lets the new
/// one go, nor ends its sessions.
fn let_go_if(way: &WayIn, key: &str, version: u64) -> Result<bool, String> {
    let removed = store(way).remove_if(key, version)?;
    if removed {
        sessions_ended(way, key);
    }
    Ok(removed)
}

fn sessions_ended(way: &WayIn, key: &str) {
    if let Some(mcp) = way.mcp.get() {
        mcp.forget_remote_sign_in(key);
        mcp.refresh_soon();
    }
}

/// How a key's test ended ([`tested`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tested {
    /// The server took it and listed this many tools.
    Passed(usize),
    /// The server answered and listed this many tools, and nothing read the
    /// key: nothing is said of it.
    Reached(usize),
    /// The server refused the key itself (`401`): it is not good, and is
    /// let go if what is kept is still `version`, the one tested.
    Refused { why: String, version: u64 },
    /// No key kept, or one kept for another server address: signed out,
    /// nothing let go.
    NotKept(String),
    /// The server answered, but nothing sure of the key: a `403` (a
    /// firewall, a plan or billing say it too), or its check tool failing
    /// in its own words (a JSON-RPC error, `isError`, no answer, its
    /// session gone). The key is kept; a passing failure, as an outage.
    Unproven(String),
    /// The service's own check went through where only a refusal proves the
    /// key ([`BILLED`]): nothing sure of the key, which is kept.
    Billed(String),
    /// The server could not be reached or answered with an error of its own
    /// (an outage, a `5xx`, a timeout): nothing is said of the key.
    Unreachable(String),
}

/// What a probe's failure says of the key ([`crate::remote_mcp_oauth::probe_session`]'s
/// words): refused only where the server refused it outright (`401`). A
/// `403` or a failed check is no proof the key is bad ([`Tested::Unproven`]).
/// The status is read as [`PostFailure::of`] reads it, by the very words
/// [`crate::remote_mcp::failure`] writes it with, never a second spelling.
pub fn judge(why: &str) -> bool {
    why.starts_with("it refused") || PostFailure::of(why) == PostFailure::Status(401)
}

/// A server answering `403` (forbidden) to the key: [`Tested::Unproven`].
fn forbidden(why: &str) -> bool {
    PostFailure::of(why) == PostFailure::Status(403)
}

/// [`setup`]'s `integration.profile_test`: the profile's own server called
/// with its kept key, and kept as the health check keeps a check
/// ([`crate::integrations::health::Found`]). Passed, or reached with nothing
/// that reads the key: signed in. Refused: the
/// key let go if it is still the one tested, and the profile signed out
/// with why, a sign-in that ended (not the member's own doing: the health
/// check tells of it); a newer key kept meanwhile is left as it is, and so
/// is its profile. Not kept: signed out, nothing let go. Unproven or
/// unreachable: a passing failure (`transient`), the key kept, so a test
/// (a thread's too) never signs a good key out.
async fn test(way: &WayIn, target: &KeyTarget) -> Output {
    use crate::integrations::health::Found;
    use pill_proto::ProfileAuthState;
    let result = tested(way, target).await;
    // A newer key kept in the tested one's place while it was tested.
    let mut superseded = false;
    let found = match &result {
        Tested::Passed(_) | Tested::Reached(_) => Some(Found::Ok),
        Tested::Refused { why, version } => match let_go_if(way, &sign_in_key(target), *version) {
            Ok(true) => Some(Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: why.clone() }),
            // Not the one kept now: another key was kept in its place while
            // it was tested, or it was cleared meanwhile (the profile signed
            // out then). Either way the key kept, its sessions and the
            // profile stay as they are.
            Ok(false) => {
                superseded = store(way).holds(&sign_in_key(target));
                None
            }
            Err(error) => {
                eprintln!("pill-hub: {}'s refused API key could not be let go: {error}", target.entry.name());
                Some(Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: why.clone() })
            }
        },
        Tested::NotKept(why) => Some(Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: why.clone() }),
        Tested::Billed(_) => Some(billed_found(&target.entry, &target.row)),
        Tested::Unproven(why) | Tested::Unreachable(why) => Some(Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason: why.clone() }),
    };
    if let Some(checked) = found.as_ref().and_then(|found| found.command_at(&target.row.id, target.at.clone())) {
        let id = crate::integrations::health::command_id("integration-tested", target.row.id.as_str());
        if let Err(why) = way.record.hub(id, pill_proto::Command::HubIntegrationProfileChecked(checked)).await {
            eprintln!("pill-hub: profile {}'s check could not be kept: {why:?}", target.row.id);
        }
    }
    match result {
        Tested::Passed(count) => Output::IntegrationTested { ok: true, summary: Some(format!("{} took the key and listed {count} tools", target.entry.name())), error: None },
        Tested::Reached(count) => Output::IntegrationTested { ok: true, summary: Some(reached_words(target.entry.name(), count)), error: None },
        Tested::Refused { .. } if superseded => Output::IntegrationTested { ok: false, summary: None, error: Some(format!("{} refused the key tested, but a new one was kept meanwhile: it is kept. Test again.", target.entry.name())) },
        Tested::Refused { why, .. } | Tested::NotKept(why) | Tested::Billed(why) | Tested::Unproven(why) | Tested::Unreachable(why) => Output::IntegrationTested { ok: false, summary: None, error: Some(why) },
    }
}

/// What is said of a test that reached `name`'s server with nothing there
/// to read the key ([`Tested::Reached`]).
fn reached_words(name: &str, count: usize) -> String {
    format!("{name} answered and listed {count} tools, but this test can't check the key: a wrong one fails when it is first used")
}

/// What the member is told of a key `name`'s server refused (`401`): the
/// test's words, and the health check's after it let the key go.
pub fn refused_words(name: &str) -> String {
    format!("{name} refused this API key. Check it was copied whole, or make a new one.")
}

/// What the member is told of a profile of `name` with no key kept.
pub fn not_kept_words(name: &str) -> String {
    format!("No API key is kept for this {name} profile: paste it again.")
}

/// What the member is told of a key kept for another server address.
pub const KEPT_ELSEWHERE: &str = "The key was kept for another server address: paste it again.";

/// A service's own check of its hosted server's key ([`site_of`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeySite {
    pub(crate) http: HttpProbe,
    /// A 2xx is a billed call, never a pass ([`BILLED`]).
    pub(crate) billed_2xx: bool,
}

/// What [`site_check`] says of a 2xx where one is billed ([`KeySite`]), and
/// what [`billed_words`] hold: a profile whose last check met one is known
/// by it, and is not checked in the background again ([`billed_last`]).
pub(crate) const BILLED: &str = "its key check went through as a call that may be billed";

/// What the member is told of a check of `name`'s key that met [`BILLED`].
pub(crate) fn billed_words(name: &str) -> String {
    format!("{name} could not check this API key: {BILLED}. The key is kept, and Pill stopped checking it in the background until a test passes.")
}

/// Whether the last check of `row` met [`BILLED`]: kept from the first one
/// on, whatever it left the profile's state as, until a check passes.
pub(crate) fn billed_last(row: &IntegrationProfileRow) -> bool {
    row.last_health_error.as_deref().is_some_and(|why| why.contains(BILLED))
}

/// What a check that met [`BILLED`] finds of `row`. Confirmed at once where
/// the profile reads as connected, since no second check follows to confirm
/// it; else a passing failure, so one not checked yet, or signed out, never
/// turns `unreachable`, which is usable.
pub(crate) fn billed_found(entry: &Entry, row: &IntegrationProfileRow) -> crate::integrations::health::Found {
    crate::integrations::health::Found::Broken { state: pill_proto::ProfileAuthState::Unreachable, transient: !row.auth_state.usable(), reason: billed_words(entry.name()) }
}

/// The service's own check of `key`, where the hub knows one
/// ([`crate::integrations::site_probe`]): never of another secret than the
/// one its server is sent.
pub(crate) fn site_of(entry: &Entry, row: &IntegrationProfileRow, key: &RemoteMcpApiKey) -> Result<Option<KeySite>, String> {
    let Some(http) = crate::integrations::site_probe(entry, Some(row))? else { return Ok(None) };
    if http.password_env != key.env {
        return Err(format!("{}'s own check reads another secret than its API key", entry.name()));
    }
    Ok(Some(KeySite { http, billed_2xx: crate::integrations::site_bills_2xx(entry, row) }))
}

/// A key checked at its service's own address, for a hosted server none of
/// whose free tools reads it: one `GET`, the key in the check's header,
/// over the hub's public HTTPS client, no redirect followed, its answer
/// read to [`HTTP_PROBE_BODY_MOST`] and its connection then let go. Passed
/// as [`http_probe_said`] reads it. A failure is in [`probe_session`]'s words,
/// so [`judge`] and [`forbidden`] read it as they read the server's own: a
/// `401` refused the key, a `403` says nothing sure of it. A 2xx where one
/// is billed is [`BILLED`]. Never the key, whatever the client's own error
/// holds, nor what the service said, nor its address's query.
///
/// [`probe_session`]: crate::remote_mcp_oauth::probe_session
pub(crate) async fn site_check<T: Transport + Sync>(transport: &T, site: &KeySite, key: &str) -> Result<(), String> {
    let KeySite { http: site, billed_2xx } = site;
    http_probe_check(site)?;
    let Some(header) = site.header.as_ref().filter(|_| site.method.is_get()) else { return Err("a hosted server's key is checked by a GET with the key in a header".into()) };
    let value = if header.bearer { format!("Bearer {key}") } else { key.to_owned() };
    let request = HttpRequest { method: site.method.as_str(), url: site.url.clone(), headers: vec![("accept".into(), "application/json".into()), (header.name.to_ascii_lowercase(), value)], body: Vec::new() };
    let hidden = |why: String| scrub_text(&why, &[key.to_owned()]);
    let (answer, mut chunks) = transport.open(request).await.map_err(hidden)?;
    if *billed_2xx && (200..=299).contains(&answer.status) {
        return Err(BILLED.into());
    }
    let mut body = Vec::new();
    while body.len() < HTTP_PROBE_BODY_MOST {
        let Some(chunk) = chunks.recv().await else { break };
        let chunk = chunk.map_err(hidden)?;
        body.extend_from_slice(&chunk[..chunk.len().min(HTTP_PROBE_BODY_MOST - body.len())]);
    }
    drop(chunks);
    let body = String::from_utf8_lossy(&body);
    if http_probe_said(site, answer.status, &body).is_ok() {
        return Ok(());
    }
    Err(if answer.status == 401 { "it refused the key".into() } else { failure::answered(&shown(&site.url), answer.status) })
}

/// The test's calls ([`Tested`]): never the key in what it says.
async fn tested(way: &WayIn, target: &KeyTarget) -> Tested {
    let name = target.entry.name();
    let Some((kept, version)) = store(way).load(&sign_in_key(target)) else { return Tested::NotKept(not_kept_words(name)) };
    // The one server a key is sent to, with the manifest's fixed headers.
    let (url, headers) = match target.entry.remote_mcp_endpoints(target.row.provider.as_deref(), &target.entry.kept_fields(Some(&target.row))).map(|endpoints| endpoints.into_iter().next()) {
        Ok(Some(endpoint)) => (endpoint.url, endpoint.headers),
        Ok(None) => return Tested::Unreachable("runtime.remote_mcp_url is missing".into()),
        Err(why) => return Tested::Unreachable(why),
    };
    if !kept.signed_in_for(&url) {
        return Tested::NotKept(KEPT_ELSEWHERE.into());
    }
    let transport = match way.remote_mcp_oauth.probe_transport(&way.trusted) {
        Ok(transport) => transport,
        Err(why) => return Tested::Unreachable(why),
    };
    // The check tool is one a Read-only grant may call: proving the key
    // never changes anything. Held to the manifest's Read-only ceiling too
    // (`runtime.tier_tools`).
    let policy = ToolPolicy::for_api_key(CapabilityTier::ReadOnly, target.key.read_only_tools.as_deref()).with_tier_tools(None, target.entry.mcp_tier_tools(CapabilityTier::ReadOnly).1);
    let auth = McpAuth::api_key(target.key.header, target.key.auth_scheme, &kept.access_token);
    let site = match site_of(&target.entry, &target.row, &target.key) {
        Ok(site) => site,
        Err(why) => return Tested::Unreachable(why),
    };
    let proves = site.is_some() || (target.key.test_tool.is_some() && !target.key.test_reaches_only);
    let probe = async {
        let tools = crate::remote_mcp_oauth::probe_session(&transport, &url, Some(auth), &headers, target.key.test_tool.as_ref().map(|tool| (tool, &policy))).await?;
        if let Some(site) = &site {
            site_check(&transport, site, &kept.access_token).await?;
        }
        Ok::<usize, String>(tools.len())
    };
    let hidden = [kept.access_token.clone()];
    match tokio::time::timeout(TEST_WITHIN, probe).await {
        Ok(Ok(count)) if proves => Tested::Passed(count),
        Ok(Ok(count)) => Tested::Reached(count),
        Ok(Err(why)) if judge(&why) => Tested::Refused { why: refused_words(name), version },
        Ok(Err(why)) if why == BILLED => Tested::Billed(billed_words(name)),
        // The server no longer lists its check tool for reading: the server
        // changed, not the key.
        Ok(Err(why)) if why.starts_with("its check tool") => Tested::Unreachable(format!("{name} no longer offers its check tool ({why}). The key is kept.")),
        Ok(Err(why)) if why.starts_with("its check (") => Tested::Unproven(scrub_text(&format!("{name} did not pass its check with this API key ({why}). The key is kept: if this goes on, check the key and the account, then test again."), &hidden)),
        Ok(Err(why)) if forbidden(&why) => Tested::Unproven(scrub_text(&format!("{name} answered 403 (forbidden) to this API key: a firewall, the account's plan or its billing may say so too. The key is kept: check the account, then test again."), &hidden)),
        // It was reached, and what it said was too long, which it is again
        // however often it is asked, or no JSON, which may pass.
        Ok(Err(why)) if PostFailure::of(&why) == PostFailure::Body => {
            let next = if why.contains(failure::TOO_LONG) { format!("The key is kept, but a new test will end the same until {name} answers with less") } else { "The key is kept; try again".to_owned() };
            Tested::Unreachable(scrub_text(&format!("{name} answered, but the key could not be checked: {why}. {next}."), &hidden))
        }
        Ok(Err(why)) => Tested::Unreachable(scrub_text(&format!("{name} could not be reached to check the key: {why}. The key is kept; try again."), &hidden)),
        Err(_) => Tested::Unreachable(format!("{name} did not answer within {} s. The key is kept; try again.", TEST_WITHIN.as_secs())),
    }
}

/// The owner's read `integration.profile_secrets_status` for such a
/// profile: `{ "keys": { <name>: <kept> } }`, never a value; `None` for any
/// other.
pub async fn secrets_status(way: &WayIn, args: &Value) -> Result<Option<Value>, String> {
    secrets_status_by(way, None, args).await
}

/// [`secrets_status`] for a thread (`by`), the profile looked up as the
/// thread sees it ([`key_target`]), or the owner's own screen's (none).
pub async fn secrets_status_by(way: &WayIn, by: Option<&pill_proto::ThreadId>, args: &Value) -> Result<Option<Value>, String> {
    let Some(target) = key_target(way, args, by).await.map_err(|why| why.to_string())? else { return Ok(None) };
    let held = store(way).holds(&sign_in_key(&target));
    Ok(Some(json!({ "keys": { target.key.secret.clone(): held } })))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_key_is_one_printable_line() {
        assert!(check_key("bu_0123456789abcdef").is_ok());
        for bad in ["", "bu_x\r\nX-Evil: 1", "bu x", "bu_\u{e9}", "bu_\t1"] {
            let why = check_key(bad).unwrap_err();
            assert!(bad.is_empty() || !why.contains(bad), "{why}");
        }
        assert!(check_key(&"k".repeat(KEY_MOST)).is_ok());
        assert!(check_key(&"k".repeat(KEY_MOST + 1)).is_err());
    }

    /// Only the server refusing the key outright (`401`) says it is bad;
    /// a `403` (a firewall, a plan, billing), a failed check, an outage, a
    /// `5xx`, a missing session or a server that no longer offers its check
    /// tool says nothing sure of it (Review 1 M3, IC-3 Review 2 M-a).
    #[test]
    fn only_the_server_refusing_the_key_outright_says_it_is_bad() {
        for bad in ["it refused the key", "it refused the token", "https://api.browser-use.com/v3/mcp answered 401"] {
            assert!(judge(bad), "{bad}");
        }
        for unsaid in [
            "https://api.browser-use.com/v3/mcp answered 403",
            "its check (list_browser_profiles) did not pass",
            "https://api.browser-use.com/v3/mcp answered 503",
            "https://api.browser-use.com/v3/mcp answered 500",
            "it did not open a session",
            "it did not list its tools",
            "https://api.browser-use.com/v3/mcp did not answer within 30 s",
            "its check tool list_browser_profiles is not one this server lists for reading",
        ] {
            assert!(!judge(unsaid), "{unsaid}");
        }
    }

    /// A `401` and a `403` are read as the transport writes them
    /// ([`crate::remote_mcp::failure::answered`]), so a change to its words
    /// can never quietly turn a refused key into an outage (Review 1 m1).
    #[test]
    fn a_401_and_a_403_are_read_by_the_transports_own_words() {
        let at = "https://api.browser-use.com/v3/mcp";
        let refused = crate::remote_mcp::failure::answered(at, 401);
        assert!(judge(&refused) && !forbidden(&refused), "{refused}");
        let forbade = crate::remote_mcp::failure::answered(at, 403);
        assert!(forbidden(&forbade) && !judge(&forbade), "{forbade}");
        for other in [crate::remote_mcp::failure::answered(at, 404), crate::remote_mcp::failure::answered(at, 503), format!("{at} answered 4013"), format!("{at} answered 401 later"), "it did not open a session".to_owned()] {
            assert!(!judge(&other) && !forbidden(&other), "{other}");
        }
    }

    /// A key's test calls its server through the client that reads a long
    /// list of tools, never the one held to a sign-in's short answers.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_keys_test_reads_a_long_list_of_tools() {
        use crate::remote_mcp::RESPONSE_MOST;
        use crate::remote_mcp_oauth::tests::{a_hub, Listing, LONG_LIST};
        let (dir, hub, owner) = a_hub("mcp-key-client", None).await;
        let (tokens, probe) = (Listing::new(RESPONSE_MOST, LONG_LIST, false), Listing::new(pill_proto::MCP_PROXY_REPLY_MOST, LONG_LIST, false));
        hub.way.remote_mcp_oauth.set_transports_apart(tokens.clone(), probe.clone());
        let send = |name: &'static str, args: Value| hub.way.send(owner.clone(), None, name, args, vec![]);
        send("integration.connect", json!({ "integration_id": "browser-use-cloud" })).await.expect("connected");
        send("integration.profile_add", json!({ "integration_id": "browser-use-cloud", "name": "Work", "slug": "work", "capability_tier": "read_only" })).await.expect("added");
        let named = json!({ "integration_id": "browser-use-cloud", "profile_id": "work", "secrets": { "api_key": "bu_0123456789abcdef" } });
        setup(&hub.way, &owner, SECRET_SET_COMMAND, &named).await.expect("kept").expect("the hub's own");
        let mut target = key_target(&hub.way, &named, None).await.unwrap().expect("a hosted server's key");
        // Its list alone: the check's one call is proved elsewhere.
        target.key.test_tool = None;
        assert_eq!(tested(&hub.way, &target).await, Tested::Reached(2), "a list alone proves no key");
        assert!(tokens.seen().is_empty(), "{:?}", tokens.seen());
        assert!(probe.seen().iter().any(|what| what == "tools/list"), "{:?}", probe.seen());
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A hosted server that takes any key (its check tool reads none) and
    /// its service's own address, which answers as scripted.
    pub(crate) struct Service {
        pub(crate) site: std::sync::Mutex<Result<(u16, &'static str), String>>,
        pub(crate) asked: std::sync::Mutex<Vec<HttpRequest>>,
    }

    /// `entry`, Browser Use's, standing in for RentCast's: its id, and its
    /// own address named in the manifest.
    pub(crate) fn as_rentcast(entry: &mut Entry) {
        entry.id = "rentcast".into();
        entry.manifest.name = "RentCast".into();
        entry.manifest.permissions.network.push("api.rentcast.io".into());
    }

    impl Transport for Service {
        async fn send(&self, request: HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            use crate::remote_mcp::HttpResponse;
            if !request.url.starts_with("https://api.browser-use.com/") {
                self.asked.lock().unwrap().push(request);
                return self.site.lock().unwrap().clone().map(|(status, body)| HttpResponse { status, headers: vec![], body: body.into() });
            }
            let message: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let result = match message["method"].as_str() {
                Some("initialize") => json!({ "protocolVersion": "2025-06-18", "capabilities": {} }),
                Some("tools/list") => json!({ "tools": [{ "name": "list_browser_profiles" }, { "name": "run_session" }] }),
                Some("tools/call") => json!({ "content": [] }),
                _ => return Ok(HttpResponse { status: 202, ..HttpResponse::default() }),
            };
            let body = json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }).to_string().into_bytes();
            Ok(HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body })
        }
    }

    /// RentCast's key is proved by RentCast itself, since no free tool of
    /// its server reads it: each answer as its live API gave it. Only a
    /// `401` lets the key go. A server with no such check, whose check tool
    /// is said to read no key, is never said to have taken it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_key_no_free_tool_reads_is_proved_by_its_service_or_never_said_taken() {
        const KEY: &str = "rc_0123456789abcdef";
        const AT: &str = "https://api.rentcast.io/v1/avm/value";
        let (dir, hub, owner) = crate::remote_mcp_oauth::tests::a_hub("mcp-key-site", None).await;
        let service = std::sync::Arc::new(Service { site: std::sync::Mutex::new(Ok((200, ""))), asked: Default::default() });
        hub.way.remote_mcp_oauth.set_transport(service.clone());
        let send = |name: &'static str, args: Value| hub.way.send(owner.clone(), None, name, args, vec![]);
        send("integration.connect", json!({ "integration_id": "browser-use-cloud" })).await.expect("connected");
        send("integration.profile_add", json!({ "integration_id": "browser-use-cloud", "name": "Work", "slug": "work", "capability_tier": "read_only" })).await.expect("added");
        let plain = key_target(&hub.way, &json!({ "integration_id": "browser-use-cloud", "profile_id": "work" }), None).await.unwrap().expect("a hosted server's key");
        let url = plain.entry.remote_mcp_url(None, &Default::default()).unwrap();
        let keep = |target: &KeyTarget| store(&hub.way).save(&sign_in_key(target), &kept_key(KEY, &url).unwrap(), 1).unwrap();
        let said = |output: Output| match output {
            Output::IntegrationTested { ok, summary, error } => (ok, summary.or(error).unwrap_or_default()),
            other => panic!("{other:?}"),
        };

        // Browser Use's server, standing in for RentCast's.
        let mut rentcast = key_target(&hub.way, &json!({ "integration_id": "browser-use-cloud", "profile_id": "work" }), None).await.unwrap().unwrap();
        as_rentcast(&mut rentcast.entry);
        rentcast.key.header = "x-api-key";
        for (site, ok, words, kept) in [
            (Ok((400, r#"{"status":400,"error":"resource/bad-request","message":"The required query parameters 'address' or 'latitude'/'longitude' were not provided"}"#)), true, "RentCast took the key and listed 2 tools", true),
            (Ok((403, r#"{"status":403,"error":"auth/api-key-access-denied"}"#)), true, "RentCast took the key and listed 2 tools", true),
            (Ok((403, r#"{"status":403,"error":"billing/subscription-inactive"}"#)), false, "the account's plan or its billing", true),
            (Ok((400, r#"{"error":"something else"}"#)), false, "could not be reached to check the key", true),
            (Ok((200, r#"{"price":221000}"#)), false, BILLED, true),
            (Ok((302, "")), false, "could not be reached to check the key", true),
            (Ok((503, "")), false, "could not be reached to check the key", true),
            (Err(format!("could not send {KEY}")), false, "could not be reached to check the key", true),
            (Err(failure::broke_off(AT)), false, "could not be reached to check the key: https://api.rentcast.io/v1/avm/value broke off", true),
            // Reached, and never said not to be.
            (Err(failure::too_long(AT, 1024)), false, "RentCast answered, but the key could not be checked: https://api.rentcast.io/v1/avm/value answered with more than 1024 bytes. The key is kept", true),
            (Err(failure::too_dense(AT)), false, "RentCast answered, but the key could not be checked: https://api.rentcast.io/v1/avm/value answered with more than", true),
            (Err(failure::list_too_long(AT)), false, "answered with more than pill reads of one list. The key is kept, but a new test will end the same until RentCast answers with less.", true),
            (Err(failure::not_json(AT)), false, "RentCast answered, but the key could not be checked: https://api.rentcast.io/v1/avm/value answered with neither JSON", true),
            (Ok((401, r#"{"status":401,"error":"auth/api-key-invalid"}"#)), false, "RentCast refused this API key", false),
        ] {
            keep(&rentcast);
            *service.site.lock().unwrap() = site.clone();
            let (passed, told) = said(test(&hub.way, &rentcast).await);
            assert!(passed == ok && told.contains(words), "{site:?}: {told}");
            assert!(!told.contains(KEY), "{site:?}: {told}");
            assert!(!(told.contains("could not be reached") && told.contains(failure::TOO_LONG)), "{site:?}: {told}");
            // Asked again, a server out of reach may answer; one that said
            // too much says it again.
            if told.contains("could not be") {
                assert_eq!(told.contains("The key is kept; try again."), !told.contains(failure::TOO_LONG), "{site:?}: {told}");
            }
            assert_eq!(store(&hub.way).holds(&sign_in_key(&rentcast)), kept, "{site:?}");
        }
        for asked in service.asked.lock().unwrap().drain(..) {
            assert_eq!((asked.method, asked.url.as_str(), asked.header("x-api-key"), asked.header("authorization")), ("GET", "https://api.rentcast.io/v1/avm/value", Some(KEY), None));
        }

        // A plugin of the owner's own by that id, or one run from a folder:
        // its key is its server's alone, whatever the table says of the id.
        for (built_in, folder) in [(false, None), (true, Some("/home/me/rentcast".to_owned())), (false, Some("/home/me/rentcast".to_owned()))] {
            let mut own = key_target(&hub.way, &json!({ "integration_id": "browser-use-cloud", "profile_id": "work" }), None).await.unwrap().unwrap();
            as_rentcast(&mut own.entry);
            (own.entry.manifest.built_in, own.entry.package_dir) = (built_in, folder);
            keep(&own);
            assert_eq!(site_of(&own.entry, &own.row, &own.key), Ok(None));
            assert_eq!(said(test(&hub.way, &own).await), (true, "RentCast took the key and listed 2 tools".into()));
            assert!(service.asked.lock().unwrap().is_empty(), "built in: {built_in}: its key went to RentCast");
        }
        // A built-in that does not name the host: refused, and nothing sent.
        rentcast.entry.manifest.permissions.network.retain(|host| host != "api.rentcast.io");
        keep(&rentcast);
        let (passed, told) = said(test(&hub.way, &rentcast).await);
        assert!(!passed && told.contains("does not name in permissions.network"), "{told}");
        assert!(service.asked.lock().unwrap().is_empty() && store(&hub.way).holds(&sign_in_key(&rentcast)));

        // No check of its service's: taken only where its tool reads the key.
        let mut unread = plain;
        keep(&unread);
        assert_eq!(said(test(&hub.way, &unread).await), (true, "Browser Use Cloud took the key and listed 2 tools".into()));
        unread.key.test_reaches_only = true;
        let (passed, told) = said(test(&hub.way, &unread).await);
        assert!(passed && told.contains("answered and listed 2 tools") && told.contains("can't check the key") && !told.contains("took the key"), "{told}");
        assert!(service.asked.lock().unwrap().is_empty(), "its key goes to its own server alone");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A Kibana: it answers nothing without `Authorization: ApiKey <key>`
    /// (`401`) and its `kbn-xsrf` header (`400`), and opens no session.
    struct Kibana(&'static str, std::sync::Mutex<Vec<HttpRequest>>);

    impl Transport for Kibana {
        async fn send(&self, request: HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            use crate::remote_mcp::HttpResponse;
            let status = match (request.header("authorization") == Some(&format!("ApiKey {}", self.0)), request.header("kbn-xsrf")) {
                (false, _) => 401,
                (true, None) => 400,
                (true, Some(_)) => 200,
            };
            let message: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            self.1.lock().unwrap().push(request);
            if status != 200 {
                return Ok(HttpResponse { status, ..HttpResponse::default() });
            }
            let result = match message["method"].as_str() {
                Some("initialize") => json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} } }),
                Some("tools/list") => json!({ "tools": [{ "name": "list_browser_profiles" }] }),
                Some("tools/call") => json!({ "content": [] }),
                _ => return Ok(HttpResponse { status: 202, ..HttpResponse::default() }),
            };
            let body = json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }).to_string().into_bytes();
            Ok(HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body })
        }
    }

    /// A server that takes its key as `ApiKey` is tested with it so, its
    /// fixed header beside it, on every request; the same key sent as
    /// `Bearer` is refused there. A thread's calls carry what the test does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_key_sent_as_apikey_is_taken_where_bearer_is_refused() {
        use pill_plugin::integration::ApiKeyAuthScheme;
        const KEY: &str = "ZWxhc3RpYy1pZDplbGFzdGljLWtleQ==";
        let (dir, hub, owner) = crate::remote_mcp_oauth::tests::a_hub("mcp-key-scheme", None).await;
        let kibana = std::sync::Arc::new(Kibana(KEY, Default::default()));
        hub.way.remote_mcp_oauth.set_transport(kibana.clone());
        let send = |name: &'static str, args: Value| hub.way.send(owner.clone(), None, name, args, vec![]);
        send("integration.connect", json!({ "integration_id": "browser-use-cloud" })).await.expect("connected");
        send("integration.profile_add", json!({ "integration_id": "browser-use-cloud", "name": "Work", "slug": "work", "capability_tier": "read_only" })).await.expect("added");
        // Browser Use's server, standing in for a Kibana.
        let mut target = key_target(&hub.way, &json!({ "integration_id": "browser-use-cloud", "profile_id": "work" }), None).await.unwrap().expect("a hosted server's key");
        target.entry.manifest.runtime.remote_mcp_headers.insert("kbn-xsrf".into(), "true".into());
        let url = target.entry.remote_mcp_url(None, &Default::default()).unwrap();
        for (scheme, sent) in [(None, format!("Bearer {KEY}")), (Some(ApiKeyAuthScheme::ApiKey), format!("ApiKey {KEY}"))] {
            store(&hub.way).save(&sign_in_key(&target), &kept_key(KEY, &url).unwrap(), 1).unwrap();
            target.entry.manifest.auth.remote_mcp_api_key.as_mut().unwrap().auth_scheme = scheme;
            target.key = target.entry.manifest.remote_mcp_api_key(None).unwrap();
            let result = tested(&hub.way, &target).await;
            assert_eq!(matches!(result, Tested::Passed(1)), scheme.is_some(), "{scheme:?}: {result:?}");
            assert_eq!(matches!(result, Tested::Refused { .. }), scheme.is_none(), "{scheme:?}: {result:?}");
            let seen: Vec<HttpRequest> = kibana.1.lock().unwrap().drain(..).collect();
            assert!(!seen.is_empty() && seen.iter().all(|asked| asked.url == url && asked.header("authorization") == Some(&sent) && asked.header("kbn-xsrf") == Some("true")), "{scheme:?}: {seen:?}");
            let auth = crate::integrations::remote_mcp_auth(&target.entry, None).unwrap();
            let call = crate::remote_mcp::mcp_post_request(&url, auth.credential(Some(KEY)), &Default::default(), None, None, &json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })).unwrap();
            assert_eq!(call.header("authorization"), Some(sent.as_str()), "a thread's call");
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A service's check reads no more of an answer than it looks at, and
    /// lets its connection go: one that goes on for ever still says what its
    /// status and its first bytes do. A billed 2xx is not read at all, and a
    /// body broken off before that says nothing of the key.
    #[tokio::test]
    async fn a_services_check_reads_no_more_than_it_looks_at() {
        use crate::remote_mcp::{BodyChunks, HttpResponse};
        use pill_proto::integrations_exec::{HttpProbeAlsoOk, HttpProbeHeader};
        use std::sync::Mutex;
        use std::time::Duration;
        const PIECE: usize = 1000;
        /// Says `first`, then goes on for as long as it is read, or breaks
        /// off; how much it sent is kept.
        struct Streams {
            status: u16,
            first: String,
            breaks: bool,
            sent: Mutex<Option<tokio::task::JoinHandle<usize>>>,
        }
        impl Transport for Streams {
            async fn send(&self, _request: HttpRequest) -> Result<HttpResponse, String> {
                panic!("never read whole")
            }
            async fn open(&self, request: HttpRequest) -> Result<(HttpResponse, BodyChunks), String> {
                let (tx, rx) = tokio::sync::mpsc::channel(1);
                let (mut piece, breaks) = (self.first.clone().into_bytes(), self.breaks);
                piece.resize(PIECE, b' ');
                *self.sent.lock().unwrap() = Some(tokio::spawn(async move {
                    let mut sent = 0;
                    while tx.send(Ok(piece.clone())).await.is_ok() {
                        sent += PIECE;
                        piece = vec![b'x'; PIECE];
                        if breaks {
                            let _ = tx.send(Err(failure::broke_off(&shown(&request.url)))).await;
                            break;
                        }
                    }
                    sent
                }));
                Ok((HttpResponse { status: self.status, ..HttpResponse::default() }, rx))
            }
        }
        const AT: &str = "https://api.example.com/v1/value";
        let http = HttpProbe { url: AT.into(), password_env: "EXAMPLE_API_KEY".into(), header: Some(HttpProbeHeader { name: "x-api-key".into(), bearer: false }), also_ok: vec![HttpProbeAlsoOk { status: 400, body_contains: "address".into() }], ..HttpProbe::default() };
        for (status, first, breaks, billed_2xx, said) in [
            (200, "", false, false, Ok(())),
            (400, "no address", false, false, Ok(())),
            (400, "no", false, false, Err(failure::answered(AT, 400))),
            (401, "", false, false, Err("it refused the key".to_owned())),
            (200, "", false, true, Err(BILLED.to_owned())),
            (200, "", true, false, Err(failure::broke_off(AT))),
        ] {
            let service = Streams { status, first: first.into(), breaks, sent: Mutex::default() };
            let site = KeySite { http: http.clone(), billed_2xx };
            let checked = tokio::time::timeout(Duration::from_secs(5), site_check(&service, &site, "rc_0123456789abcdef")).await.expect("let go");
            assert_eq!(checked, said, "{status} {first:?}");
            let sending = service.sent.lock().unwrap().take().unwrap();
            let sent = tokio::time::timeout(Duration::from_secs(5), sending).await.expect("its connection closed").unwrap();
            // What was on its way as the last was read, besides.
            let most = if billed_2xx { 0 } else { HTTP_PROBE_BODY_MOST };
            assert!(sent <= most + 3 * PIECE, "{status} {first:?}: {sent} bytes");
        }
    }

    /// What the check itself says of a failure, whoever asked: never the
    /// key, though the client's error holds it, nor its address's query.
    #[tokio::test]
    async fn a_services_check_never_says_the_key_or_its_addresss_query() {
        use pill_proto::integrations_exec::HttpProbeHeader;
        const KEY: &str = "rc_0123456789abcdef";
        let http = HttpProbe { url: "https://api.example.com/v1/value?account=7#top".into(), password_env: "EXAMPLE_API_KEY".into(), header: Some(HttpProbeHeader { name: "Authorization".into(), bearer: true }), ..HttpProbe::default() };
        let mut site = KeySite { http, billed_2xx: false };
        let service = Service { site: std::sync::Mutex::new(Err(format!("could not send Bearer {KEY}"))), asked: Default::default() };
        assert_eq!(site_check(&service, &site, KEY).await, Err("could not send Bearer [redacted]".into()));
        for (status, judged, forbade) in [(503, false, false), (403, false, true)] {
            *service.site.lock().unwrap() = Ok((status, ""));
            let why = site_check(&service, &site, KEY).await.unwrap_err();
            assert_eq!(why, format!("https://api.example.com/v1/value answered {status}"));
            assert_eq!((judge(&why), forbidden(&why)), (judged, forbade), "{why}");
        }
        assert!(service.asked.lock().unwrap().iter().all(|asked| asked.url == site.http.url), "asked whole");
        // A 2xx passes, but where one is billed: then it says nothing of the key.
        for status in [200, 204, 299] {
            *service.site.lock().unwrap() = Ok((status, ""));
            site.billed_2xx = false;
            assert_eq!(site_check(&service, &site, KEY).await, Ok(()), "{status}");
            site.billed_2xx = true;
            let why = site_check(&service, &site, KEY).await.unwrap_err();
            assert_eq!(why, BILLED, "{status}");
            assert!(!judge(&why) && !forbidden(&why));
        }
    }

    /// A hosted server's API key is cleared past another integration's profile
    /// and connection that do not read. One of its own that does not read
    /// refuses it, and the key stays.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_key_is_cleared_past_another_integrations_rows() {
        use crate::remote_mcp_oauth::tests::{a_hub, another_profile, in_one_row};
        const OWN: &str = "browser-use-cloud";
        let (dir, hub, owner) = a_hub("mcp-key-clear-past", None).await;
        let pill_proto::Actor::Member { member } = &owner else { panic!("{owner:?}") };
        let key = another_profile(&hub.way, member, OWN).await;
        another_profile(&hub.way, member, "better-stack").await;
        let path = hub.config.record_path();
        let spoil = |table: &str, integration: &str| in_one_row(&path, &format!("UPDATE {table} SET body = '~' || body WHERE integration_id = '{integration}'"));
        let mend = |table: &str, integration: &str| in_one_row(&path, &format!("UPDATE {table} SET body = substr(body, 2) WHERE integration_id = '{integration}'"));
        let named = json!({ "integration_id": OWN, "profile_id": "home", "secrets": { "api_key": "bu_0123456789abcdef" } });
        let clear = || setup(&hub.way, &owner, SECRET_CLEAR_COMMAND, &named);
        for table in ["r_integration_profile", "r_integration_connection"] {
            setup(&hub.way, &owner, SECRET_SET_COMMAND, &named).await.expect("kept").expect("the hub's own");
            assert!(store(&hub.way).holds(&key), "{table}: the premise");
            spoil(table, OWN);
            let refused = clear().await;
            mend(table, OWN);
            assert!(matches!(refused, Err(Rejected::Failed { .. })), "its own {table}: {refused:?}");
            assert!(store(&hub.way).holds(&key), "its own {table}: kept");

            spoil(table, "better-stack");
            let cleared = clear().await;
            mend(table, "better-stack");
            let cleared = cleared.unwrap_or_else(|why| panic!("another's {table}: {why:?}")).expect("the hub's own");
            assert!(matches!(&cleared, Output::IntegrationSecretsCleared { ok: true, cleared_keys } if cleared_keys == &["api_key"]), "another's {table}: {cleared:?}");
            assert!(!store(&hub.way).holds(&key), "another's {table}: cleared");
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_kept_key_is_for_its_own_server_alone_and_never_renews() {
        let kept = kept_key("bu_0123456789abcdef", "https://api.browser-use.com/v3/mcp").unwrap();
        assert_eq!((kept.token_type.as_str(), kept.refresh_token.as_ref(), kept.expires_at_ms), (KEY_TOKEN_TYPE, None, None));
        assert!(kept.signed_in_for("https://api.browser-use.com/v3/mcp"));
        assert!(!kept.signed_in_for("https://evil.example.com/v3/mcp"));
        assert!(!kept.expiring(i64::MAX), "never runs out");
        assert_eq!(kept.secrets(), vec!["bu_0123456789abcdef".to_owned()], "scrubbed from what the server says");
        assert!(!format!("{kept:?}").contains("bu_0123456789abcdef"), "its Debug never shows it");
        assert!(kept_key("k", "http://api.browser-use.com/v3/mcp").is_err(), "never over plain HTTP");
    }

    #[test]
    fn browser_use_cloud_sends_its_key_as_bearer_and_reads_four_tools_alone() {
        let entry = crate::integrations::catalog().get("browser-use-cloud").expect("shipped").clone();
        let auth = crate::integrations::remote_mcp_auth(&entry, None).unwrap();
        assert!(auth.signs_in);
        let key = auth.api_key.clone().expect("an API key");
        assert_eq!((key.secret.as_str(), key.env.as_str(), key.header), ("api_key", "BROWSER_USE_API_KEY", "authorization"));
        let mut allowed = key.read_only_tools.clone().unwrap();
        allowed.sort();
        assert_eq!(allowed, ["get_session", "get_session_messages", "list_browser_profiles", "list_sessions"]);
        assert_eq!(key.test_tool.as_ref().map(|tool| tool.name.as_str()), Some("list_browser_profiles"));
        let sent = crate::remote_mcp::mcp_post_request(&entry.remote_mcp_url(None, &Default::default()).unwrap(), auth.credential(Some("bu_0123456789abcdef")), &Default::default(), None, None, &json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })).unwrap();
        assert_eq!(sent.header("authorization"), Some("Bearer bu_0123456789abcdef"));
        assert_eq!(sent.url, "https://api.browser-use.com/v3/mcp");
        // An OAuth server's sign-in stays a bearer token.
        let oauth = crate::integrations::remote_mcp_auth(crate::integrations::catalog().get("run-cloud").unwrap(), None).unwrap();
        assert!(oauth.api_key.is_none());
        assert_eq!(oauth.credential(Some("at-1")).unwrap().header(), "authorization");
        assert!(oauth.credential(None).is_none());
    }
}
