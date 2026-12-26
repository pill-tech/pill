# Audit: Miro (`dev.pill.miro`)

Audited 2026-12-23. The checks below are unauthenticated: no Miro account was signed in to.

## Upstream and provenance

| | |
|---|---|
| Server | Miro's own hosted MCP server |
| Address | `https://mcp.miro.com/` (Streamable HTTP) |
| Publisher | Miro (miro.com) |
| Documentation | https://developers.miro.com/docs/miro-mcp (HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: the hosted service Miro runs |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

## Live checks (2026-12-23 UTC)

- `POST https://mcp.miro.com/` (`initialize`, no token): **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.miro.com/.well-known/oauth-protected-resource"`, on the server's own origin.
- **RFC 9728** at that address, HTTP 200: `resource` `https://mcp.miro.com/` exactly, `authorization_servers` `["https://mcp.miro.com/"]`, `scopes_supported` `["boards:read", "boards:write", "openid", "email"]`.
- **RFC 8414** `https://mcp.miro.com/.well-known/oauth-authorization-server`, HTTP 200: `issuer` `https://mcp.miro.com/`, endpoints `/authorize`, `/token` and `/register`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["client_secret_post", "client_secret_basic"]`.
- **Registration** (RFC 7591) of a public client (`token_endpoint_auth_method` `none`, which the list above leaves out): **HTTP 201**, `none` kept, a client id and no secret, for a hub's own `https://` callback and for `http://127.0.0.1:51180/` alike.
- **Authorization** with each, PKCE `S256` and the `resource`: HTTP 302 to Miro's consent page.
- Registering for `boards:read` alone answers with `boards:read boards:write`.

`permissions.network` lists `mcp.miro.com` alone. Miro's log-in and consent pages open in the member's browser.

## Sign-in

`registration: "dcr"`: a public client registered on the fly, with PKCE `S256`. No API key. The member picks the Miro team on the consent page.

Miro keeps **one connection per person**: "This 1:1 rule applies across all MCP Clients. If you authenticate into a new team or even a different MCP Client, the previous connection is immediately dropped" (https://developers.miro.com/docs/miro-mcp-server-faq-and-troubleshooting, HTTP 200). A second profile for the same person's other team would end the first, so the line on its page says connecting ends any other connection, and the tips say to sign in again to switch teams, never to add a profile for each.

## Levels: Read-only and Standard

Miro documents its tools as Search / Read or Write / Update (https://developers.miro.com/docs/miro-mcp-tools, HTTP 200): canvas, boards, sharing and access, spaces and sections, tables, comments, images, design import, users and brand.

- **No `scopes`.** Miro grants reading and writing whatever is asked for, so a scope can't hold Read-only, and a check that no more was granted would refuse every sign-in.
- **Read-only** is `read_only_enforcement` `tool_annotations`: Pill lists and calls only tools Miro marks read-only and not destructive.
- **Standard**: every tool the person's Miro role allows.
- No `admin` level.

## Access and data

- Every plan, Free included. An Enterprise admin turns MCP on, team by team, under Admin settings, Apps and integrations, MCP.
- Tool calls a day: 100 on Free, 500 on Starter, 2,000 on Business, 10,000 on Enterprise, reset at 00:00 UTC (https://developers.miro.com/docs/mcp-usage-and-daily-limits, HTTP 200).
- `canvas_update_from_svg` compares what it is sent with the board and "creates, updates, and deletes": an item left out can go. `board_share`, `space_share`, `board_role_update` and `space_role_update` change who can open a board or space, `board_move_to_team` moves one to another team, and `section_delete` removes a section. The safety notes ask for confirmation before each.

## Icon

Miro's mark from Simple Icons `16.41.0` (no separate licence recorded), in Miro's dark blue on its yellow.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Miro itself. No program runs on any node.
- **Webhooks.** None.
- **Telemetry.** None of Pill's.

## Triggers

None yet. What Miro's reading tools take and answer is not documented.

- **Looked at 2026-12-26, signed out:** its tools page names `comment_list_comments`, `space_list_boards` and `content_search`, and gives no argument names and no answer; neither does https://github.com/miroapp/miro-ai (`a47127f`). Its limits matter too: 100 tool calls a day on Free, so one poll every 15 minutes would use nearly all of them.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Open-source alternatives considered

Miro's public repository (https://github.com/miroapp/miro-ai) holds plugins and skills that connect to this same hosted server. A search of GitHub (2026-12-23) found small community servers over Miro's REST API, the largest `olgasafonova/miro-mcp-server` (MIT, 33 stars), none of them Miro's own. Kept as the hosted server.

## Re-audit

Re-check the endpoints and metadata, whether a narrower scope is honoured (Read-only could then be held by scopes too), whether Miro still keeps one connection per person, the daily limits, and the annotations in a signed-in `tools/list`.
