//! The MCP bridge (Bridge 1): read-only helpers the hub's MCP servers
//! (`crate::mcp_proxy`) project an integration's MCP runtime through: never a
//! write, never a secret.

use super::*;

/// Whether an integration is an MCP server the hub's MCP transport carries:
/// `stdio_mcp` (run on its host) or `remote_mcp` (called by the hub).
pub fn is_mcp(entry: &Entry) -> bool {
    matches!(entry.manifest.runtime.mode, RuntimeMode::StdioMcp | RuntimeMode::RemoteMcp)
}

/// What the hosting machine runs one session of a `stdio_mcp` server's
/// profile with: its program and fixed arguments ([`plan_setup`]), what its
/// profile adds ([`plan_profile`]: its values' variables, folders, seed
/// files; never a secret's value, read on the host itself), and whether it
/// is held as a call from elsewhere ([`mcp_confined`]). A machine's own
/// (`local_host_only`, Dia: a loopback browser port, AppleEvents, its own
/// state folder), a Mac's own (`macos_node_only`, Flighty: its app's group
/// container), or one that reads the host's files or needs an OS
/// permission runs unconfined as its own runs do (`proxied: false`), for
/// any thread that may reach it ([`mcp_proxy_allowed`]);
/// every other one runs in the OS's sandbox behind its egress proxy
/// (`proxied: true`), wherever its caller is.
///
/// The server every level without pins of its own shares: started with no
/// level's switch ([`plan_mcp_run_for_tier`] with none).
pub fn plan_mcp_run(entry: &Entry, profile: Option<&IntegrationProfileRow>) -> Result<IntegrationRunSpec, String> {
    plan_mcp_run_for_tier(entry, profile, None)
}

/// [`plan_mcp_run`] of the server `tier`'s sessions run
/// (`runtime.tier_runtime`: Microsoft 365's `--read-only`): what the level
/// pins put on it as on a program's run ([`plan_run_for_tier`]). `None`, or
/// a level that pins nothing: the shared one, never the lowest level's, or
/// a Standard grant would be given a read-only server.
pub fn plan_mcp_run_for_tier(entry: &Entry, profile: Option<&IntegrationProfileRow>, tier: Option<CapabilityTier>) -> Result<IntegrationRunSpec, String> {
    if entry.manifest.runtime.mode != RuntimeMode::StdioMcp {
        return Err(format!("{} is not a stdio MCP server", entry.name()));
    }
    let slug = profile.map_or(DEFAULT_PROFILE, |row| row.slug.as_str());
    let mut run = plan_setup(entry, slug)?;
    if let Some(pins) = tier.and_then(|tier| mcp_tier_pins(entry, tier)) {
        pin_level(entry, pins.clone(), &mut run)?;
    }
    let mut run = plan_profile(entry, profile, run)?;
    run.proxied = mcp_confined(entry);
    Ok(run)
}

/// What a `stdio_mcp` server's level pins (`runtime.tier_runtime`): the
/// level then has a server of its own on the host
/// ([`crate::mcp_proxy::integration_tier_server_id`]). None where it pins
/// nothing, and for any other runtime.
pub fn mcp_tier_pins(entry: &Entry, tier: CapabilityTier) -> Option<&TierPins> {
    let runtime = &entry.manifest.runtime;
    runtime.tier_runtime.as_ref().filter(|_| runtime.mode == RuntimeMode::StdioMcp)?.given(plugin_tier(tier))
}

/// Whether a `stdio_mcp` server's sessions run in the OS's sandbox behind
/// its egress proxy: yes, unless it is a machine's own
/// (`local_host_only`), a Mac's own (`macos_node_only`: what it reads is
/// the Mac's, under the person's home, which the sandbox denies), or its
/// manifest declares files of the host's it reads (`permissions.files`)
/// or an OS permission it needs (`permissions.os_permissions`). Either way
/// it is reached from elsewhere unless its connection's owner turned that
/// off ([`mcp_proxy_allowed`]).
pub fn mcp_confined(entry: &Entry) -> bool {
    manifest_confined(&entry.manifest)
}

/// [`mcp_confined`], of a manifest alone.
fn manifest_confined(manifest: &IntegrationManifest) -> bool {
    !matches!(manifest.runtime.execution_locality, ExecutionLocality::LocalHostOnly | ExecutionLocality::MacosNodeOnly) && manifest.permissions.files.is_empty() && manifest.permissions.os_permissions.is_empty()
}

/// Whether what an integration runs on its machine is outside that
/// machine's sandbox, as the screens say it: an MCP server's sessions, or a
/// program's triggers alone ([`trigger_confined`]; its calls from elsewhere
/// are held all the same). Never a hosted server, which no machine runs.
pub fn unconfined(manifest: &IntegrationManifest) -> bool {
    manifest.runtime.mode != RuntimeMode::RemoteMcp && !manifest_confined(manifest)
}

/// Whether a `stdio_mcp` server runs only on a machine that says
/// [`pill_proto::integrations_exec::INTEGRATION_EGRESS_CIDRS_FEATURE`]: held
/// in the OS's sandbox ([`mcp_confined`]), it names address ranges
/// ([`manifest_cidrs`]), which a machine from before would drop without a
/// word, and run it with no network at all.
pub fn mcp_needs_egress_cidrs(entry: &Entry) -> bool {
    mcp_confined(entry) && !manifest_cidrs(&entry.manifest).is_empty()
}

/// Whether a `stdio_mcp` server held in its host's sandbox
/// ([`mcp_confined`]) may reach the network, whatever profile it runs as
/// ([`reaches_no_network`]): a Windows machine without its administrator
/// setup holds only one that never does
/// ([`pill_proto::integrations_exec::CallsHeld::refuses_server`]).
pub fn mcp_needs_network(entry: &Entry) -> bool {
    mcp_confined(entry) && !reaches_no_network(&entry.manifest)
}

/// Whether a `stdio_mcp` server runs only on a machine that gives it a
/// `HOME` of the profile's own (`profiles.isolate_home`): one that says
/// [`pill_proto::integrations_exec::INTEGRATION_ISOLATE_HOME_FEATURE`], or a
/// Linux one. An older Mac would drop the ask without a word, and run it in
/// its owner's own.
pub fn mcp_needs_isolate_home(entry: &Entry) -> bool {
    entry.manifest.runtime.mode == RuntimeMode::StdioMcp && entry.manifest.profile_spec().isolate_home
}

/// Whether a thread's use of an MCP integration at `tier` must pass through
/// the hub even on the server's own machine: every Read-only grant, whose
/// tools the hub alone holds to reading. One rule wherever its caller is:
/// a Read-only server with write tools among its own (Flighty), or with
/// none annotated, is listed the same on its own machine as from a sandbox.
/// And every server of an integration whose manifest bounds what Pill keeps
/// of its data (`retention`): only a call through the hub taints its thread
/// with the integration and profile it ran as, so a purge reaches what the
/// thread did with it (`architecture/integrations/retention-enforcement`).
/// And every server the hub signs in itself (`oauth_pkce`,
/// [`pill_plugin::integration::AuthWay::hub_pkce`]): only a session opened
/// through the hub has its sign-in renewed and handed over first.
/// And every grant whose level the manifest holds to a list of tools
/// (`runtime.tier_tools`, at that level or one above it): only the hub
/// holds a session to it, so a Standard or Admin grant on the server's own
/// machine is held as from anywhere else.
pub fn mcp_held_by_hub(entry: &Entry, tier: CapabilityTier) -> bool {
    tier == CapabilityTier::ReadOnly || entry.manifest.retention.is_some() || entry.manifest.auth.ways().iter().any(|way| way.hub_pkce()) || entry.mcp_tier_tools(tier).1.is_some()
}

/// Whether an integration may be reached from another machine, a sandbox
/// or an Isolated VM, as the way it runs and its connection (if any) say:
/// one rule for the MCP bridge ([`mcp_proxy_allowed`]), what a thread is
/// told ([`described`]'s `remote_ok`) and what it may ask for
/// (`integration_request_access`). A hosted MCP server (`remote_mcp`) is
/// called by the hub itself, so from anywhere; every other one (`#26009`)
/// unless its connection's owner turned it off ([`Entry::proxy_allowed_for`]),
/// a `stdio_mcp` server that runs unconfined ([`mcp_confined`]: a
/// machine's own, as Dia; a Mac's own, as Flighty) included: it still runs
/// on its host as [`plan_mcp_run`] says, reached through the hub's bridge.
pub fn reach_allowed(entry: &Entry, connection: Option<&IntegrationConnectionRow>) -> bool {
    match entry.manifest.runtime.mode {
        RuntimeMode::RemoteMcp => true,
        RuntimeMode::StdioMcp | RuntimeMode::Cli => entry.proxy_allowed_for(connection),
    }
}

/// Whether a `stdio_mcp` integration's connection may be reached from
/// another machine through its host ([`reach_allowed`]).
pub fn mcp_proxy_allowed(entry: &Entry, connection: &IntegrationConnectionRow) -> bool {
    reach_allowed(entry, Some(connection))
}

/// How a `remote_mcp` profile signs in, read from its manifest: whether it
/// signs in at all (`remote_mcp_oauth` or an API key, `api_key_guided`;
/// `none`: an open server), what holds a Read-only grant, the scopes a
/// Read-only sign-in asks for, and whether the server must say what it
/// granted. Fails closed: a way in the manifest does not name is an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteMcpAuth {
    pub signs_in: bool,
    pub enforcement: pill_plugin::integration::ReadOnlyEnforcement,
    pub read_only_scopes: Vec<String>,
    pub require_granted_scope: bool,
    /// An API key's way (`api_key_guided`): the header it goes in, and the
    /// tools a Read-only grant may call where an allowlist holds it. The
    /// key itself is kept as the profile's sign-in, in the hub's key store
    /// ([`crate::remote_mcp_key`]). Boxed: every hosted server's plan
    /// carries this, and most sign in with OAuth.
    pub api_key: Option<Box<pill_plugin::integration::RemoteMcpApiKey>>,
}

impl RemoteMcpAuth {
    /// How a request goes under `secret` (a sign-in's access token, or the
    /// kept API key): in the API key's own header and scheme, else as a
    /// bearer token.
    pub fn credential<'a>(&self, secret: Option<&'a str>) -> Option<crate::remote_mcp::McpAuth<'a>> {
        let secret = secret?;
        Some(match &self.api_key {
            Some(key) => crate::remote_mcp::McpAuth::api_key(key.header, key.auth_scheme, secret),
            None => crate::remote_mcp::McpAuth::bearer(secret),
        })
    }
}

/// [`RemoteMcpAuth`] of `entry` under the way in `provider` names.
pub fn remote_mcp_auth(entry: &Entry, provider: Option<&str>) -> Result<RemoteMcpAuth, String> {
    let way = entry.manifest.way(provider)?;
    match way.flow {
        pill_plugin::integration::AuthFlow::None => Ok(RemoteMcpAuth { signs_in: false, enforcement: Default::default(), read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None }),
        pill_plugin::integration::AuthFlow::RemoteMcpOauth => {
            let spec = way.remote_mcp_oauth.cloned().unwrap_or_default();
            let read_only_scopes = if entry.offered_tiers().is_empty() || entry.offered_tiers().contains(&CapabilityTier::ReadOnly) { entry.remote_mcp_scopes(provider, CapabilityTier::ReadOnly)? } else { Vec::new() };
            Ok(RemoteMcpAuth { signs_in: true, enforcement: spec.read_only_enforcement(), read_only_scopes, require_granted_scope: spec.require_granted_scope, api_key: None })
        }
        pill_plugin::integration::AuthFlow::ApiKeyGuided => {
            let key = entry.manifest.remote_mcp_api_key(provider)?;
            Ok(RemoteMcpAuth { signs_in: true, enforcement: Default::default(), read_only_scopes: Vec::new(), require_granted_scope: false, api_key: Some(Box::new(key)) })
        }
        other => Err(format!("{} signs in with {}, which no hosted MCP server does", entry.name(), other.as_str())),
    }
}
