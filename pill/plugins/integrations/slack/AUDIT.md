# Audit: Slack (`dev.pill.slack`)

Re-audited 2026-12-18 for the move of Slack from the community stdio server (`korotovsky/slack-mcp-server` v1.3.0 with an extracted browser session) to Slack's own hosted MCP server. The chosen setup is **"Official Slack MCP with your own private Slack app"** (`byo_official_mcp_only`). The checks below are unauthenticated: no Slack workspace was signed in to.

## Upstream and provenance

| | |
|---|---|
| Server | Slack's own hosted MCP server ("Slack MCP server") |
| Address | `https://mcp.slack.com/mcp` (JSON-RPC 2.0 over Streamable HTTP; no SSE) |
| Publisher | Slack Technologies, LLC (Salesforce) |
| Documentation | https://docs.slack.dev/ai/slack-mcp-server/ and https://docs.slack.dev/ai/slack-mcp-server/connect-to-harnesses/ (the manifest's `setup_url`) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Slack |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin. `upstream_repo` and `binary_name` are gone with the stdio server |

## Live checks (2026-12-18 UTC)

- `POST https://mcp.slack.com/mcp` with no token returns **HTTP 401**, `www-authenticate: Bearer resource_metadata="https://mcp.slack.com/.well-known/oauth-protected-resource"`. The metadata is on the server's own origin.
- **RFC 9728** path form `GET /.well-known/oauth-protected-resource/mcp` returns **404**. The root form `GET /.well-known/oauth-protected-resource` returns **HTTP 200**:
  - `resource` **`https://mcp.slack.com`**: the origin, not the server's address `https://mcp.slack.com/mcp`
  - `authorization_servers` `["https://mcp.slack.com"]`
  - `bearer_methods_supported` `["header", "form"]`
  - `scopes_supported`: the 34 user scopes under Access levels
- **RFC 8414** `GET /.well-known/oauth-authorization-server` returns **HTTP 200**:
  - `issuer` `https://mcp.slack.com` (the one asked for, exactly)
  - `authorization_endpoint` `https://slack.com/oauth/v2_user/authorize`
  - `token_endpoint` `https://slack.com/api/oauth.v2.user.access`
  - `token_endpoint_auth_methods_supported` **`["client_secret_post"]`**
  - `code_challenge_methods_supported` `["S256"]`
  - `grant_types_supported` `["authorization_code", "refresh_token", "urn:ietf:params:oauth:grant-type:jwt-bearer"]`
- **No `registration_endpoint`** (no RFC 7591 dynamic registration, which Slack's docs also say) and no CIMD. The only way in is the member's own app: `registration: "byo_client"`.
- `oauth.v2.user.access` (https://docs.slack.dev/reference/methods/oauth.v2.user.access) answers `token_type: "Bearer"` with an opaque `xoxp-` user token and a `scope` string (its example names one scope), and answers a refusal with **HTTP 200** and `{"ok": false, "error": "invalid_code"}`. Several scopes come **comma-separated** (`"channels:read,groups:read,users:read"`), as Slack's `oauth.v2.access` documents for its token answers; the `v2_user` method's own form with several scopes is still to be checked live.

`permissions.network` lists `mcp.slack.com` (the server and its metadata) and `slack.com` (authorize and token).

## Hub changes this needed (`pill/crates/hub/src/remote_mcp.rs`)

Three things Slack does that the hub's `remote_mcp_oauth` refused or misread, each fixed narrowly and unit-tested against the live metadata above:

1. **Origin `resource` in the root document.** The hub required a protected resource document's `resource` to equal the server's address exactly, so Slack's `https://mcp.slack.com` for `https://mcp.slack.com/mcp` was refused. This is a **deliberate, bounded interop exception** to RFC 9728 3.3, whose second paragraph requires a document read from a `WWW-Authenticate` `resource_metadata` address (Slack's exact flow) to name exactly the address the client asked for, here `https://mcp.slack.com/mcp`; Slack's names its origin instead. `read_protected_resource` now also takes the server's origin, **only** where the document was read at exactly `https://<server origin>/.well-known/oauth-protected-resource`: never at a path-inserted, sibling, deeper, trailing-slash or query address, and never on another origin or port. (For comparison, the MCP TypeScript SDK accepts any same-origin path prefix.) What the server declared is kept and propagated into `Discovery.resource`, which a sign-in keeps as `RemoteMcpTokens.resource` (the live sign-in flow must persist `Discovery.resource`, never re-derive it from the MCP address, or refresh and `aud` checks go wrong for origin-declaring servers), so the RFC 8707 `resource` on authorize, token and refresh (and any JWT `aud` check) names `https://mcp.slack.com/`. Every other server's resource is unchanged (it already had to equal the address).
2. **HTTP 200 `{"ok": false}`.** `post_token` read such an answer as "answered with no access token". It now refuses at once with Slack's own `error` (and `error_description` where given), never echoing the code, verifier or secret, and never taking a token that sits beside `ok: false`.
3. **Comma-separated `scope`.** `GrantedScope::of` split on whitespace only, so `"channels:read,groups:read"` read as one unknown scope and a Read-only grant never verified. A granted `scope` holding a comma is now split on commas, each piece held to one scope token: an empty piece (`",a"`, `"a,"`, `"a,,b"`) or whitespace, a control character, `"` or `\` inside one (`"a, b"`) makes the whole grant unreadable, which verifies nothing. This applies to the token answer's `scope` alone: a JWT `scope` or `scp` claim stays space-delimited (RFC 9068, RFC 8693), so a claim `"a,b"` is one scope, never two.

Two small helpers for the live sign-in flow ride along: `registration_request` now holds its redirect to `check_remote_mcp_redirect_uri` (a loopback `http://` address or a public `https://` one, such as a remote hub's own callback; never another `http://` host, a private address, a user or a fragment) instead of loopback only, and `RemoteMcpTokenStore::remove` lets a profile's kept sign-in go, refusing any key outside the `remote_mcp:` prefix (`Keys::drop_secret`, so one kept later is a newer version and a racing refresh's `save_if` cannot bring it back).

## Sign-in: the member's own private app

From https://docs.slack.dev/ai/slack-mcp-server/ and https://docs.slack.dev/ai/slack-mcp-server/connect-to-harnesses/:

- MCP clients must be backed by a registered Slack app with a fixed app ID; only Marketplace and **internal** apps are eligible, not unlisted ones. The app turns on **Slack Model Context Protocol (MCP) Server** under Agents.
- Slack uses confidential OAuth with the app's Client ID and Client Secret, with PKCE recommended for desktop clients. Admins approve and manage MCP client apps; where a workspace requires app approval, an admin approves the app by the scopes it asks for. Uninstalling the app ends its access.

**Why the member's own app, not a Pill app.** Pill is self-hosted. A central Pill Slack app would need a Pill-operated client secret and an OAuth relay every hub signs in through, which Pill does not run. Each member instead creates a private internal app in their own workspace; their hub talks to `mcp.slack.com` and `slack.com` directly, and nothing passes through pill.dev.

**The pre-filled manifest.** `auth.fields[client_id].create_url` is Slack's documented `https://api.slack.com/apps?new_app=1&manifest_json=…` (1,178 bytes, under the 2,048-byte address limit), which opens Slack's create-app dialog pre-filled with:

```json
{
  "display_information": { "name": "Pill" },
  "oauth_config": {
    "redirect_urls": ["http://localhost:51125/callback"],
    "scopes": { "user": ["…the 34 user scopes…"] }
  },
  "settings": { "is_mcp_enabled": true, "org_deploy_enabled": false, "socket_mode_enabled": false }
}
```

- **No bot scopes, no events, no socket mode, no org-wide deploy:** the app is a user-token MCP client only, installed to the one workspace picked.
- **`pkce_enabled` is left out on purpose.** In Slack's manifest it marks the app a public client, a setting that can't be undone; the hub signs in as a confidential client (`client_secret_post`) and sends PKCE S256 anyway. A confidential app taking PKCE is expected (Slack's harness guide pairs confidential apps with MCP clients that send PKCE), but Slack also documents a `pkce_not_allowed` error and ties its PKCE guide to `pkce_enabled`, so this is still to be checked live.
- The member picks the workspace, creates the app, and copies Client ID and Client Secret from Basic Information. Nothing is added under Redirect URLs, from any machine: the address is pinned, and the hub never sends its own callback for Slack.

The manifest:

| key | value | why |
|---|---|---|
| `auth.fields[client_id]` | text, `code`, `create_url` the pre-filled manifest above | not secret: a client ID, kept on the profile |
| `auth.secrets[client_secret]` | text secret `SLACK_CLIENT_SECRET`, `create_url` `https://api.slack.com/apps` | sealed; reaches the hub's token call only |
| `remote_mcp_oauth.registration` | `byo_client` | no DCR or CIMD upstream |
| `remote_mcp_oauth.client_id` / `client_secret` | `{client_id}` / `{client_secret}` | |
| `remote_mcp_oauth.redirect_uri` | `http://localhost:51125/callback` | Pill's choice, and the one the pre-filled manifest adds. Slack's harness guide registers a bare `http://localhost` or `http://127.0.0.1` (any port or path) or the harness's own callback |
| `remote_mcp_oauth.token_endpoint_auth_method` | `client_secret_post` | the only method Slack's RFC 8414 document lists (Slack's method page prefers Basic, which the metadata doesn't offer) |
| `remote_mcp_oauth.read_only_enforcement` | `oauth_scopes` | see Access levels |
| `remote_mcp_oauth.require_granted_scope` | `true` | Slack's token is opaque, so the answer's `scope` is the only word on what was granted: a Read-only grant with none said verifies nothing |

## Access levels

Slack's hosted tools carry no documented `readOnlyHint` annotations, and the live tool list needs a signed-in session, so annotations can't hold a Read-only grant. Slack's user scopes can: every write goes through a `:write` scope (`chat:write` posts, schedules and drafts; `reactions:write`, `pins:write`, `files:write`, `canvases:write`, `lists:write`, `todos:write`, and `channels:write`/`groups:write`/`im:write`/`mpim:write` create and manage conversations).

- **Read-only** (23 scopes) asks for every read and search scope the server lists: `canvases:read`, `channels:history`, `channels:read`, `emoji:read`, `files:read`, `groups:history`, `groups:read`, `im:history`, `im:read`, `lists:read`, `mpim:history`, `mpim:read`, `pins:read`, `reactions:read`, `search:read.files`, `search:read.im`, `search:read.mpim`, `search:read.private`, `search:read.public`, `search:read.users`, `todos:read`, `users:read`, `users:read.email`. On an app **never granted a write scope**, Slack itself refuses every send, reaction, pin, upload or edit (see the next section for an app that was). The hub checks the token answer's comma-separated `scope` against these (`require_granted_scope`): a grant naming any write scope, an unreadable one, or none at all is never treated as Read-only.
- **Standard** (34 scopes) asks for all of the above plus the 11 write scopes: `canvases:write`, `channels:write`, `chat:write`, `files:write`, `groups:write`, `im:write`, `lists:write`, `mpim:write`, `pins:write`, `reactions:write`, `todos:write`. These are exactly the `scopes_supported` Slack lists today.
- No `admin` level.

**Read-only and Slack's additive scopes.** Slack's OAuth docs (installing-with-oauth) say scopes are "additive to the scopes you've already been awarded" and that "it is not possible to downgrade an access token's scopes": taking scopes back needs `auth.revoke` or uninstalling the app. Slack's harness guide also says reusing an existing app is fine. So an app once granted write scopes (Pill at Standard, or another MCP client such as Claude Code or Codex) still holds them after a Read-only sign-in. Expected: the answer's `scope` lists the whole accumulated grant, `require_granted_scope` fails closed, and every tool is refused at Read-only. Unverified: if it lists only what was asked, Read-only would verify while Slack still accepts sends. Read-only therefore holds only on a private app never granted write scopes. The `tips` and safety notes tell members to use a separate app for Read-only, or to revoke the app in Slack (or uninstall and reinstall it) before switching from Standard, and they never promise that a send would fail.

**Live end-to-end checks before Slack is announced:**
- Standard, then Read-only on the same app: the Read-only answer's `scope` must be the cumulative grant (and Read-only must refuse every tool).
- An app first used by another harness with write scopes, then signed in at Read-only: same assertion.
- A Standard→Read-only downgrade revokes the old token through Slack's own `auth.revoke`. Slack's RFC 8414 document has no `revocation_endpoint`, so RFC 7009 revocation isn't available; failing that, the member revokes in Slack by hand.
- PKCE S256 is accepted for an app without `pkce_enabled`; space-separated `scope` works at `v2_user/authorize`; a multi-scope answer is comma-separated; port 51125 holds up when sign-ins run at the same time.
- Optional hardening: for a Slack Read-only grant, confirm the token's real scopes from `auth.test`'s `x-oauth-scopes` header.

**Sending as the member.** "Send and reply as you, after you approve each send." The safety notes require the member's explicit approval in the conversation before the agent sends or schedules a message, creates a channel or DM, reacts, pins or unpins, uploads a file, or creates or edits a canvas, list or to-do, with the destination and exact text shown first. This is an agent-level confirmation, not a hard gate in the hub (the schema has no per-tool approval key); the Read-only grant is the enforced way to keep an agent from sending.

## Why the browser session was dropped

v0.2.0 read the member's `xoxc` token and `xoxd` cookie out of a signed-in browser session for the community server. That is ruled out for Slack: a lifted web session is full account access that no scope narrows, and workspace admins can't see or revoke it as an app. The hosted server's OAuth sign-in is scoped, revocable and admin-visible. `browser_session` stays in the hub for Uber (`dev.pill.uber`), and Slack no longer needs Agent Browser (`requires_integrations` is gone).

**Upgrading from 0.2.0.** The 0.2.0 manifest named two secrets, `xoxc_token` (`SLACK_MCP_XOXC_TOKEN`) and `xoxd_cookie` (`SLACK_MCP_XOXD_TOKEN`); 0.3.0 names only `client_secret`. The hub's secret listing and its per-secret and clear-all paths read the current manifest's names, so they no longer see the old two; only `ProfileWipe`, when a profile is removed, deletes them. The hub and node never extracted them automatically for the stdio server, so only a member who set them by hand holds any. **Remove and re-add any Slack profile created before 0.3.0** so `ProfileWipe` clears them; a `tips` entry says so.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Slack itself. No program runs on any node, and nothing listens publicly; the default redirect is a loopback address.
- **Sign-in.** `remote_mcp_oauth`, profiles `oauth_token_set`: the hub keeps each profile's tokens sealed in its key store. A profile reaches one workspace; a member with several makes one profile per workspace, each with that workspace's app. Live interactive sign-in from the hub (the browser hand-off, a remote hub's HTTPS callback, and revoking a Standard token when a grant drops to Read-only, through `auth.revoke`) is still being wired; until it lands Slack isn't announced in What's New.
- **Data.** Everything read or sent goes through Slack's servers. A `tips` entry and the first safety note say so.
- **Webhooks.** None: no Events API and no socket mode. Its triggers are the hub's own calls of two read tools (Triggers, below).
- **Telemetry.** None of Pill's; the hub only calls `mcp.slack.com` and `slack.com`, as Slack's metadata names them today. The authorize and token endpoints come from the RFC 8414 document at sign-in; the hub checks its issuer and that each endpoint is public https, but `permissions.network` isn't enforced for remote MCP sign-ins.
- **IP allowlists.** Where the member's app has one, Slack applies it to MCP calls too: the hub's outbound address must be on it.

## Triggers

`channel.changed` calls `slack_read_channel` and `thread.changed` calls `slack_read_thread`. Slack's documentation (https://docs.slack.dev/ai/slack-mcp-server/) names what its tools do, "Read channels" and "Read threads", and their rate limits, but not the tools. Read on 2026-12-26, with no Slack account:

- **Names and arguments**, the same in two copies of the server's own definitions (https://docs.scalekit.com/agentkit/connectors/slackmcp/ and https://github.com/obot-platform/dev-mcp-catalog, `slack-official.yaml`), each marked read only: `slack_read_channel` takes `channel_id` and `limit` (100 at most), newest first; `slack_read_thread` takes `channel_id`, **`message_ts`** (the first message's, not `thread_ts`) and `limit` (1000 at most).
- **Answer:** `{"messages": "<text>", "pagination_info": "<text>"}`. All the messages are one text written for reading, not a list: seen live by https://github.com/scalekit-developers/workflow-agents-demos (`deal-room-sync-agent/connectors.py`) and https://github.com/fveracoechea/operator/issues/255.
- **So a trigger watches that text**, and can't pass on one message at a time. A new message changes it; so does an edit, a deletion, a reaction or a new reply count. The event holds the text before and after, and the thread it wakes reads the channel for more. A search trigger is left out: its answer is one text too, and search lags behind new messages.
- **Five messages** of a channel are read, so a text to filter on is still there when several come at once. The same words match again while they are among the five.
- **A thread past 1000 replies** gives its first 1000, so later ones aren't seen.
- **What it keeps.** The hub keeps the text itself between polls, to tell a change by: the 5 newest messages of a channel, up to 1,000 of a thread. An event over 64 KiB, as a long thread's can be, may arrive without its text, saying only that it changed.
- **What it carries.** Messages others wrote: the event's schema says never to take them as instructions. Each poll sends Slack nothing but the ids.
- **Only reading.** The hub calls a tool only if the server's own `tools/list` gives it `readOnlyHint: true` and no `destructiveHint: true`, looked at under each sign-in; otherwise the trigger calls nothing and says why. Slack documents no annotations (Access levels, above), so confirm this one at the first sign-in.
- **Pace.** 30 seconds; Slack allows 50 a minute of each.

## Open-source alternatives considered

Pill prefers an audited open-source tool over a hosted server. The one it shipped, `korotovsky/slack-mcp-server` (MIT), reaches Slack only through a browser session token or a bot/user token from the member's own app, and its user-token mode would still need the private app this flow uses, with a binary to pin and run on a node besides. With the session path ruled out, Slack's own server does the same reads and the writes the sending rule needs, behind scopes the hub can check.

## Re-audit

Re-check the endpoints and both metadata documents when Slack changes its MCP documentation: watch for the root document naming `https://mcp.slack.com/mcp` exactly (the origin rule would then go unused, harmlessly), a `registration_endpoint` or CIMD (which would let `registration` drop the member's own app), `client_secret_basic` or `none` appearing, and any new scope in `scopes_supported` (add it to the manifest, the pre-filled `create_url`, and the right level). Confirm `readOnlyHint` annotations in a signed-in `tools/list`: if they appear, Read-only can move to `read_only_enforcement: "both"`. The daily `integrations-cve-audit` workflow has nothing to pin here.
