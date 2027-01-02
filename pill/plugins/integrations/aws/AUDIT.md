# AWS — integration audit

## Upstream

- Repository: https://github.com/aws/aws-cli (AWS CLI v2 lives on the default branch `v2`; release tags are bare versions such as `2.43.7`).
- License: Apache-2.0. GitHub's license detector reports `NOASSERTION` because the root file is the short Apache notice rather than the full text, but https://github.com/aws/aws-cli/blob/2.43.7/LICENSE.txt reads "Licensed under the Apache License, Version 2.0", and every source file carries `SPDX-License-Identifier: Apache-2.0` (for example https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/update.py#L1-L2).
- Binary: `aws` (a PyInstaller build; see Install strategy).
- Maintainer: Amazon Web Services (the `aws` GitHub organisation; installers are published on `awscli.amazonaws.com` and signed with the AWS CLI PGP key embedded in https://github.com/aws/aws-cli/blob/2.43.7/scripts/install-v2/install.sh).

## Pinned release

- Version: 2.43.7, the newest 2.x tag on 2026-12-13 (`GET https://api.github.com/repos/aws/aws-cli/tags`, highest `2.*` tag; tag commit `994729f7bf2acec53328f731b449b7b310b4416d`, committed 2026-12-10T19:05:50Z). It is also the top entry of https://github.com/aws/aws-cli/blob/2.43.7/CHANGELOG.rst.
- AWS CLI v2 is not published as GitHub release assets. AWS publishes versioned bundles at `https://awscli.amazonaws.com/awscli-exe-linux-<arch>-<version>.zip`, documented at https://docs.aws.amazon.com/cli/latest/userguide/getting-started-version.html and built into the official install script (https://github.com/aws/aws-cli/blob/2.43.7/scripts/install-v2/install.sh#L396-L409). Both URLs below answered `HTTP 200`, `Content-Type: application/zip`, `Last-Modified: Thu, 10 Dec 2026` on 2026-12-13 (x86_64: 80,339,154 bytes; aarch64: 77,792,267 bytes).

| Platform | URL | SHA-256 |
|---|---|---|
| linux_x86_64 | https://awscli.amazonaws.com/awscli-exe-linux-x86_64-2.43.7.zip | 392c068dbe744158b8d78b799d45ce2cab314718a59c52ca87f1a023351260c7 |
| linux_arm64 | https://awscli.amazonaws.com/awscli-exe-linux-aarch64-2.43.7.zip | 823285d1dfb9ed0f1df8a5ac28591a58d574fbf4680df53d74452e9a44937557 |
| darwin_arm64 | https://awscli.amazonaws.com/AWSCLIV2-2.43.7.pkg | 1b127928d0ab5383fbeba6af3ce03adb67b43d8a8d068c4873efbe9c627a8958 |
| darwin_x86_64 | https://awscli.amazonaws.com/AWSCLIV2-2.43.7.pkg | 1b127928d0ab5383fbeba6af3ce03adb67b43d8a8d068c4873efbe9c627a8958 |

The two darwin rows are the same file: one universal package for Apple Silicon and Intel Macs (see macOS below).

Where the sums come from: AWS publishes no SHA-256 file for these bundles (`.../awscli-exe-linux-x86_64-2.43.7.zip.sha256` is `404`). It publishes detached PGP signatures instead (`.../awscli-exe-linux-x86_64-2.43.7.zip.sig` and `.../awscli-exe-linux-aarch64-2.43.7.zip.sig` both `200`), verifiable with the AWS CLI public key (key block in install.sh above; also https://docs.aws.amazon.com/cli/latest/userguide/getting-started-install.html). The sums above were therefore computed from the downloaded zips in a cloud sandbox, after each zip's `.sig` verified against the AWS CLI key. No release file was downloaded locally.

Sandbox verification: both zips were downloaded on two separate clean cloud sandboxes (2026-12-13), and both computed the SHA-256 sums above. In the second sandbox, the AWS CLI Team key `FB5DB77FD5C118B80511ADA8A6310ACC4672475C` was fetched from keyserver `keyserver.ubuntu.com`; its fingerprint is the one on https://docs.aws.amazon.com/cli/latest/userguide/getting-started-install.html. `gpg --verify` reported `VALIDSIG` by that key for both `.zip.sig` files (signed 2026-12-10). Each zip holds `aws/dist/aws` (`asset_pattern`). The manifest also passes the manifest schema (python-jsonschema and ajv, Draft 2020-12) and `IntegrationManifest::from_json` + `check(None, allow_built_in = true)`. These checks predate the hardening fixes; the re-verification after them is under Hardening fixes below.
## Install strategy

`github_release`, used for its contract ("https download + SHA-256 pin"), not because the files are on GitHub. `linux_x86_64`, `linux_arm64`, `darwin_arm64` and `darwin_x86_64` are offered; `os_support` is `["linux", "macos"]`:

- macOS: AWS ships v2 for macOS only as a `.pkg` installer (`AWSCLIV2-<version>.pkg`, install.sh lines 404-408, which runs it with `installer -pkg`, lines 625-663). Pill never runs it. Its installer reads the package as an archive instead (see macOS below): only the payload is unpacked into the version's own folder, as for the Linux zip, and the package's scripts are never read or run.
- Windows: only `.msi` (getting-started-install page). Not offered.
- musl Linux (Alpine) is unsupported upstream: the bundle needs glibc (install.sh line 300).

`asset_pattern` is `aws/dist/aws` (Linux); `asset_patterns` gives both darwin targets `aws-cli/aws`, where the `.pkg` payload keeps it. The zip is built by https://github.com/aws/aws-cli/blob/2.43.7/scripts/installers/make-exe#L56-L75: the PyInstaller output is copied into `aws/dist/` and the folder `aws/` is zipped (with `aws/install` from https://github.com/aws/aws-cli/blob/2.43.7/exe/assets/install). `aws/dist/aws` is a PyInstaller one-folder executable: it loads its Python runtime and libraries from the rest of `aws/dist/` next to it. The official installer keeps the whole `dist` folder and symlinks `bin/aws -> ../dist/aws` (exe/assets/install lines 119-136). See Known gaps.

## macOS (`.pkg`)

Provenance:

- URL: `https://awscli.amazonaws.com/AWSCLIV2-2.43.7.pkg`, the versioned name the official install docs and install.sh use (https://github.com/aws/aws-cli/blob/2.43.7/scripts/install-v2/install.sh#L404-L408). On 2026-12-16 it answered `HTTP 200`, `Content-Length: 66343415`, `Last-Modified: Thu, 10 Dec 2026 19:45:58 GMT` (the same day as the Linux zips and the 2.43.7 tag). The unversioned `AWSCLIV2.pkg` already serves a newer build and is never used.
- SHA-256 `1b127928d0ab5383fbeba6af3ce03adb67b43d8a8d068c4873efbe9c627a8958` over 66,343,415 bytes, from two independent downloads of the same URL on 2026-12-16:
  - a clean cloud sandbox (`sha256sum`), downloaded again in a second sandbox run (`sha256sum -c` passed);
  - a Mac (`shasum -a 256`), the same sum.

  AWS publishes no checksum or PGP signature for the `.pkg` (`AWSCLIV2-2.43.7.pkg.sha256` and `.pkg.sig` both `404`).
- Signature, verified on that Mac against the system's own Apple trust store (not only read from the certificates the package carries):
  - `pkgutil --check-signature AWSCLIV2-2.43.7.pkg`: `Status: signed by a developer certificate issued by Apple for distribution`; `Notarization: trusted by the Apple notary service`; `Signed with a trusted timestamp on: 2026-12-10 19:14:48 +0000`.
  - Certificate chain:
    1. `Developer ID Installer: AMZN Mobile LLC (94KV3E626L)`, SHA-256 `5C:45:BE:63:FD:52:10:07:2D:66:56:77:5C:A9:FF:25:91:6D:3F:01:F7:0E:9A:8A:05:F6:2D:62:B2:88:8D:A9`, expires 2030-09-26;
    2. `Developer ID Certification Authority`, expires 2031-09-17;
    3. `Apple Root CA`, SHA-256 `B0:B1:73:0E:CB:C7:FF:45:05:14:2C:49:F1:29:5E:6E:DA:6B:CA:ED:7E:2C:68:C5:BE:91:B5:A1:10:01:F0:24`, expires 2035-02-09.
  - `spctl -a -vv -t install AWSCLIV2-2.43.7.pkg`: `accepted`, `source=Notarized Developer ID`, `origin=Developer ID Installer: AMZN Mobile LLC (94KV3E626L)`.
  - The same chain was also read from the XAR table of contents (RSA and CMS signatures) in the cloud sandbox. That reading alone proves nothing, since embedded certificates can be copied into any XAR; the `pkgutil`/`spctl` checks above are the signature verification.
  - At install time Pill enforces the pinned SHA-256, which covers every byte, so a later rebuild or re-signing under the same name is refused. The signature is verified when a version is pinned, not on each node.

Layout, read in the same sandbox without installing:

- A XAR (version 1, zlib table of contents) of one component, `aws-cli.pkg`, beside `Distribution` and `Resources/`. The component holds `Bom`, `PackageInfo`, `Scripts` and `Payload`.
- `Payload` is stored as it is (`application/octet-stream`), a gzip of a portable `odc` cpio (`070707`), 243,202,048 bytes unpacked: 8,972 entries (7,779 files and 1,193 folders), 241,960,868 bytes of files, the largest `aws-cli/awscli/data/ac.index` (23,482,368 bytes). There are no symbolic links, no hard links, no devices and no FIFOs; one name has a space (`aws-cli/setuptools/_vendor/jaraco/text/Lorem ipsum.txt`). Only zero padding follows the cpio trailer. These sizes are inside both installers' bounds: the plugin's `ArchiveLimits` default of 512 MiB, 256 MiB per entry and 20,000 entries (raised from 10,000 alongside `.pkg` support, to match the node and leave room for version bumps), and the node's 1 GiB, 512 MiB and 20,000.
- `aws-cli/aws` (and `aws-cli/aws_completer`) is a Mach-O universal binary with two slices, `x86_64` (CPU type `0x01000007`) and `arm64` (`0x0100000c`), checked by its fat header and by `file`: one download for both `darwin_arm64` and `darwin_x86_64`. Like the Linux build it is a PyInstaller one-folder program that loads its runtime (`_awscrt.abi3.so`, Python libraries, `awscli/data`) from beside it, which is why the whole payload is kept (`aws-cli/` in the version's folder) and `asset_patterns` names the program inside it.

Extraction safety (`pill/crates/macpkg`, used by `crates/plugin`'s `SafeExtractor` path and by the node's own installer):

- Pill checks the whole package's SHA-256 before reading a byte of it, then reads the XAR header and its table of contents. The table must be at most 1 MiB inflated, the size its header says, no DTD, at most 100,000 XML nodes, nested no deeper than 16 folders. Pill then takes the package's one `Payload`: a product of several components, a payload stored compressed a second time, an offset or length past the end, or a `pbzx`/`newc` payload is refused.
- `Scripts` (the preinstall and postinstall programs), `Distribution` (installer JavaScript), `Bom` and `PackageInfo` are never read; nothing runs `installer`, `pkgutil` or any part of the package, and nothing goes to `/usr/local` or needs root.
- The cpio is streamed out of the gzip, never inflated whole. Both installers check, for every entry:
  - no `..` and no absolute path;
  - files created new, never setuid/setgid/sticky;
  - limits on total size, per-entry size and entry count.
- Hard-linked files are refused, as are names or link targets over 4,096 bytes, a cut-short body or gzip, and any non-zero byte after the trailer.
- For a `.pkg`, the node's installer, which is what installs on a machine, still refuses every link, device and FIFO, so no folder on its path can be a link. For a tar or the Linux `.zip` it now keeps symbolic links that stay inside the folder (`Links`): relative targets that never climb above it, made only after every file so nothing is written through one, never under another link, and each resolved inside the folder once made. Hard links, devices and FIFOs stay refused. It writes with `O_NOFOLLOW`.
- The plugin's `SafeExtractor` keeps links only inside the folder, as for a tar. It also refuses Windows device names and checks that every parent is a real folder; the node needs neither: it makes links only after every file is written, never under another link, and runs on macOS and Linux only.
- Tests: `pill/crates/macpkg/src/tests.rs` (format and hostile inputs), `pill/crates/plugin/tests/macos_pkg.rs` (`SafeExtractor`, limits, traversal, link escape, `asset_patterns`, and this manifest on all four platforms), and the node's `a_macos_pkg_release_unpacks_its_payload_alone`.

Platform-specific behaviour: none of the environment overrides, blocked subcommands or blocked flags below depends on the OS; they apply on macOS unchanged. The node user's `~/.aws` is a **larger** residual on macOS than on Linux (see Profiles, macOS): there `isolates_home()` is false (`pill/crates/proto/src/integrations_exec.rs`), so `HOME` is the owner's real home.

Release ordering:
- A Mac node built before `.pkg` support cannot unpack a `.pkg`, and the hub has no node-version gate for it: such a node would be offered AWS and fail at install with "the release does not unpack". The macOS `pill-node` that reads `.pkg` files must ship with, or before, this manifest.
- "AWS on Macs" stays out of What's New until Mac nodes run that build **and** a Mac smoke test passes. The smoke test: install, timed; `aws --version`; a proxied `aws sts get-caller-identity` from a cloud-sandbox thread, with `~/.aws` unreadable.

### Post-merge macOS smoke receipt (2026-12-16)

The Mac smoke test above, run on a macOS `pill-node` after the `.pkg` support merged:

- **Payload SHA-1 provenance (`AWSCLIV2-2.43.7.pkg`):** XAR v1 header `hdr_size=28`, `toc_comp_len=4807`, `heap_offset=4835`; one `Payload` entry, `offset=738569`, `length=65593268`, so the slice is `[743404:66336672]`. `sha1(pkg[743404:66336672])` is `132c88f61211a4014339f878b4e58bbcc59693dc`, equal to the signed TOC `archived-checksum`. The Developer ID Installer signature and notarization verified again: `pkgutil --check-signature` and `spctl -a -vv -t install` both accepted it (`Developer ID Installer: AMZN Mobile LLC (94KV3E626L)`).
- **Timed `.pkg` install (macOS `pill-node` 0.1.1 pre-release build 18, its `pill-macpkg` reader):** `39.0s` wall clock to extract into `<node-data>/integrations/installs/dev.pill.aws/2.43.7/`, with `aws-cli/aws` linked as `<node-data>/integrations/bin/aws`. `0` runs of `installer`, `pkgutil`, `xar` or `cpio` across 806 process polls. `aws --version` printed `aws-cli/2.43.7 Python/3.14.10 Darwin/27.0.0 exe/arm64` (universal Mach-O, `x86_64` + `arm64`). The profile's empty `aws/{config,credentials,boto}` folders were created `0700`.
- **Proxied cloud-sandbox `~/.aws` confinement:** from an off-Mac Linux cloud sandbox proxied to the macOS `pill-node`:
  - `sts get-caller-identity` succeeded (`exit_code=0`);
  - `--profile`, `--prof` and `configure list-profiles` were refused before spawn;
  - `file://~/.aws/config` was refused by the node's path guard before spawn;
  - `fileb://` paramfiles (`fileb:///…`, firmlink and case-variant paths to `~/.aws/config`) got past the path guard (`escapes()`) of pre-release build 18 and reached the CLI, where macOS Seatbelt denied the read with `[Errno 1] Operation not permitted` (`exit_code=252`), while a non-proxied local Pill run passed the explicit `--cli-input-json file://~/.aws/config` paramfile and read the file (`Invalid JSON received`, `exit_code=252`).
- **Path-guard gap on pre-release build 18 (closed by commits `15e44ba1e9` and `5ed7a014a3`):** on build 18, `fileb://` bypassed `escapes()`, and `--cli-input-json fileb:///etc/hosts` read `/etc/hosts`, which is outside Seatbelt's private-path deny list (`Invalid JSON received`, `exit_code=252`). Commit `15e44ba1e9` added `fileb:` refusal and commit `5ed7a014a3` (2026-12-17) extended `escapes()` (`pill/crates/proto/src/integrations_exec.rs`) to refuse any scheme's host-rooted address and env-expanded paths plus Hub pre-dispatch checks, with these build-18 cases as regression tests; "AWS on Macs" graduated to What's New in `pill-node` 0.1.1 pre-release build 22.

## Telemetry & self-update

Environment overrides:

| Variable | Value | Why / citation |
|---|---|---|
| `DO_NOT_TRACK` | `1` | Pill baseline. |
| `AWS_PAGER` | `""` | Turns the pager off. Documented: "To disable all use of an external paging program, set the variable to an empty string" (https://docs.aws.amazon.com/cli/latest/userguide/cli-configure-envvars.html, `AWS_PAGER`); read first in the pager chain, https://github.com/aws/aws-cli/blob/2.43.7/awscli/clidriver.py#L388-L403. |
| `AWS_CLI_AUTO_PROMPT` | `off` | Keeps the interactive auto-prompt off whatever a config file says (env beats config: clidriver.py lines 415-430; documented values on the env-var page). Since the config file is pinned to the profile's own empty folder (Profiles), this is defence in depth. |
| `AWS_EC2_METADATA_DISABLED` | `true` | Stops the credential and region chains from falling back to the node's EC2 instance metadata service, so a profile with missing or rejected keys can never silently act as the node's instance role. Documented: "If set to true, user credentials or configuration (like the Region) are not requested from IMDS" (env-var page); read at https://github.com/aws/aws-cli/blob/2.43.7/awscli/botocore/utils.py#L376-L378. |
| `AWS_IGNORE_CONFIGURED_ENDPOINT_URLS` | `true` | Ignores `endpoint_url` settings from any config file or `AWS_ENDPOINT_URL*` variable, so no configuration can redirect a profile's signed requests to another host. Defence in depth: the node user's `~/.aws/config` is no longer read at all (`AWS_CONFIG_FILE` is pinned, see Profiles). An explicit `--endpoint-url` on the call still works. Documented: "If enabled, the AWS CLI ignores all custom endpoint configurations" (env-var page); https://github.com/aws/aws-cli/blob/2.43.7/awscli/botocore/configprovider.py#L118-L123, used at awscli/botocore/args.py lines 350-364. |
| `AWS_CLI_SESSION_ID_DISABLED` | `true` | The CLI's own telemetry switch: `is_telemetry_disabled()` reads it (https://github.com/aws/aws-cli/blob/2.43.7/awscli/telemetry.py#L42 and #L314-L327). When set, no per-host session id is minted, the session database under `~/.aws/cli/cache` is never opened, and no `sid/` component is added to the User-Agent. It is also the CLI-wide opt-out the Amplify telemetry honours (below). |
| `AWS_AMPLIFY_TELEMETRY` | `0` | Opt-out for the anonymous usage data `aws amplifygen3` collects (on by default): https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/amplifygen3/telemetry/config.py#L21-L30 and #L51 (falsey values `0/false/no/off`); documented in the command help, https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/amplifygen3/telemetry/command.py#L86-L96. |
| `AWS_CLI_AGENT_TOOLKIT_HINT_DISABLED` | `true` | Suppresses the post-`configure` prompt that offers to install AWS skills and an MCP server into detected AI coding agents: https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/agenttoolkit/hint.py#L51 and #L73-L86 (`hint_disabled()` inside `_is_eligible()`); also checked after `aws update` (https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/update.py#L18-L22). |
| `AWS_CSM_ENABLED` | `false` | Client-side monitoring (per-call metrics sent over UDP to a local agent). Off by default; set so no config file's `csm_enabled` can turn it on (defence in depth now that `AWS_CONFIG_FILE` is pinned, see Profiles): https://github.com/aws/aws-cli/blob/2.43.7/awscli/botocore/configprovider.py#L128-L133, used at awscli/botocore/session.py line 234. |

No update notifier: v2 has no background update check. Updating is only the explicit `aws update` command (blocked below). `AWS_CA_BUNDLE` and other TLS settings are deliberately not set.

Blocked subcommands:

| Entry | Why |
|---|---|
| `update` | Self-update: downloads and runs the newest installer from `https://awscli.amazonaws.com` (https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/update.py#L27 and #L99-L108). The zip build reports distribution source `exe`, which `aws update` supports (line 29), so it would work on a Pill install. |
| `login`, `signup`, `logout` | `aws login` and `aws signup` start browser sign-in and by default open a local callback server for the redirect (https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/login/login.py#L57-L70, `--remote` disables it), then write long-lived refresh tokens to `~/.aws/login/cache` and region to `~/.aws/config`, both in the node user's shared HOME (signup.py lines 12-26). That would put credentials outside the profile and change the node user's own CLI. `logout` deletes that shared cache. Registered at https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/login/__init__.py. |
| `sso login`, `sso logout` | IAM Identity Center sign-in runs a local HTTP callback server (https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/sso/utils.py#L259-L285, `_QuietHTTPServer` line 360) and caches tokens in the shared `~/.aws/sso/cache`. Same reasons as `login`. |
| `sso get-role-credentials`, `sso-oidc` | With an IAM Identity Center sign-in's access token, `sso get-role-credentials` mints credentials for any role the person can use in any account, not just the profile's one; `sso-oidc` registers clients and starts or completes sign-ins of its own. Agents never need them: Pill gets the profile's own role credentials before each run (see Sign-in & secrets). |
| `configure sso`, `configure sso-session`, `configure set`, `configure import`, `configure mfa-login` | Write profiles, keys or session credentials into `~/.aws/config` / `~/.aws/credentials` (https://github.com/aws/aws-cli/tree/2.43.7/awscli/customizations/configure: `sso_commands.py` lines 152 and 533, `set.py` line 30, `importer.py` line 24, `mfalogin.py` line 54). With `AWS_CONFIG_FILE` and `AWS_SHARED_CREDENTIALS_FILE` pinned to profile-owned empty folders (Profiles), writes would fail anyway; blocked either way. |
| `configure get`, `configure list`, `configure list-profiles`, `configure export-credentials` | Blocked on every OS as defence in depth: read `~/.aws/config` / `~/.aws/credentials` or export whatever credentials the chain resolves (`get.py`, `list.py`, `listprofiles.py`, `exportcreds.py`). Combined with the credential-file pins in Profiles, Pill's keys stay strictly in the run's environment and the CLI never auto-loads the node user's `~/.aws` files. An explicit `file://` paramfile on an unconfined local run can still read any file the node user can read, `~/.aws/config` included (post-merge smoke, above); proxied runs are refused one by the path guard. |
| `configure add-model` | Installs a service model into `~/.aws/models`, changing what every later `aws` run loads (configure/addmodel.py line 88): an extension install. |
| `configure agent-toolkit`, `agent-toolkit add-skill`, `agent-toolkit update-skill`, `agent-toolkit remove-skill` | Install, update or remove AWS "skills", hooks and an MCP server configuration in the node's AI coding agents (https://github.com/aws/aws-cli/tree/2.43.7/awscli/customizations/agenttoolkit: `configure.py` line 78, `add_skill.py` line 30, `update_skill.py` line 199, `remove_skill.py` line 32, `hooks.py` line 26). That installs plugins into other programs. Read-only `get-skill-file`, `list-installed-skills`, `check-skill-updates` stay available. |
| `agent-registry install-skill`, `agent-registry uninstall-skill` | Same, for skills from an AWS Agent Registry (https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/agentregistry/install_skill.py#L530, `uninstall_skill.py` line 107). Its sign-in also opens a local callback port (`browserflow.py`, `AWS_AGENT_REGISTRY_CALLBACK_PORT`). |
| `amplifygen3 telemetry enable` | Telemetry enable command (https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/amplifygen3/telemetry/command.py#L75-L84). The env override already wins over the saved setting; this keeps the saved setting off too. |
| `amplifygen3 local run` | Starts a local backend gateway, Postgres, Mailpit and the app's dev server, all listening on local ports (https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/amplifygen3/local/run.py#L3441-L3460). Inbound listener. |
| `ssm start-session` | Needs the separate `session-manager-plugin` binary (not installed; https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/sessionmanager.py#L30-L55), and port-forwarding documents (`AWS-StartPortForwardingSession*`) open local listening ports. |
| `ec2-instance-connect open-tunnel` | With `--local-port` it listens on a local TCP port and forwards connections into the VPC (https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/ec2instanceconnect/opentunnel.py#L30 and #L71). Inbound forwarding. |
| `deploy install`, `deploy uninstall` | Download and install (or remove) the AWS CodeDeploy agent on the machine running the CLI (https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/codedeploy/install.py#L31-L36, `uninstall.py` line 26). Installs software on the node. |
| `codeartifact login` | Rewrites the node user's global npm, pip, twine, NuGet, dotnet or Swift configuration to use a CodeArtifact registry (https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/codeartifact/login.py#L770-L776; pip: `pip config set global.index-url`, line 602; npm, line 472). That would redirect the node's package installs, including the ones Pill makes. `aws codeartifact get-authorization-token` stays available. |

Matching is by subcommand prefix, so `["update"]` blocks only `aws update`, not `aws lambda update-function-code`.

## Webhooks

None. The CLI has no webhook receiver. Commands that open local listeners or tunnels (`amplifygen3 local run`, `ssm start-session`, `ec2-instance-connect open-tunnel`, and the sign-in callback servers of `login`, `signup`, `sso login`, `agent-registry` sign-in) are blocked or unreachable. `aws logs start-live-tail` is an outbound stream and stays allowed.

## Network egress

- `*.amazonaws.com`: every AWS service endpoint in the commercial partition (`dnsSuffix` `amazonaws.com`, https://github.com/aws/aws-cli/blob/2.43.7/awscli/botocore/data/partitions.json), including regional STS (`sts.us-east-1.amazonaws.com`) used by `test_args`, S3 virtual-hosted bucket hosts, and `awscli.amazonaws.com` (only used by the blocked `aws update`).
- `sts.amazonaws.com`: the global STS endpoint, listed explicitly for clarity (it is also covered by the wildcard).
- `*.api.aws`: the partition's `dualStackDnsSuffix` (same file), used when dual-stack endpoints are enabled and by services whose endpoint rules resolve there.
- China (`amazonaws.com.cn`), GovCloud-isolated and EU sovereign partitions are not listed; only the global commercial partition is supported in this version of the manifest.

## Sign-in & secrets

Two ways to connect, IAM Identity Center listed first.

### IAM Identity Center

- Flow: `device_code`, run by Pill on the machine that hosts the profile, never by `aws sso login`. The CLI keeps that sign-in under `~/.aws/sso/cache` in the home folder, and no setting moves it (see Why not `oauth_pkce` below).
- What the person gives: the access portal address, the Identity Center region, the 12-digit account and the permission set (role). An optional default region reaches the CLI as `AWS_REGION`. Left empty, it is the Identity Center region.
- Sign-in: Pill registers a client named `pill`, starts a device sign-in at the portal and shows the code and page on the person's screen. It then waits for the person to confirm, honouring AWS's poll interval and its requests to slow down. A busy or unreachable sign-in service is asked again until the code runs out. AWS GovCloud (US) and China regions are refused with a plain message: their sign-in services live under other names.
- Before each run: Pill gets the role's short-lived credentials from the access portal and gives them to the CLI as `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and `AWS_SESSION_TOKEN`. It gets them again when they would run out before the run could finish (at least 11 minutes ahead), and renews the sign-in first when needed. Two runs at once of one profile get them once. A renewed sign-in is saved straight away, so a failed call after it never loses it.
- When the sign-in has ended: the run is refused with "AWS sign-in expired for this profile: sign in again", and the profile's check fails, so its page offers to sign in again. Its settings and access stay.
- Where it lives: the sign-in, its client secret and the role's credentials stay in the profile's private secrets file on that machine, never sent to the hub and never written to `~/.aws`. Each token is removed from anything a run prints. The sign-in itself is never given to a program.
- `test_args`: `aws sts get-caller-identity --output json`, in the profile's own region.
- A profile keeps its way to connect: one that uses IAM Identity Center cannot be switched to an access key, or back. Add another profile instead.
- Triggers are polls alone: the credentials are made for one run, and each poll is one (see [Triggers](#triggers)). A stream would outlive them.

### Access key

- Flow: `api_key_guided`. The member creates an access key at https://console.aws.amazon.com/iam/home#/security_credentials (or for an IAM user) and pastes it into Pill's secret prompt.
- Variables, all read by the CLI's environment credential provider: `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_SESSION_TOKEN` (documented on https://docs.aws.amazon.com/cli/latest/userguide/cli-configure-envvars.html; provider: `EnvProvider`, https://github.com/aws/aws-cli/blob/2.43.7/awscli/botocore/credentials.py#L1222). The session token is optional and only needed for temporary keys. No `pattern` is set: IAM documents access key IDs only as 16-128 word characters.
- Why not `oauth_pkce`:
  - IAM Identity Center (`aws sso login`) registers a new OAuth client on every sign-in through the SSO-OIDC `RegisterClient` call and uses the returned `clientId` (https://github.com/aws/aws-cli/blob/2.43.7/awscli/botocore/utils.py#L3385-L3396 and #L3615-L3630). There is no static public `client_id` for `auth.oauth.client_id`, and the authorize/token URLs depend on each organisation's start URL and region.
  - `aws login` does use fixed client ids (`arn:aws:signin:::devtools/same-device` / `cross-device`, https://github.com/aws/aws-cli/blob/2.43.7/awscli/customizations/login/utils.py#L41-L44), but its token exchange is the SigV4 API operation `signin:CreateOAuth2Token` with a DPoP proof key (same file, lines 94-110 and 156). It returns temporary AWS credentials that the CLI keeps in its own cache and refreshes itself. Pill holding OAuth tokens would not give the CLI credentials it can read from the environment.
  - Both flows store tokens in the shared `~/.aws` caches and profile entries in the shared `~/.aws/config` (see Profiles), so the CLI's own commands for them are blocked. Pill runs the IAM Identity Center sign-in itself instead (see above). `AWS_LOGIN_CACHE_DIRECTORY` can move the `aws login` token cache (utils.py lines 4201-4208), but the `login_session` profile entry would still be written to the shared config.
- `test_args`: `aws sts get-caller-identity --region us-east-1 --output json`, a read-only call that needs no IAM permission and fails on bad keys. `--region us-east-1` is passed because the profile carries no region and IMDS region lookup is off.
- Where keys live: in the profile's private secrets file on the machine that keeps it (readable by that machine's Pill user alone, never sent to the hub), reaching `aws` only as the three variables. Nothing is written to `~/.aws` by setup.
- A profile kept from before there were two ways to connect uses its access key.

## Profiles

`xdg_env`, multi-profile, `default_profile` `default`. Each Pill profile has its own keys in its own secret variables, and Pill gives each profile its own `XDG_*` folders.

Why not the CLI's `--profile`: an explicitly given profile makes botocore drop the environment credential provider entirely, `disable_env_vars = session.instance_variables().get('profile') is not None` (https://github.com/aws/aws-cli/blob/2.43.7/awscli/botocore/credentials.py#L88-L92 and #L151-L171). AWS documents the same order: command-line options such as `--profile` override environment variables (https://docs.aws.amazon.com/cli/latest/userguide/cli-chap-configure.html#configure-precedence). So `profile_flag` isolation would make the CLI ignore the keys Pill injects and read `~/.aws/credentials` instead.

Why there is no `config_dir_env`: the CLI has no config folder variable. `AWS_CONFIG_FILE` and `AWS_SHARED_CREDENTIALS_FILE` each name a single file (https://github.com/aws/aws-cli/blob/2.43.7/awscli/botocore/configprovider.py#L56-L64; env-var page), and the CLI does not honour `XDG_CONFIG_HOME`; without them it uses `~/.aws` under `HOME`.

### Credential files pinned to the profile

`AWS_ACCESS_KEY_ID` is an `auth.fields` entry, and a profile's fields are only checked when given (profiles kept from before fields existed still run). So a profile can hold `AWS_SECRET_ACCESS_KEY` with no key ID. botocore's environment provider then finds no credentials (it needs both), and the chain moves on (https://github.com/aws/aws-cli/blob/2.43.7/awscli/botocore/credentials.py#L133-L148):

- `SharedCredentialProvider` reads `~/.aws/credentials`.
- `ConfigProvider` reads `~/.aws/config`.
- `BotoProvider` reads `$BOTO_CONFIG`, or else `/etc/boto.cfg` and then `~/.boto`, each with a `[Credentials]` section (credentials.py `BotoProvider`, around #L1531-L1569).

Pill keeps the member's real `HOME` on macOS (by design), so such a run would act as the node user's own AWS identity. Linux has the same gap through a system-wide `/etc/boto.cfg`.

The fix needs no new Pill code. `profiles.extra_dir_envs` sets:

- `AWS_SHARED_CREDENTIALS_FILE` = `<profile>/aws/credentials`
- `AWS_CONFIG_FILE` = `<profile>/aws/config`
- `BOTO_CONFIG` = `<profile>/aws/boto`. With it set, `BotoProvider` tries only that path.

These are set on every run, on every OS. The node (and `pill-plugin`'s runner) makes each path an empty `0700` **folder** before the program starts, the same mechanism as ComfyUI's `COMFY_SECRETS_PATH`. A file or link planted at a pinned path makes the run refused, not reopened. botocore's `raw_config_parse` raises `ConfigNotFound` for any path that is not a file (`os.path.isfile`, https://github.com/aws/aws-cli/blob/2.43.7/awscli/botocore/configloader.py#L139-L145):

- `SharedCredentialProvider`, `ConfigProvider` and `BotoProvider` return no credentials.
- The session reads an empty config (`{'profiles': {}}`).

**`AWS_CREDENTIAL_FILE` stays unset, on purpose.** `OriginalEC2Provider` reads it only when it is set. Pointed at a folder, `parse_key_val_file` raises `ConfigNotFound` (`utils.py` around #L711-L717), and `load()` does not catch that, so every run would fail. Unset, that provider returns nothing. The run's environment is built, not inherited, so no ambient value reaches the CLI. `scripts/audit-integrations.mjs` refuses a manifest that pins or overrides it.

The result:

- **No borrowed identity.** A profile without a full key pair gets `Unable to locate credentials`, never the node user's keys. A profile with a full pair is unchanged: the environment provider still comes first.
- **No node-user settings.** The node user's `[default]` region, output, `cli_pager`, s3 transfer settings, `credential_process`, `role_arn` and `sso_*` entries no longer apply.
- **`--profile` fails closed** (`The config profile (x) could not be found`). It stays in `blocked_flags`.
- **Nothing written.** Bare `aws configure` (not in `blocked_subcommands`) cannot write either file: writing onto a folder fails (`IsADirectoryError`).
- **Locked.** The variables are Pill's: neither `env_overrides`, secrets nor fields may name them (`reserved_envs`), and `scripts/audit-integrations.mjs` holds the manifest to all three pins.

Tests:

- `crates/plugin/tests/aws_integration.rs`: the pins as shipped, and a runner run with a planted fake `HOME/.aws` and `HOME/.boto`, with a control.
- `crates/hub/src/integrations/tests/planning.rs` (`aws_profiles_pin_the_shared_files_into_their_own_folder`): what the hub sends.
- `crates/node/src/integrations.rs` (`aws_runs_never_read_the_home_aws_files_without_a_key_id`): the node run from the bundled manifest.

Live check, aws-cli 2.43.7 (the pinned `linux_x86_64` zip, sha256-checked) in a clean cloud sandbox:

- The planted files:
  - `HOME/.aws/credentials`: key ID ending `0001`.
  - `HOME/.aws/config`: a region, and a `[profile x]`.
  - `HOME/.boto`: `[Credentials]`, key ID ending `0001`.
  - `/etc/boto.cfg`: `[Credentials]`, key ID ending `Y001`.
- The environment carries `AWS_SECRET_ACCESS_KEY` only, unless a case says otherwise.
- "Pinned" means each pinned variable points at an empty folder.

| Case | Command | Result |
|---|---|---|
| A: nothing pinned | `configure list` | key from `shared-credentials-file`, region from `~/.aws/config` (the gap) |
| B: shared files pinned | `configure list` | every value `<not set>` |
| B2: shared files pinned | `sts get-caller-identity` | `NoCredentials: Unable to locate credentials`, rc 253 |
| C: shared files pinned | `sts get-caller-identity --profile x` | `The config profile (x) could not be found`, rc 255 |
| D: shared files pinned | `configure set aws_access_key_id …` | `[Errno 21] Is a directory`, rc 255; nothing written |
| E: shared files pinned, full env pair | `configure list` | key and secret from `env` (unchanged) |
| F: shared files pinned, `BOTO_CONFIG` unset, `~/.boto` planted | `configure list` | key from `boto-config` (the gap found in review) |
| G: all three pinned, `~/.boto` planted | `configure list` | every value `<not set>` |
| G2: all three pinned, `~/.boto` planted | `sts get-caller-identity` | `NoCredentials`, rc 253 |
| H1: shared files pinned, `BOTO_CONFIG` unset, `/etc/boto.cfg` planted | `configure list` | key from `boto-config` (`/etc/boto.cfg`) |
| H2: all three pinned, `/etc/boto.cfg` planted | `configure list` | every value `<not set>` |
| I: all three pinned, full env pair | `configure list` | key and secret from `env` (unchanged) |

The planted files' hashes were unchanged after every case.

Residual risk:

- These are no longer read: the node user's `~/.aws/config` and `~/.aws/credentials`, `/etc/boto.cfg` and `~/.boto` (see above). Endpoint redirects are still neutralised by `AWS_IGNORE_CONFIGURED_ENDPOINT_URLS`, and IMDS by `AWS_EC2_METADATA_DISABLED`. Containers and web identity are never set: the environment is built, not inherited.
- A caller that passes `--profile <name>` now fails closed: no config file holds any profile. `runtime.blocked_flags` still refuses a caller's `--profile` and `--no-verify-ssl`, with every argparse abbreviation of each (`--p` ... `--profil`, `--no-v` ... `--no-verify-ss`). The agent safety note still tells agents never to pass it.
- Under `HOME` (the member's own on macOS, the profile's own on Linux), two of the CLI's own folders are still read. No variable moves either of them:
  - `~/.aws/cli/alias`: aliases (see Known gaps).
  - `~/.aws/models`: botocore's `Loader.CUSTOMER_DATA_PATH` (`loaders.py` around #L239-L240). Custom service models and endpoint rule sets put there by the node user apply to every profile. `configure add-model` is blocked for agents, so they cannot add any.
- `~/.aws/cli/cache` and `~/.aws/cli/history` are no longer reachable:
  - The assume-role cache needs a `role_arn` profile, which no readable config can name.
  - History needs `cli_history` in a config.
  - The session-id database stays closed by `AWS_CLI_SESSION_ID_DISABLED`.

macOS differs: on Linux each profile's `HOME` is its own `home/` folder. On macOS, `isolates_home()` is false (`pill/crates/proto/src/integrations_exec.rs`, applied in `pill/crates/node/src/integrations.rs`), so `HOME` is the owner's real home.
- **Proxied runs** are confined by Seatbelt, which denies reads of `$HOME`, so they never see `~/.aws`.
- **Unconfined local runs** on a Mac node no longer auto-load the owner's `~/.aws/config`, `~/.aws/credentials`, `~/.boto`, or `/etc/boto.cfg` as configuration because `AWS_CONFIG_FILE`, `AWS_SHARED_CREDENTIALS_FILE`, and `BOTO_CONFIG` are pinned to profile-owned empty folders, and the four `configure` read/export commands remain blocked as defence in depth. Only `~/.aws/cli/alias` and `~/.aws/models` under `HOME` are still loaded on unconfined local Mac runs. An explicit `file://` or `fileb://` paramfile on such a run is the caller's own to name and can still read any file the node user can read (see the post-merge smoke).

## Triggers

Two polls, both on the Read-only list. No webhook, SNS topic or EventBridge rule.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `alarms.state_changed` | `aws cloudwatch describe-alarms --region {param:region} --output json` | 60 s | `AlarmArn`; watches `StateValue` |
| `stacks.status_changed` | `aws cloudformation describe-stacks --region {param:region} --output json` | 60 s | `StackId`; watches `StackStatus` |

- **How it was checked.** Run on 2026-12-27 on the pinned 2.43.7 (Linux x86-64) in a network namespace whose only way out was a `CONNECT` proxy taking port 443 alone, as a trigger's network is, against a local stand-in for the API. No AWS account was used. With nothing to list, both print an empty list, never a missing key.
- **What Pill reads.** `field_allowlist` names every field; the rest goes as the answer is read, before anything is compared, kept or passed on. A stack's `Parameters` (`ResolvedValue` included) and `Outputs` are printed as declared, and can hold secrets: neither is read, nor `StackStatusReason`, which can quote a property's value, nor `Description` or `Tags`. Of an alarm, `AlarmDescription`, its actions and its dimensions are left out.
- **IAM Identity Center.** Each poll is a run of its own, so the role's credentials are made for it as for any run. When the sign-in has ended, the poll fails and says so. Five in a row, about 12 minutes at this pace, stop the trigger, and a stopped routine stays off until someone turns it on again: signing in doesn't. Both descriptions say so.
- **A list compared with the last one.** The first poll takes note; then each item is `added`, `changed` or `removed`. The CLI reads every page. Over 1,000 items the poll fails rather than miss any.
- **What it misses.** Composite alarms are under another key (`CompositeAlarms`) and are not watched. What changes and changes back between two polls is not seen. `describe-stacks` leaves out deleted stacks, so a deletion is a `removed` event.
- `--region` is optional and goes with its flag when it is not set. A profile with no region of its own needs it.

## Agent safety

`safety_notes` name the destructive operations: `s3 rm`/`rb --force`, `s3 sync --delete`, `ec2 terminate-instances`, `rds delete-db-instance`, `dynamodb delete-table`, `lambda delete-function`, `cloudformation delete-stack`, `iam delete-*`, `kms schedule-key-deletion`, Route 53 record deletes, and every `delete-*` / `terminate-*` operation; production changes (`cloudformation deploy`/`update-stack`, `ecs deploy`/`update-service`, `lambda update-function-code`, IAM policy attachments); commands that print secrets (`configure export-credentials`, `iam create-access-key`); and the commands that write the node user's shared `~/.kube` and `~/.docker` files. `capability_tiers` are `read_only`, `standard`, `admin`.

## Known gaps

- AWS publishes no SHA-256 for these bundles: the pinned sums were computed from the PGP-verified zips (see Sandbox verification). A version bump must repeat that check.
- PyInstaller bundle: `aws/dist/aws` (and on macOS `aws-cli/aws`) is not self-contained. Both installers keep the whole unpacked archive in the version's folder and link the program in place (`extract_verified_archive_asset` in `crates/plugin`, `InstallStep::Download` in the node), so its runtime stays beside it.
- macOS: the `.pkg`'s Apple signature was verified when it was pinned (see macOS), not at install time; at install the pinned SHA-256 is what is enforced. A version bump must:
  - download the new `.pkg` twice, independently, and recompute its SHA-256;
  - re-verify its signature on a Mac (`pkgutil --check-signature` and `spctl -a -vv -t install`);
  - verify that the SHA-1 of the Payload's stored bytes (its heap slice) equals the signed TOC archived-checksum;
  - re-read its layout and Mach-O slices as above.
- Only the commercial partition hosts are allowed; China, GovCloud, ISO and EU sovereign partitions are not.
- Closed: the node user's `~/.aws/config`, `~/.aws/credentials`, `~/.boto` and `/etc/boto.cfg`. `AWS_CONFIG_FILE`, `AWS_SHARED_CREDENTIALS_FILE` and `BOTO_CONFIG` are pinned to folders of the profile's own (see Profiles), so `--profile` fails closed. `AWS_CREDENTIAL_FILE` stays unset (see Profiles).
- Closed by commits `15e44ba1e9` and `5ed7a014a3` (2026-12-17): on `pill-node` 0.1.1 pre-release build 18, `fileb://` paramfiles bypassed the proxied path guard (`escapes()`), so a proxied run could read host paths outside macOS Seatbelt's deny list (see the post-merge macOS smoke receipt). `escapes()` now refuses `fileb:/`, host-rooted scheme addresses, and env-expanded paths. It is one shared check (`pill/crates/proto/src/integrations_exec.rs`) run by the Hub before dispatch and again by every node, Linux (Landlock) and macOS (Seatbelt) alike; because the Hub refuses these words before any node is sent the call, an updated Hub covers proxied calls to older nodes too. Local (unproxied) runs are never path-checked on any build.
- Aliases from the node user's `~/.aws/cli/alias` (including `!`-prefixed shell aliases) are expanded by the CLI and are not seen by Pill's blocked-subcommand matching.
- `ecs execute-command` also needs `session-manager-plugin`, which is not installed; it opens no local listener and is left allowed.

## Hardening fixes

| Blocked | Why |
|---|---|
| `emr socks` | Runs `ssh -N -D 8157`, a local SOCKS listener (aws-cli 2.43.7 `awscli/customizations/emr/ssh.py#L91`, `#L139`). |
| `emr ssh`, `emr get`, `emr put` | Run the node's own `ssh` / `scp` (same file). |
| `eks update-kubeconfig` | Writes the member's `~/.kube/config`, outside the profile (same class as `glab auth configure-docker`). |
| `amplifygen3 local` (whole; replaces `amplifygen3 local run`) | Every `local` subcommand drives local Postgres containers, not only `run`. |

- `test_args` (`sts get-caller-identity`) hits none of these.
- Re-verified at commit `3c070a770` (on top of `39ef832b1`) in a clean cloud sandbox: the manifest validated against the Draft 2020-12 schema (python-jsonschema and ajv strict), and every pinned file was re-downloaded (0 SHA-256 mismatches). A second run found that the manifest passes `from_json` + `check(None, true)` and is refused by `check(None, false)`; it refused every blocked entry bare, behind flags, with a flag between its words and upper-case, refused every attack command raised in review, and ran one normal call and `test_args` unblocked.

## Sign-in sheet (2026-12-14)

`access_key_id` moved to `auth.fields` (`AWS_ACCESS_KEY_ID`): it is shown again on a second sign-in. The secret access key and the optional session token stay secrets.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--profile` (global)
- `--p` (global)
- `--pr` (global)
- `--pro` (global)
- `--prof` (global)
- `--profi` (global)
- `--profil` (global)
- `--no-verify-ssl` (global)
- `--no-v` (global)
- `--no-ve` (global)
- `--no-ver` (global)
- `--no-veri` (global)
- `--no-verif` (global)
- `--no-verify` (global)
- `--no-verify-` (global)
- `--no-verify-s` (global)
- `--no-verify-ss` (global)

Verified against the pinned AWS CLI 2.43.7 (`awscli/data/cli.json`): the global options are `--profile` and `--no-verify-ssl`, spelled so. The main parser keeps argparse's `allow_abbrev=True` (`awscli/argparser.py`), and the audit reproduced `--p`, `--prof`, `--no-verify` and `--no-v` acting as the full flags. Every unique abbreviation is blocked: `--p` through `--profil` (no other global starts with `p`) and `--no-v` through `--no-verify-ss` (the other `--no-` globals are `--no-cli-*`, `--no-paginate` and `--no-sign-request`). Checked against `cli.json` and every operation's parameters in the bundled botocore models: none of these exact words is another flag.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **PROMOTED** (`proxy_allowed` set after the live smoke, below). Read against the pinned 2.43.7 source (`aws/aws-cli` tag `2.43.7`, refs below are `awscli/...`).

**Bar 1, egress.** `*.amazonaws.com`, `sts.amazonaws.com`, `*.api.aws` are AWS's own endpoint suffixes (`botocore/data/partitions.json`); no narrower set serves regional endpoints. A caller can name hosts it owns inside them (a bucket's virtual host, an `execute-api` stage, an EC2 public name on port 80), but every request is SigV4-signed (`botocore/auth.py` lines 436-441): the secret access key never leaves the run, only the key ID and a per-request signature bound to the host. The stored session token (`X-Amz-Security-Token`) would go in the clear to such a host, so `--endpoint-url` is now blocked with every argparse abbreviation (below); without it the CLI only resolves AWS's own endpoints. No change to `permissions.network`.

**Bar 2, credential printing.** The stored key, secret and session token sit in the environment and are scrubbed from output in every form; the paths that hand a *portable* credential of the same identity to the caller are blocked:
- `configure` (whole group): bare `aws configure` prompts with the keys masked and writes the credentials file; every subcommand was already blocked one by one (`get`, `list`, `export-credentials`, ...).
- `sts get-session-token` (needs no IAM permission and cannot be denied by policy), `sts get-federation-token`, `sts assume-role`, `sts assume-root`: mint temporary keys a caller can only use outside the run.
- `iam create-access-key`, `iam create-service-specific-credential`, `iam reset-service-specific-credential`: print a new long-term secret.
- Client-side presigners that embed the stored session token and a signature in a reusable token: `s3 presign` (`customizations/s3/subcommands.py` line 1047), `eks get-token` (`customizations/eks/get_token.py` line 70), `rds generate-db-auth-token` (`customizations/rds.py` line 93), `dsql generate-db-connect-auth-token` / `generate-db-connect-admin-auth-token` (`customizations/dsql.py` lines 40, 74), `codecommit credential-helper` (`customizations/codecommit.py` line 196).
- Bearer passwords derived from the identity: `ecr get-login-password` (`customizations/ecr.py` line 31), `ecr-public get-login-password` (`customizations/ecr_public.py` line 31), `ecr get-authorization-token`, `ecr-public get-authorization-token`, `codeartifact get-authorization-token`; temporary database logins `redshift get-cluster-credentials`, `redshift get-cluster-credentials-with-iam`, `redshift-serverless get-credentials`; `lightsail get-relational-database-master-user-password`, `lightsail get-instance-access-details`.
- Residual by design: API operations whose *data* is a secret the identity is allowed to read (`secretsmanager get-secret-value`, `ssm get-parameter --with-decryption`, a Lambda's environment) are governed by the IAM policy of the key the owner pastes (the note beside the link that creates the key asks for a scoped IAM user). They are not this integration's credential.
- `--debug` (with `--d`, `--de`, `--deb`, `--debu`) is blocked: the debug log prints presigned URLs that cross-region `ec2 copy-snapshot` and the RDS/Neptune/DocumentDB copy and create-replica calls build (`botocore/handlers.py` lines 433-500, logged at `botocore/endpoint.py` lines 110-115), with the session token percent-encoded, a form the exact-match scrubber misses.

**Bar 3, local escapes.** New blocks:
- `fileb://` reads any file (`paramfile.py` lines 80-87, 104-105; `os.path.expandvars(os.path.expanduser(...))`), and Landlock lets a run read `/proc/self` (`crates/node/src/integration_egress.rs` line 1267). The path check refuses `file:/` but not `fileb:`, so `--plaintext fileb:///proc/self/environ` would send the run's environment, secret key included, into a KMS/SQS/Lambda call. `blocked_arg_prefixes` `fileb:///`, `fileb://~`, `fileb://$`.
- `$VAR` expansion in path arguments: `argprocess.py` lines 236-237 (streaming blob inputs), `paramfile.py` line 87 (`file://` and `fileb://` values), `customizations/arguments.py` line 27, `customizations/ec2/decryptpassword.py` lines 90-91 (`ec2 get-password-data --priv-launch-key`) and `customizations/ecs/deploy.py` line 178 (`ecs deploy` files). A word naming `$AWS_CONFIG_FILE` or `$HOME/…` there reads or writes the profile's own config, and a `[plugins] cli_legacy_plugin_path` entry in it is imported as Python by every later run (`plugin.py` lines 26, 55, 81), unconfined local runs included. (A positional streaming outfile, `s3api get-object … '$AWS_CONFIG_FILE'`, is not itself expanded: `customizations/streamingoutputarg.py` lines 105-114; the `$` block refuses it all the same.) `blocked_arg_prefixes` `$` (a caller's word, or a value after `=` or `@`); it also refuses a literal `$LATEST` or `$default` value, which a call leaves out (the default qualifier) or writes another way.
- `amplifygen3` (whole; the API itself stays as `amplifygen3-api`, `handlers_registry.py` lines 991-997): a framework/deploy tool that runs npm, git, Postgres containers and `psql` (`customizations/amplifygen3/framework.py` line 1108, `backend/_db.py` line 423).
- `cli-dev` (`customizations/devcommands.py` line 26): internal developer commands (wizard runner).
- `ecs execute-command` (`customizations/ecs/executecommand.py` line 16), `ec2-instance-connect ssh` (`customizations/ec2instanceconnect/ssh.py` line 440), `lightsail push-container-image` (`customizations/lightsail/push_container_image.py` line 60): spawn `session-manager-plugin`, `ssh` and `docker`; refused at exec anyway, blocked so nothing runs before the spawn.
- `--endpoint-url` with `--e`, `--en`, `--end`, `--endp`, `--endpo`, `--endpoi`, `--endpoin`, `--endpoint`, `--endpoint-`, `--endpoint-u`, `--endpoint-ur`: `MainArgParser` parses the whole argv with argparse's default `allow_abbrev` (`argparser.py` line 163 on), and `endpoint-url` is the only global option starting with `e` (`data/cli.json`). Because the main parser takes any such prefix before an operation sees it, no operation can own one of these words; the two that clashed are renamed by the CLI (`customizations/argrename.py` lines 35, 75: `--notification-endpoint`).
- `block_dotted_flags: true`: no AWS option name holds a `.`; shorthand values (`Key=a.b`) are values, not flags.
- Unchanged and still holding: `--profile` / `--no-verify-ssl` with abbreviations, the sign-in and tunnel blocks above, `AWS_IGNORE_CONFIGURED_ENDPOINT_URLS`, the pinned `AWS_CONFIG_FILE` / `AWS_SHARED_CREDENTIALS_FILE` / `BOTO_CONFIG` (now also out of a caller's reach: `$` and `~` are refused). Aliases (`~/.aws/cli/alias`) are read from `HOME`, which a call cannot write.

**Bar 4, smoke.** `aws sts get-caller-identity --region us-east-1 --output json` with a dummy key ID and secret: expect `InvalidClientTokenId` (HTTP 403) from `sts.us-east-1.amazonaws.com`.

**Bar 5, new blocks for regression tests.**
- `blocked_subcommands`: `configure`; `amplifygen3`; `cli-dev`; `ecs execute-command`; `ec2-instance-connect ssh`; `lightsail push-container-image`; `sts get-session-token`; `sts get-federation-token`; `sts assume-role`; `sts assume-root`; `iam create-access-key`; `iam create-service-specific-credential`; `iam reset-service-specific-credential`; `s3 presign`; `eks get-token`; `rds generate-db-auth-token`; `dsql generate-db-connect-auth-token`; `dsql generate-db-connect-admin-auth-token`; `ecr get-login-password`; `ecr get-authorization-token`; `ecr-public get-login-password`; `ecr-public get-authorization-token`; `codeartifact get-authorization-token`; `codecommit credential-helper`; `redshift get-cluster-credentials`; `redshift get-cluster-credentials-with-iam`; `redshift-serverless get-credentials`; `lightsail get-relational-database-master-user-password`; `lightsail get-instance-access-details`.
- `blocked_flags` (global): `--endpoint-url`, `--e`, `--en`, `--end`, `--endp`, `--endpo`, `--endpoi`, `--endpoin`, `--endpoint`, `--endpoint-`, `--endpoint-u`, `--endpoint-ur`.
- `blocked_arg_prefixes`: `$`, `fileb:///`, `fileb://~`, `fileb://$`.
- `block_dotted_flags`: `true`.
- Must still pass: `test_args`; `s3 ls --region us-east-1`; `sns subscribe --notification-endpoint x@example.com ...`; `sts assume-role-with-web-identity ...` (unsigned, not blocked); on the owner's own machine `lambda invoke --function-name f --payload fileb://p.json out.json` (a call from elsewhere is refused any `fileb:` address by the shared path check since commit `15e44ba1e9`, as it is `file:`).
- Must be refused: `kms encrypt --key-id k --plaintext fileb:///proc/self/environ`; `--plaintext=fileb://$HOME/x`; `s3api get-object --bucket b --key k '$AWS_CONFIG_FILE'`; `s3 ls --endpoint https://x.execute-api.us-east-1.amazonaws.com`; `--endp=https://x s3 ls`; `configure`; `sts get-session-token`; `s3 presign s3://b/k`; `amplifygen3 deploy`.

### Live Linux proxy smoke

The node's `smoke_proxied_saas_clis_through_the_real_proxy` installed the pinned release as pill installs it and ran `sts get-caller-identity --region us-east-1 --output json` as a call from elsewhere in a clean cloud sandbox (Linux 7.0, `Net::UserNetns`: a user and network namespace of the run's own, seccomp, Landlock and the exec allowlist), with a dummy credential, through the run's real proxy. Result: exit 254, `InvalidClientTokenId` from STS (its SigV4 request reached `sts.amazonaws.com` through the proxy). Verdict: promoted: `"proxy_allowed": true`.

### Further hardening

One rule for credentials: a call from elsewhere never obtains a portable credential through a command named for it; a raw API call to an operation that returns one (`aws iam create-access-key` is blocked, so is its CLI wrapper) stays bounded by the IAM policy of the key the owner pasted. New blocks:
- `deploy register` creates an IAM user and an access key and prints `SecretAccessKey:` (`customizations/codedeploy/register.py` lines 93-97, 130-137), past the `iam create-access-key` block.
- `lightsail create-key-pair`, `lightsail download-default-key-pair` (private SSH keys), `lightsail create-bucket-access-key` (an access key's secret), `iam create-login-profile` (a console password), `iam create-virtual-mfa-device` (the MFA seed).
- `signin` (`create-bearer-token`, `create-oauth2-token-with-iam`: bearer tokens, served from `*.oauth.signin.aws`, outside the egress list anyway), `history` (would print recorded request headers if recording were on), `agent-registry sign-out` (revokes the owner's cached sign-ins).
- Flags: `--debug` and its abbreviations (above); `--ca-bundle` with `--ca`, `--ca-`, `--ca-b`, `--ca-bu`, `--ca-bun`, `--ca-bund`, `--ca-bundl` (a caller's CA file would let a host of its own inside `*.amazonaws.com` read the session token; argparse takes any unique prefix, and `ca-bundle` is the only global option starting `--ca`); `--authorizer` under `agent-registry list-skills` (binds `127.0.0.1:8484`).
- Still run: `ec2 run-instances … --dry-run`, `s3 sync … --delete`, `agent-registry list-skills` without `--authorizer` (exact names, never a prefix match).

## Agent-managed nodes (2026-12-18)

Package `0.4.0` adds `agent_hints.agent_managed_node`: how an agent makes a server with the project's `hub_ssh_public_key` (from `agent_node_list`) and cloud-init (`--user-data`), behind a firewall that allows SSH from the hub alone, attaches it with `agent_node_attach` (`ssh_tunnel` or `outbound_join`; the owner is asked first unless the profile allows agent-managed nodes), hands it to a dedicated session and removes it at teardown. `integration_id` is the catalog id `aws`, the one the connection row keeps. It is guidance told to agents and grants nothing: the install, sums, blocked subcommands and flags above are unchanged.

- **Flow.** `--region` on every call, never `--profile` (blocked). `describe-instance-types --instance-types <candidates>` (the whole list of about 1,000 types is past the run's 64 KB output cap), `describe-images --owners 099720112477 --filters` (Canonical's Ubuntu 24.04), the default VPC and a default subnet (`describe-vpcs --filters Name=is-default,Values=true`, `describe-subnets --filters Name=vpc-id,Values=<vpc-id> Name=default-for-az,Values=true`), the project key pair reused when `describe-key-pairs --filters Name=key-name,Values=pill-<project> --include-public-key` shows `hub_ssh_public_key`, else `import-key-pair --key-name --public-key-material <base64>` (AWS CLI v2 reads a blob argument as base64; EC2 imports ed25519 keys for Linux). A security group of the instance's own (`create-security-group`, `authorize-security-group-ingress --protocol tcp --port 22 --cidr <hub>/32`) before `run-instances --image-id --instance-type --key-name --security-group-ids --subnet-id --associate-public-ip-address --user-data '<cloud-init text>' --tag-specifications` (the cloud-init text itself: `integration_exec` takes words only, so no file the agent writes is where a run reads, and a proxied run refuses any `file:/` word but exactly `file:///dev/stdin`, its own piped input (below); botocore base64-encodes `RunInstances` `UserData`), then `wait instance-running` and `describe-instances` for `PublicIpAddress`. Attach: `integration_id aws`, `ssh.user ubuntu` (Ubuntu AMIs refuse root), no key.
- **Teardown.** `terminate-instances`, `wait instance-terminated`, `delete-security-group`; the project key pair is kept. `ec2 create-key-pair` (the account would make a private key the agent then holds) is named as never.
- **Blocks held.** `--profile` and its abbreviations, `fileb:///` / `fileb://~` / `$` argument prefixes and the proxied path guard (no word of the hint names a file), `ec2-instance-connect ssh|open-tunnel`, `ssm start-session`, `lightsail create-key-pair` stay refused; none is used. `block_dotted_flags`: no dotted flag is used.
- **Checked against the pinned `2.43.7`** (a clean cloud sandbox): every command and flag above run with dummy credentials parses (no unknown option or parameter), and a bogus flag is caught as a control. Regression test: `crates/plugin/tests/agent_managed_nodes.rs`, `the_wave_2_hints_run_past_their_own_blocks` (each command passes the manifest's blocked subcommands, flags, dotted flags and argument prefixes, and every flag it uses is one the hint says).

### Re-checked after the hint's fixes (2026-12-18)

The commands the hint changed after its first check (the user data passed as its text, `describe-instance-types` narrowed with `--instance-types`, the default VPC and subnet lookups) were run again against the pinned `2.43.7` the same way, with dummy credentials: each parses (no unknown option or parameter). Package version unchanged: the manifest is as above.

## Resource keys that start with `/` (2026-12-22)

A call from elsewhere is held to its own folder, and any word starting with `/` reads as a host path, so `aws ssm get-parameters --names /app/dev/a /app/dev/b --region ap-south-1` was refused. Parameter Store names, log group names, IAM paths and secret names are hierarchical keys on AWS's side, never files the CLI opens: argparse hands each value to botocore as a plain string, and the CLI reads a file from disk only where a `file://` or `fileb://` stands: a whole value (`paramfile.py`), or the value a shorthand `key@=` loads in the middle of one (`Key=Name,Values@=file://notes.txt`, "Loading a file as a shorthand syntax value"). `runtime.non_path_flags` now names those flags, each scoped to the one operation that takes it, with `allow_leading_slash` (a single leading `/` on the value itself) and, for list parameters, `multiple` (every next word up to one starting with `-`, as argparse's `nargs='+'` reads them).

- **SSM Parameter Store.** `--name` on `get-parameter`, `get-parameter-history`, `put-parameter`, `delete-parameter`, `label-parameter-version`, `unlabel-parameter-version`; `--names` (several) on `get-parameters`, `delete-parameters`; `--path` on `get-parameters-by-path`; `--resource-id` on `add-tags-to-resource`, `list-tags-for-resource`, `remove-tags-from-resource` (a parameter's name for `--resource-type Parameter`). `describe-parameters --parameter-filters` takes several shorthand values (`Key=Name,Option=BeginsWith,Values=/app/`) and no leading `/`. `put-parameter --value` is not named: it stays held to the full check.
- **CloudWatch Logs.** `--log-group-name` on `describe-log-streams`, `get-log-events`, `filter-log-events`, `create-log-group`, `delete-log-group`, `put-retention-policy`, `delete-retention-policy`, `describe-metric-filters`, `describe-subscription-filters`, `start-query`; `--log-group-names` (several) on `start-query`; `--log-group-name-prefix` and `--log-group-name-pattern` on `describe-log-groups` (`/aws/lambda/`).
- **IAM.** `--path-prefix` on `list-roles`, `list-users`, `list-groups`, `list-policies`, `list-instance-profiles`; `--path` on `create-role`, `create-user`, `create-group`, `create-policy`, `create-instance-profile` (`/`, `/service-role/`).
- **Secrets Manager.** `--secret-id` on `get-secret-value`, `describe-secret`, `list-secret-version-ids` (`/app/dev/db`). Reading a secret's value stays governed by the IAM policy of the key the owner pastes, as above.

What still holds for these values: a `file:/` or `fileb:/` anywhere in one, any case, under every exempted flag, the list-only `--parameter-filters` included (`file:///etc/passwd`, `/a,file:///etc/passwd`, `Key=Name,Values@=file://notes.txt`, `Key@=fileb://x`), a `..` component (`/app/../etc/passwd`, `/..`), `//` or `/\` at the start, leading whitespace before the `/`, a `/` after any `@` (`/a@/etc/passwd`), a `~` after a `/`, a variable that expands into a path anywhere (`/a/$HOME`; the `$` argument prefix block also refuses any word starting with `$`; an IAM path holding a `~`, `$` or `%`, which IAM allows but no AWS-generated path uses, is refused too, as the stricter reading), a rooted drive and a scheme's address on the host. Each exemption holds only when the call starts with exactly those operation words, no global flag before them (`--region x ssm get-parameters ...` is held to the full check); every other operation's `/` words are still refused (`s3 cp /etc/passwd s3://b/k`); an attached `--names=/a` takes that one value; and the first word starting with `-` (`--region`, `--cli-input-json`, `--`) ends a list, after which every word is read as before, all of them past a `--`. An older hub or node reads none of this and refuses such a call as before.

**Checked against the pinned `2.43.7`** (a clean cloud sandbox, dummy credentials, an endpoint that refuses the connection, `--debug`): each of the 39 operation and flag pairs above parses, and its value lands on that exact API member (`Name`, `Names`, `logGroupNamePrefix`, `PathPrefix`, `SecretId`, ...), never on a longer flag it abbreviates. A bogus flag is caught as a control, and `get-parameters --name` (a flag that operation lacks) is shown not to land as `Name`. The 40th rule, `ssm send-command --parameters`, came later and was checked apart, as were the 19 payload flags after it (both below). Package version unchanged: only the run-time check reads these rules; the install is as above.

Regression tests: `crates/proto/src/integrations_exec.rs` (`aws_resource_keys_pass_scoped_and_nothing_else_does`), `crates/plugin/src/integration.rs` (`aws_names_its_resource_key_flags_under_their_operations_alone`), `crates/hub/tests/integrations_proxy.rs` (the plan carries the rules, the hub refuses before any machine is asked), `crates/node/src/integrations.rs` (the node refuses again).

## A remote machine's script, and a request piped in (2026-12-29)

Two kinds of call from elsewhere were refused though they name no file of the machine that keeps the sign-in.

- **`ssm send-command --parameters`.** Its value goes to Systems Manager for a remote machine to run (`AWS-RunShellScript`'s `commands` and `workingDirectory`), so the paths in it are that machine's, and one after an `=` (`{"commands":["DIR=/opt/kafka; ls"]}`, `workingDirectory=/opt/kafka`) read as a host path. `runtime.non_path_flags` now names `--parameters` under `["ssm", "send-command"]` alone, the 40th scoped rule: one value, no leading `/`, not a list. Still refused in it: a leading `/`, a `..` component, a `/` after any `@`, a leading `$` (the argument prefix block), and a `file:/` or `fileb:/` anywhere in any case, the shorthand `commands@=file://notes.txt` included. That last check now holds for every `non_path_flags` value, not only for a list's or one that may start with `/`.
- **`file:///dev/stdin`.** The CLI has no `-` for its paramfile arguments: an operation's own flag reads what is piped to it by this address (`ssm send-command --parameters file:///dev/stdin`, `cloudformation validate-template --template-body file:///dev/stdin`). `--cli-input-json` and `--cli-input-yaml` do not: the CLI loads their value twice (`_unpack_arg` in `clidriver.py`, then `customizations/cliinput.py`), and a pipe is empty the second time, so the call fails before anything is sent. In a call from elsewhere those two take their text inline alone, as `agent_hints.safety_notes` tells agents; the path check reads words, not flags, and still lets the address by behind them. In a call from elsewhere exactly that word, or a long flag's `=` value of exactly it, now passes, and opens the call's own `stdin` (512 KiB at most), or nothing where it gave none. So a CloudFormation template or a script holding `$NAME`, `../` or `@/path` goes in `stdin`, where no word check reads it. Every other spelling is refused as before: `fileb:///dev/stdin`, `/dev/stdin`, another case, a blank or a tab in it, anything after it, `/dev/fd/0`, `/proc/self/fd/0`, `Key@=file:///dev/stdin`. So is the word itself at Read-only (where a call is given no `stdin`, and `logs` blocks `--cli-input-json` besides), on a Windows host, and in a routine's gate or trigger.

**Checked against the pinned `2.43.7`** (2026-12-29, a clean Linux cloud sandbox, dummy credentials, a loopback endpoint that records each request; not under Landlock, and not on macOS):

- `send-command --parameters` given as JSON, as shorthand with lists (`commands=["ls /opt/kafka"],workingDirectory=["/opt/kafka"]`) and as plain shorthand (`commands=ls,workingDirectory=/opt/kafka`) lands on `Parameters` with its paths unchanged.
- `--parameters` and `--template-body`, each with `file:///dev/stdin` as the next word and after an `=`, send exactly what was piped.
- `--cli-input-json file:///dev/stdin` on a pipe exits 252 with `Invalid JSON received` (`ssm get-parameter`, `ssm send-command`, `sts get-access-key-info`), and `--cli-input-yaml` with `expecting map, received <class 'NoneType'>`; neither sends a request. Inline text works. A FIFO filled anew at each open works too, and counts two opens.
- `commands@=file://notes.txt` does load the file, which is why it is refused; `commands@=file:notes.txt` is sent as plain text.

Regression tests: `crates/proto/src/integrations_exec.rs` (`aws_send_command_parameters_name_the_remote_machines_paths_and_never_this_ones`, `a_runs_own_standard_input_is_named_by_one_exact_word_alone`), `crates/hub/src/integrations/tests/planning.rs` and `crates/hub/tests/integrations/integrations_proxy.rs` (the hub, before any machine is asked), `crates/plugin/tests/aws_integration.rs` (what agents are told), `crates/node/src/integrations.rs` (the node again, and a program held in the OS's sandbox that opens `/dev/stdin` and reads exactly what was piped).

## JSON and template payloads (2027-01-02)

`aws ecs run-task --overrides '{"containerOverrides":[{"name":"app","command":["sh","-c","OUT=/dev/null"]}]}'` was refused in a call from elsewhere: a flag no rule names has its value read after every `=`, so the container's own `/dev/null` looked like a path of the machine that keeps the sign-in. The same held for a policy or a template with an `=/` in it. `runtime.non_path_flags` now names 19 more flags, 59 scoped rules in all, each under the one operation that takes it. Their values are sent to AWS as they are given; the CLI opens a file for one only at a `file://` or `fileb://` address, which stays refused.

- **ECS.** `--overrides` on `run-task` and `start-task`; `--container-definitions` and `--volumes` on `register-task-definition`.
- **Batch.** `--container-overrides` on `submit-job`; `--container-properties` on `register-job-definition`.
- **Systems Manager documents.** `--content` on `create-document` and `update-document`.
- **IAM.** `--policy-document` on `create-policy`, `create-policy-version`, `put-role-policy`, `put-user-policy`, `put-group-policy` and `update-assume-role-policy`; `--assume-role-policy-document` on `create-role`.
- **CloudFormation.** `--template-body` on `validate-template`, `create-stack`, `update-stack` and `create-change-set`.

What still holds: each rule takes one value, with no leading `/` and no list. Refused in it are a leading `/`, a `..` component, a `/` after any `@`, `~/`, a variable that expands into a path (`$HOME/x`), and a `file:/` or `fileb:/` anywhere in any case, the shorthand `containerOverrides@=file://notes.txt` included. A call with a global flag before the operation, a shortened flag (`--override`, which the CLI itself accepts), a second value and any word after `--` are held to the full check. So is a value given as its own word that starts with `-`, such as a YAML `--template-body` that opens with `---`: give it as `--template-body=...`, or in `stdin`. A payload that needs one of these goes in `stdin`, with `file:///dev/stdin` as the flag's value. `--cli-input-json`, `--cli-input-yaml`, `s3 cp`, `s3api put-object` and `lambda invoke` have no rule. `runtime.allow_input_files` stays off: the refusal of `input_files` now names `file:///dev/stdin` beside `-`, only where the path check lets that address by.

**Checked against the pinned `2.43.7`** (2027-01-02, a clean Linux x86-64 cloud sandbox, the zip's SHA-256 matching the manifest, dummy credentials; not under Landlock, and not on macOS):

- Against a loopback port that refuses the connection, with `--debug`: each of the 19 pairs parses, and the CLI builds the request for that operation with the expected member in it before the connection fails.
- Against a loopback endpoint that records each request: each pair, its value as the next word and after an `=`, lands on exactly that member (`overrides`, `containerDefinitions`, `volumes`, `containerOverrides`, `containerProperties`, `Content`, `PolicyDocument`, `AssumeRolePolicyDocument`, `TemplateBody`) with its `=/` paths unchanged, never on a longer flag it abbreviates.
- Each of the 19, `ecs run-task --overrides file:///dev/stdin` included, sends what was piped, as the next word and after an `=`: byte for byte where the member is text, and as the same JSON where it is a structure.
- As a control, `--bogus-flag` in the flag's place exits 252 on every operation and sends nothing.
- `containerOverrides@=file://notes.txt` does load the file, which is why it is refused; a `file://notes.txt` inside inline JSON is sent as plain text, and is refused all the same.

Package version unchanged: only the run-time check reads these rules; the install is as above.

Regression tests: `crates/proto/src/integrations_exec.rs` (`aws_inline_json_payloads_name_their_own_paths_and_never_this_machines`, `a_runs_own_standard_input_is_named_by_one_exact_word_alone`), `crates/plugin/src/integration.rs` (`aws_names_its_resource_key_flags_under_their_operations_alone`), `crates/plugin/tests/aws_integration.rs` (what agents are told), `crates/hub/src/integrations/tests/planning.rs` (`a_refusal_of_input_files_offers_stdin_only_where_the_run_takes_it`).

## Read-only (2026-12-23)

Before this, a profile kept at Read-only ran anything not blocked: with no `runtime.tier_subcommands.read_only`, Pill relied on the sign-in itself being read-only, and an IAM Identity Center sign-in is the member's, under whatever permission set they typed (an access key likewise, under its user's policies). A Read-only grant on a Standard or Admin profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand.

229 commands:

- `sts`: `get-caller-identity`, `get-access-key-info`
- `s3`: `ls`
- `s3api`: `list-buckets`, `list-objects`, `list-objects-v2`, `list-object-versions`, `list-multipart-uploads`, `head-bucket`, `head-object`, `get-bucket-acl`, `get-bucket-cors`, `get-bucket-encryption`, `get-bucket-lifecycle-configuration`, `get-bucket-location`, `get-bucket-logging`, `get-bucket-notification-configuration`, `get-bucket-ownership-controls`, `get-bucket-policy`, `get-bucket-policy-status`, `get-bucket-replication`, `get-bucket-tagging`, `get-bucket-versioning`, `get-bucket-website`, `get-public-access-block`, `get-object-attributes`, `get-object-tagging`
- `ec2`: `describe-instances`, `describe-instance-status`, `describe-instance-types`, `describe-instance-type-offerings`, `describe-images`, `describe-volumes`, `describe-volume-status`, `describe-snapshots`, `describe-vpcs`, `describe-subnets`, `describe-security-groups`, `describe-security-group-rules`, `describe-route-tables`, `describe-internet-gateways`, `describe-nat-gateways`, `describe-network-acls`, `describe-network-interfaces`, `describe-addresses`, `describe-key-pairs`, `describe-regions`, `describe-availability-zones`, `describe-tags`, `describe-launch-templates`, `describe-vpc-endpoints`, `describe-vpc-peering-connections`, `describe-transit-gateways`, `describe-flow-logs`, `describe-reserved-instances`, `describe-spot-price-history`, `describe-account-attributes`
- `autoscaling`: `describe-auto-scaling-groups`, `describe-auto-scaling-instances`, `describe-scaling-activities`, `describe-policies`
- `elbv2`: `describe-load-balancers`, `describe-target-groups`, `describe-target-health`, `describe-listeners`, `describe-tags`
- `elb`: `describe-load-balancers`, `describe-instance-health`
- `ecs`: `list-clusters`, `describe-clusters`, `list-services`, `list-tasks`, `list-task-definitions`, `list-container-instances`, `describe-container-instances`
- `eks`: `list-clusters`, `describe-cluster`, `list-nodegroups`, `describe-nodegroup`, `list-addons`, `describe-addon`, `list-fargate-profiles`
- `ecr`: `describe-repositories`, `describe-images`, `list-images`, `describe-image-scan-findings`, `get-repository-policy`, `get-lifecycle-policy`
- `lambda`: `list-aliases`, `list-event-source-mappings`, `list-layers`, `get-policy`, `get-account-settings`, `get-function-concurrency`, `get-function-url-config`, `list-tags`
- `apigateway`: `get-rest-apis`, `get-domain-names`
- `apigatewayv2`: `get-apis`, `get-routes`, `get-domain-names`
- `cloudformation`: `list-stacks`, `describe-stacks`, `describe-stack-resources`, `list-stack-resources`, `get-template-summary`, `list-exports`, `list-stack-sets`
- `cloudwatch`: `list-metrics`, `get-metric-data`, `get-metric-statistics`, `describe-alarms`, `describe-alarm-history`, `list-dashboards`, `get-dashboard`
- `logs`: `describe-log-groups`, `describe-log-streams`, `filter-log-events`, `get-log-events`, `tail`
- `cloudtrail`: `describe-trails`, `get-trail-status`
- `iam`: `get-user`, `get-role`, `get-group`, `get-policy`, `get-policy-version`, `get-role-policy`, `get-user-policy`, `get-group-policy`, `get-account-summary`, `get-account-password-policy`, `list-users`, `list-roles`, `list-groups`, `list-groups-for-user`, `list-policies`, `list-attached-role-policies`, `list-attached-user-policies`, `list-attached-group-policies`, `list-role-policies`, `list-user-policies`, `list-group-policies`, `list-policy-versions`, `list-instance-profiles`, `list-access-keys`, `list-mfa-devices`, `list-account-aliases`, `list-entities-for-policy`, `get-access-key-last-used`
- `organizations`: `describe-organization`, `list-accounts`, `list-roots`, `list-organizational-units-for-parent`, `list-accounts-for-parent`
- `rds`: `describe-db-instances`, `describe-db-clusters`, `describe-db-snapshots`, `describe-db-cluster-snapshots`, `describe-db-subnet-groups`, `describe-db-parameter-groups`, `describe-db-engine-versions`, `describe-events`
- `dynamodb`: `list-tables`, `describe-table`, `describe-continuous-backups`, `describe-time-to-live`, `list-backups`, `list-global-tables`
- `elasticache`: `describe-cache-clusters`, `describe-replication-groups`
- `opensearch`: `list-domain-names`, `describe-domain`
- `redshift`: `describe-clusters`
- `route53`: `list-hosted-zones`, `list-hosted-zones-by-name`, `get-hosted-zone`, `list-resource-record-sets`, `list-health-checks`, `get-health-check-status`
- `route53domains`: `list-domains`, `get-domain-detail`
- `acm`: `list-certificates`, `describe-certificate`
- `sns`: `list-topics`, `get-topic-attributes`
- `sqs`: `list-queues`, `get-queue-url`, `get-queue-attributes`
- `events`: `list-rules`, `describe-rule`, `list-event-buses`
- `scheduler`: `list-schedules`
- `stepfunctions`: `list-state-machines`, `list-executions`
- `kinesis`: `list-streams`, `describe-stream-summary`
- `secretsmanager`: `list-secrets`, `describe-secret`
- `ssm`: `describe-parameters`, `describe-instance-information`
- `kms`: `list-keys`, `list-aliases`, `describe-key`, `get-key-policy`, `get-key-rotation-status`
- `efs`: `describe-file-systems`, `describe-mount-targets`
- `backup`: `list-backup-vaults`, `list-backup-plans`, `list-backup-jobs`
- `wafv2`: `list-web-acls`
- `resourcegroupstaggingapi`: `get-resources`, `get-tag-keys`, `get-tag-values`
- `service-quotas`: `list-services`, `list-service-quotas`, `get-service-quota`
- `health`: `describe-events`
- `codepipeline`: `list-pipelines`, `get-pipeline-state`, `list-pipeline-executions`
- `codebuild`: `list-projects`, `list-builds`, `list-builds-for-project`
- `deploy`: `list-applications`, `list-deployments`
- `lightsail`: `get-instances`, `get-regions`

Each operation was looked up in the service models AWS CLI 2.43.7 ships (the pinned Linux archive, SHA-256 checked); `s3 ls` and `logs tail` are the CLI's own commands. None streams its answer to a file. AWS has thousands of other reads: one not listed needs a Standard grant.

Left to Standard on purpose, because they print a credential or an app's configuration:

- `secretsmanager get-secret-value`, `ssm get-parameter*`, `s3api get-object`, `s3 cp`, `kms decrypt`.
- `lambda list-functions`, `lambda list-versions-by-function`, `lambda get-function`, `lambda get-function-configuration`, `ecs describe-task-definition`: environment variables. `ecs describe-tasks`: the ones a task was started with (`overrides.containerOverrides[].environment`).
- `ecs describe-services`: three fields its author fills in. The Service Connect log driver's `options` (`logConfiguration.options`; Splunk's driver takes its `splunk-token` there or, kept secret, in `secretOptions`), the header value that marks test traffic (`testTrafficRules.header.value.exact`, the kind of value `elbv2 describe-rules` is left out for), and `lifecycleHooks[].hookDetails`, the parameters passed to a deployment hook and the only free-form JSON document in any answer read here. `ecs list-services` stays listed.
- `apigateway get-stages`, `apigatewayv2 get-stages`: stage variables. `apigateway get-resources`: with `--embed methods`, header values sent to the backend.
- `ec2 describe-instance-attribute`, `ec2 describe-launch-template-versions`: user data. `cloudformation describe-stack-events`: the properties each resource was made with (`ResourceProperties`), user data among them; `describe-stack-resources` and `list-stack-resources` stay listed and give each resource's status and reason without them.
- `cloudfront list-distributions`: origin headers, often a shared secret. `elbv2 describe-rules`: the header values a rule matches, the other end of the same secret. `sns list-subscriptions*`, `events list-targets-by-rule`: endpoint addresses that can carry a token.
- `cloudtrail lookup-events`: `CloudTrailEvent` is the recorded call, its request parameters among them. Each service decides what to hide: ECS records `RunTask` environment values as `HIDDEN_DUE_TO_SECURITY_REASONS`, but Batch records `SubmitJob`'s `containerOverrides.environment` names and values in the clear (a logged event in https://github.com/aws-samples/siem-on-amazon-opensearch-service/issues/430; no AWS page says otherwise).
- `ce get-*`: Cost Explorer bills each request.

**Output sweep.** Every string, map, blob and free-form document in the answer of every listed command was read in the 2.43.7 service models, whatever its name. What stays listed prints no user data and no environment variables. These print text as its author wrote it, so a secret typed there shows:

- `cloudformation describe-stacks` and `list-exports`: `NoEcho` parameters are masked, but any other parameter, the Parameter Store value one resolves to (`ResolvedValue`), and an output, exported or not, are printed as declared.
- `cloudformation get-template-summary`: the template's `Metadata` section and each parameter's default value, as written.
- `eks describe-addon`: `configurationValues`, the add-on's settings.
- `elbv2 describe-listeners`: a fixed response's body and the query parameters added to a sign-in redirect, both of which visitors see. The model has an OIDC `ClientSecret`, but the API does not return it (Terraform's AWS provider, `internal/service/elbv2/listener.go`: "The LB API currently provides no way to read the ClientSecret").
- `s3api head-object`: the object's own `Metadata`. `cloudwatch get-dashboard`: the dashboard's body. `rds describe-db-engine-versions`: a custom engine version's manifest. `opensearch describe-domain`: the advanced settings (`AdvancedOptions`, any name and value), the SAML provider's metadata XML (`AdvancedSecurityOptions.SAMLOptions.Idp.MetadataContent`) and settings being changed (`ModifyingProperties`).
- `route53 list-health-checks` and `elbv2 describe-target-groups`: the path checked, and for Route 53 the text searched for. `route53 list-resource-record-sets`: record values, private zones included.
- Resource, key and IAM policies, tags and descriptions, wherever a command prints them: a policy's condition values too.
- `logs filter-log-events`, `get-log-events` and `tail`: whatever the application logged.

The other maps are not text of that kind: `sns get-topic-attributes` and `sqs get-queue-attributes` (`Attributes`: the service's own named settings, policies among them), `backup list-backup-jobs` and `list-backup-plans` (`BackupOptions`: `WindowsVSS` on or off and, for S3 on `list-backup-plans`, `BackupACLs` and `BackupObjectTags` on or off), `cloudwatch describe-alarm-history` (`AlarmContributorAttributes`: what identifies the series behind an alarm, so the values a query groups by), `eks describe-nodegroup` (Kubernetes `labels`), `lambda list-event-source-mappings` (`Endpoints`: broker addresses), `apigatewayv2 get-routes` (model names, and which parameters are required), and maps of counts, statistics, weights, dates, version stages, metric dimensions, service endpoints and log group names.

Fields that look like credentials and are not: `rds` and `redshift` print a pending `MasterUserPassword` as `****` (the CLI's own examples). `eks describe-cluster` has a `connectorConfig.activationCode` in its model, but both of AWS's sample answers for a registered cluster hold the activation's ID and expiry without the code: a `FAILED` one (https://docs.aws.amazon.com/eks/latest/userguide/troubleshooting-connector.html) and an `ACTIVE` one (https://aws.amazon.com/blogs/aws/amazon-eks-anywhere-now-generally-available-to-create-and-manage-kubernetes-clusters-on-premises/). A `PENDING` registration, whose code still works, was not seen live. `codepipeline get-pipeline-state` prints an approval's `token`, which names the open request; answering it is `put-approval-result`, not listed, under the caller's own sign-in. `secretsmanager` prints a partner's rotation settings (`ExternalSecretRotationMetadata`), never the secret's value.

**Flags.** On `logs`, `--unmask` is blocked at Read-only (`runtime.blocked_flags`, `tier: read_only`): it shows what a log group's data protection policy masks, credentials among them. `--cli-input-json` and `--cli-input-yaml` are blocked there too, as either can carry `"unmask": true`. Each is listed with every shorter spelling argparse takes for it: `--u` onward, `--cli-input-j` and `--cli-input-y` onward (`--cli-input-` is ambiguous). Run on 2.43.7 with dummy keys and an endpoint that refuses the connection, those spellings put `unmask: true` in the request. `logs tail` has no such option. The two input flags are blocked on every `logs` command on purpose, though only `filter-log-events` and `get-log-events` take `unmask`: the wider rule costs nothing a named flag cannot do.

On `logs filter-log-events`, `--starting-token` is blocked at Read-only as well, `--starti` onward (`--start` is ambiguous). The CLI decodes that token to a JSON object and copies its keys into the request (`botocore/paginate.py`, `_inject_token_into_kwargs`), so a made-up one carries `"unmask": true`; sent to a local endpoint, it did. `get-log-events` has no such flag. The cost: a listing cut short by `--max-items` is not resumed with its token. `--no-paginate` with `--next-token`, which is sent as plain text, or a time range still works.

Personal details stay listed:

- `organizations describe-organization`, `list-accounts` and `list-accounts-for-parent`: each account's email address.
- `s3api get-bucket-acl` (`Grants[].Grantee.EmailAddress`) and `s3api get-bucket-logging` (`TargetGrants[].Grantee.EmailAddress`): a grantee's email address, where one is given.
- `acm describe-certificate` (`ValidationEmails`): the addresses ACM sent validation emails to.
- `route53domains get-domain-detail`: it prints the registrant, admin, tech and billing contacts' names, addresses, emails and phone numbers, and the abuse contact's email and phone, never the transfer code. Each of the four contacts also has `ExtraParams`, what some registries ask for: `RU_PASSPORT_DATA`, `BIRTH_DATE_IN_YYYY_MM_DD`, national ID numbers (`SE_ID_NUMBER`, `ES_IDENTIFICATION`, ...) and `AU_PRIORITY_TOKEN`. AWS's sample shows that list empty; a filled one was not seen.

CodeDeploy's commands are `deploy ...` in the CLI: `codedeploy` is its service model's name and no command.

The permission set is the second line: `ReadOnlyAccess` or `ViewOnlyAccess` holds the sign-in itself to reading.

## A call from elsewhere keeps nothing in the profile (2027-01-01)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, the three files above (`AWS_CONFIG_FILE`, `AWS_SHARED_CREDENTIALS_FILE`, `BOTO_CONFIG`) among them. A `credential_process` left in one of those, a `!` alias in `~/.aws/cli/alias` or a service model in `~/.aws/models` would be used by the next `aws` run on the machine itself, where nothing confines it. On macOS those last two are under the owner's real home, which such a call can't write.

The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/aws-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted. Nobody signs in again: the access key and the IAM Identity Center sign-in are in the node's secrets, not in the profile's folder. Removing the profile deletes its part of it too.
