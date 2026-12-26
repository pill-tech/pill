# Stripe Link: audit

| | |
|---|---|
| Upstream | https://github.com/stripe/link-cli (`packages/cli`, TypeScript on Node, `link-cli`) |
| License | `MIT` (npm `license`, repository `LICENSE`) |
| Install | `github_release` 1.7.1: Stripe's standalone executables (Node single-executable builds), never the npm package |
| Sign-in | `device_code`, three ways in (below), streamed: `auth login --client-name Pill --interval 2 --max-attempts 150 --format jsonl` prints the phrase on its first line at once and then polls Link until the member approves the connection in the Link app, while the owner step shows each line as it comes (`--format json` would hold the phrase back until polling ends, §Sign-in). `auth status --format json` **exits 0 signed out too**, so the probe passes only when its JSON says `0.authenticated: true` (`test_json_match`); the owner signs a profile out with `auth logout --format json` (`logout_args`) |
| Audited | 2026-12-15, with later checks through 2026-12-18, in clean cloud sandboxes: npm, advisories and release assets; the source at the release tag and a binary run; parser and sign-in runs; `auth status` exit codes, a raw `connect(` trace and incur's hidden flags; `auth status` and `auth logout` JSON shapes and exit codes on the linux binary; `src/auth/storage.ts` at the release tag; timestamped stdout of `auth login` under `json`, `jsonl` and `toon`, with and without `--interval` (2026-12-18) |

## Pinned artifacts

Release `@stripe/link-cli@1.7.1` (2026-12-03T17:42:38Z, built by the repository's `release.yml` `build-sea` job from the same commit npm published). Each file was downloaded and hashed in the sandbox; every sum matches both the `.sha256` file Stripe uploads beside it (`sha256sum -c`: OK) and the `digest` GitHub publishes for the asset.

| Platform | File | SHA-256 | Program |
|---|---|---|---|
| darwin_arm64 | `link-cli-macos-arm64` | `afe68a4f2e9f6ed8079a3c17731d63f24e7cdca662a65c1dd3e52297eae00033` | the file itself (Mach-O arm64) |
| linux_x86_64 | `link-cli-linux-x64` | `0a9bdee17fdb74b2aeca5cf0fd400f44725fc1308dbb4e9eadef7072335a2124` | the file itself (ELF x86-64) |
| linux_arm64 | `link-cli-linux-arm64` | `88c41010c00903d05895822a15931b5d6480160584ed5a45b75fc4fad9f30b6e` | the file itself (ELF aarch64) |

No Intel macOS build is published for 1.7.1 (nor Windows on our side: `os_support` is macOS and Linux), so `darwin_x86_64` is left out and an Intel Mac reports the platform unsupported. Each binary is about 150 MB: Node 26.13.1 with the bundled CLI inside.

The release's bundled `cli.js` (`e719d60f916c2ce47fd8d5608bfefe33a9fc32a9e28cad9c4c376285a5bc8fc0`, matching its `cli.js.sha256`) is the program each binary runs; the source reads below were made against it and against the repository at the release tag.

## npm package vs. release binary

| | npm `@stripe/link-cli@1.7.1` | GitHub release binary (chosen) |
|---|---|---|
| Integrity | `sha512-AbUc5QFpYwe4kWRsAFKZdcffD8j8fVcgmyMgr9q1cJhRph05PJvGOXtMMsSZ9wzqHXRtGjfkAIF9H/uGdc+aOg==` (tarball SHA-256 `b4c336323e59f2f8c2eadc5018e4077740346099800fe4faf6f0cb01ab575ef9`); published by GitHub Actions OIDC with SLSA v1 provenance; `npm audit signatures`: 164 registry signatures verified, 27 attestations verified | SHA-256 per file, pinned here; no GitHub artifact attestation (`/attestations/sha256:...` answers 404) |
| Install scripts | **`postinstall.mjs` runs `npx --yes skills add stripe/link-cli -g -y`**: it fetches the unpinned third-party `skills` package and writes skill files into every coding agent's global config. Skipped only when `CI` or `LINK_CLI_SKIP_SKILL_INSTALL` is set | none |
| Dependencies | 10 direct, 164 in all, resolved at install time from caret ranges (`conf ^16`, `incur ^0.7`, `update-notifier ^7.3.1`, `viem ^2.57.20`, ...) | none: everything is inside the binary |

Pill's npm installer can turn scripts off, but the tree would still float under the caret ranges. The release binary needs no scripts and no resolution, and its every byte is pinned, so it is the install.

## Advisories (online, 2026-12-15)

- `npm audit` (GitHub Advisory Database) over the 1.7.1 tree, installed with `--ignore-scripts`: **0** (info 0, low 0, moderate 0, high 0, critical 0; 165 packages).
- OSV `querybatch` over the same 164 packages at their resolved versions: **0** with a record.
- `@stripe/link-cli` itself: no OSV record and no repository security advisory.
- The daily audit tracks it as npm `@stripe/link-cli` (`OSV_PACKAGES` in `pill/scripts/audit-integrations.mjs`).
- Coverage limit: each binary embeds its own Node 26.13.1 runtime and the 164 dependencies above, and the daily check looks up `@stripe/link-cli` alone, so an advisory against Node or one of those dependencies is not raised automatically (as with Bitwarden's `bw-oss`). Re-run the tree check above when re-pinning.

## Strict rules held

### Blocked subcommands (every level)

| Blocked | Why |
|---|---|
| `serve` | An HTTP MCP server (`127.0.0.1:54321` by default, `--host 0.0.0.0` exposes it): an inbound listener, which Pill never opens |
| `mcp` | `mcp add` registers link-cli in the host's MCP client configs; `doctor` starts it |
| `skills`, `skill` | Syncs skill files into coding agents' configs, outside the profile |
| `identity` | `[beta]` attestations and credentials are written under `os.homedir()/.link-cli/identity/` (`src/commands/credentials/storage.ts`): on macOS that is the member's own home, never overridden |
| `demo`, `onboard` | Interactive guided flows (`ink`) that sign in and run sample payments |
| `test-helpers` | Only registered with `LINK_TEST_HELPERS=1`, which Pill never sets; blocked as well |
| `auth login`, `auth logout`, `auth upgrade` | The member's, in Pill's integration settings: logout deletes the profile's session file, upgrade widens the session's scopes. The owner's own sign-in runs from the manifest's `login_args`, which are never held to the agents' lists |
| `payment-methods add` | Waits for Enter and opens `https://app.link.com/wallet` in the host's browser |
| `spend-request simulate` | Testing only: synthetic next actions from local fixtures |

### Blocked flags (every level, and one at read-only)

Verified against `src/cli.tsx` and the spend-request, mpp and ucp schemas at the release tag. One more holds at read-only alone (`"tier": "read_only"`): `--include` under `spend-request retrieve`, its card (§Levels).

| Flag | Why |
|---|---|
| `--auth` | `process.argv.indexOf('--auth')`: the next word becomes the session file, from anywhere in the arguments (even as another flag's value), so a call could read or write another account's session |
| `--verbose` | Spliced from argv anywhere; logs every request and response, headers and bodies, to stderr: tokens and card data into the transcript |
| `--mcp` | incur's built-in stdio MCP server: every command, outside the levels' lists |
| `--update` | incur's self-updater (in 1.7.1 it answers `UPDATE_FAILED: No update installer is configured`; blocked so a later build cannot replace itself) |
| `--token-offset`, `--token-limit`, `--full-output` | incur 0.7.0's global output flags: `--token-offset`/`--token-limit` slice the formatted output by tokens (`sliceByTokens`), which can cut a card number in two across calls so neither half reads as one; `--full-output` wraps a sliced result as an escaped string. Pill pages output itself (its own cap), so they are blocked at every level |
| `--incur-update-check`, `--incur-binary-apply` | incur's two hidden internal flags (the only `--incur-*` strings in the 1.7.1 binary): the update-check refresh, whose `refresh()` skips the `NO_UPDATE_NOTIFIER` check, and the binary updater's apply step. Inert in Pill's install layout (no `package.json` above the binary names `link-cli`; no update installer configured), blocked beside `--update` |
| `--approve`, `--use-approval-policy`, `--useApprovalPolicy`, `--approval-detail`, `--approvalDetail` | Delegated approval: the spend is approved by the caller rather than by the member in the Link app (`--approve` is hidden, with an empty description; `--approval-detail` asserts how and when the member approved) |
| `--completion-callback-url`, `--completionCallbackUrl`, `--nonce` | A callback address Link calls after approval: Pill opens no inbound endpoint (no webhooks) |

Spellings, tried on the linux 1.7.1 binary: incur, link-cli's parser, also reads an option's camelCase name (`--useApprovalPolicy` and `--outputFile` were parsed, not refused), so each multi-word flag above is blocked in both spellings; it refuses abbreviations (`--appr`, `--includ`, `--use-approval`: `Unknown flag`). `--auth` and `--verbose` are read from raw argv by exact word and have no other spelling. The runner refuses any word equal to a blocked flag, so `--auth` given as another option's value is refused too.

### Variables

The runner clears the environment and passes only `PATH`, locale, `TZ`, the certificate paths and its own variables, so `LINK_API_BASE_URL`, `LINK_AUTH_BASE_URL`, `LINK_HTTP_PROXY`, `LINK_ACCESS_TOKEN`, `LINK_REFRESH_TOKEN`, `LINK_NO_REFRESH` and `LINK_TEST_HELPERS` never reach link-cli. They are not emptied in `env_overrides` on purpose: link-cli reads the base URLs with `??` (`src/auth/config.ts`, `apiBaseUrl ?? process.env.LINK_API_BASE_URL`), so an empty value would replace Stripe's address with `""` rather than fall back to it.

`NO_UPDATE_NOTIFIER=1` is set (and is in Pill's baseline). **The release binary makes no version check.** In the npm build, `src/utils/update-info.ts` sets `NO_UPDATE_NOTIFIER=1` itself and then calls `updateNotifier(...).fetchInfo()`, which would ask `registry.npmjs.org`; but the binaries are built with `tsup.sea.config.ts`, whose `stub-optional-packages` plugin replaces `update-notifier` with `export default undefined`, so in the binary `fetchLatestVersion()` throws inside its own `try` and returns nothing. incur's own checker returns early under `NO_UPDATE_NOTIFIER` and runs only in human mode. Traced on the linux binary (`strace -f -e trace=connect`, raw `connect(` lines): a signed-out `auth status --format json` and `payment-methods list --format json` open no inet connection at all; `auth login` and a pending `auth status` connect only to Link's addresses on 443 (the ones `api.link.com` and `login.link.com` resolve to) and the local resolver. Nothing reaches the npm registry. (An earlier reading mistook the script's own `getent hosts` lines for registry traffic.) The interactive update banner never shows: Pill's runs have no TTY.

## Profiles and accounts

`xdg_env` plus `profiles.file_envs` `LINK_AUTH_FILE` = `link-cli/session.json`. Every Link account is its own Pill profile:

- link-cli stores its session with `conf` in `LINK_AUTH_FILE` when set (`src/auth/storage.ts`, `{"auth": {...}, "pendingDeviceAuth": ...}`): a path ending in `.json` is the file itself (`configName` is its name without `.json`), mode `0600`. So each profile's session is `<profile>/link-cli/session.json`, the same file the earlier `extra_dir_envs` `link-cli/session` (which link-cli stored as `session.json`) named, so a session kept before stays. The node makes only its `link-cli` folder (`0700`, never through a link); the file is link-cli's to write, and one that is a link or a folder refuses the run. The old empty `link-cli/session/` folder is no longer made.
- Without it, `conf`'s `env-paths` would follow `XDG_CONFIG_HOME` on Linux but use `~/Library/Preferences/link-cli-nodejs` on macOS, where `HOME` stays the member's: shared between profiles and with the member's own link-cli. Verified on the linux binary: no variable gives `<profile>/config/link-cli-nodejs/config.json`; `LINK_AUTH_FILE=<dir>/session` gives `credentials_path` `<dir>/session.json`.
- `HOME` is never overridden (macOS rule).

Cards within one account are link-cli's own: `payment-methods list` (each with its `csmrpd_...` id, nickname and default flag), `payment-methods retrieve <id>`, `spend-request create --payment-method-id <id>` (default card when left out), and `payment-methods update <id> --nickname <name> --is-default true|false` (admin).

## Levels (`runtime.tier_subcommands`)

| Level | Runs |
|---|---|
| read-only | `auth status`, `user-info retrieve`, `payment-methods list\|retrieve`, `shipping-address list`, `approval-policy retrieve`, `spend-request list\|retrieve` (never `--include`), `sources list`, `transactions list`, `balances list`, `insights list\|list-available-types`, `mpp decode`, `ucp catalog search`, `ucp checkout retrieve` |
| standard | the above, `spend-request retrieve --include`, and `spend-request create\|update\|request-approval\|cancel`, `mpp pay`, `ucp checkout create\|update\|complete\|cancel`, `report` |
| admin | the above, and `payment-methods update` |

`spend-request retrieve` is read-only without its card: `{"subcommand": ["spend-request", "retrieve"], "flag": "--include", "tier": "read_only"}` blocks `--include` (any case, `--include=card` too, before or after `--`) for a read-only caller alone. The hub holds the call to the blocked flags of the level it runs at and sends the hosting node only those, which it checks again; a standard or admin caller may pass `--include`. A gate's call (`integration_poll`) that names no level runs at the least one that passes it, so `retrieve --include card` runs at standard.

## Card numbers and the transcript

`spend-request retrieve <id> --include card --output-file <file> --format json` writes the full card (number, CVC, expiry, billing address) to `<file>` with `O_CREAT|O_EXCL|O_WRONLY|O_NOFOLLOW` and mode `0600`, refuses a symbolic link and an existing file (unless `--force`), and prints the card's brand, last4 and expiry only (`writeCredentialFile` in the release `cli.js`). `spend-request create` and `mpp pay` take `--output-file` too. **Pill refuses `--include card` without it** (`include_card_check`, `crates/hub/src/integrations/stripe_link.rs`): the hub turns away a call asking for a card (`--include card`, `--include=shipping,card`, any case) unless `--output-file` names a file before any lone `--`, and never `-`, a device (`/dev/...`) or a word starting with `-`; the refusal tells the agent to make a private folder (`d=$(mktemp -d)`) and name `"$d/card.json"`. The hosting node then makes that file private to its user before the run and again after it (`0600`, the run under umask `077`; a link there refuses the run), whatever mode link-cli wrote it with (`private_output_file`, `crates/node/src/integrations.rs`). As a second line of defence, **every run's output is scrubbed** (`runtime.output_redaction` `payment_card`, on the hosting machine, before a byte leaves it: stdout, stderr, a probe's, a trigger's, an MCP probe's error): a card's number under `number`, `card_number`, `cardNumber` or `pan` (Luhn or not), any 13 to 19 digits that pass Luhn and are no part of a word (never 13 starting with `1`, a time in milliseconds; a JSON escape or an ANSI sequence before them is no word), and a security code under `cvc`, `cvv`, `cvv2`, `cid`, `security_code` or `card_code`, as link-cli's formats say it (JSON, escaped JSON, JSONL, TOON, YAML, `key=value`, a Markdown table row or heading), are put as `[redacted]`, keeping brand, `last4`, expiry, amounts and `lsrq_`/`csmrpd_` ids. Output is read 256 bytes past its cap so a number across the cap is scrubbed whole, and what a cut left of one is dropped; incur's own output slicing (`--token-offset`, `--token-limit`, `--full-output`) is blocked. So a card retrieved without a file comes back as `[redacted]` in those formats. The scrubber reads text, not every layout a program could invent, so the file (or a payment token) stays the way to pay, and the hints never lean on redaction to show a card. Where the file lands decides what the hints tell agents:

- **Local runs** (the caller's own machine). Every run's working folder is a fresh, empty `runs/<id>` folder of its own that is deleted when the run ends, so a bare name (`--output-file card.json`) would write the full card into that folder and lose it with the run, before the caller could use it: a bare name is unusable. The hints say: make a private folder in the caller's own shell (`d=$(mktemp -d)`), pass the absolute `"$d/card.json"`, use the fields only through command substitution inside the command that fills the checkout (`$(jq -r .card.number "$d/card.json")`), never read, `cat` or print the file into the conversation (a file read puts the number and CVC in the model's context just as stdout would), and `rm -rf "$d"` right after.
- **Proxied runs** (another machine or a sandbox: allowed by default, like every connected integration, until the owner turns the "Other machines and sandboxes" switch off). The node runs the call in a scratch folder deleted when the run ends and refuses paths outside it, so the file is gone before the caller can use it; the only way left would be `--include card` without a file, into the transcript. **Card checkout is not supported for proxied runs yet**: the file is gone with the run, and output redaction turns the number in stdout into `[redacted]`. The hints send those callers to `mpp pay` or `ucp checkout complete`, which pay with a shared payment token and never handle a card number. A hand-off for the file remains an open gap.

## Sign-in

Three ways in (`auth.providers`), all `device_code`, chosen per profile:

| id | login_args | Grants |
|---|---|---|
| `payments` | `auth login --client-name Pill --no-financial-insights --interval 2 --max-attempts 150 --format jsonl` | `payment_methods.agentic` only |
| `payments_insights` | `auth login --client-name Pill --interval 2 --max-attempts 150 --format jsonl` | payments and every financial-insights source action |
| `insights` | `auth login --client-name Pill --no-agentic-payments --interval 2 --max-attempts 150 --format jsonl` | financial insights only |

**The login streams, and only as `jsonl`.** With `--interval 2 --max-attempts 150`, login asks Link for a device code, yields the verification URL and phrase, then polls every 2 s (up to 150 tries, 5 minutes) until the member approves the connection, as "Pill", in the Link app, and yields its status as it polls. The owner step (`crates/node/src/integrations/owner_step.rs`) keeps the run going and reads its output as it comes, line by line, so the setup sheet shows the phrase and **Open in Link again** while login still polls. Which format prints a yield as it comes was measured on the pinned linux binary (in a clean cloud sandbox, 2026-12-18, sha256 checked, a fresh `LINK_AUTH_FILE` in a `mktemp -d` per run, stdout read through a pipe as the node reads it, seconds from start):

| `auth login --client-name Pill ...` | First stdout | Phrase first seen | Exit |
|---|---|---|---|
| `--interval 2 --max-attempts 3 --format json` | 5.06 s, all at once: one array of every yield | 5.06 s | 0 at 5.07 s |
| `--interval 2 --max-attempts 3 --format jsonl` | 0.59 s: `{"type":"chunk","data":{"verification_url":...,"phrase":...}}` | **0.59 s** | 0 at 5.08 s, after `{"type":"done","ok":true,...}` |
| `--no-financial-insights --interval 2 --max-attempts 3 --format json` | 4.94 s, one array | 4.94 s | 0 at 4.95 s |
| `--no-financial-insights --interval 2 --max-attempts 3 --format jsonl` | 0.48 s, one chunk a line | **0.48 s** | 0 at 4.94 s |
| `--interval 2 --max-attempts 3` (incur's default `toon`) | 0.52 s, one record a yield | 0.52 s | 0 at 4.99 s |
| `--format json`, no `--interval` | 0.48 s, one array with `_next` `auth status --interval 5 --max-attempts 60` | 0.48 s | 0 at 0.48 s |
| `--format jsonl`, no `--interval` | 0.50 s, one chunk and `done` | 0.50 s | 0 at 0.51 s |

incur gathers an async generator's yields into one array under `json` and writes it when the generator ends; `jsonl` writes one envelope a yield (and `toon` one record a yield; `yaml` and `md` were not measured). So under `--format json` the phrase would reach the screen only once the member had already approved (or 5 minutes passed): the sign-in could not start. Under `jsonl` each line is one envelope (`{"type":"chunk","data":{...}}`, then `{"type":"done","ok":true,"meta":{...}}`), and the owner step's parser (`OwnerStepParser`, `crates/proto/src/integrations_exec.rs`) reads `"phrase"` and `"verification_url"` from the first line as it reads them from flat JSON, and never reads a line of JSON as a prose prompt, so incur's error envelope when the member denies (`{"type":"error","ok":false,"error":{"code":"UNKNOWN",...}}`) keeps the phrase shown and is never one itself (`stripe_links_streamed_jsonl_sign_in_is_read_from_its_first_line`). The page is `https://app.link.com/device/setup?code=<phrase>`, with the phrase already in it. `auth login --help` documents `--interval` as "polls until authenticated or timeout is reached, yielding status on each attempt" and `--format <toon|json|yaml|md|jsonl>`; it says nothing on when each prints. Each login left the pending session in `session.json` at `0600`. Once the member approves, login exchanges the code and ends (its help: "polls until authenticated"); `test_args` (`auth status --format json`) then confirms it, and a login that ran out of tries leaves the pending code for `auth status` to exchange later (`pollAuthStatus` in `src/commands/auth/index.tsx`).

**`auth status` never fails, so `test_args` proves no sign-in by its exit code.** It yields `{"authenticated": false, ...}` and returns normally whether the profile is signed out or waiting for approval, and incur exits non-zero only on an error result or a throw. `pollUntil` (`src/utils/poll-until.ts`) treats interval 0 as one terminal yield, and running out of `--max-attempts` or `--timeout` as a terminal yield too, never an error. Run on the linux binary: signed out, `auth status --format json`, `--interval 1 --max-attempts 2`, `--interval 1 --timeout 3` and all three together each print `authenticated: false` and **exit 0**; with a pending code each prints `authenticated: false, pending: true` with the `verification_url` and `phrase`, and **exits 0**. With tokens on disk it reports `authenticated: true` without asking Link, so a session revoked in the Link app still reads as signed in. No flag changes this, and `user-info retrieve` (which does fail signed out) would never exchange the pending code.

**So the probe reads its JSON** (`test_json_match`: `{"0.authenticated": true}`). `auth status --format json` prints a **list of one status** (incur's output of the generator): signed out `[{"authenticated": false, "credentials_path": ...}]`, signed in (a session file `{"auth": {...}}` on disk) `[{"authenticated": true, "access_token": "<first 18 characters>...", "token_type": "Bearer", "credentials_path": ...}]`, both exit 0. The node passes the probe only when the output reads whole as JSON and its first item says `"authenticated": true` exactly: output cut short, not JSON, an empty list, `"true"`, `1` or null fail it, said without echoing what the test printed; `test_cleanup_args` (none here) would still run. A node from before (`integration_runtime_v3`) is never sent such a probe. The hub's check still does not ask Link, so a session revoked in the Link app reads as signed in until a call fails.

**Signing out** is the owner's step (`logout_args` `auth logout --format json`, `integration.owner_step` `logout`, under the profile's own way in). On the 1.7.1 binary it exits 0 signed in, signed out or with a pending code, prints `{"authenticated": false}`, and deletes `session.json` (`deleteConfig`); once it exits 0 the hub keeps the profile as signed out ("Signed out") until a check passes. Agents may never run it (`auth logout` stays blocked).

**Removing a profile** (`integration.profile_remove`, or disconnecting Stripe Link) wipes its folder off its machine (`IntegrationOp::ProfileWipe`): `<profile>/link-cli/session.json` with it, a link in the folder removed and never followed, so the same profile name added again starts signed out. Run on the linux binary: `auth login --client-name Pill --format json` without `--interval` exits 0 at once with `verification_url`, `phrase` and `_next` `auth status --interval 5 --max-attempts 60` (which agents may also run, at read-only), and leaves `session.json` at `0600`; the streaming login above leaves it the same.

## Triggers

One poll every 10 s, on the read-only list: `spend_request.status_changed`, `link-cli spend-request retrieve {param:request} --filter-output id,status,merchant_name,amount,currency,expires_at,updated_at --format json`. It is a `GET`, never a webhook (`--completion-callback-url` stays blocked). It prints a list of one, known by `id`, and `status` is watched. Run on the pinned program against a local stand-in for the vendor's API (2026-12-25, Linux x86_64, no account): the words below were taken, and the fields named here were in what it printed.

- **Why `--filter-output`.** An event is kept by Pill and read by an agent. Without `--include`, `retrieve` still prints whatever Link's answer holds: given a `shared_payment_token` and an `approval_url`, 1.7.1 printed both. A payment token pays, and output redaction knows only card numbers. With the filter, incur's own output option, it printed the named fields and nothing else. `POLICIES['dev.pill.stripe-link']` in `scripts/audit-integrations.mjs` refuses a trigger that runs any other command, one without the filter or with it twice (incur goes by the last), one that names any other field, and one that passes `--include`.
- **A request that does not exist** ends with exit 1 (`NOT_FOUND`), so the poll fails and says so.
- **Every way in may name it, two can run it.** A profile signed in under Insights only has no spend requests, and its poll fails. A manifest cannot tie a trigger to a way in.
- The hub's own follow-up of a request an agent makes (Known gaps, 7) is apart from this and unchanged.
- **For a live subscription alone** (`subscription_only`). A request settles, and a routine would go on reading it every 10 s, around the clock; a subscription ends by itself. The audit script refuses the trigger without it.
- **Run as Pill runs a trigger.** A trigger always runs in the node's own sandbox, which reaches only the hosts named here and starts only the program's own files. Run so on Linux x86_64 with a made-up sign-in (2026-12-26), it started and Link's sign-in server refused the session. The request itself was not reached. Not run on a Mac.

## Network

`api.link.com` (API), `login.link.com` (device sign-in, `DEFAULT_AUTH_BASE_URL`), `app.link.com` (approval and wallet pages the member opens). No npm registry or other phone-home (traced, §Variables). `mpp pay <url>` also reaches the URL the agent pays, and `ucp checkout` the business's checkout through Link.

`mpp pay <url>` is a general HTTP client: it probes the URL (any method, headers and body the caller gives with `-X`, `-H`, `-d`) and hands back a reply that is not a 402 as it is (`MppResource.decode`, `readResult`). For a proxied caller that is a fetch from the hosting machine's network, localhost and LAN included: the same class as Bruno or agent-browser, held by the Standard level and the project's access grant. Calls from elsewhere are allowed by default, like every connected integration; the owner can turn them off with the "Other machines and sandboxes" switch in Settings.

## Known gaps

1. ~~Tier-scoped flags~~ **Closed**: `blocked_flags[].tier`; read-only retrieves a status, never `--include` (§Levels).
2. ~~Required flag pairs~~ **Closed**: the hub refuses `--include card` without `--output-file` naming a file, and the node keeps that file `0600` (§Card numbers); output redaction stays as a second line of defence. A hand-off of the file to a proxied caller is still open.
3. ~~A file of the profile's own~~ **Closed**: `profiles.file_envs` `LINK_AUTH_FILE` = `link-cli/session.json`.
4. **Switching a profile's account or access.** ~~No owner logout, no wipe on removal~~ **closed**: the owner signs a profile out (`logout_args`, then sign in again under the new way in), and removing a profile wipes its session file (§Sign-in). Signing in again without signing out first still refreshes the old session ("You are already logged in"), so a screen that changes a profile's way in should run the sign-out first; until one does, revoking the "Pill" connection in the Link app also works.
5. **Intel Macs.** No `darwin_x86_64` build upstream. The npm package would run there, but only with its install script off and floating dependencies.
6. ~~Owner-step streaming~~ **Closed**: the owner step reads a sign-in's output as it comes, and the login prints as `jsonl` so its phrase comes first (§Sign-in).
7. ~~Approval wait~~ **Closed**: a spend request waiting on the member (`pending_approval` with an `https` approval page, or `requires_action`) becomes an Inbox ask with a spend card on the calling thread, raised by the hub; the hub polls `spend-request retrieve` (read-only, never `--include card`) outbound, with no webhook, until it settles, answers the ask, and wakes the thread; a Deny in Inbox cancels it at Link (`crates/hub/src/integrations/stripe_link.rs`). An agent polling itself still uses `--interval 5 --timeout 100` (or `--max-attempts 20`), under Pill's 120-second run limit.

## Deviations from the original spec

- `spend-request retrieve` is read-only now, with `--include` blocked at read-only.
- `test_json_match` reads `0.authenticated`, not `authenticated`: `auth status --format json` prints a list of one status (verified on the binary), and a root-object-only check would fail every sign-in.
- `auth status` is read-only rather than also refreshing scopes; `auth login`/`logout`/`upgrade` are owner steps or blocked, not admin commands.
- `NO_UPDATE_NOTIFIER=1` is set as asked; the release binary has no version check to stop (§Variables).
- `auth status` is the sign-in's finishing step; it exits 0 signed out, so the probe reads its JSON (§Sign-in).
- The login runs as `--interval 2 --max-attempts 150 --format jsonl` rather than `--interval 5 --timeout 300`: it polls in its own run while the owner step streams its phrase (`--format json` would print it only once polling ends, §Sign-in), and `auth status` stays the probe that confirms it.
