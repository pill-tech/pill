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
//! public HTTPS to the profile's own server alone, never across a
//! redirect, scrubbed from whatever the server says, and let go with its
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
//!   its tools to anyone. A key the server refuses outright (`401`) is let
//!   go at once, if it is still the one kept, and the profile signed out
//!   (the health check tells of it), so no thread is ever offered it. Any
//!   other failure says nothing sure of the key, so it is kept and a thread
//!   testing it never signs a profile out: a `403` (a firewall, a plan or
//!   billing say it too), a check tool that failed in its own words, a
//!   server out of reach ([`Tested`]);
//! - `integration.profile_secrets_status`: whether it is kept, by name.

use std::time::Duration;

use pill_plugin::integration::{AuthFlow, RemoteMcpApiKey, RuntimeMode};
use pill_proto::{Actor, CapabilityTier, IntegrationProfileRow, Output, Rejected};
use serde_json::{json, Value};

use crate::integrations::{Entry, SECRET_CLEAR_COMMAND, SECRET_SET_COMMAND, TEST_COMMAND};
use crate::remote_mcp::{canonical_resource, scrub_text, KeptGrant, McpAuth, PostFailure, RemoteMcpTokenStore, RemoteMcpTokens, ToolPolicy};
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
        registered_redirect: None,
        registered_scopes: Vec::new(),
        bundle_resources: Vec::new(),
        confidential: None,
    })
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
    let (key, thread) = (entry.id.clone(), by.cloned());
    let (row, at) = way
        .record
        .read(move |store| {
            let Some(row) = store.integration_profiles_of(&key)?.into_iter().find(|p| p.id.as_str() == named || p.slug == named) else { return Ok(None) };
            if let Some(thread) = &thread {
                if !crate::reads::thread_sees_integration_profile(store, thread, &row)? {
                    return Ok(None);
                }
            }
            let at = crate::integrations::health::checked_at(store, &row)?;
            Ok(Some((row, at)))
        })
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })?
        .ok_or_else(|| Rejected::invalid(format!("{} has no profile {:?}", entry.name(), crate::integrations::opt_text(args, "profile_id").ok().flatten().unwrap_or_default())))?;
    let way_in = entry.manifest.way(row.provider.as_deref()).map_err(Rejected::invalid)?;
    if way_in.flow != AuthFlow::ApiKeyGuided {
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
/// ([`crate::integrations::health::Found`]). Passed: signed in. Refused: the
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
        Tested::Passed(_) => Some(Found::Ok),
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
        Tested::Refused { .. } if superseded => Output::IntegrationTested { ok: false, summary: None, error: Some(format!("{} refused the key tested, but a new one was kept meanwhile: it is kept. Test again.", target.entry.name())) },
        Tested::Refused { why, .. } | Tested::NotKept(why) | Tested::Unproven(why) | Tested::Unreachable(why) => Output::IntegrationTested { ok: false, summary: None, error: Some(why) },
    }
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
    let auth = McpAuth::api_key(target.key.header, &kept.access_token);
    let probe = crate::remote_mcp_oauth::probe_session(&transport, &url, Some(auth), &headers, target.key.test_tool.as_ref().map(|tool| (tool, &policy)));
    let hidden = [kept.access_token.clone()];
    match tokio::time::timeout(TEST_WITHIN, probe).await {
        Ok(Ok(tools)) => Tested::Passed(tools.len()),
        Ok(Err(why)) if judge(&why) => Tested::Refused { why: refused_words(name), version },
        // The server no longer lists its check tool for reading: the server
        // changed, not the key.
        Ok(Err(why)) if why.starts_with("its check tool") => Tested::Unreachable(format!("{name} no longer offers its check tool ({why}). The key is kept.")),
        Ok(Err(why)) if why.starts_with("its check (") => Tested::Unproven(scrub_text(&format!("{name} did not pass its check with this API key ({why}). The key is kept: if this goes on, check the key and the account, then test again."), &hidden)),
        Ok(Err(why)) if forbidden(&why) => Tested::Unproven(scrub_text(&format!("{name} answered 403 (forbidden) to this API key: a firewall, the account's plan or its billing may say so too. The key is kept: check the account, then test again."), &hidden)),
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
mod tests {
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
        assert_eq!(tested(&hub.way, &target).await, Tested::Passed(2));
        assert!(tokens.seen().is_empty(), "{:?}", tokens.seen());
        assert!(probe.seen().iter().any(|what| what == "tools/list"), "{:?}", probe.seen());
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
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
