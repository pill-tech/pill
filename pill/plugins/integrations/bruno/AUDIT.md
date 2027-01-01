# Bruno: audit

`dev.pill.bruno` · package `0.1.0` · audited 2026-12-13.

| | |
|---|---|
| Upstream | https://github.com/usebruno/bruno |
| License | `MIT` |
| Program | `bru` |
| Pinned | `4.4.0` via `npm` (`@usebruno/cli`) |
| Catalog | `development` / `security` · tier `open_source_cli` |
| Sign-in | `none` |
| Runs | `any_node` on macos, linux |

## Provenance

npm `@usebruno/cli@4.4.0` (gitHead `27b478ac2b827ba42eef8ebf4441e2abc9c9474a`), binary `bru`, install scripts off.

npm registry integrity `sha512-nXxUiVM4Cn0rKq1fRWrbDPSeWMFpD37ybEJwXc5wjyE9voFX8VxIy0eP1W3FDeunmvTBwSZrIAl3tLa4R+U50g==` re-computed from the downloaded tarball and matched (tarball SHA-256 `1ea90e2a2a3843a58f2f02dd1a6172d8e605959af5829509e9ad3f76aff1abc3`).

## Telemetry and updates

No telemetry, analytics or update-notifier dependency in the CLI package.

`no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

## Blocked subcommands

None needed: the CLI only runs collections.

## Webhooks and listeners

None. The manifest declares no triggers, and no subcommand it allows opens an inbound listener or tunnel. Collection scripts run in the default `safe` sandbox (QuickJS); `--sandbox=developer` (Node and file-system access) is refused by `runtime.blocked_flags` (any `--sandbox`, and `--no-sandbox`, which yargs reads as `sandbox=false` and so the developer runtime), and `safety_notes` names it. Dotted forms (`--sandbox.x=1`, `--sandbox.developer`, `--no-sandbox.x`, even `--sandbox.x=safe`), which would reach the developer runtime, are refused by `runtime.block_dotted_flags`: see "Blocked flags" below.

## Profiles

Single profile. Collections and environments live in the project folder.

## Advisories

OSV query for `npm:@usebruno/cli@4.4.0` on 2026-12-13: no known vulnerabilities.

## Notes

- No install scripts.
- Transitive dependencies float within their declared ranges; the installer does not yet enforce a lockfile (a planned follow-up).

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name; yargs dot-notation (`--name.x`, `-n.x`) is refused whole by `runtime.block_dotted_flags` (below). `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--sandbox` (global)
- `--no-sandbox` (global)

Verified against @usebruno/cli 4.4.0 (`src/commands/run.js`): the runtime is `sandbox === 'safe' ? 'quickjs' : 'nodevm'`, and yargs reads `--no-sandbox` as `sandbox=false`, which picks the developer runtime (a test wrote a file through it). So `--no-sandbox` is blocked with `--sandbox`. `--noSandbox`, `--NoSandbox` and `--no-Sandbox` need no entry: bruno's yargs strict mode rejects them as unknown arguments (exit 1), so the run never starts.

Dotted flags: yargs dot-notation is on by default (@usebruno/cli 4.4.0 parses with yargs 17.7), so `--sandbox.x=1`, `--sandbox.developer`, `--no-sandbox.x` and even `--sandbox.x=safe` turn `sandbox` into an object or array, which is not `'safe'`, and testing ran the developer runtime (`nodevm`, `require('fs')` worked) through each. The exact-name `blocked_flags` match cannot name an unbounded dotted suffix. Closed by `runtime.block_dotted_flags: true`: the runner, the hub and the node refuse every caller word that is a dotted flag before anything starts, any `--` or `-` word whose name before `=` holds a `.`, also after `--`. The single-dash rule holds under either yargs `short-option-groups` setting: with the default (on), `-s.x=1` nests through yargs-parser's own single-dash branch (verified on yargs-parser 18, 20 and 21 and yargs 17 in a clean cloud sandbox); with it off, `-sandbox.x=1` is a dotted long flag (verified on yargs-parser 21.1.1). A value after `=` (`--env=prod.env`), a plain word (`req.bru`) and a negative number (`-1.5`) still run; a cluster with an attached dotted value (`-ab.c`) is refused, so such a value goes in its own word; pinned `runtime.args` and the host's setup steps are never refused, and the error never repeats the word (`crates/plugin/tests/block_dotted_flags.rs`). `safety_notes` still tells agents never to pass these flags in any form.

## Working folder (`runtime.run_folder`: `thread`)

`bru run` works only at a collection's root, has no flag that names one, and a run started in an empty folder, so every call ended with exit 4 (`You can run only at the root of a collection`). It now starts in the thread's folder, or in the one inside it the call names (`folder`), on the thread's own machine. From elsewhere it starts in an empty folder as before: no collection is there.

Traced on 2026-12-26 at a collection's root, 4.4.0: it read `bruno.json` and the `.bru` files, and looked for `opencollection.yml`, `collection.bru` and `.env`. Those are the collection it is asked to run: its scripts stay in the default safe sandbox (`--sandbox` is refused), and its requests go where the collection says, as before.

## Windows (2027-01-01)

Checked on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path (`docs/plugins/integration.md`, `npm` on Windows). `bru --version` ran on the machine itself and held in an AppContainer. No collection was run there.
