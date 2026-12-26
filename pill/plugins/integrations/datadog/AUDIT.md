# Datadog: audit

Audited 2026-12-23, when the entry moved from `pup` with an API key and an application key to Datadog's own hosted MCP server. The checks below are unauthenticated: no Datadog account was used.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://{site.mcp}/v1/mcp` (Datadog's own hosted server, Streamable HTTP) |
| Documentation | https://docs.datadoghq.com/mcp_server/ (HTTP 200) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to install, so no version or checksum to pin; the hub calls the server itself (`hub_direct`), `no_auto_update: true` |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE (S256), dynamic client registration |
| Levels | `read_only` and `standard`; Read-only held by tool annotations (`read_only_enforcement: "tool_annotations"`), `scopes` `["mcp_all"]` |
| Category | `software_cloud / monitoring_testing` |

Datadog runs one server per site. The `site` select fills `runtime.remote_mcp_url` only from its own options' `vars`, so a profile reaches the one site it was made for.

## Live checks (2026-12-23 UTC)

For all seven sites:

- `POST /v1/mcp` (an MCP `initialize`) with no token: **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://<mcp host>/.well-known/oauth-protected-resource/v1/mcp"`, on the server's own origin.
- **RFC 9728**, that address: **HTTP 200**, `resource` and the one `authorization_servers` entry both `https://<mcp host>/v1/mcp`.
- **RFC 8414** `https://<mcp host>/.well-known/oauth-authorization-server/v1/mcp`: **HTTP 200**, `issuer` `https://<mcp host>/v1/mcp` (exact), `scopes_supported` `["mcp_all"]`, `token_endpoint_auth_methods_supported` `["none"]`, `code_challenge_methods_supported` `["S256"]`. The authorization, token and registration endpoints are on the site's app host.
- **Dynamic client registration (RFC 7591):** a public client (`token_endpoint_auth_method` `none`) was accepted (HTTP 201) with the hub's callback (`https://<hub>/oauth/remote-mcp/callback`) and with a loopback one (`http://127.0.0.1:<port>/callback`). Neither client was used to sign in. UK1, added after the other six, was checked the same way on the same day: metadata HTTP 200, registration HTTP 201 with both callbacks.

| Site | MCP server | Sign-in host |
|---|---|---|
| US1 (default) | `mcp.datadoghq.com` | `app.datadoghq.com` |
| US3 | `mcp.us3.datadoghq.com` | `us3.datadoghq.com` |
| US5 | `mcp.us5.datadoghq.com` | `us5.datadoghq.com` |
| EU1 | `mcp.datadoghq.eu` | `app.datadoghq.eu` |
| UK1 | `mcp.uk1.datadoghq.com` | `uk1.datadoghq.com` |
| AP1 | `mcp.ap1.datadoghq.com` | `ap1.datadoghq.com` |
| AP2 | `mcp.ap2.datadoghq.com` | `ap2.datadoghq.com` |

US1-FED and the other GovCloud sites (`ddog-gov.com`) are left out: `mcp.ddog-gov.com` answered HTTP 404 for its protected resource metadata, so there is no sign-in to find. A tip says so.

## Sign-in

`registration` is left at `auto`, so the hub registers a public PKCE client itself, and `redirect_uri` is left out, so the sign-in returns to the hub's own callback, or to loopback where the hub has no public address. The member types no client ID, secret or key; the one choice is the site. The hub keeps each profile's tokens (`oauth_token_set`).

## Read-only

Datadog has one scope, `mcp_all`, which covers reading and writing, so it can't narrow a grant. Read-only is held by annotations: the hub lists and calls only tools Datadog marks `readOnlyHint: true` and never `destructiveHint: true`; any other call is refused before it reaches Datadog. A tool left unmarked is treated as one that writes.

**Standard** may call every tool the member's own Datadog permissions allow. By default nothing in Pill holds such a call until the member says yes, so the safety notes tell agents what to confirm first.

## Network

`permissions.network` lists only the hosts the server and its sign-in use:

| Host | For |
|---|---|
| `mcp.datadoghq.com` | US1: the MCP server and its metadata |
| `mcp.us3.datadoghq.com` | US3: the MCP server and its metadata |
| `mcp.us5.datadoghq.com` | US5: the MCP server and its metadata |
| `mcp.datadoghq.eu` | EU1: the MCP server and its metadata |
| `mcp.uk1.datadoghq.com` | UK1: the MCP server and its metadata |
| `mcp.ap1.datadoghq.com` | AP1: the MCP server and its metadata |
| `mcp.ap2.datadoghq.com` | AP2: the MCP server and its metadata |
| `app.datadoghq.com` | US1: authorize, token, registration |
| `us3.datadoghq.com` | US3: authorize, token, registration |
| `us5.datadoghq.com` | US5: authorize, token, registration |
| `app.datadoghq.eu` | EU1: authorize, token, registration |
| `uk1.datadoghq.com` | UK1: authorize, token, registration |
| `ap1.datadoghq.com` | AP1: authorize, token, registration |
| `ap2.datadoghq.com` | AP2: authorize, token, registration |

## Privacy and safety

- **Where it runs.** `hub_direct`: the hub calls Datadog itself. No program runs on any node and nothing listens.
- **Data.** What an agent reads or changes goes through Datadog's servers. A tip and the first safety note say so.
- **No telemetry, no webhooks.** Pill sends none and registers no inbound endpoint; every call is a request the hub makes.
- **Updates.** The server changes on Datadog's schedule. Its tool list is read live at every connection; Pill pins no version.

## Triggers

None yet. Read on 2026-12-26, with no Datadog account:

- **The tools are there.** Datadog documents `search_datadog_events` (monitor alerts among them) and `search_datadog_monitors`, both in the default toolset (https://docs.datadoghq.com/mcp_server/tools/).
- **Their answers can't be read.** A trigger needs JSON. A recorded `search_datadog_logs` answer is a `<METADATA>` block and then a table inside `<TSV_DATA>` tags, made for a model to read (https://zenn.dev/ryomiyake/articles/datadog-mcp-server-field-test, 2026-09), and Datadog's change log (https://github.com/datadog-labs/mcp-server) speaks of TSV and YAML answers too. None of an event or a monitor search in JSON was found.
- **One argument is unknown.** Both tools require a `telemetry` object, and no source says what goes in it.

To add them: sign in, read `tools/list` for `telemetry`, `readOnlyHint` and any `outputSchema`, and one answer of each tool.

## What the move changed (0.2.0 to 0.3.0)

- **Gone with the CLI:** the pinned release and its checksums, the blocked commands and flags, both keys, and Admin.
- **The `alerts.triggered` poll is gone**, with nothing in its place yet (Triggers, above). A routine that ran on it no longer fires and needs another trigger, such as a schedule.
- **US1-FED is no longer offered**; UK1 and AP2 are new.
- **Existing profiles.** A profile made with an API key and an application key holds no sign-in for the hosted server: it has to be signed in again. The old key is no longer used and can be revoked at Datadog.

## Known gaps

- The signed-in `tools/list` and its annotations are not verified yet; that needs a Datadog account. A tool with no annotation is refused on Read-only, so a gap there hides a reading tool and never lets one write.
