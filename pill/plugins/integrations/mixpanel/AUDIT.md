# Audit: Mixpanel (`dev.pill.mixpanel`)

Audited 2026-12-18. The checks below are unauthenticated: no Mixpanel account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Mixpanel MCP, Mixpanel's own hosted MCP server |
| Address | `https://{region.mcp}/mcp` (Streamable HTTP): `mcp.mixpanel.com` (US), `mcp-eu.mixpanel.com` (EU) or `mcp-in.mixpanel.com` (India) |
| Publisher | Mixpanel, Inc. |
| Documentation | https://docs.mixpanel.com/docs/mcp (HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Mixpanel |
| Install | `remote_mcp`. Nothing is downloaded, so there is no version or checksum to pin. |

## Live checks (2026-12-18 UTC)

For all three regions:

- `POST /mcp` (an MCP `initialize`) with no token returns **HTTP 401**, `WWW-Authenticate: Bearer scope="projects analysis events ...", resource_metadata="https://mcp.mixpanel.com/.well-known/oauth-protected-resource/mcp"` (each region names its own host). The metadata is on the server's own origin.
- **RFC 9728** `GET /.well-known/oauth-protected-resource/mcp` returns **HTTP 200**: `resource` the server's address exactly, `authorization_servers` `["https://auth.mixpanel.com"]`, `bearer_methods_supported` `["header"]`, and 25 `scopes_supported` named by product area (`projects`, `analysis`, `events`, `insights`, `funnels`, `flows`, `retention`, `cohorts`, `dashboard_reports`, `experiments`, `feature_flags`, `data:read`, and more).
- **RFC 8414** `GET https://auth.mixpanel.com/.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://auth.mixpanel.com` (the one asked for, exactly), `authorization_endpoint` `https://mixpanel.com/oauth/authorize`, `token_endpoint` `https://mixpanel.com/oauth/token/`, `registration_endpoint` `https://mixpanel.com/oauth/mcp/register/` (RFC 7591), `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["none", "client_secret_basic", "client_secret_post"]`.

| Region option | MCP server | Authorization server |
|---|---|---|
| `us` (default) | `mcp.mixpanel.com`: 401 + RFC 9728 (HTTP 200) | `auth.mixpanel.com` (sign-in on `mixpanel.com`) |
| `eu` | `mcp-eu.mixpanel.com`: 401 + RFC 9728 (HTTP 200) | the same |
| `in` | `mcp-in.mixpanel.com`: 401 + RFC 9728 (HTTP 200) | the same |

`permissions.network` lists these five hosts. The `region` select fills `runtime.remote_mcp_url` only from its own options' `vars`. Each token is minted for the one server it was asked for (RFC 8707 `resource`), so a profile reaches only the region it was made for.

## Sign-in

`remote_mcp_oauth` with `registration` left at `auto`: the hub registers a public PKCE client through Mixpanel's dynamic registration. No client ID or secret is asked of the member. The hub keeps each profile's tokens (`oauth_token_set`).

## Access levels

Mixpanel's scopes are cut by product area, not by reading and writing (`experiments` and `feature_flags` cover both), so they can't narrow a grant to reading. Read-only is held by tool annotations:

- **Read-only** (`read_only_enforcement: "tool_annotations"`): the hub lists and calls only tools Mixpanel marks `readOnlyHint: true` and never `destructiveHint: true`; any other call is refused before it reaches Mixpanel. A tool Mixpanel leaves unmarked is treated as one that writes.
- **Standard**: every tool the member's Mixpanel role allows. The safety notes tell agents to say what will change and confirm before changing dashboards, reports, cohorts, annotations or alerts (`agent_hints.safety_notes`). Standard itself asks for no approval: by default nothing in Pill holds a call until the member says yes. A workspace or role whose Approvals is anything but "Accept everything" can ask before a call.
- No `admin` level. The server's own scopes are asked for at both levels.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Mixpanel itself. No program runs on any node, and nothing listens.
- **Data.** Queries and results go through Mixpanel's servers, as they would from Mixpanel's own apps. A `tips` entry and the first safety note say so.
- **Webhooks.** None: nothing public listens. No triggers yet (Triggers, below).
- **Telemetry.** None of Pill's. The hub only calls the hosts above.
- **Updates.** `no_auto_update: true`. There is nothing to update locally.

## Open-source alternatives considered

Mixpanel publishes no open-source MCP server or CLI of its own. Community servers call Mixpanel's query API with a service account secret, which can't be narrowed to reading and would sit in a profile. Mixpanel's hosted server, signed in per member, is the safer choice.

## Triggers

None yet. `Get-Report` is the current name (https://docs.mixpanel.com/docs/mcp). Not published: its arguments and its answer. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-check the three regions' RFC 9728 metadata and the authorization server when Mixpanel changes its MCP documentation, and confirm `readOnlyHint` annotations in a signed-in `tools/list`. If Mixpanel adds read-only scopes, Read-only can move to `read_only_enforcement: "both"`.
