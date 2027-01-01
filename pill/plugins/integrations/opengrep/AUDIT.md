# Opengrep: audit

`dev.pill.opengrep` · package `0.1.0` · audited 2026-12-18.

| | |
|---|---|
| Upstream | https://github.com/opengrep/opengrep |
| License | `LGPL-2.1` (the repository's `LICENSE`; shipped as the separate, unmodified upstream program) |
| Program | `opengrep` |
| Pinned | `2.2.0` via `github_release` (tag `v2.2.0`, an immutable release of 2026-12-16) |
| Catalog | `security_privacy` / `compliance_audits` · tier `open_source_cli` |
| Sign-in | `none` |
| Runs | `any_node` on macos, linux |

## Provenance

GitHub Releases `opengrep/opengrep` tag `v2.2.0`. Each platform is one self-contained program, not an archive (from 2.0.0 the Linux builds are static, so one file serves glibc and musl systems alike). Pill installs the file as `opengrep` and runs nothing else from the release.

Every SHA-256 below was computed from the downloaded file and matches GitHub's release-asset digest. Upstream publishes no checksum file; instead each program has a keyless cosign signature beside it (`<asset>.sig` and `<asset>.cert`), made by the release workflow `https://github.com/opengrep/opengrep/.github/workflows/rolling-release.yml@refs/heads/main` with the GitHub Actions OIDC issuer `https://token.actions.githubusercontent.com`. The `linux_x86_64` program's signature was checked with `cosign verify-blob` against that identity and issuer at audit time. Pill does not check signatures at install; the SHA-256 pin is what it enforces.

| Platform | File | SHA-256 | GitHub digest |
|---|---|---|---|
| `darwin_arm64` | `opengrep_osx_arm64` | `d7883ca87e3f6370cf3c86719ac478c688bbc91a6a959b52ed513b4e55f26618` | match |
| `darwin_x86_64` | `opengrep_osx_x86` | `764387bef0eab6ce0ce211c4e7c515530a772c1bd08c28e6863963bbe77035fc` | match |
| `linux_x86_64` | `opengrep_linux_x86` | `c5c4eaa125fb86348107e90faedee4fb8dfcd69b02eede3d035a7dd798e73a74` | match |
| `linux_arm64` | `opengrep_linux_aarch64` | `135a399a546e555f386dec49fd66ccd4a569245d0e304b0109974c98d97470ca` | match |

Each program is about 160 to 176 MB, inside a node's default download cap, so the manifest sets no caps of its own.

## Rules: none shipped, no registry

This package ships no rules at all, and in particular none from the Semgrep registry (whose rules carry their own license). A call must name its rules: local files or folders with `--config`, or an inline `--pattern` (`-e`) with `--lang` (`-l`).

Left to itself, a scan that names no rules does not stop: `scan` with neither `--config` nor `-e` falls back to the config `auto` (`src/osemgrep/cli_scan/Scan_CLI.ml`), which is `<registry>/c/p/default`, the registry address being `SEMGREP_URL` (or `OPENGREP_URL`, which wins), else `https://semgrep.dev` (`src/osemgrep/networking/Semgrep_Registry.ml`, `src/osemgrep/configuring/Semgrep_envvars.ml`). No word of such a call names the registry, so no argument rule can see it. The manifest therefore sets `OPENGREP_URL=off` and `SEMGREP_URL=off`: the registry address becomes `off`, which is no address at all, and such a scan exits with an error instead of downloading `p/default` (checked live; see [Checks](#checks)). The same pin breaks every registry id however it is reached.

`--config` also accepts remote sources (`src/osemgrep/core/Rules_config.ml` `parse_config_string`): the registry shortcuts `auto` and `r2c`, `r/...`, `p/...` and `s/...` (all fetched from `semgrep.dev`), `git+<url>` (a remote repository cloned with `git`) and `http://` / `https://` URLs. Every one of them is refused through `blocked_arg_prefixes`: `auto`, `r2c`, `p/`, `r/`, `s/`, `git+`, `http://`, `https://`. The rule reads every word of a call, also after `=` (`--config=p/python`) and inside a short-flag word (`-cp/python`), any case. `show dump-config` takes the same strings and is covered by the same rule. Without this rule the risk is real: run directly at audit time, `opengrep scan --config p/python` downloaded 151 registry rules from `semgrep.dev` and scanned with them. The cost is that a local path starting with one of those prefixes must be written as `./auto_rules` or `./p/x`.

The rules may also come from the `SEMGREP_RULES` variable when `--config` is left out; pill never sets it, and a node's own variables do not reach a call.

A `.jsonnet` rule file is evaluated with an import callback (`src/osemgrep/networking/Rule_fetching.ml` `mk_import_callback`), so `import 'p/python'`, `import 'https://...'` and the like inside a local file would fetch past every argument rule. A call naming a `.jsonnet` or `.libsonnet` file is refused (`blocked_arg_substrings`, any case); a folder given to `--config` is read for YAML rules only, so a Jsonnet file inside it is never evaluated. Convert Jsonnet rules to YAML before use.

## Telemetry and updates

Opengrep 2.2.0 has no metrics or telemetry code: `--metrics` is not one of its options (a call with it fails), and `SEMGREP_SEND_METRICS` is only named in a comment (`src/osemgrep/configuring/Semgrep_envvars.ml`). The manifest still sets `OPENGREP_SEND_METRICS=off` and `SEMGREP_SEND_METRICS=off`, so a later build that reads either starts with it off.

There is no version check: `--enable-version-check` and `--disable-version-check` are accepted for compatibility only, and `SEMGREP_ENABLE_VERSION_CHECK` / `OPENGREP_ENABLE_VERSION_CHECK` are ignored whatever they hold (`src/osemgrep/cli_scan/Scan_CLI.ml` `unsupported_flags`; `src/osemgrep/cli_scan/Scan_subcommand.ml`: "Opengrep has none"). There is no self-update command. `no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

With the remote rule sources refused and the registry address switched off, a scan makes no network request; `permissions.network` is empty. The registry pin is not a telemetry switch: it is set because it is the only way to make the no-rules default fail closed.

## Blocked subcommands and flags

Opengrep's subcommands are `scan` (the default when the first word is not a subcommand), `ci`, `lsp`, `show`, `test` and `validate` (`src/osemgrep/cli/CLI.ml` `known_subcommands`). There is no `login`, `logout`, `publish` or `install-semgrep-pro`.

- `ci`: a scan meant to report to a Semgrep App deployment (`SEMGREP_APP_TOKEN`) and the GitHub API. Blocked.
- `lsp`: a long-running language server for editors. Blocked; an agent's call never needs it.
- `validate`, and `scan --validate`, which runs the same code: besides parsing the rules, it lints them with the ruleset `p/semgrep-rule-lints`, which it always downloads from the Semgrep registry (`src/osemgrep/cli_validate/Validate_subcommand.ml` `metarules_pack`). With the registry address pinned off it can only fail (checked live: "Failed to download config from off/c/p/semgrep-rule-lints"), so both spellings are refused at every level. A rule with a syntax or schema error still fails `scan --config` and `test`, which parse it.
- At read-only only: `--autofix` and its short form `-a`, which write a rule's `fix:` into the scanned files. Standard may apply fixes. The 2.2.0 option parser takes no abbreviated long options (a live run of `opengrep scan --autof` exits 2 with "unknown option '--autof'"), so the full name is the only spelling. The short flag is also found inside a cluster, so write languages as `--lang java`, not `-ljava`.

`--output` writes results to a file. Opengrep itself refuses a URL there ("Sending output to a URL ... is not supported yet by opengrep", `src/osemgrep/reporting/Output.ml` `check_destination`), and a symbolic or hard link as the destination.

## Webhooks and listeners

None. The manifest declares no triggers; `lsp` is blocked, and no allowed subcommand opens a port.

## Profiles

Single profile. Opengrep's own folder is `$XDG_CONFIG_HOME/.semgrep` when that variable is set (`src/osemgrep/configuring/Semgrep_envvars.ml` `user_home_dir`), so under `xdg_env` isolation its settings and logs stay in the profile's folder on macOS and Linux alike. That is this machine's own runs: a call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run.

## Advisories

OSV has no package for Opengrep's release programs; an OSV query for the repository at `v2.2.0` (ecosystem `GIT`) on 2026-12-18 returned no known vulnerabilities. The repository's own GitHub security advisories, read the same day, list three, none affecting `2.2.0`:

| Advisory | Affected | |
|---|---|---|
| GHSA-p779-wpvx-j33f | `< 1.30.2`; `2.0.0-nopython` pre-releases before `-interfile.alpha.4` | On Windows, a `git.exe` in the scanned repository could run in place of the real program |
| GHSA-jmcx-c6vx-24f5 | `< 1.30.2`; the same `2.0.0-nopython` pre-releases | fixed in the same releases |
| GHSA-gr98-vh6p-jh9v | `>= 1.5.0, < 1.30.2` | fixed in `1.30.2` |

## Notes

- Opengrep is a fork of Semgrep CE, under LGPL-2.1. Pill downloads and runs the upstream program unmodified as a separate executable and links nothing into its own code.
- Inside a git repository, Opengrep lists targets with `git` and honours `.gitignore`; `--no-git-ignore` lists them without it.
- A rule's `fix:` only changes files with `--autofix`; read-only callers see the suggested fix in the JSON output (`extra.fix`) without applying it.

## Checks

Run on 2026-12-19 in a clean cloud sandbox (Ubuntu 24.04, x86_64), with the manifest's variables set:

- All four programs downloaded; each SHA-256 matched the pin and GitHub's digest, and the `linux_x86_64` program's keyless signature verified (`Verified OK`).
- `opengrep scan src/` and the bare `opengrep src/`, naming no rules, exit `2` at once with "Failed to download config from off/c/p/default: Failure: resolution failed: no scheme". Traced with `strace -f -e trace=connect`, the run made no network connection at all; the same trace with the address pointed at a closed local port records the connection attempt, so the method sees one when it happens.
- `opengrep validate rules` exits `2` with "Failed to download config from off/c/p/semgrep-rule-lints".
- `opengrep scan --config ./rules --json src/` finds both planted issues (a hard-coded key and a tainted `eval`), and `opengrep scan -e 'eval(...)' -l python --json src/` matches both `eval` calls.

## Read-only

Read-only runs `scan`, `test` and `show`, subcommand first, and prints what it finds. Beside `--autofix`, refused there and left to
Standard:

- `--output` / `-o` and the per-format files `--json-output`, `--sarif-output`, `--text-output`, `--vim-output`, `--emacs-output`,
  `--junit-xml-output`, `--gitlab-sast-output` and `--gitlab-secrets-output`: each writes the path it is given. The formats
  themselves (`--json`, `--sarif`) print, and run.
- `--baseline-commit`: runs `git worktree add` (`libs/git_wrapper/Git_wrapper.ml` `run_with_worktree`), and git then runs the
  scanned repository's own `post-checkout` hook. Checked on the pinned program with a hook that wrote a file: it ran.

A call that leaves out `scan` (`opengrep --config ./rules .`) is refused at Read-only: the subcommand comes first.
