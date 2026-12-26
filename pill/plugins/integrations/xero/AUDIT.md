# Audit: Xero (`dev.pill.xero`)

Audited 2026-12-15; updated 2026-12-16 (declared `none`, `token_audiences`, the JWT `scope` check, and Read-only
restored) and 2026-12-18 (Xero's server at general availability, re-read live). Upstream installs and the sign-in
probe ran in a clean cloud sandbox; the hosted server's metadata was re-read in later sandbox runs.

## General availability (2026-12-18)

Xero's overview (https://developer.xero.com/documentation/guides/remote-mcp/overview, read 2026-12-18) now lists the
tools "available at GA", and that list is exactly the one under Capability tiers below: no tool was added, renamed or
dropped, and each keeps the scope this manifest asks for. The address (`https://api.xero.com/mcp/v1`), PKCE as the
recommended sign-in, and the paid-plan rule (free plans reach a demo organisation only; data counts toward the plan's
egress, under the existing API limits) are unchanged. Xero adds that apps on its Plus, Advanced and Enterprise plans
must be certified, with or without the server, so whether a member's app needs it follows the plan that app is on.

The live checks below were repeated on 2026-12-18 with the same answers: the 401 challenge naming
`/.well-known/oauth-protected-resource/mcp/v1`, the RFC 9728 document naming `https://api.xero.com/mcp/v1` and
`https://identity.xero.com`, and the RFC 8414 document with no `registration_endpoint` and only secret token methods.

## Upstream choice

Xero's official CLI was the first candidate. Xero ships three official ways in; only the hosted server can be held to
Pill's rules today.

| Option | Verdict | Why |
|---|---|---|
| `XeroAPI/xero-command-line` (`@xeroapi/xero-command-line@0.0.9`, MIT, oclif) | **Rejected** | See "Why not the CLI" |
| `XeroAPI/xero-mcp-server` (`@xeroapi/xero-mcp-server@0.0.18`, MIT, stdio) | **Rejected** | Needs a Custom Connection (`XERO_CLIENT_ID` + `XERO_CLIENT_SECRET`, `client_credentials`), which Xero stopped selling on 2026-12-01, or a raw `XERO_CLIENT_BEARER_TOKEN` that lapses after 30 minutes and that Pill can't mint for a program integration yet. `npm audit`: 2 high (`zod <4.6.6`, GHSA-mrhx-c7xc-m3w5, no fix). Bearer mode always acts on `tenants[0]`. |
| Xero Developer Remote MCP (`https://api.xero.com/mcp/v1`) | **Chosen** | OAuth 2.0 + PKCE, RFC 9728/8414 discovery, per-tool scopes, one organisation per call; nothing runs on a node |

### Why not the CLI

Read from `src/` at `97046bb` (the "Bump to v0.0.9" merge, #54; upstream has no `v0.0.9` git tag) and run
in the sandbox:

- **Its folder can't be moved.** `src/lib/profiles.ts` and `src/lib/crypto.ts` hardcode
  `CONFIG_DIR = join(homedir(), '.config', 'xero-command-line')` for `config.json`, `tokens.json`,
  `.encryption-key` and the passphrase salt. No variable or flag moves it, and `XDG_CONFIG_HOME` is ignored.
  On macOS Pill never moves `HOME` (by design), so every profile would share the person's own
  `~/.config/xero-command-line`, and a proxied run under Seatbelt could not write its token refreshes there.
- **The login Keychain.** In the default `auto` mode the AES key for `tokens.json` lives in the OS keystore
  under one fixed entry (`service: xero-command-line`, `account: encryption-key`), shared with the person's
  own CLI. `XERO_TOKEN_PASSPHRASE` (checked first, `src/lib/crypto.ts:96-99`) and `XERO_KEY_STORAGE=file`
  both skip the keystore, but neither fixes the rejection: the config folder above stays hardcoded
  (`profiles.ts:16`, `crypto.ts:17`), and sign-in still never prints its link (next point, `oauth.ts:185`).
- **Sign-in never shows its link.** `xero login` (`src/lib/oauth.ts` `performLogin`) builds the PKCE
  authorize URL, hands it to `open@11.0.4` and prints only `Opening browser for Xero login...`. Run in the
  sandbox with the environment cleared (`env -i PATH HOME XERO_CLIENT_ID`, no `DISPLAY`), it printed that line
  and waited until `timeout 15` killed it (`exit=124`). No URL was printed and no file was written. Pill's
  owner steps run with a built environment that never carries `DISPLAY`, so on Linux the owner has no way to
  finish signing in. The callback is fixed at `http://localhost:8742/callback` on `127.0.0.1:8742`.
- **An interactive organisation picker.** With more than one connected organisation, `performLogin` calls
  `@inquirer/prompts` `select`, which needs a TTY.
- `npm audit --omit=dev`: 4 moderate (`@oclif/core`, through `@oclif/plugin-help`). OSV: none for the
  package or `xero-node@20.4.0`. 111 packages have verified registry signatures and 12 have attestations.

What would make the CLI shippable upstream: a config-dir variable (or XDG), printing the authorize URL, and
a non-interactive `--tenant-id`. Worth an upstream issue; it is not needed for this entry.

## Upstream and provenance (chosen)

| | |
|---|---|
| Server | Xero Developer Remote MCP, run by Xero |
| Address | `https://api.xero.com/mcp/v1` (Streamable HTTP) |
| Docs | https://developer.xero.com/documentation/guides/remote-mcp/overview, FAQ https://developer.xero.com/faq/remote-mcp |
| Tier | `official_remote_mcp`, `LicenseRef-Proprietary-Remote-MCP`: closed source, hosted by Xero |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin, and no CVE surface on the node |
| Plan | Included in Xero's paid developer plans; free plans reach the Demo Company only. Xero bills a flat monthly fee per app, and apps can't share connections or API volume, so each profile on a real organisation needs its own paid plan (setup tip) |

## Live checks (2026-12-15, no token, no account)

- `POST https://api.xero.com/mcp/v1` (MCP `initialize`) returns **HTTP 401** with
  `WWW-Authenticate: Bearer resource_metadata="https://api.xero.com/.well-known/oauth-protected-resource/mcp/v1"`,
  on the server's own origin. The root `/.well-known/oauth-protected-resource` is 404, so the hub reads the
  address the challenge names.
- **RFC 9728** metadata, HTTP 200: `resource` is `https://api.xero.com/mcp/v1` exactly,
  `authorization_servers` is `["https://identity.xero.com"]`, `bearer_methods_supported` is `["header"]`, and
  `scopes_supported` lists `openid profile email offline_access` plus each `accounting.*` scope this manifest
  asks for (read and write forms).
- **RFC 8414** `https://identity.xero.com/.well-known/oauth-authorization-server`, HTTP 200: `issuer`
  `https://identity.xero.com` (exactly the one named), `authorization_endpoint`
  `https://login.xero.com/identity/connect/authorize`, `token_endpoint` and `revocation_endpoint` on
  `identity.xero.com`, `code_challenge_methods_supported: ["S256"]`, grants `authorization_code`,
  `client_credentials` and `refresh_token`. There is **no `registration_endpoint`** and no
  `client_id_metadata_document_supported`, so the member brings their own app (`registration: byo_client`).
  `token_endpoint_auth_methods_supported` is `["client_secret_basic", "client_secret_post"]` only. See
  Platform rules for Xero.

`permissions.network` is the MCP host plus the two sign-in hosts: `api.xero.com`, `identity.xero.com`,
`login.xero.com`.

## Sign-in

- `registration: byo_client`, `client_id: "{client_id}"`: one non-secret field, the PKCE app's client id
  (Xero's ids are 32 upper-case hex characters; the pattern allows 16 to 64 alphanumerics). PKCE apps
  have no client secret, so nothing sealed is asked for (Xero recommends PKCE for this reason).
- `redirect_uri: "http://localhost:51122/"`, fixed. Xero's PKCE guide, "Redirect URIs": *"It must be an
  https address. For testing you can use http://localhost/, but not http://127.0.0.1."* Xero's own CLI uses
  `http://localhost:8742/callback` (`src/lib/oauth.ts:7` @ `97046bb`). Pill accepts a `localhost` address
  (`check_remote_mcp_redirect_uri`). Xero matches redirect URIs exactly and takes no wildcards (FAQ, up to
  50 per app), so the member registers this one address. The sheet draws `setup_steps` as its numbered guide, with
  this address to copy; the field's `create_note` says it again only on a client from before the guide.
- App type: `setup_steps` names the portal's own choices: "Mobile or desktop apps, or AI assistants", made for
  this profile alone, then "Just my organisation" (one organisation per profile), or "Multiple organisations"
  with PKCE as its authorisation method (overview, "Connect with PKCE" step 1). `create_note` names the type. Each line
  that names the redirect has it stand on its own, never followed by a full stop a copy would take along.
- `token_endpoint_auth_method: "none"`: a public PKCE client, taken by the hub with PKCE `S256` alone though
  Xero's metadata lists only secret methods (Platform rules, 1).
- **A separate PKCE app for each profile, and one organisation per profile.** Xero adds up both
  organisations and scopes per Xero user and app. PKCE guide §5: *"If the user has authorized your app
  previously, they may have existing tenant connections. All of the connected tenants can now be accessed
  with the most recent access token."* Scopes guide: *"Each subsequent time your app sends a user through
  the flow, any new scopes will be added to previously consented scopes."* Two profiles on one client id
  could each reach both organisations, with both profiles' scopes. So `setup_steps`, the field's
  `create_note` and the setup tip all say to make a separate PKCE app for each profile. Each call still runs
  against one organisation, and the second safety note has agents call `get_connected_tenants` and name the
  organisation before any change; that stays as the backstop.
- Daily limits: 1,000 calls per organisation a day on free plans, 5,000 on paid plans, and Remote MCP data
  counts toward the plan's data volume (overview, "Who can use it?"; FAQ). A setup tip tells the member and a
  safety note tells agents to filter and page.

## Capability tiers: Read-only and Standard (Read-only must be enforced, not advisory)

`capability_tiers` is `["read_only", "standard"]`, with `read_only_enforcement: "oauth_scopes"` and `scopes`
per level. There is no Admin level (no tool manages users, apps or connections). Xero gates each tool on a
scope (overview, Tools), and the server refuses a tool whose scope the token lacks ("The agent can only call
tools your app has approved scopes for").

| Group | Read tools (`.read` scope) | Write tools (scope) |
|---|---|---|
| Invoices, credit notes, items, quotes | `list_invoices`, `list_credit_notes`, `list_items`, `list_quotes` (`accounting.invoices.read`) | `create_/update_invoice`, `authorise_invoice`, `void_invoice`, `create_/update_credit_note`, `create_/update_item`, `create_/update_quote` (`accounting.invoices`) |
| Tracking | `list_tracking_categories` (`accounting.settings.read`) | `create_/update_tracking_category`, `create_/update_tracking_options` (`accounting.settings`) |
| Contacts | `list_contacts` (`accounting.contacts.read`) | `create_/update_contact` (`accounting.contacts`) |
| Bank transactions | `list_bank_transactions` (`accounting.banktransactions.read`) | `create_/update_bank_transaction` (`accounting.banktransactions`) |
| Payments | `list_payments` (`accounting.payments.read`) | `create_payment` (`accounting.payments`) |
| Manual journals | `list_manual_journals` (`accounting.manualjournals.read`) | `create_/update_manual_journal` (`accounting.manualjournals`) |
| Reports | `list_profit_and_loss`, `list_report_balance_sheet`, `list_trial_balance`, `list_aged_payables_by_contact`, `list_aged_receivables_by_contact` (the four `accounting.reports.*.read`) | none |
| Settings | `list_accounts`, `list_tax_rates`, `list_organisation_details` (`accounting.settings.read`) | none |
| Other | `get_connected_tenants` (no scope) | none |

- `scopes.read_only`: `offline_access` and the ten `.read` scopes (`accounting.invoices.read`, `.contacts.read`,
  `.banktransactions.read`, `.payments.read`, `.manualjournals.read`, `.settings.read`, and the four
  `accounting.reports.*.read`). No write scope.
- `scopes.standard`: `offline_access`, `accounting.invoices`, `.contacts`, `.banktransactions`, `.payments`,
  `.manualjournals`, `.settings`, and the four report `.read` scopes (reports have no write scope).
- **How Read-only holds.** Scopes add up per Xero user and app (scopes guide, "Scopes are additive": *"It's
  not possible to remove scopes from an existing access token. The only way to reduce consented scopes is to
  revoke the token and start again."*). Xero's token answer (PKCE guide §4) has no `scope`; the granted scopes
  are only in the access token's JWT `scope` claim, which Xero writes as a list. The hub always reads that
  claim (a space-separated string or a list of strings) and takes what was granted as the answer's `scope`
  together with the claim, deduplicated (`GrantedScope::of`), so an answer that ever echoes the Read-only
  request can't hide a write scope the token holds. `ToolPolicy` verifies a Read-only sign-in only when every
  granted scope is one it asked for, all of them in `scopes.read_only`. A claim naming `accounting.invoices`
  (an app once granted writes), a claim that can't be read, or an answer `scope` that is not a string, is
  **not** verified, whatever the other says, and with `oauth_scopes` every tool is refused. An opaque token
  with a silent answer is read as before (what was asked for).
- **The caveat setup gives.** A Read-only profile needs a PKCE app that was **never** granted write scopes, or
  one disconnected under Connected Apps in Xero first. A setup step asks for one or the other of the first two (a new app, or one
  never granted writes), and a tip adds the disconnect; otherwise
  the profile signs in and is refused every tool, never handed `create_invoice`, `void_invoice` or
  `create_payment`.
- Why `oauth_scopes`, not `both`: `both` would also need Xero to mark its read tools `readOnlyHint`, which is
  unverified; scopes alone hold, since Xero's server refuses a tool whose scope the token lacks.
- No `openid`/`profile`/`email`: no tool needs them, and the hub doesn't read the person's identity for a
  remote MCP.

## Platform rules for Xero

Before this update, Pill's remote-MCP engine (`crates/hub/src/remote_mcp.rs`) held two rules that Xero's server,
as documented and as probed, does not meet, and a third problem surfaced in review: Read-only could not
hold on Xero. All three are now handled in the engine:

1. **Declared `token_endpoint_auth_method: none`.** Xero lists only `client_secret_basic` and
   `client_secret_post`, but its PKCE apps are public clients that send no secret (its own CLI sends
   `client_id` + `code_verifier` and nothing else, `src/lib/oauth.ts` `exchangeCodeForTokens`).
   `negotiate_token_auth` now takes a manifest's declared `none` even where the server doesn't list it, only
   with PKCE `S256` in `code_challenge_methods_supported`, and never sends a secret (no `Authorization: Basic`,
   no form `client_secret`), even from a client that holds one. Left undeclared, the server's list is held to
   as before, and a CIMD client is still held to it.
2. **The access token's audience.** Xero's access tokens are JWTs with
   `"aud": "https://identity.xero.com/resources"` (developer.xero.com, Token types), not
   `https://api.xero.com/mcp/v1`, even with RFC 8707 `resource` sent. This manifest now names
   `token_audiences: ["https://identity.xero.com/resources"]` under `auth.remote_mcp_oauth`.
   `verify_token_audience` takes an entry only when it is written out whole (no wildcard, user, query or
   fragment) **on the discovered issuer's own origin** (`https://identity.xero.com`: scheme, host and port),
   matched exactly; an entry off that origin, even one in `permissions.network`, is never taken. The manifest
   check also requires each entry's host in `permissions.network`.
3. **The JWT `scope` claim**: see Capability tiers above.

The hub now runs the sign-in end to end (`crates/hub/src/remote_mcp_oauth.rs`): it builds the token client with the
discovered issuer and this manifest's `token_audiences`, keeps the granted scope for the policy, and calls the server
once with the new token before anything is kept. Still to check with an account: sign in live on the Demo Company,
and check that a Read-only profile on a fresh PKCE app lists the `list_` tools and is refused `create_contact`, and
that one on an app once granted writes is refused every tool.

## Containment and guidance

- `hub_direct`: the hub calls the server itself; no program, no files, no Keychain, no `HOME`.
- `isolation: oauth_token_set`: each profile's tokens are the hub's own, one set per profile.
- Safety notes: hosted and closed source; one organisation per call, named before any change; writes change
  the books and Xero asks for no confirmation ("the tools on V1 do not elicit user confirmation"), so show the
  amounts, the contact and the organisation and confirm first; `authorise_invoice`/`void_invoice` follow
  Xero's status rules; Xero's daily call limits, so agents filter and page `list_` calls.
- No webhooks: Xero's change notifications are webhooks, which Pill never uses. No triggers yet (Triggers, below).

## Triggers

None yet. `list_invoices` and `list_payments` are in Xero's overview (above). Not published: their arguments and answers. Xero's open-source server (https://github.com/XeroAPI/xero-mcp-server) is another one, with other names, and answers in prose. A daily limit of 1,000 calls for an organization on a free plan also asks for a slow poll. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.
