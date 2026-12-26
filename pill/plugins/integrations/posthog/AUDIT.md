# PostHog: audit

Audited 2026-12-23, when the entry moved from `posthog-cli` and a personal API key to PostHog's own hosted MCP server. Read-only came back on 2026-12-24 (0.3.1), with the fixed header `x-posthog-split-writes: true`. The checks below are unauthenticated: no PostHog account was used.

| | |
|---|---|
| Tier | `official_remote_mcp`: hosted server that its vendor runs |
| Server | `https://mcp.posthog.com/mcp` (PostHog's own hosted server, Streamable HTTP) |
| Documentation | https://posthog.com/docs/model-context-protocol (HTTP 200) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to install, so no version or checksum to pin; the hub calls the server itself (`hub_direct`), `no_auto_update: true` |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE (S256), dynamic client registration |
| Fixed header | `x-posthog-split-writes: true` (`runtime.remote_mcp_headers`), on every MCP request and never on a sign-in one |
| Levels | `read_only`, held by the server's own marks (`tool_annotations`), and `standard`; no `scopes` (see Levels) |
| Category | `business_finance / marketing_web_customers` |

PostHog documents one address for every account: its authorization server routes each sign-in to the US or EU region the account is in, so there is no region to pick.

PostHog publishes the server's source at https://github.com/PostHog/posthog (`services/mcp`). Pill can't check the copy that runs at this address, so the entry says who runs it and that Pill cannot inspect it.

## Live checks (2026-12-23 UTC)

- `POST /mcp` (an MCP `initialize`) with no token: **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.posthog.com/.well-known/oauth-protected-resource/mcp"`.
- **RFC 9728** `https://mcp.posthog.com/.well-known/oauth-protected-resource/mcp`: **HTTP 200**, `resource` `https://mcp.posthog.com/mcp`, `authorization_servers` `["https://oauth.posthog.com"]`, `bearer_methods_supported` `["header"]`.
- **RFC 8414** `https://oauth.posthog.com/.well-known/oauth-authorization-server`: **HTTP 200**, `issuer` `https://oauth.posthog.com` (exact), authorization, token, registration and revocation endpoints all on `oauth.posthog.com`, `token_endpoint_auth_methods_supported` including `none`, `code_challenge_methods_supported` `["S256"]`.
- **With the fixed header** (2026-12-24): the same `POST /mcp` with `x-posthog-split-writes: true` and no token gives the same **HTTP 401** and the same `WWW-Authenticate`, so the header does not get in the way of the sign-in.
- **Dynamic client registration (RFC 7591):** a public client (`token_endpoint_auth_method` `none`) was accepted (HTTP 201) with the hub's callback (`https://<hub>/oauth/remote-mcp/callback`) and with a loopback one (`http://127.0.0.1:<port>/callback`). Neither client was used to sign in.

## Sign-in

`registration` is left at `auto`, so the hub registers a public PKCE client itself, and `redirect_uri` is left out, so the sign-in returns to the hub's own callback, or to loopback where the hub has no public address. The member types no client ID, secret or key, and picks no region. The hub keeps each profile's tokens (`oauth_token_set`).

## Levels

**The split.** PostHog's server runs in one of two modes. In its `cli` mode, the default for every client but Cursor, a client gets one tool, `exec`, which runs reads and changes alike and is marked `readOnlyHint: false`: a Read-only level would list no tool at all. (In `tools` mode, which it picks for Cursor, each PostHog action is a tool of its own with its own mark; Pill is not given that mode.) In `cli` mode, for a client that sends `x-posthog-split-writes: true` it lists two in its place (PostHog's published source, `services/mcp/README.md`, read 2026-12-24):

| Tool | Runs | `readOnlyHint` | `destructiveHint` |
|---|---|---|---|
| `exec-read` | Discovery, and calls to read-only tools. Refuses a change on every request. | `true` | `false` |
| `exec-write` | Calls that change data, and anything `exec-read` runs. Answers only a request that asks for the split. | `false` | `true` |

So Pill sends the header with every MCP request (opening the session, listing, calling, answering, ending it), not once.

**Read-only** is held by those marks (`read_only_enforcement: tool_annotations`): Pill lists and calls `exec-read` alone, and refuses `exec-write` before anything is sent. PostHog refuses a change through `exec-read` too. Should PostHog ever ignore the header, the one `exec` it lists is marked as not read-only, so a Read-only profile has no tool: it never gains a write.

**Standard** may call every tool the member's own PostHog permissions allow. By default nothing in Pill holds such a call until the member says yes, so the safety notes tell agents what to confirm first.

**Scopes.** The manifest names none, so the hub asks for every scope the server's metadata advertises: `write` in each product area (`group.<area>:write`), `file_system:write`, `shared_artifact:read` and `write`, `user:write`, and the sign-in's own (`openid`, `profile`, `email`, `introspection`). That is what Standard needs. A Read-only sign-in asks for the same ones, so its token could write: what holds the level is the split and its marks, not the token. The Connect sheet says so once Read-only is chosen ("Sign-in may ask for write access. Pill blocks writes."), as it does for every sign-in held by `read_only_enforcement: tool_annotations`. The manifest's "Read-only or Standard" tip says it too, but the app does not show an integration's tips. The member sees the scopes on PostHog's approval page.

## Network

`permissions.network` lists only the hosts the server and its sign-in use:

| Host | For |
|---|---|
| `mcp.posthog.com` | the MCP server and its RFC 9728 metadata |
| `oauth.posthog.com` | the authorization server: metadata, registration, authorize, token |

## Privacy and safety

- **Where it runs.** `hub_direct`: the hub calls PostHog itself. No program runs on any node and nothing listens.
- **Data.** What an agent reads or changes goes through PostHog's servers. A tip and the first safety note say so.
- **No telemetry, no webhooks.** Pill sends none and registers no inbound endpoint; every call is a request the hub makes.
- **Updates.** The server changes on PostHog's schedule. Its tool list is read live at every connection; Pill pins no version.

## What the move changed (0.2.0 to 0.3.0)

- **Gone with the CLI:** the `cargo` install, its `node` helper (`runtime.exec_helpers`), the blocked commands and flags, the project ID and address fields, Admin, and Read-only. Source map and symbol uploads were commands of the CLI and are not offered here.
- **Self-hosted PostHog** can't be reached: the hosted server serves PostHog Cloud (US and EU). The CLI took any address.
- **Existing profiles.** A profile made with a personal API key holds no sign-in for the hosted server: it has to be signed in again. The old key is no longer used and can be revoked at PostHog.

## What 0.3.1 changed

- **The fixed header** `x-posthog-split-writes: true`, and with it the Read-only level.
- **Existing profiles** stay signed in, at Standard. The tool `exec` is no longer listed: `exec-read` and `exec-write` take its place, so an allow rule a member wrote for `exec` has to name them.

## Known gaps

- The signed-in `tools/list` is not verified yet; that needs a PostHog account. That the header gives Pill `exec-read` and `exec-write`, and how each is marked, comes from PostHog's documentation and source. Pill's side is tested against a mock server that splits the same way: the header on every MCP request and on no sign-in request, `exec-read` called and `exec-write` refused at Read-only.
