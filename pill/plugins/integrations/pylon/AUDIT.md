# Audit: Pylon (`dev.pill.pylon`)

Audited 2026-12-18 against Pylon's hosted MCP server and its documentation. Every check below ran without signing in to any Pylon workspace.

| | |
|---|---|
| Server | Pylon's own hosted MCP server, Streamable HTTP (stateless) |
| Addresses | `https://mcp.usepylon.com/` (US workspaces), `https://mcp.eu.usepylon.com/` (EU workspaces), picked per profile |
| Publisher | Pylon Labs, Inc. |
| Documentation | https://docs.usepylon.com/pylon-docs/integrations/pylon-mcp (the manifest's `setup_url`) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Pylon |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |
| Category | `business_finance` / `marketing_web_customers` |

## Why the hosted server

Pylon's hosted server is its documented way for AI clients in, acting with the signed-in member's own role and permissions. Pylon ships no open-source MCP server or CLI of its own.

## Live checks (2026-12-18 UTC)

Run the same way against both regional addresses; the EU answers are the US ones with `eu.` added to each host.

- `POST https://mcp.usepylon.com/` (MCP `initialize`, no token): **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.usepylon.com/.well-known/oauth-protected-resource"`. `POST /mcp` answers **404**: the server is at the root, as Pylon documents.
- **RFC 9728** `GET /.well-known/oauth-protected-resource`: **HTTP 200**, `resource` `https://mcp.usepylon.com` (the server's address: an empty path reads as `/`), `authorization_servers` `["https://o.auth.usepylon.com"]`, `bearer_methods_supported` `["header"]`, no `scopes_supported`.
- **RFC 8414** `GET https://o.auth.usepylon.com/.well-known/oauth-authorization-server`: **HTTP 200**, `issuer` `https://o.auth.usepylon.com` (exactly), `authorization_endpoint` `/oauth2/authorize`, `token_endpoint` `/oauth2/token`, **`registration_endpoint` `/oauth2/register`** (RFC 7591), `client_id_metadata_document_supported: true`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["none", "client_secret_post", "client_secret_basic", "private_key_jwt"]`, `scopes_supported` `["email", "offline_access", "openid", "profile"]`, `authorization_response_iss_parameter_supported: true`, revocation endpoint.
- **Registration** (`POST /oauth2/register`, a public client with `token_endpoint_auth_method: none`), both regions: **HTTP 201** with a client id and no secret, both for a loopback redirect (`http://127.0.0.1:51180/`) and for a hub's own `https://` callback. The authorization endpoint called with each, PKCE `S256`, the `resource` and `openid offline_access` answers **HTTP 302** to Pylon's sign-in page (`app.usepylon.com/signin`, `app.eu.usepylon.com/signin` for Europe), with no error.

`permissions.network` lists each region's server (`mcp.usepylon.com`, `mcp.eu.usepylon.com`) and authorization server (`o.auth.usepylon.com`, `o.auth.eu.usepylon.com`). Pylon's sign-in page opens in the member's browser.

## Sign-in

- `remote_mcp_oauth`, registration left at `auto` (RFC 7591, a public client: Pill publishes no Client ID Metadata Document), PKCE `S256`, the RFC 8707 `resource` of the region picked. Profiles are `oauth_token_set`, one region each.
- **Scopes.** Written out as `openid offline_access`. The server's challenge and metadata name no scopes, so without them the sign-in would ask for none and get no refresh token; `offline_access` keeps the sign-in alive between sessions.
- **Who can connect.** Pylon documents that the member's role needs **MCP Access**, which its Member and Admin roles include, and that each tool also needs the permission for its operation.
- **API tokens.** Pylon also takes an API token as a bearer header. Pill uses the OAuth sign-in alone, so each profile acts as the member who signed in.

## Tools and access levels

Pylon documents each tool as Read or Write, across issues, accounts, account notes, contacts, the knowledge base, tasks and projects, triggers and more; which are offered depends on the workspace's plan, settings and the member's permissions.

- **Customer replies.** `send_issue_reply` sends straight to the customer on the issue's channel and can't be unsent; `create_issue` with a customer destination sends its first message too. Pylon's own documentation tells AI tools to show the exact message and get approval first. The safety notes make replies draft-only: an agent writes the reply in the conversation and calls a send only after the member approves that exact text.
- **Writes apply at once.** Pylon documents that writes take effect immediately; `update_issues` changes up to 100 issues in one call. The safety notes ask for confirmation first, and for explicit approval before deleting, merging, redacting or marking spam.
- **Levels.** `capability_tiers` is `read_only` and `standard`.
- **Read-only** is held by tool annotations (`read_only_enforcement` left at `tool_annotations`): Pill lists and calls only tools annotated `readOnlyHint: true` and never `destructiveHint: true`. Pylon's scopes are identity scopes and grant the same access at every level, so scopes can't narrow it.
- **Standard** follows the member's Pylon role, with the confirmations above.

## Checks

- **No webhooks.** No listener, `permissions.public_webhook` absent. Pylon's trigger tools change the workspace's own automations and are confirmed like any other write.
- **Data leaves the workspace.** Every call goes to Pylon; the first safety note and the tier badge say so.

## Triggers

None yet. `search_issues` and `get_issue_messages` are documented (https://docs.usepylon.com/pylon-docs/integrations/pylon-mcp). Not published: the sort, the page size and the argument that names an issue; Pylon leaves them to `tools/list`. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-check both regional servers' metadata and Pylon's MCP page when Pylon changes them. Confirm the tool annotations on a signed-in workspace whenever Pylon adds tools.
