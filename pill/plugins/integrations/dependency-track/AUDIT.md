# Audit: Dependency-Track (`dev.pill.dependency-track`)

Audited 2026-12-18. The upstream checks ran in clean cloud machines: the release files and their sums, the source at the tag, the server's tool list, and a call against an address that does not resolve.

| | |
|---|---|
| Upstream | https://github.com/fffinkel/dependency-track-mcp |
| License | `MIT` (GitHub and the `LICENSE` shipped in each archive agree) |
| Program | `dependency-track-mcp` (open_source_mcp, runtime `stdio_mcp`), one Go binary |
| Pin | GitHub release `v0.1.0` (2026-11-11), `no_auto_update: true` |
| Auth | `api_key_guided`: the API server's address and a team API key |
| Category | `security_privacy` / `compliance_audits` |

## Why this server

OWASP Dependency-Track (Apache-2.0) publishes no MCP server or general CLI of its own: none of the project's repositories is one, and a request for one is still open upstream. Its official clients are a Go library and a GitHub Action for uploading SBOMs. Among the independent servers, this one was chosen because it:

- only ever reads: its client sends `GET` requests alone, with the `X-Api-Key` header, and it has no write tool at all;
- marks every tool read-only, so Pill's Read-only level offers all of them;
- is one static binary with published checksums and a single direct dependency (the official MCP Go SDK, `github.com/modelcontextprotocol/go-sdk` v1.8.0);
- checks TLS normally (no switch turns it off) and honors proxy settings.

Its risk is that it is new and has one maintainer, so the pin is exact and `no_auto_update` is on. Rejected: `dtrack-mcp` on PyPI (MIT), whose TLS checking is off by default and whose write tools (analysis changes, SBOM upload, bulk triage) are always on; `dtrack-mcp` on npm (MIT), which includes a tool that changes vulnerability analysis; and servers that need a separate OAuth server or a desktop app.

## Provenance

The release is built by goreleaser; `checksums.txt` (SHA-256 `1b42448e374bc0c925bfcbe4cfec256311e3a9d3fca6fe464de89a41d11ff733`) lists the archives below, and each sum was recomputed from the downloaded file and matches GitHub's asset digest.

| Platform | File | SHA-256 |
|---|---|---|
| `darwin_arm64` | `dependency-track-mcp_0.1.0_darwin_arm64.tar.gz` | `2984a0aed5b65687d52734d5665594d95c70c36562ca7b4bdc79a0f33fdd5eb6` |
| `darwin_x86_64` | `dependency-track-mcp_0.1.0_darwin_amd64.tar.gz` | `b195463d8bb967a97221fa437da59a513527fa216b3e76b78fb1bad13e5eb5cb` |
| `linux_x86_64` | `dependency-track-mcp_0.1.0_linux_amd64.tar.gz` | `42412f203f71dddb7cda642e3246f16b9aa63444311ad7092666b9d9e271d567` |
| `linux_arm64` | `dependency-track-mcp_0.1.0_linux_arm64.tar.gz` | `bb880ec1797e82e02a959e4c90892a448c052e9716a0874dfbfb589d9ca79bc3` |
| `windows_x86_64` | `dependency-track-mcp_0.1.0_windows_amd64.zip` | `b430b384067d7fc50ee210c36481aa84b0ddbcd0066cb0868b09802a00b33919` |

Each archive holds the binary (`dependency-track-mcp`, `.exe` on Windows), `LICENSE` and `README.md`.

## What it runs

`dependency-track-mcp` with no arguments serves MCP over stdio. It reads:

- `DTRACK_URL` and `DTRACK_API_KEY`: the API server and the key, from `auth.fields` and `auth.secrets`.
- `DTRACK_MCP_HTTP_ADDR`: the default for its `-http` flag, which serves MCP over HTTP instead. `env_overrides` pins it empty, and `runtime.blocked_flags` blocks `-http`, so it always speaks stdio.
- `DTRACK_MCP_TIMEOUT`: left at upstream's default.

## Tools

Read live on 2026-12-18: 7 tools, each `readOnlyHint: true`, `idempotentHint: true`, `openWorldHint: false`: `find_projects`, `get_project_summary`, `list_project_findings`, `list_project_policy_violations`, `get_vulnerability`, `list_affected_projects` and `get_portfolio_summary`. `capability_tiers` is `read_only` alone.

Setup's check is `get_portfolio_summary`, which takes no arguments and makes one `GET /api/v1/metrics/portfolio/current`. Against an address that does not resolve it answered a clean tool error naming the failed lookup, not a crash.

## Runtime review

- **Network.** Only the member's own API server. No `permissions.network` is listed, as the address is the member's.
- **Redirects.** The client is Go's default `http.Client`, which follows redirects and sends the `X-Api-Key` header on to the new address (Go drops only `Authorization` and `Cookie` when the host changes). A server that redirects elsewhere could so receive the key. When the server runs in Pill's sandbox its connections are held to its allowed hosts, which keeps the key on the member's own server; the setup steps ask for a key with view permissions alone.
- **Telemetry and updates.** None: the source has no analytics, no update check and no process execution.
- **Files.** None read or written.
- **Key permissions.** Upstream documents a team with `VIEW_PORTFOLIO`, `VIEW_VULNERABILITY` and `VIEW_POLICY_VIOLATION`; the setup steps ask for those alone.

## Placement

- `execution_locality: any_node`, `os_support: ["macos", "linux", "windows"]`: a static binary for each platform listed. There is a Windows arm64 build upstream, which Pill does not list, as it has no such target.
- `multi_profile: true` with `xdg_env` isolation: each profile has its own server and key.

## Triggers

One poll every 900 s: `findings.new`, `list_project_findings` `{project_uuid, min_severity?, limit: 100}` (`readOnlyHint: true`). Findings are at `findings`. Run at the pinned version on Linux x86_64 (2026-12-26), started as Pill starts it, against a local stand-in for the vendor's API and with no account: the tool and its hints were in `tools/list`, it took these arguments, and it answered with the fields named here.

- **Known by** `source`, `vuln_id`, `component` and `version` together: a finding has no id of its own in the answer. One with no version is known by all of it, so a new score tells it again.
- **The 100 most urgent.** The tool sorts by known exploited, then severity, then EPSS, takes 100 at most and gives no page. In a project with more, a new one below them is not seen, and an old one that rises into them is told as new. Set `severity` there.
- **Up to 10 requests a poll**: the server reads up to 1,000 findings, 100 at a time, before it sorts.
- **Errors** come back with `isError: true`.

## What a live end-to-end test needs

There is no public demo. An authenticated test needs a Dependency-Track of one's own, free to run from upstream's container images, with a project and an SBOM loaded.

## Windows (2027-01-02)

A thread's session with this server is held in an AppContainer on Windows for as long as it lasts, a local thread's too, and reaches only the hosts its manifest lets it, through Pill's own broker. **That takes the one-time administrator setup** (`pill-node setup-windows-confinement`, [the integration guide](../../../docs/plugins/integration.md#install)): without it every session is refused, with the command to run, and nothing is started. Setup's own check is not held, so it can pass on a machine where sessions still need that.

Checked held that way on Windows 11 Pro 26H2 as a standard user, with the pinned release, and given a synthetic sign-in: `tools/list` returned 7 tools in 0.6 s. When the session closed, nothing of it was left: no process, no access to the install, no profile or run folder.

## Re-audit

On a new release, re-pin every SHA-256, re-read the tool list and its read-only marks, and re-read the client for any request that is not a `GET`.
