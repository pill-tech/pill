# Adeu: audit

Audited 2026-12-18, revised 2026-12-19. Installs, runs and sums checked in clean cloud sandboxes (Ubuntu 24.04, x86_64).

| | |
|---|---|
| Upstream | https://github.com/dealfluence/adeu |
| License | `MIT` (GitHub and PyPI agree; copyright Dealfluence Oy) |
| Program | `adeu` (open_source_cli, runtime `cli`) |
| Pin | `uv` `adeu` at exactly `4.2.2`, `no_auto_update: true` |
| Auth | `none` |
| Category | `files_documents` / `docs_knowledge` |

## Why Adeu

Two open-source Word redlining tools were run side by side on the same generated contract: a seven-clause services agreement carrying an earlier reviewer's tracked insertion and deletion, a Word comment, and author metadata (creator, last modified by, a private description), plus a clean second draft that changes three clauses, adds a sentence and drops a clause. The other tool was Safe DOCX (`UseJunior/safe-docx`, Apache-2.0).

| Task | Adeu 4.2.2 | Safe DOCX 0.29.0 |
|---|---|---|
| Read existing tracked changes and comments | Markdown with CriticMarkup inline (`{--gross --}`, `{++, or by email...++}`, the comment and its author) | JSON per paragraph: before/after text, each revision's type, author, id and date |
| Two drafts into a redline | `diff` lists 7 changes (text or JSON); `apply` of the second draft's text writes them as 6 insertions and 7 deletions, adding one explanatory comment per change | `compare` writes a native Word redline in one command (6 insertions, 12 deletions; Accept All gives the new draft) |
| One targeted edit with a comment | `apply` of `[{"type": "modify", "target_text": "thirty (30) days", ...}]`: found by its text, no ids needed | `replace-text` by paragraph id from `read-file` |
| Strip metadata before sending | `sanitize`: clears creator, last-modified-by and description; refuses while tracked changes are unresolved unless `--keep-markup` or `--accept-all` | not offered (only setting properties one by one) |
| Speed (10-run mean) | `extract` 255 ms, `diff` 253 ms | `extract-revisions` 528 ms, `compare` 1,381 ms |
| Cross-check | reads Safe DOCX's redline correctly | reads Adeu's redline correctly |

Every output opened in python-docx and every XML part parsed. Adeu is the better fit for an agent reading and editing a contract by its text and cleaning it before it goes out; Safe DOCX writes the more faithful two-version redline. Adeu ships now. Safe DOCX is not shipped yet: it opens files only under the home and temporary folders (`SAFE_DOCX_ALLOWED_ROOTS`). On Linux and Windows an integration gets its own isolated home and temporary folders, which don't hold the files a member works on, so nearly every call would be refused; on macOS the home folder is not isolated, so it refuses only files outside `~`, such as those on another volume.

## Provenance

PyPI `adeu` 4.2.2 (uploaded 2026-12-07), installed with `uv tool install --no-cache --no-build adeu==4.2.2` from wheels only; it reports `adeu 4.2.2+9410a26`.

| File | SHA-256 |
|---|---|
| `adeu-4.2.2-py3-none-any.whl` | `ab41bf20dc91055244553a3a1a005610407fba91219d4f9a987656d953e0db4f` |
| `adeu-4.2.2.tar.gz` | `73e54ef1981802391a677bb3eb0f88f1f92dd8a340a1b02df1df05f8429e76d4` |

PyPI's published digests, re-read in the sandbox; the wheel's was also recomputed from a fresh download.

**Wheels on every platform.** `uv pip compile --no-build adeu==4.2.2` resolves from wheels alone (12 packages; 13 on Windows, with `pywin32`) on CPython 3.12, 3.13 and 3.14, each on macOS arm64, macOS x86_64, Linux x86_64, Linux arm64 and Windows x86_64: 15 of 15. It needs Python 3.12 or newer (`requires_python >=3.12`); where a node has none, uv fetches a managed CPython for it.

**Dependencies installed.** `diff-match-patch`, `lxml`, `pydantic` (and `pydantic-core`, `annotated-types`, `typing-extensions`, `typing-inspection`), `python-docx`, `rapidfuzz`, `regex`, `structlog`. The MCP server's `fastmcp` and `jinja2` are only in the `mcp` and `all` extras, which this pin leaves out.

## Telemetry

None. No module in the wheel imports `requests`, `httpx`, `urllib`, `http`, `socket` or `aiohttp`, and nothing reports usage. Logging is `structlog` to stderr.

`env_overrides`: `ADEU_NO_CACHE=1` (below). pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies.

## Local cache

`extract` keeps a disk cache of each document it reads (`disk_cache.py`): its full text, comments and absolute path, as JSON, in `~/Library/Caches/adeu` on macOS, `%LOCALAPPDATA%\adeu\Cache` on Windows and `$XDG_CACHE_HOME/adeu` or `~/.cache/adeu` on Linux. On macOS that is the person's own home folder, outside this integration's folders, and nothing ever deletes it. For contracts that is a plaintext copy nobody asked for.

- `env_overrides` sets `ADEU_NO_CACHE=1`: `is_cache_disabled()` reads it (with `ADEU_DISABLE_DISK_CACHE`), and no cache file is read or written.
- `profiles.extra_dir_envs` also sets `ADEU_CACHE_DIR` to `cache/adeu` inside the profile's own folder (`get_default_cache_dir()` reads it first), so a later version that ignored the switch would still write inside the profile, never into the home folder. Since 2027-01-01 a call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, this one among them. The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/adeu-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted: nothing adeu needs is kept there. Removing the profile deletes its part of it too.

## Updates

No self-update command exists.

## Network

None. Every command above (`extract`, `diff`, `apply`, `sanitize`) was run inside a network namespace with no interfaces (`unshare -rn`) and succeeded. `permissions.network` is empty.

## Credentials

`none`.

## Blocked subcommands

- `init`: writes an MCP server entry into Claude Desktop's own config file, outside this integration's folders.
- `serve`: a long-running JSON-lines daemon on stdin/stdout, not a per-call command.

The second program in the wheel, `adeu-server` (its MCP server), is never run: `runtime.command` is `adeu`.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name.

- `--live`, `--liv`, `--li`, `--l` (global, every level): `extract --live` and `apply --live` read and edit the document open in Word on Windows through COM automation, outside any file the agent was given. Python's `argparse` takes any unique prefix of a long option, and `--live` is the only option of `extract` or `apply` starting with `--l`, so every prefix is listed.
- `-o`, `--output`, `--o`, `--ou`, `--out`, `--outp`, `--outpu` (global, `read_only` only): `extract -o` and `diff -o` write a file (a `.docx` path on `diff` writes a redline), and every write replaces whatever is at that path (it only prints "Overwriting existing"). At Read-only access they print to stdout instead. Every unique `argparse` prefix of `--output` is listed; `--o`, `--ou` and `--out` are ambiguous on `extract` (`--outline-max-level`) and refused anyway. At Standard access they pass.

**Older Python (3.12.0 to 3.12.2): `runtime.argparse_clusters`.** Adeu needs Python 3.12 or newer, and on 3.12.0 to 3.12.2 `argparse` reads the text after `=` in a single-dash word of a flag that takes no value as more flags (`-X=o out.docx` is `-X -o out.docx`; 3.12.3 fixed it). The manifest sets `runtime.argparse_clusters`, so a single-dash word holding `o` after `=` is refused at Read-only access too, whatever Python the machine runs; a value given that way is passed as its own word instead.

## Levels

- `read_only` (`runtime.tier_subcommands`): `extract`, `diff` and `help` only, with the output flags above refused, so they print to stdout and write nothing.
- `standard`: also `markup` (writes `<input>.md`, or `<input>_markup.md`, even without `-o`), `apply`, `accept-all` and `sanitize`, and `-o` on any of them.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable through allowed commands (`serve` is blocked and reads stdin only), `permissions.public_webhook` is absent, and there are no triggers.
- No TLS downgrades: no `*_VERIFY_SSL`, `NODE_TLS_REJECT_UNAUTHORIZED`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes ask for confirmation only before `accept-all`, which deletes every comment, and otherwise only ask for a new output file and a real author name.

## Known gaps and design notes

- Track-change authorship defaults to the `ADEU_AUTHOR` variable, then the computer's user name, then "Adeu AI" for machine accounts. The safety notes ask agents to pass `--author`.
- `apply` without `-o` writes `<name>_redlined.docx`, except that a file whose name already ends in `_processed`, `_redlined`, `_redline`, `_markup` or `_marked` (or the same with `-` or `.`) is overwritten in place (`cli.py`, the `(?:_|-|\.)(processed|redlined|redline|markup|marked)$` check). The safety notes ask for `-o` with a new file name every time.
- Applying a whole second draft as text (`apply original.docx draft.txt`) adds one explanatory comment per change ("Diff: Text inserted"). Structured edits add only the comments they carry.

## Re-audit

Re-run the side-by-side contract test and the wheel matrix on each new release; check that the MCP extras stay optional and that no network import appears in the CLI path.
