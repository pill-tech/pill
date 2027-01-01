# Docker — integration audit

Source citations point at tag `v29.10.2` of https://github.com/docker/cli (`/blob/v29.10.2/<path>#L<n>`).

## Upstream

- Repository: https://github.com/docker/cli (Docker CLI, `docker`)
- License: Apache-2.0. LICENSE: https://github.com/docker/cli/blob/v29.10.2/LICENSE ("Apache License, Version 2.0, January 2004")
- Binary: `docker`
- Maintainer: Docker, Inc. (the `docker` GitHub organisation; binaries published on download.docker.com)

## Pinned release

- Version: 29.10.2 (docker/cli tag `v29.10.2`, the newest non-rc tag; `GET /repos/docker/cli/tags`, 2026-12-13).
- It is the newest version present in all four static directory listings, each dated 2026-12-10 21:08:29:
  - https://download.docker.com/mac/static/stable/aarch64/
  - https://download.docker.com/mac/static/stable/x86_64/
  - https://download.docker.com/linux/static/stable/x86_64/
  - https://download.docker.com/linux/static/stable/aarch64/

| Platform | URL | SHA-256 |
|---|---|---|
| darwin_arm64 | https://download.docker.com/mac/static/stable/aarch64/docker-29.10.2.tgz | d014808f55a299eb8f61c8c13c47fc673bf8092a92ff87c48b33dc975fe895f6 |
| darwin_x86_64 | https://download.docker.com/mac/static/stable/x86_64/docker-29.10.2.tgz | 9c6e016313cca6e838e902a8506e3da2aed0ebcbe0f1d40ca483e65e5523a14d |
| linux_x86_64 | https://download.docker.com/linux/static/stable/x86_64/docker-29.10.2.tgz | 6813af07af22b513006ef8c5a06ce9de8e19342274fdd300999ebd11ef5501d9 |
| linux_arm64 | https://download.docker.com/linux/static/stable/aarch64/docker-29.10.2.tgz | 99b00c61e432feedd1c723fb95c9d8b639e7d46948d527346764f467611d205f |

Where the sums came from: download.docker.com now publishes a `.sha256` file next to each archive
(`<url>.sha256`, e.g. https://download.docker.com/linux/static/stable/x86_64/docker-29.10.2.tgz.sha256, format
`<hex> *docker-29.10.2.tgz`). The four values above are copied from those files. No hash is a placeholder, so no
`SHA256 PENDING-SANDBOX` entry is needed.

Sandbox verification: re-checked on a clean cloud sandbox (2026-12-13). All four files were downloaded again and their SHA-256 recomputed: every sum matches the manifest (and download.docker.com's `.sha256` files), and each archive holds `docker/docker` (`asset_pattern`). The manifest also passes the manifest schema (python-jsonschema and ajv, Draft 2020-12) and `IntegrationManifest::from_json` + `check(None, allow_built_in = true)`. The later hardening fixes were re-verified separately (see Hardening fixes below).

## Install strategy

`github_release` (the schema's name for "pinned https download + SHA-256"; the files are on download.docker.com).
These are Docker's official static binaries; no `.pkg`/`.deb`/`.rpm` is used.

`asset_pattern: "docker/docker"` is uniform. Docker's install docs extract the archive and run `docker/docker` on macOS
(https://github.com/docker/docs/blob/main/content/manuals/engine/install/binaries.md#L168-L188) and copy `docker/*` on
Linux (binaries.md#L97-L116).

The Linux archive (about 75 MB) also holds the engine (`dockerd`, `containerd`, `runc`...). Only `docker/docker` is
installed and run; the engine on the node is the member's own.

## Telemetry & self-update

The Docker CLI has no self-update and no update notifier. Its only telemetry is OpenTelemetry export, which is on only
when an OTLP endpoint is configured:
- The current context's metadata field `otel` (Docker Desktop sets this), or
- `DOCKER_CLI_OTEL_EXPORTER_OTLP_ENDPOINT`

(cli/command/telemetry_docker.go#L24-L69). Pill passes neither: the variable isn't inherited, and each profile's
`DOCKER_CONFIG` starts with no contexts. There is no separate opt-out variable; `OTEL_SDK_DISABLED` is not read by the
CLI.

| Variable | Value | Why / citation |
|---|---|---|
| `DOCKER_CLI_HINTS` | `false` | Turns off CLI hints (cli/hints/hints.go#L9-L20). It is also the legacy switch for plugin hooks (cli/command/cli.go#L190-L196). |
| `DOCKER_CLI_HOOKS` | `false` | Turns off CLI-plugin hooks, which run plugins such as Docker Scout after commands (cli/command/cli.go#L182-L189). |
| `DOCKER_SCOUT_NEW_VERSION_WARN` | `false` | Docker Scout's "new version" warning, documented at https://docs.docker.com/scout/how-tos/configure-cli/ (environment variables table). Matters only where the Scout CLI plugin is installed on the node. |
| `DO_NOT_TRACK` | `1` | Pill baseline. |

Blocked subcommands:

| Entry | Why / citation |
|---|---|
| `plugin install`, `plugin upgrade`, `plugin create`, `plugin enable`, `plugin set` | Engine (managed) plugins run as privileged processes on the daemon. `install`/`upgrade` pull and grant privileges; `create` builds one from a local rootfs; `enable` activates one; `set` changes its mounts, devices and env (cli/command/plugin/install.go#L29, upgrade.go#L20, create.go#L71, enable.go#L17, set.go#L12). `plugin ls/inspect/disable/rm` stay allowed. |
| `context create`, `context use`, `context update`, `context import` | They point the CLI at another daemon (`tcp://`, `ssh://`, which runs the node's `ssh`) and persist it for later calls, bypassing the socket grant for this node (cli/command/context/create.go#L47, use.go#L15, update.go#L37, import.go#L17). `context ls/inspect/show/export/rm` stay allowed. |
| `swarm init`, `swarm join` | Turn the daemon into a swarm manager or worker listening on `0.0.0.0:2377` by default (cli/command/swarm/opts.go#L18-L22; init.go#L37; join.go#L32). That is an inbound listener on the node. |

## Webhooks

None. The CLI opens no listener of its own. Daemon listeners that a call could create are covered here (swarm) or in
`safety_notes` (`run -p`).

## Network egress

The CLI process itself talks to the local daemon socket. Registry pulls and pushes are made by the daemon, not the CLI.
The CLI reaches the network for sign-in and some registry calls:

| Host | Why |
|---|---|
| `login.docker.com` | `docker login` device-code OAuth tenant (internal/oauth/manager/util.go#L13-L14; manager.go#L67, #L88). |
| `hub.docker.com` | OAuth audience; the CLI mints a PAT at `https://hub.docker.com/v2/access-tokens/desktop-generate` (internal/oauth/api/api.go#L227-L228). |
| `index.docker.io` | Docker Hub's index/auth key `https://index.docker.io/v1/` (internal/registry/config.go#L50-L54; cli/config/configfile/file.go#L27). |
| `registry-1.docker.io` | Default v2 registry (internal/registry/config.go#L64). Client-side login and `docker manifest` talk to it directly. |
| `auth.docker.io` | Docker Hub's token service, to which registry-1.docker.io redirects bearer-token requests. |
| `production.cloudflare.docker.com` | Docker Hub's blob CDN, where registry-1.docker.io redirects layer downloads. Listed explicitly; in normal use only the daemon fetches blobs. |

## Sign-in & secrets

- Flow: `none`. Docker needs no service sign-in to manage the local engine, and no macOS TCC
  permission. Access to the daemon socket is the real grant, and it is expressed by `requires_socket_gate: true`, which
  each project is granted on its own.
- `test_args`: `docker version --format json`. Read-only. `--format json` is a supported key
  (cli/command/system/version.go#L196, #L248-L249). It prints client and server versions, so it fails when the daemon
  socket can't be reached.
- `docker login` and `docker logout` are blocked. Registry credentials do not stay in the profile's
  `$DOCKER_CONFIG/config.json` on macOS: when no `credsStore` is set, `DetectDefaultStore`
  picks `osxkeychain` whenever `docker-credential-osxkeychain` is on `PATH` (docker/cli v29.10.2
  `cli/config/credentials/default_store_darwin.go`, `cli/config/config.go#L174`), so a login writes, and a logout erases,
  the member's own login keychain. The profile's `config.json` only records which helper to use.

## Profiles

`xdg_env` plus `config_dir_env: DOCKER_CONFIG`. `DOCKER_CONFIG` replaces `~/.docker` for the CLI's config, contexts,
auth and `cli-plugins` folder (cli/config/config.go#L18-L23, #L76-L80; documented in
docs/reference/commandline/docker.md#L123 and #L218-L234).

Since 2027-01-01 a call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone
with the run, `DOCKER_CONFIG` among them: a program left in `cli-plugins`, a `credHelpers` entry or a context such a call
changed would be used by the next run on the machine itself, where nothing confines it (a plugin put there ran at the next
`docker` call; checked with the pinned version). It opens no unix socket, so it reached no daemon through a context kept
there before either. The node's first start that does this moves the profiles' folder, where any file is in it, to
`integrations/set-aside/docker-<id>` in its data, and never deletes that; one with nothing in it but empty folders is
deleted. Make again the contexts you need (`docker context create`), on the machine itself. Removing the profile deletes
its part of it too.

Runtime: `execution_locality: local_host_only`, `requires_socket_gate: true`,
`os_support: ["macos", "linux", "windows"]`. Like every connected integration it is
reachable from other machines and sandboxes by default, each project still needing its own grant to the
daemon socket; calls run on the machine that keeps the daemon, and the owner can turn calls from elsewhere
off with the "Other machines and sandboxes" switch in Settings.

## Triggers

None yet. `containers.status_changed`, a stream of `docker events --format json`, is held back.

- **The sandbox is not what holds it back.** A confined program opens no unix socket, which is how `docker` reaches its daemon, but the triggers of a `local_host_only` CLI run unconfined on its own machine (`trigger_confined`, `crates/hub/src/integrations/routine_triggers.rs`), so one here would reach it. No stream has been run or audited that way yet.
- `docker ps --format json` would not do either: it prints one object per line, and a polled state is one JSON value.
- **For when it returns.** `--filter container=<name>` matches the start of a name or an id, so `db` also passes `db-backup` (moby `daemon/events/filter.go`, `FuzzyMatch`). A parameter for it must say so; `Actor.Attributes.name` as a filter field matches one name whole. An event carries the container's name, image and labels, never its environment.

## Agent safety

Named in `agent_hints.safety_notes`:
- Data loss: `docker rm -f`, `rmi`, `volume rm`, `volume prune`, `network rm`, `image prune -a`, `system prune -a --volumes`.
- Interruptions: `stop`, `kill`, `restart`.
- Host takeover through `run`: `--privileged`, `--pid host`, `--network host`, `-v /:/host`, or the Docker socket mounted.
- Public exposure: `run -p` binds `0.0.0.0` by default.
- Registry writes: `push` and `login`.

These are ordinary run options, not subcommands, and are not in `runtime.blocked_flags` (blocking them would refuse everyday `run` calls), so `safety_notes` names them.

## Known gaps

- Auth flow deviation: a local tool like Docker might be expected to use `local_permission`. That flow needs an
  `os_permissions` value from `full_disk_access`/`automation`/`accessibility`/`contacts`/`calendars`, and Docker needs
  none of them. Flow `none` is used instead; the daemon-socket grant is `requires_socket_gate`.
- Docker Desktop on macOS: with a fresh `DOCKER_CONFIG`, the CLI doesn't see Desktop's `desktop-linux` context. It
  dials `unix:///var/run/docker.sock`, which exists only when Desktop's "Allow the default Docker socket to be used"
  setting is on. Otherwise calls fail until a context is set up. `context create`/`use` are blocked, so the hub would
  need to provide the socket (for example a Pill-managed `DOCKER_HOST`, which isn't expressible as an opt-out override).
- `-H/--host tcp://...`, `-H ssh://...` (runs `ssh`) and `--context` would redirect a single call to another daemon;
  `runtime.blocked_flags` now refuses them, and the root `--config` that would move the whole client config (see "Blocked flags" below). `-c`, `--context`'s short form, stays open.
- CLI plugins (`docker compose`, `docker buildx`, `docker scout`...) are separate, unpinned binaries the CLI runs from
  `$DOCKER_CONFIG/cli-plugins`, `cliPluginsExtraDirs` and the system folders `/usr/local/lib/docker/cli-plugins`,
  `/usr/local/libexec/docker/cli-plugins`, `/usr/lib/docker/cli-plugins`, `/usr/libexec/docker/cli-plugins`
  (cli-plugins/manager/manager_unix.go#L5-L20; manager.go#L45-L55). The static archive ships none. Whatever the node
  has is used as is, with its own telemetry and update behaviour.
- The macOS static binary: Docker's docs run `xattr -rc docker` to clear quarantine (binaries.md#L174). Pill's installer
  should make sure downloads aren't quarantined.

## Hardening fixes

| Blocked | Why |
|---|---|
| `extension` | Docker Desktop's extension manager (a host CLI plugin): `extension install` installs arbitrary extensions, host binaries included. The pinned static CLI loads host plugins from `/usr/local/lib/docker/cli-plugins`, `/usr/local/libexec/docker/cli-plugins`, `/usr/lib/docker/cli-plugins` and `/usr/libexec/docker/cli-plugins` (`cli-plugins/manager/manager_unix.go#L15-L20`). |
| `mcp` | Docker MCP Toolkit plugin: `mcp client connect` writes Claude, Cursor and Codex configs; `mcp gateway run --port` opens a listener. |
| `model`, `ai` | Docker Model Runner and Gordon plugins: download and run models/agents locally. |
| `sandbox` | Launches coding agents in containers. |
| `offload` | Docker Offload plugin: moves builds and runs to remote infrastructure. |
| `desktop` | Starts, stops and reconfigures Docker Desktop itself. |
| `login`, `logout` | Write or erase the member's macOS keychain through `osxkeychain` (see Sign-in & secrets). |

- Sign-in & secrets: corrected an earlier statement about where registry credentials live.
- Known gap (unchanged, now explicit): CLI plugins on the node (`buildx`, `compose` and anything Docker Desktop installs) are
  unpinned host programs the pinned CLI runs; blocking their top-level words above is the only control a manifest has.
  Flag-level controls (`-H`, `--host`, `--context`) are now in `runtime.blocked_flags`.
- Verification (pill commit `3c070a770`, on main at `39ef832b1`): in a clean cloud sandbox, the manifest validated against the Draft 2020-12 schema (python-jsonschema and ajv strict) and every pinned file was re-downloaded (0 SHA-256 mismatches). A second sandbox run checked `from_json` + `check(None, true)` (passes) and `check(None, false)` (refused), refused every blocked entry bare, behind flags, with a flag between its words and upper-case, refused every attack command from the security review, and ran one normal call and `test_args` unblocked.

## Final verification

Verified in a clean cloud sandbox together with the other built-in manifests audited alongside it (on main at `39ef832b1`): Draft 2020-12 13/13 (python-jsonschema, ajv strict); `check(None, true)` 13/13 pass and `check(None, false)` 13/13 refused; 1,708 blocked-entry forms and 117 attack commands refused, including `go-migrate`, `sandbox cp`, `migrations squash` and Netlify `login`/`logout`/`switch`; normal calls and `test_args` run; `PLANETSCALE_ORG` no longer declared.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `-H` (global)
- `--host` (global)
- `--context` (global)
- `--config` (global)
- `--no-trunc` on `ps`, `container ls`, `container list` and `container ps`, `--details`, and `-v`/`--verbose` on `system df` (Read-only alone; see Read-only)

Verified against the pinned docker 29.10.2 static CLI (every subcommand's `--help`): `-H` is the root `--host`, and its only other use is `docker history -H` / `docker image history -H` (`--human`, on by default). That call is now refused too; `--human=false` still runs. Words inside a container command (`docker exec box curl -H ...`, `grep -H`, a JVM's `-XX:+HeapDumpOnOutOfMemoryError`) are read the same way and refused: use the long form there (`--header`, `--with-filename`); `safety_notes` says so. `-c` is not blocked: it is `--context`'s short form, but also `run -c` (`--cpu-shares`) and `sh -c`. The root `--config` (`cli/flags/options.go`) moves the whole client config folder, with its contexts, `currentContext` and `credsStore`, so `docker --config <another folder> -c <its context>` would reach another daemon; it is blocked. Cost: swarm `service create|update --config` (swarm configs) is refused too. With `--config` blocked, `docker -c <name>` can select only a context in the profile's own `DOCKER_CONFIG`, since `context create|use|update|import` are blocked.

## Read-only (2026-12-27)

Before this, a profile kept at Read-only ran anything not blocked: there is no sign-in here for a vendor to hold to reading. A Read-only grant on a Standard or Admin profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand.

42 commands: `version`, `ps`, `container ls`, `container list`, `container ps`, `images`, `image ls`, `image list`, `logs`, `container logs`, `stats`, `container stats`, `port`, `container port`, `diff`, `container diff`, `system df`, `search`, `network ls`, `network list`, `volume ls`, `volume list`, `context ls`, `context list`, `context show`, `plugin ls`, `plugin list`, `node ls`, `node list`, `node ps`, `service ls`, `service list`, `service ps`, `service logs`, `stack ls`, `stack list`, `stack ps`, `stack services`, `secret ls`, `secret list`, `config ls`, `config list`.

Run on 2026-12-27 with the pinned 29.10.2 CLI against a 29.10.2 engine, with marked values planted in a container's and a service's variables, command line, labels and log options, in an image's `ENV` and `RUN` lines, in a swarm secret and in a swarm config. No listed command changes anything, writes a file or started a host plugin.

Left out:

- **What prints a password.** `inspect` prints variables, command lines and a swarm config's content. `history` prints an image's `ENV` and `RUN` lines, cut or not. `top` takes any `ps` options, and `top box eww` printed the container's variables. `events` prints each `exec`'s whole command line. `swarm join-token` and `unlock-key` print the key.
- **What runs a host plugin.** `info` and `system info` start every plugin in Docker's plugin folders to ask its name and version. `compose`, `buildx`, `scout` and the rest are such plugins: unpinned programs of the machine's own.
- **What writes or copies out.** Everything that makes, changes, starts, stops or removes; `save`, `export`, `cp` and `context export`; `attach` and `exec`; `pull` and `push`. `manifest inspect` asks a registry with the saved sign-in.

Blocked at Read-only, on commands that are listed:

- `--no-trunc` on `ps` and its three other names: it prints the whole command line, `--password=` among it. Without it Docker cuts the command to 20 characters.
- `--details` on `logs`: it prints the variables a container's log options name.
- `-v` and `--verbose` on `system df`: with `--format json`, whole command lines again, and each build step's.

Still open: `ps --format json` prints a container's labels, and `logs` prints what the program logged. A password put in either is read.

## Windows (added 2026-12-27)

`windows_x86_64` is [docker-29.10.2.zip](https://download.docker.com/win/static/stable/x86_64/docker-29.10.2.zip), SHA-256 `3438bfa948dbdc580c02d2f8679589a3ff18876192ee5ec999275b27a67b54bf`, computed over the download and equal to the one its publisher gives. The program is `docker/docker.exe`. It imports no Visual C++ runtime (`objdump -p`), which a clean Windows lacks. Pill installs it in its version's folder and runs it from there; `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP` and `TMP` are the profile's own folders, as `HOME` is on Linux. There is no build for Windows on Arm here.

The archive also holds the engine (`dockerd.exe`, `containerd-shim-runhcs-v1.exe`), never run. With no `credsStore` set the CLI picks `wincred` where `docker-credential-wincred` is on `PATH` (`cli/config/credentials/default_store_windows.go`); `docker login` and `docker logout` stay blocked, as on macOS.

Compose and Buildx come with Docker Desktop, not this archive: the CLI finds them in `%ProgramFiles%\Docker\cli-plugins` (`cli-plugins/manager/manager_windows.go`), which is why a run inherits `PROGRAMFILES`.

Run on Windows 11 on 2026-12-27, as a standard user on a PC without the Visual C++ runtime: Pill installed it and it started. The profile's check ran the CLI (29.10.2), which said no engine answered on its named pipe: Docker Desktop was not there, so a running engine, `docker compose` and Buildx are still untried.
