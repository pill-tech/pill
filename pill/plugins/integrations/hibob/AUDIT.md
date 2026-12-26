# Audit: HiBob (`dev.pill.hibob`)

Audited 2026-12-18. The checks below are unauthenticated: no Bob account was used.

## Upstream and provenance

| | |
|---|---|
| Server | HiBob's own hosted Bob MCP server |
| Address | `https://mcp.hibob.com/mcp/public` (Streamable HTTP) |
| Publisher | HiBob (hibob.com) |
| Documentation | https://apidocs.hibob.com/docs/hibob-mcp-connector (HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by HiBob |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

HiBob's older service-user connection is being retired; OAuth is the only supported way in, and the one used here.

## Live checks (2026-12-18 UTC)

- `POST https://mcp.hibob.com/mcp/public` (`initialize`, no token) and `GET` return **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.hibob.com/.well-known/oauth-protected-resource"`.
- **RFC 9728** (root and path form, HTTP 200): `resource` `https://mcp.hibob.com/mcp/public` exactly, `authorization_servers` `["https://mcp.hibob.com"]`, `scopes_supported` `["mcp:tools:read", "mcp:tools:execute"]`.
- **RFC 8414** `GET https://mcp.hibob.com/.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://mcp.hibob.com`, `authorization_endpoint` `/oauth/authorize`, `token_endpoint` `/oauth/token`, `registration_endpoint` `/oauth/register`, `client_id_metadata_document_supported` `true`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["none"]`.

Sign-in is a public client registered on the fly (RFC 7591) with PKCE `S256`. `permissions.network` lists `mcp.hibob.com` alone.

## Access levels

HiBob's documentation says "Every tool is annotated as read-only or write". Its two scopes read like MCP's own list and call rights rather than a read/write split, and HiBob doesn't document them, so the manifest asks for the server's own and holds Read-only by the annotations:

- **Read-only**: `read_only_enforcement` `tool_annotations`. Pill lists and calls only tools Bob marks `readOnlyHint: true` and not destructive.
- **Standard**: every tool the person's Bob permissions allow. Writes HiBob lists include creating and updating employee records, submitting and reviewing time off, clocking in and out, creating and deleting reports, social posts and reactions, review cycles and feedback, goals, development plans, hiring and approval actions, and Bob MCP's own client administration. The safety notes require confirmation for each.
- No `admin` level.

Modules HiBob lists as read-only through the server include analytics, documents, job catalog, skills, surveys, compensation, payroll, learning and finance.

## Access and data

- A Bob admin turns on Bob MCP; employees need a permission group with the Bob MCP permission. A company may limit which AI clients connect under Bob MCP administration.
- Each employee signs in with their own Bob account; Bob never answers more than that employee may see or do. The access token lasts 30 days.
- HiBob says connecting doesn't copy or sync the Bob database: Bob answers each request for the signed-in employee.
- Employee, compensation and payroll data are personal and sensitive; the safety notes keep agents to what a task needs and to the member who asked.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Bob itself. No program runs on any node.
- **Webhooks.** None. No triggers yet (Triggers, below).
- **Telemetry.** None of Pill's.

## Open-source alternatives considered

HiBob publishes no open-source MCP server; its earlier service-user server is retired in favor of this one. Community servers use a service user's API token, an organization-wide grant. Rejected.

## Triggers

None yet. HiBob names modules (Time off, Tasks and approvals) and no tool (https://apidocs.hibob.com/docs/hibob-mcp-connector); it keeps the list behind a Bob sign-in. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-check the endpoints and metadata, whether HiBob documents its two scopes (a real read/write split would let Read-only be held by scopes too), and the tool annotations in a signed-in `tools/list`.
