# Audit: Cal.com (`dev.pill.cal-com`)

Audited 2026-12-18. The checks below are unauthenticated: no Cal.com account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Cal.com's own hosted MCP server |
| Address | `https://mcp.cal.com/mcp` (Streamable HTTP) |
| Publisher | Cal.com (cal.com) |
| Documentation | https://cal.com/docs/mcp-server (HTTP 200); server card https://cal.com/.well-known/mcp/server-card.json |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: the hosted service Cal.com runs |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

Cal.com also publishes a self-hostable server (`@calcom/cal-mcp` on npm, 0.0.6 at audit; its registry entry names no repository or license). Pill connects to the hosted service, not to that package, so the badge and license describe the hosted server Cal.com runs; nothing of the package is installed or pinned.

## Live checks (2026-12-18 UTC)

- `POST https://mcp.cal.com/mcp` (`initialize`, no token) and `GET` return **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.cal.com/.well-known/oauth-protected-resource/mcp"`.
- **RFC 9728** (path form, HTTP 200): `resource` `https://mcp.cal.com/mcp` exactly, `authorization_servers` `["https://mcp.cal.com"]`.
- **RFC 8414** `GET https://mcp.cal.com/.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://mcp.cal.com`, `authorization_endpoint` `/oauth/authorize`, `token_endpoint` `/oauth/token`, `registration_endpoint` `/oauth/register`, `revocation_endpoint` `/oauth/revoke`, `client_id_metadata_document_supported` `true`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["none"]`.

Sign-in is a public client registered on the fly (RFC 7591) with PKCE `S256`; no API key. `permissions.network` lists `mcp.cal.com` alone.

## Tools and access levels

Cal.com documents about 91 tools: reads across event types, bookings, schedules, availability, busy times, calendars, contacts, teams, organizations and routing forms; writes that create, reschedule, cancel or confirm bookings, edit event types and schedules, manage contacts, team and organization memberships and attributes, edit routing forms; and `call_business_to_book`, `book_online` and `record_service_request`, which reach businesses listed on Cal.com's Discover.

The scopes Cal.com names (`EVENT_READ`, `EVENT_WRITE`, `CONTACT_READ`, `CONTACT_WRITE`, ...) aren't advertised in its metadata, and its documentation doesn't say whether tools carry `readOnlyHint` annotations. So:

- **Read-only**: `read_only_enforcement` `tool_annotations`. Pill lists and calls only tools Cal.com marks read-only and not destructive. If none are marked, Read-only reaches nothing.
- **Standard**: every tool the person's Cal.com role allows. Bookings, reschedules and cancellations send Cal.com's emails and calendar updates to attendees; the safety notes require confirmation, and forbid the Discover booking tools without the member's explicit approval.
- No `admin` level.

## Access and data

- Any Cal.com account. Cal.com checks the person's role in each team on every call.
- Bookings, attendees and contacts hold personal data; the safety notes keep agents to what a task needs.
- `exclude_terms` keep it off cron and timed-job tasks; its tags say "meeting scheduling" and "interview scheduling" whole, never "scheduling" alone.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Cal.com itself. No program runs on any node.
- **Webhooks.** None. Cal.com's MCP event polling and signed event deliveries are not used. What Pill polls is under Triggers.
- **Telemetry.** None of Pill's.

## Triggers

None yet. Cal.com names its tools and not their arguments or answers.

- **Looked at 2026-12-26, signed out:** its MCP page lists `get_bookings` "with optional filters", named nowhere, and shows no answer. The package it publishes (`@calcom/cal-mcp` 0.0.6) has other tools. Its MCP Events beta is not used: `events/poll` is no tool, and Cal.com says a first poll makes it create a webhook.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Open-source alternatives considered

Cal.com's self-hostable server runs locally with an organization-wide API key (`CAL_API_KEY`) and is fetched with a package runner on every start, which Pill never uses as a command; its registry entry names no source or license to audit. The hosted server signs each person in as themselves. Kept as the hosted server.

## Re-audit

Re-check the endpoints and metadata (advertised scopes would let Read-only be held by scopes too), whether the self-hostable package publishes its source and license, and the tool annotations in a signed-in `tools/list`.
