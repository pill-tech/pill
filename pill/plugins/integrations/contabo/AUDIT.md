# Contabo: audit

`dev.pill.contabo` · package `0.1.0` · audited 2026-12-17.

| | |
|---|---|
| Upstream | https://github.com/contabo/cntb (official, Contabo GmbH) |
| License | `GPL-3.0` |
| Program | `cntb` (Go 1.23, cobra + viper `v1.9.0` with `gopkg.in/yaml.v2`, OpenAPI-generated client, `golang.org/x/oauth2`) |
| Pinned | `1.7` via `github_release` (tag `v1.7`, commit `f45f76e574f3cfdae50d52a3e646f9563ec90030`, published 2026-07-15) |
| Catalog | `software_cloud` / `cloud_servers` · tier `open_source_cli` |
| Sign-in | `api_key_guided`: fields `client_id`, `api_user`; secrets `client_secret` (`CNTB_OAUTH2_CLIENT_SECRET`), `api_password` (`CNTB_OAUTH2_PASSWORD`), all four delivered in a per-run config file (`profiles.secret_config_file`), tested with `get instances -o json` |
| Runs | `any_node` on macos, linux · level `standard` only · reachable from other machines and sandboxes by default (the owner's switch turns it off) |

## Provenance

GitHub Releases `contabo/cntb` tag `v1.7` (`cntb_v1.7_<os>_<arch>.tar.gz`). Each archive holds `LICENSE`, `README.md` and the static Go binary `cntb` at its root, so `asset_pattern` is `cntb`. The `linux_amd64` binary is a statically linked, stripped ELF x86-64 executable.

Every SHA-256 below was computed from the downloaded file and matches both upstream `checksums.txt` (itself `sha256:a11b162230c7262841437f1e22fcb0312abb2b022f15da67215d2cda8d72e880`) and GitHub's release-asset digest. `windows_amd64.zip` is published but not pinned (no Windows support).

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `cntb_v1.7_darwin_arm64.tar.gz` | `f6d45636b9a55a5ed62c4bc6c8526721f777acb90a96213c49f59c74010c76b6` | match | match |
| `darwin_x86_64` | `cntb_v1.7_darwin_amd64.tar.gz` | `6200ebb4bd36239259fcf15c76f48f81d6fdaca34c6d9aa9d6e38af7b5f4f43d` | match | match |
| `linux_x86_64` | `cntb_v1.7_linux_amd64.tar.gz` | `9ac98e6c384dcc47074d2e8c46316a49d1440f1baaaa1a7dd27e8147ecf312a8` | match | match |
| `linux_arm64` | `cntb_v1.7_linux_arm64.tar.gz` | `2987525454a345ccb984ec3a6c5a0691eadd42021af32a11bf8706bbe23326db` | match | match |

## Telemetry and updates

None. The source at `v1.7` sends its credentials only to the OAuth token URL (`https://auth.contabo.com/auth/realms/contabo/protocol/openid-connect/token`) and its bearer token only to the API base URL (`https://api.contabo.com`), both `cmd/root.go` defaults, both blocked from callers as flags. The bucket and object commands (`cmd/buckets/`, `cmd/objects/`) also open a minio S3 client against the object storage's own endpoint, the `s3Url` the API returns for it (`ObjectStorageResponse.s3Url`, a host per region), with the S3 keys fetched from the API; that host is not in `permissions.network`, so those commands fail when called from another machine or a sandbox (reachable by default, until the owner's switch turns it off), and the two that read and write this machine's files are blocked (below). No update check. `no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`.

## Credentials: why a config file

`cmd/root.go` `initConfig` reads its four credentials (`oauth2-clientid`, `oauth2-client-secret`, `oauth2-user`, `oauth2-password`) from viper: the flags of those names, then `viper.AutomaticEnv()` with env prefix `cntb`, then a YAML config file. viper's `AutomaticEnv` keeps the key's hyphens (no `SetEnvKeyReplacer`), so the variables it would read are `CNTB_OAUTH2-CLIENT-SECRET` and friends: names no shell or pill profile can set. Passing them as flags would put them in the process list. So pill writes them into a file of the run's own and points `--config` at it (`profiles.secret_config_file`):

- The node writes `<pill data>/integrations/runs/secrets-<uuid>/config.yaml` before every run, an agent's call and the owner's own sign-in check alike: a `0700` folder made for that run, the file `0600`, made new (`O_CREAT | O_EXCL | O_NOFOLLOW`), synced, and overwritten with zeros and removed when the run ends (a crash leaves it to the next start's sweep).
- The secrets travel as their keystore variable names only (`CNTB_OAUTH2_CLIENT_SECRET`, `CNTB_OAUTH2_PASSWORD`) and are filled on the hosting machine; they are withheld from cntb's environment, and every run's output is scrubbed of them as kept and as the file writes them. The Client ID and API user are non-secret profile fields the hub renders.
- Every key and value is double-quoted (`"oauth2-password": "..."`), every control character, the line separators and the non-characters escaped, so YAML 1.1 (`gopkg.in/yaml.v2`, what viper `v1.9.0` decodes with) never reads a password as a boolean, a null or a number. The gate checks the exact file against Python's YAML reader and against this `cntb` binary itself (its token request carries the four values back byte for byte).
- The file is written even before a secret is kept (holding what the profile has, `{}` for nothing): with `--config` given, `initConfig` calls `viper.SetConfigFile` and never searches `/etc/cntb/.cntb.yaml` or `$HOME/.cntb.yaml`, so the owner's own cntb config is never read in a profile's place.
- `--config` is blocked for callers twice over: in `runtime.blocked_flags`, and by the node itself for any run with a secret config file, however it is spelt.

## Blocked subcommands

- `config` (`config set-credentials`, `config set-debug-level`, `cmd/config.go` `SaveConfigFile`): writes credentials and settings to the config file in use.
- `completion`: prints shell completion scripts; nothing an agent needs.
- `edit` (`edit instance|secret|user|role|object-storage|...`, `edit/edit.go`): downloads a resource into a temporary file and starts `$EDITOR`, falling back to `vi`. It would hang without a terminal and runs another program; use `update` with `--file` or flags instead. Added beyond the original block list after this audit.
- `generateSecret` (`generateSecret user`, `cmd/users/generateSecret.go`): rotates the account's OAuth2 client secret (`UsersApi.GenerateClientSecret`), writes it into the config file in use (`SaveConfigFile`, so pill's run file) and prints it. The new secret is no kept value, so it would reach the agent unscrubbed, and the profile's kept one stops working.
- `get user-credentials` and `regenerate user-credentials` (`cmd/users/retrieveStorageCredentials.go`, `regenerateStorageCredentials.go`): print (and, for `regenerate`, rotate first) a user's object storage S3 `accessKey` and `secretKey`, neither a kept value.
- `get object` (`cmd/objects/get.go`): writes each object to `filepath.Join("./", key)` with `os.Create`, no `..` check, so a planted key truncates a file outside the run's folder on a local run.
- `create object --path` (`cmd/objects/create.go`): reads any file or folder on this machine (`filepath.Walk`, recursively) and uploads it.

Matching is by words, any case, flags and their values skipped; cntb v1.7 declares no aliases for any of these commands (every `Aliases` in `cmd/` checked) and cobra prefix matching is off. `resetPassword user` stays allowed: it has Contabo email the user a reset link and prints nothing secret.

## Blocked flags (`runtime.blocked_flags`)

All are root persistent flags (`cmd/root.go`), so they hold on every subcommand. cobra takes no abbreviations.

- `--config`: another config file, and with it other credentials (the run's own file is pill's to name).
- `--api`: sends the bearer token to another base URL.
- `--oauth2-tokenurl`: sends the Client ID, Client Secret, API user and password to another host.
- `--oauth2-clientid`, `--oauth2-client-secret`, `--oauth2-user`, `--oauth2-password`: credentials on the command line (the process list), or another account's.
- `--debug` and its short form `-d`: at `debug`, `oauth2Client/BearerHttpClient.go` logs `Got access token: <access token>` to stderr (not a kept secret, so never scrubbed), and `cmd/instances/create.go` logs the whole `--userData`; at `trace`, `client/api.go` turns on the OpenAPI client's `httputil.DumpRequestOut`, which prints the `Authorization: Bearer` header of every request. `-d` is the only short flag in `cntb` that uses `d` (every `VarP` in `cmd/` checked).

Allowed and why: `--output`/`-o` (format only), `--file`/`-f` on `create`/`update` (reads the caller's own JSON or YAML file; a call from elsewhere is held to its own folder), `--userData` (inline cloud-init text, not a path), and the bucket commands (`get buckets`, `create bucket`, `delete bucket`) and `get objects`/`delete object` (list and delete through the S3 endpoint above, reading and writing no file here). Object storage files themselves are moved with an S3 tool of the agent's own, never `cntb get|create object`.

## Token cache

`oauth2Client/cacheToken.go` caches the OAuth token set at `$HOME/.cache/cntb/token` (`go-homedir`, so `$HOME`; `XDG_CACHE_HOME` is never read), reused while the refresh token is valid and its `preferred_username` is the profile's API user. It holds a short-lived access token and a refresh token, never the password, and is written with the default umask (`0644` under a `0755` folder).

`$HOME` is the profile's own `0700` folder (`<pill data>/integrations/profiles/contabo/<profile>/home`) on Linux and, by `profiles.isolate_home`, on macOS too, for an agent's call, a call from elsewhere and the owner's own sign-in check alike. `cntb` needs neither the login Keychain nor `~/Library`, so nothing it uses is lost. What that settles on macOS, where `$HOME` was the person's own before:

- The cache is no longer shared by every profile on that Mac with the same API user, nor with the owner's own `cntb`: no profile reads or overwrites `~/.cache/cntb/token`, and a token left there by the owner's manual session no longer makes a profile's sign-in check pass.
- A call from elsewhere no longer fails at `Could not ensure cache folder`: Seatbelt denies writes to the person's `~/.cache` and allows the profile's folder, where the cache now is.
- A machine whose pill is from before this (no `integration_isolate_home`) is never sent a run; the hub says to update it.

A `~/.cache/cntb/token` that pill's runs wrote on a Mac before this is left where it is: it may be the owner's own `cntb`'s, and it lapses with its refresh token.

Residual, on macOS and Linux alike: within one profile the cache can still make a sign-in check pass that should not. `BearerHttpClient` only checks that the four credentials are non-empty before it reuses a cached token whose `preferred_username` is the profile's API user, so after that profile's credentials change to a wrong client secret or password, `test_args` (`get instances`) succeeds while its own earlier token is still valid. The check proves the credentials once the cache has expired (the refresh token's lifetime) or is wiped (removing the profile removes its folder, the cache in it).

## Webhooks and listeners

None. No subcommand opens an inbound listener or tunnel.

## Triggers

One poll. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `instances.status_changed` | `cntb get instances -o json` | 60 s | `instanceId`; watches `status` |

- **A list compared with the last one.** The first poll takes note; then each item is `added`, `changed` or `removed`. A removal has only `previous`, so a filter on `current` or `snapshot` never passes one on. Over 1,000 items the poll fails rather than miss any.
- **The first 100.** `get` reads one page of 100 (`--size`), and `cntb` has no flag for every page. In a larger account an instance can leave that page and show as `removed`.
- **Output** is an array, `[]` when there are none. Run on the pinned v1.7 against a local stand-in for the API.
- `sshKeys` are ids of stored secrets, never keys. The whole item reaches whoever waits on it in `snapshot`, as it reaches an agent that runs the command. It stays on the routine's run; the machine keeps only the watched fields.

## Levels

Contabo API users are scoped by roles (`apiPermission`, `resourcePermission` with tags) in the Customer Control Panel, not by token. `capability_tiers` is `["standard"]`; the sign-in hint points the member at a separate API user with only the roles agents need.

## Agent-managed nodes

`agent_hints.agent_managed_node` tells agents how to make an instance with the project's SSH key and cloud-init (`--userData`, inline text; cntb turns a literal `\n` into a newline), put it behind a firewall that allows SSH from the hub, attach it with `agent_node_attach` (`ssh_tunnel` or `outbound_join`), hand it to a dedicated session and cancel it at teardown. The key is the one the hub keeps for the project: agents read its public half (`hub_ssh_public_key`) from `agent_node_list`, store it once per project as a Contabo secret of type `ssh` named `pill-<project>` and reuse that secret for every later server. `agent_node_attach` takes no key and no key path, and names the integration by its catalog id (`contabo`), the one the connection row keeps, not the manifest id (`dev.pill.contabo`). Every command named there was checked against the `v1.7` source:

- `get secrets --type ssh --name pill-<project> -o json` (`cmd/secrets/list.go`, filters by type and name) finds the project's secret; `create secret --name --type ssh --value` (`cmd/secrets/create.go`, prints `secretId`) stores it once. Teardown keeps it: other servers of the project use the same key.
- `create instance --imageId --productId --region --period --displayName --defaultUser --sshKeys --userData` (`cmd/instances/create.go`, prints `instanceId`; `--defaultUser` defaults to `admin`, so `root` is named; `--sshKeys` takes secret ids).
- `get instance <id> -o json` (`status` `running`, `ipConfig.v4.ip`), `get instances`, `get images`.
- `create firewall --name --status --rules '<json>'` (`cmd/firewalls/create.go`, `RulesRequest.inbound[]` of `protocol`, `destPorts`, `srcCidr.ipv4`, `action`, `status`; prints `firewallId`), `update firewall-rules <id> --rules`, `assign firewall <firewallId> <instanceId>`, `delete firewall <id>`.
- `cancel instance <id>` (`cmd/instances/cancel.go`): Contabo servers are monthly contracts; cancelling ends one at the end of its paid term, it is not deleted at once. The hint says so.

## Advisories

No GitHub security advisories on `contabo/cntb`; OSV has no record for `contabo.com/cli/cntb` (2026-12-17).

## Re-audit

Bump `install.version` and all four sums by hand; re-read `cmd/root.go` (`initConfig`: config lookup, env prefix, flags), `oauth2Client/` (token logging and cache path), `client/api.go` (debug dump) and `edit/` for a new credential source, endpoint override, log of a token or program it starts. Then list every caller of `SaveConfigFile` (it writes pill's run file), every command that prints a credential (client secret, S3 keys, passwords; `grep` for `Printf` beside `Secret`, `Key`, `Password` in `cmd/`), every command that opens a host file or folder (`os.Create`, `os.Open`, `filepath.Walk`) and every new `Aliases` entry, and block or record each.
