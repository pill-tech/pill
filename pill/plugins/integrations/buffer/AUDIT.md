# Audit: Buffer (`dev.pill.buffer`)

Audited 2026-12-18. The server, its metadata and its client registration were read live from a clean cloud sandbox, signed out.

| | |
|---|---|
| Server | Buffer's own hosted MCP server |
| Address | `https://mcp.buffer.com/mcp` ("The only Buffer MCP endpoint", per Buffer) |
| Documentation | https://developers.buffer.com/guides/integrations/mcp.html (HTTP 200) |
| Provenance | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Buffer |
| Install | `remote_mcp`: nothing to download, version or checksum to pin |
| Levels | `read_only` and `standard`; Read-only held by OAuth scopes and tool annotations both |

## Sign-in, verified live

- An unauthenticated `initialize` returns HTTP 401 `{"error":"Authorization header is required"}` with `WWW-Authenticate: Bearer realm="buffer-mcp", resource_metadata="https://mcp.buffer.com/.well-known/oauth-protected-resource/mcp"`.
- That document (HTTP 200) names `resource` `https://mcp.buffer.com/mcp`, exactly the server's address, `authorization_servers` `["https://auth.buffer.com"]`, `bearer_methods_supported` `["header"]`, and 16 scopes: `posts:read`, `posts:write`, `ideas:read`, `ideas:write`, `account:read`, `account:write`, `insights:read`, `engagements:read`, `engagements:write`, `snippets:read`, `snippets:write`, `channels:write`, `notes:read`, `notes:write`, `assets:read`, `assets:write`.
- `https://auth.buffer.com/.well-known/oauth-authorization-server` (HTTP 200): `authorization_endpoint` `/auth`, `token_endpoint` `/token`, `registration_endpoint` `/reg`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["none"]`, grants `authorization_code` and `refresh_token`, and the same scopes plus `offline_access`.
- **Dynamic client registration with a loopback redirect: accepted.** `POST /reg` with `redirect_uris` `["http://127.0.0.1:53682/"]` and `token_endpoint_auth_method` `none` returned HTTP 201: a `client_id`, no secret, the loopback redirect echoed. That client, named "Pill integration audit", was never used to sign in.

`auth.flow` is `remote_mcp_oauth`; the hub keeps each profile's tokens (`oauth_token_set`).

## Levels: Read-only and Standard, by scope

Buffer's scopes split reading from writing, so both levels ask for their own (`auth.remote_mcp_oauth.scopes`), and Read-only is held two ways (`read_only_enforcement` `both`):

| Level | Scopes asked for |
|---|---|
| `read_only` | `account:read`, `posts:read`, `ideas:read`, `insights:read`, `engagements:read`, `snippets:read`, `notes:read`, `assets:read`, `offline_access` |
| `standard` | the above, plus `posts:write`, `ideas:write`, `engagements:write`, `snippets:write`, `notes:write`, `assets:write` |

- A Read-only sign-in asks for the read scopes alone, and the hub checks what was granted. It also lists and calls only tools annotated `readOnlyHint: true` and never `destructiveHint: true`.
- `account:write` and `channels:write` are asked for at no level: account and channel settings stay in Buffer's own app.
- `offline_access` is asked for at both levels so a sign-in can be refreshed.

## Publishing safety

Buffer's docs say: "`create_post` can publish immediately, and `delete_post` cannot be undone", and "The connection covers your whole account … There is no per-organization scoping". So the safety notes and a `tips` entry tell agents to save an idea or a draft first, show the text, channel and time, and confirm before scheduling or publishing. Agents name the organization and channel before any write, and confirm every delete. Buffer's MCP calls share the account's API rate limits, and tool answers carry what is left.

## Checks

- **Data leaves the workspace.** Posts, media and ideas go to Buffer. `tips` and a safety note say so.
- **Network.** `mcp.buffer.com` (the server) and `auth.buffer.com` (its authorization server).
- **No program, no listener, no webhooks.** What Pill polls is under Triggers.

## Before it is announced

One live check with a Buffer account must record: a Connect through Pill's Settings at each level, the `scope` each token was granted, the signed-in `tools/list` with annotations, and a Read-only profile that lists posts but refuses `create_post`.

## Triggers

None yet. What `list_posts` answers is not documented.

- **Looked at 2026-12-26, signed out:** Buffer's MCP page documents every argument (`organizationId`, `status`, `sort`, `first`) and what a post holds, and says an answer also carries the quota that is left. It does not say where in it the posts are. Its GraphQL API wraps each one (`edges[].node`); whether this server does is not said.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Re-audit

Re-read both `.well-known` documents and the MCP guide whenever Buffer changes its setup: a new scope may need a place in the level table. With a signed-in profile, re-check the annotations. Hosted: nothing for the daily advisory check to track.
