# Replicate: audit

Audited 2026-12-15, after an earlier review deferred it on 2026-12-14. Upstream checks ran in four clean cloud sandbox runs: a registry survey; the tap formula, the source at the tag, `--help` of every command and a first govulncheck; the tarball sum, a current-Go govulncheck and a Linuxbrew install from the tap; and exit codes, allowlisted commands, `@file`, files written and hosts in the binary.

| | |
|---|---|
| Upstream | https://github.com/replicate/cli |
| License | `Apache-2.0` (the repository's `LICENSE`, GitHub and the formula agree) |
| Program | `replicate` (open_source_cli, runtime `cli`) |
| Pin | `brew_fallback` `replicate/tap/replicate` at exactly `0.8.0`, `no_auto_update: true` |
| Auth | `api_key_guided`: `REPLICATE_API_TOKEN` |
| Category | `web_media_design` / `video_audio_images` |

## Why this program, and why Homebrew

This integration wraps Replicate's official CLI, `replicate/cli` (Go, Apache-2.0), for `replicate run` and `replicate stream`. The earlier review deferred it because nothing pinnable shipped:

- **No release binaries.** v0.8.0 (2024-06-20, tag commit `2a8875a5c6006f5f23137b0a361fc9c53883db5d`) is the latest release, and every release from v0.4.0 on has no assets. The repository was last pushed 2024-09-16 (Dependabot bumps) and is not archived. The Go module proxy has v0.1.0 to v0.8.0 as source only.
- **Pill has no `go install` strategy,** so `github_release`, `npm`, `uv` and `cargo` are all out.
- **Replicate's own tap does ship it.** `replicate/homebrew-tap` (Replicate's organization; last pushed 2026-10-20, for `cog`) holds `Formula/replicate.rb`. It builds the v0.8.0 tag from `https://github.com/replicate/cli/archive/refs/tags/v0.8.0.tar.gz`, pinned at SHA-256 `d61c829ff44ca246cde7e551963cc2ba1b4be91b49c940f78ad1a79e55d1d3d0`, with `make REPLICATE_CLI_VERSION=0.8.0`. The upstream README's install steps are this tap (`brew tap replicate/tap && brew install replicate`).

So the pin is `brew_fallback` with the tap formula's full name. The earlier review called the tap third-party, but it is Replicate's own.

The other candidates stay out:

- **`replicate-mcp`** on npm (0.9.0, published by `replicatebot`) still has no public source: `repository` is `null` and `gitHead` is `null`. It cannot be audited, so it cannot be `open_source_mcp`.
- **The hosted MCP** (`mcp.replicate.com`) would be an `official_remote_mcp`, which is a different tier from this integration's. It is left as a possible follow-up.
- `replicate-cli` on npm is a third party's alpha (`0.0.0-alpha.1`, 2024). No `@replicate/cli` exists, and Homebrew core has no `replicate` formula (404).

## Provenance

| File | SHA-256 |
|---|---|
| `replicate/cli` `v0.8.0.tar.gz` (the formula's `url`) | `d61c829ff44ca246cde7e551963cc2ba1b4be91b49c940f78ad1a79e55d1d3d0` |

The sum was computed in the sandbox from the downloaded tarball and matches the formula. Homebrew checks it before it builds.

**The audited formula.** `Formula/replicate.rb` in `replicate/homebrew-tap`, last changed in tap commit `4289ffaa9497` ("replicate 0.8.0 (#28)", 2024-06-20). Read in full, it is:

- `url "https://github.com/replicate/cli/archive/refs/tags/v0.8.0.tar.gz"` and `sha256 "d61c829ff44ca246cde7e551963cc2ba1b4be91b49c940f78ad1a79e55d1d3d0"`, `license "Apache-2.0"`, and a `head` on `main` that Pill never asks for;
- `depends_on "go" => :build`;
- `install`: `system "make", "REPLICATE_CLI_VERSION=#{version}"`, then `bin.install "replicate"`, then `generate_completions_from_executable(bin/"replicate", "completion")`, which runs the freshly built binary;
- `test`: `replicate --version` matches `replicate version #{version}`.

**The trust root is Replicate's tap at its `HEAD`, not this audit.** `brew install --formula replicate/tap/replicate` taps `replicate/homebrew-tap` at whatever `main` holds when it runs, and Homebrew executes that formula's Ruby with the member's rights: the download, `make`, `bin.install` and the completions step all run *before* Pill's post-install version check. The tarball's SHA-256 guards the source only while the formula keeps the audited `url` and `sha256`. The formula itself is not pinned by Pill and sits outside homebrew-core's review. So the version check catches version drift after the formula has already run. It does not stop a changed formula from running. That is the same trust every `brew_fallback` tap install gives its tap owner, and here the owner is Replicate, the publisher of the program itself.

The installer runs `brew install --formula replicate/tap/replicate` with `HOMEBREW_NO_AUTO_UPDATE`, `HOMEBREW_NO_ANALYTICS`, `HOMEBREW_NO_INSTALL_UPGRADE` and `HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK` set. It refuses the result unless `replicate --version` reports `0.8.0`. On Linuxbrew in the sandbox, that install:

- poured Homebrew's `go` 1.27.5 bottle (a build dependency) and ran `make REPLICATE_CLI_VERSION=0.8.0` (built in 22 seconds);
- printed `replicate version 0.8.0`, so the version check passes.

The tap has no bottles, so every platform builds from source. `brew_fallback` has no Pill-side checksum, as the guide says. If the tap ever moves to another version, the version check refuses the result (after the formula has run, as above) until this manifest is bumped.

**What stays in the member's Homebrew.** The install leaves two things behind that Pill does not remove: the `replicate/tap` tap itself, and Homebrew's `go` (about 251 MB installed), pulled in as the build dependency. Neither is cleaned up after the build, and the setup note says so.

`os_support` is macOS and Linux, Homebrew's platforms. Windows is not offered, because the only Windows route would be building from source.

## Telemetry and updates

- **Telemetry:** none. The only outbound calls are to the Replicate API through `replicate-go`, and the user agent is `replicate-cli/<version>`. The URLs compiled into the binary are `https://api.replicate.com`, `https://replicate.com` (printed links and `--web`), `https://github.com` (`scaffold`'s starter repos) and `https://go.dev` (standard-library strings).
- **Updates:** there is no self-update command and no update check. The README's upgrade path is `brew upgrade`, which Pill never runs (`HOMEBREW_NO_INSTALL_UPGRADE`).
- `env_overrides`: none needed. Pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies.

## Credentials and the API host

- `internal/client/client.go` reads the token from `REPLICATE_API_TOKEN`. Only when that variable is unset does it fall back to `$XDG_CONFIG_HOME/replicate/hosts` (else `~/.config/replicate/hosts`). Pill always sets the variable from the profile's secret, so that file is never read.
- **`REPLICATE_BASE_URL`** (read in `client.go` and `config/auth.go`) changes the API host and would send the bearer token there. It cannot be set:
  - Pill builds the environment instead of inheriting it (`env_clear`, `PASSTHROUGH_ENV`), so the node's `REPLICATE_BASE_URL` never reaches the program.
  - `env_overrides` take opt-out values only, so the manifest could not set a host even if it wanted to. Setting it to `""` would break every call (`replicate.WithBaseURL("")`).
  - The CLI has no flag that changes the host: there are no persistent flags, and no command takes a host or URL option.
- With no token at all the CLI exits 1 with "please authenticate with `replicate auth login`".
- **Scopes:** Replicate tokens are not scoped. A token reaches the whole account, including billing. Pill's access levels are enforced by `tier_subcommands` (below), not by the token, and the secret's hint says so.

## Blocked subcommands

| Entry | Why |
|---|---|
| `["auth"]` | `auth login --token-stdin` writes the token in plain text to `$XDG_CONFIG_HOME/replicate/hosts` with mode `0644` (`config/auth.go`, `SetAPITokenForHost`). The token belongs in Pill's sealed secret store only. `auth` has no aliases. |
| `["scaffold"]` | Runs `git clone` of `replicate/node-starter` or `python-starter`, then `npm install` / `pip install` and an example run, through `exec.CommandContext(ctx, "/bin/sh", "-c", command)` (`internal/cmd/scaffold.go`). That is unpinned code fetched from a branch and run in a shell. `scaffold` has no aliases. |

Cobra's prefix matching is off: `EnablePrefixMatching` is not set, and live `scaf` and `au` exit 1 with "unknown command". So no abbreviations need blocking.

## Blocked flags

| Flag | Why |
|---|---|
| `--web` | Opens the member's browser (`github.com/cli/browser`). Taken by `prediction create`/`run`/`stream`, `model show`/`create`, `training create`/`show`, `deployments create`/`update`/`show`, `hardware list` and `account current`. |
| `--save` | `prediction create` (and `run` and `stream`): `util.DownloadPrediction` fetches every URL the model's output holds, with `http.DefaultClient`, no host check and redirects followed. It writes each one under its URL's base name. A model's output is written by its author, so a hostile model could make the node fetch a private address and write the result into the working folder. |
| `--output-directory` | Lets `--save` write into any folder, so model-chosen file names and contents could land anywhere the node can write (an `authorized_keys`, a shell profile). |

pflag accepts no abbreviated long options, so `--sav` or `--out` exits with "unknown flag". `--web=false` is refused too, since a flag matches by its name before `=`.

Under Pill, stdout is a pipe, not a terminal, so `prediction create` takes its non-TTY path (`!util.IsTTY()`). There it streams the output if the model streams, otherwise waits and prints the prediction as JSON, and returns before `--web` and `--save` are read. The flag blocks also keep `--web` off the commands that read it before any TTY check (such as `account current`).

The blocks do not cover everything a terminal would reach. On a TTY, `model list`, `prediction list` and `deployments list` draw an interactive table that runs `exec.Command("open", url)` when Enter is pressed (`internal/cmd/{model,prediction,deployment}/list.go`), and no flag reaches that path, so nothing could block it. It is unreachable under Pill: those three print JSON instead when stdout is not a terminal (`cmd.Flags().Changed("json") || !util.IsTTY()`), and the runner gives the program piped stdout and a null stdin, so the tables never draw and no key is ever read. (`hardware list` draws no table: it prints a plain list on a TTY and JSON otherwise. `training list`, reachable only at Admin, draws the same table and `open` on every run; see below.) If Pill ever ran the program under a pseudo-terminal, this would need a fresh look.

`training list` is left out of every listed level. At v0.8.0 it has no `--json` flag and no `IsTTY()` branch (`internal/cmd/training/list.go`): it always runs `tea.NewProgram(m).Run()`, which opens `/dev/tty` because stdin is not a terminal. Under launchd or systemd that fails at once, and from a shell it waits on the terminal until the call times out, so it can never return data to an agent. `training show <id> --json` stays at Read-only; the id comes from the member, or from `train` / `training create` output at Admin. Admin has no list, so `training list` is not refused there, but it fails the same way.

## Access levels (`tier_subcommands`)

Replicate tokens are not scoped, so each level is a list of the only subcommands it may run. Canonical names only: cobra's aliases (`models`/`m`, `predictions`/`p`, `trainings`/`t`, `d`, `hw`, `view`, `new`) are refused at the listed levels, so agents use the names below.

| Level | May run |
|---|---|
| Read-only | `account current`, `hardware list`, `model list` / `show` / `schema`, `prediction list` / `show`, `training show`, `deployments list` / `show` / `schema` |
| Standard | all of the above, plus `run`, `stream`, `prediction create` and `model run` (billed runs; `model run` is upstream's other command for `prediction create`) |
| Admin | no list: everything not blocked, adding `train` / `training create`, `model create` and `deployments create` / `update` |

Every Read-only entry was run live against the API with an invalid token. Each reached the API and exited 1 with "Unauthenticated" (not "unknown command"). So each is a real command at v0.8.0, and none of them creates anything. `run`, `stream` and `prediction create` with an invalid token exit 1 with "failed to create prediction: Authentication required", so nothing is billed.

`deployments create` / `update` with `--min-instances` above 0 keeps GPUs running, and billed, until scaled back. `deployments update` also swaps a live deployment's version or hardware, which changes what production callers get. `model create` bills nothing by itself, but `--public` lists the new model publicly under the member's name. All of these sit at Admin and in the safety notes.

## Timeouts and billing

Pill gives each call 2 minutes unless the caller passes a longer timeout, and 10 minutes at most (`EXEC_TIMEOUT_DEFAULT_MS`, `EXEC_TIMEOUT_MOST_MS`). The manifest cannot raise that ceiling. Under piped stdout, `run`, `prediction create` and `model run` wait by default and print nothing until the prediction ends. When a call times out, the node stops the process and returns only "timed out", so the prediction's id is never seen. The prediction keeps running, and billing, on Replicate, and v0.8.0 has no `prediction cancel`. The natural retry would bill a second run.

A safety note covers this: before retrying after a timeout, find the run with `replicate prediction list --json`, and give video and other slow models a longer call timeout up front. The manifest does not suggest `--no-wait`. In the non-TTY branch, a prediction whose response carries `urls.stream` is streamed to the end whatever `--no-wait` says (`internal/cmd/prediction/create.go`), so it is no reliable way to get the id back early.

## `@file` inputs

`util.ParseInputs` reads an input written `key=@path` with `os.Open(path)` and uploads it to the member's Replicate account (`CreateFileFromPath`). The model is then handed the file's URL. Live, `@/tmp/f.txt` was opened and failed only at the upload ("Invalid token"); `@/nonexistent` failed at `open`.

This is the CLI's documented way to pass images and audio, so it stays. A path is a positional value, not a flag, so `blocked_flags` could not reach it anyway. The safety notes say that an upload goes to the model's author, who may be anyone, and to upload only files the member asked to use. `{{jsonpath}}` placeholders read only the JSON piped on stdin.

## Network

`permissions.network`:

| Host | For |
|---|---|
| `api.replicate.com` | every API call, and file uploads (`/v1/files`) |
| `stream.replicate.com`, `streaming.api.replicate.com`, `*.replicate.net` | the server-sent event stream a prediction's `urls.stream` names, read when a model streams. Replicate's docs show `stream.replicate.com` and `streaming.api.replicate.com`; 2026 responses name regional hosts such as `stream-b.svc.ric2.c.replicate.net`. |

`replicate.delivery` (where outputs live) is not listed: with `--save` blocked, the CLI never downloads outputs. It prints their links.

## Advisories

- **OSV and GitHub** (`replicate/cli`, Go module `github.com/replicate/cli` @ `v0.8.0`): no repository advisories and no OSV entries. `audit-integrations.mjs` maps `dev.pill.replicate` to the Go module `github.com/replicate/cli` in `OSV_PACKAGES`, so its online run (and the daily `--fail-on-advisory` run) asks both OSV and GitHub and matches GitHub advisories naming the Go module.
- **govulncheck** (v1.11.0) at the tag:
  - Built with Go 1.27.5, which is what Homebrew's `go` bottle builds it with: **one reachable finding**, `GO-2026-6789` (`CVE-2026-100348`, `GHSA-mh7x-f8wq-4jhx`). `github.com/getkin/kin-openapi` v0.125.0 panics on a self-referential `additionalProperties` `$ref` (fixed in 0.145.0). It is reached through `openapi3.Loader.LoadFromData`, which parses each model version's OpenAPI schema for input coercion. A schema written that way makes the CLI panic and exit. It is a denial of service only: no code execution and no data exposure. Pill's runner bounds the process and reports the failure.
  - Nine more `kin-openapi` advisories and one `golang.org/x/sys` advisory are in the module graph but not reachable from the CLI's code.
  - Built with the sandbox's older Go 1.23.4, 48 standard-library findings were reachable. Homebrew builds with its current Go, so none of these apply to what Pill installs.
- The `kin-openapi` pin is upstream's: v0.8.0's `go.mod`, which only a new upstream release can move. `audit-integrations.mjs` looks up advisories for the program's own module (`github.com/replicate/cli`, in OSV and GitHub), not its Go dependencies, so this finding is recorded here. A new upstream release, or a move to a maintained client, is the fix.

## Triggers

Two polls, both on the read-only list. Neither is a webhook, and neither runs a model or bills anything. Run on the pinned program against a local stand-in for the vendor's API (2026-12-25, Linux x86_64, no account): the words below were taken, and the fields named here were in what it printed.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `prediction.status_changed` | `replicate prediction show {param:prediction} --json` | 10 s | the one prediction; watches `status` |
| `predictions.status_changed` | `replicate prediction list --json` | 30 s | `id`, in `results`; watches `status` |

- `list` takes no flag but `--json`: it prints the first page the API gives, newest first.
- **Older ones drop off.** As new ones come the oldest leave the list, each a `removed` event with only `previous`. Filter on `change` to pass those over. One that changes after it left is not seen.
- An event holds the prediction's `input`, `output` and `logs`. One past 64 KiB is passed on without them: `previous` and `current` stay, and of the rest at most the fields it may be filtered on.
- `prediction.status_changed` goes on polling after the prediction ends. Wait on it with a live subscription, which ends by itself, or turn its routine off then.
- **Run as Pill runs a trigger.** A trigger always runs in the node's own sandbox, which reaches only the hosts named here and starts only the program's own files. Run so on Linux x86_64 with a made-up sign-in (2026-12-26), both started and Replicate answered `Unauthenticated`. Not run on a Mac.

## Maintenance risk

v0.8.0 is two and a half years old (2024-06), and the repository has had no commits since 2024-09. It still works against today's API: with an invalid token, every allowlisted command reached the API and got its 401, and the request shapes are those of the current `api.replicate.com/v1`. No live run with a real token was made, since no Replicate account is available to this audit, so the first authenticated run is the member's own. The setup check (`account current --json`) proves the token on the member's machine.

## Checks

- argv only: `runtime.command` is the bare program name. Nothing runs through a shell, since `scaffold`, the one shell call, is blocked.
- No webhooks: `prediction create` takes no webhook option at v0.8.0 (`replicate-go` is passed `nil`), no listener is reachable, `permissions.public_webhook` is absent, and both triggers are outbound polls (see [Triggers](#triggers)).
- No TLS downgrades: no `*_VERIFY_SSL`, `NODE_TLS_REJECT_UNAUTHORIZED`, `*_INSECURE` or CA-override variable is set.
- Setup test: `account current --json` exits 1 on an invalid token ("Unauthenticated") and prints the account as JSON on a good one.
- No files written: `--help` of every command and every allowlisted command left `HOME` and `XDG_CONFIG_HOME` empty.
- No artificial fences: the safety notes ask for confirmation only where a call spends the member's money or sends their files to a third party.
