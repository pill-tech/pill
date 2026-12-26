# Audit: Gusto (`dev.pill.gusto`)

Audited 2026-12-23. The checks below are unauthenticated: no Gusto account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Gusto's own hosted MCP server ("Gusto MCP") |
| Address | `https://mcp.api.{environment.domain}/` (Streamable HTTP): `mcp.api.gusto.com` (Production) or `mcp.api.gusto-demo.com` (Demo) |
| Publisher | Gusto (gusto.com) |
| Documentation | https://docs.gusto.com/app-integrations/docs/mcp (HTTP 200): "Gusto's official MCP server for connecting your own Gusto account" |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Gusto |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

`https://docs.gusto.com/embedded-payroll/docs/mcp-server` answers 404. Gusto's "Dev Assistant MCP" is another server, for people building on its embedded payroll API; it reaches no company's data and isn't this one.

## Live checks (2026-12-23 UTC)

| Environment option | MCP server | RFC 9728 | RFC 8414 (on the same host) |
|---|---|---|---|
| `production` (default) | `POST https://mcp.api.gusto.com/`: 401 | HTTP 200, `resource` `https://mcp.api.gusto.com/` | HTTP 200, `/oauth/authorize`, `/oauth/token`, `/oauth/register`, `/oauth/revoke`, `S256` |
| `sandbox` | `POST https://mcp.api.gusto-demo.com/`: 401 | HTTP 200, `resource` `https://mcp.api.gusto-demo.com/` | HTTP 200, the same shape |

- **Challenge.** The 401 offers two schemes in one header: `Bearer resource_metadata="...", DPoP algs="ES256 PS384", resource_metadata="..."`. The hub reads the Bearer challenge alone and signs in with Bearer tokens.
- **Registration.** `POST https://mcp.api.gusto.com/oauth/register` (RFC 7591) answers HTTP 201 with a `client_id`, a `client_secret` and `token_endpoint_auth_method` `client_secret_post`, though the hub asks for a public client. The server takes only `client_secret_basic`, `client_secret_post` and `private_key_jwt`, never `none`. The hub keeps the secret sealed with the profile's tokens and sends it in the form, with PKCE `S256`.
- **Refresh.** `grant_types_supported` has `refresh_token`. `offline_access` is not in `scopes_supported`, so the manifest never asks for it.
- **Scopes.** Neither the challenge nor the RFC 9728 document names any, so the manifest names each level's own.

`permissions.network` lists the two MCP hosts, which also serve registration, tokens and revocation, and Gusto's sign-in hosts. The `environment` select fills `runtime.remote_mcp_url` only from its own options' `vars`.

## Access levels

`read_only_enforcement` is `oauth_scopes`: a Read-only sign-in asks for read scopes alone and is checked against what Gusto granted.

- **Read-only**: the 20 plain `:read` scopes: `companies`, `company_bank_accounts`, `company_federal_taxes`, `company_invoices`, `company_onboarding_status`, `company_reports`, `compensations`, `contractors`, `departments`, `employee_benefits`, `employees`, `employments`, `jobs`, `pay_schedules`, `payrolls`, `salary_estimates`, `tasks`, `time_off_policies`, `time_off_requests` and `time_sheet`.
- **Standard**: those, and 8 `:write` scopes, none of which submits a payroll or a payment itself: `companies`, `company_reports`, `compensations`, `contractors`, `employees`, `payrolls`, `salary_estimates` and `time_sheet`. `payrolls:write` prepares a payroll; submitting one needs `payrolls:run`. A change can still be paid with nobody submitting it: where a company has Gusto's AutoPilot or automatic submission on, Gusto runs the payroll on schedule with whatever pay, hours or payroll changes are in it. A tip says so, and a safety note has agents check or ask before any such change.
- No `admin` level.

Advertised and never asked for, at any level:

| Scope | Why |
|---|---|
| `payrolls:run`, `contractor_payments:write` | Move money |
| `company_bank_accounts:write`, `company_federal_taxes:write`, `signatories:manage` | Change where money goes, tax filings, or who signs |
| `business_formations:manage`, `company_onboarding_status:write` | Form a company, or change its onboarding |
| `contractors:manage`, `employees:manage` | Broader than the `:write` scopes used here |
| `webhook_subscriptions:read`, `webhook_subscriptions:write` | Pill has no inbound webhooks |
| `secure_gusto_session:create` | Opens a signed-in Gusto session |
| `company_reports:read:excludes_sensitive_columns`, `company_reports:write:excludes_sensitive_columns` | Narrower forms of the report scopes used |
| `public` | Names no company data |
| `retirement_plan_applications:create` (Demo only) | Applies for a retirement plan |

## Access and data

- Gusto requires an account with global/full admin permissions to connect. Its consent page lets the person choose the company and the access they grant.
- Employee, pay, tax and bank records are highly sensitive. The safety notes keep agents to what a task needs, never copied elsewhere without the member's approval, and each change confirmed first.
- Gusto's documentation advises using the server apart from other MCP servers, so its data isn't sent to another service by accident. Pill keeps each integration's sign-in apart but doesn't stop an agent holding several; a safety note forbids passing Gusto's data to a web search or another tool unasked.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Gusto itself. No program runs on any node.
- **Webhooks.** None. No triggers yet (Triggers, below).
- **Telemetry.** None of Pill's.

## Open-source alternatives considered

`Gusto/gusto-cli` v0.5.0 (Apache-2.0, https://github.com/Gusto/gusto-cli): Gusto's official command line. Its release has `darwin-arm64`, `darwin-x64` and `linux-x64` builds alone: none for `linux-arm64` or Windows. It signs in through a browser on the machine it runs on, and updates itself by default. The hosted server signs in once at the hub and works on every system. Rejected for now.

## Icon

The "g" of Gusto's wordmark, which Gusto uses alone as its site icon, in its coral `#F45D48`. Drawn from the wordmark's own outline.

## Triggers

None yet. `list_payrolls` is documented, with `page` and `per` (https://docs.gusto.com/app-integrations/docs/mcp). Not published: whether it needs a company's id, and its answer. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-check both environments' `scopes_supported` for a new read scope to add or a change to what `payrolls:write` allows, and `Gusto/gusto-cli` for `linux-arm64` and Windows builds.
