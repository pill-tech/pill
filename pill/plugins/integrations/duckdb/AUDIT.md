# DuckDB: audit

`dev.pill.duckdb` · package `0.1.0` · audited 2026-12-13.

| | |
|---|---|
| Upstream | https://github.com/duckdb/duckdb |
| License | `MIT` |
| Program | `duckdb` |
| Pinned | `2.0.1` via `github_release` |
| Catalog | `development` / `databases` · tier `open_source_cli` |
| Sign-in | `none` |
| Runs | `any_node` on macos, linux, windows |

## Provenance

GitHub Releases `duckdb/duckdb` tag `v2.0.1` (`duckdb-cli-<os>-<arch>.tar.gz`); archive holds the single `duckdb` binary.

Upstream publishes no checksums file for the CLI archives; each SHA-256 was computed from the downloaded file and matched against GitHub's own release-asset digest.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `duckdb-cli-osx-arm64.tar.gz` | `7809dc1ea9215db53f76bdd539e38186c2310b6a3b5800581bf65876048556aa` | n/a | match |
| `darwin_x86_64` | `duckdb-cli-osx-amd64.tar.gz` | `f63131b6e1e69ded1a55e0b96f2f1d77658e4cf5b666346487c927820a4d53c5` | n/a | match |
| `linux_x86_64` | `duckdb-cli-linux-amd64.tar.gz` | `b676268be4d39e4e41a904442c9796c9914e645cc085c7505f048f2c992b5eca` | n/a | match |
| `linux_arm64` | `duckdb-cli-linux-arm64.tar.gz` | `84e37891fcc45c887e30220f51a4914995cd8174139e87f8efd311ac83c956a7` | n/a | match |

## Telemetry and updates

No telemetry or update check in the CLI. Network use comes from extension `INSTALL`/autoload (`extensions.duckdb.org`, listed in `permissions.network`) and from the flags below.

`no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

## Blocked subcommands

None: the shell has no subcommands, so argv-word blocking has nothing to match. `runtime.args` always passes `-no-init`, so the node user's `~/.duckdbrc` never runs (`tools/shell/shell.cpp` reads it at every start unless `-no-init` is given).

## Webhooks and listeners

No triggers, but the shell itself can listen and run programs through flags and dot-commands, which `blocked_subcommands` cannot express. `runtime.blocked_flags` now refuses the flags (`-serve`, `-ui`, `-unsigned`, `-unredacted`, each with one dash or two); the SQL and dot-command forms remain, and `safety_notes` tells agents never to use any of them:

- `-serve` runs `CALL quack_serve(create_secret_if_not_exists=true)` (`tools/shell/include/shell_state.hpp:218`). At the `duckdb-quack` commit DuckDB 2.0.1 pins (`3bc63c01f80a13d57ca02a721dd13908c1d934c1`), the default listen URI is `quack:localhost`, port 9494, plain HTTP with a token, and any non-local host is refused unless the call passes `allow_other_hostname=true` (`src/quack_start_stop.cpp:36,89-92`, `src/quack_uri.cpp:44`). So by default it binds to loopback only. It also saves the server's token as a persistent DuckDB secret.
- `-ui` runs `CALL start_ui()`, a local web UI server (`shell_state.hpp:215`).
- The same functions can be called as SQL with `-c`: `CALL quack_serve(...)`, which binds a non-loopback address when given `allow_other_hostname=true`, and `CALL start_ui()`. SQL text cannot be blocked by argv words either, so `safety_notes` names both forms.
- `.shell` and `.system` run programs through `system()` (`tools/shell/shell_metadata_command.cpp`).
- `-unsigned` allows unsigned extensions; `-unredacted` prints secrets in full.

## Profiles

Single profile. DuckDB keeps extensions and persistent secrets under `~/.duckdb`: on macOS shared with the node user, on Linux and Windows in the profile's own home.

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run: a persistent secret it left could send a later local query's credentials or data to another endpoint. So it finds no secret or extension a local run kept, and keeps none. The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/duckdb-<id>` in its data, and never deletes that, since a local run may have kept secrets there; one with nothing in it but empty folders is deleted. Create again the secrets you need, and delete the old folder. Removing the profile deletes its part of it too.

## Advisories

OSV query for `PyPI:duckdb@2.0.1` (a proxy: the Python package is built from the same source tree; OSV has no record for the CLI binary itself) on 2026-12-13: no known vulnerabilities.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `-serve` (global)
- `--serve` (global)
- `-ui` (global)
- `--ui` (global)
- `-unsigned` (global)
- `--unsigned` (global)
- `-unredacted` (global)
- `--unredacted` (global)

Residual: SQL (`-c "CALL quack_serve(...)"`, `CALL start_ui()`) and dot-commands (`.shell`, `.system`) are not flags and stay in `safety_notes` only.

## Windows (added 2026-12-27)

`windows_x86_64` is [duckdb-cli-windows-amd64.zip](https://github.com/duckdb/duckdb/releases/download/v2.0.1/duckdb-cli-windows-amd64.zip), SHA-256 `9df372514a06e9edbdca294cc43fdfbfc4e80799c8292d0964239cfcbb8718cf`, computed over the download and equal to the one its publisher gives. The program is `duckdb.exe`. It imports no Visual C++ runtime (`objdump -p`), which a clean Windows lacks. Pill installs it in its version's folder and runs it from there; `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP` and `TMP` are the profile's own folders, as `HOME` is on Linux. There is no build for Windows on Arm here.

Run on Windows 11 on 2026-12-27, as a standard user on a PC without the Visual C++ runtime: Pill installed it and it started. It answered a query (started by hand from Pill's install, with the environment Pill gives a run); no extension was downloaded.
