# Audit: Canny (`dev.pill.canny`)

Audited 2026-12-18. The checks below are unauthenticated: no Canny account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Canny MCP Server, Canny's own hosted MCP server, registered as `io.canny/mcp` |
| Address | `https://api.canny.io/api/mcp/v1` (Streamable HTTP) |
| Publisher | Canny |
| Documentation | https://help.canny.io/en/articles/13063190-canny-mcp-server (HTTP 200); registry and marketplace files at https://github.com/Canny/canny-mcp (HTTP 200), whose `server.json` names the same address as its one `streamable-http` remote. That repository holds packaging only, not the server's source. |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Canny |
| Install | `remote_mcp`. Nothing is downloaded, so there is no version or checksum to pin. |

## Live checks (2026-12-18 UTC)

- `POST https://api.canny.io/api/mcp/v1` (an MCP `initialize`) with no token returns **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://api.canny.io/.well-known/oauth-protected-resource/api/mcp/v1"`. The metadata is on the server's own origin.
- **RFC 9728** `GET /.well-known/oauth-protected-resource/api/mcp/v1` returns **HTTP 200**: `resource` `https://api.canny.io/api/mcp/v1` (the server's address exactly), `authorization_servers` `["https://api.canny.io"]`.
- **RFC 8414** `GET /.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://api.canny.io`, `authorization_endpoint` `/api/mcp/oauth/authorize`, `token_endpoint` `/api/mcp/oauth/token`, `registration_endpoint` `/api/mcp/oauth/register` (RFC 7591), `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["client_secret_post", "none"]`, `client_id_metadata_document_supported` `true`. No scopes are advertised.
- `https://mcp.canny.io/mcp` answers **HTTP 404**: it is not an MCP address, and isn't used.

`permissions.network` lists `api.canny.io` only.

## Sign-in

`remote_mcp_oauth` with `registration` left at `auto`: the hub registers a public PKCE client through Canny's dynamic registration, as Canny's help article describes ("Your tool registers itself, then opens an OAuth window where you authorize Canny"). The hub keeps each profile's tokens (`oauth_token_set`). Canny's changelog has described the server as available on its paid plans; a workspace without it refuses the sign-in.

## Access levels

- **Read-only** (`read_only_enforcement: "tool_annotations"`): Canny advertises no scopes, so a grant can't be narrowed by asking for less. The hub lists and calls only tools Canny marks `readOnlyHint: true` and never `destructiveHint: true`, and refuses any other call before it reaches Canny. A tool Canny leaves unmarked is treated as one that writes.
- **Standard**: every tool the member's Canny role allows. Status changes, merges and comments can notify voters, so the safety notes tell agents to show each one and confirm it first (`agent_hints.safety_notes`). Standard itself asks for no approval: by default nothing in Pill holds a call until the member says yes. A workspace or role whose Approvals is anything but "Accept everything" can ask before a call.
- No `admin` level.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Canny itself. No program runs on any node, and nothing listens.
- **Data.** Whatever an agent reads or writes goes through Canny's servers. A `tips` entry and the first safety note say so.
- **Webhooks.** None: Canny's webhooks aren't used, and nothing public listens. What Pill polls is under Triggers.
- **Telemetry.** None of Pill's. The hub only calls `api.canny.io`.
- **Updates.** `no_auto_update: true`. There is nothing to update locally.

## Triggers

None yet. Canny names its tools and not their arguments or answers.

- **Looked at 2026-12-26, signed out:** its help article lists `list_ideas`, `list_insights` and `list_portal_comments`, and its repository (https://github.com/Canny/canny-mcp, `c0b52d3`) holds the address and no schema.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Open-source alternatives considered

Canny publishes no open-source MCP server or CLI. Community servers call Canny's REST API with the workspace's secret API key, which reaches every board with full write access and can't be narrowed. Rejected in favour of Canny's own server, which signs in per member.

## Re-audit

Re-check the RFC 9728/8414 metadata when Canny changes its MCP documentation or `server.json`, and confirm `readOnlyHint` annotations in a signed-in `tools/list`. If Canny adds read-only scopes, Read-only can move to `read_only_enforcement: "both"`.
