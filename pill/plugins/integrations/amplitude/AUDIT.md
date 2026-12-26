# Audit: Amplitude (`dev.pill.amplitude`)

Audited 2026-12-18. The checks below are unauthenticated: no Amplitude account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Amplitude MCP, Amplitude's own hosted MCP server |
| Address | `https://{region.mcp}/mcp` (Streamable HTTP): `mcp.amplitude.com` (US) or `mcp.eu.amplitude.com` (EU) |
| Publisher | Amplitude, Inc. |
| Documentation | https://amplitude.com/docs/amplitude-ai/amplitude-mcp (HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Amplitude |
| Install | `remote_mcp`. Nothing is downloaded, so there is no version or checksum to pin. |

## Live checks (2026-12-18 UTC)

For both regions:

- `POST /mcp` (an MCP `initialize`) with no token returns **HTTP 401**, `WWW-Authenticate: Bearer realm="OAuth", resource_metadata="https://mcp.amplitude.com/.well-known/oauth-protected-resource/mcp"`. The metadata is on the server's own origin.
- **RFC 9728** `GET /.well-known/oauth-protected-resource/mcp` returns **HTTP 200**: `resource` `https://mcp.amplitude.com/mcp` (the server's address exactly), `authorization_servers` `["https://mcp.amplitude.com"]`, `scopes_supported` `["all:read", "all:write"]`.
- **RFC 8414** `GET /.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://mcp.amplitude.com` (the one asked for, exactly), `authorization_endpoint` `/authorize`, `token_endpoint` `/token`, `registration_endpoint` `/register` (RFC 7591), `revocation_endpoint` `/revoke`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["client_secret_post", "none"]`, `client_id_metadata_document_supported` `true`, scopes `all:read`, `all:write`, `offline_access`.

| Region option | MCP server | Issuer and sign-in endpoints |
|---|---|---|
| `us` (default) | `mcp.amplitude.com`: 401 + RFC 9728/8414 (HTTP 200) | `https://mcp.amplitude.com` |
| `eu` | `mcp.eu.amplitude.com`: 401 + RFC 9728/8414 (HTTP 200), `resource` `https://mcp.eu.amplitude.com/mcp` | `https://mcp.eu.amplitude.com` |

`permissions.network` lists both hosts. The `region` select fills `runtime.remote_mcp_url` only from its own options' `vars`, so no other host can be reached. Each region signs in on its own host, so data and tokens stay in the region the member picked.

## Sign-in

`remote_mcp_oauth` with `registration` left at `auto`: the server offers dynamic client registration, so the hub registers a public PKCE client with a loopback redirect. No client ID or secret is asked of the member. The hub keeps each profile's tokens (`oauth_token_set`).

## Access levels

Amplitude splits its grant into two scopes, `all:read` and `all:write`, so a Read-only grant can be held by Amplitude itself:

- **Read-only** asks for `["all:read", "offline_access"]` with `read_only_enforcement: "both"`: the hub asks for those alone, checks what the token answer says was granted, and also lists and calls only tools Amplitude marks `readOnlyHint: true` (never `destructiveHint: true`). A Read-only profile can't create or change charts, dashboards, cohorts or experiments.
- **Standard** asks for `["all:read", "all:write", "offline_access"]`. The safety notes tell agents to say what will change and confirm before creating or changing what the team sees (`agent_hints.safety_notes`). Standard itself asks for no approval: by default nothing in Pill holds a call until the member says yes. A workspace or role whose Approvals is anything but "Accept everything" can ask before a call.
- No `admin` level.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Amplitude itself. No program runs on any node, and nothing listens.
- **Data.** Queries and results go through Amplitude's servers, as they would from Amplitude's own apps. A `tips` entry and the first safety note say so.
- **Webhooks.** None: nothing public listens. No triggers yet (Triggers, below).
- **Telemetry.** None of Pill's. The hub only calls the hosts above.
- **Updates.** `no_auto_update: true`. There is nothing to update locally.

## Open-source alternatives considered

Pill prefers an audited open-source tool over a hosted server. Amplitude publishes no open-source MCP server or CLI of its own; community wrappers of its REST APIs need project API and secret keys that can't be narrowed to reading. Amplitude's hosted server, with its read-only scope, is the safer choice.

## Triggers

None yet. Following one saved chart needs `get_amplitude_charts` (the tool list, https://amplitude.com/docs/amplitude-ai/amplitude-mcp/tools). Not published: its arguments and its answer, which may be CSV. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-check both regions' RFC 9728/8414 metadata and scopes when Amplitude changes its MCP documentation, and confirm `readOnlyHint` annotations in a signed-in `tools/list`.
