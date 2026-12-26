# Audit: ShipHero (`dev.pill.shiphero`)

Audited 2026-12-20. The server's metadata and its authorization server were read live in a clean cloud sandbox, with
no account and no token, and the authorization endpoint was asked to start a sign-in with Pill's client document and
with ShipHero's published client. No ShipHero account was signed in.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.shiphero.com/mcp` (Streamable HTTP), run by ShipHero |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin and no CVE surface on a machine |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE `S256`, ShipHero's published public client (`byo_client`, `none`) |
| Levels | `read_only` and `standard`, Read-only held by scopes (`read_only_enforcement: "oauth_scopes"`, `require_granted_scope: true`) |
| Category | `business_finance` / `payments_shops`, beside Shippo and Shopify |

## Upstream choice

ShipHero's GraphQL Public API needs a long-lived refresh token minted from a user's own password, with no read-only
form. Its hosted MCP server (https://developer.shiphero.com/shiphero-ai-toolkit/mcp/, read 2026-12-20) signs in with
OAuth and lets the person pick read-only or read-write on ShipHero's own screen, so it is the way in here.

## Live checks (2026-12-20, no token)

- `POST https://mcp.shiphero.com/mcp` (MCP `initialize`): **HTTP 401**,
  `WWW-Authenticate: Bearer error="invalid_token", error_description="Authentication required", resource_metadata="https://mcp.shiphero.com/.well-known/oauth-protected-resource/mcp"`,
  on the server's own origin. The root document and `/.well-known/oauth-authorization-server` on that host are 404.
- **RFC 9728**, the path-inserted document, HTTP 200: `resource` is `https://mcp.shiphero.com/mcp` exactly,
  `authorization_servers` is `["https://login.shiphero.com/"]`, `scopes_supported` is
  `["read:public-api", "read-write:public-api"]`, `bearer_methods_supported` `["header"]`.
- **RFC 8414** `https://login.shiphero.com/.well-known/oauth-authorization-server` (and the OpenID document, the same),
  HTTP 200: `issuer` `https://login.shiphero.com/` (exactly the one named), `authorization_endpoint` `/authorize`,
  `token_endpoint` `/oauth/token`, both on `login.shiphero.com`; `code_challenge_methods_supported`
  `["S256", "plain"]`; `token_endpoint_auth_methods_supported` includes `none`;
  `client_id_metadata_document_supported: true`; no `registration_endpoint`.
- **Pill's client document is not taken.** `GET /authorize` with `client_id=https://pill.dev/oauth/client.json`,
  `redirect_uri=http://127.0.0.1:51180/`, an S256 challenge and `resource=https://mcp.shiphero.com/mcp`: **HTTP 400**,
  `invalid_request : Unknown client: https://pill.dev/oauth/client.json`. ShipHero's docs explain it: to use a client
  document, an agent's maker emails `mcp@shiphero.com` its name and document address to be added. With no
  registration endpoint, dynamic registration is not offered either.
- **ShipHero's published client is.** ShipHero documents one client id for "clients that use a preconfigured OAuth
  client ID": `00ks8TNFn5J9SrqePsRSHKmiakONdWjU`, callback port `41592`, scopes
  `read:public-api read-write:public-api`. `GET /authorize` with that client, `redirect_uri`
  `http://localhost:41592/oauth/callback` or `http://127.0.0.1:41592/oauth/callback`, an S256 challenge,
  `scope=read:public-api offline_access` and `resource=https://mcp.shiphero.com/mcp`: **HTTP 302** to ShipHero's
  log-in page, both times. With `redirect_uri=http://localhost:51180/`: **HTTP 403**, `unauthorized_client : Callback
  URL mismatch`, so ShipHero holds the client to its registered callbacks.
- With that client and `resource=https://mcp.shiphero.com/mcp-bogus-int10`: **HTTP 302** back to the callback with
  `error=access_denied&error_description=Service not found: https://mcp.shiphero.com/mcp-bogus-int10`. ShipHero's
  authorization server reads the RFC 8707 `resource` as the token's audience, so the token is minted for
  `https://mcp.shiphero.com/mcp` and no `token_audiences` entry is needed.

`permissions.network` is `mcp.shiphero.com` (the server) and `login.shiphero.com` (the authorization server and its
token endpoint).

## Sign-in

- `registration: "byo_client"` with ShipHero's published `client_id` written out (it is public: ShipHero prints it in
  its setup guide for any MCP client), `token_endpoint_auth_method: "none"` (a public PKCE client; no secret exists).
- `redirect_uri` is pinned to `http://127.0.0.1:41592/oauth/callback`, one of the client's registered callbacks, so the
  member pastes the address the browser lands on back into Pill (setup steps say so).
- When ShipHero adds Pill's client document (`https://pill.dev/oauth/client.json`) at Pill's request, this entry can
  move to `registration: "cimd"`; until then the published client is the documented way in.
- The ShipHero user needs API access, which only an account administrator turns on (Users & Roles, Enable API
  Access); otherwise calls fail with "Public API access is disabled for this user".

## Levels: Read-only and Standard

ShipHero's sign-in screen offers read-only or read-write, and its docs say read-write "lets the MCP client create,
update, or delete data in your ShipHero account, including products, orders, shipments, and more". The server's tools
(from ShipHero's directory listing) are `shiphero_mcp_instructions`, `shiphero_schema_search`,
`shiphero_schema_describe`, `shiphero_schema_validate`, `shiphero_query_execute` and `shiphero_mutation_execute`.

- `scopes.read_only`: `read:public-api`, `offline_access`.
- `scopes.standard`: `read:public-api`, `read-write:public-api`, `offline_access`.
- **How Read-only holds.** `oauth_scopes` with `require_granted_scope`: a Read-only profile asks for
  `read:public-api` alone, and the hub refuses every tool unless the token says it was granted no more. If the person
  picks read-write on ShipHero's screen anyway, the grant names `read-write:public-api` and the profile is refused
  until it signs in again with read-only (the tips say so).
- Why not `both`: whether ShipHero marks `shiphero_query_execute` `readOnlyHint` is not documented, and a single
  GraphQL tool per verb leaves scopes as the boundary ShipHero itself enforces.

## Containment and guidance

- `hub_direct`: the hub calls the server itself; no program, no files, no Keychain on any machine.
- `isolation: oauth_token_set`: each profile's tokens are its own, so two ShipHero accounts are two profiles.
- Safety notes: hosted and closed source; mutations change the live warehouse and are confirmed first; queries are
  validated and kept narrow (they spend ShipHero's AI Toolkit credits, a pool separate from the Public API's).
- No webhooks: ShipHero's change notifications are webhooks, which Pill never uses. No triggers yet (Triggers, below). No telemetry setting applies.

## Triggers

None yet. Orders and stock are read through `shiphero_query_execute` alone, which takes GraphQL; the other tools explain or change things. Pill refuses a trigger whose tool's name says it runs or changes something (`writes_by_name`). If that is ever let through, the query stays one fixed text: a trigger never fills a parameter or a cursor into it. Looked for on 2026-12-26.

## Still to check with an account

Sign in once on a ShipHero account: whether `offline_access` returns a refresh token for this client, the token's
`scope` and `aud`, the real `tools/list` and its annotations, and that a Read-only profile is refused a mutation.
