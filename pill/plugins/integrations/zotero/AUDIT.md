# Audit: Zotero (`dev.pill.zotero`)

Audited 2026-12-18. Every check ran in a clean cloud sandbox (Linux x86_64, Python 3.12, uv 0.12.0).

## Upstream

| | |
|---|---|
| Repository | https://github.com/kujenga/zotero-mcp (GitHub: `MIT`, not archived, last pushed 2026-12-07) |
| PyPI | `zotero-mcp` (`License: MIT License`; MCP Registry name `io.github.kujenga/zotero-mcp`) |
| License (SPDX) | `MIT` |
| Program | `zotero-mcp`, an MCP server over stdio |
| Pinned version | `0.3.3` (latest on PyPI at audit) |
| Install | `uv`, wheels only, with `python-dotenv>=1.2.2,<2` as a constraint: `uv tool install --no-cache --no-build --constraints <install_dir>/constraints.txt zotero-mcp==0.3.3` |

### Not the other `zotero-mcp`

A different project, `zotero-mcp-server` 0.18.0 (github.com/54yyyu/zotero-mcp), declares `MIT AND AGPL-3.0-or-later`; its `pdf` extra brings in PyMuPDF (AGPL-3.0). It is not used. This package, `zotero-mcp` 0.3.3, depends only on `mcp[cli]`, `pydantic`, `python-dotenv` and `pyzotero`, and has no extras at all.

## Dependency licenses (installed tree)

All 43 installed distributions were read from their own metadata. **None is GPL or AGPL, and PyMuPDF (`pymupdf`, `fitz`) is not installed.**

| Licenses | Distributions |
|---|---|
| MIT, MIT-0 | annotated-doc, annotated-types, anyio, attrs, bibtexparser, cffi, h11, jsonschema, jsonschema-specifications, markdown-it-py, mcp, mcp-types, mdurl, pydantic, pydantic_core, PyJWT, pylatexenc, referencing, rich, rpds-py, truststore, typer, typing-inspection, whenever, zotero-mcp |
| BSD-2-Clause, BSD-3-Clause | click, feedparser, httpcore2, httpx2, idna, Pygments, python-dotenv, sse-starlette, starlette, uvicorn |
| Apache-2.0 (or BSD) | cryptography, opentelemetry-api, python-multipart |
| PSF-2.0 | feedparser-sgmllib, typing_extensions |
| ISC | shellingham |
| BlueOak-1.0.0 | pyzotero 1.18.0 |

## Live run

- `zotero-mcp --help`: `usage: zotero-mcp [-h] [--transport {stdio,sse}]`. stdio is the default.
- Over stdio (`initialize`, `notifications/initialized`, `tools/list`): server `Zotero`, protocol `2025-06-18`, three tools:

| Tool | Arguments | Annotations |
|---|---|---|
| `zotero_search_items` | `query`, `qmode`, `tag`, `limit` | none |
| `zotero_item_metadata` | `item_key` | none |
| `zotero_item_fulltext` | `item_key` | none |

- `tools/call zotero_search_items {"query": "a", "limit": 1}` with a dummy key went to the Zotero Web API and came back as a tool error (`isError: true`), as a wrong key should; the Web API's own answer is under "Web API" below.
- **`.env` ignored.** `zotero_mcp/client.py` calls `load_dotenv()` with no path, so python-dotenv's `find_dotenv()` walks up from the calling module's folder (the install's `site-packages`), not the working folder: the file it could reach is one in an ancestor such as `~/.env`. `PYTHON_DOTENV_DISABLED=1` (python-dotenv 1.2.2 `main.py` 23-29, 409-416, held by the constraint) makes every `load_dotenv()` a no-op, so no `.env` anywhere is read. A `.env` placed in the working folder had no effect either, as expected from the walk.

## Runtime

- argv: `zotero-mcp`, no shell, `any_node`, macOS and Linux.
- `env_overrides`: `PYTHON_DOTENV_DISABLED=1`; `ZOTERO_LOCAL=false`, so it never talks to the Zotero desktop app's local connection on `localhost:23119` and always uses `api.zotero.org`.
- `blocked_flags`: `--transport` and every prefix argparse accepts for it (`--t` to `--transpor`), so `--transport sse` (a web server) is refused.
- **Sign-in** (`api_key_guided`): `ZOTERO_API_KEY` (a private key, 24 letters and digits, made at https://www.zotero.org/settings/keys with library read access only), `ZOTERO_LIBRARY_ID` (the user ID shown on the same page, or a group's ID) and `ZOTERO_LIBRARY_TYPE` (`user` or `group`). `test_args` is `--help`, which proves the install alone; the key is checked by the hub's site check (`SITE_CHECKS`, `crates/hub/src/integrations.rs`), which sends it to `GET https://api.zotero.org/keys/current`, so a wrong key fails at setup. The User ID and the key come from one page, whose step says its first input's `create_label` and `create_note` alone, so the User ID's name the key. There is no `setup_note`.
- **Level.** The three tools only read, and the key asked for has no write access. They carry no MCP annotations, so a Read-only grant (which runs only tools marked `readOnlyHint: true`) would offer none of them; `capability_tiers` is `["standard"]` and the key keeps it read-only.
- `permissions.network`: `api.zotero.org`.
- No telemetry: the server sends nothing but Zotero Web API requests (pyzotero).
