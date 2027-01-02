# OSV-Scanner: audit

`dev.pill.osv-scanner` · package `0.1.0` · audited 2026-12-18.

| | |
|---|---|
| Upstream | https://github.com/google/osv-scanner |
| License | `Apache-2.0` |
| Program | `osv-scanner` |
| Pinned | `2.8.0` via `github_release` |
| Catalog | `security_privacy` / `compliance_audits` · tier `open_source_cli` |
| Sign-in | `none` |
| Runs | `any_node` on macos, linux |

## Provenance

GitHub Releases `google/osv-scanner` tag `v2.8.0` (published 2026-12-17). Each platform is one raw, statically linked binary, `osv-scanner_<os>_<arch>`, installed as `osv-scanner`.

Every SHA-256 below was computed from the downloaded file in a clean cloud sandbox and matches both upstream's `osv-scanner_SHA256SUMS` and GitHub's release-asset digest. Upstream also publishes SLSA build provenance (`multiple.intoto.jsonl`, SHA-256 `3164b0bba7b5d277d1ad290a508f054acd2a7b34fec18e5c22b36082af915267`); pill does not verify it yet. The release is not marked immutable on GitHub, so the SHA-256 pin is what keeps a re-uploaded asset out.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `osv-scanner_darwin_arm64` | `43dae2cfd45e3ccddeef50218a098a89b35e6f72aad500b94095cea58fad3ee8` | match | match |
| `darwin_x86_64` | `osv-scanner_darwin_amd64` | `50661472be93586c427e9bcb285663570e1498f1fa6524e3de539cf6fe23b784` | match | match |
| `linux_x86_64` | `osv-scanner_linux_amd64` | `8ef2f8645e489d8801cfa658c6e7baca2a51e8972170a09e80bedd4ccb768494` | match | match |
| `linux_arm64` | `osv-scanner_linux_arm64` | `ec0fa80a543d7d932b9dbc2e8dab5ccf683a10ca236dde51070509bb04a43f63` | match | match |

`osv-scanner_SHA256SUMS` itself: `d5b93518d398e6678d53e442c426ca283e0f97c2e444158d6c55c1b84a3c58f9`.

## Telemetry and updates

The source at `v2.8.0` holds no telemetry, analytics or update check, and no command that updates the program. What it sends, and where:

- `api.osv.dev`: the name, version and ecosystem of each package found (and commit hashes for vendored C/C++ code), to look up advisories. This is the scanner's purpose; `--offline` sends nothing (`docs/offline-mode.md`).
- `osv-vulnerabilities.storage.googleapis.com`: only with `--download-offline-databases`, to fetch per-ecosystem databases for offline use.
- `api.deps.dev` and package registries: transitive dependency resolution (Maven `pom.xml`, off with `--no-resolve`) and license data (`--licenses`).

`no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. The manifest sets no `env_overrides`: there is nothing upstream to turn off. No variable it sets touches TLS, proxies or certificates.

## Levels

- **Read-only** may run only `scan` (`scan source`, `scan image`; `runtime.tier_subcommands`), without `--call-analysis` and without `--x-plugins` / `--experimental-plugins`.
- **Standard** may also run `fix` (guided remediation), `--call-analysis` and the plugin flags.

Why: `fix` rewrites manifests and lockfiles, and for npm relocking shells out to `npm install --package-lock-only` (`docs/guided-remediation.md`; upstream warns it "may trigger the package manager to execute scripts or follow external registries specified in the project"). `--call-analysis=rust` runs `cargo build --workspace --all-targets --release` on the scanned project (`internal/sourceanalysis/rust.go`), which runs its build scripts. Go call analysis is on by default upstream and runs only when a Go toolchain is on the machine's path (`go version`, then govulncheck's package loading); it is left as upstream ships it.

`--x-plugins` and its deprecated twin `--experimental-plugins` choose which SCALIBR plugins run (`cmd/osv-scanner/internal/helper/flags.go`). Besides extractors they can turn on the `untested` and `weakcreds` detector presets, which probe local services: the CVE-2023-6019 detector, for one, sends a command-injection request to a Ray dashboard on the machine (`detector/cve/untested/cve20236019`). Both are refused at read-only. `--x-disable-plugins` and `--x-no-default-plugins` only remove plugins and stay allowed.

### Single-dash spellings

OSV-Scanner parses its options with urfave/cli v3, which reads `-name` exactly like `--name` (it strips the dashes, then looks the name up). A blocked flag therefore has a second entry for its single-dash spelling: `-serve`, `-port`, `-call-analysis`, `-x-plugins` and `-experimental-plugins` are refused exactly as their double-dash twins are. Both spellings are matched without regard to case and with or without `=value`.

urfave/cli v3 also trims the whitespace around a word (Go's `strings.TrimSpace`: spaces, tabs, line breaks and Unicode blanks such as `U+00A0`) before it decides whether it is a flag, so `" --serve"` reaches OSV-Scanner as `--serve`. Pill reads every word both as written and trimmed, so a blocked flag or subcommand with whitespace around it is refused exactly as its bare spelling is, and a padded `--` hides nothing after it. Read-only's `scan` is matched exactly, so a padded `" scan"` is refused there.

`scan image <name>` exports a local image with `docker save` (`pkg/osvscanner/internal/imagehelpers`) when Docker is installed; `scan image --archive image.tar` needs no Docker.

## Blocked subcommands

From `cmd/osv-scanner` at `v2.8.0`, at every level:

- `experimental-mcp`: an MCP server; with `--sse` it listens on `localhost:8080`.
- `update`: a hidden, experimental command that rewrites a manifest's dependencies and, upstream warns, may run the package manager's scripts.
- `--serve` and `--port` (and `-serve`, `-port`): write an HTML report and serve it on `127.0.0.1:8000` (or the port given) until stopped (`cmd/osv-scanner/internal/helper/misc.go` `serveHTML`).

## Webhooks and listeners

None. The manifest declares no triggers; both listeners upstream has (`--serve` in either spelling, `experimental-mcp --sse`) are blocked.

## Profiles

Single profile. The offline databases live under `OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY`, else `os.UserCacheDir()` (`docs/offline-mode.md`): the profile's XDG cache folder on Linux, but `~/Library/Caches` on macOS. So the manifest sets that variable (`profiles.extra_dir_envs`) to the profile's `cache` on both, where it is on Linux by default, and no run shares the node user's own OSV-Scanner's. What was downloaded there is downloaded once more. Nothing else is kept between runs.

Since 2027-01-02 a call from another machine or a sandbox keeps its databases in the profile's `cache` folder, which no run on this machine reads, and every other folder it is given is the run's own, empty and gone with it. An emptied database makes a vulnerable project look clean (nine findings became none, tested with the pinned version on Linux), so what such a call leaves can mislead only others like it. The node's first start that does this moves what it finds in the profile, all but that `cache` folder, to `integrations/set-aside/osv-scanner-<id>` in its data, and never deletes it; a folder with no file in it is deleted instead.

## Advisories

OSV query for `Go:github.com/google/osv-scanner/v2@2.8.0` (and the bare module path) on 2026-12-18: no known vulnerabilities.

## Notes

- Exit code `1` means vulnerabilities were found; `128` means no packages were found.
- Trivy (`dev.pill.trivy`) overlaps on dependency scanning; OSV-Scanner adds per-ecosystem OSV.dev matching, license checks against an allowlist, offline databases and guided remediation.

## Checks

Run on 2026-12-18 in a clean cloud sandbox (Ubuntu 24.04, x86_64):

- All four binaries downloaded; each SHA-256 matched the pin, `osv-scanner_SHA256SUMS` and GitHub's digest.
- `osv-scanner --version` prints `osv-scanner version: 2.8.0`, OSV-SCALIBR `0.5.4`, commit `5c1b03db0f3b2748c69987dccbe5b360ed0135f7`.
- `scan source --format json` on a `requirements.txt` pinning `jinja2==2.4.1` and `requests==2.19.0` exits `1` with 56 advisories; on an npm lockfile with `lodash` `4.17.15`, exits `1` with 5, including `GHSA-p6mc-m468-83gw`. A lockfile with no known vulnerabilities exits `0`. `--licenses=MIT` adds the license table.
