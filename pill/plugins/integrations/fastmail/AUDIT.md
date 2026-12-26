# Fastmail: audit

Audited 2026-12-18. Every endpoint below was read live from a clean cloud sandbox, signed out.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://api.fastmail.com/mcp` (Fastmail's own hosted server) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to install; the hub calls the hosted server itself (`hub_direct`), `no_auto_update: true` |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE (S256), dynamic client registration; the member signs in with their Fastmail password and picks access levels on Fastmail's consent screen |
| Levels | `read_only` and `standard`; Read-only held by tool annotations (`read_only_enforcement: "tool_annotations"`) |
| Category | `everyday_personal` / `mail_calendar` |

## Why Fastmail's own server

Fastmail runs its own server at `https://api.fastmail.com/mcp`, announced on its blog ("An MCP server for Fastmail") and documented in its help article "Connecting AI tools via Fastmail's MCP server" (`https://www.fastmail.com/help/articles/15869557281295/`, HTTP 200). Several community servers wrap Fastmail's JMAP API with an API token, but they would put a long-lived token with full mail access in Pill's keystore, send it from a local program, and bring their own send-by-default behaviours (for example a `reply_email` that sends unless told not to). Fastmail's own server signs in with OAuth, lets the member pick access levels per connection, and appears under the member's Connected apps where it can be revoked. It is the cleaner choice.

### Sign-in, verified live (2026-12-18)

An unauthenticated MCP `initialize` returns HTTP 401 with a `WWW-Authenticate: Bearer` challenge naming its metadata at `https://api.fastmail.com/.well-known/oauth-protected-resource/mcp`.

- **Protected resource metadata (RFC 9728):** HTTP 200, `resource` `https://api.fastmail.com/mcp`, `authorization_servers` `["https://api.fastmail.com"]`, `scopes_supported` `["https://www.fastmail.com/dev/mcp", "offline_access"]`.
- **Authorization server metadata (RFC 8414):** `https://api.fastmail.com/.well-known/oauth-authorization-server`, HTTP 200, `issuer` `https://api.fastmail.com` (matches exactly), authorization, token, registration and revocation endpoints under `https://api.fastmail.com/oauth/`, `token_endpoint_auth_methods_supported` `["none"]`, Client ID Metadata Documents also accepted, `code_challenge_methods_supported` `["S256"]`.
- **Dynamic client registration (RFC 7591):** a public client with the loopback redirect `http://127.0.0.1:53682/` was accepted (HTTP 201, a `client_id` issued). The client was never used to sign in.

The challenge names `scope="https://www.fastmail.com/dev/mcp"`.

## Access levels, and drafts first

Fastmail's consent screen offers three levels, chosen per connection: read-only (search and read mail, contacts and calendars), write (draft replies, move, delete and organise mail, update contacts and calendars) and send. They are chosen on Fastmail's page, not by scope, so Pill's Read-only is held by tool annotations, and `setup_steps` tells the member to pick read-only for a Read-only profile. The sign-in asks for exactly `https://www.fastmail.com/dev/mcp` (the scope the challenge names) and `offline_access` (for refresh), pinned in `auth.remote_mcp_oauth.scopes`.

For Standard, `tips` and `setup_steps` recommend write without send, so agents prepare drafts the member sends. `safety_notes` say to save a draft and show it, send only when the member asks to send that message, and treat mail content as untrusted.

## Privacy and safety

- **No telemetry, no webhooks.** Nothing is installed or run locally, Pill registers no inbound endpoint, and no event is pushed to Pill: every call is a request the hub makes to the server above.
- **Network.** `permissions.network` lists only the hosts the server and its sign-in use: `api.fastmail.com`.
- **Updates.** The server is hosted and changes on the vendor's schedule. Its tool list is read live at every connection; Pill pins no version.

## Triggers

None yet. Fastmail does not name its tools.

- **Looked at 2026-12-26, signed out:** its help article says what a client may do (search and read mail, contacts and calendars) and names no tool, argument or answer.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Known gaps

- The signed-in `tools/list` and its annotations have not been read yet; that needs a Fastmail account. `quick_examples` sends agents to the live tool list rather than naming tools.
