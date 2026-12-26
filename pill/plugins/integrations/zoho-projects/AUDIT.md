# Audit: Zoho Projects (`dev.pill.zoho-projects`)

Audited 2026-12-14. Every check ran in clean cloud sandboxes: one for endpoints, metadata, regions and community repositories, and one for directory listings, documentation pages and the `.sg`/`.uk` regions.

## Upstream and provenance

| | |
|---|---|
| Server | Zoho's own hosted MCP server for Zoho Projects |
| Address | `https://projects.zohomcp.{region.tld}/mcp/message` (Streamable HTTP), one per data center: see Regions |
| Publisher | Zoho Corporation |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Zoho |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

Listed in Claude's connector directory (https://claude.com/marketplace/connectors/zohoprojects and `/zoho-projects`, HTTP 200) with US connector URL `https://projects.zohomcp.com/mcp/message` and documentation https://help.zoho.com/portal/en/kb/mcp/getting-started/articles/zoho-mcp-help-documentation (HTTP 200).

## Live checks (2026-12-14)

- `POST https://projects.zohomcp.com/mcp/message` (MCP `initialize`, no token) returns **HTTP 401** with `WWW-Authenticate: Bearer resource_metadata="https://projects.zohomcp.com/.well-known/oauth-protected-resource"`.
- **RFC 9728** `GET /.well-known/oauth-protected-resource` returns **HTTP 200**: `resource` `https://projects.zohomcp.com/mcp/message`, `authorization_servers` `["https://projects.zohomcp.com"]`.
- **RFC 8414** `GET /.well-known/oauth-authorization-server` returns **HTTP 200**:
  - `issuer` `https://projects.zohomcp.com`.
  - `authorization_endpoint` `https://mcp.zoho.com/mcp-client/1b4c0fe11467b83706dafb0932c3af96/zservices/oauth`.
  - `token_endpoint` and **`registration_endpoint`** (RFC 7591 dynamic client registration) under `https://mcp.zoho.com/baas/mcp/v1/oauth/1b4c0fe11467b83706dafb0932c3af96/zservices/`.
  - `code_challenge_methods_supported: ["S256"]`, `token_endpoint_auth_methods_supported: ["none", "client_secret_post"]`, grants `authorization_code` and `refresh_token`, and a revocation endpoint.
  - Dynamic registration plus S256 PKCE is what the hub's `remote_mcp_oauth` sign-in needs. Nothing else is asked of the member.
- Scopes advertised: `zohoprojects.fullaccess.all`, `workdrive.team.all`, `workdrive.workspace.all`, `workdrive.files.all`, `zohosearch.securesearch.read` and `ZohoMCP.tool.execute`. The WorkDrive scopes come with it (project documents live in WorkDrive); a safety note says so.

## Regions (re-checked 2026-12-14 UTC)

Zoho runs one copy of this server per data center, at `https://projects.zohomcp.<tld>/mcp/message`. The manifest now asks which one the member's account is in: `auth.fields` `region`, a `select` defaulting to `us`, whose options give `vars.tld`. `runtime.remote_mcp_url` is `https://projects.zohomcp.{region.tld}/mcp/message`. The validator lets only a `select`'s own options fill it, each a plain DNS name piece, so every host it can reach is in the table below and in `permissions.network`.

Unauthenticated probe in a clean cloud sandbox, 2026-12-14T23:47:27Z to 2026-12-14T23:47:44Z (UTC). For each data center: an MCP `initialize` POST with no token, the RFC 9728 metadata at the root and at the path, and the RFC 8414 metadata of the authorization server it names. No redirect was followed and no account was used.

| Region option | `tld` | MCP server | Answer | Sign-in host (authorize, token, register, revoke) |
|---|---|---|---|---|
| `us` | `com` | `projects.zohomcp.com` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.com` |
| `eu` | `eu` | `projects.zohomcp.eu` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.eu` |
| `in` | `in` | `projects.zohomcp.in` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.in` |
| `au` | `com.au` | `projects.zohomcp.com.au` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.com.au` |
| `ca` | `ca` | `projects.zohomcp.ca` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zohocloud.ca` |
| `sa` | `sa` | `projects.zohomcp.sa` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.sa` |
| `jp` | `jp` | `projects.zohomcp.jp` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.jp` |
| `ae` | `ae` | `projects.zohomcp.ae` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.ae` |
| `uk` | `uk` | `projects.zohomcp.uk` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.uk` |
| not offered | `sg` | `projects.zohomcp.sg` | HTTP 400 for the endpoint, 400 for its metadata (2026-12-14T23:47:44Z): not live | none |

On every live data center:
- the 401's `WWW-Authenticate: Bearer` names `resource_metadata` on the server's own origin. The metadata's `resource` is the server's address exactly, and its one authorization server, `https://projects.zohomcp.<tld>`, is also the RFC 8414 `issuer`;
- the path form `/.well-known/oauth-protected-resource/mcp/message` answers 404, so the hub reads the address the challenge names;
- the authorization server offers PKCE `S256` and dynamic client registration, takes `token_endpoint_auth_methods_supported` `["none", "client_secret_post"]`, and does not advertise `client_id_metadata_document_supported`. The hub's `auto` registration therefore registers a public client with a loopback redirect;
- **Canada signs in on `mcp.zohocloud.ca`, not `mcp.zoho.ca`.** Every other data center signs in on `mcp.zoho.<tld>`. `.sg` still answers HTTP 400 for both the endpoint and its metadata, as on 2026-12-14, so Singapore is not offered; the setup tip says so.

`permissions.network` lists the 9 MCP hosts and the 9 sign-in hosts above.

## View Only check (2026-12-14 UTC)

Same job, same time. The question: does anything public advertise a vendor-enforced read-only or "View Only" sign-in for this fixed per-app server?

- **Metadata.** Across all 9 live data centers the RFC 8414 `scopes_supported` is the same list of 6 scopes, `ZohoMCP.tool.execute` among them. One is named `.read` (`zohosearch.securesearch.read`), for search alone, and it is not a read-only sign-in for the whole server. Nothing public says a sign-in with only `.read` scopes holds this server's tools to reading: every action still runs through `ZohoMCP.tool.execute`.
- **Documentation.** These pages were fetched (all HTTP 200) and none mentions "View Only" or "read-only": https://www.zoho.com/us/books/help/mcp/zoho-books-mcp.html, https://www.zoho.com/cliq/help/platform/configure-zoho-cliq-mcp.html, https://help.zoho.com/portal/en/kb/mcp/getting-started/articles/zoho-mcp-help-documentation, https://www.zoho.com/mail/help/mcp/mcp-server-configuration.html, https://www.zoho.com/mcp/.
- **Signed-in check: not done.** No Zoho account was used, so whether a narrower consent screen or tool list exists for a signed-in member is unverified.

So Zoho Projects stays at `["standard"]` with no Read-only level: Pill never makes Read-only advisory. If a signed-in check shows a vendor-enforced read-only sign-in, Read-only can come back through `auth.remote_mcp_oauth.scopes` per level with `read_only_enforcement: "oauth_scopes"`.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Zoho itself. No program runs on any node, and nothing listens.
- **Sign-in.** `remote_mcp_oauth`, profiles `oauth_token_set`: the hub keeps each profile's tokens.
- **Data.** Everything read or changed goes through Zoho's servers. A `tips` entry and the first safety note say so.
- **Network.** `projects.zohomcp.<tld>` (the MCP endpoint and its metadata) and the data center's sign-in host (`mcp.zoho.<tld>`, or `mcp.zohocloud.ca` for Canada: the token, registration and revocation endpoints the hub calls), for each of the 9 data centers in Regions. The browser sign-in itself happens in the member's browser.
- **Access levels.** `standard` only. Zoho's directory listings for Books and CRM name four generic tools (`ZohoMCP_listTools`, `ZohoMCP_getSchema`, `ZohoMCP_getFeatures`, `ZohoMCP_executeTool`), and every read and write runs through `ZohoMCP_executeTool`. Every app's metadata asks for the same `ZohoMCP.tool.execute` scope, so the same four are expected here; the live tool list needs a signed-in session and wasn't read. The sign-in is full access (the scopes above). So neither per-level tool filtering nor a narrower sign-in can hold a Read-only grant, and Pill's Read-only is enforced or refused, never left to the agent. The integration therefore offers no Read-only level, and the last safety note says so.
- **Path back to Read-only.** Zoho's MCP console offers a vendor-enforced "View Only" level on Progressive Zoho MCP servers (help.zoho.com, Zoho MCP help documentation). Those are servers the member builds, whose address carries an API key, not the fixed per-app addresses used here, and `remote_mcp_oauth` can't express them today. If a signed-in check shows that this app's consent screen offers View Only (or per-app read-only consent), Read-only can come back as a vendor-held sign-in. The unauthenticated part of that check ran on 2026-12-14 (UTC) and found nothing (View Only check above); the signed-in part is still open.
- **No artificial fences.** The safety notes ask for confirmation only where the action reaches other people or can't be undone.

**Category.** `projects_tasks` has no shelves, so `subcategory` is left out.

## Triggers

None yet. No page of Zoho's that was read names this server's tools, and the ones expected cannot be polled.

- **Looked at 2026-12-26, signed out:** Zoho's pages describe building a server of one's own from chosen tools, not the tools of this one. From its sister servers it is expected to list four, with every read and write going through `ZohoMCP_executeTool` (Access levels, above). A trigger never calls a tool that runs whatever it is given.
- Once a signed-in `tools/list` shows a tool that reads Projects alone, marked `readOnlyHint: true`, one can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Open-source alternatives considered

Pill prefers an audited open-source tool over a hosted server.

`amosbake/zoho-projects-mcp`: MIT, one tag `v0.3.0` with no GitHub release, not on PyPI (`zoho-projects-mcp` 404) or npm. Nothing pinned to install, so rejected.

## Re-audit

Re-check the endpoint, its RFC 9728/8414 metadata and Zoho's directory listing when Zoho changes its MCP documentation. The daily `integrations-cve-audit` workflow has nothing to pin here.
