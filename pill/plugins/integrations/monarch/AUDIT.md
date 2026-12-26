# Monarch: audit

Audited 2026-12-18. Every endpoint below was read live from a clean cloud sandbox, signed out.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://api.monarch.com/mcp` (Monarch's own hosted server) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to install; the hub calls the hosted server itself (`hub_direct`), `no_auto_update: true` |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE (S256), dynamic client registration |
| Levels | `read_only` and `standard`; Read-only held by OAuth scope (`read_only_enforcement: "oauth_scopes"`: `mcp:read` on Read-only, `mcp:read mcp:write` on Standard) |
| Category | `business_finance` / `accounting_finance` |

Monarch's help article "Monarch MCP Connector" and its announcement (`https://www.monarch.com/blog/monarch-mcp`, HTTP 200) give the server URL `https://api.monarch.com/mcp` and two permissions: read (accounts, transactions, budgets, investments, net worth history) and write (create and edit transactions, tags and rules). They say connections are read-only by default, and write is granted only when the client asks for it and the member approves. Monarch lists each connection under Settings, MCP Connector, as "Can view" or "Can view and make changes".

### Sign-in, verified live (2026-12-18)

An unauthenticated MCP `initialize` returns HTTP 401 with a `WWW-Authenticate: Bearer` challenge naming its metadata at `https://api.monarch.com/.well-known/oauth-protected-resource/mcp`.

- **Protected resource metadata (RFC 9728):** HTTP 200, `resource` `https://api.monarch.com/mcp`, `authorization_servers` `["https://api.monarch.com"]`, `scopes_supported` `["mcp:read", "mcp:write"]`.
- **Authorization server metadata (RFC 8414):** `https://api.monarch.com/.well-known/oauth-authorization-server`, HTTP 200, `issuer` `https://api.monarch.com` (matches exactly), authorization, token, registration and revocation endpoints under `https://api.monarch.com/oauth/`, `token_endpoint_auth_methods_supported` including `none`, `code_challenge_methods_supported` `["S256"]`.
- **Dynamic client registration (RFC 7591):** a public client with the loopback redirect `http://127.0.0.1:53682/` was accepted (HTTP 201, a `client_id` issued). The client was never used to sign in.

## Read-only held by Monarch's own scope

A Read-only profile asks only for `mcp:read`, which Monarch enforces on its side ("Can view"). Standard adds `mcp:write`. `oauth_scopes` holds the grant without depending on tool annotations. `safety_notes` tell agents to name every transaction, tag or rule a change touches and confirm first, since Monarch can't undo changes automatically.

## Privacy and safety

- **No telemetry, no webhooks.** Nothing is installed or run locally, Pill registers no inbound endpoint, and no event is pushed to Pill: every call is a request the hub makes to the server above.
- **Network.** `permissions.network` lists only the hosts the server and its sign-in use: `api.monarch.com`.
- **Updates.** The server is hosted and changes on the vendor's schedule. Its tool list is read live at every connection; Pill pins no version.

## Triggers

None yet. Monarch describes what the connector may read and names no tool (https://www.monarch.com/blog/monarch-mcp). Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Known gaps

- The signed-in `tools/list` has not been read yet; that needs a Monarch account (Core or Plus). `quick_examples` sends agents to the live tool list rather than naming tools.
