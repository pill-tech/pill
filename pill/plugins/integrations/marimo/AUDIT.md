# marimo — integration audit

Audit record for the built-in `dev.pill.marimo` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-13.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/marimo-team/marimo |
| License (SPDX) | `Apache-2.0` |
| Program | `marimo` |
| Pinned version | `0.26.1` (upstream release 2026-12-03) |
| Why this version | Latest marimo release (`0.26.1`). |

## Provenance and checksums

Strategy `uv`: Pill installs exactly `marimo==0.26.1`.

|  |  |
|---|---|
| PyPI artifact | `marimo-0.26.1-py3-none-any.whl` |
| SHA-256 (recomputed) | `e68bd51badf06929d5810bfdde9847df27a2903e90943e666a4c2f8afc58d02f` |

- The PyPI artifact was fetched in two separate clean cloud sandboxes and its SHA-256 computed there. uv resolves the exact `==` pin; PyPI's per-file hashes apply at install.

## Runtime

- argv: `marimo <caller arguments>` — no shell, `execution_locality: any_node`, `os_support`: macos, linux, windows.
- `env_overrides` (on top of Pill's baseline `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`):
  - `MARIMO_SKIP_UPDATE_CHECK=true`: marimo's own switch for its PyPI version check (`marimo/_config/provenance.py` maps it to `server.skip_update_check`). The check (`_cli/upgrade.py`, `pypi.org/pypi/marimo/json`) only runs inside the editor server, which is blocked anyway.
- `blocked_subcommands`:
  - `edit`: starts the notebook editor: a web server on a local port.
  - `run`: serves a notebook as a web app: a web server.
  - `new`: creates a notebook and opens it in the editor server.
  - `tutorial`: opens a tutorial in the editor server.
  - `pair`: `pair` reaches live notebooks on the node with private credentials it finds itself: `pair execute --notebook <ID> --code …` runs Python inside a notebook the member or another thread has open, and `pair connect` starts a forwarder.
  - `development`: `development preview` starts a uvicorn web server.

## Telemetry, self-updates and listeners

- No analytics: no Segment, PostHog or Mixpanel client in the wheel (the word `segment` only appears in unrelated code). OpenTelemetry is used only for the server's own optional tracing, which is off (`OTEL_SDK_DISABLED=1` from Pill's baseline) and server-only.
- `check`, `convert`, `export`, `env`, `cache`, `config` and `recover` run one-shot with no server, with two exceptions named in `safety_notes` and refused by `runtime.blocked_flags`: `export … --sandbox` runs `uv run --isolated --with-requirements`, installing unpinned packages at run time, and `--watch` keeps running until it is killed.
- Scope: the exact wheel was unpacked in the sandbox and searched for analytics clients, update checks and the environment variables it reads.
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent. Listener subcommands are blocked where the tool has them (see Runtime).

## Network, sign-in and profiles

- `permissions.network`: none. None needed for `check`, `convert` and `export`. A notebook's own code may reach the network when exported, as it would on its own.
- `auth.flow: none`. Nothing to sign in to.
- Profiles: `xdg_env`, `multi_profile: false`. One profile. marimo reads `marimo.toml` from the profile's XDG config folder, **but also reads a host `~/.marimo.toml`** (verified during the audit), so the member's own marimo settings can reach calls. The profile's folder is for this machine's own runs: a call from another machine or a sandbox gets empty folders of its own in place of it, gone with the run.

## Validation

Run in a clean cloud sandbox on a `git archive` of the commit that carries this file:
- JSON Schema (python-jsonschema 4.23.0, Draft 2020-12): 0 errors against the branch schema and against the revised schema at `288b34b56`.
- `IntegrationManifest::from_json` + `check(None, allow_built_in = true)` (`pill-plugin` crate): pass.
- Runner `check_blocked_subcommands`: each of the 6 blocked entries refuses a matching call (also after a flag), and a normal call runs.

## Known gaps and follow-ups

- Host `~/.marimo.toml`: see profiles. The hub should run marimo with a profile-local config path once marimo offers one, or the AUDIT stays as it is.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--sandbox` (global)
- `--watch` (global)
- `--fix`, `--unsafe-fixes` under `check` (Read-only alone; see Read-only)

Verified against marimo 0.26.1 (`pip install marimo==0.26.1`, `--help` of `export html|html-wasm|script|md|ipynb|session|thumbnail`, `check`, `convert`): neither `--sandbox` nor `--watch` has a short alias anywhere, so none is blocked. `--no-sandbox` / `--no-watch` are other flags and still run.

## Read-only (2026-12-27)

Before this, a profile kept at Read-only ran anything not blocked: there is no sign-in here for a vendor to hold to reading. A Read-only grant on a Standard profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand.

5 commands: `check`, `recover`, `cache dir`, `cache size`, `config describe`.

Read in the 0.26.1 wheel (SHA-256 checked) and run on 2026-12-27 on Linux under `strace`, with notebooks that write a file when run. None of the five ran a notebook's code, started another program or changed a notebook. `check` parses files; it does not import them. marimo's own state is still written, in the profile's folders: its log, and its settings file with the defaults the first time.

Blocked at Read-only:

- `--fix` and `--unsafe-fixes` under `check`. `check --fix` rewrote the notebook. `--unsafe-fixes` alone changed nothing, and widens what `--fix` does. Shorter spellings (`--fi`) are errors to the program.

Left out:

- **`convert`.** It prints to the terminal unless given `-o`, and does not run the notebook, but it also fetches any address it is given and prints what it finds, which could be a page only this machine can reach.
- **`export`.** `html`, `ipynb` with outputs, `session` and `thumbnail` run the notebook, and all of them can write a file.
- **`env`.** It starts the Chrome, Node and uv it finds on the machine to ask their versions.
- **`config show`.** It prints the member's own settings, `~/.marimo.toml` included. The API key put there as a test came out hidden; the other settings do not.
- **`cache clean` and `cache prune`** delete. **`shell-completion`** only says how to turn completion on.

Still open: `check` and `recover` read files wherever the machine's user can, and print the lines they complain about. A notebook whose header lists its packages, with the WebAssembly checks turned on, makes `check` go to the network: it asks `pypi.org` about each by name.
