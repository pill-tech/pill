# Buildkite: audit

`dev.pill.buildkite` · package `0.1.0` · audited 2026-12-18.

| | |
|---|---|
| Upstream | https://github.com/buildkite/buildkite-mcp-server (Buildkite's own, Go) |
| License | `MIT` (GitHub's license field and the `LICENSE` in every archive) |
| Program | `buildkite-mcp-server`, run as `buildkite-mcp-server stdio` |
| Pinned | `1.45.0` via `github_release` (release `v1.45.0`, 2026-12-17) |
| Catalog | `software_cloud` / `code` · tier `open_source_mcp` |
| Sign-in | `api_key_guided`: a Buildkite API access token in `BUILDKITE_API_TOKEN`; checked with the read-only `current_user` tool |
| Runs | `any_node` on macos, linux; a local MCP server over stdio |

## Why the open-source server

Buildkite also runs a hosted MCP server (`https://mcp.buildkite.com/mcp`, and
`/mcp/readonly`), with OAuth and dynamic client registration; both answered as
documented on 2026-12-18. The open-source server is the same code Buildkite ships,
is pinned and checksummed, and keeps calls between the node and
`api.buildkite.com`, so it is preferred.

## Provenance

GitHub release `v1.45.0` of `buildkite/buildkite-mcp-server`. Each archive holds
`buildkite-mcp-server`, `LICENSE` and `README.md` at its root.

Every SHA-256 was computed from a fresh download and matches both the release's
`buildkite-mcp-server_1.45.0_checksums.txt` and the digest GitHub shows for the
asset.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `buildkite-mcp-server_Darwin_arm64.tar.gz` | `0b493d4bd240b41eca811ef3a3497cc1175bbf3a4b68d0d58f61f06c6e7782de` | match | match |
| `darwin_x86_64` | `buildkite-mcp-server_Darwin_x86_64.tar.gz` | `469b9095d5081901e2658455bc36840340406aadba3b1bf5a1e069997d3a4957` | match | match |
| `linux_x86_64` | `buildkite-mcp-server_Linux_x86_64.tar.gz` | `e1d9f5b85e50e357f448e2ed8c6910e355bda44b6909a66bd70cb76a3f9b476e` | match | match |
| `linux_arm64` | `buildkite-mcp-server_Linux_arm64.tar.gz` | `d73c80da30156e3f367f2d8c870a9e2d87c701e5abe3f7363c8564602c30daa0` | match | match |

## Run on Linux x86_64 (2026-12-18)

- `buildkite-mcp-server --version` printed `1.45.0`.
- `buildkite-mcp-server stdio` answered MCP `initialize` and `tools/list` with a
  placeholder token: 94 tools. 65 carry `readOnlyHint: true` and no
  `destructiveHint`; every write (`create_build`, `retry_job`, `cancel_build`,
  `update_pipeline`, `create_cluster_secret`, ...) carries `readOnlyHint: false`.
  The server's own `--read-only` switch lists the same 65.
- On start it logs the API scopes its tools need, to stderr only.

## Read-only

A local MCP server is started once for many calls, so its level is held by the
tools' annotations: a Read-only grant sees and calls only the 65 tools marked
read-only. The token's own scopes are the second line: the setup screen asks for
read scopes alone at Read-only.

Read-only tools that show more than build state: `get_job_env` (a job's
environment variables), `get_cluster_secret` and `list_cluster_secrets` (secret
names and policies, never values), `get_cluster_token` and `access_token` (token
details, never the value). The safety notes say so.

## Telemetry and updates

- OpenTelemetry export defaults to `noop` (`--otel-exporter`), and nothing in the
  program's environment turns it on: pill passes only the profile's variables, its
  own baseline (`OTEL_SDK_DISABLED=1`, `DO_NOT_TRACK=1`) and a short safe list.
- No update check. `no_auto_update` is `true`.
- `--record`, `--replay`, `--request-log`, `--http-header` and
  `--api-token-from-1-password` are the server's own start flags: `runtime.args`
  pins `stdio` alone and an agent's calls are MCP tool calls, never arguments.

## Webhooks and listeners

None. The `http` transport is never started (`args` pins `stdio`).
`create_pipeline_webhook` and the GitHub webhook processing tools change a
pipeline's settings on Buildkite's side; they open nothing on the node, and they
are write tools.

## Triggers

One poll every 30 s: `builds.status_changed`, `list_builds` `{org_slug, pipeline_slug, branch?, per_page: 100}` (`readOnlyHint: true`). Builds are at `items`, known by `id`; `state` is watched. Run at the pinned version on Linux x86_64 (2026-12-26), started as Pill starts it, against a local stand-in for the vendor's API and with no account: the tool and its hints were in `tools/list`, it took these arguments, and it answered with the fields named here.

- **One pipeline, always named.** Upstream says a listing of a whole organization with no start date can time out.
- **Older ones drop off.** As new ones come the oldest leave the list, each a `removed` event with only `previous`. Filter on `change` to pass those over. One that changes after it left is not seen.
- **What an event carries**: the summary `list_builds` gives (`pkg/buildkite/builds.go`, `BuildSummary`), its starter's name and email among it. No job, output or environment variable.
- **Errors.** Buildkite's own answer comes back with `isError: true`. The server tries a `429` four times itself; then the trigger waits.

## Profiles

Each profile has its own XDG folders, its own `TMPDIR` and its own token.

Job logs read through `read_logs`, `search_logs` and `tail_logs` are cached on
disk. With no `--cache-url`, the server picks the folder in
`pkg/joblogs/store.go` (`defaultCacheDir`): `~/.bklog`, or `$TMPDIR/bklog` when it
runs in a container or CI (`inContainerOrCI`: `CI`, `BUILDKITE`,
`KUBERNETES_SERVICE_HOST` and the like). `--cache-url`/`BKLOG_CACHE_URL` takes only
a `file://` or `s3://` URL (a plain path stops the server at start), which a
profile's folder variables cannot write. So `env_overrides` sets `CI=1`: the cache
is `<profile>/tmp/bklog`, made at start, on macOS and Linux alike. It is never the
member's own `~/.bklog`, never shared between profiles, writable from the
profile's own sandbox, and removed with the profile. `CI` changes nothing else in
the server (checked in its source at `v1.45.0`).

## Advisories

On 2026-12-18: GitHub security advisories for `buildkite/buildkite-mcp-server`,
none; OSV for `Go:github.com/buildkite/buildkite-mcp-server@1.45.0`, none.
