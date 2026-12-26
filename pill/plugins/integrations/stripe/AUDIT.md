# Stripe: audit

Audited 2026-12-23, when the entry moved from the `stripe` CLI and a restricted key to Stripe's own hosted MCP server. The checks below are unauthenticated: no Stripe account was used.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.stripe.com` (Stripe's own hosted server, Streamable HTTP) |
| Documentation | https://docs.stripe.com/mcp (HTTP 200) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to install, so no version or checksum to pin; the hub calls the server itself (`hub_direct`), `no_auto_update: true` |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE (S256), dynamic client registration |
| Levels | `read_only` and `standard`; Read-only held by tool annotations (`read_only_enforcement: "tool_annotations"`), `scopes` `["mcp"]` |
| Category | `business_finance / payments_shops` |

This is the merchant's side of Stripe. Paying as a buyer is Stripe Link (`dev.pill.stripe-link`), an entry of its own that this change leaves as it is.

## Live checks (2026-12-23 UTC)

- `POST /` (an MCP `initialize`) with no token: **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.stripe.com/.well-known/oauth-protected-resource"`.
- **RFC 9728**, that address: **HTTP 200**, `resource` `https://mcp.stripe.com`, `authorization_servers` `["https://access.stripe.com/mcp"]`, `scopes_supported` `["mcp"]`.
- **RFC 8414** `https://access.stripe.com/.well-known/oauth-authorization-server/mcp` (the issuer's path goes after the well-known part): **HTTP 200**, `issuer` `https://access.stripe.com/mcp` (exact), authorize, token, register and revoke under `https://access.stripe.com/mcp/oauth2/`, `token_endpoint_auth_methods_supported` `["none"]`, `code_challenge_methods_supported` `["S256"]`.
- **Dynamic client registration (RFC 7591):** a public client (`token_endpoint_auth_method` `none`) was accepted (HTTP 201) with the hub's callback (`https://<hub>/oauth/remote-mcp/callback`) and with a loopback one (`http://127.0.0.1:<port>/callback`), with scope `mcp`. Neither client was used to sign in.

## Sign-in

`registration` is left at `auto`, so the hub registers a public PKCE client itself, and `redirect_uri` is left out, so the sign-in returns to the hub's own callback, or to loopback where the hub has no public address. The member types no client ID, secret or key. The hub keeps each profile's tokens (`oauth_token_set`).

- **Live or sandbox** is chosen on Stripe's approval page, which can share one or more live accounts or sandboxes with different permissions for each.
- **14 days.** Stripe documents that its refresh tokens expire after 14 days and that refreshing doesn't extend the session past 14 days from the first approval. So every profile is signed out two weeks after it was approved, used or not, and the member signs in again. A tip and a safety note say so.

## Read-only

Stripe has one scope, `mcp`, which covers reading and writing, so it can't narrow a grant. Read-only is held by annotations: the hub lists and calls only tools Stripe marks `readOnlyHint: true` and never `destructiveHint: true`; any other call is refused before it reaches Stripe. A tool left unmarked is treated as one that writes. The member can also share an account with read permissions only, on Stripe's approval page.

**Standard** may call every tool the member's own Stripe permissions allow. Pill holds every write until the member approves a pre-flight that says its operation, its amount and currency, and every other value it carries, the account and live mode among them; a memo, a note, a description and metadata alone are not asked for (`crates/hub/src/integrations/preflight/hosted.rs`). The charge, invoice or price a call names by id is read first, for its amount, its currency and whose it is (one that names no customer is refused), and a price billed by use or by the pack, or named by the old `plan`, is refused. An operation is logged as done only in the states Stripe's API reference says it is: a refund or a payout still `pending` stays open. `send_money`, `transfer_money` and `convert_currency` are refused outright: Stripe does not publish their arguments, so what they would move cannot be checked. So are resuming a subscription (it can bill at once, for an amount no record says) and creating an invoice that is not told `auto_advance: false`. A payment intent made ready and one confirmed as it is made are two operations: a yes for one is none for the other. Only reads, an invoice preview, a tax calculation and an invoice told to stay a draft (`auto_advance: false`) pass. Stripe itself also holds some actions (a refund, sending money) until a person approves them in its Dashboard; the safety notes tell agents to pass on the link.

## Network

`permissions.network` lists only the hosts the server and its sign-in use:

| Host | For |
|---|---|
| `mcp.stripe.com` | the MCP server and its RFC 9728 metadata |
| `access.stripe.com` | the authorization server: metadata, registration, authorize, token |

## Privacy and safety

- **Where it runs.** `hub_direct`: the hub calls Stripe itself. No program runs on any node and nothing listens.
- **Data.** What an agent reads or changes goes through Stripe's servers. A tip and the first safety note say so.
- **No telemetry, no webhooks.** Pill sends none and registers no inbound endpoint; every call is a request the hub makes.
- **Updates.** The server changes on Stripe's schedule. Its tool list is read live at every connection; Pill pins no version.

## What the move changed (0.2.0 to 0.3.0)

- **Gone with the CLI:** the pinned release and its checksums, the blocked commands and flags, the `${` guard (the CLI expanded `${.env:NAME}` in a caller's words; nothing here does), the restricted key, and Admin.
- **The `payments.succeeded` poll is gone.** A remote MCP has no `triggers`. A routine that ran on it no longer fires and needs another trigger, such as a schedule.
- **Existing profiles.** A profile made with a restricted key holds no sign-in for the hosted server: it has to be signed in again. The old key is no longer used and can be revoked at Stripe.

## Known gaps

- The signed-in `tools/list` and its annotations are not verified yet; that needs a Stripe account. A tool with no annotation is refused on Read-only, so a gap there hides a reading tool and never lets one write.
