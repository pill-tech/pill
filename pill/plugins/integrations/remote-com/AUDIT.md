# Audit: Remote.com (`dev.pill.remote-com`)

Audited 2026-12-18. The checks below are unauthenticated: no Remote account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Remote's own hosted MCP server ("Remote.com MCP") |
| Address | `https://mcp.{environment.domain}/mcp` (Streamable HTTP): `mcp.remote.com` (Production) or `mcp.remote-sandbox.com` (Sandbox) |
| Publisher | Remote (remote.com) |
| Documentation | https://developer.remote.com/docs/introduction-to-remote-mcp and https://developer.remote.com/docs/quick-start-guide-2 (HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Remote |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

The id is `remote-com` and the name "Remote.com", the name Remote gives its server: a one-word `remote` would make every task that says "remote" (a git remote, a remote server) name this integration.

## Live checks (2026-12-18 UTC)

| Environment option | MCP server | RFC 9728 (path form) | Authorization server (RFC 8414, HTTP 200) |
|---|---|---|---|
| `production` (default) | `mcp.remote.com`: 401, challenge names `/.well-known/oauth-protected-resource/mcp` | HTTP 200, `resource` `https://mcp.remote.com/mcp` | `https://api.employ.remote.com`: `/oauth/authorize`, `/oauth/token`, `registration_endpoint` `/oauth/register`, CIMD supported, `S256` |
| `sandbox` | `mcp.remote-sandbox.com`: 401, same | HTTP 200, `resource` `https://mcp.remote-sandbox.com/mcp`, `scopes_supported` `mcp:remote_admin:read`, `mcp:remote_admin:write`, `mcp:employer:read`, `mcp:employer:write`, `mcp:employee:read`, `mcp:employee:write` | `https://api.employ.remote-sandbox.com`: the same shape |

The root RFC 9728 form answers 404 on both; the hub reads the address the challenge names. `GET` on the server answers 405. `permissions.network` lists the four hosts; the `environment` select fills `runtime.remote_mcp_url` only from its own options' `vars`.

## Access levels

Remote documents its required OAuth scopes as "None to configure": tools follow the role read at sign-in. Production advertises no scopes, and the Sandbox's role scopes aren't documented, so a grant can't be narrowed by scopes.

The manifest names no scopes, so a sign-in asks for whatever the server's RFC 9728 metadata advertises, at every level. Against Production that is nothing today. Against Sandbox it is all six advertised scopes, `mcp:remote_admin:write` and `mcp:employer:write` included, even for Read-only, which then rests on tool annotations alone. Whether Remote grants the write scopes only to roles that hold them, or refuses an account with `invalid_scope`, is to be checked with a Sandbox sign-in. If Production starts advertising the same scopes, the manifest should name per-level scopes so Read-only asks for reads alone.

Until then, each level holds as follows, since a grant can't be narrowed by scopes:

- **Read-only**: `read_only_enforcement` `tool_annotations`. Pill lists and calls only tools Remote marks `readOnlyHint: true` and not destructive. Remote's documentation doesn't say whether tools are annotated; if none are, Read-only reaches nothing.
- **Standard**: the tools the person's Remote role allows. The writes Remote lists are employee self-service: time-off requests, personal details, home address, emergency contact, career goals and career journal notes. Writes follow Remote's own approvals and audit (a time-off request still goes to the manager). The safety notes require confirmation for each.
- No `admin` level.

## Access and data

- Any active Remote account, employer or employee. Remote reads the role at sign-in; a person with several Remote profiles picks one per sign-in, and Pill keeps one per profile.
- Remote says requests go through its permission model and row-level security.
- Employment, payroll and contract records are personal and sensitive; the safety notes keep agents to what a task needs and to the member who asked.
- `exclude_terms` keep it off tasks about git remotes, remote servers, desktops, shells and SSH.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Remote itself. No program runs on any node.
- **Webhooks.** None. No triggers yet (Triggers, below).
- **Telemetry.** None of Pill's.

## Open-source alternatives considered

Remote's `remote-for-ai` plugin only configures this same hosted server for coding tools. Community servers wrap Remote's REST API with a company API token. Rejected.

## Triggers

None yet. `list_timeoffs` with `statuses: ["requested", "cancel_requested"]` is in Remote's own plugin (https://github.com/remoteoss/remote-for-ai). Not published: where the rows are in the answer, or any field but `slug`; REST's differ. One signed-in call settles it. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-check both environments' metadata (Production may start advertising the Sandbox's role scopes, which would let Read-only be held by scopes too) and, in a signed-in `tools/list`, whether tools carry `readOnlyHint` annotations.
