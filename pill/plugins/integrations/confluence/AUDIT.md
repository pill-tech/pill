# Confluence: audit

`dev.pill.confluence` · package `0.3.1` · audited 2026-12-23, token audience 2026-12-31.

| | |
|---|---|
| Tier | `official_remote_mcp`, closed-source hosted server, badged as such |
| Server | `https://mcp.atlassian.com/v2/mcp`, Atlassian's own hosted MCP (one server for Confluence and Jira; each integration asks for its own scopes) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | none: the hub calls the hosted server directly (`hub_direct`) |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE `S256`, a public client registered dynamically (RFC 7591); nothing to type |
| Read-only | the read and search scopes alone (`read_only_enforcement: oauth_scopes`); Standard adds `write:confluence:agent-interface` |
| Category | `files_documents` / `docs_knowledge` |

## Why the hosted MCP

Atlassian runs this server for Confluence Cloud and keeps it up to date. Signing in
takes the member's Atlassian account and nothing else. The package before this one
(`0.2.0`) ran the community CLI `pchuri/confluence-cli`, which needed a site, an
email and an API token typed in.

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
| Read-only | `read:me`, `offline_access`, `read:confluence:agent-interface`, `search:confluence:agent-interface` |
| Standard | the same, and `write:confluence:agent-interface` |

Atlassian lists no delete or manage scope for Confluence, so no Admin level is
offered. No scope of Jira, or of any other Atlassian app, is asked for.

## Token audience (seen 2026-12-31)

Signed in to on 2026-12-31, the access token's `aud` did not name
`https://mcp.atlassian.com/v2/mcp`. It named an ID that looks like the registered
client's (the two were not compared), then the site shared, by its cloudId, for the two
products seen, `ari:cloud:rovo::site/<uuid>` and `ari:cloud:jira::site/<uuid>`, and
more the error did not show. The hub refused it, as it does any audience not
listed, and its error shows only the first three.

So `token_audiences` lists `ari:cloud:rovo::site/{uuid}` and
`ari:cloud:confluence::site/{uuid}`. `{uuid}` stands for one UUID in lower case and nothing
else, since each member's site has its own; only an integration Pill ships may list
one. The hub takes it only in a token whose `iss` is the discovered issuer
(`https://auth.atlassian.com/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3`) or the root of its origin
(`https://auth.atlassian.com`), where the metadata puts its token endpoint. A
token for Jira's site alone is refused.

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
- **No program, no webhooks.** A remote MCP runs nothing on a node, and nothing polls
  it yet (Triggers, below). Nothing here opens a listener.
- **Write actions.** Creating and editing pages, and changing who can see them, reaches everyone who
  reads them; a few tools spend the organization's Rovo credits. The safety notes ask for the member's
  confirmation first.

## What changed from the CLI

- **Profiles made for the CLI.** They keep a site and an email, which this sign-in
  does not take. They stay where they are and are signed in again in place, nothing
  removed or retyped:
  - *When the hub starts on this version:* the connection takes the hosted server's
    tier and levels, a machine set on it or on a profile is let go, and a profile kept
    at Admin is held to Standard. Unless the connection is paused, each profile that read
    as signed in is marked signed out, with "Confluence moved to hosted sign-in — sign in
    again in Settings → Integrations".
  - *Until it is signed in again:* the kept values are passed over, so the server's address is still
    worked out and the health check finds the profile signed out. No thread is given
    its Confluence tools.
  - *Signing in again:* the Connect sheet sends none of the kept values. Once Atlassian's
    sign-in is kept, they are cleared from the profile.
- **No local files.** The CLI's `export --dest` and `attachments --download` wrote
  files on the node; the hosted server returns links and text instead.

## Triggers

None yet. Read on 2026-12-26, with no Atlassian account:

- **The tool is there.** `searchConfluence` takes `cloudId`, `cql`, `limit` and `cursor`, is
  listed outright (Primary), and is under `search:confluence:agent-interface`, a scope Read-only has
  (https://support.atlassian.com/atlassian-ai-gateway/docs/supported-tools/,
  https://github.com/DataDog/datadog-agent/pull/62854).
- **An edit can't be told from the last one.** Atlassian's own notes say its results carry
  `lastModified` only in words ("about 4 hours ago") and that `expand` is ignored
  (https://github.com/atlassian/atlassian-mcp-server,
  `skills/teamwork-graph-context/references/tool-reference.md`). The words change by themselves,
  and no version comes with them.
- **The tool that has exact dates**, `listConfluenceContentVersions`, is reached only through
  `executeRead`, whose name says it runs what it is given, and a trigger calls no such tool.
- **Where the results are** in the answer (the name of the list) is in no source found, so a
  trigger for new pages, which would need no date, waits for that alone.

To add them: sign in and read one answer of `searchConfluence`.

## Known limits

- **Allowed domains.** Atlassian holds an OAuth client's redirect address to each
  organization's list of allowed domains
  (https://support.atlassian.com/security-and-access-policies/docs/available-atlassian-rovo-mcp-server-domains/).
  The default list has `127.0.0.1` and `localhost`, not a hub's own `https://`
  address, so an organization admin may have to add it. Registration and
  `/authorize` both answer before the organization is known, so the checks above do
  not cover this.
- **Cloud only.** Confluence Data Center and Server are not reached.

## Not checked yet

The server answers nothing before sign-in, and none has finished yet: the one on
2026-12-31 stopped at the token's audience. The next should confirm the tool
list and its `readOnlyHint` annotations, whether the token answer or the token itself
carries `scope`, whether that `aud` also names `ari:cloud:confluence::site/<uuid>`
(listed by the same form, not seen), which of the two issuers the token's `iss` names
(any other is refused, and named in the error), that a Read-only
sign-in is refused a write, that the loopback callback works where a hub has no
`https://` address, and whether an organization with the default domain list accepts a
hub's own `https://` callback.

## Re-audit

Re-check the address, the metadata above, the scopes and the tool names when
Atlassian changes its MCP documentation
(https://developer.atlassian.com/cloud/rovo-mcp/). There is no version to pin.
