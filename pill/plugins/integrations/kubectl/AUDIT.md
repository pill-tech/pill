# Kubernetes (kubectl): audit

Audited 2026-12-18, re-checked 2026-12-19. Sums computed and every check below run in a clean cloud sandbox, against a real Kubernetes API server started there for the purpose.

| | |
|---|---|
| Upstream | https://github.com/kubernetes/kubernetes |
| License | `Apache-2.0` |
| Program | `kubectl` (open_source_cli, runtime `cli`) |
| Pin | `github_release` strategy at exactly `v1.38.0`, from Kubernetes' own release host `dl.k8s.io`; `no_auto_update: true` |
| Auth | `none`: kubectl uses the machine's own kubeconfig (`~/.kube/config`) |
| Category | `software_cloud` / `cloud_servers` |

## Provenance

`https://dl.k8s.io/release/stable.txt` named `v1.38.0` on the audit date. Kubernetes publishes each client binary at `https://dl.k8s.io/release/<version>/bin/<os>/<arch>/kubectl`, with its SHA-256 beside it at the same address plus `.sha256`.

| File | SHA-256 |
|---|---|
| `darwin/arm64/kubectl` | `6a684d35df8804a63611144380b918cbcc0874a316f0c41917fbb1c167b2b978` |
| `darwin/amd64/kubectl` | `6794699814a5bb1f461b8ce06b6c4edde128273810d683032be8a2a752496f68` |
| `linux/amd64/kubectl` | `1926169e7cc6b4db41157ea544fb523ef2bf610602d2685839e5628fea9c6cdd` |
| `linux/arm64/kubectl` | `221b7e17e75568a6b65f8c73e8c2db5392784c0083328b83e9c80e603817eee0` |

Each sum was computed over the downloaded file and is identical to upstream's `.sha256`. The files are bare binaries, so there is no `asset_pattern`. `kubectl version --client` reports `v1.38.0` (Kustomize `v5.8.3`).

## Telemetry and updates

kubectl sends no telemetry and has no update check or self-update command. `env_overrides` sets `KUBECTL_KUBERC=false`, so a `~/.kube/kuberc` file's aliases and default flags never change what a call runs, and `--kuberc` is refused.

## Plugins on PATH

kubectl runs `kubectl-<word>` programs from `PATH` for words it does not know, and, for `create`, `kubectl-create-<word>` for a `create` subcommand it does not know. `env_overrides` also sets `KUBECTL_ENABLE_CMD_SHADOW=false`, but on `v1.38.0` that does **not** stop the `create` case: with a `kubectl-create-foo` on `PATH`, `kubectl create foo bar` ran it with and without the variable. So no level lists an open-ended word: every level lists what it may run, word for word, and `create` is listed only by kubectl's own subcommands (`create deployment`, `create secret`, `create cm` and the rest). Each listed `create` word was run with a `kubectl-create-<word>` program on `PATH`, and none of them reached it. `create -f` is not listed (use `apply -f`), and `plugin` and `edit` (it opens an editor) are blocked at every level.

## Network and flags

Only the API server the machine's kubeconfig names. kubectl folds every `_` in a flag's name into `-` (`--client_key` is `--client-key`), so each refused flag is refused in every spelling: `--insecure-skip-tls-verify` in all 8, `--tls-server-name` in all 4, `--insecure-skip-tls-verify-backend` (on `logs`) in all 16, and the others in both.

Refused at every level:

- connection and credentials: `--server`, `-s`, `--proxy-url` / `--proxy_url`, `--token`, `--username`, `--password`, `--kubeconfig`, `--kuberc`, `--certificate-authority`, `--client-certificate`, `--client-key`, so a call can never send the kubeconfig's token to an address or proxy it chooses or load a key, certificate or CA file from the machine (live, `get pods --proxy-url=<proxy>` against a kubeconfig that skips TLS verification handed the bearer token to the proxy);
- TLS downgrades: `--insecure-skip-tls-verify`, `--tls-server-name`, `--insecure-skip-tls-verify-backend`;
- files kubectl writes: `--profile` and `--profile-output` (a pprof profile, written over any file named, or `profile.pprof` in the working folder) and `--cache-dir` (discovery read back from a folder the call names). Blocking `--profile` also takes `kubectl debug --profile` away at Admin; `debug` keeps its default profile.

`--context`, `--cluster`, `--user` and `-n` choose within that kubeconfig. `--as`, `--as-group`, `--as-uid` and `--as-user-extra` (impersonation, as far as the cluster's RBAC allows it) are refused below Admin, in every spelling. A tunnel stays on loopback and filtered: `port-forward --address`, and `proxy --address`, `--accept-hosts`, `--disable-filter` (both spellings each) and `--www`/`-w`, are refused at every level.

## Levels

- **Read-only** (231 entries): `get` and `describe` of named built-in kinds only (plural, singular and short names: `pods`, `pod`, `po`, `deployments`, `configmaps`, `events`, `nodes`, `crds` and the rest), plus `logs`, `events`, `api-resources`, `api-versions`, `explain`, `version`, `top`, `config get-contexts`, `config current-context`, `auth can-i` and `auth whoami`. Never listed: Secrets, `all`, `diff`, `config view`, `exec`, `port-forward`, `proxy`, `attach`, `cp`, `debug`, `run`, `apply`, `create`, `patch`, `replace`, `delete`, `scale`, `rollout` or any other change. `-f`, `--filename`, `-k` and `--kustomize` on `get` and `describe`, and `-v`, `--v` and `--vmodule` (debug logs print raw API answers), are refused there.
- **Standard**: Read-only, plus `get` and `describe` of any kind (Secrets, `all` and custom resources included), `diff`, and the changes: `apply`, kubectl's own `create` subcommands but `create token`, `patch`, `replace`, `label`, `annotate`, `scale`, `autoscale`, `rollout`, `set`, `expose`, `delete`, `wait`, `cordon`, `uncordon`, `drain`, `taint`. `get --raw` is refused.
- **Admin**: Standard, plus `get --raw`, `create token` (a service-account token), `exec`, `port-forward`, `proxy`, `attach`, `cp`, `debug`, `run`, `certificate`, `auth`, `config` (`config view` among it), `cluster-info` and `kustomize`.

### What was tried against the live API server

A Secret `db-creds` holding `hunter2-live-value` was created with `kubectl apply`, and plain kubectl, with no Pill rule in front of it, was asked for it every way we know. These all printed the value, a credential or a file, and each is refused at Read-only, by the rule named:

| Call | What plain kubectl does | Refused at Read-only by |
|---|---|---|
| `get secrets -o yaml` | prints the value (base64 and, in `last-applied-configuration`, in clear) | `secrets` is not a listed kind |
| `get SECRETS`, `get Secret`, `get secret.v1.` | lists Secrets: kubectl folds case and takes qualified names | words are matched exactly; none is listed |
| `get pods,secrets` | lists Secrets | a comma list is not a listed kind |
| `get pod/web secret/db-creds -o yaml` | prints the value | a `TYPE/NAME` word is not a listed kind |
| `get all -o yaml` | prints custom resources whose definition says `categories: [all]` | `all` is not listed |
| `get -f secret.yaml -o yaml` | prints the live value of the object the file names | `get -f`, `--filename`, `-k`, `--kustomize` (and the same on `describe`) |
| `get --raw /api/v1/namespaces/default/secrets/db-creds` | prints the value | `get --raw` (below Admin) |
| `diff -f s.yaml` where `s.yaml` also adds an annotation | prints the unchanged `last-applied-configuration` line, value in clear, as context | `diff` is not listed |
| `diff --prune -l app=demo -f cm.yaml` | prints every matching applied Secret whole | `diff` is not listed |
| `diff -f creds.json`, `diff -f http://…/creds.json` | with no cluster, the decode error repeats the file's or the address's body (`Object 'Kind' is missing in '{…}'`) | `diff` is not listed |
| `diff -v=8 -f secret.yaml` | `diff` masks a plain change (`*** (before)`), but its debug log prints the raw API answer | `diff` is not listed; `-v` refused too |
| `config view` | redacts a static `token`, but prints an OIDC auth provider's `client-secret`, `id-token` and `refresh-token`, and exec-plugin `env` values | `config view` is not listed (Admin only) |
| `config view --flatten`, `config view --raw` | print the kubeconfig's bearer token | the same |
| `get pods -o go-template-file=/etc/hostname` | prints a file from the machine | `blocked_arg_prefixes`: `go-template-file`, `jsonpath-file`, `templatefile`, `custom-columns-file` |
| `version --client --profile=heap --profile-output=<file>` | overwrites the file with a gzip pprof | `--profile`, `--profile-output` in every spelling |
| `--client_key=/etc/hostname`, `--certificate_authority=…`, `--insecure_skip-tls_verify`, `proxy --disable_filter` | kubectl reads the `_` spelling as the flag | every spelling is blocked |

And these, which Read-only does run, were checked to print no Secret value: `describe` of a pod or deployment, `logs secret/db-creds` (refused by kubectl), `get pods secret/db-creds` (refused by kubectl: a `TYPE/NAME` word after a type), `get cm -o yaml`, `events -A`, `api-resources`, `explain`, `version`, `auth can-i`, `auth whoami`.

### Standard reads files and addresses

Standard reads files on the machine whole: `create secret generic x --from-file=<path> --dry-run=client -o yaml` (and `create configmap --from-file`) prints any file the call names, encoded or in clear, without reaching the cluster. `apply`, `replace` and `diff -f` also take an `http://` or `https://` address as well as a file, and with an object kubectl cannot read, the decode error repeats the body: the machine can be asked to fetch an address and show what came back, as from any shell there. Standard also reads Secrets. Grant it to projects that may.

## Credentials

None kept by Pill. kubectl reads the machine's kubeconfig, as Helm does; the cluster's RBAC still applies to every call, beneath these levels. For a cluster whose kubeconfig runs a credential plugin (`aws eks get-token`, `gke-gcloud-auth-plugin`, `kubelogin`), that plugin must be installed on the same machine.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no inbound listener is reachable below Admin; `port-forward` and `proxy` bind loopback only. `permissions.public_webhook` is absent, and there are no triggers.
- No TLS downgrades: `--insecure-skip-tls-verify`, `--tls-server-name` and `--insecure-skip-tls-verify-backend` are refused in every spelling, and no `*_INSECURE` or CA-override variable is set.
- Calls from other machines and sandboxes are allowed by default, like every connected integration, once a project has an access grant; the owner can turn them off with the "Other machines and sandboxes" switch in Settings. Such calls run on the machine that keeps the kubeconfig, which never leaves it.

## Triggers

None yet. `events.warning` (`kubectl events --all-namespaces --types=Warning -o json`) and `pods.status_changed` (`kubectl get pods --all-namespaces`) are held back.

- **They cannot run as a trigger does.** Pill runs a trigger confined to the hosts its manifest names. A cluster's address is the member's own, so none is named, and the machine's kubeconfig is out of reach.
- **For when they return, pods need a template.** `-o json` prints each container's `env` values in clear, and 12 pods took 140 KB against Pill's 4 MiB for one output. This prints four fields alone, and `{"items":[]}` for no pods. Run on the pinned v1.38.0 against a local stand-in for the API server; not yet tried through Pill's own argument checks:

  ```
  -o 'go-template={"items":[{{range $i, $p := .items}}{{if $i}},{{end}}{"uid":"{{$p.metadata.uid}}","name":"{{$p.metadata.name}}","namespace":"{{$p.metadata.namespace}}","phase":"{{$p.status.phase}}"}{{end}}]}'
  ```
- `events` sorts oldest first and a poll reads 256 items, so it needs `order: newest_first` to read the newest. `get events` lists every kind in order of namespace, and would miss new ones on a busy cluster.

## Known gaps and design notes

- Custom resources (cert-manager certificates, Argo CD applications and the like) cannot be named one by one, so reading them needs Standard. Standard also reads Secrets.
- Read-only takes `get pods`, `get pod web`, not `get pod/web`, `get pods,svc` or `get all`: run one call per kind. Flags go after the subcommand, or as `--flag=value` before it.
- `logs -f` and `get -w` follow until the run's time limit ends them.

## The machine's kubeconfig (2026-12-26)

On Linux every run's `HOME` is its profile's, so kubectl looked for `~/.kube/config` there, found none and tried `localhost:8080`. The node now sets `KUBECONFIG` on a Linux machine's own runs: its own `KUBECONFIG` where it has one (full paths alone), else the person's `~/.kube/config`. It is said whether or not the file is there, so a kubeconfig a call from elsewhere left in the profile's `home` (its `exec:` names a program to run) is never read by a run nothing confines. Since 2027-01-01 such a call has empty folders of its own in place of the profile's, so it leaves nothing there, kubectl's discovery cache (`~/.kube/cache`, which says what each resource's name means) included; the node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/kubectl-<id>` in its data, and never deletes that, since a kubeconfig's credential plugin may have signed in there; one with nothing in it but empty folders is deleted. Removing the profile deletes its part of it too. A call from elsewhere is given no kubeconfig, as before. The node's own short list names the two integrations this is for: no manifest can ask for it. On macOS nothing changes: `HOME` is the person's there, `~/.kube/config` is found from it, and the node's own `KUBECONFIG` is not passed on.

Still open: a kubeconfig whose `exec:` plugin has a sign-in of its own (`aws eks get-token`, `gke-gcloud-auth-plugin`) runs that plugin with the profile's `HOME` on Linux, where it finds no `~/.aws` or `~/.config/gcloud`.

## Windows (added 2026-12-27)

`windows_x86_64` is [kubectl.exe](https://dl.k8s.io/release/v1.38.0/bin/windows/amd64/kubectl.exe), SHA-256 `c3e0e4e867cb37aa0e84cb40d7a371701381d9d456798d5fa723dc3b440fbd63`, computed over the download and equal to the one its publisher gives. The program is the file itself. It imports no Visual C++ runtime (`objdump -p`), which a clean Windows lacks. Pill installs it in its version's folder and runs it from there; `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP` and `TMP` are the profile's own folders, as `HOME` is on Linux. There is no build for Windows on Arm here.

The machine's own kubeconfig is `%USERPROFILE%\.kube\config` there: Pill names it in `KUBECONFIG` for this machine's own runs, as on Linux.

Run on Windows 11 on 2026-12-27, as a standard user on a PC without the Visual C++ runtime: Pill installed it and it started. `kubectl version --client` ran through Pill, called from another machine; no cluster was reached.
