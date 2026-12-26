# Audit: Workable (`dev.pill.workable`)

Audited 2026-12-18. The checks below are unauthenticated: no Workable account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Workable's own hosted MCP server |
| Address | `https://mcp.workable.com/mcp` (Streamable HTTP, stateless JSON, no SSE) |
| Publisher | Workable (workable.com) |
| Documentation | https://help.workable.com/hc/en-us/articles/39415735712407-Using-the-Workable-MCP-server-to-connect-to-AI-assistant and https://workable.readme.io/reference/workable-mcp-server (both HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Workable |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

## Live checks (2026-12-18 UTC)

- `POST https://mcp.workable.com/mcp` (`initialize`, no token) returns **HTTP 401** with `WWW-Authenticate: Bearer resource_metadata="https://mcp.workable.com/.well-known/oauth-protected-resource", scope="r_candidates w_candidates r_jobs w_jobs r_offers w_offers r_requisitions w_requisitions w_comments r_account w_departments w_members r_employees w_employees r_timeoff w_timeoff r_time_tracking w_time_tracking r_reviews w_reviews r_reports r_surveys w_surveys"`. `GET` returns 405 ("SSE streaming not supported").
- **RFC 9728** (root and path form, HTTP 200): `resource` `https://mcp.workable.com/mcp` exactly, `authorization_servers` `["https://mcp.workable.com"]`, the same 23 scopes.
- **RFC 8414** `GET https://mcp.workable.com/.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://mcp.workable.com`, `authorization_endpoint` `https://workable.com/oauth/authorize`, `token_endpoint` `https://workable.com/oauth/token`, `registration_endpoint` `https://mcp.workable.com/oauth/register`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["none"]`.

Sign-in is a public client registered on the fly (RFC 7591) with PKCE `S256`. `permissions.network` lists `mcp.workable.com` and `workable.com`.

## Tools

Workable documents 94 tools. 55 read (jobs, candidates, offers, requisitions, members, configuration, employees, advanced search, departments and legal entities, events, time off, time tracking, performance). 39 write, among them:

- offer decisions: `approve_offer`, `reject_offer`;
- members: `invite_member`, `update_member`, `enable_member`, `delete_member` (a deactivation that revokes access);
- departments: `create_department`, `update_department`, `delete_department` (with `force`, even with data), `merge_department`;
- reviews: `mark_review_task_ready` (documented as a point of no return), `submit_review`, `share_review`, `sign_review` (documented as final), `create_review_cycle_template`, `update_review_form` (replaces the whole form);
- candidates: `create_candidate`, `move_candidate`, `relocate_candidate` (removes the candidate from the source job), `disqualify_candidate`, `update_candidate` and `update_candidate_tags` (replace tags wholesale), comments, ratings;
- requisitions, time off (`create_timeoff_request`, `update_timeoff_approval`) and time tracking.

## Access levels: a strict allowlist of permissions

Workable's scopes split reads (`r_*`) from writes (`w_*`), so the grant itself is the allowlist:

| Level | Scopes asked for |
|---|---|
| Read-only | `r_candidates`, `r_jobs`, `r_offers`, `r_requisitions`, `r_account`, `r_employees`, `r_timeoff`, `r_time_tracking`, `r_reviews`, `r_reports`, `r_surveys` |
| Standard | the Read-only scopes, plus `w_candidates`, `w_comments`, `w_timeoff`, `w_time_tracking` |

- `w_offers`, `w_members`, `w_departments`, `w_reviews`, `w_surveys` and `w_requisitions` are never asked for, at any level: offer approvals and rejections, member changes and deactivation, department deletes and merges, review signing and submission, survey writes and requisition approvals stay out of reach. `w_employees` is left out too: employee record edits are HR's own. `w_jobs` is left out as well: none of the 39 documented write tools creates, edits or publishes a job, and a job write would be public-facing on the careers page, so Pill doesn't ask for a permission it can't name a use for.
- `read_only_enforcement` is `both`: a Read-only sign-in asks for the `r_*` scopes alone, the hub checks the token was granted no more, and it lists and calls only tools Workable marks `readOnlyHint: true` and not destructive. Workable's documentation doesn't say whether tools carry annotations; if none do, Read-only reaches nothing rather than something that writes.
- No `admin` level.

## Access and data

- Every customer on a paid Workable plan has the server. Each person signs in as themselves and sees only what their own Workable account may.
- Every tool but `get_accounts` takes an `account` (the subdomain `get_accounts` returns).
- Candidate, employee, time-off and review records hold personal data; the safety notes keep agents to what a task needs.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Workable itself. No program runs on any node.
- **Webhooks.** None. No triggers yet (Triggers, below).
- **Telemetry.** None of Pill's.

## Open-source alternatives considered

Workable publishes no open-source MCP server. Community servers wrap Workable's API with an account-wide access token. Rejected.

## Triggers

None yet. `get_candidates` is documented, and needs `account` (https://workable.readme.io/reference/workable-mcp-server). Not published: the names of its job and date arguments. With `account` alone the oldest candidates come first, so it is no feed. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-check the endpoints, the scope list (a new `w_*` scope needs a decision before it is asked for), the tool list, and, in a signed-in `tools/list`, whether tools carry `readOnlyHint` annotations.
