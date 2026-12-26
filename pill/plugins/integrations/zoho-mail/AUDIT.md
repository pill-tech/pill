# Audit: Zoho Mail (`dev.pill.zoho-mail`)

Audited 2026-12-14. Every check (endpoints, metadata, regions, community repositories, directory listings, documentation pages, `.sg`/`.uk` regions) ran in clean cloud sandboxes.

## Upstream and provenance

| | |
|---|---|
| Server | Zoho's own hosted MCP server for Zoho Mail |
| Address | `https://mail.zohomcp.{region.tld}/mcp/message` (Streamable HTTP), one per data center: see Regions |
| Publisher | Zoho Corporation |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Zoho |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

Listed in Claude's connector directory (https://claude.com/marketplace/connectors/zohomail, HTTP 200) with US connector URL `https://mail.zohomcp.com/mcp/message` and documentation https://help.zoho.com/portal/en/kb/mcp/getting-started/articles/zoho-mcp-help-documentation. Zoho Mail's own MCP page, https://www.zoho.com/mail/help/mcp/mcp-server-configuration.html (HTTP 200), is the `setup_url`.

## Live checks (2026-12-14)

- `POST https://mail.zohomcp.com/mcp/message` (MCP `initialize`, no token) returns **HTTP 401** with `WWW-Authenticate: Bearer resource_metadata="https://mail.zohomcp.com/.well-known/oauth-protected-resource"`.
- **RFC 9728** `GET /.well-known/oauth-protected-resource` returns **HTTP 200**: `resource` `https://mail.zohomcp.com/mcp/message`, `authorization_servers` `["https://mail.zohomcp.com"]`.
- **RFC 8414** `GET /.well-known/oauth-authorization-server` returns **HTTP 200**:
  - `issuer` `https://mail.zohomcp.com`.
  - `authorization_endpoint` `https://mcp.zoho.com/mcp-client/1ce39ee4be50d86050ae795187f4b08b/zservices/oauth`.
  - `token_endpoint` and **`registration_endpoint`** (RFC 7591 dynamic client registration) under `https://mcp.zoho.com/baas/mcp/v1/oauth/1ce39ee4be50d86050ae795187f4b08b/zservices/`.
  - `code_challenge_methods_supported: ["S256"]`, `token_endpoint_auth_methods_supported: ["none", "client_secret_post"]`, grants `authorization_code` and `refresh_token`, and a revocation endpoint.
  - Dynamic registration plus S256 PKCE is what the hub's `remote_mcp_oauth` sign-in needs. Nothing else is asked of the member.
- Scopes advertised: `zohomail.messages.all`, `zohomail.folders.all`, `zohomail.accounts.all`, `zohomail.settings.all`, `zohomail.filters.all`, `zohomail.tags.all`, `zohomail.tasks.all`, `zohomail.reminders.all`, the organization scopes `zohomail.organization.accounts.all`, `.groups.all`, `.domains.all`, `.policy.all`, `.audit.all`, `.subscriptions.all`, `zohomail.partner.organization.all`, and `ZohoMCP.tool.execute`. The organization scopes only work for a Zoho Mail admin; a safety note keeps the agent off them unless the member asks.

## Regions (re-checked 2026-12-14 UTC)

Zoho runs one copy of this server per data center, at `https://mail.zohomcp.<tld>/mcp/message`. The manifest now asks which one the member's account is in: `auth.fields` `region`, a `select` defaulting to `us`, whose options give `vars.tld`. `runtime.remote_mcp_url` is `https://mail.zohomcp.{region.tld}/mcp/message`. The validator lets only a `select`'s own options fill it, each a plain DNS name piece, so every host it can reach is in the table below and in `permissions.network`.

Unauthenticated probe in a clean cloud sandbox, 2026-12-14T23:47:10Z to 2026-12-14T23:47:25Z (UTC). For each data center: an MCP `initialize` POST with no token, the RFC 9728 metadata at the root and at the path, and the RFC 8414 metadata of the authorization server it names. No redirect was followed and no account was used.

| Region option | `tld` | MCP server | Answer | Sign-in host (authorize, token, register, revoke) |
|---|---|---|---|---|
| `us` | `com` | `mail.zohomcp.com` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.com` |
| `eu` | `eu` | `mail.zohomcp.eu` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.eu` |
| `in` | `in` | `mail.zohomcp.in` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.in` |
| `au` | `com.au` | `mail.zohomcp.com.au` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.com.au` |
| `ca` | `ca` | `mail.zohomcp.ca` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zohocloud.ca` |
| `sa` | `sa` | `mail.zohomcp.sa` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.sa` |
| `jp` | `jp` | `mail.zohomcp.jp` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.jp` |
| `ae` | `ae` | `mail.zohomcp.ae` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.ae` |
| `uk` | `uk` | `mail.zohomcp.uk` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.uk` |
| `sg` | `sg` | `mail.zohomcp.sg` | 401, RFC 9728 and RFC 8414 metadata (HTTP 200) | `mcp.zoho.sg` |

On every live data center:
- the 401's `WWW-Authenticate: Bearer` names `resource_metadata` on the server's own origin. The metadata's `resource` is the server's address exactly, and its one authorization server, `https://mail.zohomcp.<tld>`, is also the RFC 8414 `issuer`;
- the path form `/.well-known/oauth-protected-resource/mcp/message` answers 404, so the hub reads the address the challenge names;
- the authorization server offers PKCE `S256` and dynamic client registration, takes `token_endpoint_auth_methods_supported` `["none", "client_secret_post"]`, and does not advertise `client_id_metadata_document_supported`. The hub's `auto` registration therefore registers a public client with a loopback redirect;
- **Canada signs in on `mcp.zohocloud.ca`, not `mcp.zoho.ca`.** Every other data center signs in on `mcp.zoho.<tld>`.

`permissions.network` lists the 10 MCP hosts and the 10 sign-in hosts above.

## View Only check (2026-12-14 UTC)

Same sandbox, same time. The question: does anything public advertise a vendor-enforced read-only or "View Only" sign-in for this fixed per-app server?

- **Metadata.** Across all 10 live data centers the RFC 8414 `scopes_supported` is the same list of 16 scopes, `ZohoMCP.tool.execute` among them. None is a read-only or view scope.
- **Documentation.** These pages were fetched (all HTTP 200) and none mentions "View Only" or "read-only": https://www.zoho.com/us/books/help/mcp/zoho-books-mcp.html, https://www.zoho.com/cliq/help/platform/configure-zoho-cliq-mcp.html, https://help.zoho.com/portal/en/kb/mcp/getting-started/articles/zoho-mcp-help-documentation, https://www.zoho.com/mail/help/mcp/mcp-server-configuration.html, https://www.zoho.com/mcp/.
- **Signed-in check: not done.** No Zoho account was used, so whether a narrower consent screen or tool list exists for a signed-in member is unverified.

So Zoho Mail stays at `["standard"]` with no Read-only level: Pill never makes Read-only advisory. If a signed-in check shows a vendor-enforced read-only sign-in, Read-only can come back through `auth.remote_mcp_oauth.scopes` per level with `read_only_enforcement: "oauth_scopes"`.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Zoho itself. No program runs on any node, and nothing listens.
- **Sign-in.** `remote_mcp_oauth`, profiles `oauth_token_set`: the hub keeps each profile's tokens.
- **Data.** Everything read or changed goes through Zoho's servers. A `tips` entry and the first safety note say so.
- **Network.** `mail.zohomcp.<tld>` (the MCP endpoint and its metadata) and the data center's sign-in host (`mcp.zoho.<tld>`, or `mcp.zohocloud.ca` for Canada: the token, registration and revocation endpoints the hub calls), for each of the 10 data centers in Regions. The browser sign-in itself happens in the member's browser.
- **Access levels.** `standard` only. Zoho's directory listings for Books and CRM name four generic tools (`ZohoMCP_listTools`, `ZohoMCP_getSchema`, `ZohoMCP_getFeatures`, `ZohoMCP_executeTool`), and every read and write runs through `ZohoMCP_executeTool`. Every app's metadata asks for the same `ZohoMCP.tool.execute` scope, so the same four are expected here; the live tool list needs a signed-in session and wasn't read. The sign-in is full access (the scopes above). So neither per-level tool filtering nor a narrower sign-in can hold a Read-only grant, and Pill's Read-only is enforced or refused, never left to the agent. The integration therefore offers no Read-only level, and the last safety note says so.
- **Path back to Read-only.** Zoho's MCP console offers a vendor-enforced "View Only" level on Progressive Zoho MCP servers (help.zoho.com, Zoho MCP help documentation). Those are servers the member builds, whose address carries an API key, not the fixed per-app addresses used here, and `remote_mcp_oauth` can't express them today. If a signed-in check shows that this app's consent screen offers View Only (or per-app read-only consent), Read-only can come back as a vendor-held sign-in. The unauthenticated part of that check ran on 2026-12-14 (UTC) and found nothing (View Only check above); the signed-in part is still open.
- **No artificial fences.** The safety notes ask for confirmation only where the action reaches other people or can't be undone.

**Messaging rule.** Standard sends, replies and forwards as the member, after they approve each send (in `tips` and `safety_notes`). Zoho's server has no read-only mode, so there is no Read-only level.

**Standing routes out.** A forwarding filter or rule, once created, keeps sending mail that outsiders wrote to another address. A safety note says never to set up anything that sends the member's mail to an outside address unless the member asked for exactly that.

## Triggers

None yet. No page of Zoho's that was read names this server's tools, and the ones expected cannot be polled.

- **Looked at 2026-12-26, signed out:** Zoho's pages describe building a server of one's own from chosen tools, not the tools of this one. From its sister servers it is expected to list four, with every read and write going through `ZohoMCP_executeTool` (Access levels, above). A trigger never calls a tool that runs whatever it is given.
- Once a signed-in `tools/list` shows a tool that reads Mail alone, marked `readOnlyHint: true`, one can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Open-source alternatives considered

Pill prefers an audited open-source tool over a hosted server.

See "zocli" below: the only open-source candidate for Mail was audited and rejected.

## zocli (`NextStat/zocli`): audited and rejected

Audited in a clean cloud sandbox: release, checksums, binary help, source at tag `v0.2.4` (commit `7f9029a0e91699fc034392a9d291aa7ce64925ed`), and the sign-in and credential code.

| | |
|---|---|
| Repository | https://github.com/NextStat/zocli, MIT, 1 star, last push 2026-03-17 (nine months idle) |
| Release | `v0.2.4`, 2026-03-17, five platforms plus `SHA256SUMS`; `sha256sum -c SHA256SUMS` passed for all five |
| Scope | Zoho Mail, Calendar and WorkDrive only (`add`, `accounts`, `use`, `whoami`, `status`, `login`, `logout`, `mail`, `calendar`, `drive`, `mcp`, `update`) |

| Asset | SHA-256 (matches `SHA256SUMS`) |
|---|---|
| `zocli-aarch64-apple-darwin.tar.gz` | `1b8159967714abb9939489ec8a07d91515e6e8abfe3fb2561d316e809a0793df` |
| `zocli-x86_64-apple-darwin.tar.gz` | `ccf0a7f659219f2833856a1dcecc63339f5bfc69ff6f154aaf2471f70152f04b` |
| `zocli-x86_64-unknown-linux-gnu.tar.gz` | `4d829d5a99c906ac5eb1446782b003285908f1f3fbf4ba99d76e6cf270d1e2ee` |
| `zocli-aarch64-unknown-linux-gnu.tar.gz` | `a287082c80ca8d9dc3be798445ff15df783e23c3ea09c79c5fd9b84c6e9c7843` |
| `zocli-x86_64-pc-windows-msvc.zip` | `0ffe7638b75dafa6df30e174fb79ac785c287b04861102a10451a0bb2dc3c8e7` |

The checksums are real, but the tool fails Pill's sign-in and isolation rules:

1. **A third party's OAuth app.** Unless `--client-id`/`--client-secret` are passed, `zocli add` uses "the shared/default zocli OAuth app" (`src/commands.rs` around L399, `src/account_store.rs` L181). The member's Zoho mail and files tokens would be issued to an OAuth client NextStat controls.
2. **Interactive two-step sign-in, no token hand-off.** `zocli add <email>` writes `accounts.toml`, then `zocli login` opens a loopback callback on `127.0.0.1:9004` (`src/commands.rs` L1169). There is no variable that takes a token Pill holds, so Pill's own sign-in can't be used.
3. **Credentials.** They are kept in the OS keyring under service `com.nextstat.zocli`, keyed `<account>:<service>`, or as plaintext TOML with `ZOCLI_SECRET_BACKEND=file`. The code's own error calls the latter "legacy plaintext storage" (`src/credential_store.rs` L237). A Linux node without Secret Service would need the plaintext file.
4. **Self-update and listeners.** `zocli update` self-replaces the binary from GitHub Releases (`self-replace`, `ZOCLI_UPDATE_BASE_URL`), and the MCP server exposes a `zocli.update.check` tool that calls GitHub. `mcp --transport http --listen` starts an HTTP server, and `mcp install` writes other clients' configs. These could be blocked; items 1 to 3 cannot.

Zoho's own hosted servers were shipped instead: `zoho-mail` and `zoho-workdrive`. Calendar has no Zoho-hosted server among the ones probed and is not covered.

## Re-audit

Re-check the endpoint, its RFC 9728/8414 metadata and Zoho's directory listing when Zoho changes its MCP documentation. The daily `integrations-cve-audit` workflow has nothing to pin here.
