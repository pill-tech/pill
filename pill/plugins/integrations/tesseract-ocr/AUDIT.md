# Audit: Tesseract (`dev.pill.tesseract-ocr`)

Audited 2026-12-18. Install and runs were done in a clean cloud sandbox.

| | |
|---|---|
| Upstream | https://github.com/tesseract-ocr/tesseract |
| License | `Apache-2.0` |
| Program | `tesseract` (`open_source_cli`, runtime `cli`) |
| Pin | `brew_fallback` at `5.5.5` or later (Homebrew installs its formula's current release; the node holds the version of the Homebrew keg its program runs from to the pin as the oldest taken), `no_auto_update: true` |
| Auth | `none` |
| Category | `files_documents` / `pdfs_conversion`, shown as "Text from Images" |

## Why this entry

OCRmyPDF (`dev.pill.ocrmypdf`) makes a scanned PDF searchable and needs Tesseract on the machine already. This entry
is Tesseract itself, for the other job: reading the words of an image (a receipt photo, a statement screenshot) with
their positions and confidence, as `tsv`, `hocr` or `alto`, so an agent can tell a sure amount from a guess.

## Provenance

- Upstream publishes source only, plus a Windows installer built by a third party (UB Mannheim). There is no official
  macOS or Linux binary to pin by checksum, so this entry uses `brew_fallback`, the guide's choice where nothing else
  ships the tool.
- Homebrew's `tesseract` formula (https://formulae.brew.sh/api/formula/tesseract.json, read 2026-12-18) is at
  `5.5.5`, the latest upstream release (tag `5.5.5`, 2026-11-26), license `Apache-2.0`, built from
  `https://github.com/tesseract-ocr/tesseract/archive/refs/tags/5.5.5.tar.gz`, with bottles for Apple silicon Macs
  and x86-64 and arm64 Linux. Intel Macs build from source.
- Pill refuses the install unless the `tesseract` that runs is in a Homebrew keg (`<prefix>/Cellar/tesseract/<version>`) at `5.5.5` or a later
  release (Homebrew installs its formula's current release, 5.5.6 at the time). There is no Pill-side
  checksum for a Homebrew install: the check holds the version to a floor, not the bytes.
- The formula carries the English (`eng`) and orientation (`osd`) models (`tesseract --list-langs` after the
  install). Other languages come from Homebrew's separate `tesseract-lang` formula, which the member installs if
  they need it.

## Live run (2026-12-18)

In a clean cloud sandbox (Ubuntu 24.04, x86-64): Homebrew 7.0.21 installed the `tesseract` bottle, `brew info`
reported `installed 5.5.5` and `Apache-2.0`, and `tesseract --version` printed `tesseract 5.5.5`. A rendered test
receipt (three lines of text, 300 dpi PNG) read back exactly:

```
COFFEE ROASTERS
Flat white 4.50
TOTAL EUR 42.50
```

`tesseract receipt.png stdout --psm 6 tsv` gave per-word confidence: `COFFEE` 96.5, `ROASTERS` 95.7, `Flat` 96.6,
`white` 93.9, `4.50` 90.2, `TOTAL` 35.0, `EUR` 35.0, `42.50` 82.2. The low score on a word read correctly is why a
safety note asks agents to have amounts checked rather than trust a reading alone.

## Runtime

- argv: `tesseract <caller arguments>`. Tesseract has no subcommands, no self-update and no update check.
- `blocked_arg_substrings: ["://"]`: Tesseract hands any input name holding `://` to libcurl (`baseapi.cpp`:
  `strstr(filename, "://")`), whatever the scheme (`https`, `sftp`, `file`, `gopher`, `dict`...), so Pill refuses
  any word of a call that holds it, the way Tesseract itself tests. Names read from an image list file are opened as
  local paths. Whether a build can fetch at all depends on its linkage (2026-12-19):
  - **macOS** (Homebrew bottles `arm64_tahoe` and `arm64_sequoia`, checksums verified): both `tesseract` and
    `libtesseract.5.dylib` load `/usr/lib/libcurl.4.dylib` (macOS's own) and carry the `curl_easy_init` path, so a
    URL input would be fetched.
  - **Linux** (Homebrew bottle, installed): `tesseract --version` lists no libcurl, and `ldd` finds none in
    `tesseract` or `libtesseract`, so a URL input can't be fetched there.
- Levels: `read_only` and `standard`, with nothing Pill can tell apart. A call whose output base isn't `stdout`
  writes, and overwrites, `<base>.txt`, `<base>.tsv` or `<base>.hocr` at **every** level, as FFmpeg and Pandoc
  calls do. A safety note asks agents to use `stdout` or a new name.

## Files it reads

The image named, an image list file (a text file of image paths), and options files: `--user-words`,
`--user-patterns`, `--tessdata-dir` and configs named at the end of a call. These are read, never run. `-c`
variables such as `debug_file` choose where Tesseract writes its own logs.

## Telemetry, updates and network

- No telemetry and no update check. Pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`,
  `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies.
- `permissions.network`: none. No webhooks, no listener, no triggers.

## Profiles

`multi_profile: false`, `isolation: xdg_env`: Tesseract keeps no account and no settings of its own.

## Working folder (`runtime.run_folder`: `thread`)

A call on the thread's own machine starts in the thread's folder, so relative names in the examples work and what the tool writes is kept. It is not confined there, as before: it could always be given any full path. What is new is what it finds where it starts. Traced on 2026-12-26 (`strace -f -e trace=%file`, Linux x86_64, in a folder of its own): `tesseract r.png out` opened `r.png` and `out.txt`, nothing else there.

## Image lists read from stdin (2026-12-22)

Package `0.1.1`. Tesseract reads its input from stdin for `-` or `stdin`, and when what it reads is not an image it reads it as a list of image paths (`ProcessPagesFileList`). A call can pipe only text, so its stdin input was in practice such a list, naming any image the hosting machine's sandbox lets the run read (on Linux any file outside Pill's own data; on macOS the person's private folders stay closed). Probed with Tesseract 5.3.4 (Ubuntu's; the pinned 5.5.5 has the same reader): `tesseract - stdout` with an image's path on stdin printed the image's text.

Closed: `runtime.deny_stdin` refuses any standard input at every level, on the hub and again on the node. `-` is also an ordinary stdin image name, so no word rule could refuse this; a call names its image as an argument instead. Regression test in `pill-hub` (`a_cli_that_denies_stdin_takes_none_at_any_level`).
