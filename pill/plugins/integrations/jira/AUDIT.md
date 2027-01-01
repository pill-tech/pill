# Jira: audit

`dev.pill.jira` · package `0.5.1` · audited 2026-12-23, token audience 2026-12-31.

| | |
|---|---|
| Tier | `official_remote_mcp`, closed-source hosted server, badged as such |
| Server | `https://mcp.atlassian.com/v2/mcp`, Atlassian's own hosted MCP (one server for Jira and Confluence; each integration asks for its own scopes) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | none: the hub calls the hosted server directly (`hub_direct`) |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE `S256`, a public client registered dynamically (RFC 7591); nothing to type |
| Read-only | the read and search scopes alone (`read_only_enforcement: oauth_scopes`); Standard adds `write:jira:agent-interface` |
| Category | `projects_tasks` |

## Why the hosted MCP

Atlassian runs this server for Jira Cloud and keeps it up to date. Signing in takes
the member's Atlassian account and nothing else. The package before this one
(`0.4.0`) ran the community CLI `ankitpokhrel/jira-cli`, which needed a site, an
email, an API token and, for sprints, a board ID typed in.

## The hosted server (checked 2026-12-23)

| Check | Answer |
|---|---|
| `POST /v2/mcp` (MCP `initialize`, no token) | HTTP 401, `WWW-Authenticate: Bearer resource_metadata="https://mcp.atlassian.com/.well-known/oauth-protected-resource/v2/mcp"` |
| RFC 9728 `/.well-known/oauth-protected-resource/v2/mcp` (the document the challenge names, which the hub reads) | HTTP 200: `resource` `https://mcp.atlassian.com/v2/mcp` (the server's address exactly), `authorization_servers` `["https://auth.atlassian.com/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3"]`, `scopes_supported` lists every scope below |
| RFC 8414 `https://auth.atlassian.com/.well-known/oauth-authorization-server/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3` | HTTP 200: `issuer` as asked, `/authorize`, `/oauth/token`, `registration_endpoint` `/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3/dcr/register`, `code_challenge_methods_supported` `["S256"]`, `client_id_metadata_document_supported` `true`, token auth `none`, `client_secret_post`, `client_secret_basic`, `private_key_jwt` |
| Dynamic registration (a public client, `token_endpoint_auth_method` `none`) | HTTP 201 for the hub's own callback (`https://<hub>/oauth/remote-mcp/callback`) and for a loopback one (`http://127.0.0.1:<port>/callback`) |
| `/authorize` with each level's scopes | HTTP 302 to Atlassian's login page (`id.atlassian.com/login`) |
| `POST /v1/mcp` (the older address) | HTTP 401 with no `resource_metadata` in its challenge, so the hub's discovery cannot use it. Not named here. |

Every endpoint is a public `https://` host on Atlassian's own domain; the metadata
names the server's own address as its resource, as the hub requires.

## Scopes

| Level | Scopes |
|---|---|
| Read-only | `read:me`, `offline_access`, `read:jira:agent-interface`, `search:jira:agent-interface` |
| Standard | the same, and `write:jira:agent-interface` |

`delete:jira:agent-interface` and `manage:jira:agent-interface` are never asked
for: Atlassian keeps both groups off until an organization admin turns them on, so
no Admin level is offered. No scope of Confluence, or of any other Atlassian app, is asked for.

## Token audience (seen 2026-12-31)

Signed in to on 2026-12-31, the access token's `aud` did not name
`https://mcp.atlassian.com/v2/mcp`. It named an ID that looks like the registered
client's (the two were not compared), then the site shared, by its cloudId, for the two
products seen, `ari:cloud:rovo::site/<uuid>` and `ari:cloud:jira::site/<uuid>`, and
more the error did not show. The hub refused it, as it does any audience not
listed.

So `token_audiences` lists `ari:cloud:rovo::site/{uuid}` and
`ari:cloud:jira::site/{uuid}`. `{uuid}` stands for one UUID in lower case and nothing
else, since each member's site has its own; only an integration Pill ships may list
one. The hub takes it only in a token whose `iss` is the discovered issuer
(`https://auth.atlassian.com/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3`) or the root of its origin
(`https://auth.atlassian.com`), where the metadata puts its token endpoint. A
token for Confluence's site alone is refused.

## Checks

- **Read-only.** A Read-only profile asks for the four read and search scopes
  alone. Where a token answer or the token itself says what was granted, a wider
  grant is refused; where neither says, the scopes asked for count as granted (the
  manifest does not set `require_granted_scope` until a signed-in check shows
  whether Atlassian's answers carry `scope`).
- **Tools found on demand.** The server lists a few primary tools; the rest are
  found with `discover` and run with `executeRead`, `executeWrite` or
  `executeDestructive` (https://support.atlassian.com/atlassian-ai-gateway/docs/supported-tools/).
  Each needs its own group's scope, so the token's scopes hold a Read-only profile
  whichever way a tool is called. The agent notes name the documented v2 tools.
- **Data leaves the workspace.** Every call and its answer goes to and from
  Atlassian. `agent_hints.safety_notes` say so, and the tier badge marks it closed
  source.
- **Network.** `mcp.atlassian.com` and its sign-in host `auth.atlassian.com`.
- **No program, no webhooks.** A remote MCP runs nothing on a node. Its triggers are
  the hub's own calls of one read tool (Triggers, below). Nothing here opens a listener.
- **Write actions.** Creating, editing, moving and commenting on issues changes the team's board. The safety notes ask for the member's
  confirmation first.

## What changed from the CLI

- **`issues.created` is another trigger now.** It polled `jira issue list`, and now asks
  the hosted server, for a site named to it. A routine made for the old one has to be set again.
- **Profiles made for the CLI.** They keep a site, an email and perhaps a project key and board, which this sign-in
  does not take. They stay where they are and are signed in again in place, nothing
  removed or retyped:
  - *When the hub starts on this version:* the connection takes the hosted server's
    tier and levels, a machine set on it or on a profile is let go, and a profile kept
    at Admin is held to Standard. Unless the connection is paused, each profile that read
    as signed in is marked signed out, with "Jira moved to hosted sign-in — sign in
    again in Settings → Integrations".
  - *Until it is signed in again:* the kept values are passed over, so the server's address is still
    worked out and the health check finds the profile signed out. No thread is given
    its Jira tools.
  - *Signing in again:* the Connect sheet sends none of the kept values. Once Atlassian's
    sign-in is kept, they are cleared from the profile.

## Triggers

`issues.created`, `issues.updated` and `issue.changed` all call `searchJiraIssuesUsingJql`,
one of the few tools the server lists outright (Primary), so no `executeRead` is needed.
Read on 2026-12-26, with no Atlassian account:

- **Name:** https://support.atlassian.com/atlassian-ai-gateway/docs/supported-tools/ and
  https://developer.atlassian.com/cloud/rovo-mcp/guides/supported-tools/ (2026-12-11), under
  `search:jira:agent-interface`, a scope Read-only has.
- **Arguments:** `cloudId` (a site's address or its id), `jql`, `fields`, `view` and
  `maxResults`, from https://ai-platform.mitigate.dev/docs/connectors/atlassian (the v2 server's
  own descriptions) and https://github.com/DataDog/datadog-agent/pull/62854 (calls of the v2
  server, 2026-12-14). `view` is `"evidence"`: the default, `"compact"`, drops fields asked for.
- **Answer, to confirm at the first sign-in:** `{"issues": {"nodes": [{"key", "fields": {...}}], "pageInfo"}}`,
  as Atlassian described it (https://github.com/atlassian/atlassian-mcp-server/issues/118) and as
  it was last seen, on 2026-12-15 (https://community.atlassian.com/forums/discussion/3321877/).
  A reply there on 2026-12-19 saw `issues.nodes[]` again, from `getJiraIssue` with
  `view: "evidence"`. Until mid-December v2 answered in another shape, under `data`. Should it do
  so again, each poll fails, says it has no `issues.nodes`, and passes nothing on.
- **Fields watched:** the pull request above reads `status.name` of the issues a search gives, and
  `assignee.accountId` of one read with `view: "evidence"`. `priority.name` is Jira's own REST name,
  seen in no v2 answer. A field that sits elsewhere reads as empty: `issue.changed` would stay
  silent, not fail. Confirm all three at the first sign-in.
- **An issue deleted or hidden stops `issue.changed`.** Atlassian staff say a search for
  `issuekey = X` answers 400 when X doesn't exist or can't be seen
  (https://community.developer.atlassian.com/t/48242, 2021, of the REST API). So the poll fails,
  and after 5 failures in a row the trigger stops and says why; no `removed` is told. An issue
  moved to another project likely reads as `removed` and then `added` under its new key. Neither
  was seen on the v2 server.
- **Short pages.** Atlassian has an open report that a call gives at most 5 issues whatever
  `maxResults` says (https://github.com/atlassian/atlassian-mcp-server/issues/221). The newest
  come first, so only a burst of more than that between two polls is missed.
- **JQL.** A routine sets a project's or an issue's key alone, inside quotes, and its pattern
  has no quote, space or operator. Site-wide, `issues.created` takes nothing into its JQL.
- **Only reading.** The hub calls a tool only if the server's own `tools/list` gives it `readOnlyHint: true` and no `destructiveHint: true`, looked at under each sign-in; otherwise the trigger calls nothing and says why.
- **Pace.** 30 and 60 seconds.

## Known limits

- **Allowed domains.** Atlassian holds an OAuth client's redirect address to each
  organization's list of allowed domains
  (https://support.atlassian.com/security-and-access-policies/docs/available-atlassian-rovo-mcp-server-domains/).
  The default list has `127.0.0.1` and `localhost`, not a hub's own `https://`
  address, so an organization admin may have to add it. Registration and
  `/authorize` both answer before the organization is known, so the checks above do
  not cover this.
- **Cloud only.** Jira Data Center and Server are not reached.

## Not checked yet

The server answers nothing before sign-in, and none has finished yet: the one on
2026-12-31 stopped at the token's audience. The next should confirm the tool
list and its `readOnlyHint` annotations, whether the token answer or the token itself
carries `scope`, which of the two issuers the token's `iss` names (any other
is refused, and named in the error), that a Read-only sign-in is refused a write, that
the loopback callback works where a hub has no `https://` address, and whether an
organization with the default domain list accepts a hub's own `https://` callback.

## Re-audit

Re-check the address, the metadata above, the scopes and the tool names when
Atlassian changes its MCP documentation
(https://developer.atlassian.com/cloud/rovo-mcp/). There is no version to pin.
