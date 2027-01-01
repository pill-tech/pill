# QPDF: audit

Audited 2026-12-13, pin moved to 12.4.4 on 2026-12-30. Sums computed in a clean cloud sandbox.

| | |
|---|---|
| Upstream | https://github.com/qpdf/qpdf |
| License | `Apache-2.0` |
| Program | `qpdf` (open_source_cli, runtime `cli`) |
| Pin | `brew_fallback` `qpdf` at `12.4.4` or later (Homebrew installs its formula's current release; as it installs, at Connect, the node holds the version of the Homebrew keg its program runs from to the pin as the oldest taken; see Known gaps for a machine connected before), `no_auto_update: true` |
| Auth | `none` |
| Category | `accounting_legal` / `legal` |

## Provenance

qpdf 12.4.4 (GitHub release published 2026-12-20), installed through Homebrew's `qpdf` formula, which builds exactly that release.

| File | SHA-256 |
|---|---|
| `qpdf-12.4.4.tar.gz (source, the Homebrew formula's url)` | `a01a144904e591f075ffb9e9e559efb52996279badd88ac46d662d3bbc5e36ef` |
| `qpdf-12.4.4-bin-macos-arm64.zip` | `135c637c7219a18d246360b31c4fde0d6bafb618efab39a19e9fa205bdfad1eb` |
| `qpdf-12.4.4-bin-macos-x86_64.zip` | `4f0619fcb8acf8554034b1d7bfc9fd569cdca89d93beb393f257d88fba0e8472` |
| `qpdf-12.4.4-bin-linux-x86_64.zip` | `97a6a97d983827e9e89694b02936c41bd832af0646a7dd0058825cb4f6da4f04` |
| `qpdf-12.4.4-bin-linux-aarch64.zip` | `4c727247c38776f1ba154322542e6c5f6b083a3dbfcbf61863d7fd3b570e328c` |

All five were downloaded and hashed in the sandbox, and match upstream's signed `qpdf-12.4.4.sha256` (its signature was not checked) and GitHub's asset digests. The source tarball's is also the Homebrew formula's.

## Advisories: why 12.4.4 (2026-12-30)

12.4.4 fixes nine advisories that cover 12.4.3: one critical, `GHSA-m6gh-7c39-8qc3` (heap use-after-free reading a damaged file with recovery off), and eight high: `GHSA-944v-4qhg-2g4m` (`--replace-input` followed a planted symlink), `GHSA-3pf6-p758-8f9x`, `GHSA-3v42-h8mj-8q3h`, `GHSA-47qh-g4mq-h42h`, `GHSA-5fxp-mr4w-mq79`, `GHSA-qm2v-vcc2-w352`, `GHSA-rqp2-c7cw-rpm7` and `GHSA-xp7q-h22f-3xq8`. None published covers 12.4.4.

- Homebrew's formula is at 12.4.4, with bottles for Apple silicon and for Linux (x86_64 and arm64). The pin is the oldest version taken when QPDF is connected: a machine still on 12.4.3 is refused at Connect until `brew upgrade qpdf`. One connected before the pin moved is not checked again and keeps running 12.4.3 until someone upgrades it there (see Known gaps).
- `qpdf --help=all` is the same in 12.4.3 and 12.4.4: no option is new.
- Run on upstream's 12.4.4 Linux x86_64 build: `--check`, a merge, a page pick, `--json`, encrypt and `--decrypt`, `--split-pages` and `--replace-input` all worked. The merge opened the PDFs it was given and nothing else in its folder.

## Telemetry

None. qpdf is a C++ library and tool with no network code.

`env_overrides`: none needed. pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies.

## Updates

No self-update command exists.

## Network

None.

## Credentials

`none`.

## Blocked subcommands

None needed.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable through allowed commands, `permissions.public_webhook` is absent, and there are no triggers.
- No TLS downgrades: no `*_VERIFY_SSL`, `NODE_TLS_REJECT_UNAUTHORIZED`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes ask for confirmation only where the upstream action is destructive or reaches other people.

## Known gaps and design notes

- **Why `brew_fallback` and not `github_release`:** upstream's binary zips put `bin/qpdf` beside a shared `lib/libqpdf` it links against, but the installer stages one program file from an archive, so a staged `qpdf` could not find its library. The Linux AppImages are single files but need FUSE. Homebrew (macOS and Linuxbrew) installs its formula's current release, 12.4.4 at this audit, and at Connect pill refuses an older one. There is no checksum pin on this path, as the guide says.
- **The version is checked at Connect only.** `check_brew_keg` runs in the node's install step (`crates/node/src/integrations.rs`), not before each run. The hub's reconciler, which moves connected machines to a new pin, leaves `brew_fallback` out on purpose (`MANAGED` in `crates/hub/src/integrations/reconcile.rs`): Homebrew's programs are installed for the whole machine, not Pill's to move. So a machine already connected is neither upgraded nor checked again when the pin moves: run `brew upgrade qpdf` on it to get the fixes above. On a machine without Homebrew, a `qpdf` already on the `PATH` is taken as it is, its version not checked at all (`without_brew`).
- Homebrew has bottles for Apple silicon macOS and Linux only; Intel Macs build from source, and Linux nodes need Homebrew, or a `qpdf` already on the `PATH` (see above). The setup note names Homebrew alone.

## Levels (`runtime.capability_tiers`)

Standard alone. QPDF writes the outfile named positionally (`qpdf in.pdf out.pdf`), `--split-pages` writes a file per page, `--replace-input` overwrites, `--json-stream-data=file` writes stream files, and an `@argfile` hides any of these from the argv check. Inspection options (`--check`, `--json`, `--show-*`) are flags, which `runtime.tier_subcommands` cannot list, so there is no Read-only level.

## Working folder (`runtime.run_folder`: `thread`)

A call on the thread's own machine starts in the thread's folder, so relative names in the examples work and what the tool writes is kept. It is not confined there, as before: it could always be given any full path. What is new is what it finds where it starts. Traced on 2026-12-26 (`strace -f -e trace=%file`, Linux x86_64, in a folder of its own): `qpdf --empty --pages a.pdf b.pdf -- m.pdf` opened the three PDFs it was given, nothing else there.

## Arguments read from a file or stdin (2026-12-22)

Package `0.2.1`. QPDF reads more arguments from a file named after an `@` (`QPDFArgParser`), one per line, and from its standard input for `@-`. A call's stdin could so carry any word, including a host path that a call from another machine is refused on the command line (`/Users/...`, `../x`), for an input or an output. `runtime.blocked_arg_prefixes: ["@"]` refuses any word, or a value after `=`, that starts with `@`, for every caller, before QPDF starts. A file whose name starts with `@` is named `./@name`. `--password=p@ss` still runs: only a value starting with `@` is refused.

- Checked (a clean cloud sandbox, QPDF 11.9.0, Ubuntu's; the pinned release line, 12.4, keeps the same `@file` and `@-` reader): `qpdf @rsp`, `qpdf @-` and `qpdf @/dev/stdin` with `--version` in the file or on stdin each print the version, and a bogus `@name` does not. `--job-json-file=-` does not read stdin (it opens a file named `-`).
- **Any standard input** is refused (`runtime.deny_stdin`), on the hub and again on the node. A job file names any input and output, and `--job-json-file=/dev/stdin` reads one from stdin (checked on upstream's 12.4.4 Linux x86_64 build, 2026-12-31: it wrote the output the piped job named). A call from another machine was already refused the word `/dev/stdin` as a host path; `file:///dev/stdin`, which such a call may otherwise be given, is no path QPDF opens, and is refused now too. The cost: `--password-file=-`, which reads a password from stdin, no longer runs. Name a file, or pass `--password=`.
- Regression tests: `crates/plugin/tests/response_file_expansion.rs`; the stdin refusals in `pill-hub` (`a_cli_that_denies_stdin_takes_none_at_any_level`, `a_proxied_qpdf_call_reads_no_job_from_stdin`).
