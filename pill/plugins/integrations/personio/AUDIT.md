# Audit: Personio (`dev.pill.personio`)

Audited 2026-12-18. The checks below are unauthenticated: no Personio account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Personio's own hosted MCP server (beta) |
| Address | `https://app.personio.com/mcp` (Streamable HTTP), the same for every company |
| Publisher | Personio (personio.com) |
| Documentation | https://support.personio.de/hc/en-us/articles/38314656674333-Set-up-the-Personio-MCP-server and https://support.personio.de/hc/en-us/articles/41119490489757-Summary-of-Personio-MCP-tools |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Personio |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

Personio's help center refuses scripted requests (HTTP 403 at audit); its setup and tool articles were read as published. Personio says the beta's company-specific addresses (`https://<company>.app.personio.com/mcp`) and old client ID are no longer supported.

## Live checks (2026-12-18 UTC)

- `POST https://app.personio.com/mcp` (`initialize`, no token) and `GET` return **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://app.personio.com/.well-known/oauth-protected-resource/mcp"`.
- **RFC 9728** (path and root form, HTTP 200): `resource` `https://app.personio.com/mcp` exactly, `authorization_servers` `["https://login.personio.com/"]`, `scopes_supported` `openid`, `offline_access`, `mcp:access`.
- **RFC 8414** `GET https://login.personio.com/.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://login.personio.com/` (exactly the one named, trailing slash and all), `authorization_endpoint` `/authorize`, `token_endpoint` `/oauth/token`, `code_challenge_methods_supported` `["S256", "plain"]` (PKCE `S256` is used), `token_endpoint_auth_methods_supported` includes `none`. **No `registration_endpoint`**: there is no dynamic registration.

`permissions.network` lists `app.personio.com` and `login.personio.com`.

## Sign-in: the person's own client ID

Personio gives each person an OAuth client ID under Personal settings, Personio MCP, with no client secret, and allows a fixed list of callback addresses. Pill uses one of them that is a loopback address with a path, `http://localhost:5000/callback`, which nothing has to listen on: the person pastes the address the browser lands on back into Pill.

| key | value | why |
|---|---|---|
| `auth.fields[client_id]` | text, `code` | not secret: a public client ID, kept on the profile |
| `remote_mcp_oauth.registration` | `byo_client` | no dynamic registration upstream; Personio issues the client ID |
| `remote_mcp_oauth.redirect_uri` | `http://localhost:5000/callback` | on Personio's allowed list, matched exactly |
| `remote_mcp_oauth.token_endpoint_auth_method` | `none` | a public client with PKCE; Personio says no secret is needed |

## Access levels

Personio lists 16 read tools (employees, own profile, employments, attribute schema, compensation, absences, own absence balances, absence types, performance reviews and feedback, work anniversaries, departments, teams, workplaces, recruiting positions, applications and applicants) and one write tool, Create absence request, which needs an admin to turn on write access (off by default). Its one MCP scope (`mcp:access`) can't narrow a grant, and its documentation doesn't say whether tools carry annotations. So:

- **Read-only**: `read_only_enforcement` `tool_annotations`. Pill lists and calls only tools Personio marks read-only and not destructive. If none are marked, Read-only reaches nothing.
- **Standard**: adds Create absence request where the admin allowed writes. The safety notes require confirmation.
- No `admin` level.

## Access and data

- A Personio admin turns on Personio MCP and chooses what it may reach. Each person signs in as themselves and sees only what their own permissions allow.
- Employee, compensation, absence, review and applicant records are personal and sensitive; the safety notes keep agents to what a task needs and to the member who asked.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Personio itself. No program runs on any node.
- **Webhooks.** None. No triggers yet (Triggers, below).
- **Telemetry.** None of Pill's.

## Open-source alternatives considered

Personio publishes no open-source MCP server. Community servers use company API credentials, an organization-wide grant. Rejected.

## Triggers

None yet. Personio names settings (`Read absences`) and says each matches one in Personio, not a tool (https://support.personio.de/hc/en-us/articles/41119490489757). It also asks that scheduled reads use its API instead and may slow scripted use, so ask whether a trigger belongs here at all. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-check the endpoints and metadata, the allowed callback list (the pinned address must stay on it), the tool list and, in a signed-in `tools/list`, whether tools carry `readOnlyHint` annotations.
