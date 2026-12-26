# Readwise: audit

Audited 2026-12-18. Every endpoint below was read live from a clean cloud sandbox, signed out.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp2.readwise.io/mcp` (Readwise's own hosted server) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to install; the hub calls the hosted server itself (`hub_direct`), `no_auto_update: true` |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE (S256), dynamic client registration |
| Levels | `read_only` and `standard`; Read-only held by both scope and tool annotations (`read_only_enforcement: "both"`: `openid read` on Read-only, `openid read write` on Standard) |
| Category | `files_documents` / `docs_knowledge` |

Readwise's documentation (`https://docs.readwise.io/tools/mcp`, HTTP 200) and `https://readwise.io/mcp` give the server URL and its 22 tools: Readwise highlights (`readwise_search_highlights`, `readwise_list_highlights`, `readwise_get_daily_review`, create, update and delete), Reader documents (search, list, details and full text, create, move, bulk edit, export), tags, and Reader highlights. Readwise's older local `@readwise/readwise-mcp` package is deprecated in favour of this server.

### Sign-in, verified live (2026-12-18)

An unauthenticated MCP `initialize` returns HTTP 401 with a `WWW-Authenticate: Bearer` challenge naming its metadata at `https://mcp2.readwise.io/.well-known/oauth-protected-resource/mcp`.

- **Protected resource metadata (RFC 9728):** HTTP 200, `resource` `https://mcp2.readwise.io/mcp`, `authorization_servers` `["https://readwise.io/o/"]`, `scopes_supported` `["openid", "read", "write"]`.
- **Authorization server metadata (RFC 8414):** `https://readwise.io/.well-known/oauth-authorization-server/o/`, HTTP 200, `issuer` `https://readwise.io/o/` (matches exactly), authorization, token, registration and revocation endpoints under `https://readwise.io/o/`, `token_endpoint_auth_methods_supported` including `none`, `code_challenge_methods_supported` `["S256"]`.
- **Dynamic client registration (RFC 7591):** a public client with the loopback redirect `http://127.0.0.1:53682/` was accepted (HTTP 201, a `client_id` issued). The client was never used to sign in.

## Read-only held twice

Readwise's metadata lists `read` and `write` as separate scopes, but its documentation doesn't say the server limits a `read`-only token to reading tools, and Readwise's own command-line client asks for `openid read write`. So a Read-only profile asks for `openid read` only, and also lists only tools annotated read-only (`both`). If either side doesn't hold, Read-only shows no tools rather than writing ones.

## Privacy and safety

- **No telemetry, no webhooks.** Nothing is installed or run locally, Pill registers no inbound endpoint, and no event is pushed to Pill: every call is a request the hub makes to the server above.
- **Network.** `permissions.network` lists only the hosts the server and its sign-in use: `mcp2.readwise.io`, `readwise.io`.
- **Updates.** The server is hosted and changes on the vendor's schedule. Its tool list is read live at every connection; Pill pins no version.

## Triggers

None yet. What `readwise_list_highlights` answers is not documented.

- **Looked at 2026-12-26, signed out:** https://readwise.io/mcp says it lists highlights newest first, and Readwise's own skills (https://github.com/readwiseio/readwise-skills, `2d1ce96`) call it with `page_size`, `page`, `book_id` and `highlighted_at_gt`. None shows an answer, and Readwise's own command-line client (`8658634`) searches the answer for any list in it.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Known gaps

- The signed-in `tools/list`, its annotations, and whether Readwise grants a `read`-only token are not verified yet; that needs a Readwise account. If Readwise refuses a sign-in without `write`, Read-only must change.
- One live probe answered `initialize` with HTTP 502; the next, minutes later, answered 401 with full discovery as above.
