# Audit: Brex (`dev.pill.brex`)

Audited 2026-12-20. The server's metadata and both of its authorization servers were read live in a clean cloud
sandbox, with no account and no token. No client was registered and no Brex account was signed in.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://api.brex.com/mcp` (Streamable HTTP), run by Brex |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin and no CVE surface on a machine |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE `S256`, dynamic client registration (RFC 7591), a public client (`none`) |
| Levels | `read_only` and `standard`, Read-only held by scopes and tool annotations together (`read_only_enforcement: "both"`, `require_granted_scope: true`) |
| Category | `business_finance` / `accounting_finance`, beside Ramp and Mercury |

## Upstream choice

Brex's Developer API takes admin-made API tokens, which reach whatever scopes the admin gave them. Brex's hosted MCP
server (https://developer.brex.com/docs/mcp, read 2026-12-20; beta) lets any employee sign in with OAuth and acts with
that person's own Brex permissions and the scopes they approve, and Brex never returns card numbers, CVVs or expiry
dates through it. It is the way in here. An admin first accepts the Developer API agreement and turns on the
**Brex in AI assistants** beta (setup steps).

## Live checks (2026-12-20, no token)

- `POST https://api.brex.com/mcp` (MCP `initialize`): **HTTP 401**,
  `WWW-Authenticate: Bearer realm="api", error="invalid_token", error_description="Missing or invalid Authorization header", authorization_uri="https://accounts-api.brex.com/oauth2/default/v1/authorize", resource_metadata="https://api.brex.com/.well-known/oauth-protected-resource/mcp"`,
  on the server's own origin. The root `/.well-known/oauth-protected-resource` is 404.
- **RFC 9728**, the path-inserted document, HTTP 200: `resource_name` "Brex MCP Server", `resource`
  `https://api.brex.com` (the server's origin, not its full address), `authorization_servers`
  `["https://api.brex.com", "https://accounts-api.brex.com/oauth2/default"]`, `bearer_methods_supported` `["header"]`,
  and `scopes_supported` listing `openid`, `offline_access`, `email` and the Brex scopes below.
  Pill's hub takes an origin as `resource` only from a server's own root or exact path-inserted document, and this is
  the exact path-inserted one, so discovery holds; the RFC 8707 `resource` every request then names is
  `https://api.brex.com/`, what Brex declared.
- **RFC 8414** `https://api.brex.com/.well-known/oauth-authorization-server` (the first server named), HTTP 200:
  `issuer` `https://api.brex.com` (exactly the one named), `authorization_endpoint`
  `https://api.brex.com/oauth/authorize`, `token_endpoint`
  `https://accounts-api.brex.com/oauth2/default/v1/token`, `registration_endpoint` `https://api.brex.com/v3/clients`,
  `revocation_endpoint` on `accounts-api.brex.com`, `code_challenge_methods_supported: ["S256"]`,
  `token_endpoint_auth_methods_supported: ["none", "client_secret_post"]`, the same `scopes_supported`. Every endpoint
  is a public `https://` address on `api.brex.com` or `accounts-api.brex.com`.
- The second server, `https://accounts-api.brex.com/oauth2/default` (Okta), answers its RFC 8414 and OpenID
  documents too (its own `registration_endpoint`, `jwks_uri`); the hub signs in at the first server whose metadata
  checks out, `https://api.brex.com`.
- `GET https://api.brex.com/oauth/authorize` with Pill's client document as `client_id` (which Brex does not
  advertise taking), a loopback redirect and an S256 challenge: **HTTP 403** with a bare `403 Forbidden` page, with a
  browser `User-Agent` too. Brex expects a registered client here; registration was not tried, since it writes a
  client record at Brex.

`permissions.network` is `api.brex.com` (the server, its metadata, its authorization and registration endpoints) and
`accounts-api.brex.com` (the token and revocation endpoints).

## Sign-in

- `registration: "dcr"`: the hub registers a public client (`none`) with Brex at sign-in, as Brex's docs ask ("The
  server supports Dynamic Client Registration (RFC 7591), so MCP clients don't need to be pre-registered").
- No redirect is pinned: the hub's own callback is registered, falling back to a pasted loopback address where Brex
  refuses it.
- `offline_access` is asked for at both levels; Brex says sessions stay active, and the member revokes them under
  Settings, Personal settings, Connected integrations.

## Levels: Read-only and Standard

Brex's tool reference (https://developer.brex.com/docs/mcp, "Last updated December 14, 2026") lists each tool, the
scopes that unlock it ("any one of them works") and marks write tools **Write**.

- `scopes.read_only`: `offline_access` and the read scopes of users, departments, locations, titles, cost centers,
  legal entities, companies, cards, budgets, travel trips, card expenses, cash accounts, vendors, accounting
  integration and records, fields, field values, tasks and billing groups.
- `scopes.standard`: those, plus `expenses.card` (approvals, receipts, memos, reimbursements), `expenses.bill` (bills),
  `cards` (issue, assign and cancel cards), `budgets` (spend limits), `accounting.record.write`, `fields.write` and
  `field_values.write`.
- Left out on purpose at every level: `openid` and `email` (the hub needs no ID token), `audit_logs.readonly`, and the
  organization writes `departments`, `locations`, `titles` and `cost_centers` (no documented tool needs them).
- **How Read-only holds: `both`.** Scopes alone are not enough on Brex: some tools marked **Write** accept a read
  scope (`add_comment` and `resolve_comment_request` run on `expenses.card.readonly`, `budgets.readonly` or
  `travel.trips.readonly`). So a Read-only profile needs both a grant of read scopes alone (checked against what the
  token says it was granted: Okta access tokens carry `scp`) and tools the server marks `readOnlyHint: true` and never
  `destructiveHint: true`. Until a signed-in `tools/list` shows Brex's annotations, a Read-only profile may offer fewer
  tools than expected; it never offers a write.

## Containment and guidance

- `hub_direct`: the hub calls the server itself; no program, no files, no Keychain on any machine.
- `isolation: oauth_token_set`: each profile's tokens are its own, so two Brex accounts are two profiles.
- Safety notes: hosted and closed source; approvals and rejections act as the reviewer (a rejected card expense asks
  the cardholder to repay); issuing and cancelling cards and spend limits is real and confirmed per call; no card
  numbers are ever asked for.
- Pill holds every tool Brex marks **Write** until the member approves a pre-flight saying its operation, its amount and
  every other value the call carries (a memo, a note, a description, metadata and the agent's own reason aside)
  (`crates/hub/src/integrations/preflight/hosted.rs`), but `create_reimbursement_draft`, receipts and
  `update_expense_memo`. Amounts over this server are in whole units (`base_limit_amount` 10000 is $10,000), unlike
  Brex's REST API, and an amount whose currency
  the call does not name in `currency` is refused (Brex does not publish its tools' arguments). A new amount for a card or a spend limit is refused too: it is in the currency that
  one already has, which the call does not say. `approve_reimbursement` and
  `submit_reimbursement` are refused until a signed-in session shows how `get_expense_by_id` writes an amount.
- No webhooks: Brex's notifications are webhooks, which Pill never uses. No triggers yet (Triggers, below). No telemetry setting applies.

## Triggers

None yet. `list_expenses` is documented (https://developer.brex.com/docs/mcp). Not published: its arguments and its answer. It sorts and adds up, which `GET /v1/expenses` does not, so that page does not stand in for it. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Still to check with an account

Sign in once on a Brex account with the beta on: that registration succeeds with the hub's callback, the access
token's `aud` (the hub takes `https://api.brex.com/`, the declared resource, and nothing else from this issuer), its
`scp`, the real `tools/list` and its annotations, and that a Read-only profile is refused `approve_card_expense`.
Also check the redirect's RFC 9207 `iss`: the hub requires `https://api.brex.com`, and an Okta `iss` or an Okta
default `aud` of `api://default` would each stop the sign-in (both fail closed).
