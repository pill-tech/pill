# Audit: Ramp (`dev.pill.ramp`)

Audited 2026-12-18. The server's metadata, sign-in endpoints and client registration were read live in a clean cloud
sandbox, with no account and no token. No Ramp account was signed in.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.ramp.com/mcp` (Streamable HTTP), run by Ramp |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin and no CVE surface on a machine |
| Sign-in | `remote_mcp_oauth`: OAuth with PKCE `S256` and Ramp's registration endpoint, a public client, a pinned loopback redirect |
| Levels | `read_only` and `standard`, Read-only held by tool annotations (`read_only_enforcement: "tool_annotations"`) |
| Category | `business_finance` / `accounting_finance` |

## Upstream choice

Ramp offers three ways in (https://agents.ramp.com/docs/guides/connecting, updated 2026-12-16): the hosted MCP, the
Ramp CLI and the Developer API. The Developer API needs an OAuth app with a client secret, chosen scopes and Ramp's
review, and leaves approvals and webhooks to the integrator. The hosted MCP signs in as the person, follows their Ramp
role, and offers a Read-only choice on Ramp's own consent screen, so it is the entry Pill ships. The CLI is a candidate
for a later local entry once it is audited on its own.

## Live checks (2026-12-18, no token)

- `POST https://mcp.ramp.com/mcp` (MCP `initialize`): **HTTP 401** `{"detail":"No access token provided"}`,
  `WWW-Authenticate: Bearer resource_metadata="https://mcp.ramp.com/.well-known/oauth-protected-resource/mcp"`.
- **RFC 9728** at that address, HTTP 200: `resource` is `https://mcp.ramp.com/mcp` exactly, `authorization_servers`
  is `["https://mcp.ramp.com"]`, `bearer_methods_supported` is `["header"]`, and `scopes_supported` lists 70 scopes.
  (The root document names the origin, `https://mcp.ramp.com`; the challenge's own document is the one read, and it
  names the server exactly.)
- **RFC 8414** `https://mcp.ramp.com/.well-known/oauth-authorization-server`, HTTP 200: `issuer`
  `https://mcp.ramp.com` (the one named), `authorization_endpoint` `https://mcp.ramp.com/oauth/authorize?auth_level=auto`
  (a query of its own, which Pill keeps and adds to with `&`), `token_endpoint`
  `https://api.ramp.com/developer/v1/token`, `registration_endpoint` `https://mcp.ramp.com/register`,
  `code_challenge_methods_supported: ["S256"]`, `token_endpoint_auth_methods_supported` including `none`, grants
  `authorization_code` and `refresh_token`, `client_id_metadata_document_supported: true`.
- **Registration**: `POST /register` with a loopback redirect, and again with an `https://` callback: **HTTP 200**
  both times, with the **same** `client_id` and an empty `client_secret`. Ramp answers every registration with one
  shared client and checks redirects against its own list.
- `GET /oauth/authorize` with that client: **HTTP 307** to `https://app.ramp.com/v1/authorize`, carrying the scopes
  asked for, the redirect, `state` and the S256 challenge. Ramp's help center ("Ramp MCP overview", updated
  2026-12-15): "Custom clients and MCP gateways ... Ramp must allowlist the redirect URI first." The redirect check
  runs on Ramp's sign-in page itself, so it could not be read without an account.

Ramp's server sits behind Cloudflare, which answers Python's default `User-Agent` (`Python-urllib/3.12`) with **HTTP
403** ("Error 1010: Access denied") before the server sees the call; with no `User-Agent`, as Pill's hub sends, or
`curl`, the 401 above came back (2026-12-18).

`permissions.network`: `mcp.ramp.com` (the server, its metadata, registration and authorization) and `api.ramp.com`
(its token endpoint). The sign-in pages on `app.ramp.com` open in the member's browser, never from Pill.

## Sign-in

- **Pinned loopback redirect**, `redirect_uri: "http://127.0.0.1:51131/"`. Every registration shares one Ramp
  client, and Ramp lets only redirects on its own list receive a sign-in. Desktop MCP clients sign in to Ramp through
  loopback redirects, while a hub's own `https://` callback would first need a request to Ramp. So the member signs
  in in their browser, lands on the loopback address (which does not load) and pastes it back; the third
  `setup_steps` entry says so.
- Scopes are left to the server: Ramp's docs say "Ramp MCP and Ramp CLI sign in with OAuth, but you don't choose
  scopes. A connection can do what the connecting user's Ramp role allows, within the access level chosen at
  sign-in." The hub then asks for what `scopes_supported` lists, which Ramp passes on to its consent screen.
- **30-day connections.** "Connections expire after 30 days. To renew one, reconnect from your AI tool." Ramp also
  rotates the refresh token on each refresh. A tip and a safety note say so.

## Levels: Read-only and Standard

Ramp's consent screen asks for **Full access** (its default) or **Read-only**. From Ramp's Authorization guide: "A
read-only connection gets read scopes only: Ramp MCP doesn't list tools that make changes. Write requests fail with
`403 Forbidden` and error code `DEVELOPER_7100`."

- `read_only_enforcement: "tool_annotations"`: on a Read-only profile the hub lists and runs only tools marked
  `readOnlyHint: true` and never `destructiveHint: true`, whatever Ramp granted. Pill can't choose Ramp's access
  level for the member, and the scopes it asks for are not what decides it, so scopes can't hold Read-only here.
- `setup_steps` and `setup_note` tell the member to choose Read-only on Ramp's screen for a Read-only profile, so
  Ramp holds it too.
- Not seen without an account: whether every Ramp read tool carries `readOnlyHint`. A read tool without it is hidden
  from a Read-only profile, never run; that fails closed.
- Approvals: "If you're an approver, the AI tool can approve or reject transactions, reimbursements, bills, and
  requests on your behalf. Approving a bill can send it to payment." A tip and a safety note say so.

## Containment and guidance

- `hub_direct`: the hub calls the server itself; no program, no files, no Keychain on any machine.
- `isolation: oauth_token_set`: each profile's tokens are its own. Ramp also accepts any unused path
  `https://mcp.ramp.com/<business-identifier>/mcp` so that each connection keeps its own sign-in; Pill keeps one
  sign-in per profile already, so the plain address is used.
- Pill holds every change until the member approves a pre-flight saying its operation, its amount and every other value
  the call carries (a memo, a note, a description, metadata and the agent's own reason aside); a bill's, draft's, reimbursement's or request's amount and payee are read first
  (`crates/hub/src/integrations/preflight/hosted.rs`, checked against Ramp's public spec,
  `https://api.ramp.com/v1/public/agent-tools/spec`). `ramp_get_agent_card_creds` is held as a payment: that spec marks
  it as moving money, though it gives out a token to pay with and completes no purchase itself. `ramp_pay_with_x402` is
  refused: its amount is in the asset's own units. Reads, drafts, a receipt uploaded or put on a reimbursement, and a memo
  alone pass; `ramp_attach_receipt_to_transaction` (it can take a receipt off another transaction) and a contract's upload
  link (its terms follow from the file) are held. No currency is ever assumed: a request whose record does
  not say one is refused, a fund's limit is in the currency its record says, and `ramp_issue_one_off_funds` is refused, as
  Ramp issues in the entity's own currency and no tool says it. Pill reads a currency only where the tool's own argument in
  that spec is (`currency`, `currency_code`, `spend_currency`; `amount_usd` is dollars). The tools that take none are
  refused: `ramp_submit_flight_booking`, `ramp_submit_hotel_booking`, `ramp_submit_car_rental_booking`,
  `ramp_accept_booking_price_update`, `ramp_submit_flight_modification`, `ramp_fund_x402_wallet`,
  `ramp_withdraw_x402_wallet`, and `ramp_create_accounts_receivable_product` with a price. A booking another person asked
  for can still be approved (`ramp_travel_request_action`): its record says its total and currency. `ramp_redeem_statement_credit` needs its points: with none
  it redeems them all.
- No webhooks: Ramp's change notifications are webhooks, which Pill never uses. Triggers are the hub's own calls (Triggers, below).
- No telemetry setting applies: nothing runs on a machine.

## Triggers

Read from Ramp's own tool reference (https://agents.ramp.com/docs/reference/agent-tools) and the specification it publishes (https://api.ramp.com/v1/public/agent-tools/spec), 2026-12-26. Not yet run against a live account.

| Trigger | Call | Every | Reads |
|---|---|---|---|
| `transactions.new` | `ramp_get_transactions` `{rationale, transactions_to_retrieve: "all_transactions_across_entire_business", page_size: 200, include_count: false}` | 300 s | `transactions`, by `transaction_uuid` |

- **What is proven how.** The specification gives this tool for MCP, `x-read-only: true`, with its arguments and its answer (`GetTransactionsResult`), newest first when no `sort` is sent.
- **`rationale` is required**: Ramp asks each caller why. It is one fixed sentence, with nothing of the member's in it.
- **What the member may see.** The widest scope is still held to their role in Ramp. Declined charges are never in it.
- **An old charge may look new.** If more rows leave the list than have come in since the first poll, older ones from past the first 200 move up, and may be passed on.
- **One doubt.** The specification lets `transaction_uuid` be "Entity UUID or alias returned by tools". An alias that differs from one call to the next would pass old charges on as new: compare two answers at the first sign-in.
- The hub calls it only if the signed-in `tools/list` marks it `readOnlyHint: true`.

## Still to check with an account

Sign in once on a Ramp account (or Ramp's sandbox, `https://demo-mcp.ramp.com/mcp`): confirm the loopback redirect is
accepted, read the real `tools/list` and its annotations, and check that a Read-only profile lists only read tools.
