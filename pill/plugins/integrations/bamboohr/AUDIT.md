# Audit: BambooHR (`dev.pill.bamboohr`)

Audited 2026-12-23. The checks below are unauthenticated: no BambooHR account was used, so no sign-in was completed and no signed-in `tools/list` was read.

## Upstream and provenance

| | |
|---|---|
| Server | BambooHR's own hosted MCP server (beta) |
| Address | `https://{subdomain}.bamboohr.com/api/mcp` (Streamable HTTP), one per company |
| Publisher | BambooHR (bamboohr.com) |
| Documentation | https://documentation.bamboohr.com/docs/mcp-server |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-BambooHR-MCP`: closed source, run by BambooHR |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

`icon.svg` is the mark BambooHR serves as its site icon, in its green (`#00A03C`), scaled to a 24-unit box without the tile.

## Live checks (2026-12-23 UTC, `demo.bamboohr.com`)

- `POST https://demo.bamboohr.com/api/mcp` with no token returns **HTTP 401**, `WWW-Authenticate: Bearer` with `resource_metadata="https://demo.bamboohr.com/.well-known/oauth-protected-resource/api/mcp"`.
- **RFC 9728** at that address (HTTP 200): `resource` `https://demo.bamboohr.com/api/mcp` exactly, `authorization_servers` `["https://demo.bamboohr.com"]`.
- **RFC 8414** `GET https://demo.bamboohr.com/.well-known/oauth-authorization-server` (HTTP 200):
  - `issuer` `https://demo.bamboohr.com`
  - `authorization_endpoint` `https://demo.bamboohr.com/authorize.php?request=authorize&v=2`
  - `token_endpoint` `https://demo.bamboohr.com/token.php?request=token`
  - `token_endpoint_auth_methods_supported` `["client_secret_post", "client_secret_basic", "private_key_jwt", "none"]`
  - `code_challenge_methods_supported` `["S256"]`
  - no `registration_endpoint`; `client_id_metadata_document_supported` `true`
- Every scope below is in the RFC 8414 `scopes_supported`. The RFC 9728 list names the `.write` form alone for several (`employee.write`, not `employee`).

Every address the sign-in uses is on the company's own subdomain.

## The company's address

The subdomain is typed by the member, so it is held in four places:

| where | what is held |
|---|---|
| Manifest | The typed name is the host's first label alone, before the fixed `bamboohr.com`; `permissions.network` names `*.bamboohr.com`; the field is required and its `pattern` takes one DNS label |
| Saving a profile, and every call | One lowercase DNS label of 1 to 63 letters, digits and `-`; no `.`, `@`, `:`, `/`, `?`, `#`, space, upper case, non-ASCII or `xn--`. The finished address is parsed again and must be `https` to exactly `<subdomain>.bamboohr.com`, no user and no port |
| Sign-in | The sign-in server and each of its endpoints must be on that same address. Another company's subdomain is refused, though `*.bamboohr.com` covers it |
| Tokens | A sign-in belongs to the address it was made for. Changing the subdomain signs the profile out at once, and a sign-in under way for the old one is refused: its access token, refresh token and client secret are never sent to the new address |

## Sign-in: the member's own app

BambooHR's documentation says to create an application in its Developer Portal (https://developers.bamboohr.com/home/applications), with no pre-registration, and that dynamic client registration is not supported. It gives the app a client ID and secret.

| key | value | why |
|---|---|---|
| `auth.fields[client_id]` | text, `code` | not secret: kept on the profile |
| `auth.secrets[client_secret]` | text | sealed in the hub's key store |
| `remote_mcp_oauth.registration` | `byo_client` | no dynamic registration upstream |
| `remote_mcp_oauth.redirect_uri` | `http://localhost:51134/callback` | BambooHR compares it exactly; nothing has to listen there, the member pastes the address back |
| `remote_mcp_oauth.token_endpoint_auth_method` | `client_secret_post` | as BambooHR's OAuth guide sends it, and listed in its metadata |

Client ID metadata documents: the metadata says they are supported, and the documentation does not mention them. Not used here; worth trying once the documentation covers it.

A BambooHR admin must also enable the AI Connectors app (Settings, Apps). BambooHR says it applies to its Claude and ChatGPT connectors now and is being extended to every client.

Not checked, for want of an account: that the Developer Portal takes an `http://localhost` redirect URI, and which scopes a new app may ask for.

## Access levels

`read_only_enforcement` is `oauth_scopes`: a Read-only sign-in asks for no write scope, and one granted more than it asked for is refused.

- **Read-only**: `mcp`, `offline_access`, `company:info`, `employee`, `employee_directory`, `employee:job`, `employee:name`, `employee:contact`, `employee:custom_fields`, `employee:management`, `employee:file`, `company_file`, `field`, `report`, `insights`, `time_off`, `time_off:policies`, `time_off:requests`, `holidays`, `goal`, `hiring:job_openings`, `hiring:applications`, `global_employment`.
- **Standard** adds `employee.write`, `time_off.write`, `time_off:requests.write`, `goal.write` and `hiring:applications.write`. BambooHR's documentation lists these write tools: `update_employee`, `create_time_off_request`, `update_time_off_request_status`, creating, updating, closing and reopening goals, goal comments, and `create_application_comment`. `delete_goal` and `delete_goal_comment` are permanent. The safety notes require confirmation.
- Never asked for: pay, payroll, benefits, bank, Social Security number, identification, demographic, dependent, vaccination, `sensitive_employee`, user or access-level scopes.
- No `admin` level.

## Access and data

- Each member signs in as themselves and reaches only what their BambooHR access level allows.
- BambooHR leaves out fields and people the member may not see, often without saying so; the safety notes tell agents not to read an empty answer as "none".
- Employee, time off, goal and applicant records are personal and sensitive; the safety notes keep agents to what a task needs.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls BambooHR itself. No program runs on any node.
- **Webhooks.** None. Triggers are the hub's own calls (Triggers, below).
- **Telemetry.** None of Pill's.

## Open-source alternatives considered

BambooHR publishes no open-source MCP server that its documentation names. Its other way in, an API key, carries every permission of the person who made it, with no scopes to narrow it to reading, so nothing built on one was considered.

## Triggers

Read from BambooHR's own MCP page (https://documentation.bamboohr.com/docs/mcp-server, which gives tool names "exactly as they appear in an MCP client") and its REST reference (https://documentation.bamboohr.com/reference/list-employees), 2026-12-26. Not yet run against a live account.

| Trigger | Call | Every | Reads |
|---|---|---|---|
| `employees.changed` | `list_employees`, no arguments | 900 s | `data`, by `employeeId`: `status`, `jobTitleName` |

- **What is proven how.** The tool's name, its type (Read), `_restrictedFields` and `meta.total` are on the MCP page. That no argument is required, `data` and the fields of an employee are from the REST page of the same operation: check them against the first signed-in answer.
- **The first 250 employees.** That is the endpoint's page, no order is stated for it, and a poll reads one page. A bigger company is watched only in part; the trigger says so.
- **Not time off, yet.** `list_time_off_requests` is a listed tool, but its date arguments are published for REST alone.
- **Never `photoUrl`.** It is a signed address that changes by itself, so it is not a watched field.
- The hub calls it only if the signed-in `tools/list` marks it `readOnlyHint: true`; the page says Read, not the mark itself.

## Re-audit

Re-check the metadata, the scope names, the write tools and whether BambooHR documents client ID metadata documents. With an account: the redirect URI, a Read-only sign-in's granted scopes and a signed-in `tools/list`.
