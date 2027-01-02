# Audit: Microsoft Sentinel (`dev.pill.microsoft-sentinel`)

Audited 2026-12-18. The upstream checks ran in clean cloud machines: the npm packages and their integrity, an install with scripts off, the server's tool list under Pill's arguments, and Microsoft's hosted Sentinel servers and their sign-in metadata.

| | |
|---|---|
| Upstream | https://github.com/microsoft/mcp (Microsoft's Azure MCP Server) |
| License | `MIT` (GitHub, `package.json` and `LICENSE` agree) |
| Program | `azmcp` (open_source_mcp, runtime `stdio_mcp`), a Node launcher for a native build |
| Pin | npm `@azure/mcp` at exactly `3.0.3` (2026-12-08), `no_auto_update: true`, install scripts off |
| Auth | `api_key_guided`: an app registration's tenant ID, client ID and client secret, and a subscription ID |
| Category | `software_cloud` / `monitoring_testing` |
| Offered | not yet: held back on every hub (`HIDDEN_BUILT_IN_INTEGRATIONS`), see "Why it is held back" |

## Why it is held back

Agents reach this server only in the OS's sandbox, and it does not run there on every system Pill offers it on:

- **Linux.** Checked 2026-12-24 at 3.0.3, started as an agent's session starts it: npm's launcher starts the native build as a second process, which stops with `Failed to create CoreCLR, HRESULT: 0x8007000E` before it answers `initialize`, with user namespaces and with Landlock alone. Outside the sandbox the same install answers, so setup's own check can pass. The native build started directly answers in both sandboxes.
- **macOS.** Not checked again that day. In earlier work on it, .NET's TLS needed `com.apple.SecurityServer`, which the sandbox denies.
- **Windows.** It answers there since 2027-01-02, in an AppContainer ([Windows](#windows-2027-01-02)), once an administrator has done the one-time setup.

To offer it again, make it answer in the sandbox, then take its line out of `HIDDEN_BUILT_IN_INTEGRATIONS` and the app's `HIDDEN_CATALOG_IDS`.

## Why this server, not the hosted Sentinel server

Microsoft also runs a hosted Sentinel MCP server (`https://sentinel.microsoft.com/mcp/data-exploration`, with `triage` and `security-copilot-agent-creation` collections). It was checked live on 2026-12-18:

- An `initialize` with no token answers `401`, `WWW-Authenticate: Bearer error="invalid_request", error_description="No access token was provided in this request", resource_metadata="https://sentinel.microsoft.com/mcp/.well-known/oauth-protected-resource/data-exploration"`.
- That metadata names `resource: https://sentinel.microsoft.com/mcp/data-exploration` and one authorization server, `https://login.microsoftonline.com/organizations/v2.0`, with the scope `4500ebfb-89b6-4b14-a480-7f749797bfcd/.default`.
- That authorization server's metadata names its issuer as `https://login.microsoftonline.com/{tenantid}/v2.0`, a template rather than the address asked for, does not list PKCE `S256` in `code_challenge_methods_supported`, and offers no dynamic client registration.

Pill's hosted-server sign-in requires the issuer to match exactly and PKCE `S256` to be advertised, so it can't sign in there yet. The hosted server is also marked preview for most of its tools, needs the Sentinel data lake, and expects each customer to register an app. Microsoft's open-source Azure MCP Server reaches the same incidents, alerts and logs through Log Analytics, which every Sentinel workspace is built on, so Pill uses it.

## Provenance

| Package | Integrity |
|---|---|
| `@azure/mcp@3.0.3` | `sha512-S/wTRxmpKHZYPQEtysVs21vvhO2xUUZ4VazKCezdPaPMuk2iTmzBYdNYjgM4i+2FDL06LMHKYC2RN8ON+yRsVw==` |
| `@azure/mcp-darwin-arm64@3.0.3` | `sha512-100mxxlVh/VCGzO/LZWv0MSjVFjQ7mFLXnHVleGg/hrOXMw5x6MrU1jg1XmM+qoU6FTaS8bT3TMntBgqoSZy8g==` |
| `@azure/mcp-darwin-x64@3.0.3` | `sha512-ewUionMf/YP3RRjHnv4bkTsAYLmCP+Z18+YgdPtX0KgdcBV0WxOXirRJS2fVnLrxhULn6aMjXM9RulPKX1Tuzg==` |
| `@azure/mcp-linux-x64@3.0.3` | `sha512-tik7762UhNpVoS4QW6US0ZGDn8HVoluQhVkRrgCfzN7+rBuNfKP619P42HH41jm0nnZ8WsGlIQJwdpsI/M1tjg==` |
| `@azure/mcp-linux-arm64@3.0.3` | `sha512-+wwAMsvOPlxstSkMqRX1Co62yxiTH0EEOJGHqjnLeJyBMbtkInYYQiUy8oOIPzixiMH3pdgxD4r15P32rcmHpQ==` |
| `@azure/mcp-win32-x64@3.0.3` | `sha512-A5oiSOYdF6gebR2rLtL1tnVUfSV03qi307zscOUtNYn3p8b3VUH9aqg86kOEpMYkjUZWrx7oPv5MQwu/8uyEcw==` |

npm checks these on install. `@azure/mcp` is a small launcher (`index.js`) whose platform build comes as an optional dependency, installed alongside it. 3.0.3 is the newest stable release: npm's `latest` tag points at a 4.0 beta, which Pill does not use. The build reports `3.0.3+263d8ac025f323059e4d9c2aaf589335d7f6cf48`. It needs Node 22 or newer.

**Install scripts.** The package's `postinstall` only checks that the platform package resolved; Pill installs with scripts off. The launcher has a fallback that runs `npm install` for the platform package if it is missing; with the optional dependency installed it is never reached, and Pill's sandbox for the server would refuse to start npm or a shell in any case.

## What it runs

`azmcp server start --namespace=monitor --mode=all --read-only --disable-proxy-tools` (`runtime.args`):

- `--namespace=monitor` offers Azure Monitor's tools alone (Log Analytics, activity log, metrics). The server adds nothing else from Azure.
- `--mode=all` lists each tool on its own with its annotations, instead of one routing tool with none.
- `--read-only` registers only read operations. Without it the same namespace lists 19 tools: the 5 it removes are `monitor_webtests_createorupdate` (creates or changes availability tests) and 4 instrumentation orchestrator tools that analyze an app's source on the machine to plan its monitoring. Pill always passes it, and `capability_tiers` is `read_only` alone.
- `--disable-proxy-tools` leaves out tools the server would load from outside sources.

Every other server flag (transport, namespaces and modes, debug and support logging, the `--dangerously-*` switches, other clouds and outgoing-auth strategies) is in `runtime.blocked_flags`.

`env_overrides` turns off both telemetry streams (`AZURE_MCP_COLLECT_TELEMETRY=false`, `AZURE_MCP_COLLECT_TELEMETRY_MICROSOFT=false`), which upstream's README documents as on by default.

**Credentials.** `AZURE_TENANT_ID`, `AZURE_CLIENT_ID` and `AZURE_SUBSCRIPTION_ID` come from `auth.fields` and `AZURE_CLIENT_SECRET` from `auth.secrets`. `AZURE_TOKEN_CREDENTIALS` is set to `EnvironmentCredential` by a one-option field, which pins Azure Identity's chain to that app's secret: never the machine's own Azure CLI sign-in, a managed identity or an interactive browser window.

## Tools

Read live on 2026-12-18 under Pill's arguments: 14 tools, every one `readOnlyHint: true`, `destructiveHint: false`:

`monitor_workspace_list`, `monitor_table_list`, `monitor_table_type_list`, `monitor_workspace_log_query` (KQL over a workspace: `workspace`, `table`, `query`), `monitor_workspace_log_search`, `monitor_resource_log_query`, `monitor_activitylog_list`, `monitor_metrics_query`, `monitor_metrics_batchquery`, `monitor_metrics_definitions`, `monitor_healthmodels_list`, `monitor_healthmodels_get`, `monitor_webtests_get`, `monitor_instrumentation_get-learning-resource`.

Sentinel's incidents and alerts are the `SecurityIncident` and `SecurityAlert` tables in the workspace, read with `monitor_workspace_log_query`; the agent hints give KQL for both. That tool reads only the last `hours` (24 when not given) and adds `| limit 20` to a query that sets no limit of its own, so the examples set `hours` and a limit, and the safety notes tell agents to. Setup's check is `monitor_workspace_list` with no arguments, which proves the app's sign-in against the chosen subscription.

## Runtime review

- **Network.** `login.microsoftonline.com` (tokens), `management.azure.com` (workspaces, tables, activity log), `api.loganalytics.io` and `api.loganalytics.azure.com` (KQL queries) and `*.monitor.azure.com` (metrics).
- **Telemetry and updates.** Off (above). There is no update check.
- **Files.** None written; support logging to a folder is a blocked flag.
- **Access.** What the app can read is set by its Azure roles: the setup steps ask for Microsoft Sentinel Reader or Log Analytics Reader on the workspace and Reader on the subscription.

## Triggers

None yet. It cannot run confined ("Why it is held back"), and a trigger always runs so: one shipped now could never start.

Once it can, `incidents.new` needs no query put together from anyone's words. `monitor_workspace_log_query` takes `table`, `query`, `hours` and `limit` each on its own, and `query: "recent"` is a query the server itself keeps, newest first by `TimeGenerated` (`MonitorService.cs` at `Azure.Mcp.Server-3.0.3`, read 2026-12-26). So `{workspace, table: "SecurityIncident", query: "recent", hours: 1, limit}`, known by `IncidentNumber` and `Status`: no cursor or parameter goes into KQL. Its other required arguments and its answer are still to be read from the running server.

## Placement

- `execution_locality: any_node`, `os_support: ["macos", "linux", "windows"]`: native builds for macOS, Linux and Windows on x64 and arm64.
- `multi_profile: true` with `xdg_env` isolation: each profile has its own tenant, app and subscription.

## What a live end-to-end test needs

An Azure subscription with a Log Analytics workspace that has Microsoft Sentinel turned on, and an app registration with reader roles on it. Sentinel bills by data ingested, so a test workspace with little data costs little.

## Windows (2027-01-02)

A thread's session with this server is held in an AppContainer on Windows for as long as it lasts, a local thread's too, and reaches only the hosts its manifest lets it, through Pill's own broker. **That takes the one-time administrator setup** (`pill-node setup-windows-confinement`, [the integration guide](../../../docs/plugins/integration.md#install)): without it every session is refused, with the command to run, and nothing is started. Setup's own check is not held, so it can pass on a machine where sessions still need that.

Checked held that way on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path and given a synthetic sign-in: `tools/list` returned 14 tools in 6.0 s, and a call answered 401, with no Azure sign-in to use. When the session closed, nothing of it was left: no process, no access to the install, no profile or run folder. It stays hidden for what it does on Linux ([why](#why-it-is-held-back)).

## Re-audit

On a new stable release, re-pin the version and every integrity value, re-read the tool list under Pill's arguments, and recheck the telemetry switches and credential chain. Recheck the hosted Sentinel server's sign-in metadata: once Pill can sign in there, it may replace or join this server.
