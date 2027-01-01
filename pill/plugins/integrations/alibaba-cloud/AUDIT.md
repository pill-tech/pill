# Alibaba Cloud — integration audit

Source citations point at tag `v3.6.3` of https://github.com/aliyun/aliyun-cli (`/blob/v3.6.3/<path>#L<n>`).

## Upstream

- Repository: https://github.com/aliyun/aliyun-cli (Alibaba Cloud CLI, `aliyun`)
- License: Apache-2.0. LICENSE: https://github.com/aliyun/aliyun-cli/blob/v3.6.3/LICENSE (GitHub license API reports `Apache-2.0`)
- Binary: `aliyun`
- Maintainer: Alibaba Cloud (the `aliyun` GitHub organisation)

## Pinned release

- Version: 3.6.3 (tag `v3.6.3`), published 2026-12-11T00:07:16Z. It is the release returned by
  `GET https://api.github.com/repos/aliyun/aliyun-cli/releases/latest` on 2026-12-13.
- Release page: https://github.com/aliyun/aliyun-cli/releases/tag/v3.6.3

| Platform | URL | SHA-256 |
|---|---|---|
| darwin_arm64 | https://github.com/aliyun/aliyun-cli/releases/download/v3.6.3/aliyun-cli-macosx-3.6.3-arm64.tgz | 785e8a40bd857559929c5dfe5fb0557adaa4c9829c3fd3fe5c7d267eb88df8df |
| darwin_x86_64 | https://github.com/aliyun/aliyun-cli/releases/download/v3.6.3/aliyun-cli-macosx-3.6.3-amd64.tgz | ba8d6036b78c9a177b8932f3c3f9dd0373fc4d7c7ee66f4187d250e59e1cf11d |
| linux_x86_64 | https://github.com/aliyun/aliyun-cli/releases/download/v3.6.3/aliyun-cli-linux-3.6.3-amd64.tgz | 636006f251584d9b94634f6b81410440835589679e4fecc630f7d35200be19a2 |
| linux_arm64 | https://github.com/aliyun/aliyun-cli/releases/download/v3.6.3/aliyun-cli-linux-3.6.3-arm64.tgz | 7622f4a4c40fa4943974aba49edebff409bfb964ec7df6de6770a9aef775d4ed |

Where the sums came from: the release's `SHASUMS256.txt`
(https://github.com/aliyun/aliyun-cli/releases/download/v3.6.3/SHASUMS256.txt, written by the release workflow,
https://github.com/aliyun/aliyun-cli/blob/v3.6.3/.github/workflows/release.yml#L207-L213). Each sum was cross-checked
against the GitHub API asset `digest` field of the same asset; all four agree. The release also carries minisign
signatures, SBOMs (`.cdx.json`) and provenance files for each archive; these are not checked by pill.

Sandbox verification: re-checked on a clean cloud sandbox (2026-12-13). All four files were downloaded again and their SHA-256 recomputed: every sum matches the manifest, and each archive holds `aliyun` at its root (`asset_pattern`). The manifest also passes the manifest schema (python-jsonschema and ajv, Draft 2020-12) and `IntegrationManifest::from_json` + `check(None, allow_built_in = true)`. This check predates the hardening fixes; their re-verification is in the Hardening fixes section below.

## Install strategy

`github_release`, plain `.tgz` archives only (the `.pkg` installer is not used). `asset_pattern: "aliyun"` is uniform:
every archive is made with `tar zcvf <archive> -C out aliyun`, so the program sits at the archive root
(release.yml#L71 darwin amd64, #L79 darwin arm64, #L133 linux amd64, #L137 linux arm64). The macOS binaries are
codesigned with hardened runtime in the same workflow (release.yml#L66-L78). The universal macOS archive is not used,
so each Mac gets its native build.

## Telemetry & self-update

aliyun 3.6.3 collects telemetry by default and uploads it to `https://openapi-acore.aliyuncs.com/v1/telemetry/events`
(https://github.com/aliyun/aliyun-cli/blob/v3.6.3/sysconfig/telemetry/upload.go#L30). It also runs a background update-check
worker for the CLI, its plugins and its extensions (https://github.com/aliyun/aliyun-cli/blob/v3.6.3/docs/en/update-check.md).

| Variable | Value | Why / citation |
|---|---|---|
| `ALIBABA_CLOUD_CLI_TELEMETRY_DISABLE` | `1` | Turns telemetry off (sysconfig/telemetry/config.go#L28, #L92-L103; README.md#L154; docs/en/telemetry.md#L108). |
| `ALIBABA_CLOUD_CLI_TELEMETRY_LOG_DISABLE` | `1` | Turns off the local telemetry diagnostic log (sysconfig/telemetry/diagnostics.go#L25, #L56; docs/en/telemetry.md#L151). |
| `ALIBABA_CLOUD_CLI_NO_UPDATE_NOTIFIER` | `1` | Disables the background update-check worker and its reminders (sysconfig/updatenotifier/config.go#L12-L24; used at internal/updatecheck/service.go#L440 and #L510; docs/en/update-check.md#L43). |
| `ALIBABA_CLOUD_CLI_PLUGIN_AUTO_INSTALL`, `ALIBABA_CLOUD_CLI_PLUGIN_AUTO_INSTALL_ENABLE_PRE` | `false` | Product plugins are installed automatically only when these are `true` (config/profile.go#L472-L478; docs/en/plugins.md#L108-L127). Explicitly off. |
| `ALIBABA_CLOUD_DISABLE_EXTERNAL_PROCESS` | `1` | Stops the `External` credential mode from running a `process_command` and the `CredentialsURI` mode from fetching (config/profile.go#L69-L76, #L996-L1005, #L1053-L1056; docs/en/configuration.md#L420). Closes an exec path. |
| `ALIBABA_CLOUD_IGNORE_PROFILE` | `TRUE` | Profile isolation, see Profiles. The code compares to the exact string `TRUE` (config/configuration.go#L166). |
| `ALIBABA_CLOUD_BL_NO_UPDATE_CHECK`, `..._MAXC_...`, `..._ECCTL_...`, `..._MSEUTIL_...`, `..._FLOW_CLI_...`, `..._ESA_CLI_...`, `ALIBABA_CLOUD_EMR_SPARK_SUBMIT_NO_UPDATE_CHECK` | `1` | Per-extension update-check opt-outs, which recognise only `1` (cliext/bl/bl.go#L36; cliext/maxc/spec.go#L16; cliext/ecctl/spec.go#L16; cliext/mseutil/spec.go#L17; cliext/flowcli/spec.go#L17; cliext/esacli/spec.go#L17; cliext/sparksubmit/sparksubmit.go#L29; docs/en/cliext.md#L70-L72). The extension commands are also blocked. |
| `DO_NOT_TRACK` | `1` | Pill baseline; aliyun doesn't read it. |

Blocked subcommands:

| Entry | Why / citation |
|---|---|
| `upgrade` | Self-upgrade; on Homebrew installs it runs `brew update` and `brew upgrade` (cli/upgrade/upgrade.go#L81-L84; docs/en/update-check.md#L16-L31). |
| `plugin install`, `plugin install-all`, `plugin install-custom`, `plugin update` | Download and install product plugins, including custom-source plugins and a `--skip-signature-verify` flag (cli/plugin/command.go#L31, #L325, #L391, #L424, #L489). |
| `extension update` | Updates the managed extension binaries (cliext/update.go#L366-L400). |
| `configure telemetry enable`, `configure update-notifier enable`, `configure plugin-settings set` | Re-enable telemetry and update checks, or repoint the plugin source (config/configure_telemetry.go#L54; config/configure_update_notifier.go#L26-L27; config/configure_plugin_settings.go#L87). The env overrides already win, so this is defence in depth. |
| `mcp-proxy`, `utils mcp-proxy` | Starts a local HTTP MCP proxy server and an OAuth callback listener (mcpproxy/command.go#L36-L37; mcp_server.go#L289; oauth_app.go#L676). Registered both under `utils` and as a hidden root alias (main/main.go#L371-L399). |
| `__telemetry-upload`, `__update-check` | Hidden internal entry points for the telemetry uploader and the update worker (main/main.go#L82; internal/updatecheck/service.go#L34). |
| `ossutil`, `agentbay`, `bl`, `otsutil`, `spark-submit`, `kmscli`, `lindorm`, `mseutil`, `dgate`, `acrutil`, `codeup-cli`, `saectl`, `appmanager`, `computenest-cli`, `ecctl`, `esa-cli`, `flow-cli`, `cms2`, `maxc`, `iact3`, `rostran` | Each is a "cliext" extension that fetches a separate, unpinned binary or npm package on first use (and on update) and runs it (registration main/main.go#L215-L263; the list of host-managed downloads is cliext/extension_specs.go#L27-L54; docs/en/cliext.md). That is download-and-exec outside the pin, so each is blocked. Command names come from each package's `New…Command` (for example cliext/ossutil/main.go#L10, cliext/bl/main.go#L11, cliext/maxc/main.go#L16). |

## Webhooks

None. The only listeners aliyun can open (`mcp-proxy` and its OAuth callback) are blocked.

## Network egress

| Host | Why |
|---|---|
| `*.aliyuncs.com` | Every OpenAPI product endpoint is `<product>[.<region>].aliyuncs.com`. Examples: STS `sts.aliyuncs.com` / `sts.<region>.aliyuncs.com` (config/profile.go#L529-L531), SLS `<region>.log.aliyuncs.com` (openapi/http_context.go#L102), Cloud Control `cloudcontrol.aliyuncs.com` (openapi/estimate_cost.go#L44), and OSS `oss-<region>.aliyuncs.com`. |

Telemetry (`openapi-acore.aliyuncs.com`) falls under the wildcard but is turned off. Plugin and extension download
hosts (for example `api.aliyun.com`, docs/en/plugins.md#L90) are not listed, because those commands are blocked.

## Sign-in & secrets

- Flow: `api_key_guided`. The secrets are the RAM AccessKey pair:
  - `ALIBABA_CLOUD_ACCESS_KEY_ID`: read at config/profile.go#L383-L388.
  - `ALIBABA_CLOUD_ACCESS_KEY_SECRET`: read at config/profile.go#L390-L395.
  - Both are documented in docs/en/configuration.md#L490-L493. With an ID and secret and no mode set, the profile becomes
    `AK` mode (`AutoModeRecognition`, config/profile.go#L489-L495).
  - Env credentials apply whenever `--mode` is not passed (`DetectInConfigureMode`, openapi/commando.go#L438-L444, which
    gates `OverwriteWithFlags` at config/configuration.go#L178-L182).
- `create_url`: https://ram.console.aliyun.com/manage/ak, the AccessKey page of the RAM console. It redirects to sign-in
  with that page as the callback, checked 2026-12-13. International-site accounts use
  https://ram.console.alibabacloud.com/manage/ak; the secret hint says so.
- `test_args`: `aliyun sts GetCallerIdentity`. Read-only; returns the caller's account and ARN. It is the call aliyun's own
  `configure` uses as a hello check (config/hello.go#L45; docs/zh-CN/configuration.md#L301).
- No region secret: the schema only has secrets. With the config file ignored the region defaults to `cn-hangzhou`
  (configuration.go#L166-L168), and agents pass `--region`.
- Tokens live in Pill's keystore only and reach aliyun as the two env variables. Nothing is written to `~/.aliyun/config.json`.

## Profiles

aliyun has no config-folder environment variable. Its config file is always `$HOME/.aliyun/config.json`
(config/configuration.go#L32, #L391-L411). It can be moved only with the per-call `--config-path <file>` flag
(config/flags.go#L44, #L484-L493), which takes a file, not a folder, so `config_dir_flag` doesn't fit. `--profile` selects a
profile inside that shared file, so `profile_flag` would fail for any profile Pill hasn't written there.

So `isolation: xdg_env` (no `config_dir_env`). The real separation is:
- Each Pill profile injects its own `ALIBABA_CLOUD_ACCESS_KEY_ID`/`_SECRET`.
- `ALIBABA_CLOUD_IGNORE_PROFILE=TRUE` makes aliyun skip `~/.aliyun/config.json` entirely
  (config/configuration.go#L163-L168; docs/en/configuration.md#L490). Without it, a node-wide `config.json` with its own
  AccessKey would win over the env pair, because env only fills empty fields (config/profile.go#L383-L395), and the
  call would run as the wrong account.

## Triggers

One poll. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `instances.status_changed` | `aliyun ecs DescribeInstances --region {param:region} --MaxResults 100 --pager path=Instances.Instance` | 60 s | `InstanceId`; watches `Status` |

- **A list compared with the last one.** The first poll takes note; then each item is `added`, `changed` or `removed`. A removal has only `previous`, so a filter on `current` or `snapshot` never passes one on. Over 1,000 items the poll fails rather than miss any.
- **Every page is read.** `DescribeInstances` alone returns 10 instances. `--pager` follows `NextToken` and prints one `{"Instances":{"Instance":[...]}}` (`openapi/pager.go`). Run on the pinned 3.6.3 against a local stand-in for the API: two pages came back as one list, and an empty account as `null`, which reads as an empty list.
- **Needs Standard.** `--pager` is blocked at Read-only (see "Read-only"), so neither a routine nor a live subscription polls it there.
- One region a routine: the API has no call for all of them.
- The whole item reaches whoever waits on it in `snapshot`, as it reaches an agent that runs the command. It stays on the routine's run; the machine keeps only the watched fields.

## Agent safety

Named in `agent_hints.safety_notes`:
- Deletes: `Delete*`/`Release*` APIs (ecs `DeleteInstance(s)`/`DeleteDisk`/`DeleteSnapshot`, rds `DeleteDBInstance`,
  slb `DeleteLoadBalancer`, vpc `DeleteVpc`) and `oss rm` (with `-r`/`-f`).
- Disruptive: ecs `StopInstance(s)`/`RebootInstance(s)`/`ModifyInstanceSpec`.
- Access changes: RAM calls such as `CreateAccessKey`, `CreateUser`, `AttachPolicyToUser`, `DeleteAccessKey`.
- The default region is `cn-hangzhou` when none is given.

## Known gaps

- `ALIBABA_CLOUD_IGNORE_PROFILE=TRUE` is a profile-isolation switch rather than a telemetry opt-out. It passes the
  opt-out value check (`true`, any case) but its semantics are "skip the shared config file"; not yet confirmed.
- Non-credential state (telemetry preference, plugin cache, update cache) still lives in the shared `$HOME/.aliyun`
  across profiles; aliyun has no variable to move it.
- Blocking the cliext extensions also blocks `aliyun ossutil` (ossutil 2.0). OSS stays reachable through the built-in
  `aliyun oss` command (main/main.go#L204-L210) and the OSS OpenAPI.
- If a product command in 3.6.3 is served only by a plugin that isn't installed, it fails rather than auto-installing.
  Pinned plugin installs would be a later manifest change.
- Only the AccessKey (`AK`) mode is set up; STS tokens, RamRoleArn, CloudSSO and OAuth modes aren't offered by this manifest.
- No `pattern` on the secrets: AccessKey IDs usually start with `LTAI`, but that isn't documented as a guarantee.

## Hardening fixes

| Blocked | Why |
|---|---|
| `utils go-migrate` | Downloads the latest `go-migrate` binary from `aliyuncli.alicdn.com` and execs it, unpinned (aliyun-cli v3.6.3 `go-migrate/main.go#L19`, `#L71`, `#L145`). |
| `configure` (whole; replaces `configure telemetry enable`, `configure update-notifier enable`, `configure plugin-settings set`) | `configure set|delete|switch|sso|safety-policy|ai-mode` write the member's `~/.aliyun/config.json`, including turning off their safety policy, and bare `configure --mode OAuth` listens on `127.0.0.1` (`config/configure.go#L824`). With `ALIBABA_CLOUD_IGNORE_PROFILE=TRUE` the profile never reads that file anyway, so nothing is lost. |
| `auto-completion` | Appends to `.bashrc`, `.zshrc` and `.profile` (`cli/completion_installer.go#L104-L110`). |

- `test_args` (`sts GetCallerIdentity`) hits none of these.
- Verification (commit `3c070a770`, on main at `39ef832b1`), in a clean cloud sandbox: the manifest was validated against the Draft 2020-12 schema (python-jsonschema and ajv strict) and every pinned file was re-downloaded (0 SHA-256 mismatches). A second run passed `from_json` + `check(None, true)` and refused `check(None, false)`, refused every blocked entry bare, behind flags, with a flag between its words and upper-case, refused every known attack command, and ran one normal call and `test_args` unblocked.

## Further hardening

| Blocked | Why |
|---|---|
| `go-migrate` | `main/main.go` registers every `utils` command a second time as a hidden root alias (factories at `#L371-L374` include `go_migrate.NewGoMigrateCommand`; `legacy.Hidden = true` at `#L395`; root registration at `#L199-L202`). Running `aliyun go-migrate --help` live downloaded the latest go-migrate (0.1.0) and ran it. The same both-forms pattern as `mcp-proxy` / `utils mcp-proxy`. |
- Verification, in a clean cloud sandbox on main at `39ef832b1`, across the 13 manifests revised together: Draft 2020-12 13/13 (python-jsonschema, ajv strict); `check(None, true)` 13/13 pass and `check(None, false)` 13/13 refused; 1,708 blocked-entry forms and 117 attack commands refused, including `go-migrate`, `sandbox cp`, `migrations squash` and Netlify `login`/`logout`/`switch`; normal calls and `test_args` run; `PLANETSCALE_ORG` no longer declared.

## Sign-in sheet (2026-12-14)

A `region` select (11 regions, `ALIBABA_CLOUD_REGION_ID`, which the `aliyun` CLI reads) is new, and `access_key_id` moved to `auth.fields` (`ALIBABA_CLOUD_ACCESS_KEY_ID`) in the same step as its secret ("Create an AccessKey pair").

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEEP**. Reason: `aliyun reads --<Param>-FILE:<path> (colon form) from any file, /proc/self/environ included, past the path check`. Read against `aliyun/aliyun-cli` tag `v3.6.3` (refs are repo paths).

**The remaining escape.** aliyun splits a flag from its value at the first `=` **or `:`** (`cli/parser.go` lines 213-232, `SplitStringWithPrefix(s, "=:")` at line 241; the openapi runtime does the same for global flags, `aliyun-openapi-runtime/argparser/external.go` line 115). Any RPC parameter spelled `--<Name>-FILE` takes a path and is replaced by that file's contents (`cli/flag_set.go` lines 60-62; `openapi/rpc.go` lines 63-65 and 129-135). Pill's path check (`escapes`) looks for a leading `/`, `~`, `..` or `file:` only in the word and after `=` or `@`, so `--Description-FILE:/proc/self/environ` passes it, and Landlock lets a run read `/proc/self` (`crates/node/src/integration_egress.rs` line 1267). The run's environment holds `ALIBABA_CLOUD_ACCESS_KEY_SECRET`; once it is a parameter value it can be sent to an attacker's Function Compute host under the allowed `*.aliyuncs.com` (with `-e`/`--endpoint`, or `--endpoint:host`), or stored on a resource and read back in pieces with `--cli-query` slices, which the scrubber cannot recognise. The parameter names are the whole OpenAPI catalogue, so no list of `blocked_flags` or `blocked_arg_prefixes` closes it. It closed when the shared path check began reading a value after `:` in a `--` word (see "Reachable from elsewhere by default" at the end).

**Bar 1, egress.** `*.aliyuncs.com` is Alibaba's API suffix. A caller can aim `--endpoint` at a host it owns inside it (an OSS bucket, a Function Compute HTTP trigger), but AK requests are HMAC-signed (ACS3-HMAC-SHA256 / RPC signature), so the secret itself never travels; only the escape above puts it in a request body.

**Bar 2, credential printing.** `configure` (whole, including `get`, `list`, OAuth and CloudSSO sign-in with their local callback servers, `config/configure.go` lines 651, 822) was already blocked; the profile comes from the environment (`ALIBABA_CLOUD_IGNORE_PROFILE=TRUE`).

**Bar 3, other local escapes (closed).** Every bridged extension (`ossutil`, `bl`, `agentbay`, ... each `exec.Command`s a downloaded binary, `cliext/*`), `plugin install*`, `extension update`, `upgrade`, `mcp-proxy` (HTTP listener, `mcpproxy/mcp_server.go` line 289) were already blocked. Hardening added now: `mock` (writes mock-response records into the CLI's config, `mock/command.go` lines 15-31); the flags `--process-command` (External credential mode runs a program, `config/flags.go` line 412), `--config-path` (another config file, line 487) and `--skip-secure-verify` (line 533). At the time their colon spellings (`--process-command:<cmd>`) were not closed by a manifest: `blocked_arg_prefixes` never starts with `-` (the validator refuses it). Both are closed now (see the end). `block_dotted_flags` stays off: dotted names are real RPC list parameters (`--InstanceIds.1`).

**Bar 4, smoke (once promotable).** `aliyun sts GetCallerIdentity` with dummy keys: expect `InvalidAccessKeyId.NotFound` (HTTP 404) or `SignatureDoesNotMatch` (400) from `sts.aliyuncs.com`.

**Bar 5, new blocks for regression tests.** `blocked_subcommands`: `mock`. `blocked_flags`: `--process-command`, `--config-path`, `--skip-secure-verify`. Must still pass: `test_args`, `ecs DescribeRegions`, `ecs DescribeInstances --InstanceIds.1 i-x`.

## Agent-managed nodes (2026-12-18)

Package `0.3.0` adds `agent_hints.agent_managed_node`: how an agent makes a server with the project's `hub_ssh_public_key` (from `agent_node_list`) and cloud-init (`--UserData`), behind a firewall that allows SSH from the hub alone, attaches it with `agent_node_attach` (`ssh_tunnel` or `outbound_join`; the owner is asked first unless the profile allows agent-managed nodes), hands it to a dedicated session and removes it at teardown. `integration_id` is the catalog id `alibaba-cloud`, the one the connection row keeps. It is guidance told to agents and grants nothing: the install, sums, blocked subcommands and flags above are unchanged.

- **Flow.** `--region` on every call. `ecs DescribeAvailableResource --DestinationResource InstanceType`, `ecs DescribeImages --ImageOwnerAlias system --OSType linux`, `vpc DescribeVpcs`, `vpc DescribeVSwitches --VpcId`, a security group made first (`ecs CreateSecurityGroup --VpcId --SecurityGroupName`, `ecs AuthorizeSecurityGroup --Permissions.1.IpProtocol TCP --Permissions.1.PortRange 22/22 --Permissions.1.SourceCidrIp <hub>/32`), then `ecs RunInstances --InstanceType --ImageId --SecurityGroupId --VSwitchId --InstanceName --InternetMaxBandwidthOut 5 --UserData <base64> --Tag.1.Key --Tag.1.Value`, and `ecs DescribeInstances --InstanceIds` for `PublicIpAddress.IpAddress[0]`. Attach: `integration_id alibaba-cloud`, `ssh.user root`, no key.
- **No `ImportKeyPair` / `--KeyPairName`.** ECS `ImportKeyPair` takes RSA, DSA and ECDSA keys only (API reference, `ImportKeyPair`), and the hub's project key is ed25519. The hint lets the key in through the cloud-init passed as `--UserData` (`ssh_authorized_keys` where the image's default user is root, else a `runcmd` appending to `/root/.ssh/authorized_keys`) and launches with no `--KeyPairName` and no `--Password`.
- **Teardown.** `ecs DeleteInstance --InstanceId --Force true`, then `ecs DeleteSecurityGroup` once the instance is gone. No key pair to keep or delete.
- **Blocks held.** `configure`, `--config-path`, `--process-command`, `--skip-secure-verify`, plugin installs stay refused; none is used. `block_dotted_flags` is unset here, so the `Permissions.1.*` and `Tag.1.*` list flags run.
- **Checked against the pinned `3.6.3`** (a clean cloud sandbox): every command and flag above run with dummy credentials parses (no unknown option or parameter), and a bogus flag is caught as a control. Regression test: `crates/plugin/tests/agent_managed_nodes.rs`, `the_wave_2_hints_run_past_their_own_blocks` (each command passes the manifest's blocked subcommands, flags, dotted flags and argument prefixes, and every flag it uses is one the hint says).

## Reachable from elsewhere by default (2026-12-20)

The verdicts above were written when an integration was reached from other machines only once the owner turned that on. That is no longer so: every connected integration, Alibaba Cloud included, is reachable from the owner's other machines and sandboxes by default, once a project has an access grant for it, and the owner turns it off for a connection with the "Other machines and sandboxes" switch in Settings. A call from elsewhere still runs on the machine that keeps the connection, in a scratch folder of its own, with network access only to the hosts `permissions.network` names and no programs but its own, its interpreter and its named helpers; its sign-in and saved secrets never leave that machine. The blocks below hold for every caller, the owner's own agents included.

- **Closed now: `--<Param>-FILE:<path>`.** The shared path check reads the value after a `--` word's first `:` as it reads one after `=`, so `--Description-FILE:/proc/self/environ`, `--Body-FILE:~/x`, `--Body-FILE:../x` and `--Body-FILE:$HOME/x` are refused from elsewhere, and so are `-Description-FILE:/proc/self/environ` and `--Body-FILE=/etc/passwd`. A plain value such as `--region:cn-hangzhou` still runs.
- **Closed now: colon-form blocked flags.** Blocked flags match a word's name cut at `:` as well as at `=`, since aliyun splits a flag from its value at either: `--process-command:sh`, `--config-path:local.json`, `--skip-secure-verify:true` are refused, in any letter case.
- **Closed now: sign-in overrides.** The profile's key comes from the environment alone. The gate is `--mode`, now blocked with `=`, `:` or a separate value: without it, aliyun's automatic mode recognition picks the AccessKey first when the environment's key and secret are set. `ALIBABA_CLOUD_IGNORE_PROFILE=TRUE` keeps any saved profile from being read, and `ALIBABA_CLOUD_DISABLE_EXTERNAL_PROCESS=1` keeps any credential program from running; a credentials address can be named only through the environment or a config file, which a call cannot set (aliyun 3.6.3 has no flag for it, `config/flags.go` lines 23-62). `--profile`, `--access-key-id`, `--access-key-secret` and `--sts-token` are blocked as well, as extra defence: they would put another credential in a call's words.
- **Still open (trade-off).** The OpenAPI catalogue is the whole API: above Read-only, what a call may do is bounded by the AccessKey's RAM policy, not by this manifest (Read-only runs a list; see the end). `--endpoint` can still aim a signed request at a host the caller owns under `*.aliyuncs.com`; the signature never carries the secret itself. Use a RAM user scoped to what the granted projects need, or turn the switch off.

## Read-only (2026-12-27)

Before this, a profile kept at Read-only ran anything its AccessKey allowed: Pill took the key itself to be read-only, and nothing checks that. A Read-only grant on a Standard or Admin profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand. That holds with a full-access key too.

218 commands: `sts GetCallerIdentity`, `ecs DescribeInstances`, `ecs DescribeInstanceStatus`, `ecs DescribeInstancesFullStatus`, `ecs DescribeInstanceAttribute`, `ecs DescribeInstanceTypes`, `ecs DescribeInstanceTypeFamilies`, `ecs DescribeInstanceMonitorData`, `ecs DescribeInstanceRamRole`, `ecs DescribeInstanceHistoryEvents`, `ecs DescribeInstanceAutoRenewAttribute`, `ecs DescribeAvailableResource`, `ecs DescribeRegions`, `ecs DescribeZones`, `ecs DescribeDisks`, `ecs DescribeDisksFullStatus`, `ecs DescribeDiskMonitorData`, `ecs DescribeSnapshots`, `ecs DescribeSnapshotsUsage`, `ecs DescribeAutoSnapshotPolicyEx`, `ecs DescribeImages`, `ecs DescribeImageSharePermission`, `ecs DescribeSecurityGroups`, `ecs DescribeSecurityGroupAttribute`, `ecs DescribeSecurityGroupReferences`, `ecs DescribeNetworkInterfaces`, `ecs DescribeNetworkInterfaceAttribute`, `ecs DescribePrefixLists`, `ecs DescribePrefixListAttributes`, `ecs DescribeKeyPairs`, `ecs DescribeLaunchTemplates`, `ecs DescribeDedicatedHosts`, `ecs DescribeDeploymentSets`, `ecs DescribeReservedInstances`, `ecs DescribePrice`, `ecs DescribeRenewalPrice`, `ecs DescribeSpotPriceHistory`, `ecs DescribeAccountAttributes`, `ecs DescribeCloudAssistantStatus`, `ecs DescribeTasks`, `ecs ListTagResources`, `vpc DescribeVpcs`, `vpc DescribeVpcAttribute`, `vpc DescribeVSwitches`, `vpc DescribeVSwitchAttributes`, `vpc DescribeRegions`, `vpc DescribeZones`, `vpc DescribeVRouters`, `vpc DescribeRouteTableList`, `vpc DescribeRouteEntryList`, `vpc DescribeEipAddresses`, `vpc DescribeEipMonitorData`, `vpc DescribeCommonBandwidthPackages`, `vpc DescribeNatGateways`, `vpc GetNatGatewayAttribute`, `vpc DescribeSnatTableEntries`, `vpc DescribeForwardTableEntries`, `vpc DescribeNetworkAcls`, `vpc DescribeNetworkAclAttributes`, `vpc DescribeHaVips`, `vpc DescribeFlowLogs`, `vpc DescribeIpv6Gateways`, `vpc DescribeIpv6Addresses`, `vpc DescribeRouterInterfaces`, `vpc DescribeVpnGateways`, `vpc DescribeVpnGateway`, `vpc ListDhcpOptionsSets`, `vpc ListIpv4Gateways`, `vpc ListPrefixLists`, `vpc ListVpcGatewayEndpoints`, `vpc ListTagResources`, `rds DescribeDBInstances`, `rds DescribeRegions`, `rds DescribeAvailableZones`, `rds DescribeDatabases`, `rds DescribeAccounts`, `rds DescribeDBInstanceHAConfig`, `rds DescribeDBInstanceIPArrayList`, `rds DescribeDBInstancePerformance`, `rds DescribeResourceUsage`, `rds DescribeParameters`, `rds DescribeBackupPolicy`, `rds DescribeBackupTasks`, `rds DescribeDBInstanceMonitor`, `rds DescribeReadDBInstanceDelay`, `rds DescribeSecurityGroupConfiguration`, `rds DescribeTags`, `rds ListTagResources`, `slb DescribeLoadBalancers`, `slb DescribeLoadBalancerAttribute`, `slb DescribeLoadBalancerListeners`, `slb DescribeLoadBalancerHTTPListenerAttribute`, `slb DescribeLoadBalancerHTTPSListenerAttribute`, `slb DescribeLoadBalancerTCPListenerAttribute`, `slb DescribeLoadBalancerUDPListenerAttribute`, `slb DescribeHealthStatus`, `slb DescribeVServerGroups`, `slb DescribeVServerGroupAttribute`, `slb DescribeRules`, `slb DescribeAccessControlLists`, `slb DescribeAccessControlListAttribute`, `slb DescribeServerCertificates`, `slb DescribeRegions`, `slb DescribeZones`, `slb DescribeTags`, `slb ListTagResources`, `alb ListLoadBalancers`, `alb GetLoadBalancerAttribute`, `alb ListListeners`, `alb GetListenerAttribute`, `alb GetListenerHealthStatus`, `alb ListListenerCertificates`, `alb ListServerGroups`, `alb ListServerGroupServers`, `alb ListAcls`, `alb ListAclEntries`, `alb ListSecurityPolicies`, `alb ListTagResources`, `alb DescribeRegions`, `alb DescribeZones`, `nlb ListLoadBalancers`, `nlb GetLoadBalancerAttribute`, `nlb ListListeners`, `nlb GetListenerAttribute`, `nlb GetListenerHealthStatus`, `nlb ListListenerCertificates`, `nlb ListServerGroups`, `nlb ListServerGroupServers`, `nlb ListSecurityPolicy`, `nlb ListTagResources`, `nlb DescribeRegions`, `nlb DescribeZones`, `ram GetUser`, `ram ListUsers`, `ram GetGroup`, `ram ListGroups`, `ram ListUsersForGroup`, `ram ListGroupsForUser`, `ram GetRole`, `ram ListRoles`, `ram GetPolicy`, `ram GetPolicyVersion`, `ram ListPolicies`, `ram ListPolicyVersions`, `ram ListPoliciesForUser`, `ram ListPoliciesForGroup`, `ram ListPoliciesForRole`, `ram ListEntitiesForPolicy`, `ram GetPasswordPolicy`, `ram GetSecurityPreference`, `ram GetAccountAlias`, `ram GetLoginProfile`, `ram ListAccessKeys`, `ram GetAccessKeyLastUsed`, `alidns DescribeDomains`, `alidns DescribeDomainInfo`, `alidns DescribeDomainRecords`, `alidns DescribeDomainRecordInfo`, `alidns DescribeSubDomainRecords`, `alidns DescribeDomainGroups`, `alidns DescribeDomainNs`, `alidns DescribeRecordLogs`, `alidns ListTagResources`, `cdn DescribeUserDomains`, `cdn DescribeCdnDomainDetail`, `cdn DescribeCdnService`, `cdn DescribeDomainBpsData`, `cdn DescribeDomainTrafficData`, `cdn DescribeDomainHitRateData`, `cdn DescribeDomainHttpCodeData`, `cdn DescribeDomainQpsData`, `cdn DescribeRefreshTasks`, `cdn DescribeRefreshQuota`, `cms DescribeMetricList`, `cms DescribeMetricLast`, `cms DescribeMetricData`, `cms DescribeMetricTop`, `cms DescribeMetricMetaList`, `cms DescribeProjectMeta`, `cms DescribeMonitoringAgentStatuses`, `ess DescribeScalingGroups`, `ess DescribeScalingInstances`, `ess DescribeScalingRules`, `ess DescribeScalingActivities`, `ess DescribeScheduledTasks`, `ess DescribeAlarms`, `ess DescribeRegions`, `r-kvstore DescribeInstances`, `r-kvstore DescribeRegions`, `r-kvstore DescribeZones`, `r-kvstore DescribeAccounts`, `r-kvstore DescribeHistoryMonitorValues`, `r-kvstore DescribeBackupPolicy`, `r-kvstore DescribeSecurityIps`, `r-kvstore ListTagResources`, `kms ListKeys`, `kms DescribeKey`, `kms ListAliases`, `kms ListAliasesByKeyId`, `kms ListKeyVersions`, `kms DescribeKeyVersion`, `kms ListSecrets`, `kms DescribeRegions`, `resourcemanager GetResourceDirectory`, `resourcemanager ListAccounts`, `resourcemanager GetAccount`, `resourcemanager ListFoldersForParent`, `resourcemanager GetFolder`, `resourcemanager ListResourceGroups`, `resourcemanager GetResourceGroup`, `resourcemanager ListResources`, `tag ListTagKeys`, `tag ListTagValues`, `tag ListTagResources`, `tag ListResourcesByTag`, `oss ls`, `oss stat`, `oss du`.

The product comes first and the call second, spelled as here. aliyun also takes most calls as `ecs describe-instances`, through another part of the program with flags of its own; those are not listed.

**How it was checked (pinned 3.6.3, Linux x86_64, SHA-256 checked).** Every listed call was looked up in the API catalogue the program carries: each is an RPC call. Each was run with made-up keys against a local stand-in for the API: it sent one request, for that call alone, and wrote no file. `oss ls`, `oss stat` and `oss du` sent only `GET`s. No run used a real account.

**What the answers hold.** The field names of every listed answer were gone through in the same catalogue, free-form ones included, and so were those of the calls below. Left out because of it:

- `vpc DescribeCustomerGateways`: `AuthKey`, the BGP key. `vpc DescribeVpnConnection*`: the tunnel's pre-shared key.
- `ecs DescribeUserData`, `ecs DescribeLaunchTemplateVersions`, `ess DescribeScalingConfigurations`: user data, which often holds passwords.
- `ecs DescribeInvocations`, `DescribeInvocationResults`, `DescribeCommands`, `DescribeSendFileResults`, `GetInstanceConsoleOutput`, `GetInstanceScreenshot`, `DescribeInstanceVncUrl`: what was run on a server, what it printed, or a way in.
- `rds DescribeBackups` and the log file calls: download links. `rds DescribeDBInstanceAttribute` and `DescribeDBInstanceNetInfo`: connection addresses. `rds DescribeSlowLogs`, `DescribeSlowLogRecords`, `DescribeSQLLogRecords`, `DescribeErrorLogs`: SQL and error text. `rds DescribeEvents`: `EventPayload`, a free-form record of what was done.
- `cms DescribeMetricRuleList`, `DescribeAlertLogList`, `DescribeContactList`: webhook addresses, which can carry a token. `cms DescribeMonitoringAgentAccessKey`: a key.
- `cdn DescribeCdnDomainConfigs`: a domain's settings as free values (`ArgValue`), where a URL-signing key can be. `alb ListRules`: header values a rule adds (`InsertHeaderConfig`).
- `kms`: every call that returns a secret or a key's material (`GetSecretValue`, `Decrypt`, `GenerateDataKey`). `kms ListSecrets` gives names.
- `oss cat`, `cp`, `sync`, `sign`, `hash` and the `bucket-*` commands: they print or copy a file, make a public link, read a local file, or write with `--method put`.
- `cs`, `sls` and `fc` (container clusters, logs, functions), whole. They are called by path, and aliyun puts a parameter into the path as it is (`internal/legacyapi/request.go`, `path()`), so an ID with a `/` in it could turn a listed read into another one, such as a cluster's kubeconfig.

What stays and is worth knowing: `rds DescribeDBInstances` (`ConnectionString`) and `r-kvstore DescribeInstances` (`ConnectionDomain`) give a database's host name, never a user or a password. `ram GetUser` and `ListUsers` give email addresses and phone numbers, and `alidns DescribeDomains` a registrant's email. `ram ListAccessKeys` gives IDs, never a secret. Policies, tags, descriptions, DNS records and scaling activities are printed as their author wrote them.

**Blocked at Read-only**, beside the flags blocked at every level:

- `--endpoint`, `-e`: they send the signed request to any host. `--insecure` sends it unencrypted.
- `--force`: it turns off the check of a call's parameters. `ecs DescribeRegions --force --action DeleteInstance` put both names in the request.
- `--header`: with `--cli-sign-version v4`, `--header x-acs-version=...` replaced the API version sent, and a `Host` header can be set the same way. `x-acs-action` was not replaced.
- `--ram-role-arn`: with the profile's own key, aliyun takes the role before the call (`config/profile.go`, `AutoModeRecognition`), so it would run as someone else.
- `--dryrun`, `--cli-dry-run`, `--cli-dry-run-json`: they print the request. With `--ResourceType-FILE /proc/self/environ`, each printed the run's variables, the AccessKey secret among them.
- `--body`, `--body-file`: no listed read takes one.
- `--pager`: it takes the name of the parameter it adds from the caller (`openapi/pager.go`, `MoveNextPage`), after the check of a call's parameters. `ecs DescribeInstanceAttribute --pager "NextToken={action: NextToken}.action"` sent `action` beside `Action` from the second page on, as `--force` did. A page can still be asked for with the call's own paging parameter, whose name differs between products. The trigger uses `--pager`, so it needs Standard. Its other name in the source, `--all-pages`, is refused by the program itself.
- `--cli-input-json`: it reads a file on the machine into the call's parameters, and its error shows the first character of one that is not JSON.
- `--estimate-cost`: it sends the parameters to Alibaba Cloud's price service (`cloudcontrol.aliyuncs.com`, whatever `--endpoint` says) in place of the listed call. `--estimate-cost-context` does nothing without it.
- Under `oss`: `--loglevel` writes `ossutil.log` in the working folder; `-c` and `--config-file` name another settings file; `--proxy-host` sends the signed request through a host the caller names; `--payer` (with `requester`) agrees to pay for the requests to a bucket someone else owns (`X-Oss-Request-Payer`, sent by `ls`, `stat` and `du`).

Left open, as they change neither the call nor where it goes on a listed read: `--method` (it takes `GET` or `POST` alone, and the call stays the same), `--roa` (ignored), `--version` (a version aliyun does not know is refused without `--force`), `--waiter`, `--output`, `--cli-query`, `--log-level`.

**Blocked at every level now**, under `oss`: `-i`, `-k` and `-t`, the short names of `--access-key-id`, `--access-key-secret` and `--sts-token`, which were blocked already (`oss ls -i OTHER -k x` signed with the other key); and `--skip-verify-cert`, `oss`'s own name for `--skip-secure-verify`.

And on any command, as extra defence: `--auto-plugin-install` and `--auto-plugin-install-enable-pre`. In 3.6.3 only `configure set`, blocked already, reads them (`config/configure_set.go`); on another command they change nothing, and the two variables Pill sets to `false` decide. A later version could read them elsewhere.

`-e` is refused inside any one-dash word at Read-only, and so are `-i`, `-k` and `-t` after `oss`.

Still open: `--<Parameter>-FILE <path>` reads a file on the machine into a parameter, so its content goes to Alibaba Cloud in the request. From elsewhere, paths outside the call's own folder are refused (above).

## A call from elsewhere keeps nothing in the profile (2027-01-01)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, `HOME` among them on Linux and Windows. aliyun runs the plugins it finds in `$HOME/.aliyun`, so one left there by such a call would run at the next call on the machine itself, where nothing confines it. On macOS `HOME` is the owner's real home, which such a call can't write. So the state named under Known gaps (telemetry preference, plugin and update caches) is no longer shared between a call from elsewhere and the machine's own runs.

The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/alibaba-cloud-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted. Nobody signs in again: the AccessKey is in the node's secrets, not in the profile's folder. Removing the profile deletes its part of it too.
