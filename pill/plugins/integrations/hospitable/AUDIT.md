# Hospitable: audit

Audited 2026-12-18. Every endpoint below was read live from a clean cloud sandbox, signed out.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.hospitable.com/mcp` (Hospitable's own hosted server) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to install; the hub calls the hosted server itself (`hub_direct`), `no_auto_update: true` |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE (S256), dynamic client registration; Host, Professional or Mogul plan |
| Levels | `read_only` and `standard`; Read-only held by tool annotations (`read_only_enforcement: "tool_annotations"`) |
| Category | `business_finance` / `marketing_web_customers` |

Hospitable's help article "Connect an AI Agent to Hospitable Using MCP" (`https://help.hospitable.com/en/articles/14424057-connect-an-ai-agent-to-hospitable-using-mcp`, HTTP 200) gives the server URL and lists its tools: properties, reservations, calendars and pricing, payouts and transactions, owner statements, tasks, reviews, the property Knowledge Hub, and messaging. It also says: "Messages sent through MCP are delivered to guests immediately."

### Sign-in, verified live (2026-12-18)

An unauthenticated MCP `initialize` returns HTTP 401 with a `WWW-Authenticate: Bearer` challenge naming its metadata at `https://mcp.hospitable.com/.well-known/oauth-protected-resource/mcp`.

- **Protected resource metadata (RFC 9728):** HTTP 200, `resource` `https://mcp.hospitable.com/mcp`, `authorization_servers` `["https://mcp.hospitable.com/mcp"]`, `scopes_supported` `["mcp:use"]`.
- **Authorization server metadata (RFC 8414):** `https://mcp.hospitable.com/.well-known/oauth-authorization-server/mcp`, HTTP 200, `issuer` `https://mcp.hospitable.com/mcp` (matches exactly), authorization endpoint `https://mcp.hospitable.com/mcp/authorize`, token endpoint `https://auth.hospitable.com/oauth/token`, registration endpoint `https://mcp.hospitable.com/mcp/oauth/register`, `code_challenge_methods_supported` `["S256"]`.
- **Dynamic client registration (RFC 7591):** a public client with the loopback redirect `http://127.0.0.1:53682/` was accepted (HTTP 200, a `client_id` issued). The client was never used to sign in.

The token endpoint is on `auth.hospitable.com`, so `permissions.network` lists that host too.

## Read-only and Standard, because messages send at once

Hospitable has one scope, `mcp:use`, so Read-only is held by tool annotations: only tools annotated `readOnlyHint: true` and never `destructiveHint: true` are listed or called. A public directory that read the server's annotations counts 84 tools, 52 read and 32 that change data. The changing ones include `send-reservation-message`, `send-inquiry-message`, reservation changes and cancellations, owner statement publishing and payment marks, pricing and smart lock actions.

`standard` is the highest level offered, so it is the default grant (every integration defaults to its highest offered level, owner decision 2026-12-21); a member picks Read-only at connect to keep agents from messaging guests. `setup_steps`, `tips` and `safety_notes` say that on Standard a guest message reaches guests right away, and `setup_steps` and `safety_notes` add that it can't be unsent; `setup_note` says a Read-only grant can't message guests. Showing the exact text and sending only after the member confirms is guidance to agents in `safety_notes`, not something Pill enforces: the safeguard Pill holds is the Read-only level, when the member chooses it.

## Privacy and safety

- **No telemetry, no webhooks.** Nothing is installed or run locally, Pill registers no inbound endpoint, and no event is pushed to Pill: every call is a request the hub makes to the server above.
- **Network.** `permissions.network` lists only the hosts the server and its sign-in use: `mcp.hospitable.com`, `auth.hospitable.com`.
- **Updates.** The server is hosted and changes on the vendor's schedule. Its tool list is read live at every connection; Pill pins no version.

## Triggers

None yet. `get-reservations` and `get-reservation-messages` are documented (https://help.hospitable.com/en/articles/14424057-connect-an-ai-agent-to-hospitable-using-mcp). Not published: their arguments and answers, which the server gives through its own `get-tool-schema` once signed in. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Known gaps

- The signed-in `tools/list` has not been read yet; that needs a Hospitable account on a plan with MCP access. The tool names come from Hospitable's help article.
