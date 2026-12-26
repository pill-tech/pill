# Audit: Calendly (`dev.pill.calendly`)

Audited 2026-12-23. The checks below are unauthenticated: no Calendly account was signed in to.

## Upstream and provenance

| | |
|---|---|
| Server | Calendly's own hosted MCP server |
| Address | `https://mcp.calendly.com/` (Streamable HTTP) |
| Publisher | Calendly (calendly.com) |
| Documentation | https://developer.calendly.com/docs/mcp/calendly-mcp-server (HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: the hosted service Calendly runs; "Self-hosting or local deployment is not supported" |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

## Live checks (2026-12-23 UTC)

- `POST https://mcp.calendly.com/` (`initialize`, no token): **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.calendly.com/.well-known/oauth-protected-resource"`, on the server's own origin.
- **RFC 9728** at that address, HTTP 200: `resource` `https://mcp.calendly.com/` exactly, `authorization_servers` `["https://calendly.com/"]`, `scopes_supported` `mcp:contacts:read`, `mcp:contacts:write`, `mcp:notetaker:read`, `mcp:scheduling:read` and `mcp:scheduling:write`.
- **RFC 8414** `https://calendly.com/.well-known/oauth-authorization-server`, HTTP 200: `issuer` `https://calendly.com/`, endpoints `/oauth/authorize`, `/oauth/token` and `/oauth/register`, `token_endpoint_auth_methods_supported` `["none"]`, `code_challenge_methods_supported` `["S256"]`.
- **Registration** (RFC 7591, a public client):

| Redirect or scopes | Answer |
|---|---|
| a hub's own `https://` callback, on a private name too | **HTTP 201**, a client id and no secret |
| `http://localhost:51180/callback` | **HTTP 201** |
| `http://127.0.0.1:51180/` | **HTTP 400** `redirect_uri`: "must start with https in Production." |
| `mcp:scheduling:read` alone | **HTTP 400** `scopes`: "must include all of: mcp:scheduling:read, mcp:scheduling:write" |

- **Authorization** with the `https://` and the `localhost` clients, PKCE `S256` and the `resource`: HTTP 302 to Calendly's log-in.

`permissions.network` lists `mcp.calendly.com` (the server) and `calendly.com` (its sign-in and token endpoint).

## Sign-in

`registration: "dcr"`: a public client registered on the fly, with PKCE `S256`. No API key. Calendly takes no pre-registered client.

`redirect_uri` is left out. The browser comes back to the hub's own `https://` callback. Where the hub has none to offer, Calendly refuses `http://127.0.0.1` and Pill registers `http://localhost:51180/callback` instead: the member then pastes back the address the browser lands on, as the sign-in sheet says.

## Levels: Read-only and Standard

Calendly documents 53 tools (https://developer.calendly.com/docs/mcp/supported-tools, HTTP 200): event types, availability, meetings, invitees and no-shows, booking links, routing forms, organization members and invitations, Notetaker recaps and transcripts, contacts, contact lists and notes, and two that load Calendly's own skills. It says each carries `readOnlyHint`, `destructiveHint` and `idempotentHint`.

- **No `scopes`.** Calendly registers no client for reading alone, so a scope can't hold Read-only. The sign-in asks for the scopes the server lists.
- **Read-only** is `read_only_enforcement` `tool_annotations`: Pill lists and calls only tools Calendly marks read-only and not destructive.
- **Standard**: every tool the person's Calendly role and plan allow.
- No `admin` level.

## Access and data

- Routing forms need a Teams plan or higher; recaps and transcripts need Notetaker on the plan.
- `meetings-create_invitee` and `meetings-cancel_event` email real invitees. No tool reschedules: a move is a cancellation and a new booking. `contacts-delete_contact` is permanent and takes the contacts merged into it. The safety notes ask for confirmation before each.
- Invitees, contacts, notes, recaps and transcripts hold personal data; the safety notes keep agents to what a task needs.
- `exclude_terms` keep it off cron and timed-job tasks; its tags say "meeting scheduling" and "scheduling links" whole, never "scheduling" alone.

## Icon

Calendly's mark from Simple Icons `16.41.0` (no separate licence recorded), in Calendly's blue.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Calendly itself. No program runs on any node.
- **Webhooks.** None. Calendly's webhook subscriptions are not used. What Pill polls is under Triggers.
- **Telemetry.** None of Pill's.

## Triggers

Read from Calendly's list of supported tools and its API reference, 2026-12-26. Not yet run against a live account.

| Trigger | Tool | Every | Reads |
|---|---|---|---|
| `meetings.changed` | `meetings-list_events` `{user, sort: "start_time:desc", count: "100"}` | 300 s | `collection`, told apart by `uri`; watches `status` and `invitees_counter.active` |

- **What is documented.** Calendly lists the tool beside the endpoint it stands for (`GET /scheduled_events`) and says its tools are mapped to that API. The arguments and the answer are that endpoint's (https://developer.calendly.com/api-docs/calendly-api/scheduled-events/list-scheduled-events).
- **Checked against.** A third-party catalog's capture of the server's live `tools/list` (docs.composio.dev, read 2026-12-26) gives the same argument names, and `collection` and `pagination` for the answer. It types `count` as text, as docs.scalekit.com's does, where the API reference has a whole number: the captures are of this server, so it is sent as text.
- **At most 100 meetings**, those that start last. With more, an old one drops off as a new one comes, and reads as `removed`: filter on `change`.
- **Read-only.** The hub calls it only if the signed-in `tools/list` marks it `readOnlyHint: true`. That list was not read: if it is not marked so, the trigger calls nothing and says so.

## Open-source alternatives considered

A search of GitHub (2026-12-23) found no server or command-line tool of Calendly's own, and small community ones over its REST API, the largest `meAmitPatil/calendly-mcp-server` (MIT, 10 stars). Kept as the hosted server.

## Re-audit

Re-check the endpoints and metadata, the registration rules (a client for reading alone would let Read-only be held by scopes too), the tool list, and the annotations in a signed-in `tools/list`.
