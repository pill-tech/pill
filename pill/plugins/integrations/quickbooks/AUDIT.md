# Audit: QuickBooks (`dev.pill.quickbooks`)

`dev.pill.quickbooks` · package `0.3.0` · audited 2026-12-23, triggers 2026-12-25.

| | |
|---|---|
| Program | `pill-quickbooks`, Pill's own helper, built from https://github.com/pill-tech/pill (`crates/plugin/src/bin/pill-quickbooks.rs`) |
| Upstream | https://github.com/pill-tech/pill |
| License | `MIT`, as the rest of Pill |
| Install | `system_binary`: it ships in every Pill release beside `pill-node`, and the node finds it there |
| Talks to | QuickBooks Online's Accounting API v3, nothing else. The hub talks to Pill's sign-in broker and Intuit's discovery document |
| Tier | `open_source_cli` |
| Runs | `any_node` on macOS and Linux; proxied through the hub |
| Offered | not yet: held back on every hub (`HIDDEN_BUILT_IN_INTEGRATIONS`) until Intuit approves Pill's app for live companies and the broker is up |

## Why a helper of Pill's own

This replaces Intuit's `intuit-cli@0.2.4`, which could not reach live books: it signs in only through a listener on `localhost`, and Intuit takes a `localhost` redirect for sandbox companies alone. It also ran on Linux only, since its token store follows the person's home folder, and it needed each member to make a developer app. The helper is a small Rust program with no dependency outside Pill's own (hyper, rustls with `ring`, serde): it reads one access token and one company ID from its environment, prints JSON and keeps nothing.

## Sign-in

- `auth.flow` `oauth_pkce`, run by the hub with `use_pkce: false`: Intuit's OAuth 2.0 is for confidential clients and documents no PKCE. The app is Pill's, and its secret is kept by the broker at `https://oauth.pill.dev/intuit`. No secret is in a release or on a hub.
- Endpoints come from Intuit's discovery document for the profile's company type (`openid_configuration`, or `openid_sandbox_configuration`), each read at most hourly and kept apart. Each must be `https://` on a host in `permissions.network`, or the sign-in is refused.
- The redirect is the broker's one address, `https://oauth.pill.dev/intuit/callback`. `state` is `pill1.` and base64url JSON of a 32-byte random nonce and the hub's return address; the broker sends the browser there. The whole `state` must match the one sent, compared in constant time, and is taken once. The broker sends on only to the browser's own machine (`127.0.0.1`, `localhost` or `[::1]`, with a port), so no host on a network is ever sent a code: a hub open at any other address, a tailnet's or `pill.link`'s too, has the return pasted back.
- `realmId` must be 1 to 32 digits, or nothing is traded or kept. It is kept sealed with the tokens and handed to the machine in the same message as the access token, so a token never runs against another sign-in's company. It travels as the token does, so the node also scrubs it from output.
- The access token lasts an hour and is renewed five minutes before. Intuit replaces the refresh token as it goes, and each new one is kept in the old one's place.
- Only `invalid_grant` signs a profile out, and takes its token back from the machine. `invalid_client`, a `429` or a `5xx` is the broker's or Intuit's trouble and is tried again, waiting longer each time (up to an hour).
- Removing the profile, or disconnecting QuickBooks, deletes its tokens from the hub at once, wipes the profile off its machine, and revokes the refresh token at Intuit, tried up to four times over about two and a half minutes while the broker is away or busy (`429`, `5xx`). Intuit does not say whether that ends another sign-in to the same company; if it does, that profile is told to sign in again. Lowering a profile's level does the same, and so does signing in again to another company or environment (the one before is revoked). A sign-in Intuit granted that is then not kept (stopped, its profile removed, or refused while it finished) is revoked too. Signing in again to the same company revokes nothing, since that could end the new sign-in; for the same reason a retry stops once the company is signed in to anew.
- Revocations waiting to be tried again are in memory alone: a hub stopped meanwhile, or a fourth failure, leaves that access listed at Intuit, where the member can end it (Integrations, Manage integrations). The hub's log says so.
- The hub waits up to 60 seconds for the broker to trade or renew, longer than the broker's own two calls to Intuit may take, so a refresh token replaced meanwhile is not lost.
- A profile whose company type (`environment`) changes after it signed in is refused until it signs in again.

## Levels, held by Pill

Intuit has one accounting scope, `com.intuit.quickbooks.accounting`, which reads and writes. Read-only is therefore Pill's own line, not Intuit's: `runtime.tier_subcommands` names every command each level may run, Admin's too, and the hub refuses any other before it reaches the machine.

| Level | Subcommands |
|---|---|
| Read-only | `check`, `company info`, `company preferences`, `query`, `reports`, and `list` and `get` of `accounts`, `customers`, `vendors`, `invoices`, `estimates`, `bills`, `payments`, `salesreceipts`, `purchases`, `items` |
| Standard | the above, and `create` and `update` of `customers`, `vendors`, `invoices`, `estimates`, `bills`; `create` of `payments`, `purchases`, `items`; `invoices send` |
| Admin | the above, and `invoices void` and `delete`, `payments void` and `delete`, `bills delete`, `purchases delete`, `estimates delete` |

- The helper refuses any flag before a command's words, so the words a level is told by are the ones that run.
- `query` takes one `SELECT` and is sent as a `GET`.
- A `create` whose `--json` holds an `Id` is refused: QuickBooks would take it as an update of that record.

## Writes

- `--dry-run` prints the request and sends none. It leaves out the company's ID. For an update, a void, a delete or a send it reads the record first, and shows it for the last three.
- An update of a customer, an invoice or an estimate is sent as `sparse`. A vendor or a bill is read, changed and sent whole: Intuit's reference was not found to say either takes a sparse update, and a full update blanks what it leaves out. The change is laid over top-level fields only: one that holds others (`BillAddr`, `Line`) takes the place of all it held.
- A `SyncToken` that moved since the caller read the record is refused, by the helper or by QuickBooks.
- Every write but `invoices send` carries a `requestid`, printed with its answer and its error. Sent again with the same one, QuickBooks makes the write once; the error names the `--sync-token` to send with it, so the record, by then gone or changed by that write, does not stop it.

## Triggers

One poll every 600 s, on the read-only list: `invoices.changed`, `pill-quickbooks invoices list --order-by "MetaData.LastUpdatedTime DESC" --limit 100`. Intuit's own way to push changes is a webhook, which Pill never takes; this is an outbound `GET` of one `SELECT`. Invoices are known by `Id`, in `data`; `Balance` and `SyncToken` are watched.

- **`SyncToken`** goes up at every change, so an edit is seen even when nothing is paid. `Balance` is what is still owed.
- **The 100 changed last**, not the first 100: with no order QuickBooks does not say which it gives. An older invoice that changes comes onto the list as `added`, not `changed`, with no `previous`, and pushes another off as `removed`. So `added` does not mean new: `snapshot.MetaData.CreateTime` tells.
- **Deleted invoices** are not listed, so one is `removed`, as one pushed off is. A voided one stays, with a `Balance` of 0.
- The words were read in this helper's own source and its tests. No company was signed in.
- **Run as Pill runs a trigger.** A trigger always runs in the node's own sandbox, which reaches only the hosts named here and starts only the program's own files. Run so on Linux x86_64 with a made-up sign-in (2026-12-26), it started and QuickBooks answered 401. Not run on a Mac.

## Diagnostics

Intuit's `intuit_tid` is in every answer, in every error and on stderr when a call fails, and in the hub's log for a token, refresh or revoke request. Stderr and the log carry the status, Intuit's error code and that ID, never a token, a code, a company ID or a record's text. Intuit's own fault text, which may quote the caller's input, is in the error's JSON on stdout alone. The helper puts its token out of everything it prints.

## Network

The helper calls `quickbooks.api.intuit.com`, or `sandbox-quickbooks.api.intuit.com` for a sandbox company, through the run's own `HTTPS_PROXY`. `QBO_API_BASE` is for tests: it takes an `https://` host of `intuit.com` or `http://127.0.0.1:<port>` alone, and no call can set it. The other hosts in `permissions.network` are the sign-in's.

## For a developer's hub

- `PILL_HUB_REVIEW_INTEGRATIONS=quickbooks` lets that hub connect it while it is held back. The app still draws nothing of it.
- `PILL_QBO_BROKER_URL` names another broker (`https://`, or `http://` on this machine).
- `PILL_QBO_CLIENT_ID` and `PILL_QBO_CLIENT_SECRET` use an Intuit app directly, with no broker; `PILL_QBO_ENV=sandbox` holds them to sandbox companies. `PILL_QBO_REDIRECT_URI` is the redirect registered on that app, such as `http://localhost:<hub port>/oauth/remote-mcp/callback`.

## Checked live

On 2026-12-23, against an Intuit sandbox company with Pill's development keys: the broker's sign-in, renewal and revocation, and the requests this helper sends (`minorversion=75`, `requestid`), among them a sparse invoice update that kept its lines and a payment voided with `operation=update&include=void`. After the revocation the old access token was refused.

## Not checked

- The hub and `pill-quickbooks` as shipped have not been run together against Intuit, in a sandbox company or a live one: the live run above sent their requests by itself, and the tests run against a scripted Intuit, broker and QuickBooks.
- Whether revoking one sign-in ends another profile's to the same company.
