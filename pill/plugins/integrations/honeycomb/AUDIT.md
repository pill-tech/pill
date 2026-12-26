# Honeycomb: audit

`dev.pill.honeycomb` · package `0.1.0` · audited 2026-12-18.

| | |
|---|---|
| Tier | `official_remote_mcp`, closed-source hosted server, badged as such |
| Server | `https://mcp.honeycomb.io/mcp` (US) and `https://mcp.eu1.honeycomb.io/mcp` (EU), Honeycomb's own hosted MCP |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | none: the hub calls the hosted server directly (`hub_direct`) |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE `S256`, a public client registered dynamically (RFC 7591) |
| Read-only | the `mcp:read` scope alone (`read_only_enforcement: oauth_scopes`); Standard adds `mcp:write` |
| Category | `software_cloud` / `monitoring_testing` |

## Why a hosted MCP

Honeycomb's open-source MCP server, `honeycombio/honeycomb-mcp` (MIT), is archived
(last push 2025-08-21) and points to the hosted server. Honeycomb ships no
maintained open-source CLI for queries, SLOs and triggers. The hosted server is the
one maintained option.

## The hosted server (checked 2026-12-18)

| Check | US | EU |
|---|---|---|
| `POST /mcp` (MCP `initialize`, no token) | HTTP 401, `WWW-Authenticate: Bearer resource_metadata="https://mcp.honeycomb.io/.well-known/oauth-protected-resource"` | HTTP 401, the same on `mcp.eu1.honeycomb.io` |
| RFC 9728 `/.well-known/oauth-protected-resource` (the document the challenge names, which the hub reads) | HTTP 200: `resource` `https://mcp.honeycomb.io/mcp` (the server's address exactly) | HTTP 200: `resource` `https://mcp.eu1.honeycomb.io/mcp` |
| RFC 9728 `/.well-known/oauth-protected-resource/mcp` | HTTP 200: `resource` `https://mcp.honeycomb.io/mcp` (the server's address exactly), `authorization_servers` `["https://ui.honeycomb.io"]`, scopes `mcp:read mcp:write` | HTTP 200: `resource` `https://mcp.eu1.honeycomb.io/mcp`, `authorization_servers` `["https://ui.eu1.honeycomb.io"]` |
| RFC 8414 `/.well-known/oauth-authorization-server` | HTTP 200: `issuer` `https://ui.honeycomb.io` (as asked), `/oauth/authorize`, `/oauth/token`, `registration_endpoint` `/oauth/register`, `code_challenge_methods_supported` `["S256"]`, `client_id_metadata_document_supported` `true`, token auth `none`, `client_secret_basic`, `client_secret_post` | HTTP 200: the same on `ui.eu1.honeycomb.io` |
| Dynamic registration (a public client, loopback redirect `http://127.0.0.1:<port>/`, `token_endpoint_auth_method` `none`) | accepted: a client id was issued with `authorization_code` and `refresh_token` grants and scope `mcp:read mcp:write` | not repeated (same software) |

Every endpoint is a public `https://` host on Honeycomb's own domains; the
metadata names the server's own address as its resource, as the hub requires.

## Checks

- **Regions.** Each profile picks US or EU; the address is filled from that pick
  alone (`https://mcp.{region.domain}/mcp`), so it can only reach the two hosts the
  manifest names.
- **Read-only.** A Read-only profile asks for `mcp:read` alone. Where a token
  answer or the token itself says what was granted, a grant wider than `mcp:read`
  is refused; where neither says, the scope asked for counts as granted (the
  manifest does not set `require_granted_scope` until a signed-in check shows
  whether Honeycomb's answers carry `scope`). Honeycomb's own consent screen names the
  same two scopes.
- **Data leaves the workspace.** Every query and its results go to and from
  Honeycomb. `agent_hints.safety_notes` say so, and the tier badge marks it closed
  source.
- **Network.** `mcp.honeycomb.io`, `mcp.eu1.honeycomb.io` and their sign-in hosts
  `ui.honeycomb.io`, `ui.eu1.honeycomb.io`.
- **No program, no triggers yet, no webhooks.** A remote MCP runs nothing on a node.
  Nothing here opens a listener.
- **Write actions.** Creating or changing triggers, SLOs and boards changes
  alerting; the safety notes ask for the member's confirmation first.

## Triggers

None yet. `get_triggers` is documented (`https://docs.honeycomb.io/integrations/mcp/tools`, read 2026-12-26) and takes `environment_slug` and `tags`, but its list is a table made to be read, not JSON, and a trigger reads JSON alone. Seen in the tool's own description, as directories of hosted servers copy it: "paginated table with name, status, threshold, frequency, recipients, and tags". `get_slos` is described the same way.

To add one, with a signed-in team: call `get_triggers` `{environment_slug}` once and see whether the answer has `structuredContent` with each trigger's id and status.

## Not checked yet

The tool list and its `readOnlyHint` annotations need a signed-in Honeycomb team:
the server answers nothing before sign-in. A first sign-in should confirm the tool
list and whether the token answer carries `scope`.

## Re-audit

Re-check the documented server addresses, the metadata above and the scopes when
Honeycomb changes its MCP documentation (https://docs.honeycomb.io/integrations/mcp/).
There is no version to pin.
