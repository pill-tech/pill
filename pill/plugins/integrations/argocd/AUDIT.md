# Argo CD: audit

`dev.pill.argocd` · package `0.1.0` · audited 2026-12-18.

| | |
|---|---|
| Upstream | https://github.com/argoproj/argo-cd (CNCF, Go) |
| License | `Apache-2.0` |
| Program | `argocd`, the Argo CD CLI |
| Pinned | `3.6.7` via `github_release` (release `v3.6.7`, 2026-12-15) |
| Catalog | `software_cloud` / `cloud_servers` · tier `open_source_cli` |
| Sign-in | `api_key_guided`: the server's host in `ARGOCD_SERVER` and an account's API token in `ARGOCD_AUTH_TOKEN` |
| Runs | `any_node` on macos, linux |

## Provenance

GitHub release `v3.6.7` of `argoproj/argo-cd`: each platform's CLI is a single raw
binary. Every SHA-256 was computed from a fresh download and matches both the
release's `cli_checksums.txt` and the digest GitHub shows for the asset.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `argocd-darwin-arm64` | `168a58e90048f265b832d404e6fc892067279c8d7f163a8b28c6840bf3571404` | match | match |
| `darwin_x86_64` | `argocd-darwin-amd64` | `074d70b74141389e105e8a774273fd7e858ba1604ae6d4f8fe0bf730d6c05d47` | match | match |
| `linux_x86_64` | `argocd-linux-amd64` | `ba0626c66c1edb9f2e0b19ed3bae641c9994c915abb586e3ff226a58bd19034b` | match | match |
| `linux_arm64` | `argocd-linux-arm64` | `073bd0bb7efd6c3d095aeed40b251e59146cec8cb29b75131a343c9679864bc4` | match | match |

The release also publishes SLSA provenance (`argocd-cli.intoto.jsonl`) and an SBOM.

## Run on Linux x86_64 (2026-12-18)

- `argocd version --client` printed `argocd: v3.6.7+803c55c`, commit
  `803c55c4f03d8800ec228b9c24dd302c23df2ec1`, tree state clean, Go 1.27.5.
- With no server it exits with `Argo CD server address unspecified`; with
  `ARGOCD_SERVER` and `ARGOCD_AUTH_TOKEN` set it reads both from the environment and
  dials only that server.
- Every Read-only command below exists in this version (`<command> --help` exits 0).

## Read-only

`runtime.tier_subcommands.read_only` holds a Read-only grant to these commands,
whatever the token may do: `version`; `app list`, `get`, `diff`, `logs`,
`history`, `manifests`, `resources`, `get-resource`; `appset list`, `get`;
`cluster list`, `get`; `proj list`, `get`, `role list`, `windows list`; `repo list`,
`get`; `repocreds list`; `cert list`; `gpg list`; `account get-user-info`, `get`,
`list`, `can-i`.

Standard and Admin add `app sync`, `rollback`, `delete`, `set`, `actions run` and
the other writes. Argo CD's own RBAC on the token's account is the second line:
the setup screen suggests `role:readonly` for Read-only.

## Blocked subcommands

- `login`, `logout`, `relogin`, `configure`, `context` (and its alias `ctx`): sign-in
  and local config.
  Pill gives the token through `ARGOCD_AUTH_TOKEN`; these would write or switch the
  profile's config file.
- `admin`: talks to Kubernetes directly through the node's kubeconfig, and
  `admin dashboard` starts a local web server.
- `account session-token` prints the token; `account generate-token` mints a new
  one; `proj role create-token` (alias `token-create`) mints and prints a project
  role's token, blocked under `proj` and its alias `project` alike; `account bcrypt` and `account update-password` handle passwords.
- `cluster add`: reads the node's kubeconfig and installs a service account on that
  cluster.
- `app edit`, `proj edit` (and `project edit`): open an interactive editor.

## Blocked flags (`runtime.blocked_flags`)

- `--server`, `--auth-token`, `--config`, `--argocd-context`: a call can never send
  the kept token to another server, or point the CLI at another config or context.
- `--core`, `--port-forward`, `--port-forward-namespace`, `--kube-context`: these
  bypass the API server and use the node's kubeconfig.
- `--insecure`, `--plaintext`: certificate checks and TLS stay on.
- `--client-crt`, `--client-crt-key`, `--server-crt`: read certificate files from
  the node.

Verified against `argocd --help` for 3.6.7: all are global flags, and none has a
short form. The CLI's flag parser is case-sensitive and takes no abbreviations, and
command aliases (`ctx`, `project`) are blocked by name beside the commands.

## Telemetry and updates

No telemetry and no update check in the CLI. `no_auto_update` is `true`; pill's
baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`
and `DISABLE_TELEMETRY=1`. The `ARGOCD_*_OTLP_*` settings in the binary belong to
Argo CD's server components, not the CLI.

## Webhooks and listeners

None. No triggers; `admin dashboard` (the one local listener) is blocked with
`admin`.

## Triggers

None yet. `apps.status_changed`, a poll of `argocd app list -o json`, is held back.

- It prints whole apps. Their Helm `parameters`, `values` and `valuesObject` and their plugins' `env` can hold secrets in clear, and the app's history repeats them. `-o` takes `wide`, `name`, `json` or `yaml` alone, so nothing leaves them out.
- It waits until a trigger can name the fields it passes on: `metadata`, `spec.project`, `status.sync.status` and `status.health.status`.

## Profiles

Each profile has its own XDG folders and its own `ARGOCD_CONFIG_DIR`, so nothing
reads or writes the node user's `~/.config/argocd`. `permissions.network` is left
out: the server is each member's own host, which the manifest cannot know. The
server field is a `host` field, so a run from another machine may reach that one
host (and no other). Like every connected integration, it is reachable from other
machines and sandboxes by default once a project has an access grant; the owner
can turn that off with the "Other machines and sandboxes" switch in Settings. That
path goes through an egress proxy that dials ports 80 and 443 only, so a server on
another port (such as `:8443`) is reachable only from runs on the machine that keeps
the connection.

## Advisories

On 2026-12-18: OSV for `Go:github.com/argoproj/argo-cd/v3@3.6.7`, none. The
repository's 80 GitHub security advisories all name fixed versions at or below
`3.6.7`; the newest (GHSA-32j2-vqvw-hj3m, GHSA-43vj-mr2c-f2gw, GHSA-88wr-8qw5-5gwv,
GHSA-fjhc-m6c2-3224) are fixed in `3.6.7` itself, the version pinned here.
