# European National Law — integration audit

Audit record for the built-in `dev.pill.european-law` manifest ([pill-plugin.json](pill-plugin.json)), pill.dev Integrations, Legal & Compliance domain, 2026-12-19.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/pill-tech/pill-legal-cli (public, pill.dev's own) |
| License (SPDX) | `MIT` (`LICENSE`): covers the program's code only, never the data it reads (see Source rights) |
| Program | `pill-legal` (Go 1.24, toolchain `go1.27.5`, standard library only: no third-party modules) |
| Pinned version | `0.1.0` (tag `v0.1.0`, annotated tag object `c6bfe07495a5b5851b902a13c7b867848c79d844`, commit `420533a83389e7d0a5637fd7393a40db7b708cdd`, released 2026-12-19) |
| Build | GitHub Actions `ci.yml` run `50469160959` and `release.yml` run `50469385402`, both green on that commit |
| Tag protection | repository ruleset `29969809` refuses deleting, moving or non-fast-forward updates of `refs/tags/v*` |
| Reporting | GitHub Private Vulnerability Reporting is on (see `SECURITY.md`) |
| Why this version | The first and only release. `pill-legal --version` of the pinned build prints `0.1.0`. |

One program serves eleven built-ins, one command group each. This integration pins the `eu-national` group.

## Provenance and checksums

Strategy `github_release`: Pill downloads the platform's file over HTTPS and refuses it unless its SHA-256 matches.

| Platform | Artifact | Bytes | SHA-256 |
|---|---|---|---|
| darwin_arm64 | [pill-legal-v0.1.0-darwin-arm64.tar.gz](https://github.com/pill-tech/pill-legal-cli/releases/download/v0.1.0/pill-legal-v0.1.0-darwin-arm64.tar.gz) | 3,026,138 | `d639b969cff4f485f2ca943f6e68e83e025378d10f28bc0aa8408c49559128cc` |
| darwin_x86_64 | [pill-legal-v0.1.0-darwin-x86_64.tar.gz](https://github.com/pill-tech/pill-legal-cli/releases/download/v0.1.0/pill-legal-v0.1.0-darwin-x86_64.tar.gz) | 3,303,560 | `2144daa60264361d78e9389e54e468570ae9e05a0a8d593ab7ecc816351598bd` |
| linux_x86_64 | [pill-legal-v0.1.0-linux-x86_64.tar.gz](https://github.com/pill-tech/pill-legal-cli/releases/download/v0.1.0/pill-legal-v0.1.0-linux-x86_64.tar.gz) | 3,250,254 | `44a198a31572142dc3e8972793215028677bf03f7809e245466e2d9c64b4d737` |
| linux_arm64 | [pill-legal-v0.1.0-linux-arm64.tar.gz](https://github.com/pill-tech/pill-legal-cli/releases/download/v0.1.0/pill-legal-v0.1.0-linux-arm64.tar.gz) | 2,919,158 | `dd67895cc4917a90abc11962cf36e13f806129d68e5d4d1ede02e37ba469a423` |
| windows_x86_64 | [pill-legal-v0.1.0-windows-x86_64.zip](https://github.com/pill-tech/pill-legal-cli/releases/download/v0.1.0/pill-legal-v0.1.0-windows-x86_64.zip) | 3,326,480 | `27698e621e30d5bdb595290689c0d1c9425d6b49ea62de52f4a981f75cd70e5e` |

- **Where each sum came from:** the release's `SHA256SUMS.txt` (`b2f403fc987a51901aca67487687fedfb0d35d348a6425af81631d34ff4d0793`, 519 bytes) and GitHub's own `digest: sha256:…` for each asset. Both agree.
- **Recomputed, not copied:** all five archives were downloaded in a clean cloud sandbox and each SHA-256 recomputed with `sha256sum`; every one matched both sources.
- **Program inside the archive:** each archive holds one folder, `pill-legal/`, with `LICENSE`, `README.md`, `SECURITY.md` and the program: `pill-legal/pill-legal` (mode `0755`) in the four tar.gz archives and `pill-legal/pill-legal.exe` in the Windows zip.
- **`asset_pattern`:** `pill-legal/pill-legal`, with `asset_patterns.windows_x86_64` `pill-legal/pill-legal.exe`, so the installer reads exactly that file on each platform.
- **Shared program:** all eleven `pill-legal` built-ins pin this identical `install` block, so connecting one never swaps the version another runs.

## Runtime

- argv: `pill-legal eu-national <caller arguments>`, no shell, `execution_locality: any_node`, `os_support`: macos, linux, windows. `mode: cli`, tier `open_source_cli`.
- `runtime.args` pins the command group `eu-national` ahead of every caller word, so a call can never reach another group, the global `--help` or `--version`, or another integration's hosts.
- `capability_tiers: ["read_only"]` and `tier_subcommands.read_only`: `search`, `get`, `list`. Every call must start with one of these; anything else is refused before the program starts. Every command of the group only reads.
- Flags: the program accepts only each command's declared flags (`--flag value` or `--flag=value`) and refuses any other with a usage error (exit `2`). It has no URL, host, proxy, output-file, raw-query or config flag, so `blocked_flags` is empty.
- `env_overrides`: none. The program reads `XDG_CACHE_HOME` (falling back to the OS cache folder) and nothing else from the environment; it ignores `HTTPS_PROXY` and other proxy variables.
- Exit codes: `0` ok, `1` internal, `2` usage, `3` network or policy, `4` upstream refusal (403, 429, challenge, empty 202), `5` parse or size limit, `6` not found. Output is one JSON envelope on stdout (country, authority, kind, official URL, language, citation, version, effective date, retrieval time, rights notice, caveats, data); errors are JSON on stderr.

Quick examples, each checked against the read-only allowlist:

- `pill-legal eu-national get --country de gg --section "Art 1"`
- `pill-legal eu-national get --country es BOE-A-1978-31229`
- `pill-legal eu-national search --country at ABGB`
- `pill-legal eu-national get --country fi 1999/731 --lang swe`
- `pill-legal eu-national list --country ie --limit 5`

## Telemetry, self-updates and listeners

- No telemetry, analytics or crash reporting: the source (standard library only) was searched for each, and `SECURITY.md` states none is sent.
- No self-update, update check or plugin loading: a new version is a reviewed manifest change.
- No listener of any kind: the program only makes outbound requests and exits.
- No TLS-weakening variable is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent.
- Advisories: `audit-integrations.mjs --only european-law --fail-on-advisory` asks the repository's GitHub security advisories.

## Network, sign-in and profiles

- `permissions.network`: `data.bka.gv.at`, `ogd.ris.bka.gv.at`, `www.gesetze-im-internet.de`, `www.rechtsprechung-im-internet.de`, `www.boe.es`, `data.riksdagen.se`, `api.lovdata.no`, `www.retsinformation.dk`, `opendata.finlex.fi`, `api.sejm.gov.pl`, `www.irishstatutebook.ie`, `api.oireachtas.ie`. These are exactly the hosts `SECURITY.md` lists for the `eu-national` group, compiled into the program; no flag, variable or file can add one.
- Enforced in the program: HTTPS on port 443 only; the host allowlist checked when each address is built and again on every redirect (at most 3, same host only); no URL credentials, IP-literal hosts, or private, loopback, link-local, CGNAT or cloud metadata addresses (checked on the resolved socket address).
- Read-only: HTTP GET only, for every request this group makes.
- What is sent: only the identifiers and search terms of the call, plus a fixed `User-Agent: pill-legal/0.1.0 (+https://github.com/pill-tech/pill-legal-cli)`. No cookies, credentials or keys. Identifiers are validated against strict patterns; free text is length-limited, refused with control characters, and placed only in URL-encoded parameters or escaped literals.
- Rate limits: one request in flight per origin, and at least 5 seconds (the program's default) between request starts for the `eu-national` group, as compiled into `v0.1.0`. The spacing is shared across processes with the same cache (Profiles, below) through `$XDG_CACHE_HOME/pill-legal/ratelimit/<origin>.json`: each call takes a brief `<origin>.lock` (treated as stale after 10 seconds), reserves its start, and releases the lock before it waits or sends. `Retry-After` is honored up to one hour; 403, 429, challenges and empty 202 fail closed with no retry or bypass.
- Parser limits: responses at most 64 MiB on the wire and 128 MiB unpacked with a 200× ratio guard; ZIP at most 2,000 entries; XML strict, with no DTD or entities, depth at most 256; spreadsheets read without evaluating formulas or opening macros.
- `auth.flow: none`: every source is public and needs no account or key.
- Profiles: `xdg_env`, `multi_profile: false`. The program's cache and rate-limit state live under `$XDG_CACHE_HOME/pill-legal`, which Pill sets on every platform (the program reads `XDG_CACHE_HOME` first on macOS and Windows too), with `0700` folders and `0600` files. Since 2027-01-02 it is one of two, each kept from one run to the next: runs on this machine have one no call from another machine or a sandbox reads or writes, and those calls have the profile's own `cache` folder, with every other folder of theirs empty and gone with the run. The program checks a saved download only against the hash saved beside it, so one cache for both let such a call choose what a later run on the machine itself answers. Before each run the node carries the two times in `ratelimit/<origin>.json` (when the last request started, and until when the source said not to ask again) from the other cache, the later of each, for the hosts in `permissions.network` alone: nothing else, never through a link, and no time further off than the program itself would write. So the spacing holds across both, but for a run on the machine and a call from elsewhere that overlap: each finds the other's requests only at its next run. Such a call can still make the machine's own runs wait, or be refused, for up to an hour at a time, and again for as long as such calls are made. The node's first start that does this moves what it finds in the profile, all but that `cache` folder, to `integrations/set-aside/european-law-<id>` in its data, and never deletes it; a folder with no file in it is deleted instead. What runs on this machine had downloaded is downloaded once more. This group keeps bulk downloads there too (Germany's statute and court indexes), with SHA-256 integrity checks and atomic renames.

## Source rights and scope

- **Scope:** Austria, Germany, Spain, Sweden, Norway, Denmark, Finland, Poland and Ireland, at differing depth. Not EU-level law, not the other 19 member states.
- **Rights:** Per country: Austria RIS under CC BY 4.0 with attribution; Germany's official texts free under UrhG §5, editorial additions excluded; Spain's BOE reuse with credit, link, update date and an informational-only label for consolidated text; Sweden's Riksdagen open data with source credit; Norway's Lovdata public data under NLOD 2.0 (gazette inventory only, no subscription endpoints); Denmark's statutes exempt under §9 of its copyright act, independent contributions excluded; Finland's legislation under §9 of its copyright act, commentary and translations excluded; Poland's official normative acts under art. 4 of its copyright law, without relicensing the database; Ireland's eISB and Oireachtas data under PSI / CC BY 4.0 with its exclusions, keeping bill, enacted and revised text apart.
- The MIT licence covers only the program. Each response carries the source's `rights_notice`. Nothing is bundled, mirrored, republished or used for training, and no government endorsement is implied.
- Not legal advice. Consolidated and translated texts are informational; the official gazette or register is authoritative.
- US court records stay with CourtListener (`dev.pill.courtlistener`); this integration returns none.

## Validation

Run in clean cloud sandboxes:
- All five release archives downloaded and checked against the pinned sums; the Linux x86_64 archive unpacked at `pill-legal/pill-legal`, `--version` printing `0.1.0`, and a live call (`pill-legal eu-national get --country es BOE-A-1978-31229`) returning a JSON envelope from the official source.
- `audit-integrations.mjs --self-test`, `--offline --require-icons`, and `--only <slugs> --fail-on-advisory` (live release and advisory lookups).
- `cargo test -p pill-plugin` suites for the manifests: the Rust validator, the exact install plan on all five platforms, the read-only allowlist (each quick example runs; other groups, unknown commands and the global flags are refused) and the outbound hosts.

## Known gaps and follow-ups

- No numeric rate limit is published for most sources; the program's 5-second default applies wherever none is.
- Sources can change formats or editions without notice; a changed format fails closed (exit `5`) rather than returning partial text.
