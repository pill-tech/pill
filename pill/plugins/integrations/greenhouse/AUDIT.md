# Audit: Greenhouse (`dev.pill.greenhouse`)

Audited 2026-12-18. The checks below are unauthenticated: no Greenhouse account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Greenhouse's own hosted MCP server (open beta) |
| Address | `https://mcp.greenhouse.io/mcp` (Streamable HTTP) |
| Publisher | Greenhouse (greenhouse.com) |
| Documentation | https://support.greenhouse.io/hc/en-us/articles/52096319906971-Set-up-Greenhouse-MCP-with-supported-AI-tools (HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Greenhouse |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

Greenhouse documents two addresses: `https://mcp.greenhouse.io/mcp` for Claude on the web and Google Antigravity, and `https://mcp.us.greenhouse.io/mcp` for Claude Code and ChatGPT; its security FAQ says the server is hosted in the US. Both answered the same way below, each naming itself as its `resource`. The manifest uses the first, Greenhouse's general address.

## Live checks (2026-12-18 UTC)

For both addresses:

- `POST .../mcp` (`initialize`, no token) and `GET` return **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://<host>/.well-known/oauth-protected-resource/mcp"`.
- **RFC 9728** (path form, HTTP 200): `resource` the server's address exactly, `authorization_servers` `["https://auth.greenhouse.io"]`, `scopes_supported` `["greenhouse:mcp_client"]`.
- **RFC 8414** `GET https://auth.greenhouse.io/.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://auth.greenhouse.io`, `authorization_endpoint` `/authorize`, `token_endpoint` `/token`, `registration_endpoint` `/register`, `client_id_metadata_document_supported` `true`, `code_challenge_methods_supported` `["S256"]`.

Greenhouse's Harvest v3 authentication page says dynamically registered clients are always public clients (`token_endpoint_auth_method: none`, no secret) and prove each sign-in with PKCE. `permissions.network` lists `mcp.greenhouse.io` and `auth.greenhouse.io`.

## Sign-in and the redirect address

Every AI tool connecting to Greenhouse needs a Site Admin to add it under Dev Center, MCP Access, Clients, with a redirect URL pattern (a regular expression). So the manifest pins one loopback address, `http://127.0.0.1:51132/callback`, and `setup_steps` print the exact pattern for the Site Admin: `^http://127\.0\.0\.1:51132/callback$`. Nothing listens there: the member pastes the address the browser lands on back into Pill.

## Access levels

Greenhouse's one OAuth scope can't narrow a grant; a Site Admin chooses what connections may reach on the MCP Access page, and that choice is a ceiling for everyone. With nothing saved, Greenhouse's default is read-only (applications, candidates, job interview stages, jobs, rejection reasons, scorecards and users). Its documentation doesn't say whether tools carry `readOnlyHint` annotations.

- **Read-only**: `read_only_enforcement` `tool_annotations`. Pill lists and calls only tools Greenhouse marks read-only and not destructive. If Greenhouse marks none, Read-only reaches nothing.
- **Standard**: whatever the Site Admin turned on, within the person's own Greenhouse permissions. The safety notes require confirmation before a stage move, rejection, hire, candidate edit, note or scorecard, since a rejection can email the candidate.
- No `admin` level.

## Access and data

- Plans: Core, Plus and Pro (not the legacy Essential, Advanced or Expert tiers).
- Each person signs in with their own Greenhouse account; after the Site Admin changes scopes, people sign in again.
- Candidate records hold personal data; the safety notes keep agents to what a task needs.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Greenhouse itself. No program runs on any node, and the redirect is a loopback address.
- **Webhooks.** None. Triggers are the hub's own calls (Triggers, below).
- **Telemetry.** None of Pill's.

## Open-source alternatives considered

Greenhouse publishes no open-source MCP server. Community servers use Harvest API credentials an admin creates, which give agents an organization-wide grant instead of each person's own. Rejected.

## Triggers

Read from Greenhouse's own public plugin for this server (https://github.com/grnhse/greenhouse-skills at `878fb4ffbd8c1978be3314bec6c1c6da7f9884ca`: `tool_catalog.json`, `docs/data-model.md`, `docs/failure-states.md`, `skills/daily-brief`) and the Harvest v3 reference, 2026-12-26. Not yet run against a live account.

| Trigger | Call | Every | Reads |
|---|---|---|---|
| `applications.new` | `list_applications` `{prospect: false, per_page: 100, fields}` | 120 s | `data`, by `id` |
| `applications.stage_changed` | `list_applications` `{job_ids: [job], prospect: false, per_page: 250, fields}` | 300 s | `data`, by `id`: `status`, `stage_name`, `job_interview_stage_id` |

- **What is proven how.** The tool's name and `read_only: true` ("as the server declares" it), every argument, and `{"data": []}` for nothing found are in the plugin. The values of `status` and newest first (by `id`) are from Harvest v3.
- **Only the fields asked for.** `fields` names ids, the stage, the status and dates: no name, contact detail, note or answer of a candidate's reaches an event.
- **No `cursor`, no date.** Upstream drops every other argument when `cursor` is sent, and rows come by `id`, not by when they changed.
- **An old application may look new.** If more rows leave the list than have come in since the first poll (deleted ones, or a job the member can no longer see), older ones from past the first page move up, and `applications.new` may pass them on.
- **A busy job.** The 250 newest applications of one job are compared. An older one is not seen.
- **Pace.** Harvest counts requests in 30-second windows, shared with the organization's other integrations. A `429` is waited out.

## Re-audit

Re-check both addresses and their metadata, whether Greenhouse adds a region (it is US-only today), and, in a signed-in `tools/list`, whether tools carry `readOnlyHint` annotations.
