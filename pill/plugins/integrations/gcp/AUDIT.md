# Google Cloud: audit

`dev.pill.gcp` · package `0.1.0` · audited 2026-12-18, sign-in 2026-12-23.

| | |
|---|---|
| Upstream | Google Cloud CLI (`gcloud`), Google's own SDK: https://cloud.google.com/sdk |
| License | `Apache-2.0` |
| Program | `gcloud` |
| Install | `system_binary`: the node's own Google Cloud CLI, never installed by pill (see below) |
| Upstream release at audit | 596.0.1 (core 2026.12.17) |
| Catalog | `software_cloud` / `cloud_servers` · tier `open_source_cli` |
| Sign-in | One way, a Google account: `oauth_pkce`, gcloud's own `auth login --no-launch-browser`, its code pasted back (see Sign-in) |
| Runs | `any_node` on macos, linux |

## Why `system_binary` with no pinned version

Google ships the CLI as one archive per platform from
`dl.google.com/dl/cloudsdk/channels/rapid/downloads/`. Version 596.0.1 was
downloaded and measured on 2026-12-18:

| Archive | Size | SHA-256 | Files | Unpacked | Bundled Python |
|---|---|---|---|---|---|
| `google-cloud-cli-596.0.1-linux-x86_64.tar.gz` | 87.9 MB | `75a98e5fd27078170a9ad33ff87a630d1248595cacf91b464a9c341b2213de61` | 37,202 | 416 MB | yes (3.14.11) |
| `google-cloud-cli-596.0.1-linux-arm.tar.gz` | 85.7 MB | `e0fff126166fb79a68c069db7603c8614a934160ca2077330f822359b8323b00` | 37,200 | 406 MB | yes |
| `google-cloud-cli-596.0.1-darwin-arm.tar.gz` | 55.6 MB | `1d1a08e750c51f2d5864fec2b56231771e47718f80c887fab887d7a73730f3f3` | 32,526 | 324 MB | no |
| `google-cloud-cli-596.0.1-darwin-x86_64.tar.gz` | 55.7 MB | `295e463724b6c30d22b8cf7c8ad2412b5daf4c925d39389afa62319d670d1239` | 32,526 | 324 MB | no |

Every archive holds over 32,000 files, past the 20,000-file limit a node unpacks
from any release (a limit no manifest may raise). The macOS archives carry no
Python, so they would run on whatever Python the node has. And `gcloud` itself is
a `#!/bin/sh` launcher (`google-cloud-sdk/bin/gcloud`) for the bundled or system
Python. So pill does not install it: it runs the `gcloud` the member installed
with Google's own installer or package (`apt`/`dnf` `google-cloud-cli`, Homebrew's
`google-cloud-sdk`), which also keeps its components in step with it.

Because the manifest names no version, the daily audit has nothing to compare
with an advisory; it reports the newest release for reference. Updates stay the
member's: the component manager's own commands are blocked (`components`) and its
update check is off.

## Run on Linux x86_64 (2026-12-18, 596.0.1)

- `gcloud version` printed `Google Cloud SDK 596.0.1`, `core 2026.12.17`,
  `bundled-python3-unix 3.14.11`.
- With this manifest's `env_overrides`, `gcloud info --format=json` and
  `gcloud config list --all` report `core/disable_usage_reporting = true`,
  `component_manager/disable_update_check = true`, `core/disable_prompts = 1` and
  `survey/disable_prompts = true`, each read from the environment.
- Every Read-only command below exists in 596.0.1 (`gcloud <command> --help`
  exits 0).

## Telemetry and updates

- Usage reporting is off: `CLOUDSDK_CORE_DISABLE_USAGE_REPORTING=true`.
- The component manager's update check is off:
  `CLOUDSDK_COMPONENT_MANAGER_DISABLE_UPDATE_CHECK=true`.
- Prompts and surveys are off: `CLOUDSDK_CORE_DISABLE_PROMPTS=1`,
  `CLOUDSDK_SURVEY_DISABLE_PROMPTS=true`.
- `no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`,
  `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No
  override touches TLS, proxies or certificates.

## Sign-in

Read in gcloud core `2026.12.17` (596.0.1,
`google-cloud-sdk-core-20261217203511.tar.gz`, SHA-256
`80343d2f28bc92717578f34069d063237f1156cc1889993366b3dead09ffb488`).

**A Google account, the one way in.** The client is Google's own, the one built
into gcloud: no client of Pill's, no secret of it here, Google's own consent
screen.

- `login_args` `auth login --no-launch-browser --force`: `RemoteLoginWithAuthProxyFlow`
  (`core/credentials/flow.py`) prints an `https://accounts.google.com/o/oauth2/auth`
  page on standard error, opens no listener and no browser, then reads one line with
  Python's `input()` (`PromptForAuthCode`). `input()` is not a gcloud prompt, so
  `CLOUDSDK_CORE_DISABLE_PROMPTS=1` stays on: it answers only the Compute Engine and
  Cloud Shell "are you sure" questions (`PromptContinue`, default yes).
  `--force` never reuses an account already there.
- `login_stdin_code`: the code Google's page shows is written once to that program's
  standard input, which is then closed. It is in no argument, no variable, no file and
  no log, and is scrubbed from what gcloud prints.
- The sign-in is kept in the profile's own `CLOUDSDK_CONFIG` (`credentials.db`,
  `access_tokens.db`), never `~/.config/gcloud`. It is gcloud's own store: readable by
  the node's user, not sealed by Pill.
- `logout_args` `auth revoke --all`: revokes it at Google and removes it there.
- `CLOUDSDK_CORE_CHECK_GCE_METADATA=false` (`env_overrides`): on a Google Cloud VM, `gcloud` never falls back to
  the VM's own service account from its metadata server. With nobody signed in to the profile, a call fails.
- An agent never signs in, out or as another account: `auth` and `--account` stay
  blocked, and the owner's steps alone may run them.
- It asks for nothing else, a default project included: Settings gives access, and which project a call uses is the
  call's own `--project`.
- It acts as the member, with all of the member's own roles. A Read-only grant is held
  to `tier_subcommands` alone, with no narrower account's roles behind it.

**No key of the member's own.** The service account key (`api_key_guided`,
`CLOUDSDK_AUTH_CREDENTIAL_FILE_OVERRIDE`) and its optional default project
(`CLOUDSDK_CORE_PROJECT`) were removed on 2026-12-23 on the owner's decision: a Google account alone. A profile that signed in
with a key before then is read as a Google account's: its key is given to no run, stays
sealed on its machine until the profile is removed, and its owner signs in once with an account. One that had a default project set still
holds that value, which is no field any more, so the hub refuses its runs and its
sign-in: remove that profile and add it again.

## No Pill server in the sign-in or data path

Hard invariant (owner, 2026-12-22): Pill Technologies OÜ runs nothing that takes part in this sign-in or
in the calls made with it, and has no way to see the member's Google Cloud sign-in or data.

- **No Pill redirect, client, broker or proxy.** No `pill.dev` or `pill.link` address is a redirect URI,
  and there is no OAuth client of Pill's, no token broker and no server-side proxy. The client is Google's
  own public one, inside `gcloud`; the page that shows the code is Google's (`sdk.cloud.google.com/authcode.html`).
- **Sign-in.** The member approves on Google's page in their own browser and pastes its code into Pill. The
  code goes over the member's own hub to their own machine, once. There `gcloud` exchanges it with Google
  directly (`oauth2.googleapis.com`). The hub is the member's, self-hosted; it hands the code on and keeps it nowhere.
- **What is kept.** The sign-in stays on that machine, in the profile's own folder (`CLOUDSDK_CONFIG`). It is
  never sent to the hub, nor to Pill.
- **Data.** `gcloud` calls Google's APIs from that machine. What a command prints goes to the member's own hub
  and to the thread that asked for it, so to the model provider the member chose for that thread; never to Pill.
- **The one Pill service that may carry traffic.** With the optional `pill.link` relay on (off by default), a
  remote screen reaches the member's hub through it, a pasted code and a thread's text included. That traffic
  is end-to-end encrypted between screen and hub with keys the relay never has: it passes ciphertext it
  cannot read (`SECURITY.md`, "Remote relay").

`google_cloud_and_firebase_sign_in_with_a_google_account_alone` (`crates/plugin/tests/integration_manifest.rs`)
fails if either manifest gains an OAuth client of its own or names a Pill host.

## Read-only

`runtime.tier_subcommands.read_only` holds a Read-only grant to these commands,
whatever roles the account has: `info`, `version`, `projects list`, `projects describe`, `projects get-iam-policy`, `organizations list`, `organizations describe`, `resource-manager folders list`, `resource-manager folders describe`, `services list`, `billing accounts list`, `billing projects describe`, `compute instances list`, `compute instances describe`, `compute instances get-serial-port-output`, `compute disks list`, `compute disks describe`, `compute networks list`, `compute networks describe`, `compute networks subnets list`, `compute firewall-rules list`, `compute firewall-rules describe`, `compute addresses list`, `compute forwarding-rules list`, `compute backend-services list`, `compute url-maps list`, `compute images list`, `compute instance-groups list`, `compute instance-templates list`, `compute machine-types list`, `compute operations list`, `compute regions list`, `compute zones list`, `compute project-info describe`, `container clusters list`, `container node-pools list`, `container node-pools describe`, `container operations list`, `run services list`, `run services describe`, `run revisions list`, `run revisions describe`, `run jobs list`, `run jobs describe`, `run jobs executions list`, `functions list`, `functions describe`, `functions logs read`, `app services list`, `app versions list`, `app describe`, `logging read`, `logging logs list`, `logging sinks list`, `logging metrics list`, `monitoring dashboards list`, `monitoring dashboards describe`, `monitoring policies list`, `sql instances list`, `sql instances describe`, `sql databases list`, `sql operations list`, `sql backups list`, `storage buckets list`, `storage buckets describe`, `storage objects list`, `storage objects describe`, `storage ls`, `storage du`, `iam service-accounts list`, `iam service-accounts describe`, `iam roles list`, `iam roles describe`, `pubsub topics list`, `pubsub topics describe`, `pubsub subscriptions list`, `pubsub subscriptions describe`, `secrets list`, `secrets describe`, `secrets versions list`, `kms keyrings list`, `kms keys list`, `dns managed-zones list`, `dns managed-zones describe`, `dns record-sets list`, `artifacts repositories list`, `artifacts repositories describe`, `artifacts docker images list`, `builds list`, `builds describe`, `builds log`, `scheduler jobs list`, `tasks queues list`, `redis instances list`, `spanner instances list`, `bigtable instances list`, `dataflow jobs list`, `dataproc clusters list`, `composer environments list`, `workflows list`, `eventarc triggers list`, `deploy delivery-pipelines list`, `deploy releases list`, `deploy rollouts list`, `asset search-all-resources`, `recommender recommendations list`, `quotas info list`.

Nothing at Google narrows it further: the account keeps its own roles, so this list is
what holds a Read-only grant.

`container clusters describe` is left to Standard: on an older GKE cluster that
still has basic authentication or a client certificate, it returns `masterAuth`
(the cluster's legacy password or client key) to a key holding
`container.clusters.getCredentials`, as an Editor or Owner key does.

## Blocked subcommands

`components`, `init`, `auth`, `config`, `feedback`, `survey`, `docker`, `cloud-shell`, `emulators`, `alpha`, `beta`, `compute ssh`, `compute scp`, `compute start-iap-tunnel`, `compute connect-to-serial-port`, `compute config-ssh`, `run services proxy`, `sql connect`, `container clusters get-credentials`, `iam service-accounts keys create`, `workstations ssh`, `workstations start-tcp-tunnel`, `app instances ssh`, `app instances scp`, `artifacts print-settings`, `container fleet memberships get-credentials`, `container hub memberships get-credentials`, `container aws clusters get-credentials`, `container azure clusters get-credentials`, `container attached clusters get-credentials`, `edge-cloud container clusters get-credentials`, `anthos auth login`, `compute tpus tpu-vm ssh`, `compute tpus tpu-vm scp`, `compute tpus queued-resources ssh`, `compute tpus queued-resources scp`, `sql generate-login-token`, `storage hmac create`, `iam service-accounts keys upload`, `iam service-accounts sign-jwt`, `iam service-accounts sign-blob`, `meta`, `preview`, `app browse`, `app open-console`.

- `auth`, `config`, `init`: sign-in and local config. `auth print-access-token` and
  `print-identity-token` would print tokens minted from the account's sign-in.
- `components`: installs, updates and removes parts of the SDK.
- `alpha`, `beta`, `preview`: preview surfaces that can ask to install components,
  and that repeat the blocked commands under another prefix (`preview` is empty in
  596.0.1, but the installed version is the member's). `meta`: the hidden developer
  group (`daemon`, `debug`, `test`, `generate-help-docs`, `cli-trees`).
- `emulators`, `run services proxy`, `compute start-iap-tunnel`,
  `workstations start-tcp-tunnel`: start local listeners or tunnels.
- `compute ssh`, `compute scp`, `compute tpus tpu-vm ssh`/`scp`,
  `compute tpus queued-resources ssh`/`scp`, `compute connect-to-serial-port`,
  `compute config-ssh`, `cloud-shell`, `sql connect`, `workstations ssh`,
  `app instances ssh`, `app instances scp`: remote shells, or writes to the node
  user's SSH keys and config.
- `container clusters get-credentials`, `container fleet memberships
  get-credentials`, `container hub memberships get-credentials`,
  `container aws|azure|attached clusters get-credentials`,
  `edge-cloud container clusters get-credentials`, `anthos auth login`: write the
  node user's kubeconfig (on macOS `HOME` is the machine's own; on Linux each
  profile gets its own `HOME`, so they would write there instead).
- Credentials printed or minted from the account: `iam service-accounts keys create`
  (a new long-lived key), `iam service-accounts keys upload` (registers a key the
  caller holds), `iam service-accounts sign-jwt` and `sign-blob` (self-signed
  tokens), `storage hmac create` (prints a new HMAC secret),
  `sql generate-login-token` (prints a token minted from the account).
- `artifacts print-settings`: prints registry settings that can carry a token.
- `app browse`, `app open-console`: open a browser on the machine.
- `docker`: writes the node user's Docker config. `feedback`, `survey`: send to
  Google.

Each was checked to exist in 596.0.1 (`--help` exits 0). Because the installed
version is the member's, Google can add a command these do not name; the list is
re-checked against each new release this audit is renewed for.

## Blocked flags (`runtime.blocked_flags`)

`--flags-file` (reads more flags from a file, past these checks), `--log-http`
(logs requests with their `Authorization` header), `--credential-file-override`,
`--access-token-file`, `--configuration`, `--account` and
`--impersonate-service-account` (another credential than the profile's account: a
call could act as any service account it may mint tokens for). gcloud refuses abbreviated flags
(`--log-h`, `--impersonate=` exit 2), so the exact names suffice.

## Runs from another machine

A run from another machine or a sandbox is held to the program's own folders. For
an installed SDK that is not enough today: `gcloud` is a launcher for a Python that
lives elsewhere in the SDK (Homebrew's Caskroom, `/usr/lib/google-cloud-sdk`,
`~/google-cloud-sdk`), and those folders are not recognised as the program's own.
Such a run cannot start gcloud's Python, so the connection is best used on the
machine that keeps it until that is supported.

## Webhooks and listeners

None. No triggers; the commands that listen are blocked above.

## Triggers

None yet. `logs.error` (`gcloud logging read severity>=ERROR`) and `instances.status_changed` (`gcloud compute instances list`) are held back.

- **They cannot run as a trigger does.** Pill runs a trigger confined, as it does a call from another machine, and such a run cannot start gcloud's Python (Runs from another machine, above).
- **For when they return.** `logging read` needs a `--limit`, or it reads every entry of the last day. The VM list needs `--format=json(id,name,status,...)`: plain `json` prints an instance's metadata, its startup script and SSH keys included.

## Profiles

Each profile has its own XDG folders and its own `CLOUDSDK_CONFIG`, so nothing
reads or writes the node user's `~/.config/gcloud`. A call names its own project
(`--project`). `HOME` is isolated per profile on Linux only; on
macOS it stays the machine's own.

## Advisories

Google publishes Cloud CLI fixes in its release notes
(https://cloud.google.com/sdk/docs/release-notes), not as OSV records; with no
pinned version, which build a node runs is the node's to keep current.
