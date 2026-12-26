# Audit: Front (`dev.pill.front`)

Audited 2026-12-18 against Front's hosted MCP server and its developer documentation. Every check below ran without signing in to any Front company.

| | |
|---|---|
| Server | Front's own hosted MCP server, Streamable HTTP, MCP version 2025-11-25 |
| Address | `https://mcp.frontapp.com/mcp` |
| Publisher | FrontApp, Inc. |
| Documentation | https://dev.frontapp.com/docs/mcp-server (the manifest's `setup_url`) and https://help.front.com/en/articles/4883136 |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Front |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |
| Category | `business_finance` / `marketing_web_customers` |

## Why the hosted server

Front's hosted server is its documented way for AI assistants in, acting as each signed-in teammate with their own Front role. Front ships no open-source MCP server or CLI of its own.

## Live checks (2026-12-18 UTC)

- `POST https://mcp.frontapp.com/mcp` (MCP `initialize`, no token): **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.frontapp.com/.well-known/oauth-protected-resource", scope="feature:mcp"`.
- **RFC 9728** `GET /.well-known/oauth-protected-resource` (the origin's root document, the one the challenge names): **HTTP 200**, `resource` **`https://mcp.frontapp.com`**, the server's origin rather than its address; `authorization_servers` `["https://app.frontapp.com"]`; `scopes_supported` `["feature:mcp"]`; `bearer_methods_supported` `["header"]`. Pill takes an origin `resource` only from exactly this root document of the server's own origin, and then names `https://mcp.frontapp.com/` as the RFC 8707 `resource` on every authorize, token and refresh request.
- **RFC 8414** `GET https://app.frontapp.com/.well-known/oauth-authorization-server`: **HTTP 200**, `issuer` `https://app.frontapp.com` (exactly), `authorization_endpoint` `/oauth/authorize`, `token_endpoint` `/oauth/token`, revocation endpoint, `code_challenge_methods_supported` `["S256"]`, `response_types_supported` `["code"]`, `authorization_response_iss_parameter_supported: true`, `token_endpoint_auth_methods_supported` **`["client_secret_post", "client_secret_basic"]`**.
- `POST https://mcp.frontapp.com/` answers **404** (`No such route: POST /`): the server is at `/mcp` alone, as Front documents.
- **No `registration_endpoint`** and no Client ID Metadata Document support. Front's guide says the same: it does not support dynamic client registration, and a client must send an OAuth client ID and secret.

`permissions.network` lists `mcp.frontapp.com` (the server and its metadata) and `app.frontapp.com` (metadata, token and revocation). Front's sign-in page opens in the member's browser.

## Sign-in: the company's own developer app

- `registration: "byo_client"` with `client_id` `{client_id}` and `client_secret` `{client_secret}`: a Front company admin creates a developer app (Settings, Company, Developers), adds the **Front MCP** feature, and picks its resource permissions. Every teammate then signs in with their own Front account through that app. The secret is kept as a secret, never written in the manifest.
- **Why not a Pill app.** Pill is self-hosted: a shared Pill app would need a client secret Pill operates and a relay every hub signs in through. The company's own app keeps the sign-in between each hub and Front.
- **Redirect.** `redirect_uri` is `http://localhost:51134/callback`. Front's guide gives `http://localhost/callback` for command-line clients and says it connects on any local port (read again 2026-12-24), so an app registered with that address before keeps working. The host stays `localhost`: the guide says nothing of `127.0.0.1`. A port of its own, not 80, is one a program may listen on without administrator rights. Where nothing listens, the member pastes the address the browser lands on back into Pill.
- **Token method.** Left out, so it is agreed with the server: `client_secret_basic`, which Front takes. PKCE `S256` is used as well.
- **Scopes.** Left to the server: the challenge names `feature:mcp`, which Front's guide says to request or leave blank. What the app may do is set by its resource permissions in Front (`read`, `write`, `send`), and each teammate is further limited by their own role.

## Tools and access levels

Front documents these tools. It marks every write that changes something people see with `destructiveHint: true`.

| | Tools |
|---|---|
| Read | `search_conversations`, `read_conversation`, `read_message`, `get_attachment`, `search_message_templates`, `search_signatures`, `search_objects`, `list_tags`, `search_contacts`, `read_contact`, `search_accounts`, `read_account`, `get_my_identity`, `list_inboxes`, `list_channels`, `list_teammates`, `list_teams`, `list_statuses`, `list_drafts` |
| Write | `create_draft` (never sends), `update_draft`, `delete_draft`, `update_conversation_status` (destructive), `assign_conversation`, `move_conversation`, `add_comment`, `react_to_comment`, `create_task`, `update_task`, `tag_conversation` |
| Send | `send_message` (destructive): sends a draft made with `create_draft` |

- **Drafts, not sends.** The safety notes make customer replies draft-only: an agent uses `create_draft` and calls `send_message` only when the member approves sending that exact draft. Front keeps send as its own resource permission, so a company can leave it off the app entirely.
- **Levels.** `capability_tiers` is `read_only` and `standard`.
- **Read-only** is held by tool annotations (`read_only_enforcement` left at `tool_annotations`): Pill lists and calls only tools annotated `readOnlyHint: true` and never `destructiveHint: true`. The setup steps and tips also ask for an app with only the `read` permission for a Read-only profile, so Front itself refuses any change.
- **Standard** adds drafts, comments, tags, assignment, status and tasks, each confirmed first per the safety notes, and sending where the app has `send` and the member approves.
- **Human-directed use.** Front's guide says the server is for human-directed assistants and points autonomous agents to its separate AI agents setup. A safety note says so.
- **Rate limits.** Front meters tool calls per minute by plan (Starter 100, Professional 200, Enterprise 300), shared across a company's unpublished apps, and answers a limit as a tool result with how long to wait. A safety note asks agents to wait that long.

## Checks

- **No webhooks.** No listener, `permissions.public_webhook` absent. Front's webhook app feature is not used.
- **Data leaves the workspace.** Every call goes to Front; the first safety note and the tier badge say so.
- **Permission changes.** Front applies new resource permissions only after the member disconnects and signs in again; a tip says so.

## Triggers

None yet. `search_conversations` and `read_conversation` are documented with their arguments (https://dev.frontapp.com/docs/mcp-server). Not published: where the rows are in the answer, their fields, their order, or that it is JSON. Front also means this server for work a person directs (Tools and access levels, above): a trigger here should be for live subscriptions alone, not a routine around the clock. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-check the server's metadata and Front's MCP guide when Front changes them, and switch to a shared sign-in if Front adds dynamic registration or Client ID Metadata Documents. Confirm the tool annotations on a signed-in company whenever Front adds tools.
