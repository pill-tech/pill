# incident.io: audit

| | |
|---|---|
| Tier | `official_remote_mcp`, closed-source hosted server, badged as such |
| Server | `https://mcp.incident.io/mcp` (incident.io's own hosted MCP) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | none: the hub calls the hosted server directly (`hub_direct`) |
| Sign-in | `remote_mcp_oauth`, the client registered automatically, tokens kept by the hub per profile |
| Audited | 2026-12-18, against incident.io's remote MCP documentation (https://docs.incident.io/ai/remote-mcp) and live discovery |

## Why a hosted MCP

incident.io's hosted server is its supported way for agents to reach incidents, alerts, on-call schedules, follow-ups, the catalog and status page drafts. Its earlier open-source Go bridge is superseded by it, and incident.io ships no CLI.

## Live checks (2026-12-18 UTC, unauthenticated)

- `POST /mcp` (`initialize`) with no token returns **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.incident.io/mcp/.well-known/oauth-protected-resource"`, on the server's own origin.
- That document, and the RFC 9728 path form `https://mcp.incident.io/.well-known/oauth-protected-resource/mcp`, both return **HTTP 200** with `resource` exactly `https://mcp.incident.io/mcp` and `authorization_servers` `["https://mcp.incident.io/mcp"]`.
- RFC 8414 metadata at `https://mcp.incident.io/.well-known/oauth-authorization-server/mcp` returns **HTTP 200**: `issuer` exactly `https://mcp.incident.io/mcp`, `authorization_endpoint` `https://app.incident.io/auth/plugin/authorize`, `token_endpoint` `https://app.incident.io/auth/plugin/token`, `registration_endpoint` `https://mcp.incident.io/mcp/oauth/register`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["none"]` (a public PKCE client), and Client ID Metadata Documents supported.
- No scopes are advertised, and the documentation says to ask for none.

`permissions.network` lists `mcp.incident.io` and `app.incident.io`, the only hosts the sign-in and the server use.

## Levels

incident.io has no OAuth scopes: its approval screen sets each connection to **Read only** or **Read and write**, and a read-only connection is refused any change by incident.io itself ("This connection is read-only, so it can't create actions"). Its `identity_show` tool reports `access_level` `read_only` or `read_write`. A read-only connection still lists every tool, so Pill also holds a Read-only grant to the tools the server marks `readOnlyHint: true` and not destructive (`read_only_enforcement: "tool_annotations"`). The setup steps ask the member to pick Read only on the approval screen for a Read-only profile.

## Setup notes

- An incident.io admin turns the MCP server on (Settings, then MCP server) and, for a client incident.io does not already trust, adds its redirect host to the allowed redirect domains (up to five). Pill registers and signs in with the loopback address `http://127.0.0.1:51133/callback` whichever address the hub is reached at, so the admin adds `127.0.0.1`. Nothing listens there: the member pastes the address the browser lands on into Pill, which reads the code from it and checks its `state`.
- A connection acts as the person who approved it and lasts 28 days, after which incident.io asks for a new approval.

## Data and network

Every call goes to incident.io's servers. `agent_hints.safety_notes` say so, and the tier badge marks it closed source. A remote MCP runs nothing on a machine, and it has no triggers yet.

## Triggers

None yet. The tools and their arguments are known: `incident_list` (`status_category`, `severity`, `team`, `page_size` up to 50) and `alert_list` (`status`, `alert_source`, `page_size` up to 50), both newest first, from incident.io's documentation, its own skills ([`incident-io/skills`](https://github.com/incident-io/skills)) and the tools' descriptions as a directory copies them (read 2026-12-26). The answer is not: `has_more`, `next_cursor` and what each row says are described, but not the name its list is under, nor whether `status` is a word or an object with a category. A trigger needs both.

To add them, with a signed-in account: call `incident_list` `{page_size: 1}` and `alert_list` `{page_size: 1}` once each and write their answers' shape here.

## Re-audit

Re-check the server address and discovery documents when incident.io changes its MCP documentation. To be checked with a signed-in account: which tools carry `readOnlyHint: true` (Pill's Read-only offers only those), and that a Read only approval makes `identity_show` say `read_only`.
