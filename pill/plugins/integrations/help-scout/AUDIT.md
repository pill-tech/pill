# Audit: Help Scout (`dev.pill.help-scout`)

Audited 2026-12-18 against Help Scout's hosted MCP server and its documentation. Every check below ran without signing in to any Help Scout account.

| | |
|---|---|
| Server | Help Scout's own hosted MCP server, Streamable HTTP |
| Address | `https://mcp.helpscout.net/mcp` |
| Publisher | Help Scout |
| Documentation | https://docs.helpscout.com/article/1779-connect-your-ai-agent-with-help-scout-to-search-conversations-and-pull-reports (the manifest's `setup_url`) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Help Scout |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |
| Category | `business_finance` / `marketing_web_customers` |

## Why the hosted server

Help Scout's hosted server is its official way for AI clients in, generally available since 28 July 2026, and signs each teammate in with their own permissions. The open-source alternatives sign in with one shared app's ID and secret instead of each member's own account.

## Live checks (2026-12-18 UTC)

- `POST https://mcp.helpscout.net/mcp` (MCP `initialize`, no token): **HTTP 401**, `WWW-Authenticate: Bearer error="invalid_token", error_description="No authorization provided", scope="helpscout", resource_metadata="https://mcp.helpscout.net/.well-known/oauth-protected-resource"`.
- **RFC 9728** `GET /.well-known/oauth-protected-resource`: **HTTP 200**, `resource` `https://mcp.helpscout.net/mcp` (the server's address exactly), `authorization_servers` `["https://mcp.helpscout.net"]`, `scopes_supported` `["helpscout"]`, `bearer_methods_supported` `["header"]`.
- **RFC 8414** `GET /.well-known/oauth-authorization-server`: **HTTP 200**, `issuer` `https://mcp.helpscout.net` (exactly), `authorization_endpoint` `/oauth/authorize`, `token_endpoint` `/oauth/token`, **`registration_endpoint` `/oauth/register`** (RFC 7591), `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["none", "client_secret_post"]`, revocation endpoint.
- **Registration** (`POST /oauth/register`, a public client with `token_endpoint_auth_method: none`): **HTTP 201** with a client id and no secret, both for a loopback redirect (`http://127.0.0.1:51180/`) and for a hub's own `https://` callback. The authorization endpoint called with each, PKCE `S256`, the `resource` and `helpscout` answers **HTTP 302** to Help Scout's consent page (`/oauth/consent`), with no error.

`permissions.network` lists `mcp.helpscout.net` alone: the server, its metadata, registration and token endpoints share that host. Help Scout's sign-in page opens in the member's browser.

## Sign-in

- `remote_mcp_oauth`, registration left at `auto` (RFC 7591, a public client), PKCE `S256`, the RFC 8707 `resource` `https://mcp.helpscout.net/mcp`. Scopes are left to the server (`helpscout`). Profiles are `oauth_token_set`.
- **Docs API key.** Help article tools need a Docs API key, which the member pastes into Help Scout's own authorization page. Pill never sees or keeps it.
- **Who can connect.** Help Scout documents that a member needs their own non-Light user with API access on the Standard, Plus or Pro plan; report tools return data on Plus and Pro only.

## Tools and access levels

Help Scout documents its tools by area rather than by name: conversations (with threads, tags, custom fields and attachment details), customers and organizations, inboxes, folders and saved replies, users and teams, active workflows, reports, and Docs articles, sites and collections.

- **Read-only by design.** Help Scout documents that new connections are read-only: an agent can't reply to customers, add notes, change tags or edit Docs articles. A few accounts from its beta kept write tools.
- **Levels.** `capability_tiers` is `read_only` alone. Pill lists and calls only tools annotated `readOnlyHint: true` and never `destructiveHint: true` (`read_only_enforcement` left at `tool_annotations`), so an account that kept beta write tools still gets reads alone.
- **Replies.** The safety notes make customer replies draft-only: an agent writes the reply in the conversation for the member to send from Help Scout.
- **Customer data.** Help Scout's guide warns that whatever a customer wrote, credentials included, reaches the agent as written. A safety note asks agents to quote only what the task needs and to keep customer data out of the wiki, the board and Memory.

## Checks

- **No webhooks.** No listener, `permissions.public_webhook` absent.
- **Data leaves the workspace.** Every call goes to Help Scout; the first safety note and the tier badge say so.

## Triggers

None yet. Help Scout names areas (conversations, customers, inboxes) and no tool (https://docs.helpscout.com/article/1779-connect-your-ai-agent-with-help-scout-to-search-conversations-and-pull). The names found elsewhere belong to other people's servers. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-check the server's metadata and Help Scout's MCP guide when Help Scout changes them. When Help Scout opens write tools to every account, add a Standard level with draft-only reply notes. Confirm the tool annotations on a signed-in account whenever Help Scout adds tools.
