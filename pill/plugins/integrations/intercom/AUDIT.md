# Audit: Intercom (`dev.pill.intercom`)

Audited 2026-12-18 against Intercom's hosted MCP server and its developer documentation. Every check below ran without signing in to any Intercom workspace.

| | |
|---|---|
| Server | Intercom's own hosted MCP server, Streamable HTTP |
| Addresses | `https://mcp.intercom.com/mcp` (US-hosted workspaces), `https://mcp.eu.intercom.com/mcp` (EU-hosted workspaces), picked per profile |
| Publisher | Intercom, Inc. |
| Documentation | https://developers.intercom.com/docs/guides/mcp (the manifest's `setup_url`) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Intercom |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |
| Category | `business_finance` / `marketing_web_customers` |

## Why the hosted server

Intercom publishes no open-source MCP server or CLI of its own that covers conversations, contacts and help articles; its hosted server is the maintained, documented way in, and it signs each teammate in with their own Intercom permissions.

## Live checks (2026-12-18 UTC)

Run the same way against both regional addresses; the EU answers are the US ones with `mcp.eu.intercom.com` in place of `mcp.intercom.com`.

- `POST /mcp` (MCP `initialize`, no token): **HTTP 401**, `WWW-Authenticate: Bearer realm="OAuth", error="invalid_token", resource_metadata="https://mcp.intercom.com/.well-known/oauth-protected-resource/mcp", scope="mcp operator"`.
- **RFC 9728** `GET /.well-known/oauth-protected-resource/mcp`: **HTTP 200**, `resource` `https://mcp.intercom.com/mcp` (the server's address exactly), `authorization_servers` `["https://mcp.intercom.com"]`, `scopes_supported` `["mcp", "operator"]`, `bearer_methods_supported` `["header"]`.
- **RFC 8414** `GET /.well-known/oauth-authorization-server`: **HTTP 200**, `issuer` `https://mcp.intercom.com` (the one named, exactly), `authorization_endpoint` `/authorize`, `token_endpoint` `/token`, **`registration_endpoint` `/register`** (RFC 7591), `code_challenge_methods_supported` `["S256"]`, `response_types_supported` `["code"]`, `token_endpoint_auth_methods_supported` `["client_secret_basic", "client_secret_post", "none"]`, revocation at `/token`.
- **Registration** (`POST /register`, a public client with `token_endpoint_auth_method: none`), both regions:
  - redirect `http://127.0.0.1:51180/`: **HTTP 201**, a client id and no secret; the authorization endpoint called with it, PKCE `S256` and the `resource` answers **HTTP 200** with Intercom's consent page.
  - redirect `http://127.0.0.1:51127/callback`, the exact address the manifest pins (re-run 2026-12-18 23:21 UTC): **HTTP 201** in both regions, `redirect_uris` `["http://127.0.0.1:51127/callback"]` as sent, `token_endpoint_auth_method` `none`, no secret. The authorization endpoint called with that client, PKCE `S256`, `scope` `mcp operator` and the region's `resource` answers **HTTP 200** with the consent page, which names `http://127.0.0.1:51127/callback` as the address it returns to.
  - redirect `https://hub.example.com/oauth/remote-mcp/callback`: **HTTP 400** `invalid_redirect_uri`, "Redirect URI … is not in the allowlist, reach out to Intercom Customer Support if you believe we should support it". Intercom documents that `localhost` and `127.0.0.1` callbacks are allowed on any port and every other callback needs its approval.
- **Regions.** `mcp.au.intercom.com` does not resolve: Intercom documents that Australia-hosted workspaces are not supported yet. The setup steps say so.

`permissions.network` lists `mcp.intercom.com` and `mcp.eu.intercom.com`: each region's server, metadata, registration, authorize and token endpoints are all on that one host. Intercom's own sign-in page opens in the member's browser.

## Sign-in

- `remote_mcp_oauth` with dynamic client registration (`registration: "dcr"`), PKCE `S256` and the RFC 8707 `resource` of the region picked. Profiles are `oauth_token_set`, one region each.
- **Pinned loopback redirect.** `redirect_uri` is `http://127.0.0.1:51127/callback`, so the browser comes back to an address that never loads and the member pastes it into Pill. A hub reached over `https://` would otherwise register its own callback, which Intercom's allowlist refuses; a loopback address is accepted for every member, wherever their hub runs.
- **Scopes.** Left to the server: its challenge names `mcp operator`. Intercom's consent page lists what the connection may do: view conversations and add internal notes, view contacts and companies, view, create and update articles, view Fin audiences and use Fin Operator.
- **Two screens.** Intercom first shows its own consent page naming the client and the address it returns to, then Intercom's sign-in. The setup steps say to approve both.

## Tools and access levels

Intercom documents 19 tools, plus five Fin Operator tools for OAuth connections:

| | Tools |
|---|---|
| Read | `search`, `fetch`, `search_conversations`, `get_conversation`, `search_contacts`, `get_contact`, `list_companies`, `get_company`, `list_articles`, `search_articles`, `get_article`, `list_audiences`, `list_admins`, `list_teams`, `get_proposal_details`, `get_operator_response` |
| Change the workspace | `add_internal_note`, `update_conversation` (close, snooze, reopen, assign), `create_article`, `update_article`, `send_operator_message` (spends Operator credits), `apply_proposals`, `reject_proposals` |
| Sends to Intercom | `submit_mcp_feedback` (feedback to Intercom about the server; writes nothing to the workspace) |

- **No customer replies.** No tool sends a customer-visible reply: Intercom documents that `add_internal_note` "cannot send customer-visible replies" and that `update_conversation` sends nothing to the customer. Replies are drafted in the conversation for the member to send from Intercom, as the safety notes say.
- **Levels.** `capability_tiers` is `read_only` and `standard`.
- **Read-only** is held by tool annotations (`read_only_enforcement` left at `tool_annotations`): Pill lists and calls only tools annotated `readOnlyHint: true` and never `destructiveHint: true`. Intercom grants the same permissions to every connection, so scopes can't narrow it.
- **Standard** adds notes, conversation changes, articles and Operator. The safety notes ask for confirmation before each, and before anything that spends Operator credits or applies Operator's proposals to the live configuration.

## Checks

- **No webhooks.** No listener, `permissions.public_webhook` absent.
- **Data leaves the workspace.** Every call goes to Intercom; the first safety note and the tier badge say so. Requests to the EU address are processed in the EU, per Intercom's documentation.
- **No telemetry from Pill.** Pill sends nothing beyond the calls an agent makes. `submit_mcp_feedback` is offered only when the member asks, without customer data.

## Triggers

Read from Intercom's own MCP guide (https://developers.intercom.com/docs/guides/mcp) and its REST reference (`POST /conversations/search`), 2026-12-26. Not yet run against a live account.

| Trigger | Call | Every | Reads |
|---|---|---|---|
| `conversations.updated` | `search_conversations` `{per_page: 50}` | 60 s | `conversations`, by `id` and `updated_at` |

- **What is proven how.** The guide gives the tool, `per_page` (150 at most) and `conversations`; it lists filters, and no required parameter. `id`, `updated_at`, the fields filtered on and newest first are from REST.
- **Two descriptions of one tool.** Intercom's plugin repository describes a required `query` object where the guide shows plain arguments. The guide is the newer. If the server wants `query`, the poll fails and says so.
- **No `state` argument, on purpose.** Asked for open ones alone, a page fills up with an older conversation each time one is closed, and it would pass for an update. Without it a closed one stays, so a routine filters on `state`.
- **Not replies alone.** `updated_at` moves for notes and assignments too. Following one conversation's replies (`get_conversation`) waits: where its parts sit in the tool's answer is not published.
- The hub calls it only if the signed-in `tools/list` marks it `readOnlyHint: true`.

## Re-audit

Re-check both regional servers' metadata and Intercom's MCP guide when Intercom changes them, and add Australia when Intercom serves it. Confirm the tool annotations on a signed-in workspace whenever Intercom adds tools.
