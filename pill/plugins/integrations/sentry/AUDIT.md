# Audit: Sentry (`dev.pill.sentry`)

Audited 2026-12-23. The checks below are unauthenticated: no Sentry account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Sentry MCP, Sentry's own hosted MCP server |
| Address | `https://mcp.sentry.dev/mcp` (Streamable HTTP) |
| Publisher | Sentry (Functional Software, Inc.) |
| Documentation | https://docs.sentry.io/product/sentry-mcp/ (answers with https://mcp.sentry.dev/, HTTP 200) |
| Source | https://github.com/getsentry/toolkit, `packages/mcp-core` and `packages/mcp-cloudflare`, published under FSL-1.1 (source available). Read at commit `8a739ae211c5739922e793f17830efc9fce79664`. |
| Tier | `official_remote_mcp`: Sentry runs the server, so the hub reaches it like any hosted server |
| License | `LicenseRef-Proprietary-Remote-MCP`: the hosted deployment is Sentry's service. Pill ships none of its source. |
| Install | `remote_mcp`. Nothing is downloaded, so there is no version or checksum to pin. |

Pill can't see which commit is deployed, so what the source says below is what Sentry publishes, not proof of what runs.

Before version 0.3.0 this built-in ran the `sentry` CLI with a user auth token and an organization slug. The hosted server replaces it: a browser sign-in per member, no long-lived token to make or paste, and nothing installed on a machine. A profile made with the CLI can sign in here. Once it has, Pill deletes the token the CLI kept on the profile's machine, if that machine is online. If it isn't, the token stays there until the profile signs in again, or is removed, while the machine is online. Pill can't cancel the old token at Sentry, so revoke it there too.

## Live checks (2026-12-23 UTC)

- `POST https://mcp.sentry.dev/mcp` (an MCP `initialize`) with no token returns **HTTP 401**, `WWW-Authenticate: Bearer realm="OAuth", resource_metadata="https://mcp.sentry.dev/.well-known/oauth-protected-resource/mcp"`. The metadata is on the server's own origin.
- **RFC 9728** `GET /.well-known/oauth-protected-resource/mcp` returns **HTTP 200**: `resource` `https://mcp.sentry.dev/mcp` (the server's address exactly), `authorization_servers` `["https://mcp.sentry.dev"]`, `scopes_supported` `["org:read", "project:write", "team:write", "event:write", "alerts:write", "dashboard:read", "dashboard:write", "saved_query:read", "saved_query:write"]`.
- **RFC 8414** `GET /.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://mcp.sentry.dev`, `authorization_endpoint` `/oauth/authorize`, `token_endpoint` `/oauth/token`, `registration_endpoint` `/oauth/register`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` with `none`, `grant_types_supported` `["authorization_code", "refresh_token"]`.
- **RFC 7591** `POST /oauth/register` returns **HTTP 201** with `token_endpoint_auth_method` `none`, for the hub's own `https` callback and for the loopback address `http://127.0.0.1:51180/`.
- `GET /oauth/authorize` with the registered client returns **HTTP 200**, Sentry's own consent page naming Pill.

`permissions.network` lists `mcp.sentry.dev` only: it is the resource and the authorization server both. Sentry's server calls Sentry's API on its own side.

## Sign-in

`remote_mcp_oauth` with `registration: "dcr"`: the hub registers a public PKCE client through Sentry's dynamic registration. There is no field to fill and no secret to keep. The hub keeps each profile's tokens (`oauth_token_set`).

Sentry's consent page then asks what the connection may do, by kind of work: Inspect Issues & Events (read-only), Seer, Triage Issues, Manage Projects & Teams and Approve Snapshots. Everything is ticked the first time. The manifest's `setup_steps` carry the guidance to leave only Inspect Issues & Events ticked for a Read-only profile; Pill's sign-in sheet does not show those steps today, so a member may grant more there than Read-only needs. Read-only does not rest on it: the hub refuses every tool not marked read-only, whatever was ticked (see Access levels).

`redirect_uri` is left out, so the hub uses its own callback where it has one, and the loopback address pasted back otherwise. Both were registered above.

## Access levels

Sentry's scopes don't separate reading from writing cleanly: there is no `project:read`, `team:read` or `event:read` to ask for alone, and the consent page, not the scopes requested, decides what the grant holds. So `scopes` is left out, the hub asks for what the server advertises at every level, and the hub itself holds Read-only:

- **Read-only** (`read_only_enforcement: "tool_annotations"`): the hub lists and calls only tools Sentry marks `readOnlyHint: true` and never `destructiveHint: true`, and refuses any other call before it reaches Sentry, whatever was ticked on the consent page. A tool Sentry leaves unmarked is treated as one that writes. Leaving only Inspect Issues & Events ticked narrows the grant at Sentry too.
- **Standard**: every tool the consent page and the member's Sentry role allow. The safety notes tell agents to confirm each change first (`agent_hints.safety_notes`). Standard itself asks for no approval: by default nothing in Pill holds a call until the member says yes. A workspace or role whose Approvals is anything but "Accept everything" can ask before a call.
- No `admin` level.

From the published source, each tool's own annotations:

| Tools | `readOnlyHint` | `destructiveHint` |
|---|---|---|
| `find_*`, `get_*`, `search_issues`, `search_issue_events`, `search_docs`, `whoami`, ... | `true` | `false` |
| `create_*`, `add_issue_note`, `link_issue`, `approve_snapshot`, `analyze_issue_with_seer` | `false` | `false` |
| `update_*`, `delete_*`, `unlink_issue`, `remove_team_from_project` | `false` | `true` |

The source also holds a gateway pair, `search_sentry_tools` and `execute_sentry_tool`, turned off today. Were it turned on, `execute_sentry_tool` is marked destructive, so Read-only would lose the tools behind it, never gain a write.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Sentry itself. No program runs on any node, and nothing listens.
- **Data.** Whatever an agent reads or writes goes through Sentry. The first safety note tells agents so, and the manifest's `tips` carry it for the member. `analyze_issue_with_seer` hands an issue to Sentry's Seer AI, and is not a read-only tool.
- **Outside content.** Error messages, breadcrumbs and user feedback are written by whoever uses the member's app. A safety note tells agents to treat them as data.
- **Self-hosted Sentry.** Not reached: the hosted server serves sentry.io. The manifest's `tips` carry that.
- **Webhooks.** None, and nothing public listens.
- **Triggers.** The hub's own calls of two read tools (Triggers, below). The CLI's `security.findings@1` adapter for Views left with it.
- **Telemetry.** None of Pill's. The hub only calls `mcp.sentry.dev`.
- **Updates.** `no_auto_update: true`. There is nothing to update locally.

## Triggers

Read from the published source on 2026-12-26, at `a7a5552367640d6c5e10a0fb61ab9b7b0e2b4e5a` and at the commit named above: the answer's shape for `search_issues` is the same file in both.

| Trigger | Tool and arguments | Answer (`structuredContent`) |
|---|---|---|
| `errors.new` | `search_issues` `organizationSlug`, `projectSlugOrId`, `regionUrl`, `query`, `sort: "new"`, `period: "24h"`, `limit` | `{"issues": [{"shortId", "title", "status", "substatus", "firstSeen", "projectSlug", ...}], ...}` |
| `issue.status_changed` | `get_issue_details` `organizationSlug`, `issueId`, `regionUrl` | `{"issue": {"shortId", "status", "substatus", "assignedTo", ...}, "event", ...}` |

- **Only reading.** The hub calls a tool only if the server's own `tools/list` gives it `readOnlyHint: true` and no `destructiveHint: true`, looked at under each sign-in; otherwise the trigger calls nothing and says why. Both are `readOnlyHint: true` in the source.
- **The query is fixed**, `is:unresolved firstSeen:-24h`, in the syntax the tool's own description gives. Nothing a routine sets goes into it, and an old issue reopened is not told as new.
- **No model is asked.** The server asks one only to mend a query Sentry refused, and this one is not refused. `analyze_issue_with_seer` is never polled.
- **`items_path` is `issue`** for one issue, so its events, stack trace and local variables stay out of the event.
- **`regionUrl`** is `https://us.sentry.io` or `https://de.sentry.io` alone, the two the source allows besides `sentry.io`.
- **Pace.** 60 seconds for the search, 120 for one issue, which costs Sentry several requests.

## Alternatives considered

`sentry mcp` (the CLI's own stdio server) and the older `@sentry/mcp-server` package run the same tools on a machine, with a CLI login or a long-lived token kept beside them. They remain the way to reach a self-hosted Sentry. Rejected here in favour of the hosted server, which signs in per member with nothing installed.

## Re-audit

Re-check the RFC 9728/8414 metadata, the consent page's choices and the tool annotations when Sentry changes its MCP documentation, and confirm the annotations in a signed-in `tools/list`. If Sentry adds read scopes that narrow a grant, Read-only can move to `read_only_enforcement: "both"`.
