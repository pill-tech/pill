# Audit: Linear (`dev.pill.linear`)

Audited 2026-12-23. The checks below are unauthenticated: no Linear account was used.

## Upstream and provenance

| | |
|---|---|
| Server | Linear MCP, Linear's own hosted MCP server |
| Address | `https://mcp.linear.app/mcp` (Streamable HTTP) |
| Publisher | Linear |
| Documentation | https://linear.app/docs/mcp (HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Linear |
| Install | `remote_mcp`. Nothing is downloaded, so there is no version or checksum to pin. |

Before version 0.3.0 this built-in ran the community `schpet/linear-cli` with a personal API key. Linear's own server replaces it: a browser sign-in per member, no long-lived key to make or paste, and nothing installed on a machine. A profile made with the CLI can sign in here. Once it has, Pill deletes the key the CLI kept on the profile's machine, if that machine is online. If it isn't, the key stays there until the profile signs in again, or is removed, while the machine is online. Pill can't cancel the old key at Linear, so revoke it there too.

## Live checks (2026-12-23 UTC)

- `POST https://mcp.linear.app/mcp` (an MCP `initialize`) with no token returns **HTTP 401**, `WWW-Authenticate: Bearer realm="OAuth", resource_metadata="https://mcp.linear.app/.well-known/oauth-protected-resource/mcp", scope="read write"`. The metadata is on the server's own origin.
- **RFC 9728** `GET /.well-known/oauth-protected-resource/mcp` returns **HTTP 200**: `resource` `https://mcp.linear.app/mcp` (the server's address exactly), `authorization_servers` `["https://mcp.linear.app"]`, `scopes_supported` `["read", "write"]`.
- **RFC 8414** `GET /.well-known/oauth-authorization-server` returns **HTTP 200**: `issuer` `https://mcp.linear.app`, `authorization_endpoint` `/authorize`, `token_endpoint` `/token`, `registration_endpoint` `/register`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["client_secret_basic", "client_secret_post", "none"]`, `grant_types_supported` with `refresh_token`.
- **RFC 7591** `POST /register` returns **HTTP 201** with `token_endpoint_auth_method` `none`, for the hub's own `https` callback and for the loopback address `http://127.0.0.1:51180/`.
- `GET /authorize` with the registered client returns **HTTP 200** for `scope=read` and for `scope=read write`.

`permissions.network` lists `mcp.linear.app` only: it is the resource and the authorization server both.

## Sign-in

`remote_mcp_oauth` with `registration: "dcr"`: the hub registers a public PKCE client through Linear's dynamic registration, which Linear's documentation names as the server's sign-in. There is no field to fill and no secret to keep. Linear's consent screen lets the member limit the connection to some of their teams. The hub keeps each profile's tokens (`oauth_token_set`).

`redirect_uri` is left out, so the hub uses its own callback where it has one, and the loopback address pasted back otherwise. Both were registered above.

## Access levels

- **Read-only** (`read_only_enforcement: "both"`): the sign-in asks for `read` alone. Linear documents that clients that request `read` "are granted read-only access, and the underlying token can't reach write APIs". The hub also lists and calls only tools Linear marks `readOnlyHint: true` and never `destructiveHint: true`. A tool Linear leaves unmarked is treated as one that writes.
- **Standard**: `read` and `write`, within the member's own Linear permissions. The safety notes tell agents to show each change and confirm it first (`agent_hints.safety_notes`). Standard itself asks for no approval: by default nothing in Pill holds a call until the member says yes. A workspace or role whose Approvals is anything but "Accept everything" can ask before a call.
- No `admin` level: Linear advertises no scope above `write`.

`require_granted_scope` is left out: whether Linear's token answer repeats `scope` was not seen, since these checks stop before a sign-in. Where the answer says nothing, the grant is what was asked for (RFC 6749, 5.1).

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Linear itself. No program runs on any node, and nothing listens.
- **Data.** Whatever an agent reads or writes goes through Linear's servers. The first safety note tells agents so, and the manifest's `tips` carry it for the member.
- **Webhooks.** None: Linear's webhooks aren't used, and nothing public listens.
- **Triggers.** The hub's own calls of three read tools (Triggers, below). The CLI's `work.items@1` adapter for Views left with it.
- **Telemetry.** None of Pill's. The hub only calls `mcp.linear.app`.
- **Updates.** `no_auto_update: true`. There is nothing to update locally.

## Triggers

Linear's documentation doesn't list its tools, so names, arguments and answers were read on 2026-12-26 from copies of the live `tools/list` and from answers others recorded. No Linear account was used.

| Trigger | Tool and arguments | Answer |
|---|---|---|
| `issues.created` | `list_issues` `orderBy: "createdAt"`, `createdAt: "-P1D"`, `limit`, `team`, `assignee` | `{"issues": [{"id": "ENG-1", "uuid", "title", "status", "statusType", "createdAt", "updatedAt", ...}], "hasNextPage"}`, newest first |
| `issues.updated` | the same, `orderBy: "updatedAt"`, `updatedAt: "-P1D"` | the same |
| `issue.changed` | `get_issue` `id` | one issue, not wrapped |
| `issue.comment_added` | `list_comments` `issueId`, `orderBy`, `limit` | `{"comments": [{"id", "body", "createdAt", ...}]}` |

- **Names and arguments:** https://docs.scalekit.com/agentkit/connectors/linearmcp/, a copy of the server's own definitions, each of the three marked read only.
- **Answers:** https://aicraftbook.com/mcp/linear-mcp (server 1.0.2, 2026-10-23: `get_issue` and `list_comments`, as JSON in a text) and https://terraincognita.hashnode.dev/the-return-of-the-cli (2026-12-16: `list_issues`, one issue of it whole).
- **Only reading.** The hub calls a tool only if the server's own `tools/list` gives it `readOnlyHint: true` and no `destructiveHint: true`, looked at under each sign-in; otherwise the trigger calls nothing and says why.
- **The last day alone.** `createdAt` and `updatedAt` take a date or a duration back (`-P1D`), and give what is newer. Without them an old issue would come into the page as another left it, or as it was assigned to the person asked for, and be told as new. So `issues.created` never tells an old issue assigned to someone; `issues.updated` does. More than 50 in a day still leaves the older of them out of the page.
- **Known by `id`**, the identifier (`ENG-1`), which every recorded answer has. An issue moved to another team gets a new one, so `issues.created` tells it again.
- **A team or person Linear can't find** gives an empty list, not an error: the trigger then waits and says nothing. So `team` takes a key or an id alone, and `assignee` takes `me` or an id.
- **Pace.** 30 and 60 seconds. 48 issues came to 48 KB, and an API key was seen to have 2,500 requests an hour. The allowance of an OAuth sign-in wasn't seen; told to wait, the trigger waits.

## Alternatives considered

- `https://mcp.linear.app/mcp/readonly` only ever exposes read tools. It isn't used: one address serves both levels, and the `read` scope holds Read-only at the token itself.
- A bearer token or a Linear API key is accepted by the same server. Rejected: a long-lived key the member has to make and paste.

## Re-audit

Re-check the RFC 9728/8414 metadata when Linear changes its MCP documentation. In a signed-in session, confirm the `readOnlyHint` annotations in `tools/list` and whether the token answer names `scope`. If it does, `require_granted_scope: true` can be added.
