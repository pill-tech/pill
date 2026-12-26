# Audit: monday.com (`dev.pill.monday-com`)

Audited 2026-12-23 against monday.com's hosted MCP server, its developer documentation and its public tool source. Every check ran signed out of monday.com.

| | |
|---|---|
| Server | monday.com's own hosted MCP server, Streamable HTTP |
| Address | `https://mcp.monday.com/mcp`. The older `/sse` address is deprecated and not used |
| Documentation | https://support.monday.com/hc/en-us/articles/28515034903314-Get-started-with-monday-MCP (the manifest's `setup_url`), https://developer.monday.com/api-reference/docs/integrate-with-monday-mcp, https://developer.monday.com/api-reference/docs/mcp-dynamic-connectors |
| Tier | `official_remote_mcp` |
| License | `LicenseRef-Proprietary-Remote-MCP`: the hosted service is closed source, run by monday.com |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |
| Category | `projects_tasks` |

## Live checks (2026-12-23 UTC)

- `POST /mcp` (`initialize`, no token): **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.monday.com/.well-known/oauth-protected-resource/mcp"`.
- **RFC 9728** at that address: **HTTP 200**, `resource` `https://mcp.monday.com/mcp` (the server's address exactly), `authorization_servers` `["https://auth.monday.com/mcp"]`. It lists no scopes.
- **RFC 8414** `https://auth.monday.com/.well-known/oauth-authorization-server/mcp`: **HTTP 200**, `issuer` `https://auth.monday.com/mcp`, `authorization_endpoint` `/oauth2/authorize`, token, register and revoke endpoints under `/oauth_ms/oauth`, `code_challenge_methods_supported` `["S256"]`, grants including `refresh_token`.
- **Registration** (RFC 7591): **HTTP 201**, both for a loopback redirect and for an `https://` one. The client comes back with `token_endpoint_auth_method` `client_secret_post` and a secret, which the hub keeps with the profile's tokens.
- **Scopes are not narrowed.** A registration that asked for read scopes alone came back with all 71 of monday.com's scopes.

## Sign-in

`remote_mcp_oauth` with `registration: "dcr"`, PKCE `S256`, no pinned redirect and no `scopes`: asking for fewer would promise a limit monday.com does not apply.

- **Admin approval.** monday.com treats a client that registers itself as a dynamic connector. Unless the member is an account admin, or an admin has approved it, the sign-in page asks to request approval. Approval covers the exact return address, so a hub whose address changes needs approval again. A return address on the member's own computer is also subject to the account's "Allow locally hosted connectors" setting.
- **Who can connect.** Admins and members on every plan; guests only where an Enterprise admin allows it; viewers never.
- **Revoking.** monday.com checks an approval when a token is refreshed, so one that is taken back can keep working for up to 24 hours.

## Levels: Read-only and Standard

Because scopes can't narrow a grant, **Read-only is held by tool annotations** (`read_only_enforcement: "tool_annotations"`): the hub lists and calls only tools annotated `readOnlyHint: true` and never `destructiveHint: true`. monday.com's public source (https://github.com/mondaycom/mcp) annotates its tools this way. `all_monday_api`, which runs any query or change, is annotated `readOnlyHint: false` and `destructiveHint: true`, so Read-only never lists it.

On Standard, the safety notes ask agents to prefer named tools to `all_monday_api`, and to confirm before bulk edits, posts to teammates, and anything that publishes or runs an automation, workflow or agent.

## Checks

- **Data leaves the workspace.** Every call goes to monday.com; a tip and the first safety note say so.
- **Network.** `mcp.monday.com` is the server, `auth.monday.com` the sign-in.
- **No program, no listener, no webhooks.** What Pill polls is under Triggers.

## Triggers

Read from monday.com's public tool source (https://github.com/mondaycom/mcp, `85b14f6`, `packages/agent-toolkit`), 2026-12-26. Not yet run against a live account.

| Trigger | Tool | Every | Reads |
|---|---|---|---|
| `items.updated` | `get_board_items_page` `{boardId, limit: 100, orderBy: [{columnId: "__last_updated__", direction: "desc"}]}` | 300 s | `items`, last changed first, known by `id` and `updated_at` together |
| `updates.new` | `get_updates` `{objectId, objectType: "Board", includeItemUpdates: true, limit: 100}` | 300 s | `updates`, newest first, each with its `id` |

- **They only read.** Both are `readOnlyHint: true` and `destructiveHint: false` in the source.
- **`objectId`, not `objectIds`.** The source takes either. A capture of the hosted server's tools (docs.composio.dev) had `objectId` alone, so that is the one sent.
- **An empty board** answers `updates.new` in words (`No updates found for board with id …`): `empty_text_match`.
- **`__last_updated__`** is one of the tool's four virtual columns, on every board.
- **A page can shift.** Each poll reads the 100 items changed last (`items.updated`) or the 100 newest updates (`updates.new`) and passes on any it had not seen. With more than 100, deleting, archiving or moving one of them away brings an older one into the page, and it reads as new.
- **Columns are left out** of `items.updated` (the tool's default), so what an item holds is read only when an agent asks for it.

## Not checked

No monday.com account was signed in. The hosted server's own annotations, the approval screen as Pill's users meet it, and a refused write on a Read-only profile are still to be confirmed.

## Re-audit

Re-read both metadata documents and the dynamic connector guide when monday.com changes them; it calls that flow early access. Move Read-only to scopes if registration starts to honor them.
