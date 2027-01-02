# GovInfo: audit

Audited 2026-12-18, revised 2026-12-19, re-audited for `mcp-remote` `0.21.1` 2026-12-31 (see "What 0.21.1 changes"). The hosted server was probed live, and the bridge installed and run, in clean cloud sandboxes (Ubuntu 24.04, x86_64, Node.js 24), with api.data.gov's public `DEMO_KEY`.

| | |
|---|---|
| Server | `https://api.govinfo.gov/mcp`, run by the US Government Publishing Office (GPO); documented at https://github.com/usgpo/api/blob/main/docs/mcp.md |
| Content | US federal publications, public domain |
| Program | `mcp-remote` (open_source_mcp, runtime `stdio_mcp`): a local stdio bridge to the hosted server |
| Upstream | https://github.com/punkpeye/mcp-remote (the repository `geelen/mcp-remote` now redirects there) |
| License | `MIT` (GitHub and npm agree) |
| Pin | `npm` `mcp-remote` at exactly `0.21.1` (tag `v0.21.1`), `no_auto_update: true` |
| Auth | `api_key_guided`: a free api.data.gov key in `GOVINFO_API_KEY` |
| Category | `research_data` / `papers_reports` |

## Why a local bridge, not a hosted connection

The server takes an api.data.gov key and nothing else. It offers no OAuth sign-in:

| Check (2026-12-18) | Result |
|---|---|
| `POST /mcp` `initialize`, no key | **HTTP 401**, `{"error":{"code":"API_KEY_MISSING",...}}`, no `WWW-Authenticate` challenge |
| Same, `X-Api-Key: DEMO_KEY` | **HTTP 200**, `application/json`, `serverInfo` `govinfo-mcp-server` `1.0.0`, protocol `2025-06-18`; `x-ratelimit-limit: 10` for the demo key |
| Same, `?api_key=DEMO_KEY` | **HTTP 200**, the same answer |
| `GET /mcp` (an SSE stream) | **HTTP 405** |
| `/.well-known/oauth-protected-resource`, `/.well-known/oauth-protected-resource/mcp`, `/.well-known/oauth-authorization-server` | **HTTP 500** each |

Pill's hosted-server connections sign in with OAuth only and never put a key in an address, so the key is sent by a small local program instead. `mcp-remote` is the widely used open-source stdio bridge for exactly this: it reads the key from the environment and sends it as a header, so the key is never in an address, an argument list a caller sees, or a log.

Pinned arguments (`runtime.args`):

```
mcp-remote https://api.govinfo.gov/mcp --transport http-only --no-oauth --enable-proxy --header X-Api-Key:${GOVINFO_API_KEY}
```

- `${GOVINFO_API_KEY}` is filled in by `mcp-remote` itself from its environment (its log reads `Replacing ${GOVINFO_API_KEY} with environment value in header 'X-Api-Key'`). Pill passes the words as written, with no shell.
- `--no-oauth` runs its proxy without any sign-in: no browser is opened and no local callback server is started, and a 401 is an error.
- `--transport http-only` keeps it to Streamable HTTP.
- `--enable-proxy` makes `mcp-remote`'s own HTTP client (npm `undici`) send every request through the proxy named in `HTTPS_PROXY` / `HTTP_PROXY` (`EnvHttpProxyAgent`). Pill runs an MCP server's sessions behind its own egress proxy, named in exactly those variables. Without the flag, routing is left to Node's `NODE_USE_ENV_PROXY` switch alone. Where no proxy variable is set, the flag changes nothing.

Checked with a local logging proxy in the proxy variables, `NO_PROXY` empty and `NODE_USE_ENV_PROXY=1`, as a confined session has them:

| Run | Result |
|---|---|
| Pinned arguments | `initialize`, `tools/list` and a `searchGovInfo` call (783 results) all succeeded; the proxy logged 3 tunnels, each `CONNECT api.govinfo.gov:443` |
| Same, the proxy refusing every tunnel | the session failed (exit 1); the refused tunnel was its only way out |
| Without `--enable-proxy` | the proxy logged one tunnel, then the connection failed (exit 1) |

## The live run

Through the pinned command, with `GOVINFO_API_KEY=DEMO_KEY` and a fresh home folder:

- `initialize`: `govinfo-mcp-server` `1.0.0`. `tools/list`: `searchGovInfo` and `describePackageOrGranule`, neither with annotations.
- `searchGovInfo` `{"userQuery": "Federal Register final rules on unmanned aircraft", "pageSize": "3"}`: 1,297 results, among them "Remote Identification of Unmanned Aircraft" (`FR-2021-01-15`, granule `2020-28948`), each with its package id, issue date and GovInfo link.
- `searchGovInfo` `{"userQuery": "14 CFR part 107 small unmanned aircraft", "pageSize": "2"}`: 4,553 results, CFR title 14 sections 107.35, 107.51 and 107.74 across editions.
- `describePackageOrGranule` `{"accessId": "FR-2021-01-15"}`: "Federal Register Volume 86 Issue 10 (January 15, 2021)" with its MODS, PREMIS and ZIP links.
- Listening sockets during the session: the same as before it started. No file was written under its home folder.
- A wrong key: the server answered "An invalid api_key was supplied", `mcp-remote` exited 1, and no browser or listener was started.

## The key check (`auth.test_args`)

`test_args` is `["--protocol", "legacy"]`, which only restates `mcp-remote`'s default, run after the pinned arguments with no input, as the owner's own setup step. It is not `--silent`, so a refusal keeps the server's own reason ("An invalid api_key was supplied") in what setup shows; pill scrubs the kept key from it. `mcp-remote` connects to the server and sends `initialize` before it reads anything:

| Key | Exit | Time |
|---|---|---|
| `DEMO_KEY` | 0 | 1 s |
| a wrong key | 1 | 1 s |
| none set | 1 | 1 s |

So setup passes only with a key the server takes. The server's tools carry no `readOnlyHint`, so a tool call can't be used as the check.

## Provenance

npm `mcp-remote` 0.21.1 (published 2026-12-29 by GitHub Actions with npm provenance, an SLSA v1 attestation), installed with `npm install --ignore-scripts mcp-remote@0.21.1`; `npm audit signatures` verified the registry signatures of all 13 packages. Its three runtime dependencies are `open`, `undici` and `strict-url-sanitise`; none declares an install script.

| | |
|---|---|
| npm artifact | `mcp-remote-0.21.1.tgz` |
| SHA-256 (recomputed) | `e13fa457876399a5c05a00cf4782cef2f38a0eccf311fcaf2b5a9fc4f3e972b7` |
| npm integrity (registry; recomputed, matches) | `sha512-WkWAR9NRRcm/sw7iQTKRhVCiftAkaCqEiP34rnLh9nMoC2tNtI+qzetHBGwiHOsJiRwimUA/bv3aRSMx8khPAw==` |

**Advisories.** OSV (`npm`, `mcp-remote` @ 0.21.1): none (`{}`). The package's one record, GHSA-6xpm-ggf7-wc3p (CVE-2025-6514, command injection from a malicious server's sign-in address), affects 0.0.5 up to 0.1.16 and is fixed in 0.1.16; this pin is 0.21.1, and `--no-oauth` never opens a sign-in address at all.

## Telemetry

None from the bridge: its only outbound calls are to the server it is given. The addresses in its code are GitHub (its own docs), Google's OAuth endpoints (used only by a Google sign-in, which `--no-oauth` rules out) and examples in its help text.

`env_overrides`: none needed. pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies.

## Updates

No self-update command exists.

## Network

`api.govinfo.gov` only, through pill's egress proxy (`--enable-proxy`, above). Search words and the ids of documents asked about go to GPO. Nothing technical stops an agent putting other text in a query: agents are told to search with citations and keywords, never a member's documents (a safety note and the setup tip say so).

## Credentials

One secret, `api_key` in `GOVINFO_API_KEY`: a free api.data.gov key from https://www.govinfo.gov/api-signup, shown on the page and emailed. A signed-up key allows about 1,000 calls an hour (api.data.gov's default); `DEMO_KEY` allows 10 for this server and is not offered.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `mcp-remote` matches its flags by exact name only.

For an MCP server these are defense in depth: pill never passes a caller's words to a `stdio_mcp` server's command line (agents reach it only through its MCP tools), so the list guards against a future change rather than an agent today.

- `--header`, `--header-file`, `--header-command`: another header, or one read from a file or from a command it runs.
- `--transport`, `--allow-http`, `--host`, `--bind-host`, `--resource`: another transport, plain HTTP, or a callback host.
- `--authorization-server`, `--token-endpoint`, `--authorize-param`, `--static-oauth-client-info`, `--static-oauth-client-metadata`, `--client-metadata-url`, `--client-credentials`, `--device-code`, `--use-id-token`, `--negotiate`, `--negotiate-spn`, `--skip-issuer-metadata-validation`, `--auth-success-url`: sign-in settings, none of which applies with `--no-oauth`.
- `--instructions-file`: replaces the server's instructions with a local file's.
- `--debug`: writes a log file under the home folder.

## Levels

`capability_tiers` is `read_only` alone: both tools search and describe public documents and change nothing.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: `--no-oauth` starts no callback server (no listener appeared in the live run), `permissions.public_webhook` is absent, and there are no triggers.
- No TLS downgrades: HTTPS only (`--allow-http` is blocked); no `*_VERIFY_SSL`, `NODE_TLS_REJECT_UNAUTHORIZED`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes keep private documents out of queries and repeat api.data.gov's own rate limit.

## Known gaps and design notes

- The server's code is not published; Pill can't check what runs there. What it answers is GPO's official record.
- `pageSize` is a string in the server's schema (`"5"`, not `5`), as the examples show.

## What 0.21.1 changes

Read in the source at `v0.21.1` against `v0.19.0`, and run with the pinned arguments on 2026-12-31 (Linux x86_64, Node.js 24, `DEMO_KEY`).

- **New flags:** `--negotiate` and `--negotiate-spn` alone (a Kerberos sign-in through the optional `kerberos` package, which is not installed). Both are blocked with the other sign-in settings.
- **Sessions:** when the server drops a session, `mcp-remote` opens a new one, sends the waiting requests again, keeps subscriptions and the log level, and closes the old event stream. When the run ends it now tells the server to end the session (a `DELETE` to the same address).
- **`Mcp-Param-*` headers:** a tool can mark an argument with `x-mcp-header`, and the bridge then repeats that argument as a header, to the same server that gets it in the body. GovInfo's two tools mark none.
- **The key check** gives what it gave before: exit 0 with `DEMO_KEY`, 1 with a wrong key, 1 with none.
- **Through a logging proxy:** `initialize` (`govinfo-mcp-server` `1.0.0`) and `tools/list` (the same two tools, neither with annotations) succeeded, and every tunnel was `CONNECT api.govinfo.gov:443`. With the proxy refusing, the session failed (exit 1) and nothing else was tried. No file was written under the home folder.
- **A search is not confirmed on this version.** On 2026-12-31 GovInfo answered the first `searchGovInfo` query above with an error ("Issue while processing request, Please report it to Govinfo team"), both through the bridge and in a direct request without it. The bridge passed the server's answer on unchanged, so the fault is not the bridge's. The searches under "The live run" were made with the version before.
- **Dependencies** are the same three, and none of the 13 installed packages has an install script. `npm audit`: 0 vulnerabilities.

## Windows (2027-01-02)

A thread's session with this server is held in an AppContainer on Windows for as long as it lasts, a local thread's too, and reaches only the hosts its manifest lets it, through Pill's own broker. **That takes the one-time administrator setup** (`pill-node setup-windows-confinement`, [the integration guide](../../../docs/plugins/integration.md#install)): without it every session is refused, with the command to run, and nothing is started. Setup's own check is not held, so it can pass on a machine where sessions still need that.

Checked held that way on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path and given a synthetic sign-in: the bridge started and reached GovInfo through the broker, which refused the made-up key (401, `API_KEY_INVALID`), and the bridge then ended by itself, as it does anywhere with a key GovInfo refuses. So its tools have not been listed on Windows: that needs a real api.data.gov key. When the session closed, nothing of it was left: no process, no access to the install, no profile or run folder.

## Re-audit

Re-probe the server's authentication and tools when GPO changes its MCP guide, and switch to a hosted connection if it ever offers an OAuth sign-in.
