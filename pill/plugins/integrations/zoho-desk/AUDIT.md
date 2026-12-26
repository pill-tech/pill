# Audit: Zoho Desk (`dev.pill.zoho-desk`)

Audited 2026-12-14. Every check ran in clean cloud sandboxes: one covering endpoints, metadata, regions and community repositories, and one covering directory listings, documentation pages and the `.sg`/`.uk` regions.

## Upstream and provenance

| | |
|---|---|
| Server | Zoho's own hosted MCP server for Zoho Desk |
| Address | `https://desk.zohomcp.{region.tld}/mcp/message` (Streamable HTTP), one per data center: see Regions |
| Publisher | Zoho Corporation |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Zoho |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

Listed in Claude's connector directory (https://claude.com/marketplace/connectors/zohodesk and `/zoho-desk`, HTTP 200) with US connector URL `https://desk.zohomcp.com/mcp/message` and documentation https://help.zoho.com/portal/en/kb/mcp/getting-started/articles/zoho-mcp-help-documentation (HTTP 200).

## Live checks (2026-12-14)

- `POST https://desk.zohomcp.com/mcp/message` (MCP `initialize`, no token) returns **HTTP 401** with `WWW-Authenticate: Bearer resource_metadata="https://desk.zohomcp.com/.well-known/oauth-protected-resource"`.
- **RFC 9728** `GET /.well-known/oauth-protected-resource` returns **HTTP 200**: `resource` `https://desk.zohomcp.com/mcp/message`, `authorization_servers` `["https://desk.zohomcp.com"]`.
- **RFC 8414** `GET /.well-known/oauth-authorization-server` returns **HTTP 200**:
  - `issuer` `https://desk.zohomcp.com`.
  - `authorization_endpoint` `https://mcp.zoho.com/mcp-client/98bc30f12c44e722c288b456ec737fed/zservices/oauth`.
  - `token_endpoint` and **`registration_endpoint`** (RFC 7591 dynamic client registration) under `https://mcp.zoho.com/baas/mcp/v1/oauth/98bc30f12c44e722c288b456ec737fed/zservices/`.
  - `code_challenge_methods_supported: ["S256"]`, `token_endpoint_auth_methods_supported: ["none", "client_secret_post"]`, grants `authorization_code` and `refresh_token`, and a revocation endpoint.
  - Dynamic registration plus S256 PKCE is what the hub's `remote_mcp_oauth` sign-in needs. Nothing else is asked of the member.
- Scopes advertised: `desk.fullaccess.all`, `desk.search.read`, `desk.community.all`, `desk.recyclebin.read`, `desk.recyclebin.create`, `desk.recyclebin.update` and `ZohoMCP.tool.execute`.

## Regions (re-checked 2026-12-14 UTC)

Zoho runs one copy of this server per data center, at `https://desk.zohomcp.<tld>/mcp/message`. The manifest now asks which one the member's account is in: `auth.fields` `region`, a `select` defaulting to `us`, whose options give `vars.tld`. `runtime.remote_mcp_url` is `https://desk.zohomcp.{region.tld}/mcp/message`. The validator lets only a `select`'s own options fill it, each a plain DNS name piece, so every host it can reach is in the table below and in `permissions.network`.

Unauthenticated probe in a clean cloud sandbox, 2026-12-14T23:46:53Z to 2026-12-14T23:47:08Z (UTC). For each data center: an MCP `initialize` POST with no token, the RFC 9728 metadata at the root and at the path, and the RFC 8414 metadata of the authorization server it names. No redirect was followed and no account was used.

| Region option | `tld` | MCP server | Answer | Sign-in host (authorize, token, register, revoke) |
|---|---|---|---|---|
| `us` | `com` | `desk.zohomcp.com` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.com` |
| `eu` | `eu` | `desk.zohomcp.eu` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.eu` |
| `in` | `in` | `desk.zohomcp.in` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.in` |
| `au` | `com.au` | `desk.zohomcp.com.au` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.com.au` |
| `ca` | `ca` | `desk.zohomcp.ca` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zohocloud.ca` |
| `sa` | `sa` | `desk.zohomcp.sa` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.sa` |
| `jp` | `jp` | `desk.zohomcp.jp` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.jp` |
| `ae` | `ae` | `desk.zohomcp.ae` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.ae` |
| `uk` | `uk` | `desk.zohomcp.uk` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.uk` |
| `sg` | `sg` | `desk.zohomcp.sg` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.sg` |

On every live data center:
- the 401's `WWW-Authenticate: Bearer` names `resource_metadata` on the server's own origin. The metadata's `resource` is the server's address exactly, and its one authorization server, `https://desk.zohomcp.<tld>`, is also the RFC 8414 `issuer`;
- the path form `/.well-known/oauth-protected-resource/mcp/message` answers 404, so the hub reads the address the challenge names;
- the authorization server offers PKCE `S256` and dynamic client registration, takes `token_endpoint_auth_methods_supported` `["none", "client_secret_post"]`, and does not advertise `client_id_metadata_document_supported`. The hub's `auto` registration therefore registers a public client with a loopback redirect;
- **Canada signs in on `mcp.zohocloud.ca`, not `mcp.zoho.ca`.** Every other data center signs in on `mcp.zoho.<tld>`.

`permissions.network` lists the 10 MCP hosts and the 10 sign-in hosts above.

## View Only check (2026-12-14 UTC)

Same job, same time. The question: does anything public advertise a vendor-enforced read-only or "View Only" sign-in for this fixed per-app server?

- **Metadata.** Across all 10 live data centers the RFC 8414 `scopes_supported` is the same list of 7 scopes, `ZohoMCP.tool.execute` among them. 2 are named `.read` (`desk.recyclebin.read`, `desk.search.read`), each for one area of the app, and none is a read-only sign-in for the whole server. Nothing public says a sign-in with only `.read` scopes holds this server's tools to reading: every action still runs through `ZohoMCP.tool.execute`.
- **Documentation.** These pages were fetched (all HTTP 200) and none mentions "View Only" or "read-only": https://www.zoho.com/us/books/help/mcp/zoho-books-mcp.html, https://www.zoho.com/cliq/help/platform/configure-zoho-cliq-mcp.html, https://help.zoho.com/portal/en/kb/mcp/getting-started/articles/zoho-mcp-help-documentation, https://www.zoho.com/mail/help/mcp/mcp-server-configuration.html, https://www.zoho.com/mcp/.
- **Signed-in check: not done.** No Zoho account was used, so whether a narrower consent screen or tool list exists for a signed-in member is unverified.

So Zoho Desk stays at `["standard"]` with no Read-only level: Pill never makes Read-only advisory. If a signed-in check shows a vendor-enforced read-only sign-in, Read-only can come back through `auth.remote_mcp_oauth.scopes` per level with `read_only_enforcement: "oauth_scopes"`.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Zoho itself. No program runs on any node, and nothing listens.
- **Sign-in.** `remote_mcp_oauth`, profiles `oauth_token_set`: the hub keeps each profile's tokens.
- **Data.** Everything read or changed goes through Zoho's servers. A `tips` entry and the first safety note say so.
- **Network.** `desk.zohomcp.<tld>` (the MCP endpoint and its metadata) and the data center's sign-in host (`mcp.zoho.<tld>`, or `mcp.zohocloud.ca` for Canada: the token, registration and revocation endpoints the hub calls), for each of the 10 data centers in Regions. The browser sign-in itself happens in the member's browser.
- **Triggers.** None yet (Triggers, below).
- **Access levels.** `standard` only. Zoho's directory listings for Books and CRM name four generic tools (`ZohoMCP_listTools`, `ZohoMCP_getSchema`, `ZohoMCP_getFeatures`, `ZohoMCP_executeTool`), and every read and write runs through `ZohoMCP_executeTool`. Every app's metadata asks for the same `ZohoMCP.tool.execute` scope, so the same four are expected here; the live tool list needs a signed-in session and wasn't read. The sign-in is full access (the scopes above). So neither per-level tool filtering (not yet available) nor a narrower sign-in can hold a Read-only grant, and Pill's Read-only is enforced or refused, never left to the agent. The integration therefore offers no Read-only level, and the last safety note says so.
- **Path back to Read-only.** Zoho's MCP console offers a vendor-enforced "View Only" level on Progressive Zoho MCP servers (help.zoho.com, Zoho MCP help documentation). Those are servers the member builds, whose address carries an API key, not the fixed per-app addresses used here, and `remote_mcp_oauth` can't express them today. If a signed-in check shows that this app's consent screen offers View Only (or per-app read-only consent), Read-only can come back as a vendor-held sign-in. The unauthenticated part of that check ran on 2026-12-14 (UTC) and found nothing (View Only check above); the signed-in part is still open.
- **No artificial fences.** The safety notes ask for confirmation only where the action reaches other people or can't be undone.

**Customer email.** A ticket reply emails the customer. The safety notes ask for the reply to be shown and confirmed before it is sent.

## Open-source alternatives considered

Pill prefers an audited open-source tool over a hosted server.

`vapvarun/zoho-desk-mcp-server`: no license file (GitHub `license: null`), no tags or releases, not on npm (`zoho-desk-mcp-server` 404). Rejected.

## Triggers

None yet. A ticket is not read by a tool of its own: this server is listed with four (Access levels, above), and every read goes through `ZohoMCP_executeTool`. Pill refuses a trigger whose tool's name says it runs or changes something (`writes_by_name`). The other three give lists of tools and their schemas. Another Zoho address, `claude-zohodesk.zohomcp.com`, is listed with tools such as `getTickets`; it is not this server, and would need an audit of its own. Looked for on 2026-12-26.

## Re-audit

Re-check the endpoint, its RFC 9728/8414 metadata and Zoho's directory listing when Zoho changes its MCP documentation. The daily `integrations-cve-audit` workflow has nothing to pin here.
