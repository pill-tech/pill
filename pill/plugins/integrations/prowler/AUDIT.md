# Prowler: audit

`dev.pill.prowler` · package `0.1.0` · audited 2026-12-18.

| | |
|---|---|
| Upstream | https://github.com/prowler-cloud/prowler |
| License | `Apache-2.0` |
| Program | `prowler` (open_source_cli, runtime `cli`) |
| Pinned | `uv` `prowler` at exactly `5.55.0`, `no_auto_update: true`, `allow_scripts: true` (two dependencies ship source only, see below) |
| Catalog | `security_privacy` / `compliance_audits` |
| Sign-in | `none`: scans use the machine's own cloud credentials |
| Runs | `any_node` on macos, linux; levels `read_only`, `standard`, `admin` |

## Provenance

PyPI `prowler` 5.55.0 (published 2026-12-11), the newest release on PyPI when audited. Both files carry PyPI trusted-publishing attestations from `prowler-cloud/prowler`, workflow `sdk-pypi-release.yml`. pill installs it with `uv tool install --no-cache prowler==5.55.0` into the version's own folder.

| File | SHA-256 |
|---|---|
| `prowler-5.55.0-py3-none-any.whl` | `a9f8a305fe669785882e1d6b7bd2da3dcbcfe8360ae54f00ca91be90aa83789b` |
| `prowler-5.55.0.tar.gz` | `307d26b9c6e093eabb1b3702bd287ba799e88a6b4b96b2fd9c782766a033f0a2` |

PyPI's published digests, recomputed from the downloaded files. `uv` checks them on install.

The wheel pins every direct dependency exactly (`boto3==1.40.61`, `azure-identity==1.21.0`, `kubernetes==32.0.1`, ... 100 in all; Python `>=3.10,<3.14`).

### Why install scripts are on

Two of those exact pins (`shodan` 1.31.0 and `alibabacloud-gateway-oss-util` 0.0.3), and ten packages they or the Alibaba Cloud SDKs depend on, publish no wheel at all, only a source archive, so a wheels-only (`--no-build`) install cannot resolve. A clean install on Linux x86_64 built exactly these twelve from source; every other package came from a wheel:

| Package | Source archive | SHA-256 |
|---|---|---|
| `shodan` 1.31.0 | `shodan-1.31.0.tar.gz` | `c73275386ea02390e196c35c660706a28dd4d537c5a21eb387ab6236fac251f6` |
| `alibabacloud-gateway-oss-util` 0.0.3 | `alibabacloud_gateway_oss_util-0.0.3.tar.gz` | `5eb7fa450dc7350d5c71577974b9d7f489479e5c5ec7efc1c5376385e8c1c0a5` |
| `alibabacloud-darabonba-array` 0.1.0 | `alibabacloud_darabonba_array-0.1.0.tar.gz` | `7f9a7c632518ff4f0cebb0d4e825a48c12e7cf0b9016ea25054dd73732e155aa` |
| `alibabacloud-darabonba-map` 0.0.1 | `alibabacloud_darabonba_map-0.0.1.tar.gz` | `adb17384658a1a8f72418f1838d4b6a5fd2566bfd392a3ef06d9dbb0a595a23f` |
| `alibabacloud-darabonba-signature-util` 0.0.4 | `alibabacloud_darabonba_signature_util-0.0.4.tar.gz` | `71d79b2ae65957bcfbf699ced894fda782b32f9635f1616635533e5a90d5feb0` |
| `alibabacloud-darabonba-string` 0.0.4 | `alibabacloud-darabonba-string-0.0.4.tar.gz` | `ec6614c0448dadcbc5e466485838a1f8cfdd911135bea739e20b14511270c6f7` |
| `alibabacloud-darabonba-time` 0.0.1 | `alibabacloud_darabonba_time-0.0.1.tar.gz` | `0ad9c7b0696570d1a3f40106cc7777f755fd92baa0d1dcab5b7df78dde5b922d` |
| `alibabacloud-endpoint-util` 0.0.4 | `alibabacloud_endpoint_util-0.0.4.tar.gz` | `a593eb8ddd8168d5dc2216cd33111b144f9189fcd6e9ca20e48f358a739bbf90` |
| `alibabacloud-oss-util` 0.0.6 | `alibabacloud_oss_util-0.0.6.tar.gz` | `d3ecec36632434bd509a113e8cf327dc23e830ac8d9dd6949926f4e334c8b5d6` |
| `alibabacloud-tea` 0.4.3 | `alibabacloud-tea-0.4.3.tar.gz` | `ec8053d0aa8d43ebe1deb632d5c5404339b39ec9a18a0707d57765838418504a` |
| `alibabacloud-tea-xml` 0.0.3 | `alibabacloud_tea_xml-0.0.3.tar.gz` | `979cb51fadf43de77f41c69fc69c12529728919f849723eb0cd24eb7b048a90c` |
| `polling` 0.3.2 | `polling-0.3.2.tar.gz` | `3afd62320c99b725c70f379964bf548b302fc7f04d4604e6c315d9012309cc9a` |

Each digest is PyPI's, recomputed from the downloaded archive. Each archive's only build code is a plain `setuptools` `setup.py`, read in full: it reads its own README or requirements file and passes static metadata to `setup()` (`alibabacloud-tea` picks its `requests`/`urllib3` bounds by Python version; `alibabacloud-gateway-oss-util` imports its own `__init__.py`, which only sets `__version__`). None declares a C extension, a custom build command, a subprocess or a network call. These twelve publish no wheel for any platform, so they are built from source everywhere. With `allow_scripts: true` uv may also build any other dependency that lacks a wheel for a given machine; only Linux x86_64 was installed end to end.

## Telemetry and updates

No usage telemetry. The program makes no outbound call of its own except:

- `prowler --version` / `-v` asks `https://api.github.com/repos/prowler-cloud/prowler/tags` for the newest tag (`check_current_version` in `prowler/config/config.py`, 1 second timeout). There is no switch for it. It runs only when `-v` or `--version` is the whole call, and every call must start with a provider (see below), so it never runs; pill reads the installed version from `uv tool list` instead.
- Promotional banners for the hosted product are printed at the start and end of a scan unless `PROWLER_NO_PROMOTIONS` is set (`prowler/lib/banner.py`): `env_overrides` sets it to `1`. Nothing is uploaded by them.
- The `iac` and `image` providers run Trivy (`trivy fs`, `trivy image`; see [Helpers](#helpers)). Trivy 0.77.0 calls its update check on every artifact scan and, unless both its telemetry and its version check are turned off, sends a machine identifier, the command and its flags to `check.trivy.dev` (`pkg/notification/notice.go`, `pkg/commands/artifact/run.go`). Prowler passes no Trivy flag for either, so `env_overrides` sets `TRIVY_DISABLE_TELEMETRY=true` and `TRIVY_SKIP_VERSION_CHECK=true`, as the Trivy built-in does. Both reach Trivy: `iac` passes every `TRIVY_*` variable on, and `image` passes the whole environment.

`no_auto_update` is `true`; there is no self-update command. pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

## Blocked subcommands and flags

Every call must start with one of Prowler 5.55.0's providers, at every level (`tier_subcommands`, the same list for `read_only`, `standard` and `admin`): `alibabacloud`, `aws`, `azure`, `cloudflare`, `e2enetworks`, `gcp`, `github`, `googleworkspace`, `huaweicloud`, `iac`, `image`, `kubernetes`, `linode`, `llm`, `m365`, `mongodbatlas`, `nhn`, `okta`, `openstack`, `oraclecloud`, `scaleway`, `stackit`, `vercel`, and the aliases `microsoft365` and `oci`. A call whose first word is a flag (`-v`, `--version`, `-h`) or that names no provider is refused, so the top-level parser and its version check are never reached, and nothing defaults to AWS. A provider missing from the list would only be unusable; the list was compared with the program's own parser (see [Checks](#checks)).

The parser is Python `argparse` with abbreviations allowed, so `blocked_flags` lists every spelling that argparse resolves to a refused flag in any provider's parser (138 entries: the flags, their short forms and their unique prefixes down to three characters). Prefixes that are ambiguous are refused by argparse itself. No entry is the full name of a flag that is not refused; a few prefixes are blocked although another provider reads them as an abbreviation of a harmless flag (`--fixer` abbreviates `--fixer-config` outside AWS, and `--in` abbreviates another option in some providers), and the full name still works there. A `--flag=value` spelling is caught too, because flags match on the name before `=`. The list was checked against the program's own parsers (see [Checks](#checks)).

Blocked at every level:

- `dashboard`: starts a local web server (Dash) on a port.
- `--checks-folder` / `-x`: loads and runs Python check modules from a folder.
- `--init-modules` (Microsoft 365): installs PowerShell modules from the PowerShell Gallery.
- `--registry-insecure` (container images): turns off TLS checks for registries.

Blocked for read-only callers (they only read the provider's own APIs and write local report files):

- `--security-hub` / `-S`, `--send-sh-only-fails`: send findings to AWS Security Hub.
- `--output-bucket` / `-B`, `--output-bucket-no-assume` / `-D`: upload reports to S3.
- `--push-to-cloud`: sends OCSF findings to Prowler Cloud.
- `--slack`: posts a summary to Slack.
- `--shodan` / `-N`: sends the account's public IPs to Shodan.
- `--scan-secrets-validate`: tries secrets found in resources against provider APIs, which shows up in the audited account's logs.
- `--mutelist-file` / `-w` (every provider; also `--m` and the other prefixes argparse resolves to it): for AWS, a mutelist given as a Lambda ARN is fetched by invoking that function (`lambda.invoke` in `prowler/providers/aws/lib/mutelist/mutelist.py`), with the scan's credentials or the role it assumes. Loading any mutelist, a local YAML file included, needs `standard`.

Older Python (`runtime.argparse_clusters`): on CPython before 3.11.9 and 3.12.0 to 3.12.2, `argparse` reads the text after `=` in a single-dash word of a flag that takes no value as more flags (such a flag followed by `=x folder` goes on to `-x folder`; 3.11.9 and 3.12.3 fixed it). The manifest sets `runtime.argparse_clusters`, so a single-dash word holding a blocked letter (`-x`, and at Read-only `-S`, `-B`, `-D`, `-N`, `-w`) after `=` is refused too, whatever Python the machine runs; a value given that way (`-p=Default` holds `D`) is passed as its own word instead (`-p Default`).

Admin only:

- `--fixer` (AWS): changes cloud resources to remediate findings.
- `--kubeconfig-file`: a kubeconfig can name a command to run for sign-in (`exec`, `auth-provider` `cmd-path`), so a file the caller names could run anything. The machine's own default kubeconfig still works at every level.

## Webhooks and listeners

No inbound listener. `dashboard`, the only server, is blocked; the manifest declares no triggers, and `permissions.public_webhook` is absent. While `iac` or `image` runs Trivy, Prowler starts a forward proxy on `127.0.0.1` (an ephemeral port, `prowler/lib/network/outbound_proxy.py`) and points Trivy's proxy variables at it, so Trivy's outbound connections are checked against private and internal networks; it closes when the scan ends.

## Helpers

The `iac` and `image` providers run `trivy` as a child (`prowler/providers/iac/iac_provider.py`, `prowler/providers/image/image_provider.py`), so `exec_helpers` names `trivy`. Trivy must be on the same machine for those providers: Pill's own Trivy install, which a run that names it as a helper finds last on its `PATH` (`Runner::path_for`), or one on the machine's `PATH`. With both, a run on the machine itself starts the machine's, and a call from elsewhere starts Pill's, the only one its sandbox allows. What each passes it:

- `iac`: only `PATH`, `HOME`, `TMPDIR`/`TMP`/`TEMP`, `LANG`, `LC_ALL`, `SSL_CERT_FILE`, `SSL_CERT_DIR`, `XDG_CACHE_HOME`, `XDG_DATA_HOME` and every `TRIVY_*` variable, plus fixed git settings and the proxy variables of its outbound proxy (`_TRIVY_INHERITED_ENV`, `_trivy_environment`). Cloud credentials are not passed.
- `image`: the whole environment (`_build_trivy_env` copies `os.environ`), so the machine's cloud and registry credentials reach Trivy, plus any registry user name, password or token given to Prowler as `REGISTRY_USERNAME`, `REGISTRY_PASSWORD` or `REGISTRY_TOKEN` (its command line has no flags for them), which Prowler forwards to Trivy as `TRIVY_USERNAME` and `TRIVY_PASSWORD`, or `TRIVY_REGISTRY_TOKEN`.

With `PROWLER_SKIP_OUTBOUND_HOST_CHECK` set (pill never sets it), `iac` also passes the whole environment and no proxy is started.

## Profiles

Single profile, `xdg_env`. Prowler keeps no state of its own; reports go to `--output-directory` (default `./output` under the working folder). Cloud credentials are the machine's own (AWS profiles and SSO, Azure CLI, gcloud, kubeconfig and so on), so the setup note asks for a read-only audit role.

Since 2027-01-02 a call from another machine or a sandbox keeps its cache folder alone from one call to the next, for the vulnerability database of the Trivy it runs (Helpers, above), and no run on this machine reads it. Trivy is led there by `TRIVY_CACHE_DIR` (`profiles.extra_dir_envs`, `cache/trivy`), which both providers pass on: on macOS it asks nothing of `XDG_CACHE_HOME`, and would use `~/Library/Caches/trivy`. Every other folder it is given is the run's own, empty and gone with it, so it leaves no Trivy plugin or setting for a later run on the machine itself. The node's first start that does this moves what it finds in the profile, all but that `cache` folder, to `integrations/set-aside/prowler-<id>` in its data, and never deletes it; a folder with no file in it is deleted instead.

## Advisories

- OSV (`PyPI` / `prowler` @ `5.55.0`): none (`{}` from `/v1/query`).
- GitHub repository advisories (`prowler-cloud/prowler`): six, none affecting this package at 5.55.0. Five are for the hosted Prowler API and App (all fixed at or before 5.45.0). The one for the `prowler` package, GHSA-c2jg-2778-ggm4 (stored XSS in HTML reports through cloud resource tags), affects `<= 5.36.0` and is fixed in 5.37.0.

## Checks

Run in a clean cloud sandbox (Ubuntu 24.04, Linux x86_64) with the same `uv tool install` arguments pill uses:

- The wheel and source archive above were downloaded again and their SHA-256 matched.
- `uv tool install --no-cache prowler==5.55.0` installed 246 packages; it built exactly the twelve source archives listed above, and `uv tool list` shows `prowler v5.55.0`.
- A harness built on the real parsers (`ProwlerArgumentParser`'s 24 subcommand parsers: the 23 providers and `dashboard`) checked 1,425 spellings that resolve to the 14 refused options: every one is blocked at its level, and no blocked entry is the full name of a flag that is not refused.
- The same harness compares `tier_subcommands` at each level with the parser's own provider list (less `dashboard`) plus `PROVIDER_ALIASES`: 25 entries, none missing and none extra.
- `prowler aws --list-checks` and `prowler aws --list-compliance` exit 0 without cloud credentials (CIS 1.4 to 7.0 for AWS among the frameworks).
- `prowler iac --scan-path <folder> --output-formats json-ocsf` on a two-file fixture (a Terraform S3 bucket with a public ACL and an SSH security group open to `0.0.0.0/0`, and a privileged Kubernetes pod running as root), with the Trivy 0.77.0 release pinned by the Trivy built-in on `PATH`: exit code 3 (findings), 179 OCSF Detection Findings (`class_uid` 2004), 30 of them `FAIL` (12 Terraform, 18 Kubernetes), among them AWS-0086 and AWS-0092 (public S3 ACL).
- The same `iac` run under `strace -f` (every child's writes and connects): Prowler routes Trivy through its loopback proxy, so a request to `check.trivy.dev` would show as a plain-text `CONNECT`. With the manifest's environment no write names `check.trivy.dev`; a control run with the two `TRIVY_*` overrides removed does.
- Only Linux x86_64 was installed end to end.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned 5.55.0: the default output folder is `getcwd() + "/output"` (`prowler/config/config.py`), so reports written without `-o/--output-directory` are deleted with the run's folder. The quick examples and a safety note pass `-o` by absolute path.
