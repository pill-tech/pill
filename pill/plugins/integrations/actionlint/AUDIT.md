# actionlint: audit

Audited 2026-12-18. Sums computed and every check below run in a clean cloud sandbox.

| | |
|---|---|
| Upstream | https://github.com/rhysd/actionlint |
| License | `MIT` (`LICENSE.txt`) |
| Program | `actionlint` (open_source_cli, runtime `cli`), shown as "Workflow File Checks" |
| Pin | `github_release` at exactly `v1.7.12` (published 2026-03-30), `no_auto_update: true` |
| Auth | `none` |
| Category | `software_cloud` / `code` |

## Provenance

GitHub release `v1.7.12`. Each sum was computed over the downloaded archive and is identical to the release's `actionlint_1.7.12_checksums.txt`.

| File | SHA-256 |
|---|---|
| `actionlint_1.7.12_darwin_arm64.tar.gz` | `aba9ced2dee8d27fecca3dc7feb1a7f9a52caefa1eb46f3271ea66b6e0e6953f` |
| `actionlint_1.7.12_darwin_amd64.tar.gz` | `5b44c3bc2255115c9b69e30efc0fecdf498fdb63c5d58e17084fd5f16324c644` |
| `actionlint_1.7.12_linux_amd64.tar.gz` | `8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8` |
| `actionlint_1.7.12_linux_arm64.tar.gz` | `325e971b6ba9bfa504672e29be93c24981eeb1c07576d730e9f7c8805afff0c6` |

Each archive holds the binary at its root (`asset_pattern: "actionlint"`), beside `LICENSE.txt`, `README.md`, `docs/` and `man/`. `actionlint -version` reports `1.7.12`.

## What was run

With networking removed entirely (`unshare -rn`), in a Git repository holding one workflow with three planted mistakes:

- `actionlint -oneline` exits 1 and reports the unknown runner label `ubuntu-latst`, `github.event.pull_request.title` used directly in a `run:` script ("potentially untrusted ... pass it through an environment variable"), and the undefined input `node-versio` on `actions/setup-node@v4`.
- `actionlint -format '{{json .}}' .github/workflows/ci.yml` prints the same three as JSON.

## Telemetry, updates and network

No telemetry, no update check and no self-update command, and no network use: action metadata for popular actions is built into the binary.

## External programs

actionlint runs `shellcheck` and `pyflakes` from `PATH` on `run:` scripts when they are installed. `-shellcheck` and `-pyflakes` choose another program to run for them, so both, in their `-` and `--` spellings, are refused at every level.

## Levels

- **Read-only**: lint only. `-init-config` (and `--init-config`), which writes `.github/actionlint.yaml`, is refused.
- **Standard**: lint, and `-init-config`.

actionlint has no subcommands, and reads every word after its first file as another file, so its flags come first. A level's
list (`runtime.tier_subcommands`) reads the first word alone and takes no leading flag, so none can hold it: a Read-only
grant runs actionlint only on a profile whose own level is Read-only.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable, `permissions.public_webhook` is absent, and there are no triggers.
- No TLS downgrades: no variable is set.

## Windows (added 2026-12-27)

`windows_x86_64` is [actionlint_1.7.12_windows_amd64.zip](https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_windows_amd64.zip), SHA-256 `6e7241b51e6817ea6a047693d8e6fed13b31819c9a0dd6c5a726e1592d22f6e9`, computed over the download and equal to the one its publisher gives. The program is `actionlint.exe`. It imports no Visual C++ runtime (`objdump -p`), which a clean Windows lacks. Pill installs it in its version's folder and runs it from there; `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP` and `TMP` are the profile's own folders, as `HOME` is on Linux. There is no build for Windows on Arm here.

Run on Windows 11 on 2026-12-27, as a standard user on a PC without the Visual C++ runtime: Pill installed it and it started. `actionlint -version` ran through Pill, called from another machine; no workflow file was checked.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned v1.7.12 in an empty folder: with no file named, actionlint reports no project in any parent folder; `-init-config` fails the same way; and a `*.yml` word is read literally (no shell expands it). The quick examples name each workflow file by absolute path.
