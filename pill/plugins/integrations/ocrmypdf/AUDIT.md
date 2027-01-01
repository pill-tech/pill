# OCRmyPDF: audit

Audited 2026-12-13. Sums computed in a clean cloud sandbox.

| | |
|---|---|
| Upstream | https://github.com/ocrmypdf/OCRmyPDF |
| License | `MPL-2.0` |
| Program | `ocrmypdf` (open_source_cli, runtime `cli`) |
| Pin | `uv` `ocrmypdf` at exactly `17.15.1`, `no_auto_update: true` |
| Auth | `none` |
| Category | `accounting_legal` / `legal` |

## Provenance

PyPI `ocrmypdf` 17.15.1 (published 2026-12-06), installed with `uv tool install ocrmypdf==17.15.1`.

| File | SHA-256 |
|---|---|
| `ocrmypdf-17.15.1-py3-none-any.whl` | `441ac51f8e9ae83f33ca8e33b77c0d907453841c33cf1e6d02563bbca07a18f0` |
| `ocrmypdf-17.15.1.tar.gz` | `fc3cd70ef14bd4b555cd96debb2aabebb657b0b46067f447c2165f6d0a3ebd18` |

PyPI's published digests, re-read in the sandbox.

## Telemetry

None. OCR runs locally through Tesseract; nothing is sent anywhere.

`env_overrides`: none needed. pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies.

## Updates

No self-update command exists.

## Network

None.

## Credentials

`none`.

## Blocked subcommands

None needed: it has no subcommands, server or updater.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable through allowed commands, `permissions.public_webhook` is absent, and there are no triggers.
- No TLS downgrades: no `*_VERIFY_SSL`, `NODE_TLS_REJECT_UNAUTHORIZED`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes ask for confirmation only where the upstream action is destructive or reaches other people.

## Known gaps and design notes

- Needs `tesseract` and `ghostscript` on the node (system packages; not installed by pill). The setup note says so.
- `--plugin <module>` loads Python code into the run. `blocked_subcommands` cannot see flags; `runtime.blocked_flags` now refuses it, and the safety notes tell agents never to pass it. An `@file` argument (`ocrmypdf @args.txt ...`) is read by the plugin parser itself, so a `--plugin` inside the file would not be seen: `@` words are refused (below).

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--plugin` (global)

Closed (package `0.2.1`): plugins load from a first parser with `fromfile_prefix_chars='@'` (`cli.py`), so `ocrmypdf @args.txt ...` with `--plugin` inside the file would load a plugin without the flag on the command line. `runtime.blocked_arg_prefixes: ["@"]` now refuses any word, or a value after `=`, that starts with `@`, for every caller, before OCRmyPDF starts; a file whose name starts with `@` is named `./@name`. Checked against the pinned `17.15.1` in a clean cloud sandbox: `ocrmypdf @rsp` with `--version` in the file prints the version, while `@-` opens a file named `-` (argparse never reads stdin). Regression test: `crates/plugin/tests/response_file_expansion.rs`.
