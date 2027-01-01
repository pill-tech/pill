# Linode: audit

`dev.pill.linode` · package `0.1.0` · audited 2026-12-16.

| | |
|---|---|
| Upstream | https://github.com/linode/linode-cli (official, Akamai/Linode) |
| License | `BSD-3-Clause` |
| Program | `linode-cli` (Python, generated from Linode's OpenAPI spec and baked into the wheel) |
| Install | `uv`: `linode-cli==5.70.0` (latest on PyPI at audit, released 2026-10-28), prebuilt wheels only |
| PyPI sums | wheel `linode_cli-5.70.0-py3-none-any.whl` sha256 `6f7340db96158e54c37bbf09ed7008431b853e7f1ce3edfca2ff2ace69ff28be`; sdist `linode_cli-5.70.0.tar.gz` sha256 `4515ac4798293eb2dbba223e8e6fabac08c083cab1115e5c2e2ce171334bb07a` |
| Catalog | `software_cloud` / `cloud_servers` · tier `open_source_cli` |
| Sign-in | `api_key_guided`: `LINODE_CLI_TOKEN`, tested with `profile view --json` |
| Runs | `any_node` on macos, linux |

## Checks

- **Pinned.** `uv` installs exactly `linode-cli==5.70.0` with `--no-build`. Its dependencies (`openapi3`, `requests`, `PyYAML`, `packaging`, `rich`, `urllib3<3`, `linode-metadata>=0.3.0`, `pytimeparse`) all ship wheels. The PyPI sums above were read from PyPI's JSON API for the record (uv checks the index's hashes itself; pill keeps no SHA-256 for `uv`). The `obj` extra (`boto3`, for the Object Storage plugin) is not installed.
- **Telemetry and updates.** No telemetry. When an API answer's `X-Spec-Version` is newer than the baked spec, `api_request._attempt_warn_old_version` asks `https://pypi.org/pypi/linode-cli/json` for a newer release, unless `suppress_warnings` is set. `runtime.args` pins `--suppress-warnings`, which returns before that lookup, and `LINODE_CLI_SUPPRESS_VERSION_WARNING=1` silences the warning too. `no_auto_update` is `true`.
- **Profiles.** `linode-cli` reads `LINODE_CLI_CONFIG` first, then the legacy `~/.linode-cli` under the node user's home, then `$XDG_CONFIG_HOME/linode-cli` (`configuration/helpers.py`). `profiles.file_envs` points `LINODE_CLI_CONFIG` at the profile's own `linode-cli/config`, so a node user's legacy file is never read, and `xdg_env` keeps the rest per profile. With `LINODE_CLI_TOKEN` set, the CLI never starts its interactive `configure`.
- **Blocked subcommands.** `configure` (writes a token into the config, can open a browser sign-in with a local callback), `set-user`, `remove-user`, `set-custom-alias`, `remove-custom-alias`, `register-plugin` (imports any Python module by name and runs it as a plugin), `remove-plugin`, `bake` (writes a new spec pickle into the installed package), and `ssh`: the bundled plugin (`linodecli/plugins/ssh.py:64,90`) takes its own options with `parse_known_args` and passes every other word to `subprocess.check_call(["ssh", address] + args)`, so `-o ProxyCommand=<cmd>` runs a local command with `LINODE_CLI_TOKEN` in its environment and `-L`, `-D` or `-R` open listeners. An agent-managed node never needs it: the hub dials SSH itself.
- **Blocked flags.** `--as-user` (switches to another configured user and its token) and `--token` (a token on argv, for `configure`). argparse's `allow_abbrev` (`linodecli/__init__.py:65`) still lets `--as-` through `--as-use` past the runner's exact-name match. They are inert: with `LINODE_CLI_TOKEN` set, `get_token()` always returns it (`configuration/config.py:153`), and the per-profile config holds no other user. `--token` is read as a literal `sys.argv` word (`config.py:59`), so no abbreviation reaches it.
- **Hosts.** The API host is fixed unless `LINODE_CLI_API_HOST`, `LINODE_CLI_API_VERSION`, `LINODE_CLI_API_SCHEME` or `LINODE_CLI_CA` are set; none reaches the program under pill. `permissions.network` names `api.linode.com` and `*.linodeobjects.com` (image uploads and Object Storage).
- **Plugins shipped.** `ssh` is blocked (above). `get-kubeconfig` writes a kubeconfig where told, `metadata` reads the Metadata service from inside a Linode, `image-upload` uploads to a pre-signed Object Storage address. None listens.

## Triggers

One poll. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `linodes.status_changed` | `linode-cli linodes list --all-rows --json` | 60 s | `id`; watches `status` |

- **A list compared with the last one.** The first poll takes note; then each item is `added`, `changed` or `removed`. A removal has only `previous`, so a filter on `current` or `snapshot` never passes one on. Over 1,000 items the poll fails rather than miss any.
- **Every page is read** with `--all-rows`; without it, the first 100. An empty account prints `[]`. Run on 5.70.0 against a local stand-in for the API.
- The whole item reaches whoever waits on it in `snapshot`, as it reaches an agent that runs the command. It stays on the routine's run; the machine keeps only the watched fields.

## Levels

Linode personal access tokens are scoped per area (None, Read Only, Read/Write). Read-only is held by a token whose every scope is Read Only; Standard by Read/Write on Linodes, Firewalls, Volumes, NodeBalancers, Domains and Images; Admin by Select All: Read/Write.

## Agent-managed nodes

`agent_hints.agent_managed_node` tells agents how to create a Linode with an ephemeral SSH key (`--authorized_keys`) and cloud-init (`--metadata.user_data`, base64, in a region with the Metadata capability), put it behind a Cloud Firewall that allows SSH from the hub, attach it with `agent_node_attach` (`ssh_tunnel` or `outbound_join`), hand it to a dedicated session and delete it at teardown. The commands follow the API's own field names, as `linode-cli` takes them: `linodes create --label --region --type --image --authorized_keys --root_pass --metadata.user_data --tags --firewall_id`, `linodes view`, `linodes types`, `images list`, `regions list`, `firewalls create|delete`, `linodes delete`.

## Advisories

OSV query for `PyPI:linode-cli@5.70.0` and the GitHub security advisories of `linode/linode-cli` on 2026-12-16: none.

## Re-audit

Bump `install.version` after reading the release notes; re-check `configuration/helpers.py` (config path and its variables), `api_request.py` (the PyPI lookup), `helpers.py` (host overrides) and `__init__.py` (top-level commands) for a new config writer, plugin loader or update check.

## Hardening fixes (2026-12-16)

`ssh` blocked; the firewall is made before the Linode in the steps; `--as-user` abbreviations noted; the agent passes the private key file's path, never its contents.

## Agent-managed nodes (2026-12-18)

Package `0.1.1`. Since `5c3f39dad4` the hub keeps one SSH key per project on the hub and shows only its public half (`hub_ssh_public_key`) to that project's threads through `agent_node_list`; `agent_node_attach` takes no key and no key path, dials public addresses only (never loopback, RFC 1918, CGNAT/Tailscale or link-local), and matches `integration_id` against the connection row, which keeps the catalog id (`linode`), not the manifest id (`dev.pill.linode`). The hint said otherwise, so this update aligns it. Guidance only: the install, sums, blocked subcommands and flags above are unchanged.

- **Key.** `linodes create --authorized_keys '<hub_ssh_public_key>'`: nothing is registered on the account, so teardown never had a key to delete and is unchanged.
- **Attach** names `integration_id linode`, `ssh.host <ipv4>`, `ssh.user root`, no key. No command added or removed.

## A call from elsewhere keeps nothing in the profile (2027-01-01)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, the file `LINODE_CLI_CONFIG` names among them. What such a call left in that file (a custom alias, or a plugin: a Python module `linode-cli` imports) would be used by the next run on the machine itself, where nothing confines it. The commands that write either are blocked; this holds whatever else writes there.

The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/linode-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted. Nobody signs in again: the token is in the node's secrets, not in the profile's folder. Removing the profile deletes its part of it too.
