# NCBI Datasets — integration audit

Audit record for the built-in `dev.pill.ncbi-datasets` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-14.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/ncbi/datasets |
| License (SPDX) | `NCBI-PD` (SPDX "NCBI Public Domain Notice"). `LICENSE.md` is that notice: a "United States Government Work" under the US Copyright Act, written by NCBI staff as part of their official duties, so not under copyright, with no restriction on use or reproduction, and asking only that NCBI be cited. |
| Program | `datasets` (Go). The archive also carries `dataformat`, which this manifest does not run. |
| Pinned version | `18.42.0` (upstream release `v18.42.0`, 2026-12-01) |
| Why this version | Latest release (`releases/latest` is `v18.42.0`). `datasets --version` of the pinned build prints `datasets version: 18.42.0`. |

## Provenance and checksums

Strategy `github_release`: Pill downloads the platform's file over HTTPS and refuses it unless its SHA-256 matches.

| Platform | Artifact | SHA-256 |
|---|---|---|
| darwin_arm64 | [darwin-arm64.cli.package.zip](https://github.com/ncbi/datasets/releases/download/v18.42.0/darwin-arm64.cli.package.zip) | `26d79a5927d104df8ffcc792394a1c5edc080d520fdabe9287b40bfa50a13152` |
| darwin_x86_64 | [darwin-amd64.cli.package.zip](https://github.com/ncbi/datasets/releases/download/v18.42.0/darwin-amd64.cli.package.zip) | `20690bb9099bae7e1450009bbb79b776d3661fccf90515fe62e9124902c2baa9` |
| linux_x86_64 | [linux-amd64.cli.package.zip](https://github.com/ncbi/datasets/releases/download/v18.42.0/linux-amd64.cli.package.zip) | `3f8ca3d1ec9b5b8ebdd5dc89e927745526ddfb536586033ed33fdf28e1af1b32` |
| linux_arm64 | [linux-arm64.cli.package.zip](https://github.com/ncbi/datasets/releases/download/v18.42.0/linux-arm64.cli.package.zip) | `9729e330cb69ad4c363d5af49284aeaf3e98ef830886393eb9aafcc99f81fb90` |
| windows_x86_64 | [windows-amd64.cli.package.zip](https://github.com/ncbi/datasets/releases/download/v18.42.0/windows-amd64.cli.package.zip) | `cae1232784be72b90de91bf15d6a85d36d851d21108ff4aed8028c1322ee0d59` |

- **Where each sum came from:** upstream publishes no checksum file; GitHub publishes each release asset's `digest: sha256:…`.
- **Recomputed, not copied:** all five zips were downloaded in a clean cloud sandbox and their SHA-256 recomputed with `sha256sum`; each matched GitHub's asset digest. The `darwin-universal` and `linux-arm` (32-bit) packages are not used.
- **Program inside the archive** (listed with `unzip -l` in the same sandbox): each zip holds two files at its root, `datasets` and `dataformat` on macOS and Linux, and `datasets.exe` and `dataformat.exe` on Windows.
- **`asset_pattern`:** left out. The program is `datasets` on four platforms and `datasets.exe` on Windows, and the installer's placeholders have no `.exe` suffix, so no single pattern names both; with no pattern pinned, the node takes the shallowest file named `datasets` (`datasets.exe` on Windows) in the unpacked archive, and refuses the release if two are equally shallow. Per-platform `asset_patterns` could pin each path instead. A scratch check unpacked each real zip with `installer::extract_verified_archive_asset`, naming `datasets` (or `datasets.exe` on Windows): all five resolve to a regular file, and a wrong sum is refused. The zip carries two programs, so a per-platform pattern would have to name `datasets`; the node looks for that name too, never for "the only file".

## Runtime

- argv: `datasets <caller arguments>`, no shell, `execution_locality: any_node`, `os_support`: macos, linux, windows. `mode: cli`, tier `open_source_cli`.
- Commands of the pinned build (`--help`, run in a clean cloud sandbox): `summary`, `download` (`gene`, `genome`, `taxonomy`, `virus`), `rehydrate` and `completion`. None is a server, an updater or a listener, so `blocked_subcommands` is empty. `completion` only prints a script to stdout.
- `blocked_flags` (both are persistent flags cobra accepts after any subcommand; Pill's runner refuses them wherever they appear):
  - `--api-key`: a global flag that would put the member's NCBI key in argv and so in the transcript. A key reaches `datasets` only through `NCBI_API_KEY`, which this manifest does not set (see sign-in).
  - `--gateway-url`: a hidden flag (not in `--help`) that replaces the API base. In a clean cloud sandbox, `datasets summary taxonomy taxon 9606 --gateway-url https://127.0.0.1:9` sent its request to `https://127.0.0.1:9/taxonomy/dataset_report`. Blocked so no call can send NCBI traffic, or a key, elsewhere. Both flags are also named in `safety_notes`.
- `env_overrides`: none. The pinned build carries these variable names (fixed-string search of the `linux-amd64` binary): `NCBI_API_KEY` (the key), `DATASETS_DEBUG` (debug output), `HTTP_NCBI_SID` and `HTTP_NCBI_PHID` (NCBI session and page-hit ids for its request headers) and `L5D_DTAB` (a Linkerd routing override), plus a `NCBI_GATEWAY_URL` string beside the `--gateway-url` flag. Pill passes none of them (a program gets only the profile's variables, the baseline, `env_overrides` and the short safe list), so nothing moves the API base or re-routes requests.
- `--debug` stays allowed: it prints request details to stderr, and no key is ever set for it to show.

## Telemetry, self-updates and listeners

- No telemetry client and no self-update command. The API may send an `X-Datasets-Version-Message` header, which the program prints as a "newer version" notice; it never downloads anything itself.
- **Request headers NCBI always receives (cannot be turned off):** every request carries `X-Datasets-Client: datasets-cli`, `X-Datasets-Client-Version`, `X-Datasets-Client-Os`, `X-Datasets-Client-Arch`, an `Ncbi-Phid` request id generated per run, and **`X-Datasets-Client-Cmd`, the whole command line**, local file names included. Seen with `--debug` in the same sandbox: `X-Datasets-Client-Cmd: summary taxonomy taxon 9606 --debug`. No flag or variable switches this off. It is usage reporting to the service being queried, not third-party telemetry, but it means arguments leave the machine. `safety_notes` tells agents never to put private paths, names or other sensitive text in the arguments.
- `download` and `rehydrate` show progress bars on stderr (`--no-progressbar` hides them). The flag is local to those two commands, so it cannot be pinned in `args`.
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent.
- Advisories: `audit-integrations.mjs --only ncbi-datasets --fail-on-advisory` asks the repository's GitHub security advisories.

## Network, sign-in and profiles

- `permissions.network`: `api.ncbi.nlm.nih.gov`. The pinned build's only API base is `https://api.ncbi.nlm.nih.gov/datasets/v2`. In a clean cloud sandbox, `summary gene symbol BRCA1 --taxon human`, `download genome accession GCF_000005845.2 --dehydrated` and `rehydrate` all worked. The dehydrated package's `fetch.txt` points at `https://api.ncbi.nlm.nih.gov/datasets/fetch_h/…`, and a GET on one of those addresses answers `200` from that host with no redirect. `www.ncbi.nlm.nih.gov` only appears in help-text links.
- `rehydrate` downloads every address listed in a dehydrated package's `ncbi_dataset/fetch.txt` and writes each file to the relative path given beside it. A package NCBI made lists only `api.ncbi.nlm.nih.gov` and paths under `ncbi_dataset/data/`; one from elsewhere could list other hosts or paths. `safety_notes` limits `rehydrate` to packages that `datasets download` made here.
- `auth.flow: none`. Every command works without a key, at NCBI's keyless rate (about 5 requests a second). A member's NCBI API key could later become an optional secret in `NCBI_API_KEY`.
- Profiles: `xdg_env`, `multi_profile: false`. `datasets` keeps no state of its own; it writes the zip it downloads to the working folder (`ncbi_dataset.zip` unless `--filename` is given, replacing a file of that name) and rehydrates into the folder it is given.

## Validation

Run in sandboxes, never on a personal machine:
- `audit-integrations.mjs --offline --require-icons --only <slugs>`, `--offline` over all built-ins, `--self-test`, and `--only <slugs> --fail-on-advisory` (live latest-version, OSV and GitHub advisory lookups).
- `cargo test --locked -p pill-plugin --no-fail-fast`, and a scratch test, run only in the sandbox's throwaway copy: `from_json` plus `check(Some(package_dir), true)`, a JSON round trip, install plans on all five platforms, every real zip through `extract_verified_archive_asset`, and the runner's `check_blocked_flags`. `--api-key` and `--gateway-url` are refused before a subcommand, after one, with `=` and in upper case; `--debug` and ordinary calls pass.

## Known gaps and follow-ups

- Per-platform `asset_patterns` (`datasets` / `datasets.exe`) could pin the program's path in each archive; until then the node finds it by name (see `asset_pattern` above).
- `dataformat` (JSON Lines reports to TSV or Excel) ships in the same zip but is not exposed. Agents can ask `datasets summary … --as-json-lines` and shape the output themselves, or a later manifest can add it once one integration can run two programs.
