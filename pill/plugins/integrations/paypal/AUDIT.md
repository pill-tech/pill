# Audit: PayPal (`dev.pill.paypal`)

Audited 2026-12-18. Every check ran in a clean cloud sandbox with no account and no token.

## Upstream and provenance

| | |
|---|---|
| Server | PayPal's own hosted MCP server: live `https://mcp.paypal.com/mcp`, sandbox `https://mcp.sandbox.paypal.com/mcp` |
| Publisher | PayPal |
| Documentation | https://developer.paypal.com/ai-tools/mcp-server (the `setup_url`) |
| Related source | PayPal's open-source Agent Toolkit, https://github.com/paypal/agent-toolkit (`Apache-2.0`), defines the same tool names; the hosted copy can't be checked against it |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP` (a hosted server) |
| Install | `remote_mcp`: nothing to download or pin |

## Live checks (2026-12-18, 22:47 UTC)

| Check | Live | Sandbox |
|---|---|---|
| `POST /mcp` (MCP `initialize`, no token) | **HTTP 401**, `WWW-Authenticate: Bearer realm="OAuth", resource_metadata=".../.well-known/oauth-protected-resource/mcp"` | same, on `mcp.sandbox.paypal.com` |
| RFC 9728 `/.well-known/oauth-protected-resource/mcp` | **HTTP 200**: `resource` `https://mcp.paypal.com/mcp`, `authorization_servers` `["https://mcp.paypal.com"]` | **HTTP 200**: `resource` `https://mcp.sandbox.paypal.com/mcp`, issuer `https://mcp.sandbox.paypal.com` |
| RFC 8414 `/.well-known/oauth-authorization-server` | **HTTP 200**: `issuer` exact match, `authorize`/`token`/**`register`** on the same host, `code_challenge_methods_supported` `["S256"]`, auth methods include `none`, `client_id_metadata_document_supported: true` | same |

- **Path.** The documentation names `/sse` and `/http`; on 2026-12-18 `/http` answered HTTP 404, while `/mcp` (Streamable HTTP) and `/sse` answered 401 with their own metadata. The manifest uses `/mcp`, the resource its metadata names.
- **Scopes advertised:** `openid`, `email`, `https://uri.paypal.com/services/invoicing`, `.../reporting/search/read`, `.../paypalattributes`, `.../checkout/payment-resources/readwrite`, `.../disputes/read`. Invoicing and checkout scopes are read-write, so scopes alone cannot hold a Read-only grant.
- **Client.** `auto` registration; with no `cimd_url` set, the hub registers a public PKCE client (RFC 7591) with a loopback redirect.

## Environment

`auth.fields` `environment` is a `select`: `live` (default) gives `vars.host` `mcp.paypal.com`, `sandbox` gives `mcp.sandbox.paypal.com`. `remote_mcp_url` is `https://{environment.host}/mcp`, so the only hosts it can reach are the two in `permissions.network`. Each environment's sign-in host is the server's own.

## Access levels and `accept_dispute_claim`

- `capability_tiers` `["read_only", "standard"]`; `read_only_enforcement` `tool_annotations`. On a Read-only grant only tools PayPal marks `readOnlyHint: true` (and not destructive) are offered; the hub hides and refuses every other tool.
- **`accept_dispute_claim`** (in the Agent Toolkit: `python/paypal_agent_toolkit/shared/tools.py`, `typescript/src/shared/tools.ts`) accepts liability for a dispute: the buyer is refunded and the case closes. It cannot be undone. It is not a read, so a Read-only grant refuses it; on Standard the first safety note and a tip tell agents to get the member's yes after showing the dispute, amount and deadline, and Pill holds it, as every write but a new draft invoice or series, until the member approves a pre-flight that names it, reading the dispute's amount first (an order or an invoice whose record says no payer is refused, and only PayPal's own `discount` lowers a total, and its own `currency_code` or `currencyCode`, where each tool reads it, says a currency) (`crates/hub/src/integrations/preflight/hosted.rs`).
- The Agent Toolkit's source carries no MCP tool annotations. If the hosted server also marks none, a Read-only grant offers no tools at all: it fails closed, never open. Which tools the hosted server marks can only be read by a signed-in client.

## Runtime review

- `hub_direct`: nothing runs on any machine and nothing listens. Profiles are `oauth_token_set`.
- `permissions.network`: `mcp.paypal.com`, `mcp.sandbox.paypal.com`. The PayPal login page opens in the member's browser.
- No webhooks: PayPal's webhook notifications are never subscribed to.

## Triggers

None yet. Disputes come closest: `list_disputes` `{page_size: 50}` is in the Agent Toolkit's source (https://github.com/paypal/agent-toolkit at `a3aa963960caf32912691a759879a8ce7a6018b2`), which calls `GET /v1/customer/disputes` and passes the answer on, the latest opened first. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26. That session has to show:

- **The read-only mark.** The toolkit registers its tools with no annotations at all (`typescript/src/modelcontextprotocol/toolkit.ts`), and the hub calls no tool that `tools/list` does not mark `readOnlyHint: true` (`check_polled_tool`). The hosted server's source is not published, so it may differ.
- **An account with no dispute.** The `customer_disputes_v1` specification leaves `items` optional and never empty (`minItems: 1`), so such an account may answer without it. A poll that finds no `items` fails, and five failures in a row stop a trigger: at 900 seconds, about an hour in, before the first dispute it was there to tell of.
- **How a failure reads.** The toolkit's source has two shapes, neither with `isError`: a `message` at the top, and `{"error": {"message": "..."}}`. `error_field` names one path, so the other would fail with its reason lost.

Transactions wait too: PayPal's own sources call that tool both `list_transactions` and `list_transaction`, and give it no order. Its data also lags by up to three hours.
