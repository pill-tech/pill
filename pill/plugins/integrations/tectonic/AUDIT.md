# Audit: Tectonic (`dev.pill.tectonic`)

Audited 2026-12-18. Every check ran in a clean cloud sandbox (Linux x86_64).

## Upstream

| | |
|---|---|
| Repository | https://github.com/tectonic-typesetting/tectonic |
| License (SPDX) | `MIT` (its `LICENSE` at tag `tectonic@0.17.0`: "Tectonic is licensed under the MIT License. Elements of the system from which it is derived are licensed under an extremely wide variety of open-source licenses.") |
| Program | `tectonic` |
| Pinned version | `0.17.0` (release `tectonic@0.17.0`, 2026-07-27; the latest `tectonic@` release at audit, the `continuous` pre-release aside) |
| Install | `github_release`: Pill downloads the platform's archive over HTTPS and refuses it unless its SHA-256 matches |

## Pinned artifacts

Each sum is the `digest` GitHub publishes for the release asset; the Linux x86_64 archive was downloaded again in the sandbox and `sha256sum -c` passed. The program sits at each archive's root.

| Platform | File | SHA-256 |
|---|---|---|
| darwin_arm64 | `tectonic-0.17.0-aarch64-apple-darwin.tar.gz` | `a3f1cac7c5678f01661a92212f58480ae3b0634115d880dbc59e2953ded45667` |
| darwin_x86_64 | `tectonic-0.17.0-x86_64-apple-darwin.tar.gz` | `7c90ef5b6ddb1eb1937e4337add5237b79338e4b9676459fa91187d24d6cdf80` |
| linux_x86_64 | `tectonic-0.17.0-x86_64-unknown-linux-musl.tar.gz` | `8533d07f9ccbd7a65824b9e0459041bca34af1eb33daba48f59215593753a3b7` |
| linux_arm64 | `tectonic-0.17.0-aarch64-unknown-linux-musl.tar.gz` | `b10954a95404f3ab2328d2fa59a5ebab8e657f893fab096f98be8db7c0c979b8` |
| windows_x86_64 | `tectonic-0.17.0-x86_64-pc-windows-msvc.zip` | `f61ce51f0b0ade1015b7de7ef368541c5424e9756ecbd0d7af97d6d48030845f` |

The release's tag holds an `@`, so the addresses carry it as `%40` (`.../releases/download/tectonic%400.17.0/...`). Linux uses the static musl builds.

## Live run on a generated fixture

A fixture `paper.tex` (article class, `amsmath`, an equation and one `\cite`) with a one-entry `refs.bib`:

- `tectonic --keep-logs paper.tex` with an empty cache: wrote `paper.pdf` (21,958 bytes, `%PDF-1.5`) and `paper.blg` (BibTeX ran) in 70 s, most of it the first package download.
- `tectonic --only-cached paper.tex` then built again from the cache alone.
- **Hosts reached** (every HTTPS connection, logged by a local CONNECT proxy): `relay.fullyjustified.net:443` and `data1b.fullyjustified.net:443` only. `relay.fullyjustified.net` redirects the default bundle to `data1b.fullyjustified.net`. Both are in `permissions.network`.
- The cache lives under `XDG_CACHE_HOME/tectonic` (formats, bundle hashes and data) on Linux. On macOS and Windows Tectonic asks for its cache elsewhere (`crates/io_base/src/app_dirs.rs`), so the manifest names that same folder on every system with `TECTONIC_CACHE_DIR` (`profiles.extra_dir_envs`, `cache/tectonic`). So each profile keeps its own, and in it runs on this machine and calls from elsewhere each theirs: a format file is a memory image the engine loads, and a class file put there was typeset with by the next run (tested on Linux). Since 2027-01-02 that cache is all a call from elsewhere keeps: every other folder it is given is the run's own, empty and gone with it. The node's first start that does this moves what it finds in the profile, all but the `cache` folder of the calls from elsewhere, to `integrations/set-aside/tectonic-<id>` in its data, and never deletes it; a folder with no file in it is deleted instead.

## Shell escape

A fixture whose first line runs `\immediate\write18{touch <absolute path>}`, checked by whether the file appears:

| Run | Shell command ran |
|---|---|
| `tectonic sx.tex` | no (off by default) |
| `tectonic -Z shell-escape sx.tex` | **yes** |
| `TECTONIC_UNTRUSTED_MODE=1 tectonic -Z shell-escape sx.tex` | no |
| `tectonic --untrusted -Z shell-escape sx.tex` | no |
| `tectonic -X build`, project `Tectonic.toml` with `shell_escape = true` | **yes** |
| `TECTONIC_UNTRUSTED_MODE=1 tectonic -X build`, same project | no: the log says `runsystem(touch ...)...disabled.` |

A document's own project file can turn shell escape on, so the caller's flags alone are not enough to keep it off. `TECTONIC_UNTRUSTED_MODE=1` holds it off for every run, whatever the document, its `Tectonic.toml` or the flags say; `-Z` is blocked as well.

## What untrusted mode does not cover

`TECTONIC_UNTRUSTED_MODE` turns off shell escape and extra search paths only (`crates/bridge_core/src/lib.rs` 809-829). TeX's own file access stays:

- **Writes.** `\openout` passes its name through unchecked (`crates/engine_xetex/xetex/xetex-shipout.c` 1755-1761), `normalize_tex_path` keeps absolute and `..` names (`crates/bridge_core/src/lib.rs` 528-532), and on success `write_files` writes each written file to `root.join(name)` (`src/driver.rs` 1528, 1644), where an absolute name replaces the root.
- **Reads.** `\input{/an/absolute/path}` is allowed (`src/driver.rs` 1190).

**Probe** (clean cloud sandbox, 2026-12-19, `TECTONIC_UNTRUSTED_MODE=1`):
- A one-page document holding `\immediate\openout9=/tmp/pill-probe.txt` and `\immediate\write9{written by a document}` compiled normally, and `/tmp/pill-probe.txt` then held `written by a document`.
- A document holding `\input{<absolute path of a file outside the folder>}` compiled, and the file's line appeared in the PDF's text.

So the integration is offered at **Standard only** (`capability_tiers: ["standard"]`), and its setup note, tip and first safety note say that a document can read and write any file the member can: compile only trusted sources.

## Other ways in

- **`-X <name>`** runs `tectonic-<name>` from `PATH` when `<name>` is not a built-in command (`v2cli/mod.rs` 193-194, 244-260), as cargo does. A call from another machine or a sandbox can only execute the program and the helpers its manifest allows, so such a program is refused there; on the member's own machine it runs what is installed.
- **`-X bundle create`** runs `patch` as a bundle spec file says (`bundle/mod.rs` 69-71, `select/picker.rs` 183): blocked (`["bundle", "create"]`).
- **`Tectonic.toml` `bundle`.** On `-X build`, a project's own `Tectonic.toml` can name any bundle (`src/docmodel.rs` 92-103), which the `-b`/`--bundle` block does not reach. `permissions.network` still lists only the default bundle's hosts.

## Runtime

- argv: `tectonic <caller arguments>`, no shell, `any_node`, macOS, Linux and Windows.
- `env_overrides`: `TECTONIC_UNTRUSTED_MODE=1` (the variable is in the binary; it turns on the same untrusted mode as `--untrusted` for every run, V1 and `-X` alike).
- `blocked_subcommands`: `watch` (`tectonic -X watch` never exits) and `bundle create` (above).
- `blocked_flags`: `-Z` (unstable options, among them `shell-escape`, `shell-escape-cwd` and `search-path`), `-b` and `--bundle` (another bundle address or path on the command line), `-w` and `--web-bundle` (the older spelling of the same).
- `capability_tiers`: `["standard"]` (above).
- No telemetry and no self-update in Tectonic 0.17.0.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned 0.17.0 in an empty folder: `tectonic -X build` fails with "could not find `Tectonic.toml` in ... or any parent directory" and takes no folder flag. Its quick example is gone, and a safety note points agents at `tectonic -X compile` on the main file by absolute path.
