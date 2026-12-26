# Audit: Ashby (`dev.pill.ashby`)

Audited 2026-12-18. The checks below are unauthenticated: no Ashby account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Ashby's own hosted MCP server (beta) |
| Address | `https://mcp.ashbyhq.com/mcp/v1` (Streamable HTTP) |
| Publisher | Ashby (ashbyhq.com) |
| Documentation | https://docs.ashbyhq.com/ashby-mcp-server-beta (HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Ashby |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

## Live checks (2026-12-18 UTC)

- `POST https://mcp.ashbyhq.com/mcp/v1` (`initialize`, no token) returns **HTTP 401** with `WWW-Authenticate: Bearer resource_metadata="https://mcp.ashbyhq.com/.well-known/oauth-protected-resource", scope="openid mcp offline_access"`. `GET` returns 405.
- **RFC 9728** metadata (root and path form, both HTTP 200): `resource` `https://mcp.ashbyhq.com/mcp/v1` (the server's address exactly), `authorization_servers` `["https://mcp-auth.ashbyhq.com/oidc"]`, `scopes_supported` `openid`, `mcp`, `offline_access`, `bearer_methods_supported` `["header"]`.
- **RFC 8414** `GET https://mcp-auth.ashbyhq.com/.well-known/oauth-authorization-server/oidc` returns **HTTP 200**: `issuer` `https://mcp-auth.ashbyhq.com/oidc` (exactly the one named), `authorization_endpoint` `/oidc/auth`, `token_endpoint` `/oidc/token`, `registration_endpoint` `/oidc/reg` (RFC 7591 dynamic registration), `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` includes `none`.

Sign-in therefore needs no app of the member's own: the hub registers a public client with PKCE `S256` and the RFC 8707 `resource`. `permissions.network` lists `mcp.ashbyhq.com` and `mcp-auth.ashbyhq.com`.

## Tools and why Pill offers Read-only alone

Ashby documents 17 tools. Twelve read: `search_records_by_name`, `filter_records`, `describe_object_fields`, `get_record_details`, `get_candidate`, `get_upcoming_interviews`, `get_interview_details`, `get_interview_plan`, `get_submitted_feedback`, `get_job_pipeline`, `get_pending_tasks`, `search_product_docs`. Five write or send: `create_candidate`, `add_note_to_candidate`, `change_application_stage`, `consider_candidate_for_job` and `submit_mcp_feedback`. Ashby says more write tools will follow.

`change_application_stage` can archive an application. Ashby's documentation says that archiving cancels the application's upcoming scheduled interviews by default, closes unscheduled interview requests, runs the Archived stage's automatic activities and still sends the candidate any automated archive email. No confirmation step is documented for it.

Ashby's one OAuth scope (`mcp`) can't narrow a grant to reads, and its documentation doesn't say whether tools carry `readOnlyHint` annotations. So:

- `runtime.capability_tiers` is `["read_only"]`: Pill offers no level that could call a write tool.
- `read_only_enforcement` is `tool_annotations`: Pill lists and calls only tools Ashby marks `readOnlyHint: true` and not `destructiveHint: true`. If Ashby marks none, a Read-only grant reaches nothing rather than something that writes.
- A Standard level can be added once a grant can leave out single tools by name; until then Ashby stays read-only.

## Access and data

- Plans: Foundations, Legacy Plus, Plus and Enterprise; not Analytics-only organizations. An Organization Admin turns the server on under Admin, Organization Setup, Opt-In Features.
- Each person signs in as themselves and inherits their own Ashby permissions.
- Rate limits: 120 requests a minute per token, and 120 tool-budget units a minute per person and organization.
- Candidate records hold personal data (resumes, contact details, feedback, emails, texts, notes). The safety notes hold agents to reading only what a task needs and copying none of it elsewhere without the member's approval.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Ashby itself. No program runs on any node.
- **Webhooks.** None. No triggers yet (Triggers, below).
- **Telemetry.** None of Pill's. Ashby's own handling of queries isn't documented beyond being scoped to the person's session and permissions.

## Open-source alternatives considered

Ashby publishes no open-source MCP server or CLI of its own. Community servers wrap Ashby's public API with an organization-wide API key, which would give every agent the key holder's access instead of each person's own. Rejected.

## Triggers

None yet. `get_upcoming_interviews` and `get_job_pipeline` are listed (https://docs.ashbyhq.com/ashby-mcp-server-beta), with no arguments and no answer, and Ashby warns that both may change. `get_job_pipeline` counts candidates at each stage, so it cannot say who moved. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-check the endpoints and metadata, the tool list (Ashby says it will grow) and, in a signed-in `tools/list`, whether tools carry `readOnlyHint` annotations.
