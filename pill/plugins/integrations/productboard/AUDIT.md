# Audit: Productboard (`dev.pill.productboard`)

Audited 2026-12-18. The checks below are unauthenticated: no Productboard account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Productboard MCP Server, Productboard's own hosted MCP server, listed as `com.productboard/productboard` in the official MCP Registry |
| Address | `https://mcp.productboard.com` (remote MCP over HTTP, at the origin itself, with no path) |
| Publisher | Productboard, Inc. |
| Documentation | https://developer.productboard.com/reference/mcp-server and https://developer.productboard.com/reference/oauth-public-client (both HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Productboard |
| Install | `remote_mcp`. Nothing is downloaded, so there is no version or checksum to pin. |

Productboard documents the server as generally available since 29 October 2026, included in every plan, with 24-hour access tokens and 180-day refresh tokens.

## Live checks (2026-12-18 UTC)

- `POST https://mcp.productboard.com` (an MCP `initialize`) with no token returns **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.productboard.com/.well-known/oauth-protected-resource"`.
- **RFC 9728** `GET /.well-known/oauth-protected-resource` returns **HTTP 200**: `resource` `https://mcp.productboard.com` (the server's address exactly, which is why the manifest's address has no trailing `/mcp`), `authorization_servers` `["https://mcp.productboard.com"]`, `bearer_methods_supported` `["header"]`.
- **RFC 8414** `GET /.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://mcp.productboard.com`, `authorization_endpoint` `/oauth2/authorize`, `token_endpoint` `/oauth2/token`, `registration_endpoint` `/oauth2/register` (RFC 7591), `code_challenge_methods_supported` `["S256"]`. Productboard's documentation says the authorization endpoint sends the browser on to `app.productboard.com` for sign-in and consent.
- `https://mcp.productboard.com/mcp` answers the same way; the origin is the documented address.
- `mcp.eu.productboard.com` and `mcp-eu.productboard.com` answer **HTTP 404** to MCP. Productboard's OAuth guide says `mcp.productboard.com` serves workspaces hosted in the US region, so there is no region choice; a `tips` entry says so.

`permissions.network` lists `mcp.productboard.com` and `app.productboard.com`.

## Sign-in

`remote_mcp_oauth` with `registration` left at `auto`: Productboard accepts only dynamic client registration with PKCE `S256` and public clients ("No API keys or client secrets"), which is what the hub does. Productboard ignores a requested `scope` and grants each token the scopes of the member's role, so no scopes are named. Every call runs as the signed-in member, limited by their role and the workspace's MCP settings; turning MCP off for the workspace takes effect within seconds.

## Access levels

- **Read-only** (`read_only_enforcement: "tool_annotations"`): Productboard assigns scopes itself, so Read-only can't be held by asking for fewer. Productboard's tool reference says `tools/list` carries read-only and destructive annotations; the hub lists and calls only tools marked `readOnlyHint: true` and never `destructiveHint: true`, and refuses any other call before it reaches Productboard.
- **Standard**: every tool the member's role allows. The safety notes tell agents to confirm before creating, editing, merging or deleting features and notes, and to confirm each deletion on its own (`agent_hints.safety_notes`). Standard itself asks for no approval: by default nothing in Pill holds a call until the member says yes. A workspace or role whose Approvals is anything but "Accept everything" can ask before a call.
- No `admin` level.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Productboard itself. No program runs on any node, and nothing listens.
- **Data.** Whatever an agent reads or writes goes through Productboard's servers. A `tips` entry and the first safety note say so.
- **Webhooks.** None, and nothing public listens. What Pill polls is under Triggers.
- **Telemetry.** None of Pill's. The hub only calls the hosts above.
- **Updates.** `no_auto_update: true`. There is nothing to update locally.

## Triggers

None yet. What `feedback_list_feedback` answers is not documented.

- **Looked at 2026-12-26, signed out:** Productboard's tool reference says it lists feedback newest first, and that "Tools define no output schemas". It gives no argument names and no example answer.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Open-source alternatives considered

Productboard publishes no open-source MCP server or CLI. Its documentation says other MCP Registry entries that mention Productboard are from third parties; they use REST API tokens that act with full workspace access. Rejected in favour of the official server, which signs in per member.

## Re-audit

Re-check the RFC 9728/8414 metadata when Productboard changes its MCP documentation, watch for an EU endpoint, and confirm the read-only annotations in a signed-in `tools/list`.
