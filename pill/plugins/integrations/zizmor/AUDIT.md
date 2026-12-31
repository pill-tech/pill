# zizmor: audit

`dev.pill.zizmor` · package `0.3.0` · audited 2026-12-18, re-audited for `1.34.0` on 2026-12-31.

| | |
|---|---|
| Upstream | https://github.com/zizmorcore/zizmor |
| License | `MIT` (the repository's `LICENSE`; PyPI metadata agrees) |
| Program | `zizmor` |
| Pinned | `1.34.0` via `github_release` (tag `v1.34.0`, an immutable release of 2026-12-29) |
| Catalog | `security_privacy` / `compliance_audits` · tier `open_source_cli` |
| Sign-in | `none`, with one optional secret: a GitHub token (`ZIZMOR_GITHUB_TOKEN`) for the online checks |
| Runs | `any_node` on macos, linux |

## Provenance

GitHub Releases `zizmorcore/zizmor` tag `v1.34.0` (`zizmor-<target>.tar.gz`). Each archive holds one file, `zizmor`, at its root (`support/archive-release.sh`), which is the program pill runs. The Linux builds are `*-unknown-linux-gnu`, built on Ubuntu 22.04 (glibc 2.35 or newer).

Every SHA-256 below was computed from the downloaded file and matches GitHub's release-asset digest. Upstream publishes no checksum file; the release workflow (`.github/workflows/release-binaries.yml`) attests every archive with GitHub artifact attestations (`actions/attest`), which `gh attestation verify --repo zizmorcore/zizmor` checks. Pill does not check attestations at install; the SHA-256 pin is what it enforces.

| Platform | File | SHA-256 | GitHub digest |
|---|---|---|---|
| `darwin_arm64` | `zizmor-aarch64-apple-darwin.tar.gz` | `11900d0d5422481b8991367e94ae4951f351060948e3ba8cd5d7436c6bc8ae0d` | match |
| `darwin_x86_64` | `zizmor-x86_64-apple-darwin.tar.gz` | `ac98b6446bc3bf7d47f977414ffb2f4a61f870bfcd6dc264a859f96b958923e0` | match |
| `linux_x86_64` | `zizmor-x86_64-unknown-linux-gnu.tar.gz` | `00033f081cb32597a3b65c1eb127d463fa2ea3a568ff3f0c0a0b7eeb4c0fed50` | match |
| `linux_arm64` | `zizmor-aarch64-unknown-linux-gnu.tar.gz` | `c150b694fae62a0e7f543dfac0ddb3d2662a2016d3948e5fb7c15ac28212f75f` | match |

## Telemetry and updates

zizmor has no telemetry, no update check and no self-update (read in `crates/zizmor/src/` at `v1.34.0`: its only network clients are the GitHub API one in `github.rs` and the Git one in `git.rs`, both built on `http.rs`, both made only when there is a token, and used by online audits and remote inputs). `no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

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

Single profile. zizmor keeps nothing on disk: `1.34.0` dropped its HTTP cache folder (before, on **macOS**, one under `~/Library/Caches` shared with the node user's own zizmor) for a cache in memory that ends with the run (`CacheMiddleware`, `http.rs`). `--cache-dir` is still accepted, hidden, and does nothing but warn (`main.rs`), so it needs no block; upstream may drop it later. No example or note here uses it.

## Advisories

OSV query for `PyPI:zizmor` (the same releases are published to PyPI) on 2026-12-31: one advisory, GHSA-f42p-wjw5-97qh (CVE-2026-102289, "Debug logging prints available GitHub credentials in cleartext"), affecting `1.27.0` only and fixed in `1.28.0`. `1.34.0` is outside its range. OSV query for `crates.io:zizmor` at `1.34.0`: no known vulnerabilities.

## Notes

- The same program also audits `action.yml` composite actions, `dependabot.yml` and pre-commit configs (`--collect`).
- Findings exit with codes 11 to 14 by highest severity (`registry.rs` `exit_code`) unless `--no-exit-codes` is given or the format is SARIF; 0 means nothing was found.

## Read-only

zizmor has no subcommands, so its first input stands in for one: Read-only runs calls that start with `.`, then the absolute path to
audit, then flags (`zizmor . /absolute/path --format=json`). Every run starts in a new, empty folder
(`crates/node/src/integrations.rs`), so `.` holds nothing and adds nothing; it is only the word the level's list can name. Checked on the
pinned program (`1.34.0`, linux-amd64, 2026-12-31) from an empty folder: `zizmor . /absolute/path` audits that path, `zizmor .` alone exits 3 ("no inputs collected"), and
`zizmor .github` is an invalid input. A call that starts with a path or a flag is refused at Read-only and runs at Standard.
`ZIZMOR_OFFLINE` still holds, so an `owner/repo` given after the `.` fails instead of reaching GitHub. zizmor takes no abbreviated flag
(`--fi` is an error).

The setup check is `zizmor . --version`, which prints the version and audits nothing.
