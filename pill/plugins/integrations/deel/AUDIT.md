# Audit: Deel (`dev.pill.deel`)

Audited 2026-12-18. The checks below are unauthenticated: no Deel account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Deel's own hosted MCP server (`deel-mcp` 1.0.0) |
| Address | `https://api.letsdeel.com/mcp` (Streamable HTTP, JSON-RPC 2.0) |
| Publisher | Deel (deel.com) |
| Documentation | https://developer.deel.com/mcp/introduction (HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Deel |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

## Live checks (2026-12-18 UTC)

- `POST https://api.letsdeel.com/mcp` (`initialize`, no token) returns **HTTP 200**: `protocolVersion` `2025-06-18`, `serverInfo` `deel-mcp` 1.0.0. Deel answers a handful of public tools without a sign-in. `tools/list` in that session returned 8 tools (`eor_employment_cost_batch`, `eor_employment_cost_calculate`, `hiring_insights_employment_comparison_list`, `hiring_insights_eor_cost_calculate`, `hiring_insights_salary_calculate`, `hiring_insights_summary_get`, `hiring_insights_take_home_pay_calculate`, `retrieveAtsJobPostingsByOrganization`), every one annotated `readOnlyHint: true`, `destructiveHint: false`. Deel annotates its tools.
- **RFC 9728** `GET https://api.letsdeel.com/.well-known/oauth-protected-resource/mcp` returns **HTTP 200**: `resource` `https://api.letsdeel.com/mcp` exactly, `authorization_servers` `["https://api.letsdeel.com"]`, and Deel's `*:read` / `*:write` scopes. The root form answers 404, and the hub reads the path form, as RFC 9728 has it.
- **RFC 8414** `GET https://api.letsdeel.com/.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://api.letsdeel.com`, `authorization_endpoint` `/oauth/authorize`, `token_endpoint` `/oauth/tokens`, `registration_endpoint` `/oauth/register`, `client_id_metadata_document_supported` `true`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["none"]`.

Sign-in is a public client registered on the fly (RFC 7591) with PKCE `S256`. Deel's personal access tokens are not used. `permissions.network` lists `api.letsdeel.com` alone.

## Access levels

Deel's scopes split reads from writes per area, and its tools are annotated, so Read-only is held both ways (`read_only_enforcement` `both`):

| Level | Scopes asked for |
|---|---|
| Read-only | `people:read`, `contracts:read`, `organizations:read`, `groups:read`, `legal-entity:read`, `time-off:read`, `timesheets:read`, `time-tracking:read`, `worker:read`, `profile:read`, `jobs:read`, `candidates:read`, `ats:read`, `job-architecture:read`, `tasks:read`, `milestones:read`, `benefits:read`, `compensation-management:read`, `it-assets:read` |
| Standard | the Read-only scopes, plus `time-off:write`, `tasks:write`, `ats.applications.notes:write`, `profile:write` |

Never asked for, at any level: anything that moves money or binds anyone (`payments:read`, `global-payroll:*`, `on-demand-payroll:*`, `off-cycle-payments:*`, `ic-payment-items:*`, `pay-and-bill:*`, `payment-statements:*`, `invoice:create`, `invoice-adjustments:*`, `withdrawals:read`, `treasury-vendorbill:write`, `contracts:write`, `adjustments:write`, `milestones:write`), payslips, accounting, immigration and I-9 records, webhooks (`webhooks:*`), and token minting (`tokens:*`, `public-token:write`). Every scope asked for is in Deel's `scopes_supported`. No `admin` level.

Timesheets and tracked time stay read-only too. Deel's API documentation says approved timesheets are queued for the next payment cycle (`POST /rest/timesheets/{id}/reviews`, under `timesheets:write`), and that shifts recorded through time tracking on payroll contracts are exported to payroll and paid with it (`time-tracking:write`). So `timesheets:write` and `time-tracking:write` are never asked for: no agent can submit, approve or decline paid time. Milestone reviews (`milestones:write`) release contractor payments and are left out for the same reason.

## Access and data

- Deel asks for an account with API access. Organization tools need organization-level scopes, worker tools a worker sign-in; each person signs in as themselves.
- Worker, contract and compensation records are personal and sensitive; the safety notes keep agents to what a task needs, and cost or salary figures are quoted as Deel's estimates.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Deel itself. No program runs on any node.
- **Webhooks.** None: `webhooks:*` is never asked for. Triggers are the hub's own calls (Triggers, below).
- **Telemetry.** None of Pill's.

## Open-source alternatives considered

Deel publishes no open-source MCP server of its own. Community servers wrap Deel's REST API with an organization API token. Rejected.

## Triggers

Read from Deel's own MCP tools reference (https://developer.deel.com/mcp/reference/tools-reference) and its REST reference (`GET /rest/contracts`), 2026-12-26. Not yet run against a live account.

| Trigger | Call | Every | Reads |
|---|---|---|---|
| `contracts.changed` | `contract_list`, no arguments | 900 s | `data`, by `id`: `status`, `is_archived`, `termination_date` |

- **What is proven how.** The tools reference shows this very call, `"arguments": {}`, and an answer whose text is `{"data": [{"id", "title", ...}]}`. The three watched fields are from REST; Deel says each tool maps to an API operation. If the tool leaves them out, nothing would ever fire: check them against the first signed-in answer.
- **The first 50 contracts.** That is REST's default page, in no stated order. `limit`, `statuses` and `sort_by` are published for REST alone, so none is sent. An organization with more is watched only in part, and a contract that enters or leaves the page reads as `added` or `removed`; the trigger says so.
- **Not time off, yet.** `timeoff_request_list` lists requests "for a profile", and the argument that names the profile is not published.
- **Pace.** Deel allows 5 requests a second for an organization, shared by all of its tokens.
- The hub calls it only if the signed-in `tools/list` marks it `readOnlyHint: true`.

## Re-audit

Re-check the endpoints and metadata, the scope list (a new scope needs a decision before it is asked for) and, in a signed-in `tools/list`, that the organization and worker tools carry annotations as the public ones do.
