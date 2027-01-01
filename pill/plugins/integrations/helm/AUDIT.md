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
| Runs | `any_node` on macos, linux, windows |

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

Since 2027-01-01 a call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run. A plugin left in `data/helm/plugins` ran at the next `helm` call on the machine itself, where nothing confines it, and a repository changed in `repositories.yaml` is where the next chart comes from: checked on 2027-01-01 with the pinned version. Such a call reaches no cluster, repository or registry (below), so it has no use for the ones the profile keeps. The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/helm-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted: add again the repositories, registry sign-ins and plugins you need, on the machine itself. Removing the profile deletes its part of it too.

## Advisories

OSV query for `Go:helm.sh/helm/v4@4.3.3` on 2026-12-13: no known vulnerabilities.

## Notes

- `permissions.network` is left out: at runtime Helm talks to the member's cluster and chart repositories, which the manifest cannot know. `get.helm.sh` is the install host only.
- The archive keeps the binary at `<os>-<arch>/helm`, which differs per platform, so `asset_pattern` is left out; with no pattern pinned, the node takes the shallowest file named `helm` (`helm.exe` on Windows) in the unpacked archive, and refuses the release if two are equally shallow. Per-platform `asset_patterns` could pin each path instead.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--post-renderer` (global)
- `--post-renderer-args` (global)
- `--kubeconfig` (global)
- `--repository-config` (global)
- `--registry-config` (global)
- `--kube-apiserver`, `--kube-token`, `--kube-ca-file`, `--kube-tls-server-name`, `--kube-insecure-skip-tls-verify`, `--kube-as-user`, `--kube-as-group` (global)
- `-v`, `--v`, `--vmodule`, `--debug`, `--log-file`, `--log-dir`, `--repository-cache`, `--content-cache`, `--insecure-skip-tls-verify`, `--plain-http`, `--ca-file`, `--pass-credentials-all`, `--pass-credentials` (Read-only alone; see Read-only)

Verified against Helm 4.3.3 (`helm --help`, `pkg/cli/environment.go`, `pkg/cmd/flags.go`): `--kubeconfig`, `--repository-config` and `--registry-config` are global with no short form; `--post-renderer` / `--post-renderer-args` exist on `install`, `template` and `upgrade` only, and are blocked everywhere. In Helm 4, `--post-renderer` names a postrenderer-type plugin (plugins run code), not an executable path. `--kubeconfig` is blocked so a caller cannot point Helm at a kubeconfig whose `exec:` credential plugin runs a program; the node's default kubeconfig (`KUBECONFIG` or `~/.kube/config`) still applies.

The `--kube-` connection flags are blocked at every level, as `kubectl`'s are (2026-12-27). `helm list --kube-apiserver` sent the kubeconfig's own token to the server named, with `--kube-insecure-skip-tls-verify` or with a `--kube-ca-file` of the caller's; `--kube-tls-server-name` loosens the same check, and `--kube-token` signs in as someone else. `--kube-as-user` and `--kube-as-group` act as another user where the cluster lets the member do so. `kubectl` leaves its own two to Admin; Helm's Standard and Admin otherwise do the same, and its permission list says so, so here they are blocked at every level. The machine's kubeconfig decides the cluster, and `--kube-context` picks among its own. Cost: a member who gave a server, a token or another user on the command line adds a context instead.

Still open at Standard and Admin: a chart download's `--insecure-skip-tls-verify`, `--ca-file` and `--plain-http`. They can hand a saved repository or registry password to a server standing in for the real one, or send it unencrypted. `--pass-credentials-all` is open there too, and carries only a username and password given in the same call: for a saved repository Helm goes by the saved entry, and with the flag another host its index named was sent none.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEEP**. Reason: `works against each member's own cluster API and chart repos: no permissions.network can name them; kubeconfig exec: plugins run code`.

- **Bar 1, egress.** `permissions.network` is absent (see Notes): a cluster's API server is any host, often a private address, and chart repositories and OCI registries are any host. Under egress confinement a call from elsewhere reaches none of them, so `install`, `upgrade`, `list`, `status`, `repo update` and remote `pull` all fail. Listing hosts would only allow the few a manifest can guess, and a wildcard broad enough to work (`*`) is exactly what bar 1 forbids.
- **Bar 3, local code.** A kubeconfig's `users[].exec` runs a credential plugin (`kubelogin`, `aws`, `gke-gcloud-auth-plugin`): refused at exec when called from elsewhere, but the cluster model depends on it. Helm 4 plugins include in-process Wasm plugins as well as subprocess plugins, so an installed plugin is code that runs; `plugin install|add|update|up` stay blocked, and `--post-renderer*` too. `--kube-apiserver`, `--kube-token` and `--kube-insecure-skip-tls-verify` are blocked for every caller (see Blocked flags), and egress denies any host `--plain-http` would reach.
- **Bar 2.** `auth.flow` is `none`; Helm holds no Pill secret. `registry login` / `repo add --password` write a caller's own credentials into the profile's Helm config, which later runs reuse (since 2027-01-01 those of a call from elsewhere go in its own folders, gone with the run: see Profiles).
- Helm is a local infra tool that depends on the member's kubeconfig and chart sources, which this audit keeps. Nothing new is blocked.
- **Bar 4, smoke (once promotable).** `helm show chart oci://registry-1.docker.io/bitnamicharts/nginx` against a public OCI registry, if that host were ever allowed. Today it is refused at egress.

## Reachable from elsewhere by default (2026-12-20)

The verdicts above were written when an integration was reached from other machines only once the owner turned that on. That is no longer so: every connected integration, Helm included, is reachable from the owner's other machines and sandboxes by default, once a project has an access grant for it, and the owner turns it off for a connection with the "Other machines and sandboxes" switch in Settings. A call from elsewhere still runs on the machine that keeps the connection, in a scratch folder of its own, with network access only to the hosts `permissions.network` names and no programs but its own, its interpreter and its named helpers; its sign-in and saved secrets never leave that machine. The blocks below hold for every caller, the owner's own agents included.

- **No manifest change.** It works against each member's own cluster API and chart repositories, which `permissions.network` cannot name, so from elsewhere it reaches none of them and its calls fail. kubeconfig `exec` credential plugins run code; from elsewhere they are refused at exec.
- **Still open (trade-off).** On the machine that keeps it, Helm acts with whatever the kubeconfig's identity may do. Give the profile's credential the narrowest scope the granted projects need, or turn the switch off.

## The machine's kubeconfig (2026-12-26)

On Linux every run's `HOME` is its profile's, so Helm looked for `~/.kube/config` there, found none and tried `localhost:8080`. The node now sets `KUBECONFIG` on a Linux machine's own runs: its own `KUBECONFIG` where it has one (full paths alone), else the person's `~/.kube/config`. It is said whether or not the file is there, so a kubeconfig a call from elsewhere left in the profile's `home` (its `exec:` names a program to run) is never read by a run nothing confines. A call from elsewhere is given none, as before. The node's own short list names the two integrations this is for: no manifest can ask for it. On macOS nothing changes: `HOME` is the person's there, `~/.kube/config` is found from it, and the node's own `KUBECONFIG` is not passed on.

Still open: a kubeconfig whose `exec:` plugin has a sign-in of its own (`aws eks get-token`, `gke-gcloud-auth-plugin`) runs that plugin with the profile's `HOME` on Linux, where it finds no `~/.aws` or `~/.config/gcloud`.

## Read-only (2026-12-27)

Before this, a profile kept at Read-only ran anything not blocked: there is no sign-in here for a vendor to hold to reading. A Read-only grant on a Standard or Admin profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand.

20 commands: `version`, `list`, `ls`, `history`, `hist`, `search repo`, `search hub`, `show chart`, `show readme`, `show crds`, `inspect chart`, `inspect readme`, `inspect crds`, `verify`, `dependency list`, `dependency ls`, `dep list`, `dep ls`, `plugin list`, `plugin ls`.

Run on 2026-12-27 with the pinned 4.3.3 against a live Kubernetes 1.31 cluster (k3s), with a release whose values, Secret and notes held a marked password. The cluster was the same after every listed command, and none printed the password.

Left out:

- **What prints a release's values.** `get` in every form. `status` prints the chart's notes, and with `-o json` the values and manifest too. `get metadata` is safe, but `list` and `history` say the same.
- **`template`.** `--output-dir` writes files, and `--dry-run=server` lets a chart read the cluster's Secrets with `lookup`.
- **`lint`.** A chart's own template can print any file named by `--set-file` or `-f`: it printed one.
- **`repo list`.** It prints each repository's address as added, a password typed into it included. `search repo` names the repositories without it.
- **`env`.** It prints `HELM_KUBETOKEN`.
- **What writes.** `install`, `upgrade`, `rollback`, `uninstall`, `test` (it starts pods), `create`, `package`, `pull`, `push`, `dependency build` and `update`, `repo add`, `index`, `remove` and `update`, `registry login` and `logout`, and the other `plugin` commands. `show values` and `show all` print a chart's default values.

Blocked at Read-only, on every listed command, beside the `--kube-` flags above:

- `-v`, `--v` and `--vmodule`: hidden flags of the logging library. `list -v=9` logged the cluster's answer, the stored release with its password in it.
- `--log-file` and `--log-dir`: hidden too. `--log-file` added its lines to a file that was already there.
- `--debug`: it logs a chart's address, a password in it included.
- `--repository-cache` and `--content-cache`: `show` writes the chart it downloads there.
- `--insecure-skip-tls-verify` and `--plain-http`: `show` signs in to a repository or a registry with its saved password. `show chart --insecure-skip-tls-verify` sent one to a server whose certificate it could not check, and `show chart oci://… --plain-http` sent one unencrypted.
- `--ca-file`: it names the certificates to trust. `show chart --ca-file` sent the saved password of a repository, and of an `oci://` registry, to a server standing in for the real one. A repository saved with a `--ca-file` of its own goes by that one and still works. A registry with a private certificate authority must be trusted by the machine itself to be read at Read-only.
- `--pass-credentials-all` and `--pass-credentials`, one flag under two names: no read needs a password sent on to another host.

`-v` is refused inside any one-dash word, so a namespace is given as `-n dev`, not `-ndev`.

Still open: a password typed into a repository's address is printed when a chart's download fails (`repo add --username --password` keeps it out). `show readme` and `show crds` on a folder follow its links, so a link there to another file prints that file.

## Windows (added 2026-12-27)

`windows_x86_64` is [helm-v4.3.3-windows-amd64.zip](https://get.helm.sh/helm-v4.3.3-windows-amd64.zip), SHA-256 `ba71dfd72058f833fdbda342c8679afe934e5685b453c8adb5eea32ed56b8d18`, computed over the download and equal to the one its publisher gives. The program is `windows-amd64/helm.exe`. It imports no Visual C++ runtime (`objdump -p`), which a clean Windows lacks. Pill installs it in its version's folder and runs it from there; `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP` and `TMP` are the profile's own folders, as `HOME` is on Linux. There is no build for Windows on Arm here.

The machine's own kubeconfig is `%USERPROFILE%\.kube\config` there: Pill names it in `KUBECONFIG` for this machine's own runs, as on Linux.

Run on Windows 11 on 2026-12-27, as a standard user on a PC without the Visual C++ runtime: Pill installed it and it started. `helm version` ran through Pill, called from another machine, and `helm show chart` read a public chart repository (started by hand from Pill's install, with the environment Pill gives a run); no cluster was reached.
