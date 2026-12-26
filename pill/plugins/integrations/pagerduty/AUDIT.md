# PagerDuty: audit

| | |
|---|---|
| Tier | `official_remote_mcp`, closed-source hosted server, badged as such |
| Server | `https://mcp.pagerduty.com/mcp` (United States) or `https://mcp.eu.pagerduty.com/mcp` (Europe), PagerDuty's own hosted MCP |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | none: the hub calls the hosted server directly (`hub_direct`) |
| Sign-in | `remote_mcp_oauth` with the member's own Scoped OAuth app (`byo_client`), tokens kept by the hub per profile |
| Audited | 2026-12-18, against PagerDuty's MCP server documentation (https://docs.pagerduty.com/ai-automation/advance/pagerduty-mcp-server) and live discovery |

## Why a hosted MCP

PagerDuty's hosted server is its supported way for agents to reach on-call schedules, incidents, alerts, services, event orchestrations and status pages, with read and write tools kept apart (`browse_*` and `manage_*`). There is no maintained open-source CLI covering the same.

## Live checks (2026-12-18 UTC, unauthenticated)

For both regional servers:

- `POST /mcp` (`initialize`) with no token returns **HTTP 401**, `WWW-Authenticate: Bearer error="invalid_token", ..., resource_metadata="https://<server>/.well-known/oauth-protected-resource/mcp"`, on the server's own origin.
- That RFC 9728 document returns **HTTP 200**: `resource` is exactly the server's address, and `authorization_servers` is `["https://app.pagerduty.com/global/oauth/anonymous"]` (one authorization server for both regions).
- RFC 8414 metadata at `https://app.pagerduty.com/.well-known/oauth-authorization-server/global/oauth/anonymous` returns **HTTP 200**: `issuer` exactly as asked, `authorization_endpoint` `https://app.pagerduty.com/global/oauth/authorize`, `token_endpoint` `https://app.pagerduty.com/global/oauth/token`, `revocation_endpoint` `https://app.pagerduty.com/global/oauth/revoke`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["client_secret_post", "client_secret_basic", "none"]`.
- **No `registration_endpoint`** (no dynamic client registration). Client ID Metadata Documents are supported, but PagerDuty takes them only from clients an account installs from its own list, and such clients ask for every scope. So the member registers a Scoped OAuth app and Pill signs in with it (`registration: "byo_client"`, client secret sent with `client_secret_post`, redirect `http://localhost:51130/callback`). PagerDuty sends the browser back to that loopback address, which nothing listens on: the member pastes the address it lands on into Pill, which reads the code from it and checks its `state`.
- `scopes_supported` lists 86 scopes. Every scope Pill asks for is among them.

`permissions.network` lists `mcp.pagerduty.com`, `mcp.eu.pagerduty.com` and `app.pagerduty.com`, the only hosts the sign-in and the server use.

## Levels

Read-only is held by OAuth scopes (`read_only_enforcement: "oauth_scopes"`, `require_granted_scope: true`): a Read-only sign-in asks for read scopes alone, and holds only where PagerDuty's token answer (or the access token's `scope`/`scp` claim) says what it granted and that is within the read scopes. A token answer that says nothing about scope verifies nothing. What counts is what PagerDuty says it granted to this sign-in, not every scope the app registration allows: one app holding read and write scopes serves both levels, as long as PagerDuty grants a Read-only sign-in only the read scopes it asked for. Should a Read-only sign-in come back with a write scope, Pill refuses it as Read-only; a separate read-only app avoids that. Tool annotations are not required on top (`both`): whether PagerDuty marks its `browse_*` tools read-only is still to be seen with a signed-in account.

| Level | Scopes |
|---|---|
| Read-only | `abilities.read`, `change_events.read`, `escalation_policies.read`, `event_orchestrations.read`, `incident_workflows.read`, `incidents.read`, `oncalls.read`, `priorities.read`, `schedules.read`, `services.read`, `status_pages.read`, `teams.read`, `users.read` |
| Standard | the above, plus `event_orchestrations.write`, `incident_workflows:instances.write`, `incidents.write`, `schedules.write`, `services.write`, `status_pages.write`, `teams.write` |

The read scopes cover the `browse_*` tools PagerDuty documents (incidents and their alerts, notes, change events and workflows; services; schedules, on-calls, rotations and overrides; teams; event orchestrations; alert grouping; status pages; escalation policies; users; activity). The write scopes cover the `manage_*` tools. User and account administration (`users.write`, `webhook_subscriptions.write`, `ip_allow_lists.write`), and PagerDuty's own AI agents (`pd_advance.write`), are never asked for.

## Data and network

Every call goes to PagerDuty's servers in the chosen region. `agent_hints.safety_notes` say so, and the tier badge marks it closed source. A remote MCP runs nothing on a machine; its one trigger is the hub's own call of a tool that reads (below).

## Triggers

One poll every 30 s: `incidents.changed`, `browse_incidents` `{request: {action: "list", request_scope: "all", statuses: ["triggered", "acknowledged"], service_ids: [<service>], limit: 100}}`. Incidents are at `response`, known by `id`; `status` and `assignments` are watched.

- **Where it is read from** (2026-12-26, not called signed in). The tool and its actions: PagerDuty's documentation. The one `request` object, `statuses`, `service_ids` and a `limit` of at most 100: PagerDuty's own agent plugin ([`PagerDuty/claude-code-plugins`](https://github.com/PagerDuty/claude-code-plugins), `CLAUDE.md` and `commands/`). The answer, `{"response": [...], "truncated": bool}`, and each incident's fields: Elastic's connector for this same server (`elastic/kibana`, `kbn-connector-specs/src/specs/pagerduty/skills/pagerduty_resources.ts`), which reads them. PagerDuty's published MCP description still shows the tool this one replaced.
- **One service, always named.** Elastic's notes say an answer is cut near 30 KB, so a list of every open incident would often be cut.
- **A cut list is a failure** (`error_field: "truncated"`; `false` is none). Past 100 open incidents, or near 30 KB of them, the answer says `truncated: true`, and what it leaves out would read as `removed`: resolved, when it is not. The poll fails instead and nothing changes. The price: five cut answers in a row park the trigger until its routine or subscription is changed. That shows, where a false "resolved" would not.
- **`removed` is no proof of a fix**: the incident is no longer listed as open. Read it with `browse_incidents` `get`.
- **It only reads.** `browse_*` reads and `manage_*` writes, and every action of `browse_incidents` reads.
- **Read-only.** The hub calls it only if `tools/list` marks it `readOnlyHint: true`; not seen signed in. If it does not, the trigger calls nothing and says so.
- **On-call changes are left out.** `browse_schedules` `list_oncalls` is documented, but nothing public says what fields its answer holds.
- **Pace.** PagerDuty limits each person's requests a minute; a `429` and its `Retry-After` are waited out.

## Re-audit

Re-check the server addresses, the discovery documents and the scope names when PagerDuty changes its MCP documentation. To be checked with a signed-in account: that a Read-only token's answer names only read scopes, and which tools the server lists to it.
