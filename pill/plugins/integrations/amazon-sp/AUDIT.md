# Audit: Amazon Selling Partner (`dev.pill.amazon-sp`)

Audited 2026-12-20. The server's metadata and its authorization server were read live in a clean cloud sandbox, with
no account and no token, and Seller Central's authorization endpoint was asked to start a sign-in with Pill's client
document. No seller account was signed in.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://sellingpartner-ai.amazon.com/mcp` (Streamable HTTP), run by Amazon |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin and no CVE surface on a machine |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE `S256`, Pill's Client ID Metadata Document (`https://pill.dev/oauth/client.json`), a public client (`none`) |
| Levels | `read_only` and `standard`, Read-only held by tool annotations (`read_only_enforcement: "tool_annotations"`) |
| Category | `business_finance` / `payments_shops`, beside Shopify |

## Upstream choice

The Selling Partner API (SP-API) itself needs a registered developer application, an LWA client secret and an
application review before it reaches a seller's data. Amazon's hosted Selling Partner connector
(https://github.com/amzn/selling-partner-agentic-toolkit, read 2026-12-20) is the same data behind Seller Central's
own consent screen, limited to the signed-in user's Seller Central roles, with every write drafted for the seller's
approval. It is the way in here. Amazon describes it as a beta for US stores
(https://sell.amazon.com/blog/announcements/amazons-selling-partner-plugin-ads-mcp), with a waitlist for some clients;
the setup note and tips say so.

## Live checks (2026-12-20, no token)

- `https://pill.dev/oauth/client.json`, HTTP 200: `client_id` is that same address, `redirect_uris` is
  `["http://127.0.0.1:51180/"]`, `token_endpoint_auth_method` `none`.
- `POST https://sellingpartner-ai.amazon.com/mcp` (MCP `initialize`): **HTTP 401**,
  `WWW-Authenticate: Bearer resource_metadata="https://sellingpartner-ai.amazon.com/.well-known/oauth-protected-resource/mcp"`,
  on the server's own origin. The root documents are 404.
- **RFC 9728**, the path-inserted document, HTTP 200: `resource` is `https://sellingpartner-ai.amazon.com/mcp` exactly,
  `authorization_servers` is `["https://sellingpartner-ai.amazon.com/mcp"]`. No `scopes_supported`.
- **RFC 8414**, path inserted, `https://sellingpartner-ai.amazon.com/.well-known/oauth-authorization-server/mcp`,
  HTTP 200: `issuer` `https://sellingpartner-ai.amazon.com/mcp` (exactly the one named),
  `authorization_endpoint` `https://sellercentral.amazon.com/apps/agents/authorize`,
  `token_endpoint` `https://api.amazon.com/auth/o2/token` (Login with Amazon), grants `authorization_code` and
  `refresh_token`, `code_challenge_methods_supported: ["S256"]`, `token_endpoint_auth_methods_supported`
  `["none", "client_secret_post", "private_key_jwt"]`, `client_id_metadata_document_supported: true`; no
  `registration_endpoint`. The OpenID forms are 404, as the hub reads the RFC 8414 form first.
- `GET https://sellercentral.amazon.com/apps/agents/authorize` with `client_id=https://pill.dev/oauth/client.json`,
  `redirect_uri=http://127.0.0.1:51180/`, an S256 challenge and `resource=https://sellingpartner-ai.amazon.com/mcp`:
  **HTTP 302** to Amazon's sign-in (`sellercentral.amazon.com/ap/signin`, then `na.account.amazon.com/ap/sso`), with
  the whole request kept as its return address. Amazon raised no client error before sign-in; whether it holds an
  unlisted client to its beta list after sign-in can only be seen with a seller account.

`permissions.network` is `sellingpartner-ai.amazon.com` (the server and both metadata documents),
`sellercentral.amazon.com` (the authorization endpoint) and `api.amazon.com` (the token endpoint). Amazon's sign-in
pages open in the member's browser.

## Sign-in

- `registration: "cimd"` with `cimd_url` `https://pill.dev/oauth/client.json`: the hub reads the document before the
  browser opens and sends the browser back only to an address it lists.
- `redirect_uri` is pinned to `http://127.0.0.1:51180/`, the one address the document lists, so the member pastes the
  address the browser lands on back into Pill (setup steps say so).
- No scopes are asked for: the server publishes none, and access follows the signed-in user's Seller Central roles.
  An account admin grants other users agent access under Manage Agents in Seller Central (tips).
- Every request names the server as its RFC 8707 `resource`. A JWT access token naming another audience is refused by
  the hub; Amazon's own token format was not seen without an account.

## Levels: Read-only and Standard

Amazon's directory listing names the server's tools: `accounts_getMerchants`, `search_tools`, `get_tool_schema`,
`call_read_only_tool`, `call_write_tool`, `functional_feedback`, `sellerAssistant_sellerAssistantCreate` and
`sellerAssistant_sellerAssistantGet`. Reads and writes go through separate tools, and Amazon drafts each write for the
seller's approval.

- **How Read-only holds.** `tool_annotations`: a Read-only profile lists and calls only the tools the server marks
  `readOnlyHint: true` and never `destructiveHint: true`. `call_write_tool` and anything Amazon does not mark read-only
  are refused there.
- No scopes exist to hold it by, so `oauth_scopes` and `both` do not apply. Until a signed-in `tools/list` shows the
  annotations, a Read-only profile may offer fewer tools than expected; it never offers a write.
- Standard calls `call_write_tool`, which drafts a listing, price or inbound shipment change that waits for the
  seller's approval; agents are told never to call a draft done and to give no pricing advice of their own.

## Containment and guidance

- `hub_direct`: the hub calls the server itself; no program, no files, no Keychain on any machine.
- `isolation: oauth_token_set`: each profile's tokens are its own, so two seller accounts are two profiles.
- Safety notes: hosted and closed source; name the store and marketplace (`accounts_getMerchants`) before any change;
  drafts are not changes; no pricing advice.
- No webhooks: Amazon's notifications are SQS or EventBridge deliveries, which this entry does not use. No triggers yet (Triggers, below). No telemetry
  setting applies.

## Triggers

None yet. Orders are not read by a tool of their own: this server lists `search_tools`, `get_tool_schema`, `call_read_only_tool` and `call_write_tool`, and every business read goes through `call_read_only_tool`. Pill refuses a trigger whose tool's name says it runs or changes something (`writes_by_name`). Amazon's toolkit (https://github.com/amzn/selling-partner-agentic-toolkit) names no tool that lists orders either, only `sales_getOrderMetrics`, totals over a period that must be given. Looked for on 2026-12-26.

## Still to check with an account

Sign in once on a US seller account: that Amazon takes Pill's client document past sign-in, the token's format and
`aud`, the real `tools/list` and its annotations, and that a Read-only profile is refused `call_write_tool`.
