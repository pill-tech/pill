# Trivy: audit

`dev.pill.trivy` · package `0.1.0` · audited 2026-12-13.

| | |
|---|---|
| Upstream | https://github.com/aquasecurity/trivy |
| License | `Apache-2.0` |
| Program | `trivy` |
| Pinned | `0.77.0` via `github_release` |
| Catalog | `development` / `security` · tier `open_source_cli` |
| Sign-in | `none` |
| Runs | `any_node` on macos, linux, windows |

## Provenance

GitHub Releases `aquasecurity/trivy` tag `v0.77.0` (`trivy_0.77.0_<OS>-<arch>.tar.gz`); archive holds `trivy`.

Every SHA-256 computed from the downloaded file matches `trivy_0.77.0_checksums.txt` and GitHub's release-asset digest. Upstream also ships sigstore bundles (`*.sigstore.json`); Pill does not verify them yet.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `trivy_0.77.0_macOS-ARM64.tar.gz` | `83a0ed9b360e31c07b9bdfed3dadea01136f83fbe3b7f6f57112b2aa033783c5` | match | match |
| `darwin_x86_64` | `trivy_0.77.0_macOS-64bit.tar.gz` | `80418b41b3371b2013a28d438f6051e0d430ba6619a71efb4bcb423b367fdfd7` | match | match |
| `linux_x86_64` | `trivy_0.77.0_Linux-64bit.tar.gz` | `c9504e6ff8184b91e8e7266c84ad8538f76347f1e5488e07cb083855883cd9a6` | match | match |
| `linux_arm64` | `trivy_0.77.0_Linux-ARM64.tar.gz` | `fd74c0251b136a68532f1cdbe38c3a52c2da1b4f11b0b81f643babfbc36ca595` | match | match |

## Telemetry and updates

Anonymous usage telemetry is on by default upstream: `TRIVY_DISABLE_TELEMETRY=true` turns it off. The version check against `check.trivy.dev` is turned off with `TRIVY_SKIP_VERSION_CHECK=true` (both documented in `docs/guide/advanced/telemetry.md`; the checker runs only in artifact scans). Vulnerability-database downloads are data, not self-updates.

`no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

## Blocked subcommands

Each with its upstream aliases (`pkg/commands/app.go`):

- `server` / `s`: a listening scan server.
- `plugin` / `p` `install` / `i`, `run` / `r` and `upgrade`: fetch third-party plugins and run them. `plugin run` installs and executes in one step (`pkg/plugin/manager.go` `Run` calls `Install`).
- `module` / `m` `install` / `i`: fetch and load third-party modules.

## Webhooks and listeners

None. The manifest declares no triggers, and no subcommand it allows opens an inbound listener or tunnel.

## Profiles

Single profile. The cache (vulnerability DB) is `os.UserCacheDir()/trivy` (`pkg/cache/dir.go` `DefaultDir()`): the profile's XDG cache folder on Linux, but on macOS and Windows a folder `XDG_CACHE_HOME` says nothing of. So the manifest names it on every system, with `TRIVY_CACHE_DIR` (`profiles.extra_dir_envs`, `cache/trivy`; the same folder as Linux's own default), and no run shares `~/Library/Caches/trivy` with the node user's own Trivy any more. What was downloaded there is downloaded once more.

Since 2027-01-02 a call from another machine or a sandbox keeps that cache folder alone from one call to the next (its database is over a gigabyte), in the profile's `cache`, and no run on this machine reads it: theirs is another. Every other folder it is given is the run's own, empty and gone with it. Trivy loads plugins from `$XDG_DATA_HOME/.trivy/plugins`, in the profile's `data`: one that such a call put there was run, unconfined, by a later `trivy` on the machine itself, and built-in checks removed from a shared cache turned five findings into none (both tested with the pinned version on Linux). Such a call can still leave a wrong database or checks for the next ones from elsewhere, which are confined as it is. The node's first start that does this moves what it finds in the profile, all but that `cache` folder, to `integrations/set-aside/trivy-<id>` in its data, and never deletes it; a folder with no file in it is deleted instead. Plugins are among what is moved.

## Advisories

OSV query for `Go:github.com/aquasecurity/trivy@0.77.0` on 2026-12-13: no known vulnerabilities.

## Notes

- CVE-2026-33634 (GHSA-69fq-xp46-6x23, published 2026-03-24, critical): Trivy's release pipeline was compromised. Affected: Trivy **= 0.69.4** only, plus `trivy-action` < 0.35.0 and `setup-trivy` < 0.2.6. v0.77.0 (2026-12-01) is an immutable GitHub release outside that range, and the SHA-256 pin keeps any re-tag out. OSV reports no advisory affecting 0.77.0.

## Read-only

Read-only runs `fs` / `filesystem`, `rootfs`, `config`, `image`, `repo` / `repository`, `sbom`, `convert` and `version`, and
prints the report. Refused there, and left to Standard:

- `--output` / `-o`: writes a file, or runs a plugin (`--output plugin=NAME`, `pkg/flag/options.go` `OutputWriter`).
- `--generate-default-config`: writes `trivy-default.yaml`.
- `--cache-dir`, `--cache-backend`: write the cache to a folder or a Redis server the call names.
- `--server`: sends what was scanned to the server the call names.
- `--module-dir`, `--enable-modules`: load WebAssembly modules.
- `--config` / `-c`: a `trivy.yaml` sets any of these flags, and its `output`, `format` and `template` keys write any text to any path.
- `--ignore-policy`, `--config-check` (old names `--config-policy`, `--policy`) and `--checks-bundle-repository` (old name
  `--policy-bundle-repository`): run Rego the call names. Trivy compiles it with every OPA builtin (`pkg/iac/rego/load.go`), and
  `http.send` sends any request to any host or unix socket. A bundle also stays in the cache for a day, where a later run without the
  flag runs it again.
- `--db-repository`, `--java-db-repository`: download the vulnerability database from a registry the call names. It is cached the same
  way, so it could hide findings from later scans (read in the source, not run).

The old names are aliases the pinned program still accepts (`pkg/flag/rego_flags.go`, `misconf_flags.go`). Without these flags, `.rego`
files in the scanned folder do not run. Standard may still pass them, and what it caches is what a Read-only run then uses.

**`trivy.yaml`.** Trivy loads `./trivy.yaml` from its working folder by itself, but every run starts in a new, empty folder
(`crates/node/src/integrations.rs`), so one in a scanned folder is never loaded. Checked on the pinned program: from an empty folder, a
scan of a folder whose `trivy.yaml` names an `output` wrote nothing; with `--config` or `-c` naming that file, it wrote it. Standard
takes `--config /absolute/path/trivy.yaml`.

For the same reason paths are absolute: `trivy fs .` scans the empty folder and reports nothing found.

Left to Standard: `kubernetes` / `k8s` (deploys a node-collector job into the cluster), `clean`, `registry`, `vex`, `plugin`,
`module` and the experimental `vm`. Trivy's flag parser takes no abbreviated long flag. A one-letter flag's value goes in its
own word (`-f json`): attached, its letters read as flags (`-fjson` holds `-o`).

The first scan still downloads the vulnerability database into the profile's own cache. Scans run on this machine and calls from elsewhere each have their own, so it is downloaded once for each.

## Windows (added 2026-12-27)

`windows_x86_64` is [trivy_0.77.0_windows-64bit.zip](https://github.com/aquasecurity/trivy/releases/download/v0.77.0/trivy_0.77.0_windows-64bit.zip), SHA-256 `a9edb7f1fa8cc1617368dc9012a949448f37e0649f3995028bf15d0915115ceb`, computed over the download and equal to the one its publisher gives. The program is `trivy.exe`. It imports no Visual C++ runtime (`objdump -p`), which a clean Windows lacks. Pill installs it in its version's folder and runs it from there; `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP` and `TMP` are the profile's own folders, as `HOME` is on Linux. There is no build for Windows on Arm here.

Run on Windows 11 on 2026-12-27, as a standard user on a PC without the Visual C++ runtime: Pill installed it and it started. It scanned the public `alpine:3.20` image for secrets (started by hand from Pill's install, with the environment Pill gives a run).
