# Excalidraw — integration audit

Audit record for the built-in `dev.pill.excalidraw` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-13.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/excalidraw/cli |
| License (SPDX) | `MIT` |
| Program | `excalidraw` |
| Pinned version | `1.3.0` (upstream release 2026-12-04) |
| Why this version | Latest release of Excalidraw's official CLI (`excalidraw/cli`, `@excalidraw/cli`). It is the actively maintained open-source CLI and export tool. Older community CLIs (`@tommywalkie/excalidraw-cli`, last released 2022; `excalidraw-to-svg`, 2024) are unmaintained. |

## Provenance and checksums

Strategy `npm`: Pill installs exactly `@excalidraw/cli@1.3.0` with install scripts off (`allow_scripts` is not set).

|  |  |
|---|---|
| npm artifact | `cli-1.3.0.tgz` |
| SHA-256 (recomputed) | `c6f2f7868e3e86863efbc16ece5707d11675348dce47de91d7c303dccf7e6f5a` |
| npm integrity (registry) | `sha512-/t/Ls1S8Ci98HnvE6gbcxvPrGYajwZocS+87QodiS83pJsEOUh6BE/voOEM1vCJiGAv6JvC0en6T+7ivELxOkA==` |

- The npm artifact was fetched in two separate clean cloud sandboxes and its SHA-256 computed there. npm's own integrity check (`dist.integrity`, SHA-512) applies at install; Pill keeps no sum of its own for npm.

## Runtime

- argv: `excalidraw <caller arguments>` — no shell, `execution_locality: any_node`, `os_support`: macos, linux, windows.
- `env_overrides` (on top of Pill's baseline `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`):
  - `EXCALIDRAW_NO_UPDATE_NOTIFIER=1`: the CLI's own update-notifier switch (read in `dist/main.js` beside `CI` and `NO_UPDATE_NOTIFIER`). The notifier calls `registry.npmjs.org`.
- `blocked_subcommands`:
  - `update`: self-update (`npm install -g @excalidraw/cli@latest`): a new version is a reviewed manifest change.
  - `login`: browser login runs an OAuth callback listener on 127.0.0.1, and `login --api-key <key>` would put a secret in argv. This built-in is the free, no-account renderer (`auth.flow: none`).
  - `logout`: Excalidraw+ account command; this built-in has no Excalidraw+ sign-in.
  - `whoami`: Excalidraw+ account command, as `logout`.
  - `mcp`: `excalidraw mcp` relays to the Excalidraw+ hosted MCP and needs a login. It is outside this CLI integration's audited scope.
  - `scenes`: Excalidraw+ workspace scenes, including share and delete. Out of scope, and with `login` blocked it only works with `--api-key` in argv.
  - `collections`: Excalidraw+ workspace collections; out of scope, as `scenes`.
  - `workspace`: Excalidraw+ workspace administration; out of scope, as `scenes`.
  - `logs`: Excalidraw+ workspace audit logs; out of scope, as `scenes`.

## Telemetry, self-updates and listeners

- No analytics in the package. Its one dependency is `playwright-core` 1.63.0, used to drive the Chrome or Chromium already on the node; no browser is downloaded at install, and Pill installs with scripts off.
- The update notifier is off twice over (`EXCALIDRAW_NO_UPDATE_NOTIFIER=1` and Pill's `NO_UPDATE_NOTIFIER=1`), and it also only runs on a TTY. `update` is blocked.
- Scope: the exact npm tarball was unpacked in the sandbox and searched for analytics clients, update checks and the environment variables it reads.
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent. Listener subcommands are blocked where the tool has them (see Runtime).

## Network, sign-in and profiles

- `permissions.network`: `excalidraw.nyc3.cdn.digitaloceanspaces.com`, `cdn.jsdelivr.net`, `registry.npmmirror.com`. Rendering fetches Excalidraw's fonts from the first host that answers: Excalidraw's own CDN, then npmmirror, then jsDelivr (hosts read from `dist/main.js`). `api.excalidraw.com` is not granted, since Excalidraw+ commands are out of scope. A caller's `--fonts-url` would load fonts from another host, and `--api-url` would point Excalidraw+ calls elsewhere; both are named in `safety_notes` and refused by `runtime.blocked_flags`, with `--api-key` and `--browser-path` (which launches any binary).
- `auth.flow: none`. Nothing to sign in to: `render`, `mermaid`, `diagram` and `check` work without an account.
- Profiles: `xdg_env`, `multi_profile: false`. One profile; on the machine's own runs the CLI's cache sits in the profile's XDG cache folder. Since 2027-01-01 a call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, so each starts with an empty cache and keeps none. The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/excalidraw-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted. Removing the profile deletes its part of it too.

## Validation

Run in a sandbox on a `git archive` of the commit that carries this file:
- JSON Schema (python-jsonschema 4.23.0, Draft 2020-12): 0 errors against the manifest schema, including its revision at `288b34b56`.
- `IntegrationManifest::from_json` + `check(None, allow_built_in = true)` (`pill-plugin` crate): pass.
- Runner `check_blocked_subcommands`: each of the 9 blocked entries refuses a matching call (also after a flag), and a normal call runs.

## Known gaps and follow-ups

- Needs Node.js 22 or newer and a Chrome or Chromium on the node (`EXCALIDRAW_BROWSER_PATH` is not set by Pill). The setup check should say so.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--api-url` (global)
- `--fonts-url` (global)
- `--api-key` (global)
- `--browser-path` (global)

`--browser-path <path>` (`dist/main.js`, 1.3.0) launches whatever binary it names as Chrome or Firefox, so it is blocked. `EXCALIDRAW_BROWSER_PATH` set on the node does not reach the program either: the runner builds the environment from scratch (only `PASSTHROUGH_ENV`, `runner.rs`), so rendering uses the Chrome or Chromium the CLI finds by itself.
