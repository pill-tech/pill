# Shopify: audit

| | |
|---|---|
| Upstream | https://github.com/Shopify/cli (`shopify`, TypeScript, oclif) |
| License | `MIT` |
| Install | `npm`: `@shopify/cli@5.2.4` (`latest` dist-tag at audit; engines `node >=22.12.0`), install scripts off |
| npm integrity | `sha512-6akG9LCVoexhI3zPZwetrAOESHeCD8iY+NL59/hY+ibJ9XfRaoZ3fL1wIY7YT8TCEjMrrxZlXhCozAc0bt/yLw==` (shasum `3a186417eb715d9c787b0d9e754edf62a5386e89`) |
| Provenance | SLSA v1 provenance attestation on the registry; `npm audit signatures`: 49 packages with verified registry signatures, 4 with verified attestations |
| Advisories | OSV (`npm`, `@shopify/cli@5.2.4`): none. `npm audit`: 0 of any severity (48 prod dependencies) |
| Dependencies | `@ast-grep/napi` 0.43.0, `clipboardy` 4.0.0, `esbuild` 0.28.1, `global-agent` 3.0.0 (exact pins in its `package.json`); the rest is bundled into `dist/` |
| Sign-in | the CLI's own `store auth` as `login_args` (browser OAuth with a loopback callback; see Sign-in) |
| Runs on | Linux nodes only (see Auto-upgrade) |
| Audited | 2026-12-15, installed in clean cloud sandboxes with `npm install --ignore-scripts --no-audit --no-fund --save-exact`, and `dist/` and `oclif.manifest.json` read directly |

## Auto-upgrade (`no_auto_update`)

5.2.4 upgrades itself after commands unless a stored switch says not to:

- `dist/chunk-YL45OEQV.js`: `function se(){return tu??=new ur({projectName:\`shopify-cli-kit…\`}),tu}` and
  `function I$(t=se()){return t.get("autoUpgradeEnabled")??!0}`: **on by default**.
- The postrun hook (`dist/chunk-MLKNX5TN.js`) runs `versionToAutoUpgrade()` at most once a day
  (`runAtMinimumInterval("auto-upgrade",{days:1})`), and skips any command whose id contains `upgrade`
  (`!s.includes("upgrade")`). `dist/chunk-VIAJUX6U.js` `Xe()` skips only when the switch is off, under
  `CI`, or on a pre-release; `SHOPIFY_CLI_FORCE_AUTO_UPGRADE` can only force it on.
- That once-a-day stamp lives in the kit config's `cache`, which the `overwrite: true` seed resets
  before every run, so in pill the check runs on every call. It stops at once: the seeded switch is off
  (`Auto-upgrade: Skipping because auto-upgrade is not enabled.`).
- An upgrade from a "global" install runs `npm install -g @shopify/cli@<newer 5.x>`. `currentProcessIsGlobal`
  (`dist/chunk-6WVS2CB7.js` `Jr()`) calls a run global when no project folder is found from
  `--path`, `INIT_CWD` or the working folder. Every run, local or proxied, executes in an empty run folder
  of its own, which holds no `package.json`, so the upgrade would land in the
  node's own global npm prefix, outside pill's install.

Where the switch lives: `conf` (`dist/chunk-YL45OEQV.js`) sets
`r.cwd=fr(r.projectName,{suffix:"nodejs"}).config`, with `fr` the bundled `env-paths`
(`dist/chunk-R4E2E4NN.js`):

- Linux: `config: join(XDG_CONFIG_HOME || ~/.config, name)`. With pill's `xdg_env` isolation that is
  `<profile>/config/shopify-cli-kit-nodejs/config.json`, so `profiles.seed_files` writes
  `{"autoUpgradeEnabled":false}` there before every run (`overwrite: true`). Verified by running the
  CLI with that file: `config autoupgrade status --json` prints `{"enabled": false}` and
  `version --verbose` logs `Auto-upgrade: Skipping because auto-upgrade is not enabled.` Without it,
  `enabled: true`.
- macOS: `p=o=>{let t=e.join(n,"Library");return{…config:e.join(t,"Preferences",o)…}}` with
  `n=os.homedir()`, chosen by `c.platform==="darwin"?p(o):…`. `XDG_CONFIG_HOME` is ignored, no option
  or variable moves it, and `HOME` is never a manifest's to set. No seed can reach
  `~/Library/Preferences/shopify-cli-kit-nodejs/config.json`, which is also the person's own Shopify
  CLI config. The one variable that turns auto-upgrade off, `CI`, also refuses sign-in (Sign-in).
  So `os_support` is `["linux"]`. Threads on macOS reach a
  Linux-hosted profile through the hub by default, like every connected integration (the owner can turn
  that off with the "Other machines and sandboxes" switch in Settings). Revisit if upstream adds a config-dir override on darwin.

`overwrite: true` is safe: `shopify-cli-kit-nodejs/config.json` holds only `autoUpgradeEnabled`, the
account `sessionStore`/`currentSessionId` (for `auth login`, which agents cannot run) and a `cache` of
rate-limit and notification stamps (reset each run; see above and Telemetry). Store sign-ins live in another file, never seeded:
`dist/chunk-Z4QB6PQS.js` `j(){return ke??=new b({projectName:qe})}`, `qe="shopify-cli-store"`, keyed
`7e9cb568cfd431c538f36d1ad3f2b4f6::<store>`; calling the CLI's own persist function under
`XDG_CONFIG_HOME` wrote `config/shopify-cli-store-nodejs/config.json` and nothing else.

`upgrade` and each spelling found of `config autoupgrade on` (spaced, colon, and the spaced-then-colon
`config autoupgrade:on`) are blocked at every grant, and `--output-file` is blocked, so no call turns
the switch back on or overwrites the seed mid-run. A run that did would still be reset by the next seed.

## Sign-in

`store auth` is a PKCE browser OAuth with a loopback callback, not a device code (`dist/index.js`):

- `var Ln=13387,At="/auth/callback"`; the redirect URI is `http://127.0.0.1:13387/auth/callback`.
- `https://<store>/admin/oauth/authorize?client_id=…&scope=…&code_challenge_method=S256`, then
  `POST https://<store>/admin/oauth/access_token`.
- `Wn()` listens on `127.0.0.1:13387` only, for at most 300 s, during the owner's setup step;
  `Ot()` refuses under `--no-input` ("Store authentication requires browser interaction…").

So sign-in completes only from a browser that reaches the node's `127.0.0.1:13387`: a desktop Linux
node, or an SSH port-forward to it (`ssh -L 13387:127.0.0.1:13387 <node>`). `setup_note` says so.
The listener is loopback-only and exists only while the owner's `login_args` run; agents are
blocked from each spelling found of `store auth`, `auth` and `hydrogen login`.
pill has no flow for a CLI's loopback browser sign-in, and `oauth_pkce` would need pill's own Shopify
app, so the manifest says `device_code` with `login_args` (the flow that runs the tool's own sign-in
command). `SHOPIFY_CLI_DEVICE_AUTH=1` only affects the account `auth login` device flow; it is kept so
that path prints a code instead of launching a browser.

The account device flow refuses non-interactive runs: `dist/chunk-RAW67RRA.js`
`if(…_N()||fD())throw new $e("Authorization is required to continue, but the current environment does not support interactive prompts.")`,
where `_N` is `--no-input`/`SHOPIFY_FLAG_NO_INPUT` (`dist/chunk-4QIKIDGZ.js`) and `fD` is
`function oM(){return qI(process.env.CI)}` (`dist/chunk-TGW63IWP.js`). This is why `CI` is never set.

The store is a plain field, not a secret: `SHOPIFY_FLAG_STORE` (every `store` command's `--store`/`-s`
reads it), checked against `^[a-z0-9][a-z0-9-]*\.myshopify\.com$`. Each profile is one store;
another store is another profile (`multi_profile: true`: both conf files follow each profile's XDG folders).

### Setup check

`test_args` is `store info --json --no-input`. Without `--no-input`, a store that has no sign-in yet
falls back to the account device sign-in (`SHOPIFY_CLI_DEVICE_AUTH=1`): it prints a verification code
and waits for it to be approved, so with no terminal attached the check hung until the node's own
timeout. With `--no-input` it exits 1 in about 1.5 s with `Authorization is required to continue, but
the current environment does not support interactive prompts.` (checked live with 5.2.4 on Linux).
`--no-input` only turns prompts and browser sign-in off, so a store signed in with `store auth`
reads as before. It is a flag on the check alone: `SHOPIFY_FLAG_NO_INPUT` in `env_overrides` would
also reach `login_args`, which need the browser.

## Read-only, enforced

`capability_tiers` is `["read_only"]` alone. Each layer below holds on its own. pill does not yet cap
a grant at the manifest's `capability_tiers` (a grant may still carry `standard`; tracked as a
follow-up), so the layers that hold at every grant matter most:

1. **Shopify's OAuth scopes.** `login_args` asks for `read_orders,read_products,read_customers,read_inventory`
   only; the store's Admin API refuses any write under that token.
2. **The CLI.** `store execute` refuses a mutation unless `--allow-mutations` is passed
   (`dist/index.js` `tc()`: "Mutations are disabled by default for shopify store execute.").
3. **pill, at every grant.** `--allow-mutations` is a blocked flag (it has no short form), and the
   blocklist (Commands) refuses scaffolds, dev servers, plugins, sign-in, upgrades and store changes
   whatever the grant.
4. **pill, at a read-only grant.** `tier_subcommands.read_only` binds read-only grants only: they run
   only `["store","info"]` and `["store","execute"]`.

`--store` and `-s` are blocked on every call, so a call never names another store: `-s` is `--store`
on `store *` and on the `app`/`theme` commands that take one, and `--shop` on `hydrogen deploy`, `link`
and `login`; its only other use, `plugins install --silent`, is blocked anyway. `--version` on
`store execute` is the Admin API version and stays. `--output-file` (no short form) is blocked: stdout
carries the result, and a local run could otherwise overwrite the seeded config mid-run.
`--query-file` and `--variable-file` read local files and send them to the store; only proxied calls
run inside the OS sandbox, which confines them to their own folders.

## Commands (oclif, 138 in `oclif.manifest.json`)

oclif reads `store auth` (spaced, `topicSeparator: " "`), `store:auth` (colon) and, through
`normalizeArgv` (`dist/chunk-C5DKLOW4.js`), a spaced first word followed by a colon id (`config
autoupgrade:on` runs `config:autoupgrade:on`; `a:b c` only shows help). Aliases found:
`plugins:install` → `plugins:add`, `plugins:uninstall` → `plugins:unlink`, `plugins:remove`, and the
hidden `kitchen-sink all`. Blocked at every grant, in each of those spellings found:

- Self-update and config: `upgrade`, `config autoupgrade on`, `config autocorrect on` (autocorrect
  would run a corrected, possibly blocked, command), `hydrogen upgrade` (runs an npm install).
- Project scaffolds: `hydrogen init` (`--template` takes any git URL, `--install-deps` installs it and
  runs its scripts, `--mock-shop` needs no sign-in), `app init` (`--template <repo>`), `theme init`
  (`--clone-url <url>`). A script run that way could read the profile's store token.
- Plugin code: `plugins` and every `plugins:*` (`install`/`add`, `link`, `update`, `reset`,
  `uninstall`/`unlink`/`remove`, `inspect`).
- Listeners, tunnels, local servers and browsers: `app dev` (tunnel), `app graphiql`,
  `app webhook trigger`, `theme dev`, `theme console`, `theme language-server`, `store graphiql`,
  `store open`, `hydrogen dev`, `hydrogen preview`, `hydrogen debug cpu`.
- Sign-in: `auth`, `auth:login`, `auth:logout`, `store auth` (and `store auth list`), `store stripe-auth`,
  `hydrogen login`, `hydrogen logout`.
- Store changes: `store create` (`dev`, `preview`), `store delete`.
- `send-analytics`.

The spaced-then-colon spellings blocked: `config autoupgrade:on`, `config autocorrect:on`,
`app webhook:trigger`, `hydrogen debug:cpu`, `store auth:list`, `store create:dev`,
`store create:preview`. On top, a read-only grant runs only `store info` and `store execute`.

## Network

`*.myshopify.com` (the store's Admin API and OAuth), `accounts.shopify.com`, `*.shopify.com`.
`permissions.network` is declarative today: hub, node and the Landlock sandbox do not yet filter
egress, so leaving a host out does not block it. Every `shopifysvc.com` host in `dist/` is telemetry
or outside `store` commands, so none is listed, and a future egress filter denies them:

- `error-analytics-production.shopifysvc.com`, `error-analytics-sessions-production.shopifysvc.com`: Bugsnag error reports (still sent; see Telemetry).
- `monorail-edge.shopifysvc.com/v1/produce`: usage analytics (`SHOPIFY_CLI_NO_ANALYTICS=1`; pill's `DO_NOT_TRACK=1` also turns it off).
- `otlp-http-production-cli.shopifysvc.com`: metrics.
- `destinations.shopifysvc.com`: Business Platform organization and app APIs (`app`, `organization`), not `store`.

## Triggers

| Trigger | Command | Every | Reads |
|---|---|---|---|
| `orders.created` | `store execute` of one query: `orders(first: 50, sortKey: CREATED_AT, reverse: true)` | 120 s | `data.orders.nodes`, newest first, by `id` |
| `orders.updated` | the same, `sortKey: UPDATED_AT` | 120 s | `data.orders.nodes`, newest first, by `id+updatedAt` |

An earlier draft put the cursor inside a search string (`query: "created_at:>'{cursor}'"`), and had no way to read the envelope. Neither is so now:

- **Nothing is filled in.** The query is fixed, and its variables are `{"n": 50}`, passed as JSON (`json_args`). Each poll reads the same newest page and tells orders apart by id, so no cursor and no parameter reaches Shopify's search syntax. The audit script refuses a Shopify trigger that asks anything but these two queries, word for word.
- **The envelope is read as it is.** `items_path: data.orders.nodes`.

**Run in a clean cloud sandbox, 2026-12-27.** The pinned `@shopify/cli` 5.2.4, installed as above, ran each trigger's own words against a made-up store on the same machine over TLS (`pill-probe.myshopify.com`, a made-up session in `shopify-cli-store-nodejs/config.json`). Both read two orders; the rest is `orders.created`:

| The store answers | Exit | stdout |
|---|---|---|
| two orders | 0 | `{"data": {"orders": {"nodes": [...]}}, "extensions": {...}}` |
| no order | 0 | the same, with `"nodes": []` |
| part of the data, with `errors` | 1 | `{"error": {...}}` |
| `ACCESS_DENIED`, `orders: null` | 1 | `{"error": {...}}` |
| `THROTTLED`, each time | 1, after half a minute of its own retries | `{"error": {...}}` |
| HTTP 429, each time | 1, after some 20 s of its own retries | `{"error": {...}}` |
| HTTP 500 | 1 | `{"error": {...}}` |
| HTTP 401 | 1 | `{"error": {...}}`, and the CLI forgets the store's sign-in |
| (not signed in) | 1 at once, no request made | `{"error": {...}}` |

- **A failure is never a page.** Each ends with 1, a partial answer included, so none moves what is known. An empty list is always there, so `missing_items_empty` is left off.
- **stdout is the answer alone.** Progress goes to stderr. A poll takes about a second and makes two requests: the CLI asks the store which API versions it supports, then sends the query to the newest.
- **`--no-input`** keeps an unattended run from ever waiting for a person.
- **The fields are real.** Both queries were answered by Shopify's public schema proxy (`https://shopify.dev/admin-graphql-direct-proxy/`) for `2026-07` and `2026-10`, with no deprecated field.
- **Within the sign-in.** `orders` needs `read_orders`, which the sign-in asks for. The query is one, never a mutation, and is held to Read-only like any call.
- **What Pill reads.** Number, times, status, total and whether it is a test. No customer, email, phone, address, note or item is asked for, so Shopify never sends one. `field_allowlist` names the same fields.
- **An order that goes.** When one is deleted, an older one moves up onto the page. It is noted and not told.
- **What is missed.** More than 50 orders between two polls. The descriptions say so.
- **It is told its proxy in its own variables.** An unattended run's only way out is Pill's own proxy. This CLI reads `SHOPIFY_HTTP_PROXY` and `SHOPIFY_HTTPS_PROXY` alone. `pill-node` sets both on a confined run (`Egress::env`, since `990f857c08da`) and clears `SHOPIFY_NO_PROXY`, so even 22.12, the oldest Node.js the CLI accepts, reads orders. No manifest or profile may name any of the three (`DANGEROUS_ENV`). An older Pill sets neither, so there the CLI relies on Node's `NODE_USE_ENV_PROXY`, which it does set. Run on 2026-12-27 in a network with no other way out than a proxy, the two given by hand:

  | Node.js | With what an older Pill sets | With the two `SHOPIFY_` variables too, as Pill now sets |
  |---|---|---|
  | 24.23.0 | reads orders | reads orders |
  | 22.24.0 | reads orders | reads orders |
  | 22.12.0, the oldest the CLI accepts | fails, and never contacts the proxy | reads orders |

  Node's documentation dates the variable to 22.21.0 on the 22 line, and `--use-env-proxy`, which does the same, to 24.5.0 on the 24 line. The versions in between were not run. On an older Pill, a Node.js older than those fails each poll, and the reason is withheld (`field_allowlist`). The descriptions give the versions for both.

Not yet run against a real store.

## Telemetry

`SHOPIFY_CLI_NO_ANALYTICS=1` (read with `OPT_OUT_INSTRUMENTATION` and `DO_NOT_TRACK` by the
analytics gate) stops Monorail usage analytics and OTLP metrics. pill's baseline sets `DO_NOT_TRACK=1`.

Crash reports are not covered: `sendErrorToBugsnag` (`Jm` in `dist/chunk-RAW67RRA.js`) skips only in
Shopify's local service environment, in debug mode, or for expected (abort) errors. No variable turns
it off, so an unexpected error is reported to `error-analytics*.shopifysvc.com` with a sanitized
message and stack, the user id and command metadata. Its rate-limit stamp lives in the kit `cache`,
which the seed resets every run. Accepted as a documented residual risk for the
Linux read-only release.

## Residual risks

- Unexpected errors reach Bugsnag (`error-analytics*.shopifysvc.com`): no switch, and
  `permissions.network` is not enforced yet (Telemetry, Network).
- `runtime.capability_tiers` is not yet enforced on grants; the
  blocklist and blocked flags are what hold at a `standard` grant.
- `prerun` checks the npm registry for newer versions and may print a notice; it installs nothing.
- npm resolves the 4 runtime dependencies by the exact versions in the package's `package.json`; the
  registry's integrity check covers each.

## Re-audit

On a new version: re-read `autoUpgradeEnabled`, the postrun `upgrade` skip and once-a-day stamp,
`currentProcessIsGlobal` and the `env-paths` darwin branch (a config-dir override there would let
macOS back in); re-check `normalizeArgv` for new spellings; diff `oclif.manifest.json` for new
commands, aliases, scaffolds (`--template`, `--clone-url`), dev servers, tunnels or sign-in commands,
and for new users of `-s` or file-writing flags; grep `dist/` for new `SHOPIFY_CLI_*`
switches and hosts; check `store execute` still refuses mutations without `--allow-mutations`; confirm
store sessions still live in `shopify-cli-store`.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEEP** (@shopify/cli 5.2.4, npm tarball `dist/` and `oclif.manifest.json` read).

KEEP reason: `app build`/`deploy`, `theme` and `hydrogen build`/`deploy` load project JS configs in node. Only the hub's read-only allowlist keeps them out; the node does not.

1. **Egress.** `*.myshopify.com`, `accounts.shopify.com` and `*.shopify.com`.
   - `*.myshopify.com` includes any attacker's own store. The token is a per-store session, though, and the store is fixed by `SHOPIFY_FLAG_STORE`, with `--store`/`-s` blocked and no flag aliases on `store execute`/`store info` (`oclif.manifest.json`).
   - A missing session errors instead of starting a login (`dist/index.js`: "No stored app authentication found for …").
   - So the wildcard does not by itself leak the token, but it is broader than the one store host.
2. **Token printing.** `--verbose` request logging drops any header whose name contains `token`, `authorization`, `subject_token`, `cookie` or `signature` (`dist/chunk-RAW67RRA.js`: `c1e`, `Bo()`). That covers `X-Shopify-Access-Token`. `store info` and `store execute` print store data only.
3. **Escapes.**
   - `capability_tiers` is `["read_only"]`, and `tier_allows_offered` (in `crates/proto/src/integrations_exec.rs`) now clamps any grant to it. The hub therefore admits only `store info` and `store execute`.
   - That allowlist is checked on the hub only. `crates/node/src/integrations.rs` enforces `blocked_subcommands`/`blocked_flags` and nothing more.
   - On the node, `app build`, `app deploy`, `app function run`, `theme push` and `hydrogen build`/`deploy` stay unblocked. Hydrogen loads `vite.config.*`, and app extensions run their build commands. Shopify is treated as an inherently local build tool.
4. **Smoke argv** (for completeness). `["store","info","--json"]` with a dummy store session should fail with Shopify's 401 from `<store>.myshopify.com`.
5. **New blocks.** None.

## Reachable from elsewhere by default (2026-12-20)

The verdicts above were written when an integration was reached from other machines only once the owner turned that on. That is no longer so: every connected integration, Shopify included, is reachable from the owner's other machines and sandboxes by default, once a project has an access grant for it, and the owner turns it off for a connection with the "Other machines and sandboxes" switch in Settings. A call from elsewhere still runs on the machine that keeps the connection, in a scratch folder of its own, with network access only to the hosts `permissions.network` names and no programs but its own, its interpreter and its named helpers; its sign-in and saved secrets never leave that machine. The blocks below hold for every caller, the owner's own agents included.

- **No manifest change.** `app` and `hydrogen` `build` and `deploy` load the project's JavaScript configs in `node`. That is everyday use and stays open; from elsewhere a call starts in an empty scratch folder and may run only Shopify's own programs.
- **Still open (trade-off).** What a call may change is bounded by the signed-in account and the grant's level. Give the profile's credential the narrowest scope the granted projects need, or turn the switch off.

## A call from elsewhere gives back only its renewed sign-in (2027-01-02)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, `HOME` and the `XDG_*` ones among them. The CLI loads plugins from its data folder, and Node looks for modules in `$HOME/.node_modules`: left by such a call, either would run at the next `shopify` on the machine itself, where nothing confines it.

The call is given a copy of the store sign-in alone: `config/shopify-cli-store-nodejs/config.json` (up to 512 KiB). `shopify-cli-kit-nodejs/config.json` is written anew for every run by Pill itself (`seed_files`).

**What comes back.** Once the call is over, whatever it ended with and after a timeout too, the node reads that copy again: only a plain file of one name, within its size, held open and never through a link. Where it is another than the call was given, what the CLI writes anew of a session (its tokens and when they end) goes in the profile's file, for the stores and the people signed in there already with a refresh token, and never for another. When a token ends is taken out where the renewed session does not say. A session with no refresh token never changes. The file is written only under the profile's lock, and only while the profile's own is still, byte for byte, what the call was given (a new `0600` file, moved into its place): a sign-in made meanwhile or another call's renewal stays, and a profile removed meanwhile is not made again. Nothing else the call wrote comes back, and no file is made that the profile did not have. A store or session the call took out stays as it was: the CLI deletes it on a 401, which may only mean that another call renewed it first. So does one with an empty token. Why nothing was put back is in the node's log, never with a token in it, and never fails the call.

**What stays in the profile.** Each store is a name `7e9cb568cfd431c538f36d1ad3f2b4f6::<store>` with `currentUserId` and `sessionsByUserId`. The node's first start that does this writes the file anew with the stores whose name is a plain host's and that hold the session in use; of each session only the names the CLI writes, and only where its `store` is that store and its `userId` its own name; and `cliInstanceId`. Everything else in the profiles' folder is moved to `integrations/set-aside/shopify-<id>` in the node's data, and never deleted from there; folders with nothing in them are deleted. Nobody signs in again, but for a profile whose file is over 512 KiB, is not laid out as the CLI writes it, holds no such session or is no plain file: that is moved with the rest. Where something in the profile can't be moved, a folder in it holds more than 65,536 names or, on Windows, a name in it is one Windows refuses, the whole profile is moved; where the profile's own folder can't be (`chflags uchg` on macOS, which is first taken off the folders it is found on), all of the tool's profiles are. The node's log says each time to sign in again. On Windows a file another program holds open is tried again for about half a second. One still held by then (a sharing or lock violation) moves nothing more: the next start tries again. Access still denied by then does not pass by itself, and moves the whole profile. It is tried again at the next start too while a sign-in copied from this machine's own Shopify CLI, cut short, may still put a profile back as it was. Removing the profile deletes its part of it too.

**Still open (trade-offs).** A caller that can have the CLI write its own tokens there could leave others for a store the profile already has with a refresh token: they are checked for their form, not asked about. Calls at the same moment each have a copy: the first renewal put back stays, and the other's is dropped. A call the node itself does not see the end of (stopped with it, or killed) puts nothing back.
