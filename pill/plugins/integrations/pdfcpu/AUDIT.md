# PDF Print Check (pdfcpu): audit

Audit record for the built-in `dev.pill.pdfcpu` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-18. Every check below ran against the release binaries in a clean Ubuntu 24.04 cloud sandbox.

| | |
|---|---|
| Upstream | https://github.com/pdfcpu/pdfcpu |
| License | `Apache-2.0` (the repository's `LICENSE.txt`, shipped in every archive; GitHub's license API agrees) |
| Program | `pdfcpu`, one static Go binary |
| Pin | `github_release` `0.16.4` (tag `v0.16.4`, commit `0f5ac76def20e130ab8ffbf39d378613ff71ff91`, published 2026-10-27), `no_auto_update: true` |
| Auth | `none` |
| Catalog | `files_documents` / `pdfs_conversion`, read as **PDF Print Check**, beside PDF Split & Merge (QPDF) |

## Why this program

The catalog already splits, merges and repairs PDFs (QPDF), makes scans searchable (OCRmyPDF) and compares versions (diff-pdf). What it lacked is a print preflight: whether a file is valid PDF, what its trim, bleed, crop and media boxes are on every page, which fonts are embedded and which are not, and which images it carries. pdfcpu answers each of these from one small binary with no runtime dependencies, under Apache-2.0, and also sets boxes, crops and resizes when a printer asks for it.

## Provenance and checksums

Strategy `github_release`: Pill downloads the platform's archive over HTTPS and refuses it unless its SHA-256 matches.

| Platform | Artifact | SHA-256 |
|---|---|---|
| darwin_arm64 | [pdfcpu_0.16.4_Darwin_arm64.tar.xz](https://github.com/pdfcpu/pdfcpu/releases/download/v0.16.4/pdfcpu_0.16.4_Darwin_arm64.tar.xz) | `1e6232848fcb3d13060e3e8f5d95c4fdd6334cd66a7a547f5f451ca6dc5459d0` |
| darwin_x86_64 | [pdfcpu_0.16.4_Darwin_x86_64.tar.xz](https://github.com/pdfcpu/pdfcpu/releases/download/v0.16.4/pdfcpu_0.16.4_Darwin_x86_64.tar.xz) | `5b0d83326a7e70cbf4feca4df14f90a2066527a4a6b50e80a7276f6d4fbc1702` |
| linux_x86_64 | [pdfcpu_0.16.4_Linux_x86_64.tar.xz](https://github.com/pdfcpu/pdfcpu/releases/download/v0.16.4/pdfcpu_0.16.4_Linux_x86_64.tar.xz) | `3271fdd66f4ec32f5a6282f85630f83b92e98d4db7e407cc0f56d9b543f63ecd` |
| linux_arm64 | [pdfcpu_0.16.4_Linux_arm64.tar.xz](https://github.com/pdfcpu/pdfcpu/releases/download/v0.16.4/pdfcpu_0.16.4_Linux_arm64.tar.xz) | `8625744a60b5f008183822e194a376ea920a3df67f283f8f1afb1677a36d0101` |
| windows_x86_64 | [pdfcpu_0.16.4_Windows_x86_64.zip](https://github.com/pdfcpu/pdfcpu/releases/download/v0.16.4/pdfcpu_0.16.4_Windows_x86_64.zip) | `faf6c51d6f54d96a8c1ad5beee02143460b8ae97bd9630cbab1a253adaa43558` |

- **Where each sum came from:** the release's own `checksums.txt` (GoReleaser). Every line matches the SHA-256 digest GitHub reports for the asset. The Linux x86_64 archive was downloaded and checked with `sha256sum -c` against `checksums.txt`: `OK`.
- **Program inside the archive:** `pdfcpu_0.16.4_<Platform>/pdfcpu`, beside `LICENSE.txt` and `README.md`. The installer finds it by `binary_name`, so no `asset_pattern` is needed.
- `pdfcpu version -v` on the downloaded binary: `version: 0.16.4`, `commit: 0f5ac76d`, `go: go1.27.3`.
- The release also ships a CycloneDX SBOM per archive (`*.sbom.json`) and 32-bit and wasm builds, which are not offered here.

## Runtime

- argv: `pdfcpu --offline --conf <profile folder> <caller arguments>`. No shell.
- **Offline, always.** `runtime.args` pins `--offline` (`-o`, "disable http traffic", a global flag). pdfcpu has three network paths, all behind that switch in `v0.16.4`: link checking during `validate --links` (`pkg/pdfcpu/validate/link_http.go`), remote images in `create` and stamps (`pkg/pdfcpu/primitives/imageBoxHTTP.go`), and certificate revocation lookups (CRL and OCSP) in `signatures validate` (`pkg/pdfcpu/sign/revocation_http.go`). With the flag set, `validate --links` reports "assessing URIs offline.." and passes. A caller can never turn it back off: `--offline` and `-o` are in `blocked_flags`, so `--offline=false` is refused (the pinned word is the manifest's own and is never refused).
- **Config folder per profile.** pdfcpu keeps `config.yml`, a certificate folder and a font cache under its config directory, by default the operating system's user config folder (on macOS, `~/Library/Application Support`, where XDG variables do not reach). `profiles.isolation` is `config_dir_flag` with `--conf`, so Pill passes the profile's own folder on every run. A run with `--conf <folder>` created `<folder>/pdfcpu/config.yml`, `certs/` and `fonts/Roboto-Regular.gob` and wrote nothing in the home folder. `--conf` is refused from callers (implicitly, as the profile flag) and so is its short form `-c`. Since 2027-01-01 a call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, and `--conf` names that one. It is given a copy of the profile's `pdfcpu/config.yml`, `pdfcpu/fonts` and `pdfcpu/certs` (a file, and two folders of plain files with any ordinary name, at most 64 MiB and 4,096 files and folders; a link, a hard link or more than that refuses the call and says what to remove), so the fonts and certificates installed on the machine itself work from elsewhere, and what it installs or changes is lost with it: a certificate it left would be trusted by later signature checks. The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/pdfcpu-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted: install again the fonts and certificates you need (`pdfcpu fonts install`, `pdfcpu certificates import`), on the machine itself. Removing the profile deletes its part of it too.
- **Overwrites need `--force`.** In `0.16.x`, writing over an existing output file is refused ("refusing to overwrite existing file … Use --force to overwrite.", exit 1) unless `--force` is passed. Several commands still rewrite the input itself when no output file is named (`optimize in.pdf` rewrote `in.pdf`, exit 0); the safety notes say so.
- **Levels.** `capability_tiers`: `read_only` and `standard`.
  - `read_only` may run only what reads: `validate`, `info`, the `list` subcommand of `boxes`, `images`, `fonts`, `annotations`, `attachments`, `bookmarks`, `form`, `keywords`, `properties`, `pagelayout`, `pagemode`, `viewerpref`, `portfolio` and `permissions`, plus `signatures validate`, `certificates list`, `paper`, `selectedpages`, `version` and `help` (`runtime.tier_subcommands.read_only`). pdfcpu uses Cobra without prefix matching, so an abbreviated command name is not a way around the list. `--force` is refused at this level too.
  - `standard` may also change files: add or remove boxes, crop, resize, stamp, watermark, optimize, merge, split, encrypt and decrypt.
- **Post-install check:** `test_args` is `version`.

## Telemetry, self-updates and listeners

- No telemetry: the source has no analytics client, and with `--offline` no HTTP client runs at all.
- No self-updater, and no command that downloads code.
- No listener, no webhook: the manifest has no `triggers`; `permissions.network` is empty.
- No TLS-weakening variable is set.

## Checks run

On the release binary, against a generated one-page A4 PDF with a trim box inset by 9 points:

| Command | Result |
|---|---|
| `pdfcpu --offline --conf <dir> validate --mode strict sample.pdf` | `validation ok`, exit 0 |
| `pdfcpu validate bad.pdf` (seven bytes of garbage) | `read context: xref table: no header version available`, exit 1 |
| `pdfcpu boxes list sample.pdf` | MediaBox 595 × 842, TrimBox (9, 9, 586, 833) 577 × 824, BleedBox and CropBox listed per page |
| `pdfcpu info --fonts sample.pdf` | `Helvetica  Type1  Built-in  Embedded: false`: the unembedded font a print shop would flag |
| `pdfcpu info --json sample.pdf` | page count, sizes, version 1.7, `encrypted: false` |
| `pdfcpu images list sample.pdf` | `0 images available` |
| `pdfcpu validate --links sample.pdf` (offline) | "assessing URIs offline..", `validation ok` |
| `pdfcpu optimize s.pdf s2.pdf` twice | first writes, second refused without `--force` (exit 1), passes with it |

## Known gaps

- PDF/X and PDF/A conformance (output intents, ICC profiles, transparency) is not checked: pdfcpu validates against PDF 32000 (1.7) with basic PDF 2.0 support. The member's print shop or a dedicated preflight suite remains the authority for PDF/X.
- Signature checks run offline, so revocation status is reported as not checked.

## Working folder (`runtime.run_folder`: `thread`)

A call on the thread's own machine starts in the thread's folder, so relative names in the examples work and what the tool writes is kept. It is not confined there, as before: it could always be given any full path. What is new is what it finds where it starts. Traced on 2026-12-26 (`strace -f -e trace=%file`, Linux x86_64, in a folder of its own): `pdfcpu info --offline a.pdf` opened `a.pdf`, nothing else there.
