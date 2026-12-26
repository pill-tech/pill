# Audit: Mercury (`dev.pill.mercury`)

Audited 2026-12-18. The server's metadata, sign-in endpoints and client registration were read live in a clean cloud
sandbox, with no account and no token. No Mercury account was signed in.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.mercury.com/mcp` (Streamable HTTP), run by Mercury |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin and no CVE surface on a machine |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE `S256`, dynamic client registration (RFC 7591), a public client (`none`) |
| Levels | `read_only` and `standard`, Read-only held by scopes (`read_only_enforcement: "oauth_scopes"`) |
| Category | `business_finance` / `accounting_finance` |

## Upstream choice

Mercury's docs (https://docs.mercury.com/docs/connecting-mercury-mcp, updated 2026-12-16) say "Mercury does **not**
offer a non-hosted MCP at this time". Its REST API needs an API token made by an account admin, which can move money
without Mercury's in-app approval when it has write access; the hosted server turns every payment, transfer and new
recipient into a request that waits for approval in Mercury. So the hosted server is the safer and the only official
way in.

## Live checks (2026-12-18, no token)

- `POST https://mcp.mercury.com/mcp` (MCP `initialize`): **HTTP 401**,
  `WWW-Authenticate: Bearer error="invalid_token", error_description="Missing Authorization header", resource_metadata="https://mcp.mercury.com/.well-known/oauth-protected-resource/mcp"`.
  (Mercury's docs still say the 401 carries no `resource_metadata` and that only the root document is served; both
  are now served, and both name the same server.)
- **RFC 9728**, `/.well-known/oauth-protected-resource/mcp` and the root document, HTTP 200: `resource` is
  `https://mcp.mercury.com/mcp` exactly, `authorization_servers` is `["https://mcp.mercury.com/"]`, `resource_name`
  "Mercury MCP Server", and `scopes_supported` lists `read`, `offline_access` and every write scope below.
- **RFC 8414** `https://mcp.mercury.com/.well-known/oauth-authorization-server`, HTTP 200: `issuer`
  `https://mcp.mercury.com/` (the one named), `authorization_endpoint` `/authorize`, `token_endpoint` `/token`,
  `registration_endpoint` `/register`, all on `mcp.mercury.com`; `code_challenge_methods_supported: ["S256"]`;
  `token_endpoint_auth_methods_supported: ["client_secret_basic", "none", "private_key_jwt"]`; grants
  `authorization_code` and `refresh_token`; `client_id_metadata_document_supported: true`.
- **Registration**: `POST /register` with a loopback redirect (`http://127.0.0.1:<port>/`) and with an `https://`
  callback, each with `token_endpoint_auth_method: "none"`: **HTTP 201** both times, a `client_id` and no secret.
  Mercury stores the client as "Mercury MCP for <name>" (a name may not start with "Mercury"; Pill registers as
  "Pill").
- `GET /authorize` with that client, its redirect, an S256 challenge, `scope=read offline_access` and
  `resource=https://mcp.mercury.com/mcp`: **HTTP 302** to Mercury's own sign-in (`oauth2.mercury.com`, then
  `app.mercury.com/oauth2/login`), with `openid` added by Mercury. The same request with a redirect that was never
  registered: **HTTP 400** `Unregistered redirect_uri`, so Mercury holds the redirect to the registration.

**Mercury's CDN refuses some HTTP clients by name.** The same `initialize` sent with Python's default
`User-Agent` (`Python-urllib/3.12`) got **HTTP 403** from Cloudflare ("Error 1010: Access denied", a ban on the
client's signature), with no `WWW-Authenticate`; with no `User-Agent` at all, `curl/8.5.0` or `Pill/0.1` it got the 401
above (2026-12-18). Pill's hub sends no `User-Agent` on these calls, so it is answered like the second group. Ramp's
server sits behind the same kind of rule.

`permissions.network` is `mcp.mercury.com` alone: the server, its sign-in endpoints and its token endpoint all live
there. The browser's sign-in pages (`oauth2.mercury.com`, `app.mercury.com`) open in the member's browser, never from
Pill.

## Sign-in

- Registration is left to Pill's default (`auto`): with no client id and no Client ID Metadata Document named, the
  hub registers itself (RFC 7591) at sign-in, as Mercury's docs ask ("Your AI tool registers itself the first time it
  connects").
- Both Pill's own `https://` callback and a loopback redirect register, so no redirect is pinned and the hub's own
  callback is used.
- `offline_access` is asked for at both levels: Mercury returns a refresh token only for it ("Command line tools last
  longer, because Mercury returns a refresh token to any client that requests the `offline_access` scope").

## Levels: Read-only and Standard

Mercury gates each tool on a scope ("A connection without a tool's required scope cannot use that write tool") and
never widens an existing grant ("Existing read-only connections do not gain write access automatically").

| Scope | Tools | What happens |
|---|---|---|
| `read` | the read tools: accounts, balances, transactions, statements, recipients, categories, approval requests | reads only |
| `transactions:request` | `requestSendMoney` | a payment request; nothing is sent until approved in Mercury |
| `transfers:request` | `requestTransferMoney` | an internal transfer request; approved in Mercury |
| `recipients:request` | `createRecipient` | a recipient request; added only once approved in Mercury |
| `approval_requests:cancel` | `cancelApprovalRequest` | cancels a pending request; can't be undone |
| `categories:create`, `categories:edit` | `createCategory`, `editCategory` | at once |
| `transactions:update` | `updateTransaction`, `createAttachmentUploadUrl`, `attachUploadToTransaction` | at once |
| `budgets:manage` | `createBudget`, `updateBudget`, `archiveBudget`, `assignTransactionToBudget` | at once (business accounts) |
| `receipts:manage` | `createReceiptUploadUrl`, `matchReceipt` | at once (business accounts) |
| `reimbursements:manage` | `createReimbursement` and five more | at once; approving still needs the Mercury app |

- `scopes.read_only`: `read`, `offline_access`.
- `scopes.standard`: those, plus the ten write scopes in the table.
- Left out on purpose: `webhooks:read`, `webhooks:create` and `webhooks:edit` (Pill never uses webhooks), and the
  card, accounting, invoicing, spend-request and Books scopes (`cards:manage`, `accounting_fields:write`,
  `accounting_automation:write`, `spend_requests:manage`, `invoices:manage`, `ledgers:*`, `journal_entries:*`,
  `books_*`, `accrual_sources:*`, `payment_applications:*`), which Mercury's tool list does not document for this
  server today. Mercury runs Books tools behind its own Books setup.
- **How Read-only holds.** `oauth_scopes`: a Read-only profile asks for `read offline_access` alone, and the hub
  verifies the grant against what was asked for; the server refuses every write tool without its scope. Mercury's
  token answer was not seen (no account was signed in); where it names a scope, the hub reads it, and a write scope
  in it refuses every tool on a Read-only profile.
- Why not `both`: whether Mercury marks its read tools `readOnlyHint` is unverified, and scopes alone hold, since
  Mercury's server refuses a tool whose scope the token lacks.

## Containment and guidance

- `hub_direct`: the hub calls the server itself; no program, no files, no Keychain on any machine.
- `isolation: oauth_token_set`: each profile's tokens are its own, one set per profile, so two Mercury accounts are
  two profiles.
- Safety notes: hosted and closed source; payment, transfer and recipient tools only make requests, which agents must
  never call sent; show amount, currency, recipient and source account and confirm first; record changes apply at
  once and a cancelled request can't be restored.
- Pill holds every request and change until the member approves a pre-flight saying its amount, which account
  it leaves and which it reaches, and every other value it carries (a memo, a note, a description, metadata and the agent's own reason aside);
  a reimbursement approved by its id is read first, and refused where Mercury's record does not say its amount, its
  currency and whom it pays (`submitterUserId`). A payment, a transfer, a spend request and a budget are in US
  dollars, as Mercury documents them, and a reimbursement in its `currency`; another change that says an amount (a Books
  bill or invoice) is refused, as nothing says its currency
  (`crates/hub/src/integrations/preflight/hosted.rs`); reads, a draft budget and receipts pass. Mercury's own approval
  still follows, so the outward action stays open.
- No webhooks: Mercury's change notifications are webhooks, which Pill never uses. No triggers yet (Triggers, below).
- No telemetry setting applies: nothing runs on a machine.

## Triggers

None yet. `listTransactions` and `getApprovalRequest` are documented (https://docs.mercury.com/docs/supported-tools-on-mercury-mcp). Their arguments are published for REST alone, and they matter: REST gives the oldest first, 1,000 a page, unless told otherwise. Requests to approve a payment have tools of their own, whose names (`getSendMoneyApprovalRequest`) Pill reads as ones that send. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Still to check with an account

Sign in once on a Mercury account: read the token answer's `scope` (for `require_granted_scope`), the real
`tools/list` and its annotations, and confirm that a Read-only profile is refused `requestSendMoney`.
