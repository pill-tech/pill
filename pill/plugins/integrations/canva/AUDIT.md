# Audit: Canva (`dev.pill.canva`)

Audited 2026-12-23. The checks below are unauthenticated: no Canva account was signed in to.

## Upstream and provenance

| | |
|---|---|
| Server | Canva's own hosted MCP server |
| Address | `https://mcp.canva.com/mcp` (Streamable HTTP) |
| Publisher | Canva (canva.com) |
| Documentation | https://www.canva.dev/docs/mcp/ (redirects to https://www.canva.dev/docs/apps/mcp/, HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: the hosted service Canva runs |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

## Live checks (2026-12-23 UTC)

- `POST https://mcp.canva.com/mcp` (`initialize`, no token): **HTTP 401**, `WWW-Authenticate: Bearer realm="OAuth", resource_metadata="https://mcp.canva.com/.well-known/oauth-protected-resource/mcp"`, on the server's own origin.
- **RFC 9728** at that address, HTTP 200: `resource` `https://mcp.canva.com/mcp` exactly, `authorization_servers` `["https://mcp.canva.com"]`, and the 16 scopes the Standard level asks for.
- **RFC 8414** `https://mcp.canva.com/.well-known/oauth-authorization-server`, HTTP 200: `issuer` `https://mcp.canva.com`, endpoints `/authorize`, `/token` and `/register`, `code_challenge_methods_supported` `["plain", "S256"]`, `token_endpoint_auth_methods_supported` `["client_secret_basic", "client_secret_post", "none"]`, `client_id_metadata_document_supported` `true`.
- **Registration** (RFC 7591, a public client): **HTTP 201** with a client id and no secret, for every redirect tried.
- **Authorization**, with each registered client, PKCE `S256` and the `resource`:

| Redirect registered | Authorization endpoint |
|---|---|
| `https://` callback on a private name | **HTTP 400** `Invalid redirect URI.` |
| `https://` callback on a public name (`hub.example.com`) | **HTTP 400** `Invalid redirect URI.` |
| `http://localhost:<port>/...` | HTTP 302 to Canva's approval page |
| `http://127.0.0.1:<port>/...`, `http://127.0.0.1:51180/` | HTTP 302 to Canva's approval page |

`permissions.network` lists `mcp.canva.com` alone. Canva's approval page opens in the member's browser.

## Sign-in

- `registration: "dcr"`: a public client registered on the fly, with PKCE `S256`. No API key and no app of the member's own. Canva's documentation tells companies that embed the server to make an app in its developer portal; the registration endpoint above needs none.
- `redirect_uri` is pinned to `http://127.0.0.1:51180/`. Canva registers a hub's own `https://` callback and refuses it only once the browser is there, too late for Pill to try another. The member pastes back the address the browser lands on; the sign-in sheet says so.

## Levels: Read-only and Standard

Canva documents 46 tools (https://www.canva.dev/docs/apps/mcp/tools/, HTTP 200): search and read designs, pages, content, presenter notes, folders, assets, comments, brand kits and brand templates; create, generate, copy, merge, import, resize, edit and export designs; autofill and publish brand templates; generate images and remove backgrounds; comment and reply. No tool deletes a design.

- **Scopes don't hold Read-only.** The sign-in asks for the ten read scopes at Read-only. Canva's server still sends the browser on to `www.canva.com` asking for all 16, writes included, whether Pill asked for ten scopes, one, or none. What the token can do is then wider than what was asked for, so a granted scope proves nothing.
- **Read-only** is `read_only_enforcement` `tool_annotations`: Pill lists and calls only tools Canva marks read-only and not destructive. The annotations need a signed-in session to see; if none are marked, Read-only reaches nothing.
- **Standard** asks for all 16 scopes and lists every tool.
- No `admin` level.

## Access and data

- Resizing, brand kits, brand templates and autofill need Canva Pro or above. Free accounts export at standard quality, and a design with premium elements may fail to export (`license_required`).
- Limits are per user and tool: 10 to 100 calls a minute, and 300 a minute for tools with no limit of their own. `generate-design` can take 60 seconds.
- Edits are a draft until `commit-editing-transaction`. `autofill-design` with `update_in_place` "replaces the existing design's content and can't be undone" (https://www.canva.dev/docs/apps/mcp/tools/autofill-design/, HTTP 200). `publish-brand-template` shares a design with the member's organization. The safety notes ask for confirmation before each.
- Canva's usage policy (https://www.canva.dev/docs/apps/mcp/usage-policy/, HTTP 200) forbids using brand kits outside Canva designs and crawling an account without the member's request; a safety note says so. Nothing reads Canva in the background but a trigger the member asked for (see Triggers).

## Icon

Drawn by pill.dev: a white C on Canva's purple. The pinned Simple Icons release has no Canva icon.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Canva itself. No program runs on any node.
- **Webhooks.** None.
- **Telemetry.** None of Pill's.

## Triggers

Read from Canva's page for each tool, whose example answers are "exactly as returned", 2026-12-26. Not yet run against a live account.

| Trigger | Tool | Every | Reads |
|---|---|---|---|
| `comments.new` | `list-comments` `{design_id, limit: 100}` | 300 s | `items`, each a thread with its `id` |
| `designs.updated` | `list-folder-items` `{folder_id, item_types: ["design"], sort_by: "modified_descending"}` | 600 s | `items`, last edited first, known by `design.id` and `design.updated_at` together |

- **Canva's usage policy** (section 5.1) allows background reading only where it is "explicitly opt-in", with "clear user controls", and "not enabled by default". A trigger runs only where one is set up, reads the one design or folder it is given, never the library, and ends when it is turned off. Each description says to start it when the member asks.
- **Order.** The page for `list-comments` gives none. With over 100 threads on one design, a new one may be outside those read.
- **A page can shift.** Each poll reads one page and passes on any thread or design it had not seen. With more than a page of them, deleting a thread, or deleting a design or moving it out of the folder, brings an older one into the page, and it reads as new or edited.
- **`user_intent`.** A third-party catalog's capture of the server's live `tools/list` (docs.composio.dev) lists this optional argument, for a model to say what it is doing. Canva's pages do not mention it, so it is not sent.
- **Limits.** 100 calls a minute for each of the two.
- **Read-only.** The hub calls it only if the signed-in `tools/list` marks it `readOnlyHint: true`. That list was not read: if it is not marked so, the trigger calls nothing and says so.

## Open-source alternatives considered

A search of GitHub (2026-12-23) found no server or command-line tool of Canva's own for reaching an account's designs, and no community one of any standing (most hits are for Canvas, the learning platform). Kept as the hosted server.

## Re-audit

Re-check the authorization endpoint with an `https://` callback (if Canva takes it, the pinned redirect can go and the browser comes back by itself), whether the scopes asked for reach Canva's approval page (Read-only could then be held by scopes too), and the annotations in a signed-in `tools/list`.
