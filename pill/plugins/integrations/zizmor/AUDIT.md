# zizmor: audit

`dev.pill.zizmor` · package `0.1.0` · audited 2026-12-18.

| | |
|---|---|
| Upstream | https://github.com/zizmorcore/zizmor |
| License | `MIT` (the repository's `LICENSE`; PyPI metadata agrees) |
| Program | `zizmor` |
| Pinned | `1.33.1` via `github_release` (tag `v1.33.1`, an immutable release of 2026-11-22) |
| Catalog | `security_privacy` / `compliance_audits` · tier `open_source_cli` |
| Sign-in | `none`, with one optional secret: a GitHub token (`ZIZMOR_GITHUB_TOKEN`) for the online checks |
| Runs | `any_node` on macos, linux |

## Provenance

GitHub Releases `zizmorcore/zizmor` tag `v1.33.1` (`zizmor-<target>.tar.gz`). Each archive holds one file, `zizmor`, at its root (`support/archive-release.sh`), which is the program pill runs. The Linux builds are `*-unknown-linux-gnu`, built on Ubuntu 22.04 (glibc 2.35 or newer).

Every SHA-256 below was computed from the downloaded file and matches GitHub's release-asset digest. Upstream publishes no checksum file; the release workflow (`.github/workflows/release-binaries.yml`) attests every archive with GitHub artifact attestations (`actions/attest`), which `gh attestation verify --repo zizmorcore/zizmor` checks. Pill does not check attestations at install; the SHA-256 pin is what it enforces.

| Platform | File | SHA-256 | GitHub digest |
|---|---|---|---|
| `darwin_arm64` | `zizmor-aarch64-apple-darwin.tar.gz` | `68516d45723aac36e9c87c47d56e8418009fcb919c6ceb44514d85b9d0c1c011` | match |
| `darwin_x86_64` | `zizmor-x86_64-apple-darwin.tar.gz` | `8b609d38243c6dd6ddd29bf93d02d886eb507383fe4735b1cde73e66e4de4f29` | match |
| `linux_x86_64` | `zizmor-x86_64-unknown-linux-gnu.tar.gz` | `3e6a301c7a820a2501915f5a9de8c0486da82bdec7965f068477538a98743d43` | match |
| `linux_arm64` | `zizmor-aarch64-unknown-linux-gnu.tar.gz` | `aa487c792a7cbbe86e4f8dccd3b66de33b3b51813c090aaa0842d7ea08a3fc35` | match |

## Telemetry and updates

zizmor has no telemetry, no update check and no self-update (read in `crates/zizmor/src/` at `v1.33.1`: its only network client is the GitHub one in `github.rs`, used by online audits and remote inputs). `no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

## Online and offline

Without a GitHub token zizmor already runs offline ("zizmor is running in offline mode by default", `main.rs`). With one, it calls `api.github.com` and `github.com` (git `upload-pack`) for the online audits (`impostor-commit`, `known-vulnerable-actions`, `ref-confusion`, `stale-action-refs` and others) and to fetch `owner/repo` inputs.

- **Read-only** runs are pinned offline with `ZIZMOR_OFFLINE=true` (`tier_runtime`). `--offline` "disables all online audit rules, and prevents zizmor from auditing remote repositories", and zizmor drops any token it was given in offline mode (`main.rs`).
- **Standard** runs use the optional token from the connection (`ZIZMOR_GITHUB_TOKEN`, one of the three names zizmor reads beside `GH_TOKEN` and `GITHUB_TOKEN`).

## Blocked flags

zizmor has no subcommands; everything is a flag (`crates/zizmor/src/cli.rs`). Its parser takes no abbreviated long options, so each flag is blocked by its full name.

- `--fix` at read-only: it rewrites workflow files in place (`--fix`, `--fix=safe|unsafe-only|all`). Standard may fix.
- `--lsp` and its hidden companion `--stdio`: a long-running language server for editors. Blocked at every level.
- `--gh-token`, `--github-token`, `--zizmor-github-token`: a token on the command line would sit in the call's arguments. The token comes only from the connection's secret.
- `--gh-hostname`: it points the GitHub client, and the token, at another host. Blocked, so a token only ever goes to github.com.

## Webhooks and listeners

None. The manifest declares no triggers, `--lsp` (stdio only) is blocked, and zizmor opens no port.

## Profiles

Single profile. zizmor's HTTP cache (`--cache-dir`, default from `etcetera`'s app strategy for `io.github.woodruffw.zizmor`) is under the profile's XDG cache folder on Linux, but under `~/Library/Caches` on **macOS**, shared with the node user's own zizmor. It holds cached GitHub API answers, never the token.

## Advisories

OSV query for `PyPI:zizmor` (the same releases are published to PyPI) on 2026-12-18: one advisory, GHSA-f42p-wjw5-97qh (CVE-2026-102289, "Debug logging prints available GitHub credentials in cleartext"), affecting `1.27.0` only and fixed in `1.28.0`. `1.33.1` is outside its range. OSV query for `crates.io:zizmor` at `1.33.1`: no known vulnerabilities.

## Notes

- The same program also audits `action.yml` composite actions, `dependabot.yml` and pre-commit configs (`--collect`).
- Findings exit with codes 11 to 14 by highest severity (`registry.rs` `exit_code`) unless `--no-exit-codes` is given or the format is SARIF; 0 means nothing was found.

## Read-only

zizmor has no subcommands, so its first input stands in for one: Read-only runs calls that start with `.`, then the absolute path to
audit, then flags (`zizmor . /absolute/path --format=json`). Every run starts in a new, empty folder
(`crates/node/src/integrations.rs`), so `.` holds nothing and adds nothing; it is only the word the level's list can name. Checked on the
pinned program from an empty folder: `zizmor . /absolute/path` audits that path, `zizmor .` alone exits 3 ("no inputs collected"), and
`zizmor .github` is an invalid input. A call that starts with a path or a flag is refused at Read-only and runs at Standard.
`ZIZMOR_OFFLINE` still holds, so an `owner/repo` given after the `.` fails instead of reaching GitHub. zizmor takes no abbreviated flag
(`--fi` is an error).

The setup check is `zizmor . --version`, which prints the version and audits nothing.
