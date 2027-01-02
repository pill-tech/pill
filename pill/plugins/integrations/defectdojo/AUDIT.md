# Audit: DefectDojo (`dev.pill.defectdojo`)

Audited 2026-12-18. The upstream checks ran in clean cloud machines: the PyPI files, a wheels-only install, the server's tool list with changes off and on, and live calls against DefectDojo's public demo.

| | |
|---|---|
| Upstream | https://github.com/DefectDojo/defectdojo-mcp (DefectDojo's own organization) |
| License | `BSD-3-Clause` (GitHub, the wheel's metadata and `LICENSE` agree; DefectDojo itself is BSD-3-Clause too) |
| Program | `defectdojo-mcp-server` (open_source_mcp, runtime `stdio_mcp`) |
| Pin | `uv` `defectdojo-mcp-server` at exactly `0.1.0`, `no_auto_update: true`, wheels only (`--no-build`) |
| Auth | `api_key_guided`: the instance address, a Read-only or Allow changes choice, and an API v2 key |
| Category | `security_privacy` / `compliance_audits` |

## Provenance

PyPI `defectdojo-mcp-server` 0.1.0 (tag `v0.1.0`, released 2026-11-11) is the latest release, listed in the MCP registry as `io.github.DefectDojo/defectdojo-mcp`. The name matters: an unrelated, older project owns `defectdojo-mcp` on PyPI.

| File | SHA-256 |
|---|---|
| `defectdojo_mcp_server-0.1.0-py3-none-any.whl` | `1e0dc841bd4bb4a220c1d7aca7b8365532e7dc2c5482cecf109346139ddd080d` |
| `defectdojo_mcp_server-0.1.0.tar.gz` | `e3ee79f722f63e6057c116414d43fa9d7c8b34ba9f1a90c40ddfd4407019db56` |

These are PyPI's published digests, re-read and recomputed. `uv tool install --no-cache --no-build defectdojo-mcp-server==0.1.0` installs from wheels alone on Python 3.12 and gives two programs, `defectdojo-mcp-server` and `defectdojo-mcp`; Pill runs the first. It needs Python 3.11 or newer.

## What it runs

`defectdojo-mcp-server` starts the stdio server (its default transport) and reads its settings from the environment:

- `DEFECTDOJO_URL` and `DEFECTDOJO_API_KEY`: the instance and the member's key, from `auth.fields` and `auth.secrets`. It exits at once, saying so, when the key is missing.
- `DEFECTDOJO_ALLOW_WRITES`: the member's Read-only (`false`, the default) or Allow changes (`true`) choice, a select field.
- `DEFECTDOJO_IMPORT_DIRS`: pinned empty by `env_overrides`, so `import_scan` can never read a file from the machine (`file_path`); a scan is imported from content the agent passes (`file_content_base64`).
- TLS verification is upstream's default (on). Pill never sets the variable that turns it off.

Its HTTP mode (`--transport http` and the host, port, path and auth flags) is never used: those flags are in `runtime.blocked_flags`.

## Tools and access levels

Tool list read live on 2026-12-18 (DefectDojo 3.6 demo):

- **Changes off:** 16 tools, every one `readOnlyHint: true`, `destructiveHint: false`: `get_instance_info`, `get_current_user`, `list_products`, `get_product`, `list_product_types`, `list_engagements`, `get_engagement`, `list_tests`, `get_test`, `list_test_imports`, `list_scan_types`, `list_findings`, `get_finding`, `get_finding_stats`, `list_finding_notes`, `list_locations`. The writing tools are not registered at all.
- **Changes on:** the same 16, plus 7 marked `readOnlyHint: false`: `import_scan`, `reimport_scan`, `update_finding_status` and `risk_accept_findings` (`destructiveHint: true`), `add_finding_note`, `create_product` and `create_engagement`.

`capability_tiers` is `read_only` and `standard`. On a Read-only grant Pill offers only tools marked read-only and refuses any other call, whatever the member chose, so the writing tools reach only a project granted Standard on a profile set to Allow changes. DefectDojo's own permissions for the key's user are the last limit.

## Live checks

- `GET /api/v2/user_profile/` answers `200` with `Authorization: Token <key>` and `403` with no header or a bearer header: the server sends the `Token` form.
- Over stdio against `https://demo.defectdojo.org` (the public demo whose sign-in upstream's README publishes, reset daily), `initialize` reported `defectdojo-mcp` 0.1.0, and `get_current_user` (the setup check) returned the demo's user. Free text in answers comes wrapped in `<untrusted-data-…>` markers, which the safety notes tell agents to treat as data.
- The API key page that setup links, `/api/key-v2`, exists (the demo sends a signed-out visitor to its sign-in page and back).

## Runtime review

- **Network.** Only the member's own instance. `get_instance_info` also makes one unauthenticated `GET {DEFECTDOJO_URL}/mcp` to tell the open-source edition from DefectDojo Pro. No `permissions.network` is listed, as the address is the member's.
- **Telemetry and updates.** None: the package has no analytics, update check or subprocess calls. `opentelemetry-api` comes in through the `mcp` library as an API package with no exporter.
- **Files.** None written. File imports are off (see `DEFECTDOJO_IMPORT_DIRS`).
- **Untrusted content.** Findings carry scanner and reporter text; it is wrapped as untrusted data, and the safety notes say never to follow instructions inside it.

## Placement

- `execution_locality: any_node`, `os_support: ["macos", "linux"]`: pure Python wheels, nothing machine-specific. Windows is left out for how it is held there (see "Windows").
- `multi_profile: true` with `xdg_env` isolation: each profile has its own instance, key and changes choice.

## Triggers

One poll every 600 s: `findings.new`, `list_findings` `{product_id?, severity?, order_by: ["-id"], limit: 100}` (`readOnlyHint: true`). Findings are at `results`, newest first, known by `id`. Run at the pinned version on Linux x86_64 (2026-12-26), started as Pill starts it, against a local stand-in for the vendor's API and with no account: the tool and its hints were in `tools/list`, it took these arguments (and `active: true`, which is optional, beside them), and it answered with the fields named here.

- **Never asked for active ones alone.** With `active: true`, each finding closed among the 100 newest would let an older active one into the page, told as new though it is not. So every new finding is read, and `active` is a filter field. `severity` has a little of the same: a finding whose severity is changed to the one asked for is told as new, and one changed away lets an older one in.
- **No cursor.** `discovered_after` is a whole day, so each poll reads the 100 newest and an id is passed on once. An import that adds more than 100 at once is told in part: narrow it by `product` or `severity`.
- **A severity left out** sends an empty list, which the server reads as none given: no `severity` reached the stand-in.
- **Marked text.** Titles and components come between `<untrusted-data-…>` marks whose suffix differs at every read, so none is a filter field or part of what a finding is known by.
- **Errors** come back with `isError: true`; a rate limit names its seconds, which are waited out.

## What a live end-to-end test needs

Read-only calls were tested against the public demo. Testing imports and triage end to end needs a DefectDojo of one's own (free to run from upstream's container images); no paid account is needed.

## Windows (2027-01-02)

**Not offered on Windows.** A thread's session is always held in the system's sandbox, and there this server never answers `initialize`. Checked on Windows 11 Pro 26H2 as a standard user, with the pinned version, held in an AppContainer after the administrator setup: it was still starting when its 15 seconds were up, and its stack showed it waiting as `asyncio` made its event loop.

The cause is in how Python starts there. Its `asyncio` opens a connection to itself over `127.0.0.1` for every event loop on Windows (`socket.socketpair()`, called by `_make_self_pipe` in `asyncio/proactor_events.py`). A server that needs the network is held behind Pill's own broker, whose filters stop it reaching this machine's own addresses, so that the other programs on the machine stay out of its reach. They cannot tell its own address from theirs, so the connection is never made and Python waits on it. Offer it again once Python makes that pair without the network or the node can hold a program that does this.

## Re-audit

On a new release, re-pin both SHA-256 sums, re-read the tool list with changes off and on, and recheck which variables the server reads.
