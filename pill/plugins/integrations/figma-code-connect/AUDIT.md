# Figma Code Connect — integration audit

Audit record for the built-in `dev.pill.figma-code-connect` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-13.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/figma/code-connect |
| License (SPDX) | `MIT` |
| Program | `figma` |
| Pinned version | `2.2.0` (upstream release 2026-12-09) |
| Why this version | Latest Code Connect release (`v2.2.0`). npm takes only an exact `MAJOR.MINOR.PATCH` pin, which this is. |

## Provenance and checksums

Strategy `npm`: Pill installs exactly `@figma/code-connect@2.2.0` with install scripts off (`allow_scripts` is not set).

|  |  |
|---|---|
| npm artifact | `code-connect-2.2.0.tgz` |
| SHA-256 (recomputed) | `72e804a2a1218e870aea4aa7212465e98c600b6307cf67caaa62b793de79f450` |
| npm integrity (registry) | `sha512-RDV9LgWm551GNoz6k6+Vd1YOxgmCFRPKOcVrNWglJ64EtrYDYrRQpKAW6IJ3mLYdMja07rE1ywLIANh7w8ZVhg==` |

- The npm artifact was fetched in two separate clean cloud sandboxes and its SHA-256 computed there. npm's own integrity check (`dist.integrity`, SHA-512) applies at install; Pill keeps no sum of its own for npm.

## Runtime

- argv: `figma connect --skip-update-check --api-url=https://api.figma.com/v1 <caller arguments>` — no shell, `execution_locality: any_node`, `os_support`: macos, linux, windows.
- Fixed `runtime.args`: `connect --skip-update-check --api-url=https://api.figma.com/v1`. `connect` is the CLI's only command, and both options belong to `connect`, so they follow it. `--skip-update-check` turns off the update check, which otherwise calls `api.github.com/repos/figma/code-connect/releases/latest` on every run. `--api-url=https://api.figma.com/v1` pins the API host: without it, a repository's `figma.config.json` can set `apiUrl` and Code Connect sends `X-Figma-Token` to that host, even under `--dry-run` and over plain http (found live during review). With it pinned, the same run went to `api.figma.com` and the repository's host got nothing. Callers pass the rest (`publish --dry-run`, `parse`, …). Because `runtime.args` start with `connect`, any future block has to be written `["connect", "<sub>"]`.
- `env_overrides`: none needed (see Telemetry); Pill's baseline still applies.
- `blocked_subcommands`: `["connect", "migrate"]` and `["connect", "unpublish"]`. Both can run the project's own parser with the token in its environment (see Project parsers and the token). The CLI's top-level `figma update` cannot be reached: callers' words follow `connect`, and `connect update` is an unknown command. The update check only prints a notice, and it is off.

## Telemetry, self-updates and listeners

- No analytics in the package (searched for telemetry, analytics, Segment, PostHog, Mixpanel, Amplitude and update-notifier). It honours `DO_NOT_TRACK`, which Pill's baseline sets.
- The only update check (`dist/common/updates.js`) is off through `--skip-update-check` in `runtime.args`.
- Install scripts: the package has no `preinstall`/`install`/`postinstall` hook, and Pill installs with scripts off anyway.
- **What still reaches the API host:** a caller's own later `-a/--api-url` overrides the pinned one, and `-t/--token` would put a token in argv. Both are named in `safety_notes` and refused from a caller by `runtime.blocked_flags` (`-a`, `--api-url`, `-t`, `--token`); the pinned `--api-url=https://api.figma.com/v1` in `runtime.args` is the manifest's own and still runs.
- Scope: the exact npm tarball was unpacked in the sandbox and searched for analytics clients, update checks and the environment variables it reads.
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent. Listener subcommands are blocked where the tool has them (see Runtime).

## Network, sign-in and profiles

- `permissions.network`: `api.figma.com`. Calls the Figma REST API only.
- `auth.flow: api_key_guided`. The token reaches the CLI only as `FIGMA_ACCESS_TOKEN`, which the CLI reads natively; the `--token` flag is never used, so the secret is never in argv. **Setup checks the token with Figma itself, not with the CLI.** Code Connect has no read-only identity call, and `test_args` (`publish --dry-run`) exits 0 in an empty folder even with a bogus token (checked live). So the hub's site check (`SITE_CHECKS`, `crates/hub/src/integrations/planning.rs`) takes its place and sends the token to `GET https://api.figma.com/v1/me`. A dead token fails there. A live one passes, also where Figma answers 403 for a scope `/v1/me` wants and Pill never asks for, so a missing scope shows only on first use; the sheet lists the scopes for each level.
- Profiles: `xdg_env`, `multi_profile: true`. Several Figma accounts can be kept apart; each profile has its own token and XDG folders.

## `./.env` and the working folder (2026-12-18)

Audited in clean cloud sandboxes on the exact `2.2.0` install (`npm install --ignore-scripts`, Node 24.22.1, dotenv 16.6.1).

- **Code Connect loads `./.env` from its working folder.** `dist/cli.js` line 39 and `dist/client/figma_client.js` line 6 call `require('dotenv').config()`. Every run, local, owner-step or proxied, starts in a fresh, empty `0700` working folder of its own at `<data>/integrations/runs/<id>`, removed when the run ends and never the profile's `home` (`crates/node/src/integrations.rs` `prepare()`), so there is no `./.env` in it to load.
- **No argument channel.** Nothing in the install loads `dotenv/config` or `dotenv/lib/cli-options`, and `config()` takes no options, so dotenv never reads `process.argv`: a `dotenv_config_path=<file>` word changed nothing (checked). `runtime.blocked_arg_prefixes` is not needed here.
- **What a planted `./.env` reaches.** dotenv never overrides a variable already set, so it cannot replace `FIGMA_ACCESS_TOKEN` (checked), the pinned `--api-url` or the baseline. It sets what Pill leaves unset:
  - `NODE_TLS_REJECT_UNAUTHORIZED=0`. Node reads it on each TLS connection, so it took effect (Node printed its insecure-TLS warning) and turned off certificate checks on the `api.figma.com` calls that carry `X-Figma-Token`.
  - `INIT_CWD`. `create` writes its file to `--outDir`, else `INIT_CWD`, else the working folder (`dist/connect/create_template.js` line 66, `dist/connect/create.js` line 63, `dist/connect/create_common.js` line 16), so a planted value sends that write elsewhere.
  - `FILE_URL` (only the Figma link it prints, `connect/helpers.js` line 124) and the test switches `CODE_CONNECT_MOCK_CREATE_API_RESPONSE` and `CODE_CONNECT_TEST_ALLOW_PARSERS`.
  - Not the proxy: `dist/common/fetch.js` reads `HTTPS_PROXY`/`HTTP_PROXY` (and lower case) once, when the module loads, which is before `cli.js` calls `config()`. A proxy in the real environment was used (`CONNECT api.figma.com:443`); the same proxy in `./.env` got no connection (checked).
- **Who could plant it.** The CLI's own writes give the caller a path in the working folder (`parse --outFile <file>`, `create --outFile`/`--outDir`). `parse --outFile` writes JSON, whose lines never start with a bare `NAME=`, and the run's folder is removed when it ends, so no later run starts in it. Since 2027-01-01 a proxied run can't write in its profile's folder either (see the end).
- **Closed: a fresh working folder, and `profiles.seed_files` as defense in depth.** No run's working folder is one an earlier run wrote in. Should a later change ever point a run's working folder back at the profile's `home`, `home/.env` holds only a comment and has `overwrite: true`, so the node rewrites it before every run (`seed_profile`, all platforms) and a file an earlier run wrote there is blanked first. With `./.env` holding only that comment (checked when the profile's `home` was the working folder), the same checks set nothing (`NODE_TLS_REJECT_UNAUTHORIZED`, the proxy and the marker all unset). Tested in `crates/plugin/tests/integration_manifest.rs` (`figma_code_connect_blanks_its_dotenv_before_every_run`).
- **What stays.** `--dir` points Code Connect at a repository, but dotenv reads only the working folder, so a repository's own `.env` is never loaded. A repository's `figma.config.json` is the subject of the pinned `--api-url` (see Runtime). Pill sets neither `NODE_TLS_REJECT_UNAUTHORIZED` nor `INIT_CWD`, and the seed keeps both unset.

## Project parsers and the token (2026-12-18)

Audited in clean cloud sandboxes on the exact `2.2.0` install (tarball SHA-256 above, rechecked; `npm install --ignore-scripts`, Node 24.22.1, git 2.43.0, commander 11.1.0). Each probe ran the way a local Pill run does: an empty working folder and `HOME`, a dummy `FIGMA_ACCESS_TOKEN`, the pinned `connect --skip-update-check --api-url=https://api.figma.com/v1`, then the subcommand, stdin closed.

- **What runs.** A project's `figma.config.json` names a parser. `dist/connect/parser_executables.js` runs `custom` as `parserCommand` through a shell (lines 46-53, `shell: true`), `compose` as the project's own `gradlew` (lines 27-45) and `swift` as `swift run` on the project's package (lines 18-26). It spawns with `cross-spawn` and no `env` (line 89), so the parser inherits the run's environment, `FIGMA_ACCESS_TOKEN` included.
- **Who reaches it.** `callParser` is called from one place, `getCodeConnectObjects` (`dist/commands/connect.js` line 292). `parse`, `publish` and `preview` call it with `parserMode: 'forbid'` and refuse a parser project before it runs (lines 245-262). Two callers skip that check:
  - `migrate` (`parserMode: 'migration'`, line 640)
  - `unpublish` without `--node` (`parserMode: 'exempt'`, line 554). With `--node` it never calls the parser, though it still reads the config, globs `include` and runs `git config --get remote.origin.url` (`getProjectInfo`, line 546) first.
- **Probe results.**
  - `custom` (a `parserCommand` that writes the token to a file): `migrate --dir`, `migrate --config … --dir` and `unpublish --dir` wrote the token. `parse --dir`, `parse -c … -r`, `publish --dry-run`, `preview`, `unpublish --node … --label` and `create <url>` did not.
  - `compose` (a project `gradlew` that does the same): the same split.
  - `swift` stopped earlier: the sandbox had no Swift project. Reading the code, it takes the same path.
- **`create`.** `handleCreate` reads the config (`getProjectInfo`) and goes straight to `createCodeConnectFromUrl`. It never calls `getCodeConnectObjects`, so the parser's `CREATE` mode is never used in `2.2.0`. Checked live past the API with the package's own mock switch (`CODE_CONNECT_MOCK_CREATE_API_RESPONSE`): no parser ran.
- **Other child processes.**
  - `connect/project.js` runs `git config --get remote.origin.url`, `git rev-parse --show-toplevel`, `git symbolic-ref` and `git branch -r` in the project. A repository whose `.git/config` set `core.fsmonitor`, `core.pager`, `core.sshCommand` and an alias to a script that writes the token ran none of them under `parse`, `publish`, `preview`, `create`, `unpublish --node` or `migrate`.
  - `parser_scripts/get_file_if_exists.js` runs `find` through a shell with a fixed name (`gradlew`, `Package.swift`, `*.xcodeproj`). It is reached only on the parser path.
  - `--no-skip-update-check` is an unknown option, so a caller cannot turn the update check back on.
- **Options that take several values.** `connect` has `-f/--file <file...>` (`dist/commands/connect.js` line 77), and its `preAction` hook copies the parent's options into the subcommand (lines 95-96). Commander 11.1.0 gives a variadic option every following word up to the next option, so in `-f F F --dir <repo> migrate` the second `F` is a file and `migrate` still runs as the subcommand, with the parent's `--dir`. The same held for `--file F F -r <repo> migrate`, `-f F F -v migrate --dir <repo>` and both forms with `unpublish`: each wrote the token when run directly. `--file=F` takes only `F`, so in `--file=F F2 --dir <repo> migrate` commander reads `F2` as the subcommand, stops with `unknown command` and runs no parser (checked).
- **Closed: both are blocked.** `runtime.blocked_subcommands` holds `["connect", "migrate"]` and `["connect", "unpublish"]`. The runner (`check_blocked_subcommands`), the hub (`blocked_prefix_in`, when it plans a run) and the node (`pill_proto` `blocked_prefix`) all match `runtime.args` followed by the caller's words with one shared matcher, so each entry starts with `connect`. That matcher lets any flag word, `--flag=value` included, hold any number of the words after it, so a blocked word that follows a flag is still found. The caller's bare `migrate` or `unpublish` is refused on all three: in any case, behind leading flags, behind `-f`/`--file` holding several values (`""` and `-` among them), after `--`, and with `--dir`/`-r`/`--config`/`-c`. The catalog-wide `no_blocked_subcommand_hides_behind_a_flag_taking_many_values` tries the caller's words of each entry (`migrate`, `unpublish`: `connect` comes from `runtime.args`) behind every lead it holds. `-f` and `--file` still run with `parse`, `publish` and `preview`: after the subcommand, or before it as `--file=<f>` or with another of `connect`'s own options (`-v`, `-r`/`--dir`, `-c`, `--dry-run`, …) after the values. `-f<f>` runs too unless `<f>` holds `a` or `t`: Pill reads a single-dash word's letters as short flags, so `-fsrc/Button.figma.tsx` is refused as `-a` (see Blocked flags). Commander gives `-f` every following word up to the next option (`lib/command.js` lines 1454-1456), so `-f A B parse` prints help and exits 1. `--file=A` takes only `A`, so `--file=A B preview` stops at `unknown command 'B'`. Neither runs, and neither is refused (`crates/plugin/tests/builtin_blocked_flags.rs`, `figma_blocks_the_subcommands_that_run_a_projects_parser`). `scripts/audit-integrations.mjs` requires both entries.
- **What this costs.** Agents cannot unpublish through Pill, even with `--node`: the matcher sees subcommands, not whether a flag is present, and `unpublish --node` cannot be told apart from the parser-running form. The member runs `unpublish` and `migrate` outside Pill. `safety_notes` say so.
- **Reach before the block.** Local only. A caller on the hosting machine could point `--dir`/`-r` or `--config`/`-c` at a folder it wrote. A run from another machine or a sandbox starts in an empty folder and cannot name a path outside it (`escapes()`, `crates/proto/src/integrations_exec.rs`, applied by the hub), so it had no project to load.

## Validation

Run in a sandbox on a `git archive` of the commit that carries this file:
- JSON Schema (python-jsonschema 4.23.0, Draft 2020-12): 0 errors against the branch schema and against the schema at `288b34b56`.
- `IntegrationManifest::from_json` + `check(None, allow_built_in = true)` (`pill-plugin` crate): pass.
- Runner `check_blocked_subcommands`, the hub's `blocked_prefix_in` (with and without a profile flag) and the node's `blocked_prefix`: `connect migrate` and `connect unpublish` are refused, also behind `-f`/`--file` holding several values; `test_args`, every `quick_examples` call, `parse`, `publish` and `preview` (with `-f`/`--file` too) run.

## Known gaps and follow-ups

- Token validation at setup: closed by the hub's `GET /v1/me` check (see Network, sign-in and profiles). It does not prove the token's scopes.
- `-a/--api-url` and `-t/--token` as caller flags: closed by `runtime.blocked_flags` (see Blocked flags).
- `./.env` in the working folder: closed by the fresh per-run working folder, with the `home/.env` seed as defense in depth (see `./.env` and the working folder).
- Project parsers running with the token (`custom` `parserCommand`, `compose` gradlew, `swift run`): closed by blocking `connect migrate` and `connect unpublish` (see Project parsers and the token). What stays:
  - `parse`, `publish` and `preview` still load a project's `figma.config.json`; Code Connect itself refuses a parser there.
  - The test-only exemption (`NODE_ENV=test` with `CODE_CONNECT_TEST_ALLOW_PARSERS=1`) is read from the environment. Pill sets neither, and the `home/.env` seed keeps `./.env` from setting them.
  - A future Code Connect version that lets another command call the parser needs this audit again before its pin moves.
  - `unpublish --node` is lost with the block (see above).
- Transitive dependencies float: the npm install resolves Code Connect's dependency tree (over 100 packages) at install time; only the top package is pinned.

## Sign-in sheet (2026-12-14)

The key keeps its keystore name, variable and page. It gains the sheet's own words from Pill's sign-in catalog where it has them: the vendor's name for the key, the step title and where to look on the page (`create_label`, `create_note`), and the vendor's own permission names per level (`permissions`).

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `-a` (global)
- `--api-url` (global)
- `-t` (global)
- `--token` (global)

`runtime.args` keeps `--api-url=https://api.figma.com/v1`: pinned words are never refused, so `publish --dry-run` (the `test_args`) runs.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned 2.2.0: `figma connect parse`, `publish` and `create` take `-r/--dir <dir>` (the repository), `-c/--config <path>` and `-o/--outFile`/`--outDir`, so the quick examples pass `--dir` (and `--outDir` for `create`) by absolute path.

## A call from elsewhere keeps nothing in the profile (2027-01-01)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, `home` among them on every system. The `home/.env` seed is written in those, and never in the profile's. Node looks for a module it can't find elsewhere in `$HOME/.node_modules`, so a package left there by such a call could be loaded by the next run on the machine itself, where nothing confines it. On macOS `HOME` is the owner's real home, which such a call can't write.

The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/figma-code-connect-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted. Nobody signs in again: the token is in the node's secrets, not in the profile's folder. Removing the profile deletes its part of it too.
