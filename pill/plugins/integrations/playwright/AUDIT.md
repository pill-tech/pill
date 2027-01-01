# Playwright: audit

`dev.pill.playwright` · package `0.1.0` · audited 2026-12-13.

| | |
|---|---|
| Upstream | https://github.com/microsoft/playwright |
| License | `Apache-2.0` |
| Program | `playwright` |
| Pinned | `1.66.0` via `npm` (`playwright`) |
| Catalog | `development` / `security` · tier `open_source_cli` |
| Sign-in | `none` |
| Runs | `any_node` on macos, linux |

## Provenance

npm `playwright@1.66.0` (gitHead `3c14ce782706e0a5c474a7034e5eafbd4fe0b7a4`), installed with install scripts off.

npm registry integrity `sha512-GG19jftmeefQi14e+ovv4xQP+ZSZubqV7ZMcszvP27vE9Ke2SX/RlwmToHvq+IWCTZnidHuEWgdG3j8tqgwTfg==` re-computed from the downloaded tarball and matched (tarball SHA-256 `b32ea4c01fcedb2ed06dbb1c220834880fd7429f5f34070430fd44f0d1ea4569`).

## Telemetry and updates

No telemetry and no update notifier in `playwright`/`playwright-core` (no such dependencies). Browsers are fetched only by an explicit `playwright install`, at the revisions 1.66.0 pins; Pill does not SHA-pin those browser downloads itself.

`no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

## Blocked subcommands

Servers, each of which serves browser or test-runner control (code execution) on a port:

- `run-server`, `launch-server`, `show-report`, `show-trace`, `trace snapshot`
- `mcp` (playwright-core `decorateMCPCommand`: `--port`, `--host`)
- `run-test-mcp-server` and `test-server` (`lib/program.js`)
- `cli`: the playwright-core passthrough `lib/program.js` registers through `decorateProgram`. Its `open` starts a detached browser-session daemon (`spawn(..., {detached: true})`) that outlives the run, `show` serves a dashboard on `--host`/`--port` (detached and `unref()`'d without `--port`), and `install --skills --global` writes `~/.claude/skills`.

Also `install-deps`, which runs the system package manager with sudo.

## Webhooks and listeners

No triggers. Two paths that `blocked_subcommands` cannot see are now refused by `runtime.blocked_flags`, and `safety_notes` still forbids both:

- `test --ui` (with `--ui-host` / `--ui-port`) starts a UI server.
- `install --with-deps` runs the system package manager with sudo.

## Profiles

Single profile. Browsers are cached by `computeDefaultCacheDirectory()`: the profile's XDG cache folder on Linux, but `~/Library/Caches/ms-playwright` on **macOS**, shared with the node user's own Playwright.

Since 2027-01-01 a call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run. Such a call may write where it is let write and start no program but Playwright's own, so it never could start a browser kept in the profile (`EACCES`), only replace one that a later run on the machine itself starts with nothing confining it: checked on 2027-01-01 with the pinned version, where a program put in place of the cached headless shell ran at the next `screenshot`. What works from elsewhere (`--version`, `install --list`, `install --dry-run`) needs nothing of the profile's. The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/playwright-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted: on Linux and Windows, run `playwright install` once more on the machine itself for the browsers its runs need. Removing the profile deletes its part of it too.

## Advisories

OSV query for `npm:playwright@1.66.0` on 2026-12-13: no known vulnerabilities.

## Notes

- Package has no preinstall/install/postinstall script, so `allow_scripts` stays off with no loss.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--ui` under `test`
- `--ui-host` under `test`
- `--ui-port` under `test`
- `--with-deps` under `install`

## No Read-only level (2026-12-27)

`runtime.capability_tiers` is Standard alone; Read-only is gone. Before this, a profile kept at Read-only ran tests, screenshots and browser installs. Every command the pinned 1.66.0 registers was looked at (`lib/program.js`, `playwright-core/lib/coreBundle.js`), and no list of them makes a useful level that only reads:

- **`test` runs the project's code, `--list` too.** `test --list` ran a `playwright.config.js` that wrote a file. `clear-cache` and `init-agents` load the config as well, and so does `merge-reports` with `-c`.
- **`open`, `codegen`, `cr`, `ff`, `wk`, `screenshot` and `pdf`** start a browser on any address, and the last two write a file.
- **`install`, `uninstall`, `clear-cache`, `init-agents` and `init-skills`** change browsers, caches or the project's files. `install --dry-run` and `install --list` only print, but a list goes by the subcommand, and `install` alone installs.
- **`trace`** reads a trace only after `trace open` has unpacked it into the working folder, over the one before. What it then prints can hold a test's sign-in: request headers and cookies.
- **What is left is too little to call a level**: `--version` and `help`. 1.66.0 has no `print-api-json`.

`trace snapshot` is blocked at every level now. With `--serve` it serves a page on localhost until it is stopped, and without it it starts the same server and a browser, and runs any command of the blocked `cli` on it.

A profile kept at Read-only from before is refused every call until its owner raises it: **Raise to Standard** on the profile's page. A project granted Read-only needs its access set to Standard.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned 1.66.0: `playwright test` with no config uses the working folder as its root and test folder, so it finds no tests; `-c, --config <file>` takes a config file or test folder. The quick example passes `-c` by absolute path.

## Windows (2027-01-01)

Checked on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path (`docs/plugins/integration.md`, `npm` on Windows). `playwright --version` ran on the machine itself and held in an AppContainer. `playwright install chromium-headless-shell` and then `playwright screenshot https://example.com` worked when run by hand with its home folders moved as a run's are: the browser goes in `%LOCALAPPDATA%`, which a run has in its profile's own folder. `--channel=msedge` does not find the system's Edge: Playwright looks under `%ProgramFiles(x86)%`, which a run is not given.
