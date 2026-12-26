# DigitalOcean: audit

`dev.pill.digitalocean` · package `0.1.0` · audited 2026-12-13.

| | |
|---|---|
| Upstream | https://github.com/digitalocean/doctl |
| License | `Apache-2.0` |
| Program | `doctl` |
| Pinned | `2.17.0` via `github_release` |
| Catalog | `development` / `cloud_infra` · tier `open_source_cli` |
| Sign-in | `api_key_guided` |
| Runs | `any_node` on macos, linux |

## Provenance

GitHub Releases `digitalocean/doctl` tag `v2.17.0` (`doctl-2.17.0-<os>-<arch>.tar.gz`); archive holds `doctl`.

Every SHA-256 computed from the downloaded file matches `doctl-2.17.0-checksums.sha256` and GitHub's release-asset digest.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `doctl-2.17.0-darwin-arm64.tar.gz` | `be8edb079c037f67b08efe247dc2adf58047f34b144b821cc57941137c30db73` | match | match |
| `darwin_x86_64` | `doctl-2.17.0-darwin-amd64.tar.gz` | `c43c0146c2637a3d55ed592a43a406deeff0e2070e7decc4c33a23ad1d99e651` | match | match |
| `linux_x86_64` | `doctl-2.17.0-linux-amd64.tar.gz` | `55deff8ada0f2bce3895768f369f26648cbb956d0d0f65750a99d16fdaa5f4de` | match | match |
| `linux_arm64` | `doctl-2.17.0-linux-arm64.tar.gz` | `d1605b496bcf0ee3a34e3188f931f6b3e616621a872f8000d7d20b94f8939b90` | match | match |

## Telemetry and updates

doctl attaches the host's hardware UUID to API requests (`internal/deviceid`); `DOCTL_DISABLE_DEVICE_ID=1` turns that off. `doctl version` queries `api.github.com` for the latest release, so `version` is blocked.

`no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

## Blocked subcommands

- `version`: an update lookup.
- `auth init`: writes the token to a config file.
- `auth login`: OAuth 2.1 in the browser with a local callback server on `http://127.0.0.1/callback` (`internal/oauth/login.go`), then writes the tokens into doctl's config, which is host-shared on macOS (`commands/auth_login.go`).
- `serverless install` and `serverless upgrade`, with the `sandbox` / `sbx` / `sls` aliases: download extra components.
- The `harness-runtime` family and its aliases `hr`, `agent`, `agents`, `ohr` (`commands/agents_help.go`, `agents.go`). It is outside this integration's Droplets/Kubernetes/databases/Apps/DNS scope, and it opens listeners and publishes data: `port-forward` (`net.Listen` on any address, only warning when it isn't loopback), `canvas` and `start-proxy` (local listeners), and `marketplace` `init|publish`, which reads `~/.claude` skills and settings and publishes them as a GitHub gist.

## Webhooks and listeners

None. No subcommand it allows opens an inbound listener or tunnel.

## Triggers

One poll. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `droplets.status_changed` | `doctl compute droplet list --output json` | 60 s | `id`; watches `status` |

- **A list compared with the last one.** The first poll takes note; then each item is `added`, `changed` or `removed`. A removal has only `previous`, so a filter on `current` or `snapshot` never passes one on. Over 1,000 items the poll fails rather than miss any.
- **Every page is read**, and an empty account prints `[]`. Run on the pinned 2.17.0 against a local stand-in for the API.
- **GPU Droplets are left out**: `droplet list` shows them only with `--gpus`, and then shows nothing else.
- The whole item reaches whoever waits on it in `snapshot`, as it reaches an agent that runs the command. It stays on the routine's run; the machine keeps only the watched fields.
- **`apps.deploy_changed` is held back.** `doctl apps list --output json` prints each app's `spec`, and again inside each deployment, with every environment variable not marked `SECRET` in clear. `--format` picks columns of the text output alone, so nothing leaves them out. It waits until a trigger can name the fields it passes on.

## Profiles

Each profile gets its own `DIGITALOCEAN_ACCESS_TOKEN` from pill's keystore, which overrides any token in doctl's config. doctl's config folder is `os.UserConfigDir()/doctl` (`doit.go`). On Linux that follows the profile's `XDG_CONFIG_HOME`, so it is per profile. On **macOS**, Go ignores XDG and uses `~/Library/Application Support/doctl`, which every profile **shares with the node user's own doctl**. Saved contexts and defaults there apply to every profile on a macOS node.

## Advisories

OSV query for `Go:github.com/digitalocean/doctl@2.17.0` on 2026-12-13: no known vulnerabilities.

## Sign-in sheet (2026-12-14)

The key keeps its keystore name, variable and page. It gains the sheet's own words from Pill's sign-in catalog where it has them: the vendor's name for the key, the step title and where to look on the page (`create_label`, `create_note`), and the vendor's own permission names per level (`permissions`).

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--config` (global)
- `-c` (global)
- `--context` (global)
- `--api-url` (global)
- `-u` (global)
- `--access-token` (global)
- `-t` (global)

Verified against doctl 2.17.0 (`commands/doit.go` and `--help`): the root's persistent flags are `-c, --config`, `-u, --api-url`, `-t, --access-token` and `--context`, and no subcommand defines its own `-c`, `-u` or `-t` (source grep of every shorthand). `--config` and `--context` would read another config or saved context (shared with the node user's own doctl on macOS); `--api-url` would send the profile's `DIGITALOCEAN_ACCESS_TOKEN` to another host; `--access-token` would put a token in argv. One-letter `-c`, `-u` and `-t` also match inside a cluster: give short flags separately.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEEP**. Reason: `doctl 2.17 prints DB URIs+passwords (databases get/connection/user), kube and registry creds, across 60+ alias paths`. Read against `digitalocean/doctl` tag `v2.17.0` (refs are `commands/...`).

**What changed since the old reason.** `compute ssh --ssh-command` (`ssh.go` lines 46, 52) now fails at exec, since `ssh` is not the run's own program; it is blocked anyway. Egress is a single exact host (`api.digitalocean.com`), and `--api-url` / `--access-token` / `--config` / `--context` stay blocked, so bar 1 passes.

**Why it stays KEPT (bar 2).** doctl 2.x prints password-bearing connection strings and derived credentials from ordinary read commands, not one named subcommand:
- `databases get`, `databases list`, `databases connection`, `databases user get|list|create|reset`, `databases pool get|list`, `databases replica connection` print `postgresql://doadmin:<password>@...` URIs and user passwords (`displayers/database.go` lines 61-97, 188-257). The group has the aliases `db`, `dbs`, `d`, `database` and sub-aliases (`u`, `p`, `rep`, `r`; `databases.go` lines 57, 917, 1427, 1802).
- `kubernetes cluster kubeconfig show|save|exec-credential` print or write a cluster token, and with SSO they run a local OIDC callback server (`kubernetes.go` lines 1293-1530, SSO at line 1448). The path is `kubernetes|kube|k8s|k` × `cluster|clusters|c` × `kubeconfig|kubecfg|k8scfg|config|cfg` (`kubernetes.go` lines 121, 244, 510): 60 spellings.
- `registry login|docker-config|kubernetes-manifest` and `registries ...` (aliases `reg`, `r`, `regs`, `rs`; `registry.go` lines 62, 92-128, 1124, 1189-1226) print or write registry credentials; `spaces keys create` (`spaces_keys.go`) mints S3 keys; `compute microvm access-token create` (`microvms.go` line 258) mints tokens.
Blocking whole groups (`databases`, `kubernetes`, `registry`) would remove the integration's main jobs, and enumerating every alias of every printer in this fast-growing surface (microvms, GenAI and inference keys, harbor, insights) is not a narrow, provably complete list. `doctl auth token` printed the profile's own token (`auth.go` lines 178, 290-292); it is now blocked.

**Bar 3, local escapes.** Closed already: `auth login` (OAuth with a local callback, `internal/oauth/login.go`), `serverless install|upgrade` (and its aliases), the `harness-runtime` / `agent(s)` family (port-forward, canvas and proxy listeners), `version`. Added now: `compute microvm port-forward` (a local TCP listener on a caller-chosen address, `microvm_port_forward.go` line 159), `compute ssh`, `auth switch` (rewrites the saved context, shared with the node user's own doctl on macOS), `auth token`. Still open, but refused or inert at exec when called from elsewhere: `apps dev build` (docker), `serverless deploy` (node, `do/serverless.go` line 579), `registry login` (docker, `registry.go` line 470).

**Bar 4, smoke (once promotable).** `doctl account get --output json` with a dummy `dop_v1_` token: expect HTTP 401 `Unable to authenticate you` from `api.digitalocean.com`.

**Bar 5, new blocks for regression tests.** `blocked_subcommands`: `auth token`, `auth switch`, `compute ssh`, `compute microvm port-forward`. Must still pass: `test_args`, `compute droplet list -o json`, `auth list`.

## Agent-managed nodes (2026-12-16)

Package `0.3.0` adds `agent_hints.agent_managed_node`: how an agent makes a Droplet with an ephemeral SSH key and cloud-init (`--user-data-file`), puts it behind a Cloud Firewall that allows SSH from the hub, attaches it with `agent_node_attach` (`ssh_tunnel` or `outbound_join`), hands it to a dedicated session, and deletes it with its key and firewall at teardown. It is guidance told to agents and grants nothing: the install, sums, blocked subcommands and flags above are unchanged. Commands named there, against doctl 2.17.0: `compute size list`, `compute image list-distribution`, `compute region list`, `compute ssh-key import --public-key-file`, `compute droplet create --size --image --region --ssh-keys --user-data-file --tag-names --wait`, `compute droplet get`, `compute firewall create --name --tag-names --inbound-rules`, `compute droplet delete --force`, `compute ssh-key delete --force`, `compute firewall delete --force`.

## Agent-managed nodes (2026-12-18)

Package `0.3.1`. Since `5c3f39dad4` the hub keeps one SSH key per project on the hub and shows only its public half (`hub_ssh_public_key`) to that project's threads through `agent_node_list`; `agent_node_attach` takes no key and no key path, dials public addresses only (never loopback, RFC 1918, CGNAT/Tailscale or link-local), and matches `integration_id` against the connection row, which keeps the catalog id (`digitalocean`), not the manifest id (`dev.pill.digitalocean`). The hint said otherwise, so this update aligns it. Guidance only: the install, sums, blocked subcommands and flags above are unchanged.

- **Key.** The agent reads `hub_ssh_public_key`, reuses the account key whose public key or fingerprint matches (`compute ssh-key list`), else registers it once (`compute ssh-key create pill-<project> --public-key`, `commands/sshkeys.go` line 52 at `v2.17.0`; `import` takes a file only). DigitalOcean refuses the same key twice per account.
- **Teardown** drops `compute ssh-key delete`; `droplet delete --force` and `firewall delete --force` stay.
- **Attach** names `integration_id digitalocean`, `ssh.host`, `ssh.user root`, no key.
- Commands added: `compute ssh-key list`, `compute ssh-key create --public-key`. Removed: `compute ssh-key import --public-key-file`, `compute ssh-key delete`.

## Agent-managed nodes: cloud-init as text (2026-12-18)

Package `0.3.2`. `integration_exec` passes argument words alone: no file the agent writes is where a run reads, and no stdin reaches the program. The create step named `--user-data-file <cloud-init.yaml>`, a path no run could read, so it now passes the cloud-init text itself: `compute droplet create ... --user-data '<cloud-init text>'`, and `cloud_init_flag` is `--user-data`.

- **Checked against `v2.17.0`.** `droplet create` takes `--user-data` (an inline string) and `--user-data-file` (a path) as mutually exclusive flags (`commands/droplets.go` lines 84-90); the string goes to the API as given. The pinned binary's `compute droplet create --help` lists `--user-data`, and a parse of the hint's create command with a dummy token reaches the API call (no unknown flag).
- **Blocks held.** No word of the create command names a file or a path: each clears the path guard a proxied run applies (`crates/plugin/tests/agent_managed_nodes.rs`, `the_amn_1_hints_pass_their_cloud_init_as_text`). The blocked subcommands and flags above are unchanged.
- Commands changed: `compute droplet create --user-data-file` is now `--user-data`.

## Reachable from elsewhere by default (2026-12-20)

The verdicts above were written when an integration was reached from other machines only once the owner turned that on. That is no longer so: every connected integration, DigitalOcean included, is reachable from the owner's other machines and sandboxes by default, once a project has an access grant for it, and the owner turns it off for a connection with the "Other machines and sandboxes" switch in Settings. A call from elsewhere still runs on the machine that keeps the connection, in a scratch folder of its own, with network access only to the hosts `permissions.network` names and no programs but its own, its interpreter and its named helpers; its sign-in and saved secrets never leave that machine. The blocks below hold for every caller, the owner's own agents included.

- **Closed now: minted keys and registry credentials.** `spaces keys create` (with the `sp` and `k` aliases: `spaces k create`, `sp keys create`, `sp k create`), `compute microvm access-token create` (with the `access-tokens` and `c` aliases), and `login`, `docker-config` (alias `config`) and `kubernetes-manifest` (alias `k8s`) under `registry` and every alias of it (`registries`, `reg`, `r`, `regs`, `rs`) are blocked. doctl 2.17.0 aliases leaf commands too (`registry.go` lines 115-130 and 1189-1228, `microvms.go` lines 249-264, `spaces.go` line 22, `spaces_keys.go` line 33), so each leaf alias is listed by name. Droplets, firewalls, SSH keys, Apps, Kubernetes cluster lists and the agent-managed node flow keep working.
- **Still open (trade-off).** `databases get`, `databases connection` and `databases user` and the `kubernetes` credential commands still print database passwords and cluster credentials across many alias paths; they are part of everyday database and cluster work. Give the profile's credential the narrowest scope the granted projects need, or turn the switch off.
