# Quarto — integration audit

Audit record for the built-in `dev.pill.quarto` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-13; levels reworked 2026-12-21 (see "Levels"); pin moved to 1.11.10 on 2026-12-30.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/quarto-dev/quarto-cli |
| License (SPDX) | `MIT` — Quarto itself is MIT. The archive bundles pandoc (GPL-2.0-or-later), Typst (Apache-2.0), Deno, esbuild and dart-sass, each under its own license. |
| Program | `quarto` |
| Pinned version | `1.11.10` (upstream release 2026-12-21) |
| Why this version | Latest Quarto release (`v1.11.10`), and the one that fixes `GHSA-xj45-cc2m-2xpx` (see "Advisories"). |

## Provenance and checksums

Strategy `github_release`: Pill downloads the platform's file over HTTPS and refuses it unless its SHA-256 matches.

| Platform | Artifact | SHA-256 |
|---|---|---|
| darwin_arm64 | [quarto-1.11.10-macos.tar.gz](https://github.com/quarto-dev/quarto-cli/releases/download/v1.11.10/quarto-1.11.10-macos.tar.gz) | `aa374b5a9ca579698932daa00e330bf53917f8043bf963685ce126b7d51fa86f` |
| darwin_x86_64 | [quarto-1.11.10-macos.tar.gz](https://github.com/quarto-dev/quarto-cli/releases/download/v1.11.10/quarto-1.11.10-macos.tar.gz) | `aa374b5a9ca579698932daa00e330bf53917f8043bf963685ce126b7d51fa86f` |
| linux_x86_64 | [quarto-1.11.10-linux-amd64.tar.gz](https://github.com/quarto-dev/quarto-cli/releases/download/v1.11.10/quarto-1.11.10-linux-amd64.tar.gz) | `23e95cb200c729f2b3b73269da21cc6e01e8c267c072bb5a19c1977b87bf591c` |
| linux_arm64 | [quarto-1.11.10-linux-arm64.tar.gz](https://github.com/quarto-dev/quarto-cli/releases/download/v1.11.10/quarto-1.11.10-linux-arm64.tar.gz) | `aec481379d209d2f26278caabebf099cd5d54ee571fe49038fe5481a79b94e45` |
| windows_x86_64 | [quarto-1.11.10-win.zip](https://github.com/quarto-dev/quarto-cli/releases/download/v1.11.10/quarto-1.11.10-win.zip) | `05675463bafefb53e0b7f8f1bf2ea52afe3231d77d966b5dc67bf9754ac4a1d8` |

- **Where each sum came from:** the release's own asset digest as GitHub publishes it (`digest: sha256:…` on each release asset of the upstream repository). Upstream's own `quarto-1.11.10-checksums.txt` is published beside them. The macOS archive is universal, so `darwin_arm64` and `darwin_x86_64` share it.
- **Recomputed, not copied:** every artifact above was downloaded again in a clean cloud sandbox and its SHA-256 recomputed with `sha256sum`; all matched.
- **Program inside the archive** (listed in the same sandbox):
  - `darwin_arm64 / darwin_x86_64 (one universal archive)`: `bin/quarto`
  - `linux_x86_64`: `quarto-1.11.10/bin/quarto`
  - `linux_arm64`: `quarto-1.11.10/bin/quarto`
  - `windows_x86_64`: `bin/quarto.exe`
- **`asset_pattern`:** left out. The program sits at a different path on each platform (see above); with no pattern pinned, the node takes the shallowest file named `quarto` (`quarto.exe` on Windows) in the unpacked archive, and refuses the release if two are equally shallow. Per-platform `asset_patterns` could pin each path instead.

## Advisories

`GHSA-xj45-cc2m-2xpx` (`CVE-2026-135889`, medium): anyone who could reach a Quarto preview's listener could control it and read its render log. It covers 1.11.9 and older, and is fixed in 1.11.10. `preview` and `serve` are blocked here, so no call could start one. It is the only advisory the repository has published.

Checked on 2026-12-30 against the sha256-verified 1.11.10 linux-amd64 release, for what this file says of 1.11.9:

- The commands and their options are the same; only the help text of `preview --host` changed. Of the source this file cites, nothing changed between the tags (`dotenv.ts`, `project-context.ts`, `render/pandoc.ts`, `core/process.ts`).
- The bundled pandoc is still 3.10, still linked with `-rtsopts`, and a caller's `+RTS -S<file>` still reaches it.
- `render` to HTML, Word, Typst and reveal.js worked. `render --no-execute` still ran a project's `pre-render`, `inspect` still wrote to its `[output]` path, and `list … --log <file>` still wrote the log.
- New in 1.11.10: on a Mac the launcher (`bin/quarto`) stops below macOS 12, and warns on 12 and 13, where the bundled Sass compiler does not run and HTML with a theme fails. `QUARTO_SKIP_MACOS_VERSION_CHECK` turns that off; it is not set here. Read in the launcher, not run on a Mac.

## Runtime

- argv: `quarto <caller arguments>` — no shell, `execution_locality: any_node`, `os_support`: macos, linux, windows.
- Levels: `capability_tiers` Standard and Admin (no Read-only), Standard held to `tier_subcommands.standard`, and `proxy_max_tier: "standard"` (see "Levels").
- `env_overrides`: none needed (see Telemetry); Pill's baseline still applies.
- `blocked_subcommands`:
  - `preview`: starts a local web server with live reload.
  - `serve`: serves an interactive document: a web server.
  - `install`: installs TinyTeX, Chrome Headless Shell or VeraPDF at run time, unpinned.
  - `uninstall`: removes those global dependencies.
  - `update`: updates an extension or a global dependency (TinyTeX, Chrome Headless Shell, VeraPDF) at run time, unpinned.
  - `pandoc`: hands every argument to the bundled pandoc, which reopens what the Pandoc integration blocks: `quarto pandoc lua -e …` ran code and `quarto pandoc server` listened on `0.0.0.0` in testing. Agents use the Pandoc integration instead; `render` still uses the bundled copy.
  - `typst`: hands every argument to the bundled Typst, including its self-update and `watch`. Agents use the Typst integration instead.
  - `run`: runs a TypeScript, R, Python or Lua script (a Deno script ran in testing): a launcher.
  - `add`: downloads a third-party extension (Lua filters, shortcodes) from GitHub, unchecksummed, which the next render runs.
  - `use`: `use template <repo>` downloads a template the same way.
  - `call`: `call engine …` drives engine servers, and `call typst-gather` downloads packages.
  - `tools install`, `tools update`, `tools uninstall`: the same unpinned downloads and removals of TinyTeX, Chromium/Chrome Headless Shell and VeraPDF as `install`, `update` and `uninstall`, reached under `tools`, which Standard otherwise allows.
  - `remove tool`, `remove tinytex`, `remove chromium`, `remove chrome-headless-shell`, `remove verapdf`: delete those global tools, reached under `remove`, which Standard allows for removing a project's extensions.
  - Blocked subcommands match in any ASCII case and behind flags (`remove --no-prompt TinyTeX`), at every level.

## Telemetry, self-updates and listeners

- Quarto has no telemetry and no background update check.
- Quarto ships its own Deno, pandoc, esbuild and dart-sass inside the archive; none of them update by themselves.
- Scope: the pinned build was checksum-verified and its `--help`/`--version` run in the sandbox. Its source was not re-audited line by line, so the telemetry findings rest on the upstream source and documentation for this release.
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent. Listener subcommands are blocked where the tool has them (see Runtime).

## Network, sign-in and profiles

- `permissions.network`: none. None needed to render. `quarto publish` sends a site to an outside host (Quarto Pub, Netlify, GitHub Pages, Posit Connect) using publishing accounts already stored on the machine; it runs at Admin alone (`tier_subcommands.standard` leaves it out), only for a call on the hosting machine (`proxy_max_tier`), and is named in `safety_notes`. No host is granted ahead of time.
- `auth.flow: none`. Nothing to sign in to. Publishing accounts are out of scope for this built-in.
- Profiles: `xdg_env`, `multi_profile: false`. One profile.

## Validation

Run in a sandbox on a `git archive` of the commit that carries this file:
- JSON Schema (python-jsonschema 4.23.0, Draft 2020-12): 0 errors against the manifest schema, including its revision at `288b34b56`.
- `IntegrationManifest::from_json` + `check(None, allow_built_in = true)` (`pill-plugin` crate): pass.
- Runner `check_blocked_subcommands`: each of the 19 blocked entries (11 one-word, 8 two-word tool-lifecycle) refuses a matching call (also after a flag, in any case), and a normal call runs.
- Levels (`quarto_drops_read_only_and_holds_publish_to_local_admin` in `crates/plugin/tests/builtin_blocked_flags.rs`): the nine Standard subcommands run at Standard and Admin (`tools`, `tools --help` and `remove <extension>` included); `publish` is refused at Standard and for a call from elsewhere under an Admin grant, and runs at Admin on the hosting machine; `create --open`, the 11 one-word blocked subcommands and the 8 tool-lifecycle forms are refused at both levels.

## Levels

`runtime.capability_tiers` is `["standard", "admin"]`, `runtime.tier_subcommands.standard` lists what Standard runs, and `runtime.proxy_max_tier` is `"standard"`.

### Why there is no Read-only level

No set of subcommands or blocked flags makes a Quarto call write-free or code-free. Checked against the sha256-verified Quarto 1.11.9 linux-amd64 release:
- `render --no-execute` skips the document's code cells, but still runs a project's `_quarto.yml` `project.pre-render` shell commands and invokes the bundled pandoc 3.10.
- `inspect` writes its JSON to a positional `[output]` path.
- `check` writes a report to `--output` and renders a test Markdown file.
- The global `--log <file>` writes a log file on every subcommand, `list`, `tools` and `help` included.
- `tools` and `list tools` ask the network for the latest version of each tool.

So Quarto offers Standard and Admin alone.

### Standard

`tier_subcommands.standard` holds Standard to nine subcommands: `render`, `convert`, `create`, `remove`, `inspect`, `check`, `list`, `tools` and `help`. They work on the machine's files, though `tools` and `list tools` also ask the network for the latest versions (see above). Their tool-lifecycle forms (`tools install|update|uninstall`, `remove tool|tinytex|chromium|chrome-headless-shell|verapdf`) are blocked at every level (see Runtime), so `tools` lists and `remove` takes out a project's extensions only. A Standard call must start with one of the nine, so a call that leads with a flag (`quarto --log x.log render …`) is refused there; `quarto render … --log x.log` still runs.

Admin has no list: it runs any subcommand that `blocked_subcommands` does not refuse. That is `publish` (matching `safety_notes` and "Network, sign-in and profiles"), and also Quarto's unlisted commands such as `capabilities` and `editor-support`.

`render` runs code at Standard by design: the document's code cells, the project's `pre-render` and `post-render` scripts (even with `--no-execute`), and the bundled Pandoc's filters and engines, with the caller's file access on the machine that runs it. Only render projects you have read. A connection's owner who wants it kept to the hosting machine turns off `proxy_allowed` on that connection in Settings, or installs Quarto in the sandbox that needs it.

### Calls from another machine or a sandbox

`proxy_max_tier: "standard"` holds a call from another machine or a sandbox to Standard, whatever its grant. `publish` uses the publishing accounts stored on the hosting machine, so a proxied caller cannot publish with them even under an Admin grant; a call on the hosting machine keeps its grant.

## GHC runtime options

Quarto's own command line is a Deno program, but `render` starts the bundled pandoc (`bin/tools/x86_64/pandoc` on `linux_x86_64`), a GHC program linked with `-rtsopts` (`+RTS --info` reports `Flag -with-rtsopts -A8m`), and hands it the words Quarto does not take itself. Probed 2026-12-22 on the sha256-verified 1.11.9 linux-amd64 release: `quarto render doc.qmd +RTS -S<file> -RTS` exited 0 and wrote the named statistics file, so a caller's `+RTS` block reaches the bundled pandoc's runtime (see the Pandoc audit, "GHC runtime options", for what those options write).

- No new reach: Quarto has no Read-only level, and Standard `render` already runs the document's code cells and the project's `pre-render` and `post-render` scripts (see "Standard"), while the global `--log <file>` already writes a file wherever its argument points. A runtime statistics file adds no write a Standard caller lacks.
- `--RTS` cannot be pinned the way the Pandoc and hledger integrations pin it: `quarto` starts Deno, which has no GHC runtime, so a pinned `--RTS` would reach Quarto's own command parser ahead of the subcommand, and Quarto builds the bundled pandoc's argv itself.
- `runtime.blocked_arg_prefixes: ["+RTS"]` would refuse a caller word that opens a runtime block, at the cost of nothing a document needs. It is left out as optional hardening, since it closes no write Standard does not already allow. It would read the caller's words alone (`blocked_arg_prefix` in `pill/crates/proto/src/integrations_exec.rs`), so it would not close the `GHCRTS` route below either.
- The runtime also reads options from a `GHCRTS` environment variable. The runner clears the environment before each run and no override sets it, but a project's `_environment`, `_environment-<profile>` and `_environment.local` files can: Quarto 1.11.9 loads them into its own environment (`src/quarto-core/dotenv.ts:42-64`, called from `src/project/project-context.ts:527`), and the bundled pandoc inherits that environment (`src/command/render/pandoc.ts:1400-1406` passes extra `env`; `src/core/process.ts:77-82` spawns it without `clearEnv`). That is the same trust as above: a Standard `render` already runs the project's own files and `pre-render` scripts.

## Known gaps and follow-ups

- On Linux and macOS `bin/quarto` is a launcher script that starts the bundled Deno from `bin/tools/`. The program needs the rest of its archive beside it at run time (libraries, data files). The node's install unpacks the whole verified archive into the version's own folder and runs the program from there, so they stay beside it.
- PDF output needs a LaTeX engine or Typst on the machine (`quarto install tinytex` is blocked as an unpinned download).
- `create … --open` launches an editor on the machine; `runtime.blocked_flags` refuses `--open` under `create` (`--no-open` runs).
- Quarto opens Chrome to draw Mermaid diagrams for PDF and Word, so on Linux its temporary folder (`TMPDIR`) stays in `/var/tmp` even where that is mounted `noexec`: in the node's data its path can be too long for Chrome to start. On such a machine, document code that compiles a library in `TMPDIR` and loads it from there (Rcpp, for example) cannot run.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--open` under `create`
