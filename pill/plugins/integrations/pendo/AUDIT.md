# Audit: Pendo (`dev.pill.pendo`)

Audited 2026-12-18. The checks below are unauthenticated: no Pendo account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Pendo MCP server, Pendo's own hosted MCP server |
| Address | `https://{region.host}/mcp/v0/shttp` (Streamable HTTP), one host per Pendo region |
| Publisher | Pendo.io, Inc. |
| Documentation | https://support.pendo.io/hc/en-us/articles/41102236924955-Connect-to-the-Pendo-MCP-server and https://support.pendo.io/hc/en-us/articles/51020341547419-Overview-of-the-Pendo-MCP-server (both HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Pendo |
| Install | `remote_mcp`. Nothing is downloaded, so there is no version or checksum to pin. |

Pendo's `/mcp/visitor/shttp` addresses are for service-account agents (the client credentials grant in its Agent Toolkit) and aren't used: Pill signs each member in.

## Live checks (2026-12-18 UTC)

For each of the five regions Pendo documents:

- `POST /mcp/v0/shttp` (an MCP `initialize`) with no token returns **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://<host>/.well-known/oauth-protected-resource/mcp/v0/shttp", error="invalid_token"`. The metadata is on the server's own origin.
- **RFC 9728** returns **HTTP 200**: `resource` the server's address exactly, `authorization_servers` the same host, `scopes_supported` `["mcp:tools", "mcp:resources"]`, `bearer_methods_supported` `["header"]`.
- **RFC 8414** `GET /.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` the host itself, `authorization_endpoint` `/oauth/authorize`, `token_endpoint` `/oauth/v1/token`, `registration_endpoint` `/oauth/v1/register` (RFC 7591), `revocation_endpoint` `/oauth/v1/revoke`, `code_challenge_methods_supported` `["S256"]`, `client_id_metadata_document_supported` `true`.

| Region option | Host: MCP server and its own sign-in |
|---|---|
| `us` (default) | `app.pendo.io`: 401 + RFC 9728/8414 (HTTP 200) |
| `us1` | `us1.app.pendo.io`: 401 + RFC 9728/8414 (HTTP 200) |
| `eu` | `app.eu.pendo.io`: 401 + RFC 9728/8414 (HTTP 200) |
| `jpn` | `app.jpn.pendo.io`: 401 + RFC 9728/8414 (HTTP 200) |
| `au` | `app.au.pendo.io`: 401 + RFC 9728/8414 (HTTP 200) |

`permissions.network` lists these five hosts. The `region` select fills `runtime.remote_mcp_url` only from its own options' `vars`. Every region signs in on its own host, so Pendo's regional isolation holds: a profile reaches one region, and a `tips` entry says so.

## Sign-in

`remote_mcp_oauth` with `registration` left at `auto`: the hub registers a public PKCE client through Pendo's dynamic registration and asks for the server's own scopes. A Pendo subscription admin must first turn on the MCP server under Settings, Subscription settings, AI access; Pendo may also ask an organization admin to approve the client's redirect under OAuth approvals. Within a region, one sign-in reaches every subscription the member belongs to, so the agent names the subscription ID in its queries (a safety note says so). The hub keeps each profile's tokens (`oauth_token_set`).

## Access levels

Pendo's two scopes (`mcp:tools`, `mcp:resources`) don't separate reading from writing, and an admin turns tool categories on one by one. Read-only is held by the hub:

- **Read-only** (`read_only_enforcement: "tool_annotations"`): the hub lists and calls only tools Pendo marks `readOnlyHint: true` and never `destructiveHint: true`, and refuses any other call before it reaches Pendo. A tool Pendo leaves unmarked is treated as one that writes.
- **Standard**: every tool category the admin turned on, within the member's Pendo role.
- No `admin` level.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Pendo itself. No program runs on any node, and nothing listens.
- **Data.** Queries and results go through Pendo's servers in the region picked. A `tips` entry and the first safety note say so.
- **Webhooks.** None: Pendo's webhooks aren't used, and nothing public listens. No triggers yet (Triggers, below).
- **Telemetry.** None of Pill's. Pill doesn't install Pendo's analytics snippet or call its tracking endpoints; the hub only calls the MCP and sign-in addresses above.
- **Updates.** `no_auto_update: true`. There is nothing to update locally.

## Open-source alternatives considered

Pendo publishes no open-source MCP server. Community servers use Pendo's integration key, which reaches a whole subscription and can't be narrowed to reading. Rejected in favour of Pendo's own server, which signs in per member.

## Triggers

None yet. `getFeedbackItems` and `surveyResponses` are listed (https://support.pendo.io/hc/en-us/articles/42476316360731-Pendo-MCP-tools-for-AI-agents). Not published: their arguments, order and answers. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-check each region's RFC 9728/8414 metadata when Pendo changes its MCP documentation or adds a region, and confirm `readOnlyHint` annotations in a signed-in `tools/list`.
