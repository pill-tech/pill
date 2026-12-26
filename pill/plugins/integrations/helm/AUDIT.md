# Helm: audit

`dev.pill.helm` · package `0.1.0` · audited 2026-12-13.

| | |
|---|---|
| Upstream | https://github.com/helm/helm |
| License | `Apache-2.0` |
| Program | `helm` |
| Pinned | `4.3.3` via `github_release` |
| Catalog | `development` / `cloud_infra` · tier `open_source_cli` |
| Sign-in | `none` |
| Runs | `any_node` on macos, linux |

## Provenance

Official Helm downloads `get.helm.sh/helm-v4.3.3-<os>-<arch>.tar.gz` (the release `helm/helm` `v4.3.3` links them; GitHub holds no binaries).

Every SHA-256 computed from the downloaded file matches the upstream `<file>.sha256sum` published beside it and the sum printed in the GitHub release notes.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `helm-v4.3.3-darwin-arm64.tar.gz` | `f9159afca8952e25e7fd4f9b74b07cb402b11a6c38c5366f930cfd2ef27f5462` | match | n/a |
| `darwin_x86_64` | `helm-v4.3.3-darwin-amd64.tar.gz` | `5507653dc84c6df03802241446486777b421737ea15cf16f5bc59db8b31244fe` | match | n/a |
| `linux_x86_64` | `helm-v4.3.3-linux-amd64.tar.gz` | `6cdf79e68da335e67f615c89c9ff090ff4733dbfef5ee8fd5f93ffbdd7460656` | match | n/a |
| `linux_arm64` | `helm-v4.3.3-linux-arm64.tar.gz` | `4df87b2eb63600185b960efb3eb16524e4cc50a0165555943639fae4ca462637` | match | n/a |

## Telemetry and updates

No telemetry or update check.

`no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

## Blocked subcommands

`plugin install` (alias `add`) and `plugin update` (alias `up`), which fetch and run plugin hooks.

## Webhooks and listeners

None. The manifest declares no triggers, and no subcommand it allows opens an inbound listener or tunnel.

## Triggers

None yet. `releases.changed`, a poll of `helm list --all-namespaces --max 0 -o json`, is held back.

- **It cannot run as a trigger does.** Pill runs a trigger confined to the hosts its manifest names. A cluster's address is the member's own, so none is named, and the machine's kubeconfig is out of reach.
- What it prints is safe to pass on: seven columns, never a release's values. `--max 0` lifts Helm's cap of 256. Run on the pinned 4.3.3 against a live cluster.

## Profiles

Single profile. Helm follows the profile's XDG folders (`HELM_*_HOME` default to them); the cluster comes from the node's kubeconfig.

## Advisories

OSV query for `Go:helm.sh/helm/v4@4.3.3` on 2026-12-13: no known vulnerabilities.

## Notes

- `permissions.network` is left out: at runtime Helm talks to the member's cluster and chart repositories, which the manifest cannot know. `get.helm.sh` is the install host only.
- The archive keeps the binary at `<os>-<arch>/helm`, which differs per platform, so `asset_pattern` is left out until the installer takes per-platform patterns and gzip.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--post-renderer` (global)
- `--post-renderer-args` (global)
- `--kubeconfig` (global)
- `--repository-config` (global)
- `--registry-config` (global)

Verified against Helm 4.3.3 (`helm --help`, `pkg/cli/environment.go`, `pkg/cmd/flags.go`): `--kubeconfig`, `--repository-config` and `--registry-config` are global with no short form; `--post-renderer` / `--post-renderer-args` exist on `install`, `template` and `upgrade` only, and are blocked everywhere. In Helm 4, `--post-renderer` names a postrenderer-type plugin (plugins run code), not an executable path. `--kubeconfig` is blocked so a caller cannot point Helm at a kubeconfig whose `exec:` credential plugin runs a program; the node's default kubeconfig (`KUBECONFIG` or `~/.kube/config`) still applies. Residual: `--kube-apiserver`, `--kube-token`, `--kube-ca-file`, `--kube-insecure-skip-tls-verify` and a chart pull's `--insecure-skip-tls-verify` / `--plain-http` are not blocked; they carry no pill secret.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEEP**. Reason: `works against each member's own cluster API and chart repos: no permissions.network can name them; kubeconfig exec: plugins run code`.

- **Bar 1, egress.** `permissions.network` is absent (see Notes): a cluster's API server is any host, often a private address, and chart repositories and OCI registries are any host. Under egress confinement a call from elsewhere reaches none of them, so `install`, `upgrade`, `list`, `status`, `repo update` and remote `pull` all fail. Listing hosts would only allow the few a manifest can guess, and a wildcard broad enough to work (`*`) is exactly what bar 1 forbids.
- **Bar 3, local code.** A kubeconfig's `users[].exec` runs a credential plugin (`kubelogin`, `aws`, `gke-gcloud-auth-plugin`): refused at exec when called from elsewhere, but the cluster model depends on it. Helm 4 plugins include in-process Wasm plugins as well as subprocess plugins, so an installed plugin is code that runs; `plugin install|add|update|up` stay blocked, and `--post-renderer*` too. Residual flags `--kube-apiserver`, `--kube-token`, `--kube-insecure-skip-tls-verify`, `--plain-http` carry a caller's own values, and egress denies the hosts they name.
- **Bar 2.** `auth.flow` is `none`; Helm holds no Pill secret. `registry login` / `repo add --password` write a caller's own credentials into the profile's Helm config, which later runs reuse.
- Helm is a local infra tool that depends on the member's kubeconfig and chart sources, which this audit keeps. Nothing new is blocked.
- **Bar 4, smoke (once promotable).** `helm show chart oci://registry-1.docker.io/bitnamicharts/nginx` against a public OCI registry, if that host were ever allowed. Today it is refused at egress.

## Reachable from elsewhere by default (2026-12-20)

The verdicts above were written when an integration was reached from other machines only once the owner turned that on. That is no longer so: every connected integration, Helm included, is reachable from the owner's other machines and sandboxes by default, once a project has an access grant for it, and the owner turns it off for a connection with the "Other machines and sandboxes" switch in Settings. A call from elsewhere still runs on the machine that keeps the connection, in a scratch folder of its own, with network access only to the hosts `permissions.network` names and no programs but its own, its interpreter and its named helpers; its sign-in and saved secrets never leave that machine. The blocks below hold for every caller, the owner's own agents included.

- **No manifest change.** It works against each member's own cluster API and chart repositories, which `permissions.network` cannot name, so from elsewhere it reaches none of them and its calls fail. kubeconfig `exec` credential plugins run code; from elsewhere they are refused at exec.
- **Still open (trade-off).** On the machine that keeps it, Helm acts with whatever the kubeconfig's identity may do. Give the profile's credential the narrowest scope the granted projects need, or turn the switch off.
