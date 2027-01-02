# Vercel — integration audit

## Upstream

- Repository: https://github.com/vercel/vercel (CLI in `packages/cli`; npm `repository.directory` is `packages/cli`).
- License: Apache-2.0. Repository LICENSE: https://github.com/vercel/vercel/blob/main/LICENSE ; the published package declares `"license": "Apache-2.0"` and ships `LICENSE` (https://cdn.jsdelivr.net/npm/vercel@69.1.0/package.json, https://cdn.jsdelivr.net/npm/vercel@69.1.0/LICENSE). The native binary packages `@vercel/vc-native-*` and `@vercel/cli-support` are also Apache-2.0 (https://registry.npmjs.org/@vercel/vc-native-darwin-arm64/69.1.0, `license` field).
- Binary: `vercel` (also `vc`), from `bin` in the package (`./dist/vc.js`).
- Maintainer: Vercel Inc.

## Pinned release

| Field | Value |
|---|---|
| Package | `vercel` (npm) |
| Version | `69.11.1` (npm `dist-tags.latest` on 2026-12-30, published that day at 04:29:16Z: https://registry.npmjs.org/vercel) |
| Integrity | `sha512-qQuWs+ENDhSmqf8Om4GCkG/7po7/HhrhdbmIp+ndhNaUGZ6BIskXw9Ld5c/k+QArP5VKi8ncecdsxFAFtEXWgw==` (registry `dist.integrity`, https://registry.npmjs.org/vercel/69.11.1) |
| Platforms | macOS arm64/x64, Linux arm64/x64 (glibc and musl) via the exact-pinned optional dependencies `@vercel/vc-native-<platform>@69.11.1` |

npm strategy: no per-platform URL/SHA-256 table; npm's registry integrity check applies.

Sandbox verification: re-checked on a clean cloud sandbox (2026-12-13). The registry's record for `vercel@69.1.0` was fetched again: license `Apache-2.0`, repository `github.com/vercel/vercel` (`packages/cli`), `dist.integrity` `sha512-gGHXvd+HNYMWE/xQUfFkJ7gS/KArCZsyeeoX0yKc0MCyXTkBWQozsvaLhZVyF+eI9xa4IonolqMeFPNg/EVkuQ==`, no install scripts, no npm provenance attestation. The manifest also passes the manifest schema (python-jsonschema and ajv, Draft 2020-12) and `IntegrationManifest::from_json` + `check(None, allow_built_in = true)`. The later hardening fixes were re-verified separately (see Hardening fixes below).

How 69.x is built: the `vercel` package is now only a launcher (`dist/vc.js`). It runs the native binary from the optional dependency `@vercel/vc-native-<target>` (pinned to `69.1.0` in `optionalDependencies`), and falls back to `@vercel/cli-support` (the JS CLI) only on platforms without a native build (https://cdn.jsdelivr.net/npm/vercel@69.1.0/dist/vc.js, header comment lines 1-8 and the "Run the one package this platform maps to" comment at lines 42-48). The native binary is the JS CLI bundled with its runtime, staged from `packages/vc-native` (https://github.com/vercel/vercel/tree/main/packages/vc-native) and built by `packages/cli/native-esbuild.js`.

### Moved to 69.11.1 (2026-12-30)

`GHSA-4vjq-g8w9-c789` (medium; sign-in could be skipped on the root route of a Next.js app protected by its Proxy) covers `vercel` before 69.4.0. 69.11.1 is npm's latest, and OSV and the repository's advisories name nothing that covers it. The rest of this file was written from 69.1.0 and its links point there. What it rests on was checked again on 69.11.1, in a clean cloud sandbox:

- **Install.** `npm install --ignore-scripts` adds two packages, `vercel` and the machine's own `@vercel/vc-native-*`, and both have verified registry signatures. The package's only script is still `build`. The launcher (`dist/vc.js`) still starts the native program.
- **Commands.** `help.json` lists 653 commands, up from 622, and none is gone: every blocked and every Read-only command is still there. The Read-only ones gained no option that writes.
- **Sign-in, check and triggers.** `login` still prints an address and a code and waits; it was not completed with an account. Against a local stand-in for the API, `whoami --json` and each trigger's `list` print what 69.1.0 prints, but for the version and a new `current` field.
- **Promote and roll back.** Their help is unchanged, and so are the sentences Pill reads a promotion's outcome from.

Three new blocks. `daemons tui` and its alias are new since 69.1.0. `drives mount` is not: 69.1.0 already had it, hidden, so its `help.json` did not list it and it was not blocked there.

| Blocked | Why |
|---|---|
| `daemons tui`, `daemon tui` | Offers to run `npm install --global @vercel/tui`, whatever version is newest, and starts the program it installs (`@vercel/cli-support` 69.11.1, `dist/commands-routing.js`, `installTui`). The same reason as `skills`. `daemon` is `daemons`' own alias. |
| `drives mount` | Starts a helper program that mounts a drive on a folder of the machine and stays until it is interrupted. |

Other commands new to `help.json` stay at Standard: `drives export`, `drives import` and `drives files …` (hidden in 69.1.0 too) read and write local files as `blob get --output` and `blob put` already did; `dns enable` moves a domain's DNS to Vercel, and the safety notes name it; `reviews … enable|disable` switches a team's automatic reviews; `buy holiday-bundle` is under the note on `vercel buy`.

**Hidden commands.** `help.json` and `--help` leave out a command marked `hidden`, though it still runs. Compared by the command definitions in `@vercel/cli-support` (`dist/chunks/`, `hidden:!0`), 69.11.1 adds these. None is blocked, and none is on the Read-only list:

| Hidden | What it does |
|---|---|
| `automations` (alias `automation`) | The team's automations, which are scripts Vercel runs on an event, on a schedule or by hand: `list`, `inspect`, `create`, `update`, `enable`, `disable`, `approve`, `revoke`, `delete`, `run`, `validate`, `runs list\|inspect\|cancel` and `plans list\|inspect\|approve\|reject\|revoke\|run` (alias `plan`). `create` turns the automation on unless given `--no-enable`; `run` starts one; `approve` grants its standing permissions for later runs; `plans approve` starts the Plan once it is fully approved, unless given `--no-run`; `plans run` starts a Plan already approved. The safety notes ask for the member's yes first. |
| `cli-feedback`, `cli-feedback send` | For Vercel employees: prints instructions for drafting feedback on the CLI, and sends feedback read from stdin to Vercel. |
| `ai-gateway access-policies` (alias `access-policy`) | `list`, `inspect`, `create`, `update`, `delete` and `members list\|add\|remove` for the team's AI Gateway access policies. |
| `ai` | "Set up local coding agents". The pinned program answers `Unknown command "ai"`, also for `ai setup`. If a later pin turns it on, block it as `ai-gateway setup` is. |

- **`--yes` on `automations approve`.** It is deprecated for `--confirm-name <automation>`, and from an agent it approves nothing: an agent must pass `--confirm-name` and `--effects-digest`. `plans approve` is the same. The CLI tells an agent by its environment (`determineAgent`, `@vercel/detect-agent`), which Pill clears for each run, so do not count on that refusal here: as read in the code, `--yes` approves. `create`, `run` and `plans run` ask nothing at all.
- **Next audit.** Compare the command definitions in `@vercel/cli-support` between the two versions, not `help.json` or `--help` alone.

## Install strategy

npm, `package_spec` `vercel`, exact `69.11.1`, `allow_scripts: false`.

- The package's only script is `build` (https://cdn.jsdelivr.net/npm/vercel@69.1.0/package.json); there is no `preinstall`/`install`/`postinstall`. `@vercel/vc-native-darwin-arm64@69.1.0` has no `scripts` at all (registry metadata). So nothing needs install scripts.
- The native binary arrives as an npm optional dependency, which npm installs with scripts off. Pill's npm install must not use `--omit=optional` / `--no-optional`: if the native package is missing, the launcher downloads the same version's tarball from `registry.npmjs.org` into the CLI cache at first run (`fetchNativeBinary`, https://cdn.jsdelivr.net/npm/vercel@69.1.0/dist/vc.js lines ~284-360; host from `dist/native-download.js`). See Known gaps.
- The upstream GitHub repository is a periodic sync from Vercel's internal monorepo and currently shows `packages/cli/package.json` at `65.4.0` (https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/package.json). Source citations below are from that commit (`155eacf`); every command, flag and env var this manifest relies on was re-checked against the published 69.1.0 files (`dist/vc.js`, `dist/launcher-paths.js`, `help.json` at https://cdn.jsdelivr.net/npm/vercel@69.1.0/).

## Telemetry & self-update

Env overrides:

| Variable | Value | Why / citation |
|---|---|---|
| `VERCEL_TELEMETRY_DISABLED` | `1` | Any non-empty value turns telemetry off: `get enabled() { if (process.env.VERCEL_TELEMETRY_DISABLED) return false; ... }` — https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/util/telemetry/index.ts#L524-L529. The 69.1.0 launcher also skips its startup-timing collection when it is set (https://cdn.jsdelivr.net/npm/vercel@69.1.0/dist/vc.js line 13). |
| `NO_UPDATE_NOTIFIER` | `1` | The npm-registry update check runs only when `!process.env.NO_UPDATE_NOTIFIER` — https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/index.ts#L188-L191 (also Pill baseline). |
| `DO_NOT_TRACK` | `1` | Pill baseline; included per convention. |

No Vercel pager variable exists.

Self-update: an npm install is never auto-updated by the CLI. JS auto-update needs `updates.auto === true` in the global config and a global npm install (`canAutoUpdate`, https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/util/updates.ts#L29-L59); native auto-update only runs for installs inside the curl installer's root and never for non-interactive or agent runs (`scheduleNativeAutoUpdate`, https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/commands/version/native-auto-update.ts#L207-L227). The commands that turn it on or install other versions are blocked:

| Blocked | Why |
|---|---|
| `upgrade` | Installs another CLI version; `--autoupdate` turns automatic updates on (69.1.0 `help.json`, command `upgrade`). |
| `version`, `versions` | `version use` (aliases `switch`, `install`), `version update` (alias `upgrade`), `version check` and `version autoupdate enable` install versions or turn on auto-update (https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/commands/version/command.ts; `versions` is the top-level alias, same file line ~131). Blocked whole: `vercel --version` still works as a flag. |
| `telemetry enable` | Turns telemetry back on in the profile's config (69.1.0 `help.json`, `telemetry enable`). |
| `telemetry flush` | Sends stored telemetry events (https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/commands/telemetry/command.ts, `flush`). |
| `dev`, `develop` | Starts a local HTTP server, default `0.0.0.0:3000`, plus queue/cache/schedules ports, and has a `--tunnel` option (69.1.0 `help.json` `dev`; aliases and `tunnel` option in https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/commands/dev/command.ts). Inbound listener. |
| `env run` | Runs an arbitrary local command with pulled secrets (`vercel env run -- next dev`): an exec wrapper that can also start listeners (69.1.0 `help.json`, `env run`). |
| `setup`, `mcp`, `token-pass`, `tokenpass`, `ai-gateway setup` | Install plugins/skills/MCP config or write API keys into the host's coding-agent configs and shell rc files, outside the profile (69.1.0 `help.json`: `setup plugin`, `setup skills` "to ~/.agents/skills", `mcp`, `token-pass setup --shell-rc`, `ai-gateway setup`; alias `tokenpass` in https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/commands/token-pass/command.ts). |

## Webhooks

None. No manifest field declares one. `vercel webhooks create` only registers a webhook on Vercel's side pointing at a URL the member supplies; it opens nothing locally and is left available. `dev`/`develop` (local server and tunnel) are blocked.

## Network egress

| Host | Why |
|---|---|
| `api.vercel.com` | REST API base (`apiUrl = 'https://api.vercel.com'`, https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/index.ts#L195), device authorization and token endpoints (discovery below). |
| `vercel.com` | OIDC discovery issuer `https://vercel.com/.well-known/openid-configuration` (`VERCEL_ISSUER`, https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/util/oauth.ts#L5) and the device verification page the member opens. |
| `openapi.vercel.sh` | `vercel api` loads and caches the OpenAPI spec from `OPENAPI_URL = 'https://openapi.vercel.sh/'` (https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/util/openapi/constants.ts#L4). |

Not listed (turned off or not used): telemetry endpoint, `registry.npmjs.org` update check and native-binary fallback download.

## Sign-in & secrets

- Flow: `device_code` via the CLI's own `vercel login`. 69.x login is the OAuth 2.0 Device Authorization Grant (RFC 8628): `deviceAuthorizationRequest` → print verification URL and user code → poll the token endpoint (https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/commands/login/future.ts#L68-L240). It prints `Visit vercel.com/... and enter <code>` and keeps polling, so setup can show the code. `--token` is refused for `login` (`disabledGlobalOptions: ['token']`, https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/commands/login/command.ts).
- Public client id hard-coded in source: `VERCEL_CLI_CLIENT_ID = 'cl_HYyOPBNtFMfHhaUn9L4QPfTZz6TP47bp'` (https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/util/oauth.ts#L6). Endpoints from discovery (https://vercel.com/.well-known/openid-configuration, fetched 2026-12-13): `device_authorization_endpoint` `https://api.vercel.com/login/oauth/device-authorization`, `token_endpoint` `https://api.vercel.com/login/oauth/token`. `auth.oauth` is deliberately left out: the CLI keeps its own tokens (`auth.json`), so `login_args` is the preferred flow, and giving both would leave it unclear which path the hub takes.
- Tokens live in `<global config dir>/auth.json` (and `credentials.json` for DPoP) — `getAuthConfigFilePath`/`getDpopAuthConfigFilePath` in `@vercel/cli-config` (bundled in https://cdn.jsdelivr.net/npm/vercel@69.1.0/dist/launcher-paths.js). With `--global-config` that is the profile's own folder.
- No secret is declared. The CLI also reads `VERCEL_TOKEN` (https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/index.ts#L427-L428), not needed for this flow.
- `test_args`: `vercel whoami --json` (read-only; `--json` listed in 69.1.0 `help.json`, `whoami`).

## Profiles

`config_dir_flag` with `--global-config` (shorthand `-Q`, "Path to the global `.vercel` directory", https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/util/arg-common.ts#L39-L45). The CLI resolves its config folder from this flag first (https://github.com/vercel/vercel/blob/155eacfa16840e68ae54bc50ee72fc8e16733857/packages/cli/src/util/config/global-path.ts), and the 69.1.0 launcher reads it too (`globalConfigDirFromArgv()`, https://cdn.jsdelivr.net/npm/vercel@69.1.0/dist/vc.js lines ~410-420, ~470-478). `config.json`, `auth.json` and `credentials.json` all live in that folder.

`xdg_env` was rejected: without the flag the CLI takes the first existing folder of `$XDG_DATA_HOME/com.vercel.cli`, then `~/.now`, then `now` data dirs (`getGlobalPathConfig`, `dist/launcher-paths.js`). A fresh profile with no folder yet could therefore read a host-level `~/.now`. The flag avoids that.

## Triggers

Two polls, both `vercel list`, which Read-only may run. None is a webhook. Run on the pinned program against a local stand-in for the vendor's API (2026-12-25, Linux x86_64, no account): the words below were taken, and the fields named here were in what it printed.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `deploys.failed` | `vercel list {param:project} --json --status ERROR --limit 100` | 60 s | `id`, newest first |
| `deploys.status_changed` | `vercel list {param:project} --json --limit 50` | 30 s | `id`; watches `state` |

- **`list`, not `api`.** `vercel api /v7/deployments` (the trigger this file once had) reaches any endpoint with any method and stays off the read-only list. `list --status` asks the same of `GET /v6/deployments` (`state=ERROR`).
- **Fields.** `list --json` prints `{deployments, pagination, contextName}` (`@vercel/cli-support` 69.1.0, `dist/commands/list/index.js`). Each has `id` and `state`; the API's own `uid` and `readyState` are not in it.
- **With no project** a run lists every project of the signed-in team: its folder is new and empty, so none is linked. The parameter takes no dot, since `list` reads a word with one as a deployment's address and prints that one alone.
- **A list of the newest few.** An item is new when it was not among those already read, so one taken off the list brings the next older one up as new. For `deploys.failed`, deleting one of the newest 100 failed deployments can do that.
- **Older ones drop off.** As new ones come the oldest leave the list, each a `removed` event with only `previous`. Filter on `change` to pass those over. One that changes after it left is not seen.
- **One team.** It reads the team the sign-in has chosen. There is no parameter for another.
- **Run as Pill runs a trigger.** A trigger always runs in the node's own sandbox, which reaches only the hosts named here and starts only the program's own files. Run so on Linux x86_64 with a made-up sign-in (2026-12-26), both started and Vercel answered `Not authorized`. Not run on a Mac.

## Agent safety

Destructive or costly commands are named in `agent_hints.safety_notes`: production deploy/promote/rollback/rolling-release, `remove`, `project delete`, alias/domain/DNS/cert removal and domain moves, env var removal, Blob deletes, cache purges, firewall publish/discard, purchases (`buy`, `domains buy/renew`, `project buy`, `integration add`), `vercel api` write methods, and token revocation.

## Known gaps

- Source vs package: GitHub shows the CLI at 65.4.0 while npm is at 69.1.0 (GitHub is a periodic sync from Vercel's internal repo). Flag, command and env names were re-checked in the published 69.1.0 files, but line numbers point to the GitHub commit.
- The native binary (≈175 MB unpacked, `@vercel/vc-native-darwin-arm64@69.1.0` `dist.unpackedSize`) is a compiled build of the JS CLI and can't be diffed against source directly.
- If optional dependencies are skipped at install, the launcher downloads the native binary from `registry.npmjs.org` at first run (a host not in `permissions.network`). Pill's npm install must keep optional dependencies.
- `vercel sandbox` (Vercel Sandbox) and `vercel daemons` run code on Vercel's side and can cost money; they are left available and are not local listeners.

## Hardening fixes

| Blocked | Why |
|---|---|
| `bisect` | `bisect --run <SCRIPT>` runs a local script for each deployment. |
| `curl`, `httpstat` | Hand everything after `--` to the node's own `curl` / `httpstat`: `-o` writes anywhere and `-T ~/.ssh/...` uploads any file to any URL. |
| `skills` | `skills --yes` installs through `execa("npx", ...)`, the unpinned launcher the manifest checks ban as a program. |
| `agent init` | Writes `CLAUDE.md` / `AGENTS.md` into the working folder. |
| `sandbox copy` | Uploads local files to a Vercel Sandbox. |

- Triggers: `deploys.failed` was removed then, and is back in another form (see [Triggers](#triggers)).
- Pin review. 69.1.0 is still npm's `latest` (published 2026-12-11). OSV returns no advisories for it
  (`api.osv.dev` query, 2026-12-13). None of the five most recent releases (68.8.0 to 69.1.0) carries npm provenance
  attestations, so no newer or better-attested pin exists, and the pin stays. Disclosed explicitly:
  - Public source lag: the public `vercel/vercel` repository's CLI is at 65.4.0, and 69.1.0 ships a 184 MB native
    binary built from source that is not public, so the 69.x behaviour above was checked against the published package,
    not the repo.
  - No npm provenance: `npm audit signatures` cannot tie the tarball to a build.
  - Transitive advisories: an `npm audit` of the installed tree (in a clean cloud sandbox)
    found 1 critical (`tar <=8.0.1`) and 20 high, all in `@vercel/cli-support`'s dependency tree. Nothing pins those
    transitive versions (npm installs have no lockfile here); auditing installed trees is planned for the integration audit script.
- Verification (pill commit `3c070a770`, on main at `39ef832b1`): in a clean cloud sandbox, the manifest validated against the Draft 2020-12 schema (python-jsonschema and ajv strict) and every pinned file was re-downloaded (0 SHA-256 mismatches). A second sandbox run checked `from_json` + `check(None, true)` (passes) and `check(None, false)` (refused), refused every blocked entry bare, behind flags, with a flag between its words and upper-case, refused every attack command from the security review, and ran one normal call and `test_args` unblocked.

## Further hardening

| Blocked | Why |
|---|---|
| `sandbox cp` | 69.1.0 defines `sandbox copy` with `aliases:["cp"]`; `vercel sandbox cp --help` resolves to `sandbox copy`. `copy` also writes from a remote sandbox to any local path, a write-anywhere primitive like `curl -o`. |

- Verification, in a clean cloud sandbox together with the other built-in manifests audited alongside it (on main at `39ef832b1`): Draft 2020-12 13/13 (python-jsonschema, ajv strict); `check(None, true)` 13/13 pass and `check(None, false)` 13/13 refused; 1,708 blocked-entry forms and 117 attack commands refused, including `go-migrate`, `sandbox cp`, `migrations squash` and Netlify `login`/`logout`/`switch`; normal calls and `test_args` run; `PLANETSCALE_ORG` no longer declared.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--global-config` (global)
- `-Q` (global)
- `--api` (global)
- `--token` (global)
- `-t` (global)
- `--yes`, `-y`, `--confirm` (Read-only alone; see Read-only)

Verified against vercel 69.1.0 (`npm i vercel@69.1.0`, `vercel --help` and `dist`): `-Q` is only `--global-config`; no subcommand defines its own `-Q`. `global-config` the subcommand is a word, not a flag, and still runs. The runner's injected `--global-config <profile folder>` is never refused. `--api` (hidden) sets the API URL, and a test during the security review sent the profile's stored token to a capture server through it, so it is blocked; `--token` would put a token in argv and is blocked too. Its short form `-t` is blocked as well: `vercel --help` lists `-t, --token` as a global option, and the option specs embedded in the native 69.1.0 binary hold exactly one `shorthand:"t"` (the global `token`), so no subcommand defines another `-t`. Cost of one-letter `-t`: any single-dash word holding `t` is refused, including an attached value (`-pmy-team-site`); write the value as its own word (`-p my-team-site`) or use the long form (`--scope`).

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEEP** (vercel 69.1.0). Read: the npm tarball's `help.json` (622 commands), `dist/vc.js`, and `@vercel/cli-support` 69.1.0 `dist/`.

KEEP reason: `vercel build` runs framework builders as JS in node locally. `deploy` is the default command, and 600+ commands ship in a native binary.

1. **Egress.** `api.vercel.com`, `vercel.com` and `openapi.vercel.sh`: no wildcard. `vercel api` to any other absolute URL is denied by egress. This bar passes.
2. **Token printing.** `api --generate=curl` prints a `<TOKEN>` placeholder, not the token (`@vercel/cli-support` `dist/chunks/chunk-WGD6NRE6.js`, `generateCurlCommand`). `--token`/`-t`, `--api` and `--global-config` were already blocked, as were `curl` and `httpstat`. `env pull` and `pull` write project env values (secrets) into `.vercel`/`.env` files in the run's folder. Not fully audited across 622 commands.
3. **Escapes (open).**
   - `build` is unblocked. It runs framework builders in a node worker (`dist/internal-build-worker.js`) on whatever project is in the folder.
   - The launcher (`dist/vc.js`) runs a native `@vercel/vc-native-*` binary that it may download into the CLI cache at run time (`dist/native-download.js`).
   - `deploy` is the default command (`vc my-app` = `vc deploy my-app`), so any unknown first word deploys a folder.
   - Also unreviewed: `sandbox` (remote shells), `daemons`, `drives`, `kms import`, `agent`, `setup plugin`/`gateway` and `connect`.
4. **Smoke argv** (for completeness). `["whoami"]` with a dummy token should get HTTP 403 from `api.vercel.com`.
5. **New blocks.** None. A `build` block would also bind local agents, so it is left to the owner's decision.

## Reachable from elsewhere by default (2026-12-20)

The verdicts above were written when an integration was reached from other machines only once the owner turned that on. That is no longer so: every connected integration, Vercel included, is reachable from the owner's other machines and sandboxes by default, once a project has an access grant for it, and the owner turns it off for a connection with the "Other machines and sandboxes" switch in Settings. A call from elsewhere still runs on the machine that keeps the connection, in a scratch folder of its own, with network access only to the hosts `permissions.network` names and no programs but its own, its interpreter and its named helpers; its sign-in and saved secrets never leave that machine. The blocks below hold for every caller, the owner's own agents included.

- **No manifest change.** `build` and `deploy` (its default command) run framework builders as JavaScript in `node`. That is everyday use and stays open; from elsewhere a call starts in an empty scratch folder and may run only Vercel's own programs.
- **Still open (trade-off).** What a call may change is bounded by the token's own access and the grant's level. Give the profile's credential the narrowest scope the granted projects need, or turn the switch off.

## Read-only (2026-12-23)

Before this, a profile kept at Read-only ran anything not blocked: with no `runtime.tier_subcommands.read_only`, Pill relied on the sign-in itself being read-only, and `vercel login` signs in as the member, with their role in every team. A Read-only grant on a Standard or Admin profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand.

39 commands (`ls` is `list`'s own alias):

`whoami`, `list`, `ls`, `inspect`, `logs`, `activity`, `metrics`, `health`, `alerts inspect`, `project list`, `project ls`, `project inspect`, `environments list`, `environments ls`, `promote status`, `rollback status`, `rolling-release inspect`, `alias list`, `alias ls`, `certs list`, `certs ls`, `crons list`, `crons ls`, `dns list`, `dns ls`, `dns inspect`, `domains list`, `domains ls`, `domains inspect`, `redirects list`, `redirects ls`, `teams list`, `teams ls`, `flags list`, `flags ls`, `flags inspect`, `storage list`, `integration list`, `integration ls`.

Each was run with `--help` on the published 69.1.0 and answered as the command named here. What each does was read in the public source (`155eacfa16840e68ae54bc50ee72fc8e16733857`, CLI 65.4.0, as under Known gaps) and in 69.1.0's `help.json`.

**`--yes`, `-y` and `--confirm` are blocked at Read-only** (`runtime.blocked_flags`, `tier: read_only`). Several reads find their project from the folder (`project inspect`, `environments list`, `promote status`, `list`); in a folder not linked yet, `--yes` links it, and makes a new project when none matches (`util/link/setup-and-link.ts`, `util/input/input-project.ts` line 273). Without those flags no project is ever made. With no terminal the command stops and asks for `--yes`; under `--non-interactive` it links the folder to an existing project of the same name when there is one, which writes `.vercel` in that folder and nothing at Vercel, and stops otherwise. `--confirm` is `list`'s old name for `--yes` (`commands/list/index.ts` line 121).

Left to Standard on purpose:

- `env list`: prints readable values, in its table and under `--json`. `env pull` writes them to a file.
- `project protection status`, `deploy-hooks list`, `webhooks list`, `drains list`, `routes list|inspect`, `firewall *`: bypass secrets, addresses that act on their own, or headers and rules that can hold a secret.
- `api`: any endpoint, any method.
- `alerts` alone: the prefix would also admit `alerts mute`. `alerts inspect` is listed.
- `domains verify`, `flags sdk-keys`, `tokens`, `blob`, `connect`: change state, or handle keys and files.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned 69.1.0: `vercel list` reads the linked project (`.vercel/project.json` in the working folder) unless given `--all`, and `vercel env` reads only the linked project. The global `--cwd <DIR>` runs a command in another folder, so the quick examples use `vercel list --all` and `vercel env list ... --cwd /absolute/path/to/linked/project`.

## Windows (2027-01-01)

Checked on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path (`docs/plugins/integration.md`, `npm` on Windows). `vercel --version` ran on the machine itself and held in an AppContainer: it starts its own native build (`@vercel/vc-native-win32-x64`), which ran held too. With a made-up token, a call on the machine itself was answered (`The token provided via VERCEL_TOKEN environment variable is not valid`); held with no network, it did not end in 40 seconds. No sign-in was made there. **Triggers** (`poll`) run held in an AppContainer on the PC that keeps the integration too, and need the network: on Windows that takes the one-time administrator setup (`pill-node setup-windows-confinement`), without which each poll is refused. No trigger was run there.

## A call from elsewhere gives back only its renewed sign-in (2027-01-02)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, the one `--global-config` names among them. `config.json` there can name the server the token is sent to (`api`), a program to run in the CLI's own place (`nativeBinary`) and have it update itself (`updates`): left by such a call, any would be used at the next `vercel` on the machine itself, where nothing confines it.

The call is given a copy of `auth.json` and `credentials.json` (up to 256 KiB each) and `config.json` (up to 64 KiB) alone.

**What comes back.** Once the call is over, whatever it ended with and after a timeout too, the node reads that copy again: only a plain file of one name, within its size, held open and never through a link. Where it is another than the call was given, `auth.json` and `credentials.json` go in the profile's place for them, each only where the profile had it, with the names the CLI writes for a sign-in alone. The file is written only under the profile's lock, and only while the profile's own is still, byte for byte, what the call was given (a new `0600` file, moved into its place): a sign-in made meanwhile or another call's renewal stays, and a profile removed meanwhile is not made again. Nothing else the call wrote comes back, and no file is made that the profile did not have. One with no token or refresh token, with another DPoP key or none where there was one, or with another `userId` or none where there was one is not taken, nor is any where the profile's own has no refresh token (an access token does not renew): the CLI empties its `auth.json` once a renewal is refused, which may only mean that another call renewed it first. `config.json` never comes back: no call from elsewhere changes the team the next one works in. Why nothing was put back is in the node's log, never with a token in it, and never fails the call.

**What stays in the profile.** The node's first start that does this writes those three files of each profile anew: `auth.json` and `credentials.json` with the sign-in alone (no `api`, `updates` or `credStorage`), and of `config.json` `currentTeam`, `dpopLogin` and the CLI's two notes. Everything else in the profiles' folder is moved to `integrations/set-aside/vercel-<id>` in the node's data, and never deleted from there; folders with nothing in them are deleted. Nobody signs in again, but for a profile in which `auth.json` or `credentials.json` is too large, is not laid out as the CLI writes it, holds no token or is no plain file: that is moved with the rest. A `config.json` moved so signs nobody out. Where something in the profile can't be moved, a folder in it holds more than 65,536 names or, on Windows, a name in it is one Windows refuses, the whole profile is moved; where the profile's own folder can't be (`chflags uchg` on macOS, which is first taken off the folders it is found on), all of the tool's profiles are. The node's log says each time to sign in again. On Windows a file another program holds open is tried again for about half a second. One still held by then (a sharing or lock violation) moves nothing more: the next start tries again. Access still denied by then does not pass by itself, and moves the whole profile. It is tried again at the next start too while a sign-in copied from this machine's own Vercel CLI, cut short, may still put a profile back as it was. Removing the profile deletes its part of it too.

**Still open (trade-offs).** A caller that can have the CLI write its own tokens there could leave others for the person the profile already has, where that sign-in has a refresh token: they are checked for their form, not asked about. Calls at the same moment each have a copy: the first renewal put back stays, and the other's is dropped. A call the node itself does not see the end of (stopped with it, or killed) puts nothing back.
