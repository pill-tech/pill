# Integration plugins

An integration is a tool agents use for a member: a command-line program
(`gh`, `aws`, `stripe`), a local MCP server, or a service's own hosted MCP
server. Each is a **plugin**: a folder with a `pill-plugin.json` of
`kind: "integration"`, and an icon for a built-in (optional for one of
your own). pill.dev's built-in integrations are
written in exactly this format and go through the same hub, the same setup
screens and the same checks as one a member or an agent writes. A built-in
has no private path.

> **Status.** This page and the schema are the manifest contract. The hub
> runs integrations in stages. Until a stage
> lands, validate a manifest against the schema (see
> [Conformance](#conformance-checklist)). `pill plugin test` runs channel
> packages today and takes integrations once their host ships.

| Guide | For |
|---|---|
| [integration.md](integration.md) | CLI, local MCP and remote MCP integrations (this page) |
| [place.md](place.md) | Places: sandbox providers and where work is kept |
| [channel.md](channel.md) | Messaging channels |
| [pill-plugin.schema.json](pill-plugin.schema.json) | The JSON Schema every manifest is checked against |
| [template-integration](../../plugins/template-integration/README.md) | A starter package to copy |

## The package

```
my-integration/
  pill-plugin.json     the manifest
  icon.svg             its icon: plain shapes painted none, currentColor or a literal
                       hex / rgb() colour, under 8 KiB (required of a built-in,
                       optional for your own)
  README.md            what it does and how it was audited (optional)
```

An integration ships no program of its own. The manifest says which
upstream program to install, at which version and checksum, how to run it,
how a member signs in, and what agents should know about it.

## The manifest

`pill-plugin.json`, checked against
[pill-plugin.schema.json](pill-plugin.schema.json). The manifest takes only
the fields below: any other key is refused, so a misspelt field or a
webhook setting can never slip through. Shared fields:

| Field | |
|---|---|
| `spec` | The manifest contract's version: `1`. |
| `id` | Reverse-DNS: `dev.example.acme`. Built-ins are `dev.pill.*`. At most 128 bytes; a plugin of your own (a `custom` manifest you add) is held to 64. |
| `name`, `version`, `publisher` | The tool's or the service's own name, the package's own version (not the upstream's), who made it. The version is `MAJOR.MINOR.PATCH`, then optionally a pre-release (`-rc.1`) and a build (`+build.5`), each of dotted parts of letters, digits and `-`, none of them empty; at most 128 characters in all. |
| `kind` | `integration`. |
| `built_in` | Only pill.dev's own. Believed only of what pill.dev ships. |
| `icon` | An SVG in the package, under 8 KiB. Required of a built-in. Optional for a plugin of your own: with one, threads show it beside its actions and Settings beside its name; without one, threads show the default plug icon and Settings the default puzzle icon. |
| `summary` | The line under its name in the catalog, at most 90 characters. A built-in's is held tighter (see [names](#categories-and-badges)). |
| `setup_url`, `setup_note` | The `https://` page where the member gets a key, and one line on what to fetch there. A built-in names `setup_url`, unless two or more of its `auth.providers` link pages of their own (`create_url`, or a step's `url`). A built-in with no `setup_note` and no `setup_steps` draws no setup guide: the page alone says nothing. Where `auth.providers` gives several ways in, leave `setup_note` out if each one's field hints and `create_note` say what to do, or keep it to what holds for every way and name none: it stays on screen after one is chosen. Do not count on a way's `note` for this: it is drawn where the ways are a list or a dropdown, but two or three ways with names of at most 18 characters are a switch, which shows their names alone. |
| `setup_label` | Optional: what the link to `setup_url` says, where its site does not tell what opens (a guide, not the page a key is made on): `Proxmox API token guide`, at most 40 characters, only with a `setup_url`, and no invisible characters (bidi or zero-width marks). Left out, the link says `Open` and the site. A `setup_url` that is the tool's own page, such as its GitHub repository, draws no link, label or not. Settings draws no setup guide for a plugin of your own yet. |
| `setup_steps`, `tips` | Optional setup copy, as for channels. Where the member signs in with an OAuth client of their own (`remote_mcp_oauth` with a `client_id`, or `oauth_pkce` with inputs or signed in by the hub), the sign-in sheet draws `setup_steps` as a numbered guide over the inputs: a sentence each, with what it asks for under it, a `copy` with a Copy button and a `url` as a link. `"copy": "{redirect_uri}"` is filled with the redirect address the hub sends for that sign-in; with no such step, the address stands under the guide. A `text` that ends with the address says it for whoever reads the manifest alone, and the sheet draws it once, in the row. The first step opens the page the app is made on (the first `create_url`, filled in by the choices it names, which are then asked over the guide), unless a step's `url` is that page; an input whose page a step opens is drawn with no page of its own, its `permissions` under the inputs. A profile that has signed in before draws no guide when it signs in again. |
| `permissions` | `network` (the hosts it reaches), `network_cidrs` (a built-in's alone: public address ranges it dials by address, on port 443), `files` (outside its own folders), `os_permissions` (OS permissions it needs on its node) and [`unix_sockets`](#local-sockets-permissionsunix_sockets) (a `cli` only: local daemons' sockets a call from elsewhere may connect to). The member approves these at install. `public_webhook` must be absent or `false`; no other key is taken. |

Integration fields:

| Field | |
|---|---|
| `display_name` | What a member reads, where the job is the name ("Audio & Video Converter"): at most 26 characters. Left out, `name` is read. See [names](#categories-and-badges). |
| `aliases` | Other names a person might type, as they are written ("CalDAV", "10-K"): at most 12, each at most 32 characters, never the name itself. Read by search only. |
| `about` | One whole sentence under the summary on its own page, saying what sets it apart: at most 120 characters, ending in a stop. Never shown in a row. |
| `instead` | `{ id, says }`: the integration this one is taken for. `says` stops before that one's name ("To give agents a browser of their own instead, use"), which the page adds as the link. `id` is another integration, never this one. |
| `tags` | Lowercase words for the job, to find it by. Never shown. |
| `category`, `subcategory` | Where it is listed: one of eight categories and one of its shelves (see [Categories](#categories-and-badges)). |
| `tier` | `open_source_cli`, `open_source_mcp`, `official_remote_mcp` or `custom`: what it is and how it is shown (only `custom` carries a chip; see [Badges](#categories-and-badges)). A package you or an agent write, or any third-party package, **must** use `custom`. The other three are reserved for built-ins that pill ships, and a custom package that claims one is refused when it loads. |
| `license` | The upstream's SPDX license expression: `MIT`, `Apache-2.0`, `(MIT OR Apache-2.0)`, `FSL-1.1-Apache-2.0`. A hosted server's is `LicenseRef-Proprietary-Remote-MCP`, which an open-source tier may not use. |
| `upstream_repo`, `binary_name` | The source repository (`https://`) and the program's bare name. |
| `install` | How the program is fetched. Required unless `runtime.mode` is `remote_mcp`. |
| `runtime` | How it runs. |
| `profiles` | How several accounts are kept apart. |
| `auth` | How a member signs in: one setup flow, or several ways in (see [sign-in](#setup-and-sign-in-flows)). |
| `triggers` | Events routines can watch. |
| `triggers_policy`, `triggers_none_reason` | Whether it offers triggers, said outright: see [Triggers, or why none](#triggers-or-why-none). |
| `agent_hints` | What agents are told about it. |
| `retention` | What the provider's terms let Pill keep of what it reads (see [`retention`](#retention)). Optional. |
| `provides`, `adapters` | The typed data contracts it serves a View, and how it serves each (see [`provides` and `adapters`](#provides-and-adapters)). Optional. |

An integration has no `run`, `capabilities`, `pairing`, `settings`,
`min_version`, `max_version` or `features`; those are a channel's.

### `install`

```jsonc
"install": {
  "strategy": "github_release",          // github_release | npm | uv | cargo | brew_fallback | system_binary | remote_mcp
  "version": "2.4.1",                    // one exact upstream version
  "download_urls": { "darwin_arm64": "https://...", "linux_x86_64": "https://..." },
  "sha256": { "darwin_arm64": "<64 hex>", "linux_x86_64": "<64 hex>" },
  "asset_pattern": "acme_2.4.1/bin/acme", // the program's path inside the archive
  "no_auto_update": true
}
```

`version` is one exact version: `1.2.3`, `v2.0.1` or `7.1.1-41`. `latest`,
`stable`, `*`, ranges and operators (`^ ~ < > = |`) and spaces are refused.
`npm` and `cargo` take only a strict `MAJOR.MINOR.PATCH[-pre][+build]`
(`1.2.3`, `1.2.3-rc.1`): no `v` prefix, no `1.40` (a range to npm) and no
`1.2.3.4` (a dist-tag to npm, which its publisher can move).
It is required for every strategy but `system_binary` (where it is the
version expected) and `remote_mcp`. `no_auto_update` is always `true`: a new
upstream version is a reviewed change to the manifest, never something the
program does by itself.

A node keeps each install in a folder of its own,
`installs/<id>/<version>`. `<id>` is the manifest's `id`, at most 128 bytes.
`<version>` is the pinned version, then, after a `+`, what else decides
what is installed, joined by `.` in this order (each below):

1. `<rev12>`: the first 12 characters of a `uv` pin's `git_rev`.
2. `c-<digest12>`: a `uv` install's `constraints`.
3. `e-<digest12>`: a `uv` `package_spec`'s extras (`edgartools[ai]`), as a
   set: names normalized as PEP 685 says (lower case, `-`, `_` and `.`
   alike) and sorted, so the same extras in any order or case are one
   folder, and another set is another.
4. `w-<digest12>`: a `uv` install's `with`.
5. `s`: an `npm` or `uv` install with `allow_scripts` and no `git_rev`
   (a git pin always builds with its scripts, so `<rev12>` says it).
6. `py<minor>`: every `uv` install, last: the Python it is made with
   (`py312`).

So `<version>+py312` for a plain `uv` install,
`<version>+c-<digest12>.s.py312` with constraints and scripts,
`<version>+<rev12>.c-<digest12>.e-<digest12>.w-<digest12>.py312` with all
but `s`, `<version>+s` for an `npm` install with scripts, and the version
alone for any other install. Each `<digest12>` is the first 12 lowercase hex
characters of a SHA-256 over the entries, each as its length in bytes (8
bytes, little-endian) then its bytes. The whole folder name is at most 128
bytes: a manifest whose pins would make it longer is refused. A node finds an install
already there by that folder: a release download by its program in it, a
package manager's install by its version check there as well (`uv tool list`
for a `uv` install, the package's own `package.json` for an `npm` one, else
the program's own `--version`), and by the install's own files (a `uv`
install's `constraints.txt`) being in it as given: a plain file of exactly
those bytes, never reached through a link. One missing, changed or a link is
written again and the install run again.
Built-ins that run one program (`binary_name`, else `runtime.command`) pin
the very same `install` block, and share one folder: the one of the least
manifest id among them (`nextcloud-files` and `nextcloud-talk` both install
`nextcloud-mcp-server` into `dev.pill.nextcloud-files`), so a second Connect
neither installs it again nor relinks the program. A `custom` manifest
always keeps its own folder.

A `github_release`, `npm`, `uv` or `cargo` install links its program by
name into one flat folder, `<data>/integrations/bin`, where a machine looks
for an integration's program, and its `runtime.exec_helpers`, before its
`PATH` (and where a built-in's pinned JAR is found). So a `custom` manifest
whose install links its program there may never name it as a built-in's
program is named there: its `binary_name` (else `runtime.command`) is
refused when it is a built-in's `binary_name`, `runtime.command`,
`system_binary` `package_spec` or one of its `runtime.exec_helpers`, in any
case, with or without `.exe` and trailing dots (`gh`, `GH.exe`, `gh.`),
since its install would point the built-in's runs, with the built-in's
profile and secrets, at the plugin's file. A plugin whose program another
plugin of yours already links there is refused the same way, at
`integration.plugin_check` already. A `system_binary`, `brew_fallback` or
`remote_mcp` install links nothing there and may name any program: what
Homebrew installs goes on the machine's `PATH`, which is searched only after
that folder. (A built-in `system_binary` or `brew_fallback` takes its program
from the `PATH` too. Connect checks that a `brew_fallback`'s is in a Homebrew
keg, as the table below says; the runs after it do not check again, and start
the first one on the `PATH`, whoever installed it.) So a plugin for a tool a
built-in already installs names it as a `system_binary`, or leaves it to the
built-in.

What each strategy checks:

| `strategy` | Fields | What pill checks |
|---|---|---|
| `github_release` | `download_urls`, `sha256`, `asset_pattern` and `asset_patterns` (optional) | Downloads the platform's `https://` file and checks its SHA-256 before anything runs. A mismatch is refused, not retried. Every platform in `download_urls` has a sum in `sha256`, and every sum has a download. `asset_pattern` is the program's path inside an archive: never absolute, never `..`, and never starting with `-`. It may hold placeholders, filled in per platform before the archive is read: `{version}` (the pin, as written, `v` and all), `{os}` (`darwin`, `linux`, `windows`), `{arch}` and its alias `{goarch}` (Go's CPU names, `arm64` or `amd64`, as most release archives write them: `{os}-{arch}/helm` is `darwin-arm64/helm`) and `{platform}` (pill's own target, `darwin_arm64`, `linux_x86_64`). Any other `{name}`, or a brace that is unbalanced, is refused, and the filled-in path must still be a plain path inside the archive. `asset_patterns` gives one platform its own path where its archive lays the program out differently (`{"darwin_arm64": "aws-cli/aws"}` beside `"asset_pattern": "aws/dist/aws"`): on a platform it names it replaces `asset_pattern`, under the same rules, and it names only platforms in `download_urls`. An archive is a tar, tar.gz, tar.xz, tar.zst or zip, or a macOS flat installer package (`.pkg`) of one component: only its `Payload` is unpacked, through the same checks, and its scripts are never read or run. A release with no `asset_pattern` whose program (`binary_name`) ends `.jar` is a bare JAR: put in place as it was downloaded, a regular `0644` file, never unpacked although a JAR is a zip (a JAR shipped inside an archive names its path in `asset_pattern`). A download URL carries no user name, password or spaces. A program that is a script whose `#!` line names an interpreter the node does not have (WP-CLI's `#!/usr/bin/env php`) is put in place, but its install and its check fail saying what to install (`wp-cli needs PHP installed on this machine: ...`), never `env: php: No such file or directory`. On Windows a program is found, and a bare one written, as `<binary_name>.exe`, in any case, where no path is given; one that cannot start for want of a library (Microsoft's Visual C++ runtime) is put in place, but its install fails naming what to install. |
| `npm` | `package_spec`, `allow_scripts` (optional) | Installs exactly `package_spec@version` with install scripts off unless `allow_scripts` is `true` (audited packages pill ships only: a `custom` manifest may not set it). The registry's integrity check applies; pill keeps no SHA-256 of its own. npm runs with an `.npmrc` of the install's own, never the host's `~/.npmrc` or global npmrc, so a mirror, CA file or `min-release-age` quarantine set only there is not read; the host's proxy and extra TLS roots still pass through (`HTTPS_PROXY`, `NODE_EXTRA_CA_CERTS`). |
| `uv` | `package_spec`, `allow_scripts` (optional), `constraints` (optional), `git_url` + `git_rev` (optional, together), `python` (optional) | Every uv install's environment is made with one pinned Python, `uv tool install --python 3.12` (a managed Python where the machine has none), never whatever newest Python uv finds (a 3.14 a package's wheels or startup do not support yet); `python` (`"3.13"`, a minor version, 3.11 or later) pins a newer one for a package that needs it. The pin is never older than 3.11, the first whose `PYTHONSAFEPATH` keeps a call's working folder off `sys.path`: a package that needs an older Python does not install, and one installed on an older Python before (its `pyvenv.cfg` says so) is installed again rather than reused. `package_spec` is a PyPI name with optional PEP 508 extras, `name[extra1,extra2]` (`edgartools[ai]`): no spaces, no empty or trailing extra, no extra twice (compared in lower case, with `-`, `_` and `.` alike), at most 16, and never a version, marker (`;`), URL (`@`) or path. Installs exactly `package_spec==version` (`edgartools[ai]==6.6.0`), from prebuilt wheels only unless `allow_scripts` is `true` (building from source runs the package's build code; audited packages pill ships only: a `custom` manifest may not set it). `constraints` bounds the versions of the package's dependencies: pill writes the entries, one per line, to `constraints.txt` in the version's own install folder and passes `--constraints <install_dir>/constraints.txt` before the package (`["mcp<2"]` installs with `uv tool install --no-cache --python 3.12 --no-build --constraints '<install_dir>/constraints.txt' 'inbody-api-mcp==0.1.0'`). A constraint only bounds what the package installs anyway: one naming a package it does not depend on installs nothing. Each is a PyPI name and one or more comma-separated PEP 440 comparators (`mcp<2`, `mcp>=1.0,<2`, `pydantic~=2.9.0`; `~=` takes two release segments at least), at most 16, each at most 128 characters. Never a bare name, URL (`@`), path, marker (`;`), extras or wildcard (`*`); one entry per package (names compared as PEP 503 says: give `mcp>=1.0,<2` once, not two entries), and never the package itself, which `version` already pins. uv only. The install's folder is keyed by its `constraints` too, `<id>/<version>+c-<digest12>.py<minor>`: `<digest12>` is the first 12 lowercase hex characters of the SHA-256 over the entries in their order, each as its length in bytes (8 bytes, little-endian) then its bytes. A tightened bound (a security fix in a transitive dependency) under the same `version` is a new folder, installed anew the next time a node installs it (a Connect), never found there already. So is another set of extras in `package_spec`: the folder is keyed by them as well, `<id>/<version>+e-<digest12>.py<minor>` (the same length-prefixed SHA-256, over the extras' normalized names, sorted, after `c-`), so `edgartools[ai]` is never found "there already" as plain `edgartools`; the same extras in another order or case are the same folder. With `allow_scripts` and no `git_rev`, the folder ends `s` before `py<minor>` (`<version>+s.py312`), so the same version installed with and without its build scripts never shares one. `with` installs other PyPI packages beside the package, for one its program imports but does not declare (CiteURL 12.0.4 imports `markdown`, which it never names): each a PyPI name pinned to one exact PEP 440 version (`markdown==3.11.4`), passed as `--with <entry>` after any `--constraints` and before the package (`uv tool install --no-cache --python 3.12 --no-build --with 'markdown==3.11.4' 'citeurl==12.0.4'`), wheels only as the package itself. Never a bare name, range, wildcard, extras, URL, path or marker; one entry per package (PEP 503 names), never the package itself and never a package `constraints` bounds; at most 8, each at most 128 characters. Only in audited packages pill ships (`built_in`, not `custom`): any other manifest installs only what its package declares, refused both by the manifest's checks and by the install planner. Its folder is keyed by it too, `<id>/<version>+w-<digest12>.py<minor>` (the same length-prefixed SHA-256 as `constraints`, over the entries in their order, after `c-` and `e-` and before `s`), so another pin is installed anew; `uv tool list` is still held to the package's own `version`. `scripts/audit-integrations.mjs` checks the same rules and that the integration's `AUDIT.md` says each pin as written, with its wheel's SHA-256 on the line naming the wheel. `git_url` and `git_rev` install a package that is not on PyPI from one commit of its upstream's own repository: `git_url` is a plain public `https://` address with a path (`https://github.com/chigwell/telegram-mcp.git`; no user or second ref `@`, query `?`, fragment `#`, percent-escape `%`, `+`, port, backslash, whitespace, control or non-ASCII character; each path segment is non-empty, starts with a letter, digit or `_` and holds only letters, digits, `.`, `_` and `-`, with no trailing `/`; at most 256 characters). The node itself fetches it, so it is held as an address pill is sent to: a dotted host name or a public IPv4 address, never `localhost`, a host ending `.local`, `.internal`, `.localhost` or `.home.arpa`, a single-label host or one ending in a dot, a cloud metadata name (`metadata.google.internal`, `instance-data`), an IPv6 address, an all-numeric host that is not a plain IPv4 address (`1.2.3`, `0x7f.1`), or a private, loopback, link-local, shared (`100.64.0.0/10`), documentation, benchmarking (`198.18.0.0/15`), multicast, broadcast or reserved address. `git_rev` is that commit's full SHA-1, 40 lowercase hex characters (never a branch, a tag, `HEAD` or a short SHA). They go together, with `allow_scripts: true` (uv builds a git checkout with the package's own build backend, so a wheels-only install of one cannot work and is never claimed), and only in audited packages pill ships: a `custom` manifest may not set them. Pill installs `<package_spec> @ git+<git_url>@<git_rev>` (`uv tool install --no-cache --python 3.12 'telegram-mcp @ git+https://github.com/chigwell/telegram-mcp.git@36a598f5abd11036e186bf04ba63a2981d9874d1'`), `package_spec`'s extras and `constraints` work as for a PyPI pin, and `version` is still required: it is the version `uv tool list` must show once installed. A node keeps a git-pinned install in a folder keyed by its commit as well as its version, `<id>/<version>+<rev12>.py<minor>` (the first 12 characters of `git_rev`; `<id>/<version>+<rev12>.c-<digest12>.py<minor>` with `constraints`), and checks it with `uv tool list`, which reads the version alone: a new `git_rev` under the same `version` is a new folder, installed anew the next time a node installs it (a Connect), never found there already. Still, a new commit comes with a new `version`, the upstream release tag it is, and `version` names a tag of `upstream_repo` (`v<version>` or `<version>`) whose commit is `git_rev`. `scripts/audit-integrations.mjs` checks that `git_url` is the manifest's `upstream_repo` (`.git` aside) and that its `AUDIT.md` repeats `git_rev`; online, it resolves that tag (dereferencing an annotated tag) and fails unless it is `git_rev`, looks for newer releases on the repository's GitHub Releases rather than PyPI (where the name may belong to another project), and asks OSV about the commit, never the PyPI name. |
| `cargo` | `package_spec` | Installs exactly `version` of `package_spec`, with `--locked`. Where `cargo` is rustup's and rustup has no default toolchain, the node runs the same install once more as `cargo +stable install ...`; with no `stable` toolchain either, the install says to run `rustup default stable`. |
| `brew_fallback` | `package_spec` | Homebrew installs the formula (`name` or `owner/tap/formula`) as it is now. The node then finds the program as runs will (its own installs, then its `PATH`), and refuses it unless it resolves into a Homebrew keg, `<prefix>/Cellar/<formula>/<version>/...` (`<prefix>` from `brew --prefix`): another program of that name first on the `PATH` (apt's, MacPorts') is refused by its path. The version is read from that keg, Homebrew's revision (`0.5.3_1`) left off. A homebrew-core formula (`name`) installs its current release, often newer than `version` (`qpdf` 12.4.4 where 12.4.3 is pinned), so `version` is the oldest release taken, compared part by part as numbers (`12.4.10` after `12.4.9`); its program is never asked its `--version` (`diff-pdf --version` prints its usage and exits 2). A third-party tap's formula (`owner/tap/formula`), outside homebrew-core's review, is held to `version` exactly, and its program's `--version` must say it too: a tap that moves to another release is refused until the manifest's pin is audited and bumped. There is no checksum pin: use it only where nothing else ships the tool. On a machine without Homebrew, a program already on the node's `PATH` under the manifest's program name is taken as it is, **unpinned**: its version is not checked at all, as `system_binary` with no `version` takes one; with none there, the install says to install it with the system's package manager or Homebrew. |
| `system_binary` | `package_spec` (optional) | **Unpinned.** Nothing is installed and nothing is checksummed: the program must already be on the node, at whatever version the node has. Given `version`, pill checks it is the one found. Never a package runner (`npx`, `pnpx`, `uvx`, `bunx`, `pipx`) nor a package manager (`npm`, `pnpm`, `yarn`, `yarnpkg`, `corepack`, `uv`, `pip`, `gem`, `go`): those fetch and run the newest code, or whatever package a call names (`npm exec`, `pnpm dlx`, `yarn dlx`, and any unique prefix npm takes), and pill and the schema refuse them as `command`. Run the package's own installed program instead. |
| `remote_mcp` | none | Nothing to install. Only a `remote_mcp` runtime takes it, and it takes no other field. |

**`npm` on Windows.** npm, and every program it links, is a batch file
there, and none is ever started: `cmd.exe` would read its arguments in its
own way. The node runs npm as `node.exe <npm-cli.js>`, the one beside the
`node.exe` on its `PATH`, and refuses an install whose packages' own scripts
are on. The program is the file the package's own `package.json` names in
`bin`: plain names inside the package's folder, through no link or junction,
its first line `#!/usr/bin/env node` (or `env -S node` with
`--no-deprecation` or `--no-warnings` and nothing else); anything else is not
installed. A run starts `node.exe <file>`, the manifest's and the caller's
arguments after the file, where Node.js reads no option of its own. Install
and run take the same `node.exe`, the first on the `PATH`; one Pill does not
run is refused, not passed over for the next.

Some runs are held in an AppContainer, let run that one `node.exe` besides the
package: a call from another machine, and on the PC that keeps the integration
too, its triggers (a `poll`) and a call given `input_files`. A held run that
needs the network (`permissions.network`) takes the one-time administrator
setup, `pill-node setup-windows-confinement`, and is refused without it. Three
things differ in a held run: a program that reads a child's output through a
pipe waits until the call's time is up (a child given the call's own output
runs, held as its parent is); where Node.js's own folder is not open to app
containers, the program cannot start `node.exe` again itself; and a large
package (thousands of files) adds many seconds to each call, while access to
it is given and taken back. A program that asks for the real path of its own
file (`realpathSync`, to find its root) is refused, since the folders above its
install are not open to it, and cannot run held: leave `windows` out of its
`os_support`. So is a Python program that uses `asyncio` and needs the network:
on Windows each event loop first connects to itself over `127.0.0.1`, which a
run held behind the broker cannot do (one that needs no network can), so it
never starts. On Windows Pill has uv copy a package's files rather than link
them out of its cache (`UV_LINK_MODE=copy`) and compile them as it installs
(`UV_COMPILE_BYTECODE=1`), as a held run can keep nothing it compiles; any file
uv then left with an access list of its own is made to take its folder's.

An MCP server (`stdio_mcp`) is held the same way, for its whole session, on
its own machine too, unless its manifest needs what is the machine's own (as a
[trigger](#event-triggers) is). One with `network: []` needs no setup. One
that reaches the network needs the same administrator setup, and until it is
done every session is refused with the command to run; say so in the
integration's `AUDIT.md`. A session that reaches the network keeps one of the
setup's places (six unless `--pool-size` says 4 to 8) until it ends, and
sessions together may take all but a quarter of them, rounded up (four of six),
so a call that ends by itself never waits on a session. Past that, a session idle
between calls gives its place up, and where none is idle the new one is
refused, saying so. A server on its own event stream (a trigger that stays
open) and a sign-in are still never held on Windows.

A manifest's argument that is `/dev/null`, or a flag's whole value
(`--env=/dev/null`), is given as Windows' own empty device, `\\.\NUL`.

`package_spec` is the package's bare name as its package manager knows it,
with no version and no options: `@scope/cli`, `tool`, `owner/tap/formula`.
The version is only ever `version`, so a range can never ride in on the
name. `sha256` keys are `darwin_arm64`, `darwin_x86_64`, `linux_x86_64`,
`linux_arm64` and `windows_x86_64`. A platform without a download is not
offered.

A node downloads at most 512 MiB of a `github_release` artifact and
unpacks it to at most 1 GiB in all, 512 MiB per file and 20,000 files.
An audited built-in Pill ships (`built_in`, not `custom`) whose release is
larger may raise the first two for itself alone with
`max_download_bytes` and `max_unpacked_bytes` (Lean's toolchain is over
600 MB packed and over 1 GiB unpacked). They are capped at 2 GiB and
4 GiB: the schema refuses more, and a node holds any larger ask to those.
The per-file and file-count caps never change. A `custom` manifest, or any
manifest not built in, that sets either is refused by the schema, the
manifest's checks, the hub's install planner and **Check file** alike. It
keeps the defaults.

### `runtime`

```jsonc
"runtime": {
  "mode": "cli",                          // cli | stdio_mcp | remote_mcp
  "command": "acme",                      // or "remote_mcp_url": "https://..." for remote_mcp
  "args": ["--no-color"],
  "env_overrides": { "ACME_TELEMETRY": "off", "ACME_NO_UPDATE_CHECK": "1" },
  "blocked_subcommands": [["update"], ["listen"]],
  "blocked_flags": [
    { "flag": "--insecure" },             // never, on any call
    { "subcommand": ["sync"], "flag": "--webhook" }
  ],
  "os_support": ["macos", "linux"],
  "execution_locality": "any_node",       // any_node | macos_node_only | local_host_only | hub_direct
  "requires_socket_gate": false,
  "capability_tiers": ["read_only", "standard", "admin"],
  "proxy_allowed": true
}
```

- `cli` runs the program once per call. `stdio_mcp` keeps a local MCP
  server running over stdio. `remote_mcp` talks to `remote_mcp_url`.
  A `stdio_mcp` server's sessions run in its host's OS sandbox behind its
  own egress proxy, unless it is `local_host_only` or `macos_node_only`,
  or declares `permissions.files` or `permissions.os_permissions` (what
  it reads is the host's own, which the sandbox denies): then it runs as
  the host's own runs do. Either way a thread elsewhere reaches it through
  the host by default, until its connection's owner turns that off. If it
  ends before it answers, the error carries the last of what it printed
  on stderr, scrubbed of its secrets and the host's folders.
- `command` is a bare program name (`acme`) or `./path` in the package
  (`./bin/acme`), with no `..` or `.` segments, `\`, spaces or control
  characters. It is never:
  - a shell: `sh`, `bash`, `zsh`, `fish`, `dash`, `ash`, `ksh`, `csh`,
    `tcsh`, `cmd`, `powershell`, `pwsh`, ...;
  - a launcher that runs whatever its arguments name: `env`, `npx`,
    `pnpx`, `bunx`, `uvx`, `pipx`, `xargs`, `nohup`, `timeout`, `nice`,
    `sudo`, `doas`, `script`, `open`, `launchctl`, `osascript`, ...;
  - a TypeScript or JavaScript runner: `tsx`, `ts-node`, `ts-node-esm`,
    `ts-node-script`, `ts-node-cwd`, `ts-node-transpile-only`,
    `ts-script`, `esno`, `esmo`, `babel-node`, `ts-node-dev`, `tsnd`,
    `vite-node`. They read `tsconfig.json` or their own config from the
    working folder, so even a pinned script doesn't pin what runs. Ship
    built JavaScript and run it with `node` (`["./dist/main.js"]`);
  - a runner that keeps reading its own options, or more scripts, after a
    pinned one: `R`, `erl`, `jshell`, `kotlin`, `kotlinr`, `scala`,
    `scala-cli`. A call's words could still reach `-e`, `-eval` or
    `--file` code. Ship a native build, a Java source file run with
    `java` (JDK 11+), or an `Rscript`/`escript` script;
  - one of the JDK's other launchers and tools: `javaw` (Windows'
    windowed `java`, with the same options), `jrunscript` and `jjs`
    (script engines that take `-e` and `-f`), and `jdb` (starts any class
    it is given). Only `java` itself runs a pinned JAR
    (`["-jar", "./<name>.jar"]`);
  - a package manager: `npm`, `pnpm`, `yarn`, `yarnpkg`, `corepack`, `uv`,
    `pip`, `gem`, `go`. Each fetches, builds or runs whatever package or
    module a call names (`npm exec`, `npm x`, `pnpm dlx`, `yarn dlx`,
    `corepack <manager>`, `uv run`, `pip install`, `gem exec`,
    `go run <module>@latest`, and any unique prefix of an npm command),
    which no `blocked_subcommands` list closes. Run the package's own
    installed program instead;
  - a script a shell runs: `.sh`, `.bat`, `.cmd`, `.ps1`, `.vbs`,
    `.command`, `.scpt`.

  Names match in any case, with or without `.exe` or a version suffix,
  written straight on (`bash5`, `python3.12`) or after a hyphen when it
  starts with a digit (`node-20`, `guile-3.0`, `bash-5.2`), and `PWSH.EXE`
  is `pwsh`. A hyphen without a digit after it is part of the name
  (`scala-cli`). The schema lists them all under `$defs/unsafe_program`.
- An interpreter (`node`, `python3`, `ruby`, `deno`, `bun`, `java`, ...)
  may be the `command` only when `args` starts with its script in the
  package (`["./main.js"]`), `["-m", "<module>"]` for Python, or
  `["-jar", "./<name>.jar"]` for Java, so a call can never pass it `-e`,
  `-c` or `--eval` code. That module is never one of the standard-library
  or bundled runners (`runpy`, `pdb`, `timeit`, `pip`, `inspect`, ...),
  which run, import or open whatever a call names. Java's `-jar` and its
  JAR are the very first words: no JVM flag before them (`-cp`,
  `-classpath`, `-javaagent:`, `-agentlib:`, `-D...`, `-X...`, an
  `@argfile`), a path inside the package (never `..` or absolute) to a
  file whose name ends `.jar` (any case) with a name before it, and every
  word after the JAR is the JAR's own. `CLASSPATH`, `JAVA_TOOL_OPTIONS`,
  `_JAVA_OPTIONS`, `JDK_JAVA_OPTIONS`, `IBM_JAVA_OPTIONS`,
  `OPENJ9_JAVA_OPTIONS`, `JAVA_HOME` (the `java` macOS's `/usr/bin/java`
  runs) and `JAVA_LIBRARY_PATH` (native libraries ahead on
  `java.library.path`) may never be set. A plugin of your own finds its
  JAR in its package as it finds a script; a built-in runs the JAR its
  `github_release` install put in place (`binary_name` the JAR's file name,
  `["-jar", "./<binary_name>"]`), by its real path inside Pill's installs
  folder, and a run held in its sandbox reads only that version's install
  folder. Until that JAR is installed the integration is not installed on
  the machine, whether or not `java` is on its `PATH`.
  pill checks this when the manifest loads; the schema lists them under
  `$defs/interpreter`. The script is always run from the package by its
  absolute path, never looked up in the working folder, and the
  interpreter is told to skip what it would read from there or from the
  user. A plugin of your own finds its script in the folder of its
  `pill-plugin.json`, on the machine that keeps that file: that machine
  checks the folder still holds that plugin's `pill-plugin.json` and runs
  the script by its real path, never through a link out of the folder; a
  run held in its sandbox reads the folder and never writes to it. The
  interpreter is the one on the machine's `PATH`, run as the real file
  its links lead to: a virtualenv's `python3` link runs the base Python
  without the venv, and a version manager's shim (`volta-shim`, `mise`)
  is no stand-in for the interpreter. The skipping flags are the program's own: pill adds them only when the
  program it runs is that interpreter by name (as given or once links are
  followed), never because `command` says so, so a native program is never
  handed them. `deno` runs `run --no-config` (no `deno.json` or import map
  from the working folder), Python runs a script with `-s` (no user
  site-packages) and `-m` with `-I` (the working folder and `PYTHON*`
  variables ignored), and `Rscript` runs with
  `--no-init-file --no-environ` (no `.Rprofile`, `~/.Renviron` or
  `R_LIBS_USER` from it). What `deno` downloads and what `bun` installs for
  a script by itself is kept in the run's own cache, and a run on this
  machine has none of what a call from elsewhere left in one (**Its cache**,
  under [Profiles](#profiles)). Some still read the working folder whatever pill
  passes: `bun` loads `bunfig.toml` (its `preload` runs before the
  script); `lua`/`luajit` look for modules in `./?.lua` and `./?.so`
  (LuaJIT and Lua 5.1 first, Lua 5.2 and later last); `java`'s default
  class path is `.` (never read under `-jar`, which takes classes from the
  JAR and its manifest's `Class-Path` alone), and on macOS and Windows
  HotSpot puts `.` on `java.library.path` too, `-jar` or not, so a JAR's
  `System.loadLibrary` that finds nothing in its own folders can load a
  library an earlier run wrote into the profile's folder (a run held in
  its sandbox starts in a fresh folder of its own, never the profile's);
  PHP's default `include_path` starts with `.`; and
  `irb` reads `./.irbrc`. Prefer a native build for those.
- `args` never ends with a flag that takes a value (`["--format"]`). The
  program would read the call's first word as that flag's value and its
  second word as the subcommand, but pill checks the call's words as a
  fresh start after `args`, so that second word is never taken for a
  subcommand: with `["--format"]`, a call of `json listen` runs `listen`
  past a `["listen"]` block. Write the flag in one word (`--format=json`).
  The same holds for a trailing `--`: a CLI built on cobra with
  `TraverseChildren` (docker) reads it as a flag that takes the next word,
  so `"args": ["--"]` with a call of `x listen` runs `listen`.
- `blocked_flags` lists flags a call may never pass: `{"flag": "--insecure"}`
  on every call, or `{"subcommand": ["sync"], "flag": "--webhook"}` only
  when the call runs `sync`. A flag `args` pins is the manifest's own and
  is never refused, so `"args": ["--api-url=https://api.figma.com/v1"]`
  with `{"flag": "--api-url"}` runs, and a call passing its own
  `--api-url` is refused. See [blocked flags](#security-and-packaging-rules).
  `tier` scopes one to a level and those below it: `{"subcommand":
  ["spend-request", "retrieve"], "flag": "--include", "tier":
  "read_only"}` (Stripe Link) lets a read-only caller retrieve a spend
  request's status and never its card, while a standard one may pass
  `--include`. Left out, the flag is blocked at every level; `tier` is
  `read_only` or `standard` (never `admin`: leave it out), a level
  `capability_tiers` offers with one above it. The hub holds a call to the
  entries of its level and sends the node only those, which it checks
  again; a flag `profiles.arg_bindings` fills is blocked at every level.
  The flags pill passes itself are blocked at every level without being
  listed: `profiles.config_dir_flag`, `profiles.profile_flag` and every
  flag `tier_runtime` pins at any level. So a caller's second `--store
  personal` never re-points wacli at another profile's folder, and a
  caller's `--mode=write` never turns a level's pinned `--mode=read` back
  off. Only the exact declared name is blocked (any ASCII case for a long
  flag, and that name cut at its first line terminator, `\n`, `\r`,
  `U+2028` or `U+2029`, as a `yargs` CLI reads `--sandbox\u2028x`;
  exactly for a one-letter one; a multi-line value such as `--body=a\nb`
  is never read). A long flag's name ends at `=` or at a `:`, unless the
  entry holds a `:` itself: `aliyun` and some Go and .NET parsers attach a
  value with a colon, so `--process-command:sh`, `--CONFIG-PATH:x.json`
  and `-config-path:x` are refused by `{"flag": "--process-command"}`,
  `{"flag": "--config-path"}` and `{"flag": "-config-path"}`, while
  `--region:cn-hangzhou` or `--ref:owner:branch` run where no entry names
  them; a one-letter flag's cluster is read up to `=` as before (`-L:x`
  passes `-L`). Anything else still runs: a short alias (Vercel's `-Q`),
  another spelling (Neon's `--configDir`, Go's single-dash `-store` for
  `--store`) or an abbreviation the tool's parser accepts (argparse's
  `--sto`) still needs its own `blocked_flags` entry.
- `output_redaction` scrubs what pill finds itself from everything any run
  gives back (its output and errors, a probe's, a trigger's), beside the
  profile's kept values, before it leaves the hosting machine:
  `{"presets": ["payment_card"]}` puts a card's number (under `number`,
  `card_number`, `cardNumber` or `pan`, Luhn or not; or anywhere as 13 to
  19 digits, alone or grouped by single spaces or `-`, that pass Luhn and
  are no part of a word, never 13 starting with `1`, a time in
  milliseconds; a JSON escape such as `\n` or an ANSI colour sequence
  before them is no part of a word) and its security code (under `cvc`,
  `cvv`, `cvv2`, `cid`, `security_code` or `card_code`, followed by `:`,
  `=`, `|` or a line end within a few quotes, escapes and spaces: JSON,
  escaped JSON, YAML, `key=value`, a Markdown table row or heading) as
  `[redacted]`, keeping `last4`, the
  expiry, amounts, ids and digests; a bare JSON number goes as the string
  `"[redacted]"`, and a match inside a JSON string is never quoted again,
  so JSON still reads. It reads text, not every layout a program could
  print: a second line of defence, never a reason to print a card. `patterns` (at most 8, each at most
  512 bytes, compiling, never matching nothing) are the manifest's own,
  each match put as `[redacted]`. Output is read 256 bytes past its cap
  where it is redacted, so a number across the cap is scrubbed whole, and
  what a cut left of one is dropped. It needs a node that says
  `integration_runtime_v3`: the hub never sends a redacted run to an older
  one, which would hand the number back. Only for a program run per call
  (`cli`): a `stdio_mcp` server's tool calls are not scrubbed by it, so it
  is refused there, as on `remote_mcp`.
- `blocked_arg_prefixes` lists value prefixes no word of a call may start
  with (`["|", "http://", "https://"]`), for a program that reads a file
  name as a command or an address. One split by a tab or a line break, or
  spelled with percent-escapes (`%68ttp://`), is refused too. See [blocked value prefixes](#security-and-packaging-rules).
- `tier_blocked_arg_prefixes` (a `cli` only) lists more of them that hold
  up to a level: `[{"prefix": "@", "tier": "read_only"}]` refuses an
  `@<file>` word at read-only alone, for a program that puts the file's
  text in place of the word (the Azure CLI), so no rule on a call's words
  is passed in a file, and a standard caller still hands it `@params.json`.
- `blocked_arg_substrings` (a `cli` only) lists substrings no word of a
  call may hold anywhere (`["${"]`), for a program that expands a value
  mid-word (the Stripe CLI's `x${.env:KEY}`), where no prefix rule sees
  it. One split by a tab or a line break, or spelled with percent-escapes,
  is refused too. See [blocked substrings](#security-and-packaging-rules).
- `blocked_unquoted_names` (a `cli` only) lists names no word of a call may
  hold once the program has taken out its own quoting (`["data:"]`), for a
  program that unquotes a value itself (FFmpeg's filtergraph reads `d\ata:`
  as `data:`). See [blocked unquoted names](#security-and-packaging-rules).
- `blocked_flag_value_suffixes` (a `cli` only) lists flag values no call
  may pass ending in a suffix (`{"flag": "-t", "suffix": "lua",
  "strip_after": ["+", "-"]}`), for a program that picks what to run from
  how a flag's value ends (Pandoc's no-dot Lua writer, `-t ./wlua`). See
  [blocked flag value suffixes](#security-and-packaging-rules).
- `blocked_flag_value_substrings` (a `cli` only) lists what a flag's value
  may not hold (`{"subcommand": ["ad", "user", "show"], "flag": "--id",
  "substrings": ["/", "?", "%", ".."]}`), for a program that writes the
  value into an address as typed (the Azure CLI). `tier` holds one up to a
  level, as for `blocked_flags`. See
  [blocked flag value substrings](#security-and-packaging-rules).
- `flag_value_hosts` (a `cli` only) lists flags whose value is an address
  the program sends the sign-in to, and the only hosts it may name
  (`{"subcommand": ["keyvault", "secret"], "flag": "--id", "hosts":
  ["*.vault.azure.net"]}`). `tier` as above. See
  [flag value hosts](#security-and-packaging-rules).
- `block_dotted_flags: true` refuses every dotted flag in a call
  (`--sandbox.x=1`, `-s.x`), for a CLI whose parser nests dotted names
  (`yargs`, `minimist`, `cac`, `meow`). See
  [dotted flags](#security-and-packaging-rules).
- `normalize_blocked_flags: true` (`false` when left out) also matches a
  call's flags against the long `blocked_flags` entries by normalized
  name (accents folded, punctuation dropped, any case), so `--allowNet`,
  `--allow_net`, `--allow.net`, `--_allow-net`, `--àllow-net` and
  `--allow-net\u2028x` are refused where `--allow-net` is, and `--L`
  where `-L` is; the name ends at `=`, `:` or a line terminator, so
  `--allowNet:x` is refused too. Held by the plugin runner, the hub and
  the hosting node alike, on every run. See
  [flag spellings](#security-and-packaging-rules).
- `argparse_clusters: true` (`false` when left out) also matches a call's
  single-dash words against the one-letter `blocked_flags` entries after
  `=`, as older Python `argparse` reads them (`-m=b` is `-m -b` on
  CPython before 3.11.9 and 3.12.0 to 3.12.2). Held by the plugin
  runner, the hub and the hosting node alike, on every run. See
  [older argparse clusters](#security-and-packaging-rules).
- `block_bare_env_vars: true` (`false` when left out) refuses a bare
  variable in a call from another machine or a sandbox (`$HOME`,
  `--in=$AWS_CONFIG_FILE`, `-d$HOME`, `$HOME.bak`), not only one before a
  separator (`$HOME/x`, always refused there), for a program that expands
  its own path arguments (Himalaya, Beancount). The hub checks it before it
  sends the call and the node again; `$50`, `^foo$` and `{"$gt": 5}` still
  pass, and a run on the caller's own machine is never held to it. Never on
  `remote_mcp`. A word naming a variable the run sets to `""` is refused
  too, so only unset variables are left to the program, and it
  assumes the program never empties one: an unset variable is an error
  that stops the run (Himalaya's `shellexpand`), or is left as written
  (Beancount's `os.path.expandvars`). Either way a mid-word `.$UNSET.`
  never turns into `..`. A program that expands an unset variable to `""`
  instead (Go's `os.ExpandEnv`, plain GNU `envsubst`) needs `"$"` in
  `blocked_arg_substrings` as well: every variable the run does not hand
  it is unset, so any `.$ANY.` turns into `..`. `"${"` and each variable
  prefix it reads are enough only for a program that expands a fixed set
  of names (`envsubst '$A $B'`); `block_bare_env_vars` alone covers
  neither.
- `block_coder_paths: true` (`false` when left out) refuses, in a call
  from another machine or a sandbox, a single-colon scheme or coder aimed
  at a host path (`text:/etc/passwd`, `text://etc/passwd`,
  `8BIM:/etc/passwd`, `concat:a.ts|/etc/passwd`, nested
  `ephemeral:text:/x`, or one after a long flag's `:`), and with it any
  `scheme://` address, for a program that opens one itself and reaches no
  host (FFmpeg, ImageMagick). Whatever precedes it, any `:` or quote
  (`'`, `"`) before a host path is refused too (`subfile,|start|0||:/x`,
  `movie=cache\:/x`, `filename='/x'`, `--/a:/b`), and so is a host path
  spelled with percent-escapes (`%2Fetc%2Fpasswd`, `--css=%2E%2E/x`,
  `file%3A%2Fx`, `%252Fx`), for a program that decodes a file's name
  before it opens it (Pandoc); `a%2Fb`, `report%201.md`, `%Y/%m/%d` and
  `frame_%04d.png` pass. A folder named by the frame number `%0d` or `%1d`,
  each also an escaped control character, is refused at a path's start
  (`%1d/x.png`): write `./%1d/x.png` or `%d/x.png`. A `..` or
  a `concat:` split by quotes or backslashes is read whole (`.\./x`,
  `movie='.'./x`, `concat\:a.ts|/etc/passwd`), for a program that takes
  them out before it opens a file (FFmpeg's filtergraph), and a `..` ends at
  the `,`, `;` or `[` that ends a filter's value too (`fontsdir=..,null`).
  Checked like `block_bare_env_vars`; `12:30:00`, `chr1:100-200`, `-c:a:0` and
  `concat:a.ts|b.ts` still pass. Left off, a search's `path:/src` passes.
  Never on `remote_mcp`, and never with `triggers`: a manifest that sets it
  and declares a trigger is refused (a trigger runs its program unattended
  on words a service sends back).
- `block_ffmpeg_paths: true` (`false` when left out) is for FFmpeg alone and
  needs `block_coder_paths: true`: a call from another machine or a sandbox
  is held to FFmpeg's own argument syntax too. Refused besides: a host path
  after a `:` and blanks, which FFmpeg drops
  (`metadata=print:k:v:same_str:1: ../x`), after a `|` or a `]`
  (`a.wav|/x`, `[f=wav]../x`), or after any blank in a word naming
  `sendcmd`; that filter reading its commands from a file
  (`sendcmd=f=c.txt`), where no check sees them; a `..` before a blank (`v:0,name:.. v:1`), an HLS variant's name
  that is empty or dots alone, or holds a `/`, a `:` or a `\` (`v:0,name:./x`,
  `v:0,name:`), and a folder of dots and `%v` alone (`.%v/s.ts`); the option
  `pattern_type` (the image reader's `glob` matches `..` with `.?`) and the
  option `strftime` (macOS writes `%/` in a file's name as `/`); and the `tee`
  output (`-f tee`, `[f=tee]`, `tee:`).
  Quoting is passed over; `[0:v][1:v]overlay=10:10` and
  `pan=stereo|c0=c0|c1=c1` pass. Left off, `note: /x` passes. Never on
  `remote_mcp`.
- `non_path_flags` (a `cli` only) names flags whose value is never a path,
  an in-memory filter or template: `{"flag": "--jq"}` on every call, or
  `{"subcommand": ["api"], "flag": "--template"}` only when the call's
  words start with exactly those words, no flag before them (`gh pr list`,
  never `gh -R o/r pr list`). Each flag is a long flag's whole name
  (`--jq`) or one short letter or digit (`-q`). In a call from another
  machine or a sandbox, such a value (the next word, `--jq=<v>`, `-q<v>`
  or `-q=<v>`, never a cluster's `-Fq=<v>`) passes the heuristics that would
  read a jq filter or Go template as a host path: `"total=\($t)"` is not
  split at `=`, `-q.a//"-"` is not read as a short-option cluster. It is
  still refused a `..` component, a `scheme://` address on the host, a
  `file:/` or `fileb:/` anywhere in it, any case (AWS's shorthand
  `Key=Name,Values@=file://notes.txt` loads a file mid-value), or a
  start, or what follows any `@` in it, at `/`, `\`, `~`, `file:`, a
  rooted drive or a variable that expands into a path (and a coder path
  under `block_coder_paths`), so `gist create -d --jq /etc/passwd` and
  `api -F --jq=@/etc/passwd` are refused. Off a Windows host, a jq
  interpolation `\(` at such a start, or just past `://`, is no `\` path
  (`"https://\(.full_name)@\(.default_branch)"` passes); on a Windows host,
  where a leading `\` roots a path, it is refused. A next word starting
  with `-` is held to the full check (`api -X --jq --input=/etc/passwd`);
  an attached short value is also read past a leading `=` or `:`
  (`-q=/etc/passwd` is refused); and from a standalone `--` anywhere on,
  a flag's value place included (`--jq -- ...`), every word is, but for the
  positional words a `non_path_positionals` rule (below) still holds for.
  Checked on the hub and again on the node; a hub or node from before it
  holds every word to the full check.
  Never name a flag that reads a file anywhere it is accepted
  (`gh pr create --template` reads a template file: GitHub scopes its
  `--template` to `api` and its read subcommands). Never on `remote_mcp`
  or `stdio_mcp`.
  A rule under a `subcommand` may say two more things, each left out when
  `false`, and never read on a rule without one (the manifest check refuses
  it, and the hub and node ignore it):
  `"allow_leading_slash": true`, its value may start with one `/`, a remote
  resource's hierarchical key rather than a file
  (`{"subcommand": ["ssm", "get-parameter"], "flag": "--name",
  "allow_leading_slash": true}` passes `--name /app/dev/db-url`; IAM's
  `--path-prefix /`). Only the value's own first character: never after
  leading whitespace, never `//` or `/\`, never after an `@` in it; and
  such a value is still refused a `..` component (`/app/../etc/passwd`), a `~`
  after a `/`, and a variable that expands into a path anywhere in it
  (`/a/$HOME`). `"multiple": true`, the flag takes every next word up to
  the first one starting with `-`, as argparse's `nargs='+'` does
  (`ssm get-parameters --names /a /b --region ap-south-1`), each read as
  its value; the word that ends the list (`--region`, `--cli-input-json`,
  `--`) is read as any word is, and an attached `--names=/a` takes that one
  value alone (`--names=/a /b` refuses `/b`).
  A hub or node from before these reads neither: it holds a leading-`/`
  value and a list's extra values to the stricter check, but reads a
  single shorthand value (`--parameter-filters Key@=file://x`) plainly.
  That value is refused before dispatch by the new hub, the only one to
  plan a manifest naming these. AWS names them for its Parameter Store,
  CloudWatch Logs, IAM and Secrets Manager keys, and plain rules for the
  script `ssm send-command --parameters` hands a remote machine and for
  inline JSON and template payloads (`ecs run-task --overrides`,
  `cloudformation create-stack --template-body`)
  (`plugins/integrations/aws/AUDIT.md`).
- `non_path_positionals` (a `cli` only) names subcommands whose positional
  words are never a path, such as a search's query:
  `{"subcommand": ["search", "code"], "allow_leading_slash": true,
  "value_flags": ["--owner", "--limit", "-L"]}` passes
  `gh search code /tx/info --owner octo` in a call from another machine or a
  sandbox. `subcommand` is required, and the call's words must start with
  exactly it, no flag before it. Such a word is read as a `non_path_flags`
  value is, `allow_leading_slash` included: `..`, `//`, `~`, `@/`-files, a
  `file:/` anywhere and variables that expand into a path are still refused.
  `value_flags` lists the subcommand's flags that always take one value, so
  the check knows which words are positional. It relaxes none of their
  values (`--owner /etc/passwd` is refused), and must never list a switch or
  a flag whose value is optional. After a flag that neither it nor
  `non_path_flags` names (`--web`, `-wL`; a long one with its value attached,
  `--name=x`, is fine), or a separate value that itself starts with `-`,
  every later positional word is held to the full check (a `non_path_flags`
  value keeps its own reading: `--web --jq a=/x`). So is a word starting with
  `-` after a standalone `--`, and every word after a `--` in a flag's value
  place. It is only for a CLI whose flags take at most one value each, as
  Go's `pflag` reads them. Never use it where a flag takes two values or a
  list (Click's `nargs=2`, a yargs array: in `--pair a b`, `b` would read as
  positional), nor where long names take a single dash (Go's `flag`:
  `-input` would read as `-i` with `nput` attached). List each value flag
  once and name each subcommand once, none the start of another (`search`
  beside `search code`): the manifest check refuses rules that would merge
  (a plugin kept before that was checked still loads, its rules read as they
  were).
  Checked on the hub and again on the node; a hub or node from before
  it holds every word to the full check. Never name a subcommand that opens
  a file its positional words name (`gh gist create`). Never on `remote_mcp`
  or `stdio_mcp`.
- `exec_helpers` (a `cli` only) names the helper programs a call from
  elsewhere may run besides its own, each a bare name (`["node"]`:
  a Node-based CLI runs Node as a child). At most 8, each once, and never
  a shell, a launcher (`env`, `sudo`, `xargs`), a remote shell (`ssh`), a
  network client (`curl`), version control, a container or database shell,
  the desktop's opener, a package manager (`npm`, `pnpx`, `yarnpkg`,
  `corepack`, `pip`, `cargo`) or the Keychain's tool. The hosting node
  finds each on its `PATH` and lets the run execute that file, its `#!`
  interpreter and loader and the folder it was installed in (a Homebrew
  keg, an npm package), never a shared `bin` whole. A helper that is a
  script whose `#!` line runs a shell or a launcher (`#!/bin/sh`,
  `#!/usr/bin/env bash`) refuses the call, and so does one that is the same
  file as `env` (`coreutils` or BusyBox under another name); a machine from
  before it is told to update, never sent the call.
  `pill-printenv` is Pill's own: it prints the one variable it is given,
  and is found beside `pill-node` alone, never on the `PATH`. Name it when a
  seed template reads a secret through `{{secret_env_helper}}`
  (`profiles.seed_files`, below); the run is let that one file, never the
  folder it is in.
  See [what a call from elsewhere runs](#where-it-runs-nodes-sandboxes-and-the-hub).
- `egress_ports` (a `cli` only) names the ports a call from elsewhere may
  connect to besides 443, for a tool that speaks a protocol of its own over
  TLS. At most 8, each once:

  ```json
  "egress_ports": [
    { "port": 993, "security": "tls" },
    { "port": 587, "security": "smtp_starttls" },
    { "port_field": "smtp_port", "security": "smtp_starttls" }
  ]
  ```

  `port` is 465, 587, 993, 995, or 1024 and up; never 25 or 80, and 443
  needs no entry. `port_field` is the port a profile gives beside a `host`
  field, by its `port.name`. `security` says how the connection is held to
  TLS: `tls` from its first byte; `smtp_starttls` after SMTP's own exchange
  (the greeting, one `EHLO`, `STARTTLS`) and nothing else, all of it and the
  ClientHello within 30 seconds. The check is that TLS starts with a
  ClientHello whose `server_name` is the host asked for, as on 443: a tool
  that speaks a plain protocol, or sends no `server_name`, is cut off with
  nothing of it sent on. The hosts stay those of
  `permissions.network` and the profile's own. A profile whose own port may
  not be named is refused from elsewhere and still runs on its own machine;
  a machine from before `egress_ports` is told to update, never
  sent the call. The tool must honor `HTTPS_PROXY` or `ALL_PROXY` for that
  protocol.
- `working_folder_envs` (a `cli` only) names variables Pill points at the
  folders a run may open files in, for a CLI that keeps itself to the
  folders a variable lists and otherwise to `$HOME` and the temporary
  folder alone (`["SAFE_DOCX_ALLOWED_ROOTS"]` for safe-docx). Pill gives
  every run its own `HOME` on Linux and Windows and its own `TMPDIR`
  everywhere, so without it such a tool refuses the member's files. A call
  from a thread on the hosting machine gets the thread's own working
  folder (the one its `output_file` is written in; a chat started with no
  folder its own in Pill's state), by its real path, and the run's own
  folder. A folder that is not one on that machine yet, or lies in Pill's
  own state or a folder that holds secrets, is left out and the run's own
  stands alone; a call from another machine, a cloud sandbox or an Isolated
  VM, or one given `input_files`, gets the run's own folder alone. Joined the OS's way (`:`, `;` on
  Windows). At most 4, each once, never a variable Pill reserves or
  isolates (none a secret may not go in, `TMPDIR`, `TMP`, `TEMP` or
  `USERPROFILE`), a search path ending `PATH`, nor one the manifest sets elsewhere
  (a profile, secret, override, way in or level variable). It widens only the
  tool's own limit, never Pill's: the run's level still holds what it may
  do there. A machine from before it sets none, and the tool keeps its own
  default.
- `open_source_cli` integrations run as `cli`, `open_source_mcp` as
  `stdio_mcp`, `official_remote_mcp` as `remote_mcp`. `custom` may be any.
- **A remote MCP** is always `hub_direct`, and only a remote MCP is: the hub
  calls the hosted server itself and never runs a program for it. So it has
  no `command`, `args`, `env_overrides`, `blocked_subcommands`,
  `blocked_flags`, `blocked_arg_prefixes`, `tier_blocked_arg_prefixes`, `blocked_arg_substrings`, `blocked_unquoted_names`, `blocked_flag_value_suffixes`, `blocked_flag_value_substrings`, `flag_value_hosts`, `block_dotted_flags`, `normalize_blocked_flags`, `argparse_clusters`, `block_bare_env_vars`, `block_coder_paths`, `block_ffmpeg_paths`, `non_path_flags`, `non_path_positionals`, `requires_socket_gate`,
  `output_redaction`, `allow_read_only_stdin`, `deny_stdin`, `run_folder`, `remote_browser`, `allow_input_files`, `blocked_input_files`, `working_folder_envs`, program `install` or `triggers`, and it signs in with `remote_mcp_oauth`,
  with an API key (`api_key_guided`, sent as `auth.remote_mcp_api_key`
  says) or not at all (`none`). Its `remote_mcp_url` may name a `select`
  field of the way in, whole or by a `vars` part, for a vendor that runs
  one server per region (`https://books.zohomcp.{region.tld}/mcp/message`),
  or one `text` field as a company's subdomain
  (`https://{subdomain}.example.com/mcp`).
  Where its ways in send a key with `auth.remote_mcp_api_key.allow_custom_host:
  true`, its one `remote_mcp_url` may instead name the member's own server:
  a required `url` field, or a `host` field (with its `port`), right after
  `https://`. See [hosted MCP servers](#hosted-mcp-servers).
- `execution_locality`: `any_node` runs on any node it is set up on.
  `macos_node_only` needs a macOS node (iMessage), and its `os_support`
  is exactly `["macos"]`. `local_host_only` stays on the node it is set up on
  (Docker, Tailscale). `requires_socket_gate` marks a tool that reaches a
  local daemon's socket; each project is granted it on its own.
- `proxy_allowed`: read for older manifests only. Every integration is
  reachable from other nodes and sandboxes through the hub by default,
  whatever this says or its `execution_locality`; only a connection's
  owner turns it off for theirs in Settings. A call from elsewhere still
  runs on the machine that keeps it, held as its runtime says.
- `per_machine`: whether a profile belongs to one machine (its browser,
  its network, its socket, its Messages), so setup asks which machine and
  each machine has profiles of its own. Left out, it is `true` for
  `local_host_only` and `false` otherwise; iMessage says it outright. It
  is not `profiles.multi_profile`, which says whether there may be more
  than one profile at all: Your Browser is both (one profile per paired
  browser, each on its machine), Tailscale is per machine with one
  profile on each.
- `capability_tiers`: the tiers a project grant can carry for it
  (`read_only`, `standard`, `admin`). See [Project access](#project-access).
- `tier_subcommands`: per level, the only subcommands a caller at that
  level may run, each a list of words as in `blocked_subcommands`:
  `{ "read_only": [["status"], ["tab", "list"], ["snapshot"]] }`. A level
  left out has no list, and runs anything not blocked. A level listed
  refuses everything it does not list. The call must start with one of
  the prefixes, word for word, at its very first word: no flag of any
  kind may come before the subcommand (not `-v`, `--flag=value`, `-p=a`,
  `--` or `-`), since a CLI may read the words after any flag as its
  values (`--pair=a status listen` runs `listen` under click `nargs=2`).
  Global flags go after the subcommand. A higher listed level allows all a lower one does, and
  nothing listed may be blocked. The hub enforces it; it is how
  Read-only stays read-only on a tool that can also act (Your Browser).
  It holds callers' words: a manifest's own trigger commands are held to
  the levels offered, not to a level's list.
  A CLI signed in as the member (`device_code`, `oauth_pkce`,
  `browser_session`, `qr_code`), opening the member's vault
  (`session_vault`) or using this machine's own permission
  (`local_permission`) that offers `read_only` needs this list, or its
  tool's own switch in `tier_runtime`: it can do all the member can, so
  nothing else holds Read-only. So does one that signs in to nothing
  (`none`) and can change something of the member's: Docker, Helm, WP-CLI,
  NotesMD and marimo list their reads. So does one whose key may be a full
  one, as Pill cannot tell (Alibaba Cloud, Resend), unless the manifest
  says so in `auth.permissions.read_only`. A tool with too little that only
  reads offers no `read_only` at all (Agent Browser, Baku, OpenTofu,
  Playwright, vdirsyncer). Run each listed command before listing it: a
  flag may still write a file, start a program or print a secret on it, and
  is then kept from Read-only in `blocked_flags` with
  `"tier": "read_only"`.
- `allow_read_only_stdin` (a `cli` only): a call held to `read_only` may
  pipe its own standard input (`integration_exec`'s `stdin`). Left out
  (`false`), a read-only call given any `stdin`, an empty one included, is
  refused on the hub before any machine is asked, and again on the hosting
  node: a tool reading a script, a query or a request body from its
  standard input would act on words no `tier_subcommands.read_only` prefix
  ever saw. The level is the one the call runs at: its grant, its
  profile's own level, or `read_only` when `proxy_max_tier` holds a call
  from elsewhere down to it. Set it only for a CLI whose read-only
  subcommands read their input as data (Betterleaks' `stdin` and
  `redact` scan or scrub it); `true` needs `capability_tiers` to offer
  `read_only` when it names levels. Never on a `stdio_mcp` or `remote_mcp`.
- `deny_stdin` (a `cli` only): no call may pipe its own standard input, at
  any level. The hub refuses a call given any `stdin`, an empty one
  included, before any machine is asked, and the hosting node refuses it
  again; the integration's own setup steps are not held to it. Set it for a
  CLI that reads stdin as more than data, where piped text names files or
  commands no word of the call shows (ImageMagick's `mvg:-` and
  `-script -`, Tesseract's image list, Mustang's prompts for a file to
  write). A CLI that reads arguments from a file or stdin named by a word
  (`@args.txt`, `@-`) needs `blocked_arg_prefixes` too. Never with
  `allow_read_only_stdin: true`, nor on a `stdio_mcp` or `remote_mcp`.
- `run_folder` (a `cli` only, and only an audited built-in Pill ships):
  where an agent's run starts. Left out, it starts in an empty folder made
  for it alone and removed as it ends, so a relative file is not found and
  one the tool makes there is lost: an example that names a file needs its
  full path. `thread` starts it in the calling thread's own folder on the
  thread's own machine, or in the one inside it the call names
  (`integration_exec`'s `folder`): for a tool that works on the files beside
  it (Bruno runs only at a collection's root). `thread_or_profile` also
  starts a call from another machine or a sandbox in a folder the profile
  keeps from one such call to the next, for a tool whose own store is where
  it starts (MLflow's `mlflow.db`). A program reads what it finds where it
  starts, so name it only where AUDIT.md shows the tool runs nothing and
  sends nothing on such a file's word. The one exception is a tool whose
  whole work is to do what those files say: Bruno sends the requests of the
  collection it is started in (their scripts stay in its safe sandbox), and
  its AUDIT.md says so. The node follows the folder's links
  and refuses one that leads out of the thread's own, or into the folder
  Pill keeps integrations in. A thread that may write no files, and a
  Windows machine, start it in an empty folder as ever. It needs a node
  that says `integration_run_folder`; to an older one the run is sent
  without a folder, and a call that names one is told to update it. Never
  with `allow_input_files`.
- `remote_browser` (a `cli` only, and only an audited built-in Pill ships):
  a call from another machine or a sandbox drives a browser held on the
  hosting node, in a sandbox made for one. Every other such call opens no
  socket of its own, runs no program but its own and ends with it; a browser
  needs each of those, so this one is kept between calls, ends when it is
  closed or left alone, and is held to its own files, its own sockets and the
  public web: 80 and 443, by name, never a private, loopback, link-local or
  tailnet address, nor one of the machine's own networks, whatever
  `permissions.network` names. Never beside triggers, `config_dir_scope`
  `per_machine`, `isolation` `keychain_namespace`, `os_permissions`,
  `run_folder`, `allow_input_files` or `network_cidrs`: a call that drives a
  held browser is given no files. It needs a node that says
  `integration_remote_browser` (macOS, or Linux 6.12 or later with
  unprivileged user namespaces), which holds only the integrations it knows; the hub sends such
  a call to no other. It says nothing of the machine's own runs.
- `allow_input_files` (a `cli` only): a call may give its run files
  (`integration_exec`'s `input_files`), put in the folder it starts in.
  Left out (`false`), a call given any is refused on the hub before one is
  read, and again on the hosting node. That folder is otherwise empty, and
  much rests on it: a tool that runs a configuration file it finds there,
  or expands an argument from one (Azure's `@file`, ImageMagick's
  `policy.xml`), would undo every block above. Set it only for a CLI whose
  work is files (Cloudflare deploys a build), once you have looked at what
  it reads from its working folder by itself, and at every flag that names
  a file it then runs. A call given any runs in the OS's own sandbox as one
  from elsewhere does, on the machine that keeps the integration too: it
  names no path of that machine's, reaches only `permissions.network`, and
  starts no shell, package manager or other program but its own and its
  `exec_helpers`. A machine that cannot hold it there refuses the files.
  `proxy_max_tier` does not apply to it there. `true` needs `capability_tiers` to offer a level
  above `read_only` when it names levels: a read-only call is given none,
  nor is one with a secret lease or one that waits on a member's approval,
  since both are given for its words. Never with `run_folder`: a run given
  files starts in the folder they are put in, so a call that names a
  `folder` too is refused, and the hosting node refuses a run sent both.
  Never with `remote_browser`, which the hub and the hosting node hold too.
  Never on a `stdio_mcp` or `remote_mcp`.
- `blocked_input_files` (with `allow_input_files: true`): files no call may
  give its run, at most 64, any letters' case and never a wildcard. A bare
  name (`cloudflare.config.ts`) is blocked at any depth; a path from `/`
  (`/package.json`) at the top of the run's folder alone. Either blocks a
  folder of that name with all it holds. The hub and the hosting node both
  hold it. No run is ever given `.git`, `.npmrc`, `.yarnrc`, `.yarnrc.yml`,
  `bunfig.toml`, `.env`, `.env.*` or `.envrc`, at any depth: leave those out.
- `tier_tools`: per level, the only tools of an MCP server a grant at
  that level may list and call, by name:
  `{ "read_only": ["search", "fetch"], "standard": ["search", "fetch", "create_page"] }`.
  The hub holds it at every level, on the server's own machine too (a
  `stdio_mcp` server whose level is listed is reached through the hub
  there). A level left out is held to the next level up that lists its
  tools, so `read_only` stays within `standard` within `admin`; one with
  no level listed above it is held by whatever else holds it (tool
  annotations or scopes at Read-only, nothing more at Standard or Admin).
  At Read-only, a write or a tool the server annotates
  `destructiveHint: true` stays refused wherever tool annotations
  (`tool_annotations`, the default), `both`, an API key or a `read_only`
  list here hold the grant: `read_only` here takes the place of tool
  annotations as the list of reads (never a destructive one), and a
  `standard` list alone never lets such a grant call a write. Under
  `read_only_enforcement` `oauth_scopes` alone, with no `read_only` list,
  the hub holds the names to the ceiling and the sign-in's verified
  Read-only scopes hold the rest, on the server. A `stdio_mcp` server's
  setup check (`test_mcp_tool`) is still run by its hosting machine only
  when the server annotates the tool `readOnlyHint: true`, whatever
  `read_only` here names. Each level listed is one
  `capability_tiers` offers and names 1 to 256 tools, each once (1 to 128
  letters, digits, `_`, `-` or `.`), and every tool a lower listed level
  names. Only for `remote_mcp` (one server, never `remote_mcp_servers`,
  whose servers may share a tool's name) or `stdio_mcp`, with
  `capability_tiers`. Read-only tools are said in one place: here, or an
  API key's `auth.remote_mcp_api_key.read_only_tools` (which `standard`
  and `admin` here then name too). Every way's `test_mcp_tool`, and every
  `mcp_poll` trigger's `tool_name`, is one a Read-only grant may call
  under it. A trigger's tool that `read_only` here names needs no
  `readOnlyHint: true` from its server
  ([Polling an MCP tool](#polling-an-mcp-tool-mcp_poll)); one only
  `standard` or `admin` names does. The lists hold the calls Pill makes
  itself too, at Standard, so `standard` (or `admin`, where `standard` is
  left out) names the tools it needs: what stops a metered session (Run
  Cloud's `stop_simulator`), and what it reads to check a call against its
  approval (PandaDoc's `documents_details_get`).
- `proxy_max_tier`: the highest level a call from another machine or a
  sandbox runs at, whatever its grant (`read_only`, `standard` or `admin`).
  The hub holds the grant down to it before it reads `tier_subcommands`,
  never lifts it; calls on the machine that keeps it, and its triggers,
  keep their grant. Only for a `cli`, at a level
  `capability_tiers` offers, and with a `tier_subcommands` list for it and
  every offered level below it, so a held call runs only what is listed
  whatever scopes its token holds (GitLab: `read_only`, so a token with the
  `api` scope is never rotated from elsewhere).
- `tier_runtime`: per level, the long flags (`args`) and variables (`env`)
  pill pins on an agent's run at that level, so the tool's own switch
  holds the level, not the agent's good faith:
  `{ "read_only": { "env": { "WACLI_READONLY": "1" } } }` (wacli) or
  `{ "read_only": { "args": ["--mode=read"] } }` for a tool whose switch
  is a flag. Prefer the tool's variable where it has one: no word of the
  caller's can unset it. The
  flags go after the profile's own flag, ahead of every word of the
  caller's, so they are global flags the tool reads before its
  subcommand; each is one `--name` or `--name=value` word, never a short
  flag or a subcommand. The variables are set beside `env_overrides`,
  never one it, a profile, a secret, the isolation or the telemetry
  baseline sets; values are plain (letters, digits, `. _ , : + -`). At
  most 8 of each per level. A run whose caller's level is unknown takes
  the lowest level offered. A caller may never pass a flag any level
  pins. Never on the host's own setup steps (sign-in, tests), which are
  no level's. Needs `capability_tiers`. A `stdio_mcp` server is started
  once for many calls, so the hub hosts it once more for each level that
  pins something, and gives a thread the one for its level:
  `{ "read_only": { "args": ["--read-only"] } }` (Microsoft 365). A
  Read-only call is held to the tools the server lists as read-only all
  the same. A level that pins nothing shares the server with no pins.

### Local sockets: `permissions.unix_sockets`

A `cli` that talks to a daemon on its machine over a Unix socket finds the
socket by itself on that machine. A call from elsewhere runs in the OS's
sandbox, which refuses every local socket, so such a tool says its daemon is
not running. Name the socket and the call may connect to it:

```json
"permissions": { "unix_sockets": ["~/.daemon/app.sock", "/var/run/app.sock"] }
```

- For a `cli` alone, built-in or your own. At most 8, each once, each at most
  256 bytes. Never with `runtime.remote_browser`.
- Each is one exact path: `/` absolute and in a folder, or `~/` in the home of
  the person the node runs as (never `~name/`). No pattern, variable, quote,
  bracket, control character, `//`, `.`, `..` or `/` at its end. Not `~/` with
  `profiles.isolate_home`, whose runs have another home; an absolute path
  may stand beside it.
- **macOS alone.** Seatbelt lets the call connect out to those exact paths,
  and look them up. It cannot read or list the socket's folder, reach another
  socket or file beside it, or make a hard link. Linux and Windows sandboxes
  cannot name one socket: the hub never sends such a call there, and says to
  use the integration from a thread on that machine. A Mac from before
  this is told to update.
- **The socket is its own.** The call is refused, never run with one left
  out, where the path is a link or a hard link, or a file or a folder; where
  it is in Pill's own data, by any name; or where the node has no home for a
  `~/` one. A path with nothing there yet is let by, and the tool says its
  daemon is down as it would on its machine.
- The machine's own runs are not held in the sandbox: they need no entry and
  read none. Two are held there as a call from elsewhere is, and need it: a
  call given `input_files`, and a trigger's run held in the sandbox. On Linux
  and Windows such a run is refused, so make the call without `input_files`.
- The daemon answers outside the sandbox. Name one only where every call the
  integration's levels allow is one an agent elsewhere may ask of it; an
  agent's ask to add the plugin names each under **Local sockets**, and an
  update that adds, removes or changes one says so under `unix_sockets`.

### The environment a program gets

Each variable is set by the first of these that names it:

1. **The profile's isolation and secret variables**: its own XDG folders,
   `config_dir_env`, `profile_env_var`, `extra_dir_envs`, Git's global
   config (`GIT_CONFIG_GLOBAL`, an empty file of that run's alone and not
   in the folder it works in, so a tool's `git` never reads or writes the
   person's or takes one from a repository it clones, and nothing it sets
   there is kept for the next run), each field's `env` with the profile's own value, and each
   secret's `env` (for a `kind: "file"` secret, the path to a `0600` file
   made for that run alone and removed when it ends).
2. **pill's zero-telemetry baseline**: `DO_NOT_TRACK=1`,
   `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`.
3. **`env_overrides`**: the tool's own telemetry and update-check opt-outs.
4. **A short safe list inherited from the node**: `PATH`, `HOME`, `USER`,
   `LANG`, `TZ`, `TMPDIR` and the TLS certificate variables. Nothing else
   from the node's environment reaches the program. (`HOME` is the
   profile's own folder on Linux and Windows, and on macOS too with
   `profiles.isolate_home`.) On Windows also where the system is
   (`SYSTEMROOT`, which looking up any host name needs, `WINDIR`,
   `SYSTEMDRIVE`, `PROGRAMDATA`, `PROGRAMFILES`, `PATHEXT`, `COMSPEC`);
   `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP` and `TMP`, which
   programs there read in place of `HOME` and `TMPDIR`, are the profile's
   own folders, never the person's.

So an override can never move a profile's folders, replace a secret or turn
telemetry back on.

**Names.** Every variable a manifest names (`env_overrides`, secret `env`
names, `config_dir_env`, `profile_env_var`, `vault.session_env`,
`oauth.token_env` and a place's `secrets`) is upper-case ASCII (`^[A-Z_][A-Z0-9_]*$`). None may be
a variable that changes what program runs or loads, where its traffic goes,
which certificates it trusts, or where a profile lives:

- **Programs and loaders:** `PATH`, `PATHEXT`, `COMSPEC`, `PSMODULEPATH`
  (where PowerShell loads modules from), `IFS`, `SHELL`, `BASH_ENV`, `ENV`,
  `ZDOTDIR`, `PS4`, `PROMPT_COMMAND`, `BASH_FUNC_*`, `LD_*`, `DYLD_*`,
  `GCONV_PATH`, `BROWSER`, `GH_BROWSER`, `LESS`, `LESSOPEN`, `LESSCLOSE`.
- **Runtimes:** `NODE_OPTIONS`, `NODE_PATH`, `PYTHONSTARTUP`, `PYTHONPATH`,
  `PYTHONHOME`, `PYTHONUSERBASE`, `PERL5OPT`, `PERL5LIB`, `PERLLIB`,
  `RUBYOPT`, `RUBYLIB`, `JAVA_TOOL_OPTIONS`, `_JAVA_OPTIONS`,
  `JDK_JAVA_OPTIONS`, `CLASSPATH`, `IBM_JAVA_OPTIONS`,
  `OPENJ9_JAVA_OPTIONS`, `JAVA_HOME`, `JAVA_LIBRARY_PATH`, `GHCRTS`,
  `DOTNET_STARTUP_HOOKS`, `LUA_INIT`, `LUA_INIT_*`,
  `LUA_PATH`, `LUA_PATH_*`, `LUA_CPATH`, `LUA_CPATH_*`,
  `ELECTRON_RUN_AS_NODE`, `BUN_BE_BUN`,
  `BUN_OPTIONS`, `BUN_INSPECT`, `BUN_INSPECT_*`, `NPM_CONFIG_*`, and where
  one keeps the code it runs later: `DENO_DIR`, `BUN_INSTALL`,
  `BUN_INSTALL_CACHE_DIR`, `BUN_INSTALL_GLOBAL_DIR`, `BUN_INSTALL_BIN`,
  `BUN_CONFIG_*`, `BUN_RUNTIME_TRANSPILER_CACHE_PATH`, `NODE_COMPILE_CACHE`,
  `PYTHONPYCACHEPREFIX`.
  (`BUN_BE_BUN=1` turns any Bun-compiled standalone CLI into a full `bun`,
  so not even an opt-out value may set it; `BUN_INSPECT` and
  `BUN_INSPECT_*`, `BUN_INSPECT_PRELOAD` among them, open Bun's debugger or
  load code before the program. `GHCRTS` feeds a GHC program, hledger or
  pandoc, runtime options such as `-S<file>`, which write a file even
  behind a pinned `--RTS`.)
- **Git:** `GIT_SSH`, `GIT_SSH_COMMAND`, `GIT_ASKPASS`, `SSH_ASKPASS`,
  `GIT_EXEC_PATH`, `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`,
  `GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_*`, `GIT_CONFIG_VALUE_*`,
  `GIT_CONFIG_PARAMETERS`, `GIT_EXTERNAL_DIFF`, `GIT_PROXY_COMMAND`,
  `GIT_TEMPLATE_DIR`, `GIT_SSL_CAINFO`, `GIT_SSL_CAPATH`.
- **Network and certificates:** `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY`,
  `NO_PROXY`, `NODE_EXTRA_CA_CERTS`, `SSL_CERT_FILE`, `SSL_CERT_DIR`,
  `REQUESTS_CA_BUNDLE`, `CURL_CA_BUNDLE`, `LOCALDOMAIN`, `HOSTALIASES`,
  `RES_OPTIONS`, `NODE_USE_ENV_PROXY`, `GRPC_DEFAULT_SSL_ROOTS_FILE_PATH`,
  `OPENSSL_CONF`, `OPENSSL_MODULES`, `OPENSSL_ENGINES`,
  `TELEGRAM_PROXY_*`, `SHOPIFY_HTTP_PROXY`, `SHOPIFY_HTTPS_PROXY`,
  `SHOPIFY_NO_PROXY`.
- **TLS downgrades:** `NODE_TLS_REJECT_UNAUTHORIZED`, `GIT_SSL_NO_VERIFY`,
  `VAULT_SKIP_VERIFY`, `BAO_SKIP_VERIFY`,
  `CLOUDSDK_AUTH_DISABLE_SSL_VALIDATION`,
  `AZURE_CLI_DISABLE_CONNECTION_VERIFICATION`, `PYTHONHTTPSVERIFY`, and any
  name containing `SKIP_VERIFY`, `NO_VERIFY`, `TLS_REJECT_UNAUTHORIZED`,
  `DISABLE_SSL`, `INSECURE`, `SKIP_TLS_VERIFY`, `SSL_VERIFY`, `TLS_VERIFY`,
  `VERIFY_SSL`, `STRICT_SSL` or `CHECK_CERTIFICATE`
  (`RCLONE_NO_CHECK_CERTIFICATE`, `YARN_ENABLE_STRICT_SSL`), and any name
  containing `SSLKEYLOG`, which writes TLS session keys to a file.
- **Checksum and import guards:** `GOSUMDB`, `PYTHONSAFEPATH`,
  `PYTHONNOUSERSITE` (pill sets it itself wherever `HOME` is the profile's). The node
  sets `PYTHONSAFEPATH=1` itself on every call from another machine or a
  sandbox, so Python 3.11 and later never put the call's working folder
  first on `sys.path`: a `yaml.py` a caller downloads there is never
  imported by a Python CLI run as `python -m` (`az` on `-o yaml`). Not set
  on this machine's own calls or an owner's steps (a local notebook run by
  `jupyter-nbconvert --execute` keeps importing the helper modules beside
  it), nor for a `custom` plugin's own `python3 ./script.py`, whose
  script's folder is its package (never the working folder) and whose
  sibling modules it imports from there. `uv` installs onto a pinned Python 3.11 or
  later for the same reason (`--python 3.12`, or a manifest's `python`,
  never older than 3.11), and the node holds it
  there: a uv tool whose `tools/<tool>/pyvenv.cfg` names an older Python
  (one installed before the floor, or one uv put on a machine's own 3.10)
  is never reused or linked, its tools are cleared and installed again,
  and until it is a call from elsewhere to it is refused.
- **Profiles:** `HOME`, `XDG_*`.
- **Kept by pill-node:** what the node keeps as the person's own or loads
  code from, and what it sets itself on every run, refused even when
  emptied: bare `EDITOR`, `VISUAL`, `PAGER`, `USER`, `LOGNAME`,
  `GEM_HOME`, `GEM_PATH`, `CLASSPATH`, `PILL_THREAD_ID`, Windows' own
  `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `HOMEDRIVE`, `HOMEPATH`,
  `TEMP`, `TMP`, `SYSTEMROOT`, `WINDIR`, `SYSTEMDRIVE`, `PROGRAMDATA` and
  `PROGRAMFILES` (on every system: one manifest runs on all), and every
  name starting `GIT_CONFIG` or `BUN_INSPECT`. A tool's own `*PAGER`,
  `*EDITOR` or `*VISUAL` (`AWS_PAGER`) is not one of these; see **Values**.
- **Folders pill-node isolates:** `TMPDIR` and `BAKU_RUNTIME_DIR`, which
  the node points into the profile's own folder on every run. Only a
  profile's `config_dir_env` may name one (Blender's `BAKU_RUNTIME_DIR`);
  anywhere else it is refused.

These are pill-node's own check at every run (`env_reserved`), which
`pill-plugin` validates a manifest against: a manifest naming one is
refused before it is installed, never quietly overridden. A secret,
profile or vault variable also may not be one of the baseline variables
above, which pill always sets itself; an `env_overrides` entry may only
repeat one (see **Values**).

**Values.** `env_overrides` switch things off; they never configure. A value
is one of `""`, `0`, `1`, `true`, `false`, `on`, `off`, `yes`, `no`,
`never`, `none`, `disabled` or `auto`, in any case. A `*PAGER`, `*EDITOR` or
`*VISUAL` override may only be empty (`"AWS_PAGER": ""`), which turns the
pager off; bare `PAGER`, `EDITOR` and `VISUAL` are the person's own and
never set, not even empty: `"EDITOR": ""` is refused, and a tool that
reads its own (`GIT_EDITOR`, `GH_PAGER`) is emptied by that name instead.
A baseline variable may only be repeated as `1` (`"DO_NOT_TRACK": "1"`),
or said as its equal `true` where the tool reads it so (Heroku's
`"DISABLE_TELEMETRY": "true"`, kept as said); never weakened to `0`,
`false` or `""`. Two exact pairs are allowed beyond these
(`PINNED_ENV_OVERRIDES`): `"FERN_CLI_CREDENTIAL_STORE": "file"`, which
keeps Fern-generated CLIs (ElevenLabs) off the macOS Keychain and Windows
Credential Manager, and `"MS365_MCP_TOOL_DEFINITION_BUDGET": "2048"`, which
keeps Microsoft 365's list of tools within what the hub keeps of one.

### `profiles`

```jsonc
"profiles": { "multi_profile": true, "isolation": "config_dir_flag", "config_dir_flag": "--config-dir", "default_profile": "default" }
```

`isolation` is how one profile is kept from another:

| `isolation` | pill gives each profile |
|---|---|
| `xdg_env` | its own `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME` and `XDG_STATE_HOME`, and `config_dir_env` if named (`GH_CONFIG_DIR`) |
| `config_dir_flag` | its own folder, passed with `config_dir_flag` |
| `profile_flag` | the tool's own profile, passed with `profile_flag` (`--profile`) |
| `keychain_namespace` | its own namespace in the OS keystore, named in `profile_env_var` |
| `oauth_token_set` | its own OAuth tokens: in a folder named in `profile_env_var` for a program, or kept by the hub for a remote MCP |

A flag that ends in `=` takes its value in the same word
(`--config-dir=<folder>`). `default_profile` names the first profile set up.

**Its cache.** Whatever the `isolation`, a program's `XDG_CACHE_HOME`, and the
`DENO_DIR` in it, is one of two. A call from elsewhere has the profile's own
`cache` folder, which it may write (or its run's own, where the node keeps the
tool's calls out of the profile). A run on this machine, and every sign-in,
check or setup step, has another, kept beside the profiles where no call from
elsewhere reads or writes: a runtime runs code from its cache without looking
at it again. Each lasts from one run to the next and goes with the profile. So
a tool downloads what it caches once for each, and nothing one caches is there
for the other: keep what both need (a sign-in, a setting) in the config or
data folder. Of Pill's own law readers' two the node carries when each source
was last asked from one to the other before a run, and nothing else. There is
nothing to ask for in a manifest.

`isolate_home` (`true` or `false`, left out `false`) gives each profile a
`HOME` of its own on macOS too: its own `0700` `home` folder, as every
profile has on Linux. Left out, macOS keeps the person's `HOME`, where it
finds `~/Library` and the login Keychain. Ask for it for a tool that keeps
state under `~` whatever its XDG folders say (Contabo's `cntb` caches its
token in `~/.cache/cntb`), which on a Mac would be shared by every profile
and the person's own use of it, and which the sandbox a call from elsewhere
runs in would not let it write:

```jsonc
"profiles": { "multi_profile": true, "isolation": "xdg_env", "isolate_home": true }
```

It is for a `cli`, or a built-in's `stdio_mcp` server (WHOOP's reads its
sign-in from `~/.whoop-mcp` and nowhere else; Telegram's keeps its session
locks in `~/.local/state`). A plugin's own `stdio_mcp` server that asks for it
is refused, and so is a `remote_mcp`, which runs no program. So is one that
also has any of these:

- `profiles.isolation` `keychain_namespace`
- `profiles.config_dir_scope` `per_machine`
- `runtime.execution_locality` `macos_node_only`
- `permissions.os_permissions` that names any
- `os_permissions` of a way in (`auth.os_permissions`,
  `auth.providers[].os_permissions`)

Nothing else is checked: leave it out for any other tool that needs the
login Keychain or `~/Library`. It needs a node that says
`integration_isolate_home`, or a Linux one; an older Mac is never sent the
run, nor a call of the server. The one exception is the owner's Telegram
sign-out: it only removes the kept session, launching no program and touching
no `$HOME`, so an older Mac can still sign out.

`config_dir_scope` says whose that config folder is: each profile's own
(`per_profile`, left out), or one per machine that every profile there
shares (`per_machine`, which needs `runtime.per_machine`). The second is
for a tool that runs one service per machine and tells its profiles apart
itself: Your Browser's `bsk` service listens on port 52800 unless it is
started with another (`daemon start`, which agents may not run), so each
machine runs one, and each profile is one browser paired with it.

`session_scope_env` names a variable set to a name no other profile has,
for such a service that keeps each caller's session under the name it gives:

```jsonc
"session_scope_env": "BSK_SCOPE"
```

It is `pill.<integration id>.<profile>`, and on an agent's call its thread's
id after it, so a call that names no session finds its own thread's, never
another profile's or another thread's. A thread that means another's names
the session. It is for a `cli` alone, and a variable no one else owns: not
pill's, not a secret's, a field's, a folder's, a file's or an override. Block
any flag that says the name instead (`bsk`'s `--scope`) in
`runtime.blocked_flags`.

`extra_dir_envs` points more variables at folders of the profile's own,
by a relative path under it, made `0700` before every run:

```jsonc
"extra_dir_envs": { "EDGAR_CACHE_DIR": "cache/edgar" }
```

`cache`, and what is in it, is the run's cache (**Its cache**, above): on a
run on this machine, in the one no call from elsewhere reaches.

A path is at most eight plain parts (letters, digits, `.`, `_`, `-`), none
only dots, never from `/` or `~`. A variable is one no one else owns: not
pill's (`HOME`, `TMPDIR`, the telemetry baseline), not a secret's, a
field's or the profile's own.

`file_envs` points variables at files of the profile's own, for a tool
that takes a file's path rather than a folder's:

```jsonc
"file_envs": { "LINK_AUTH_FILE": "link-cli/session.json" }
```

The file's folders are made `0700` before every run, never through a
link; the file itself is the tool's to write, and pill never makes it,
empty or otherwise. A file that is a link or a folder refuses the run.
Its path follows `extra_dir_envs`' rules, is never one of the profile's
own files or folders nor named `secrets.json`, and is never a file or
folder another `file_envs` or `extra_dir_envs` entry names, holds or sits
in; its variable is one no one else owns, an `extra_dir_envs` one or an
override included, and no `seed_files` path equals, holds or sits in it.
At most 16. Removing a profile removes its folder, the file in it too. It needs a node that says `integration_runtime_v3`.

`arg_bindings` fills an argument from the profile's own value on an
agent's call, right after the subcommand it names:

```jsonc
"arg_bindings": [{ "subcommand": ["session", "start"], "flag": "--browser", "field": "browser_id" }]
```

Your Browser keeps each profile's paired browser (`browser_id`, with
`browser_app` and `browser_name`) in the profile's fields, so an agent's
`session start` always opens in that profile's own browser. The flag must
be one `runtime.blocked_flags` keeps from callers on that subcommand (a
caller never names another profile's), the subcommand one agents may run,
and the value a plain id (letters, digits, `.`, `_`, `:`, `-`), never a
secret. `unless_flag` leaves the binding out when the caller gives that
flag a value (`"unless_flag": "--session"`: a session it names already has
its browser); one given none (`--session=`, `--session ""`) names nothing,
so the argument is still bound, and it stays bound for the flag in another
case (`--SESSION`). Leave `unless_flag` out where the CLI takes both flags and
checks one against the other, as `bsk open` does: the call is then held to
the profile's value too. A profile with no value kept is refused a
call that would be bound. At most 16. The host's own setup steps are never
bound.

`seed_files` writes non-secret files into the profile's folder before its
first run: a tool's telemetry-off config, or a config file rendered from
the profile's own values.

```jsonc
"seed_files": [
  { "path": "config/configstore/cli-m365-config.json", "content": "{\"disableTelemetry\":true}", "overwrite": true },
  { "path": "config/himalaya/config.toml", "mode": "template", "content": "[accounts.main]\nemail = \"{{field.email}}\"\n" }
]
```

`mode` is `static` (left out: written as it is, nothing read in it) or
`template`, whose `{{...}}` placeholders are filled first: `{{profile}}`,
`{{profile_dir}}`, `{{config_dir}}`, `{{data_dir}}`, `{{cache_dir}}`,
`{{state_dir}}`, `{{secret_env_helper}}`, `{{field.<key>}}` and
`{{preset.<key>}}`, each once, in
one pass (a value holding `{...}` is never read again). `{{cache_dir}}` is the
profile's own `cache` folder on every run, one on this machine too, so a call
from elsewhere may write it: never point a tool at it for code it keeps. A field or preset
may end `|trim_end_slash`, which drops the `/` at its value's end, so
`{{field.server|trim_end_slash}}/remote.php/dav/` never holds `//`; no
other modifier is taken. `{{#if field.<key>}}...{{/if}}` keeps what it
holds only where that field's value is not blank (an optional address's
own section); blocks do not nest, and one not closed is refused. A
placeholder naming a secret, or one not listed, is refused, and so is a
value holding a control character: a seeded file never holds a secret.

**A config that reads its secret from a program.** Many tools take a command
in place of a password (`password.command = [...]`). Write
`{{secret_env_helper}}` as that program and the secret's variable as its one
argument:

```toml
password.command = ["{{secret_env_helper}}", "EXAMPLE_PASSWORD"]
```

The hosting machine fills in the absolute path of Pill's own `pill-printenv`,
which prints that variable and starts nothing. Keep it inside double quotes,
in a TOML or JSON string: `\` and `"` in the path are escaped for one. Use it
only where the tool runs a list of words, never a shell line, and name
`pill-printenv` in `runtime.exec_helpers`, written just so: a manifest that
does not is refused, and so is a `stdio_mcp` one, which names no helpers. On a machine whose Pill has no `pill-printenv` yet the hub writes the
system's `printenv` in both places.

**A template quotes nothing.** Each value is written exactly as the member
typed it, whatever the file's syntax, so `"` or a bracket in one could end
its string and add a setting. Every field written with `{{field.<key>}}` is
therefore a `select`, a port, or has a `pattern` that refuses what the
file's syntax gives a meaning (for a quoted string at least `"` and `\`);
one without is refused.

`overwrite: true` writes the file again before every run (a switch kept off); left out, it is
written once and then left as the tool keeps it. Each file is written
`0600` through a new file moved into place, so a link planted at its name
is replaced, never followed; a folder on its way that is a link refuses
the run. At most 16 files of 64 KiB each, each path once (but for
`providers`, below), never `secrets.json` or one of the profile's own
folders.

A file may be for some ways in alone, and a variable may point at it:

```jsonc
"seed_files": [
  { "path": "config/vdirsyncer/config", "env": "VDIRSYNCER_CONFIG", "providers": ["icloud", "fastmail"], "mode": "template", "overwrite": true, "content": "..." },
  { "path": "config/vdirsyncer/config", "env": "VDIRSYNCER_CONFIG", "providers": ["nextcloud"], "mode": "template", "overwrite": true, "content": "..." }
]
```

`providers` lists the `auth.providers` it is written for; left out, every
way. Its placeholders name those ways' fields and presets alone, and where
it lists several, only what each of them gives (as a field or a preset).
Two files
share a `path` only where each lists its ways and none is in both, so a
profile only ever gets one of them. `env` is set to the file's own path on
the runs it is written for: a variable under `extra_dir_envs`' rules, no
one else's, shared by two files only at the same `path` for different ways
in. A profile that has not chosen its way in gets neither the files nor the
variables of any one way. (The plugin crate's own runner,
`resolve_profile_env`, is told no way in: it sets every such variable, each
to its one path.)

A profile of an integration with `seed_files` stays one account's, since
what the tool keeps in its folder was made for that account. Once set, its
way in is never changed or cleared, nor is a value written into those files
that is required, a `url` or an `email`: the member adds a new profile. A
value not given yet may be added, and a secret replaced.

`secret_config_file` is for a tool that reads its credentials from a
config file alone, never from its environment (Contabo's `cntb`, whose
viper keeps hyphens in the variables it would read). The hosting machine
writes the file for each run from the profile's kept secrets and its
non-secret values, and puts its path after `flag`:

```jsonc
"profiles": {
  "multi_profile": true,
  "isolation": "xdg_env",
  "secret_config_file": {
    "flag": "--config",
    "format": "yaml",
    "entries": {
      "oauth2-clientid": { "field": "client_id" },
      "oauth2-client-secret": { "secret": "client_secret" },
      "oauth2-user": { "field": "api_user" },
      "oauth2-password": { "secret": "api_password" }
    }
  }
},
"runtime": { "blocked_flags": [{ "flag": "--config" }] }
```

Every run, an agent's call and the owner's own sign-in check alike, then
runs `cntb --config <file> get instances -o json`, the file reading:

```yaml
"oauth2-client-secret": "<kept on this machine>"
"oauth2-clientid": "INT-1234567"
"oauth2-password": "<kept on this machine>"
"oauth2-user": "ops@example.com"
```

- `entries` maps 1 to 32 flat keys (letters, digits, `_`, `-`; no dots,
  slashes or spaces, no two the same in any case) to a text secret of
  `auth.secrets` by `name` (at least one) or a field, port or preset of
  `auth`. A field with no value yet is left out.
- `format` is `yaml` (left out), `json` or `toml`. YAML writes every key
  and value double-quoted, so a password such as `on` or `0x1F` stays
  text; every control character is escaped in each format.
- `flag` is `--name`, `--name=` (the path joined in one word) or `-c`. It
  must be in `runtime.blocked_flags` for every subcommand and level (no
  `subcommand`, no `tier`), and is never `config_dir_flag`, `profile_flag`,
  an `arg_bindings` flag, a word of `runtime.args` or of a level's
  `runtime.tier_runtime` `args`, or a word of any way's
  `login_args`, `test_args`, `test_cleanup_args`, `logout_args`,
  `vault.unlock_args` or `extension_pair` steps (the tool keeps the last
  value it is given), by another spelling neither under
  `runtime.normalize_blocked_flags`. The node refuses a caller's own pass
  of it too, however it is spelt, and a run whose own words pass it, an
  owner's step's included.
- The file is `config.<format>` in a `0700` folder made for that run
  alone (never the profile's), `0600`, made new and never through a link,
  and overwritten with zeros and removed when the run ends. It is written
  even before a secret is kept (holding what the profile has; with
  nothing yet, `{}` in YAML and JSON and an empty file in TOML), so the
  tool never falls back to its owner's own config.
- A secret's value never leaves its machine: the hub sends its variable's
  name alone, the node withholds it from the program's environment, and
  every run's output is scrubbed of it, as kept and as the file writes it.
- Only for a `cli`, never `stdio_mcp` or `remote_mcp`. It needs a node
  that says `integration_secret_config_file`; an older one is never sent
  the run.

`pinned_config_file` is for a tool that reads the config of the folder it
runs in unless it is given another. A repository's own `conftest.toml` can
make a plain `conftest test` fetch and run a remote policy, so Conftest is
always given an empty one. It is only for an audited built-in Pill ships
(`built_in`, not `custom`), as a tool's config can steer it and approving a
plugin of your own does not show this text:

```jsonc
"profiles": {
  "multi_profile": false,
  "isolation": "xdg_env",
  "pinned_config_file": { "flag": "--config-file", "extension": "toml" }
},
"runtime": { "blocked_flags": [{ "flag": "--config-file" }, { "flag": "-c" }] }
```

Every run is then `conftest --config-file <file> test deploy.yaml`.

- `content` is the file's whole text (at most 64 KiB), written as it is:
  nothing in it is filled in, so it needs no secret and must hold none.
  Left out, the file is empty.
- `extension` is 1 to 16 lower-case letters and digits. Many tools choose
  their reader by it, and some refuse a file without one (`/dev/null`).
- `flag` is held as `secret_config_file`'s is, by the validator, the hub
  and the node. A short spelling of it (`-c`) is another flag: block it too.
- The file is `config.<extension>`, made, kept private and removed as a
  secret config file is.
- What the tool would have read from the folder's own config is not read:
  say so in `safety_notes` where callers must pass it as flags, and what
  goes wrong unseen where they do not (a check that then passes).
- Only for a `cli`, and never beside `secret_config_file`. It needs a node
  that says `integration_pinned_config_file`; an older one is never sent
  the run.

### `agent_hints`

```jsonc
"agent_hints": {
  "summary_line": "Acme: deploys, logs and rollbacks.",   // at most 120 characters
  "capability_tags": ["deploys", "logs"],
  "quick_examples": ["acme deploys list --json"],
  "safety_notes": ["Rollback changes production: confirm first."],
  "recommend_when": "Deploy status, logs or a rollback on Acme. Not for DNS (Cloudflare).",  // at most 280, one line
  "exclude_terms": ["dns"],  // optional: at most 48, each 2 to 32 characters
  "agent_managed_node": { ... }  // optional: cloud, VPS and hypervisor integrations only
}
```

`agent_managed_node` tells agents how to make a server through this
integration and attach it as an Agent-Managed Sandbox Node: see
[Agent-Managed Sandbox Nodes](#agent-managed-sandbox-nodes-on-cloud--infrastructure-integrations).

Agents see `summary_line` in the catalog at no extra cost. They find the
rest by tag with `tool_find` only when a task calls for it.

`safety_notes` are what an agent must keep in mind using it ("Rollback
changes production: confirm first."), one line each (no newlines or
control characters). Agents are told them by `integration_suggest`, and
an MCP integration's server gives them at the head of its `initialize`
answer's `instructions`, under Pill's own heading ("Safety notes from Pill
for this integration:") and before the server's own text, which follows
under "Server instructions:" (a server's `instructions` that are no string
are replaced by the notes): the hub adds them to every server it proxies
(hosted, or relayed to the machine that runs it), and a machine to a
server it runs in place for its own thread. A plugin in test, and a server
added by hand, give none. Each note is one line with no space at either
end; a plugin kept before that was checked has its notes made one line
when the hub reads it, and the hub and the machine make every note one
line again (no hidden, zero-width or direction characters) as they add it.

A run starts in a fresh, empty working folder of its own, removed when the
run ends, unless the manifest names a `runtime.run_folder` (with
`allow_input_files`, the files a call gives are put there first): nothing a
run leaves there reaches the next one. Write `quick_examples` and
`safety_notes` to match: name files and folders by absolute path
(`trivy fs /absolute/path/to/repo`, `duckdb /absolute/path/sales.duckdb`),
since a relative input names nothing, a scan of `.` finds nothing and a
relative output is deleted with the folder. Give the program's own flags
for a project, never a link or context it keeps in the working folder
(`--site`, `--project`, `--root`, `--workdir`, `--config`, `-chdir`). A call
from another machine or a sandbox may name no host path at all. The
built-in audit (`scripts/audit-integrations.mjs`) refuses a relative path in
a CLI's quick examples. One with a `run_folder` starts in the thread's own
folder on the thread's own machine (elsewhere, see `run_folder` above), so
its examples name files relative to it (`pandoc notes.md -o notes.docx`) and
are not held to this.

`recommend_when` says when an agent should reach for it or suggest it to
the member: the tasks it fits, what it does that is easy to miss, and the
neighbour to take instead. A clause starting "Not" or "Never" (after a
full stop or semicolon) says what it is not for. Agents read it; it is
never matched to a task, and it never vetoes one.

`exclude_terms` is what does veto: words or phrases a task the integration
must never be suggested for says. Each is lower-case ASCII letters and
digits, in words joined by one space or hyphen. A word of four letters or
more matches its forms too (`video` keeps "videos" out, `animate`
"animated" and "animating"); a shorter one (`mov`, `gif`) or one ending in
`er` (`trailer`, `teaser`) matches only as written or with an `s`, so `mov`
never catches "move", nor `trailer` "trail". `integration_suggest` never offers
the integration for a task with one, unless the task says its id or name
(its program or a name of three letters or fewer never does). Set it only
where a wrong suggestion matters, as Baku's `["video", "movie", "clip",
...]` keeps a 3D tool off every video task, and never a word its own tasks
use.

`integration_suggest` ranks by whole words and their forms:

- A one-word id or name of four letters or more weighs most (4), then
  tags, capability tags and one-word aliases and display names (3), then
  the tool's own text (2), then its category and shelf (1).
- A many-word id, name, tag, alias or display name ("Run Cloud",
  "fact-check", "Docker Compose", "10-K", "R Markdown") counts as a tag
  only where the task says it whole. A word of a many-word id, name or tag
  alone counts as text, so "cloud" never makes Run Cloud a name.
- A task that says an integration's id or name adds 8 and offers it first.
  Its program (`tofu`, `gh`) or a name of three letters or fewer (`aws`)
  adds the 8 only where the integration already reaches 3 on other words,
  never counting that name itself. Said alone, it weighs only what the
  integration's own tags or text give it: "aws" scores 3 (its tag), with no
  8.
- One the task does not name must reach 3: a tag, two words of its text,
  or a word of its text and its category (2 + 1).
- Where the task names one, another is left out if every word it fits by
  is one the named one has too: "message someone on Telegram" is no
  property manager's, for its "guest messaging".

Unless the agent names the integrations it means, the setup card offers the
best fit alone, and only where it is not connected: one further down is never
offered in its place. "Not now" on the card (`integration.suggest_dismiss`) is
kept on the thread with no message and no turn, and the integration is offered
in that thread no more.

It returns it with the summary line, tags, examples and safety notes;
`integration_catalog` gives it with each entry it lists in full (a listing
cut short gives the rest an index line without it) and finds a program by
its name (`pscale`). Every built-in has a `recommend_when` (the catalog
audit refuses one without it, or with fewer than two capability tags).
When a member's task fits an integration that is not set up, the agent
offers it with one setup card. It does not paste the manifest into the
chat.

### `retention`

What the provider's terms let Pill keep of the data the integration
reads, so the hub, the owner and every agent read one rule. Optional, for
any runtime; it says something or is left out:

```json
"retention": {
  "purge_on_disconnect": true,
  "derived_max_days": 30,
  "terms_url": "https://workspace.google.com/terms/ai-tools/"
}
```

| key | |
|---|---|
| `purge_on_disconnect` | Nothing of a profile's data is kept once it is disconnected, its profile removed or its sign-in let go. |
| `derived_max_days` | The most days anything derived from its data (an index, a summary, a finding) may be kept: 1 to 365. |
| `terms_url` | The provider's terms the rule comes from (`https://`). |

What is enforced today:

- **The manifest contract.** `retention` is checked as the manifest is
  read (it says something, its bound is 1 to 365 days, its terms are
  `https://`), and the entry's setup manifest carries it (Settings, or
  `integration_catalog` with `setup` and its id as `query`), so the owner
  and every agent read the same rule.
- **What the hub itself holds of a hosted server.** On every disconnect,
  profile removal or lowered level, whether or not the manifest says
  `purge_on_disconnect`, the hub lets go of the sign-in it keeps, every
  session with the server (ended on the server too), the tools it listed,
  its calls under way, and any confirmation still waiting in Inbox (the
  ask is withdrawn).

What is **not** enforced yet: nothing removes what an agent already read
through the integration from transcripts, Memory, the wiki or the board,
and `derived_max_days` is not yet applied to any of them as a time limit.
Until it is, the rule is the agent's to keep: it copies nothing it read
through such an integration into the wiki, the board or a rule, and keeps
derived notes within `derived_max_days`.

### `provides` and `adapters`

The typed data contracts the integration serves a View's slots, and how it
serves each. Optional; left out, it serves none, and nothing is inferred.

```jsonc
"provides": ["work.items@1"],
"adapters": {
  "work.items@1": {
    "version": "1.0.0",                   // the adapter's own MAJOR.MINOR.PATCH
    "mode": "read_write",                 // read_only | read_write
    "refresh": { "poll": "issues.created" },
    "ops": {
      "list": {
        "kind": "cli",
        // a fixed page size: a View sees these 250 rows at most (see below)
        "argv": ["issue", "query", "--assignee", "@me", "--limit", "250", "--json"],
        "result": {
          "items": "",                    // the output is the array of rows
          "id": "/identifier",
          "rev": "/updatedAt",
          "fields": {
            "title": "/title",
            "state": {
              "pointer": "/state/type",
              // the provider's word to the contract's
              "value_map": { "triage": "open", "backlog": "open", "unstarted": "open",
                             "started": "in_progress", "completed": "done", "canceled": "done" }
            }
          }
        }
      },
      "set_state": {
        "kind": "cli",
        "argv": ["issue", "update", { "arg": "/id", "as": "id" }, "--state",
                 { "arg": "/state", "as": "enum", "map": { "open": "unstarted", "in_progress": "started", "done": "completed" } }],
        "result": {}
      }
    }
  }
}
```

`provides` names each contract once, as `<domain>.<resource>@<major>`, and
`adapters` has exactly one entry for each name in it and no other. A
contract is one of the eight this hub serves. Each fixes its fields (every
row has its `id` and `rev` besides) and its ops: `list`, and at most one
write, which takes the row's `/id` and the params listed here:

| contract | fields (`?`: may be null or left out) | write (params) |
|---|---|---|
| `work.items@1` | `title`, `state` (`open`, `in_progress`, `blocked`, `done`) | `set_state` (`state`) |
| `crm.pipeline@1` | `title`, `stage_id` ref, `amount_minor?`, `currency?` | `move` (`stage_id`) |
| `security.findings@1` | `title`, `severity` (`critical`, `high`, `medium`, `low`, `info`), `state` (`new`, `triaged`, `accepted`, `resolved`, `false_positive`), `evidence_ref?` ref | `triage` (`state`) |
| `accounting.ledger@1` | `posted_on` date, `account_ref` ref, `amount_minor`, `currency` | none |
| `storage.table@1` | `cells` | `patch` (`cells`), may create the row |
| `storage.kv@1` | `key` (text, at most 128 characters), `value` (any JSON, at most 64 KiB) | `put` (`key`, `value`), may create the row |
| `media.assets@1` | `title`, `mime` (`type/subtype`), `preview_ref?` ref | `rename` (`title`) |
| `comms.inbox@1` | `subject`, `received_at` (UTC, `YYYY-MM-DDTHH:MM:SSZ`), `state` (`unread`, `read`, `archived`) | `mark_read` (`read`, true or false) |

`title` and `subject` are text of 1 to 512 characters. A ref is opaque, 1
to 256 of `A-Za-z0-9._:/-`. `amount_minor` is a whole number in minor
units, as text (`"-1250"`), and `currency` an ISO 4217 code (`EUR`). A
date is `YYYY-MM-DD`. `cells` holds at most 64 named values (each name
`[a-z][a-z0-9_]{0,31}`), each text up to 4 KiB, a number, true or false,
or null. `patch`'s `cells` and `put`'s `value` take a `json` input alone,
which a CLI word never takes, so only an MCP adapter can be `read_write`
for `storage.table@1` or `storage.kv@1`. A CLI adapter for either is
`read_only`.

| `adapters.<contract>` | |
|---|---|
| `version` | The adapter's own version, `MAJOR.MINOR.PATCH`. A binding keeps the adapter it was approved under: any change to it unbinds its slots until they are bound again. |
| `mode` | `read_only` or `read_write`. A `read_only` adapter has `list` alone; a `read_write` one has the contract's write too, and a contract with no write is `read_only`. |
| `refresh` | How its slots stay fresh: `stream`, `poll` or both, each the `id` of one of its own [triggers](#event-triggers) of that kind (an `mcp_poll` is a `poll`). |
| `ops` | `list` always, and the write by its contract's name when `read_write`. |

Each op runs one of two ways, by `kind`, and must match the runtime:

- **`cli`** (`runtime.mode: cli`): `argv`, 1 to 48 words, the first a fixed
  subcommand. Each word is fixed text or one input. The argv must be
  allowed at the level it needs (read-only for `list`, standard for a
  write) and never run a blocked subcommand.
- **`mcp`** (`stdio_mcp` or `remote_mcp`): `server` (`default` or a
  `runtime.remote_mcp_servers[].id`), `tool`, `args` (each a fixed scalar
  or one input) and `tool_schema_sha256`, the tool's input schema as
  approved: `sha256:` and the 64 lowercase hex digits of the SHA-256 of
  the schema's canonical JSON (keys sorted at every level, no
  whitespace, strings as raw UTF-8: only `"`, `\` and control characters
  escaped, never `\uXXXX` for others, as `serde_json` writes it). In
  Python that is `json.dumps(schema, sort_keys=True, separators=(",", ":"),
  ensure_ascii=False)`: the default `ensure_ascii=True` escapes a `—` or
  `’` in a description, so the digest differs, the tool is never called
  and the slot reads `unavailable`. A tool whose schema drifts is never
  called.

An input is `{ "arg", "as" }`: `arg` is `/limit` for `list`, or `/id`,
`/expected_rev` or one of the write's params (`/state`) for a write; `as` is
its encoder, and each input takes only these:

| `arg` | `as` |
|---|---|
| `/limit` | `int` |
| `/id` | `id` |
| `/expected_rev` | `cursor` |
| an enum param (`state`) | `enum` |
| a text param (`title`, `key`) | `text` |
| a true-or-false param (`read`) | `bool` |
| a ref param (`stage_id`) | `id` or `cursor` |
| `cells` or `value` | `json`, for an MCP argument alone |

A ref passed `as: id` takes only 1 to 64 of `A-Za-z0-9_-`; a ref with `.`,
`:` or `/` in it needs `cursor`, which refuses one that starts with `/` or
holds `..` or `//`.

Each encoder takes one scalar shape and refuses any other, so no input
becomes a flag, a path or two words. A CLI word may add a fixed `prefix`
(`--state=`). An `enum` input may `map` the contract's words to the
provider's, and then refuses any word the map leaves out: the example's
map names no `blocked`, so a `set_state` to `blocked` is refused and never
reaches the provider. A write passes `/id` and every one of its params.

`result` projects the output onto the contract with JSON pointers alone:
`items` (where `list`'s rows are; `*` takes every element of an array),
`next` (the next page's cursor, not followed yet: see below), `id`, `rev`
(left out, a digest of the row's fields) and `fields`. A field is a
pointer, or `{ pointer, value_map, default }` to map the provider's words
to the contract's. `default` is what it reads where the pointer finds
nothing (or null) or a word the map leaves out; a mapped field may leave
`pointer` out and give its `default` alone, a constant for every row.
With no `default`, that row lacks the field: fine for a field that may be
left out, but in a required one the whole `list` is refused
(`unavailable`), never cut to the rows that fit.
`list` names `items`, `id` and every field the contract requires; a write
gives one row, never `items` or `next`. Nothing the projection does not
name reaches a View.

What is **not** followed yet: `next`. The manifest check accepts it, but
the hub runs `list` once and never asks for a second page. It passes 500
wherever an op reads `/limit` (a CLI word or an MCP argument), and pages
the rows it gets for a View itself, with its own cursor. So a fixed page
size (the example's `--limit 250`) or `/limit` (500) caps the rows a View
sees at that page, with no error, until `next` is followed. Until then,
`list` should give every row in one answer: at most 10,000 rows and 4 MiB
of output, more refusing the whole answer, never cutting it.

A write asks the member through a one-use Inbox Ask before it runs when it
sets `requires_ask`, or `effect_override` (`destructive`, `external`,
`sensitive` or `costly`), which only tightens what its contract says. A
write that passes `/expected_rev` may name `conflict` (`exit_codes` for a
CLI, `error_codes` for MCP, `text_contains`, or `json_pointer` with
`json_values`): how the provider says its compare-and-set was lost, so the
hub answers a conflict instead of an unknown outcome. `list` takes none of
these.

Adapters are declarative alone: fixed argv words or a fixed tool, inputs
through strict encoders, and a closed projection of the output. No script,
no shell, no free-form transform.

## Categories and badges

Settings, Integrations lists every integration under one of eight
categories, everyday things first and software last, each with its own
shelves (`subcategory`). The categories and shelves are the same for every
member: a plugin picks one of them, it cannot add one. A plugin whose
`subcategory` is left out stands under "Other" on its category's page.

| `category` | Name | `subcategory` shelves |
|---|---|---|
| `everyday_personal` | Everyday & Personal | `mail_calendar`, `messaging`, `health_rides` |
| `files_documents` | Files, Notes & Documents | `docs_knowledge`, `pdfs_conversion` |
| `web_media_design` | Web, Media & Design | `web`, `video_audio_images`, `design_3d` |
| `projects_tasks` | Projects & Tasks | none: leave `subcategory` out |
| `business_finance` | Business, Finance & Sales | `payments_shops`, `accounting_finance`, `marketing_web_customers`, `people_hiring` |
| `security_privacy` | Security & Privacy | `vaults_network`, `compliance_audits` |
| `research_data` | Research & Data | `papers_reports`, `notebooks_data` |
| `software_cloud` | Software & Cloud | `code`, `cloud_servers`, `app_hosting`, `databases`, `monitoring_testing` |

**Names.** Ask who needs the integration and what they call it:

- A service, a product or a tool its users look for by name keeps that
  name (`name`), and says its job in `summary`: "Lean" · "Checks
  mathematical proofs, step by step".
- Where nobody cares which tool does the job (a converter, plumbing, a
  protocol), the job is the name, in `display_name`: a noun phrase of at
  most 26 characters that reads after "Add" and "Let Atlas use"
  ("Searchable PDFs", not "Make PDFs Searchable"). `name` keeps the tool's
  own name, which "What runs" shows and search finds.
- `aliases` hold what else a person might type: the tool, a protocol, a
  format, a service it works with, or the better-known thing it stands in
  for (Terraform for OpenTofu). Each must be true.
- An `id` never changes when a name does: profiles, grants and routines
  hold ids.

A built-in's `summary` is at most 56 characters, has no full stop at its
end, and names no tool, protocol or kind of program (`CLI`, `MCP`,
`CalDAV`, `CardDAV`, `IMAP`, `SMTP`, `OCR`, `WebDAV`, `Rego`, `Markdown`,
`LaTeX`, `SQL`, `OAuth`, `WebSocket`, `headless`, `Terraform`): those go in
`aliases`. A built-in named by its job never names its tool in `summary`.
A custom plugin keeps the 90-character line.

**Badges.** Only `custom` carries a chip. Open source is the rule and
says nothing; a vendor's hosted server says what it is in words, not a
chip:

| `tier` | On its card and in its title bar | Where it is said |
|---|---|---|
| `open_source_cli` | Nothing | **What runs**: the tool, who makes it and its license under **Source** |
| `open_source_mcp` | Nothing | **What runs**: the tool, who makes it and its license under **Source** |
| `official_remote_mcp` | Nothing | **What runs**: **Server** (the address its profiles reach, "2 servers" where they reach several, "Hosted" where a service has no one address, or "Your server"), **Sign-in kept on** once it has a profile that signs in, and **Source: Pill cannot inspect it**, never who runs it. The list of connected integrations says the same server under **Runs on** ("Hosted server" where there is no one address); the sign-in sheet says where the server runs and that Pill cannot inspect its code |
| `custom` | A **Custom** chip, outlined, beside its name | Its page's **Technical details** (see [Adding your own](#adding-your-own)) |

Search still finds a hosted server by "Official Remote MCP". pill prefers
an audited open-source CLI, then an audited open-source MCP server. A
service's hosted MCP is used only where it is the one reliable option, and
always says it is closed source, in **What runs** and in the sign-in
sheet.

## Security and packaging rules

- **Pinned.** One exact upstream version, always. Where the strategy
  downloads a file (`github_release`), it is checked against its SHA-256
  before it runs. See [what each strategy checks](#install). The one
  exception is `system_binary`, which is unpinned by design: it runs
  whatever version the node already has. Package runners (`npx`, `uvx`,
  `bunx`, `pipx`) and package managers (`npm`, `pnpm`, `yarn`, `yarnpkg`,
  `corepack`, `uv`, `pip`, `gem`, `go`) are never the `command`, because
  they would fetch the newest code on every start, or run whatever
  package a call names.
- **No self-updates.** `no_auto_update` is `true`. Update checks are turned
  off through `env_overrides`, and commands that update the program go in
  `blocked_subcommands`.
- **No telemetry.** pill's baseline turns telemetry off on every run, and
  `env_overrides` adds the tool's own opt-outs (`*_TELEMETRY`,
  `*_NO_UPDATE_NOTIFIER`, `*_DISABLE_ANALYTICS`). See
  [the environment](#the-environment-a-program-gets).
- **argv only.** pill runs `command` with the profile's own arguments, then
  `args`, then the call's own arguments, each a separate word. Nothing goes
  through a shell, so nothing is interpolated, and a secret is never put in
  an argument.
- **Blocked subcommands.** Each entry is a list of subcommand words. pill
  checks the whole argument list it is about to run (the profile's own
  arguments, `args` and the call's), and refuses it when the entry's words
  appear there in order:
  - Words are compared without regard to case, or to whitespace around
    them: some CLIs (urfave/cli v3: OSV-Scanner, OpenTofu, Forgejo's `tea`)
    trim each word before they read it, so `" listen"` and `"listen\n"` are
    `listen`. That is any Unicode whitespace, at the word's ends alone:
    `"listen to this"` is another word.
  - Flags are skipped wherever they are: `-x`, `--flag` and `--flag=value`.
    Any number of the words after a flag, `--flag=value` included, may be
    that flag's values (commander `<x...>`, argparse `nargs`, yargs arrays,
    oclif `multiple`, click `nargs=N`, which keeps reading after the `=`),
    so the match may start past any of them: `--pair a b listen` and
    `--pair=a b listen` are both blocked.
  - `--` is read as such a flag, never as the end of options. It may be a
    flag's value (`stripe --project-name -- --live listen`), end only a
    parent's options in a CLI that parses each subcommand's flags itself
    (Go's `flag`: `-- extension -v install`), or, under cobra's
    `TraverseChildren` (docker), take the next word itself
    (`docker -- x login`). All of these are blocked.
  - An empty word, one of whitespace alone and a lone `-` are skipped, as
    cobra skips an empty word and a `-` looking for a subcommand, and close
    no flag's values: `stripe - listen` and `-f "" F migrate` are blocked.

  So `["listen"]` blocks `stripe listen`, `stripe --live listen` and
  `stripe --api-key sk_x listen`, and `["status"]` blocks
  `uber --profile work status`, while `uber rides status` runs. When in
  doubt the match blocks: a flag ahead of the subcommand
  (`uber --format=json rides status`) may hide it, so put flags after the
  subcommand.
- **Blocked flags.** Each entry is a `flag` (`-L`, `-rc`, `--webhook`;
  never `-`, `--`, `---x` or `--flag=value`) and, optionally, the
  `subcommand` words it is blocked under. Left out, the flag is blocked on
  every call; given, it is matched exactly as a blocked subcommand is, on
  the whole argument list, so `wacli --webhook x sync` runs `sync` too.
  `args` count toward the subcommand: with `"args": ["connect"]`, a call
  of `publish` runs `connect publish`. Only the call's own words are
  refused, never what pill adds (an interpreter's `-s`, the profile's
  flag) or what `args` pins:
  - A one-letter flag (`-L`) is matched letter for letter, in its case,
    inside any single-dash word before its `=`: `-L`, `-L=x`, `-Lx`,
    `-sL`, `-vLx`, but not `-l`, `-s=L` or `--lua-filter`. A program
    built on Go's `flag` package also reads `--L` as `-L`: list `--L` too
    for one.
  - A longer flag (`--webhook`, `-rc`) is matched by its whole name before
    `=`, without regard to case: `--webhook`, `--WEBHOOK=x`, but not
    `--webhook-secret`; and `-rc` is not `--rc`. List both spellings if
    the program takes both.
  - Whitespace around a word hides no flag: each word is read as written
    and trimmed, and refused when either is the flag (`" --webhook"`,
    `"--webhook "`, `"\t-sL"`). Only the whole word's ends are trimmed, and
    a flag's name must follow its dashes at once, so text given as a value
    (`"\n- fix the login"`, `" -- a note"`, front matter) still runs.
  - `--` hides no flag, with whitespace around it or not: every word of
    the call that starts with `-` (other than `-` and `--`) is read as a
    flag, before or after a `--`.
    A `--` may be a flag's value (`wacli sync --format -- --webhook`),
    may end only the parent's options of a CLI that parses each
    subcommand's flags itself (`wacli -- sync --webhook x` under Go's
    `flag`), or may follow a flag `args` ends with. So
    `wacli sync -- --webhook` is refused too. A file whose name starts
    with `-` is passed as `./-L`, which is never read as a flag.
  - Where a flag or a word *allows* something instead (`unless_flag`, a
    level's list of subcommands, a value of `non_path_flags` or
    `non_path_positionals`), whitespace around it earns nothing, and an
    `unless_flag` after a `--`, padded or not, is not read.

  Not seen: a program's own abbreviations of long flags (`--web` for
  `--webhook`), `@file` response files, flags set through the environment
  or a config file, and flags inside a value the program splits itself.
  Block each spelling by name, and turn the rest off with `env_overrides`.
- **Blocked value prefixes.** Some programs give a file name a meaning of
  their own wherever they open one: SeqKit (through Go's `xopen`) runs a
  name starting with `|` as a command and fetches one starting with
  `http://` or `https://`, whether it is an input or the value of any flag
  that takes a file. No flag or subcommand names that, so
  `blocked_flags` cannot stop it; `blocked_arg_prefixes` does. Each entry
  is 1 to 32 characters with no whitespace, never starting with `-`. A
  word of the call is refused when it, what follows any `=` or `@` in it,
  or (a single-dash word) what follows any of its characters starts with
  one, without regard to ASCII case and after leading whitespace and
  control characters: so `|cmd`, `--region-file=|cmd`, `-l|cmd`, `-jl|cmd`
  and `HTTPS://x` are refused, while `a|b`, `--pattern=a|b` and `regions.txt` run. A prefix
  split by a tab or a line break is refused as well, since a URL parser
  drops them (`ht<TAB>tp://x` is read as `http://x`). So is one spelled
  with percent-escapes of unreserved characters (letters, digits, `-`, `.`,
  `_`, `~`) or of `%`, up to four times over, since most HTTP clients send
  them decoded: `%68ttp://x` is `http://x`, while `%40` and `%2F` stay as
  written. A single-dash word holding a prefix anywhere is refused too, since any of
  its characters may start an attached value: `-pa|b` is refused, so pass
  `-p a|b` instead. `--` hides nothing. Only the call's own words are
  read; a prefix in the manifest's own `runtime.args` still runs. Not
  seen: a file name the program reads out of a file (SeqKit's
  `--infile-list`); block that flag too.
- **Blocked substrings.** Some programs expand a value inside any word of
  a call, wherever it falls: the Stripe CLI fills `${.env:KEY}` (and
  `x${.env:KEY}` mid-word) from the environment and `.env`, so a caller
  could have it put a key into a description it then sends. No prefix
  rule sees it; `"blocked_arg_substrings": ["${"]` does. It reads only
  the call's words: a program that expands one in a file it is given
  (the Stripe CLI's `fixtures <file>` and `trigger <path>`) needs that
  subcommand in `blocked_subcommands` too. For a `cli` alone,
  each entry is 1 to 64 characters with no whitespace, each once. A word
  of the call holding one anywhere, without regard to ASCII case, is
  refused, naming only the substring, never the word. Each word is also
  read with its tabs and line breaks dropped, as a URL parser reads it, so
  a substring split by one (`/pr<TAB>oc/`) is refused too, and with its
  percent-escapes decoded as for a value prefix above, so `%43` counts as
  `C`. Text that merely looks like an escape is read the same way: where
  `-/` is blocked, `seg%2d/x.ts` is refused, since `%2d` is `-`. `--` hides
  nothing. Only the call's own words are read: the manifest's own
  `runtime.args`, the profile's flag and the host's setup steps (sign-in,
  pairing) are never refused. The plugin runner, the hub and the hosting
  node each apply the same rule.
- **Blocked unquoted names.** Some programs take quotes and backslashes out
  of a value before they read it: FFmpeg's filtergraph opens a `data:`
  address, whose base64 can hide a file list, for `movie=d\ata\:x` and
  `movie=da''ta\:x` as it does for `movie=data\:x`. No substring rule sees
  those; `"blocked_unquoted_names": ["data:"]` does. A name is matched in
  its exact case, with any `\`, `'`, `"`, tab or line break between its
  characters passed over, and only where no ASCII letter stands right
  before it: `-metadata:s:a:0` and `title=Data: Q3` run. Spaces before a
  name's own `=` are passed over too (`safe=` matches `safe = 0`). For a `cli` alone,
  each entry is 1 to 64 characters, starting with a letter, with no
  whitespace, quote or backslash, each once. Percent-escapes are left as
  written, since such a program reads none in a name. `--` hides nothing,
  only the call's own words are read, and the refusal names only the name.
  The plugin runner, the hub and the hosting node each apply the same rule.
- **Blocked flag value suffixes.** Some programs pick what to run from how
  a flag's value ends, whatever it is named: Pandoc runs a custom Lua
  writer (Lua with `io` and `os`) for any `-t`/`--to` name ending in
  `lua`, dot or no dot, before a `+`/`-` extension too (`-t ./wlua`,
  `-t wlua+smart`, `--to=w.mylua`). No substring rule can say "ends in"
  without refusing `lualatex` or `evaluation.md`;
  `"blocked_flag_value_suffixes": [{"flag": "-t", "suffix": "lua",
  "strip_after": ["+", "-"]}]` does. A long flag's value is the next word
  or what follows its first `=`, its name matched in any ASCII case; a
  short flag's is the next word where its letter ends a single-dash word
  (`-t x`, `-st x`), else what follows its letter in that word (`-tx`,
  `-st./x`, `-t=x`), its letter matched in its own case wherever it sits,
  so a cluster holding it fails safe (`-Vtitle=wlua` is refused: write
  `-V title=wlua`). A value is refused when it, or it without trailing
  whitespace, ends in the suffix in any ASCII case, or does so before any
  `strip_after` delimiter in it. Name every spelling the program takes
  for the flag: a GetOpt CLI reads any unique long prefix (`--wri`,
  `--writ`, `--write`). For a `cli` alone; each `flag` is one long name or
  short letter (no cluster, `=` or whitespace), each `suffix` 1 to 64
  characters and each `strip_after` entry 1 to 8, none with whitespace,
  each delimiter once per entry, each flag and suffix pair once. The
  refusal names the flag and suffix alone, never the value. `--` hides
  nothing. Only the call's own words are read: the manifest's own
  `runtime.args`, the profile's flag and the host's setup steps are never
  refused. The plugin runner, the hub and the hosting node, proxied runs
  included, each apply the same rule. It reads GNU/GetOpt spellings alone:
  a long flag by its exact name in any ASCII case and a short flag in a
  single-dash cluster, never a `normalize_blocked_flags` spelling (yargs's
  `--writeTo` or `--write_to`) or a Go-style single-dash long flag
  (`-to=x`), so list every spelling such a CLI takes or block the flag.
- **Blocked flag value substrings.** Some programs write a flag's value
  into the address they call as typed: the Azure CLI's `ad user show --id
  ../applications/<id>` reads an application, and a `?` in the value cuts
  the rest of the address off. The same characters are ordinary in other
  values, so `blocked_arg_substrings` cannot say it;
  `"blocked_flag_value_substrings": [{"subcommand": ["ad", "user",
  "show"], "flag": "--id", "abbrev_from": "--i", "substrings": ["/", "?",
  "%", "\\", ".."], "tier": "read_only"}]` does. Name `%` with the others:
  a program may turn `%2e%2e` back into `..`. A flag's values are what
  follows `=` (or `:`, or a line break) in its word, or the next word,
  whatever it looks like, and then every word up to the next one that is
  plainly a flag, since a flag may take several (`--ids a b`). Among those
  later words, one with a line break or another control character in it is
  always a value and never ends them, even when it is shaped like another
  flag with its own value (`--other=...`): a program may read a value line by
  line. So another flag's own value over several lines, in one word with it
  (`--query=[\n?a]`), is read as this flag's when it comes right after this
  one's; as two words (`--query "[\n?a]"`), or after some other flag, it is
  not. A long flag's name is matched in any ASCII case and a short one's
  letter in its own, wherever it sits in a single-dash word. `abbrev_from` is
  the shortest spelling an argparse CLI also takes for a long flag; choose one
  that starts no other flag of the command (`--resource-t` for
  `--resource-type`, not `--resource`). Left out, only the whole name is
  read. With no `flag`, every word of the call under `subcommand` is read:
  for a value the program takes without one. A value is also read with its
  tabs and line breaks dropped. `tier` holds an entry up to a level. For a
  `cli` alone; 1 to 16 substrings an entry, each 1 to 64 characters with no
  whitespace; one entry for each subcommand, flag and tier. The refusal
  names the flag and the substring, never the value. Only the call's own
  words are read, `--` hides nothing, and the plugin runner, the hub and
  the hosting node each apply the same rule. Not seen: a value the program
  reads from a file (`@<file>`: see `tier_blocked_arg_prefixes`) or takes
  from its own configuration; spellings only a name-folding or
  single-dash-long-flag parser takes (`--userId`, `-id=x`); and, among a
  flag's several values, a word on one line, with whitespace but no control
  character in it, that looks like another flag with its own value (`--ids a
  "--foo=x / y"`), which argparse takes for one more ID when it knows no
  `--foo`. With a line break or another control character in it
  (`--query=[\n?a]`) such a word is read, as above. If the program joins its
  words before it reads them, the one on one line can hide a value: refuse
  what starts the join too (`[` for the Azure CLI's `--ids`).
- **Flag value hosts.** Some flags name the address the sign-in is sent to:
  the Azure CLI's `keyvault secret show --id https://<host>/secrets/s`
  sends the member's token to any host written there. `permissions.network`
  stops that only for calls from another machine or a sandbox;
  `"flag_value_hosts": [{"subcommand": ["keyvault", "secret"], "flag":
  "--id", "abbrev_from": "--i", "hosts": ["*.vault.azure.net"]}]` stops it
  on every run. Every value of the flag, found as above, must be `https://`
  or no scheme, then a plain DNS name `hosts` covers, then nothing, `:443`,
  or a path, query or fragment. Anything a parser could take elsewhere is
  refused: another scheme or port, a user name, a `%` or `\` in the host,
  whitespace or a control character. Name only hosts the vendor runs: a
  wildcard over a domain where anyone can have a site
  (`*.azurewebsites.net`) lets the sign-in go there. For a `cli` alone; 1
  to 16 hosts an entry, in lower case. The refusal names the flag and the
  hosts, never the value.
- **Flag spellings.** A CLI whose parser folds flag names (`yargs`
  expands `--allow-net` to `allowNet` and reads either; lodash's
  `camelCase` and `deburr` drop punctuation and accents) reads
  `--allowNet`, `--allow_net`, `--allow.net`, `--_allow-net` or
  `--àllow-net` as `--allow-net`, which an exact-name `blocked_flags`
  entry does not see. `"normalize_blocked_flags": true` matches each of
  the call's flag words by its normalized name as well: the name before
  `=` or its first line terminator (`\n`, `\r`, `U+2028`, `U+2029`, where
  `yargs` cuts it), folded as lodash's `deburr` and JavaScript's
  `toLowerCase()` / `toUpperCase()` fold it to ASCII (`à` is `a`, `ß` and
  `ẞ` are `ss`, the Kelvin sign `K` is `k`, the ligature `ﬁ` is `fi`),
  every other character dropped, any case; where the name before `=`
  holds a line terminator, the whole of it is read too, the terminator
  dropped as lodash's `camelCase` drops it (`--allow-\nnet`). A blocked
  entry whose normalized name it shares refuses it, under the entry's own
  subcommand, and the refusal names the entry, never the word. A
  one-letter entry (`-L`) keeps its cluster match and also refuses its
  double-dash spelling, in its case (`--L`, `--L=x`; never `--l`). It
  fails safe: a single-dash cluster spelling a blocked name (`-allownet`)
  and a trailing dash (`--allow-net-`) are refused too. Not seen: a
  negated flag (`--no-allow-net`) and an abbreviation; block those by
  name. Held end to end, as dotted flags are: by the plugin runner on the
  caller's own machine, by the hub when it plans a run and by the hosting
  node before it starts one, proxied runs and the flag a profile's secret
  config file is given with included. `args`, the profile's flag and the
  host's setup steps are never refused, and a trigger's `command_args`
  may pass no blocked flag by another spelling.
- **Older argparse clusters.** A one-letter `blocked_flags` entry is
  found in a single-dash word's part before `=` alone (`-s=L` is a flag
  and its value, as most CLIs read it). CPython before 3.11.9 and
  3.12.0 to 3.12.2 `argparse` read further: after a flag that takes no
  value, the text after `=` is more short flags, so `-m=b` is `-m -b` and
  `-m=ox` is `-m -o x` (3.11.9 and 3.12.3 fixed it; 3.13 and later are
  unaffected). A machine's default Python may be older, and a `uv` or
  `pipx` install runs on it, so a Python `argparse` CLI with a blocked
  one-letter flag sets `"argparse_clusters": true`: each single-dash word
  (never `--x=y`) is also matched after its first `=`, case-sensitively,
  under the entry's own subcommand and level (`-m=b`, `-s=xb`, `-m=b=1`
  for `-b`; never `-m=B`), and the refusal names the entry, never the
  word. Longer entries are not read there: `argparse` reads one letter at
  a time. It fails safe: a short flag's value given after `=` that holds
  a blocked letter (`-p=build` with `-b` blocked) is refused too, so a
  caller passes the value as its own word (`-p build`). Held end to end,
  as flag spellings are: by the plugin runner, the hub and the hosting
  node, proxied runs and a secret config file's one-letter flag included;
  a trigger's `command_args` pass no blocked flag this way either. A
  Click CLI refuses `-m=b` itself (`-=` is no option), unless a command
  sets `ignore_unknown_options`, which skips the `=` and reads `-b`: set
  it there too.
- **Dotted flags.** A CLI whose parser nests dotted names (`yargs`, with
  dot-notation on by default; `minimist`, `cac`, `meow`) reads
  `--sandbox.x=1`, `--sandbox.developer` or `--no-analytics.x` as a
  nested option on the flag's name: `sandbox` turns into an object, a
  pinned `--no-analytics` into a truthy `[false, {...}]`. The suffix is
  unbounded, so no `blocked_flags` entry can name it;
  `"block_dotted_flags": true` refuses them all. A `--` or `-` word is
  refused when its name, before the first `=`, holds a `.` (`---a.b`,
  `--a.`, `--.b`, `-s.x=1`, `-sandbox.x=1`, `-.b` too). Both single-dash
  forms count: with yargs's default `short-option-groups` `-s.x` nests
  through its own branch, and with it off (cf's `access curl`)
  `-sandbox.x=1` is a dotted long flag. So a cluster holding an attached
  dotted value (`-ab.c`, `-d1.5`) is refused too: pass the value as its
  own word (`-d 1.5`). A negative number (`-1.5`, `-.5`), a value after
  `=` (`--env=prod.env`) and a plain word (`req.bru`) run. Only the
  call's own words are read; `args`, the profile's flag and the host's
  setup steps are never refused, and a trigger's `command_args` may hold
  no dotted flag. `--` hides nothing, as for `blocked_flags`: words
  passed through after `--` to another program are read too, so a dotted
  flag there (`-- -f./q.sql`) is refused; pass the value as its own word
  or after `=`. Turn it on for any such CLI with `blocked_flags` or a
  pinned security or telemetry flag and no dotted flag of its own.
- **Cursors are data.** A trigger's `{cursor}` comes from the upstream's
  own output. pill refuses one that starts with `-`, or holds a line break
  or NUL, so a cursor can never become a flag.
- **Secrets stay put.** Secrets are kept in the node's OS keystore and
  reach the program only as the variables `auth` names. They are scrubbed
  from stdout, stderr and errors before anything leaves the node.
- **No webhooks, ever.** An integration never opens an inbound HTTP
  listener or tunnel. Events come from outbound streams or polls (see
  [Event triggers](#event-triggers)). Subcommands that listen for webhooks
  (`stripe listen`) are blocked, `permissions.public_webhook` is refused,
  and the manifest takes no other field where one could be declared.
- **License.** Open-source licenses only, or `FSL-1.1-*` run strictly as an
  external program. Closed source only as an `official_remote_mcp`, with
  `LicenseRef-Proprietary-Remote-MCP`.
- **Tiers.** `open_source_cli`, `open_source_mcp` and `official_remote_mcp`
  are reserved for the built-ins pill ships. Every custom or third-party
  package uses `tier: "custom"`, whatever it wraps.
- **No artificial fences.** An integration does not invent ordering or
  confirmation gates beyond what the upstream asks for. Who may act is
  decided by the member's grants and the agent's own judgement.
- **Profiles apart from installs.** A program writes its profile's
  folders (`XDG_*`, its config folder, its tokens) on every run, so pill
  keeps the profiles folder, and every folder it makes under it, apart
  from the package and the folders the program lives in, whatever the
  working folder is. A profile's folders are never links, the profiles
  folder itself included (a folder above it may be one, as macOS's `/var`
  is), and the profiles folder is always an absolute path naming a
  folder of its own (never `/`, never with `..`). On macOS and Linux pill
  makes each folder one at a time from the profiles folder, opened from
  its parent and never through a link (`O_NOFOLLOW`), and makes it
  `0700` through that handle; on Windows the folders are made in one go.
  The files a profile's variables name (each `profiles.file_envs`
  file) are plain files of the profile's own: never
  links, folders, special files (a FIFO, a socket, a device) or, on macOS
  and Linux, a file with more than one hard link (a second name for a
  file elsewhere, such as `~/.gitconfig`). A run finding one, or one it
  cannot look at, is refused before the program starts, and pill never
  makes those files itself. The node keeps them under
  `<data>/integrations/profiles/`, apart from its installs. If you host
  the runner yourself, never put an integration's binary or a shim in the
  profiles folder or any folder above it (`~/.pill/` when profiles live
  in `~/.pill/profiles/`): every run would be refused.

## Setup and sign-in flows

`auth.flow` picks one native setup flow:

| `flow` | What the member sees | Needs |
|---|---|---|
| `oauth_pkce` | Sign in with the service in the browser; pill keeps the tokens. | `oauth` with `authorize_url` (or `discovery_url`), `token_url` and `client_id` or `broker_url` (and `scopes`), or the tool's own sign-in finished with a pasted code: `login_args` with `login_stdin_code` or `login_complete_args` |
| `device_code` | A code to enter on the service's page, or a page alone to approve on. | `login_args` (the tool's own `auth login`), or `oauth` with `device_url` and `token_url` ([Device sign-ins](#device-sign-ins)) |
| `qr_code` | A live QR code from the tool, scanned on the phone (WhatsApp). | `login_args`, or, for the built-in Telegram alone, `telegram_auth` |
| `api_key_guided` | A button that opens the exact page to make a key, pill's native secret prompt, then a test call. | `secrets` (one at least) and `test_args`, or, for a `stdio_mcp` server, `test_mcp_tool`; a `remote_mcp` server needs `test_mcp_tool` and takes `auth.remote_mcp_api_key` (optional, [hosted MCP servers](#hosted-mcp-servers)) |
| `local_permission` | Which OS permission is needed, whether it is granted, and how to grant it. | `os_permissions`: `full_disk_access`, `automation`, `accessibility`, `contacts`, `calendars`, `reminders` |
| `session_vault` | Unlock the vault; the session lasts `unlock_ttl_secs`. | `vault` with `unlock_args` and `session_env` |
| `browser_session` | Sign in inside pill's own browser; the session is kept encrypted. | `requires_integrations` (`dev.pill.agent-browser`) |
| `remote_mcp_oauth` | OAuth 2.1 with the hosted MCP server. Only a `remote_mcp` runtime. | nothing more: the server advertises its endpoints. `remote_mcp_oauth` (optional) names its client, scopes per level and Read-only rule ([hosted MCP servers](#hosted-mcp-servers)) |
| `none` | Nothing to sign in to. | nothing; `secrets` only if each says `"required": false` (a local server's own optional token, handed over only when the member saved one) |

On a Mac, the node words a built-in `local_permission` check itself
(Apple Calendar, Apple Reminders, iMessage, Apple Notes): a test that
fails because macOS keeps the permission from the node says so as Pill
Node and the exact pane of System Settings › Privacy & Security
(Calendars, Reminders, Full Disk Access, Automation), never the CLI's own
advice (`allow Terminal`, `run remindctl authorize`). Before the test runs
it reads what macOS has said already: Calendars or Reminders denied, or
Calendars granted only Add Events (a test that would pass reading
nothing), and the Messages database closed to it (no Full Disk Access,
where `imsg chats` would print nothing and exit 0) fail the check in the
same words; not asked yet, the test runs and macOS asks Pill Node for
full access.

`oauth` always names its `token_url`. `authorize_url` has no query and no
fragment: what a service needs said there goes in `extra_params`, where it
is checked and shown to the owner. A hosted server's sign-in
(`remote_mcp_oauth`) takes no `oauth`: it never reads it. `scopes` is one list for every
level, or a list per level: `{ "read_only": [...], "standard": [...] }`.
`token_env` (optional) is the variable the access token (or what
`token_format` says) reaches the program in when it runs (`SF_ACCESS_TOKEN`): a secret's variable, like
`vault.session_env`, so it is never an input's, a profile's or the vault's
own, and no `env_overrides` entry may name it.

These `oauth` keys are for `oauth_pkce` only, each optional:

| key | |
|---|---|
| `client_secret` | The member's own client's secret: one text secret of the way whole (`{client_secret}`), never a secret written out. Sent in the token request's form (`client_secret_post`). |
| `extra_params` | Up to 8 more query parameters for the authorization address (`"access_type": "offline"`, `"prompt": "consent"`). Keys are lower case (`^[a-z][a-z0-9_]{0,31}$`), values plain (`^[A-Za-z0-9._~-]{1,64}$`), and never one reserved for the sign-in itself: `response_type`, `client_id`, `client_secret`, `redirect_uri`, `scope`, `state`, `code_challenge`, `code_challenge_method`, `resource`, `request`, `request_uri`, `response_mode`, `code_verifier`, `grant_type`, `refresh_token` or `access_token`. |
| `scope_delimiter` | What the scopes are joined with in the authorization address: `" "` (left out, RFC 6749) or `","` (Zoho). |
| `scope_in_token_request` | `true`: the scopes are sent in each token request too (the code's and a renewal's), for a server that grants its own default where that request names none (Zendesk's `read write`). A sign-in or a renewal granted more than them, or whose answer does not say what it granted, is refused at every level, not Read-only alone. Needs `scopes` at every level offered. Left out: `false`. |
| `redirect` | Where the browser comes back. `auto` (left out): the hub's own callback on the screen's `https://` origin where that origin's name is a public one, else `https://app.pill.link/oauth/callback` where the screen can have its return (a tab there, or the phone apps), else a loopback address caught on the member's machine or pasted back. `loopback`: always the loopback address pasted back, for a client that takes nothing else (Google's Desktop app clients). |
| `fallback_redirect_uri` | A built-in's alone. The loopback address used where neither the hub's callback nor the app's page can take the return, for a vendor held to one of its own: `http://localhost` or `http://127.0.0.1`, a port of 1024 or more and a path. Its host is what the vendor calls this machine, so the hub's own callback on this machine is sent under it too. Left out: `http://127.0.0.1:51180/`. |
| `token_format` | What `token_env` carries, for a way Pill signs in itself (`authorize_url` and `token_env`, no `login_args`). `access_token` (left out): the short-lived access token. `google_authorized_user_file`, a built-in's alone: the path of a private `0600` file made for the run alone, holding Google `authorized_user` credentials (`client_id`, `client_secret`, `refresh_token`), for a program that reads Application Default Credentials and renews its own access token (Google Analytics, Google Search Console). It needs `client_id`, and a `client_secret` naming one `required` text secret. The refresh token and client secret then reach the machine that keeps the profile, kept with its secrets and scrubbed from output. `whoop_tokens_file`, a built-in's alone: the access token and when it runs out, written `0600` to `.whoop-mcp/tokens.json` in the profile's own `HOME` before each run and removed with the sign-in. The hub alone renews it: the file's refresh token renews nothing, and the client secret never reaches the machine. Needs `client_id`, and a Mac or Linux node that says `integration_home_secret_files`. |
| `use_pkce` | `false` for a confidential client whose server takes no PKCE (Intuit): no `code_challenge` is sent and no `code_verifier` traded. Needs `client_secret` or `broker_url`, and `false` is a built-in's alone. Left out: `true`. |
| `discovery_url` | A built-in's alone. The server's OpenID discovery document; a `{select.part}` may name one per environment. Its `authorization_endpoint`, `token_endpoint` and `revocation_endpoint` are used over the addresses written here, each `https://` on a host `permissions.network` names. |
| `broker_url` | A built-in's alone. The broker that keeps the client's secret, for a vendor that takes confidential clients alone. The hub calls it with small JSON bodies: `GET /client?env=`, `POST /token`, `/refresh` and `/revoke`. Needs `redirect_uri`, and never stands beside `client_id`, `client_secret` or `redirect`. |
| `broker_env` | With `broker_url`: which of its clients is used, a plain word or one `select` field whole (`{environment}`). Left out: `production`. |
| `redirect_uri` | With `broker_url`: the one address its client registered. It sends the browser on to the hub's own callback where the hub is open on this machine (`http://127.0.0.1`, `localhost` or `[::1]`, with a port), an address that travels in `state`; from anywhere else the return is pasted back. |
| `return_params` | Up to 4 parameters of the browser's return the program needs, each `{ "env", "pattern", "required" }` (Intuit's `realmId`). A value must match its `pattern` whole. They are kept with the sign-in and handed to the machine beside the access token, so the two are always of one sign-in. |

A plugin of your own is refused `discovery_url`, `broker_url` and
`broker_env`: each moves the sign-in off the `authorize_url` and
`token_url` its owner is shown before approving it. It is refused
`use_pkce: false` too, which the approval does not mention. The page a
discovery document names is held to the same rule as an `authorize_url`: no
query and no fragment.

A sign-in through a `broker_url` ends only on `invalid_grant`; any other
refusal passes. When its profile is removed, moved to another machine or
given another way in, its level lowered, its secrets cleared, its integration
disconnected or another company signed in to in its place, the hub lets it go
at once and revokes it at the vendor.


`test_args` is a read-only call (`auth status`) that proves the sign-in
works before setup finishes. `test_cleanup_args`, setup only, undoes what
the test started (Baku's warm session: `["--session", "pill-setup",
"session.shutdown"]`), right after it, passed or not; agents never run it.
`test_metered: true` says the test costs money (a metered API's call:
Perplexity's search, Google Places' autocomplete): Pill's background
health check then runs none of it, only finds the program, its required
secrets and an MCP server's free handshake; the member's own `Test
connection` still runs it whole. It is the integration's, beside
`providers` too. Left out, false.

`test_json_match` says what a test must say, by dot path, value for
value: what `test_args` print, for a test that exits 0 whatever it found
(Stripe Link's `auth status` exits 0 signed out and while a sign-in
waits, and prints a list of one status, `[{"authenticated": false,
...}]`):

```jsonc
"test_args": ["auth", "status", "--format", "json"],
"test_json_match": { "0.authenticated": true }
```

or what a `stdio_mcp` server's `test_mcp_tool` answers, for a tool that
hands back its own error as an ordinary answer (InBody's
`get_scan_count` answers `{"status": "error", "message": "Login failed:
…"}` with `isError: false`):

```jsonc
"test_mcp_tool": { "name": "get_scan_count", "arguments": {} },
"test_json_match": { "status": "success" }
```

The tool's text blocks, joined, are read as one JSON value, and held to
the check only once the call is neither a JSON-RPC error nor an
`isError` answer.

A `browser_session` way in's test asks the site itself, and may say it is
not signed in only because the site did not answer (`uber auth status`
prints `"signedIn": false` in an outage too). So its flag fails the
member's own `Test connection`, and in the background counts as not
reached, never as signed out.

It fails closed: output cut short, not one JSON object or list, a path
missing or any other value (`"true"`, `1` and null are not `true`) fails
the check. The cleanup runs whatever it found. What the reason says
differs by test. A `test_args` check is said in the manifest's words,
never with what the test printed. A `test_mcp_tool` check adds the
tool's answer, every kept value scrubbed, as its errors are (see **A
stdio MCP server's own check** below), so setup shows InBody's own
`Login failed: …`. Paths are parts of letters,
digits, `_` and `-` joined by `.` (at most 128 bytes): a part names an
object's field, or, all digits, a list's item by its place from 0. Values
are true/false, a number, one line of text (at most 256 bytes) or null;
at most 8. It needs `test_args` or `test_mcp_tool` on the same way in:
never beside a site's own check or a bare handshake, which print no JSON
of the test's own (the manifest check and the hub both refuse one). Beside
`test_args` it needs a node that says `integration_runtime_v3`; beside
`test_mcp_tool`, one that also says `integration_mcp_probe` and
`integration_mcp_json_probe`. The hub sends neither to an older node: it
asks for that machine's pill.dev to be updated. A hosted (`remote_mcp`)
server's key check does not read it yet.

`logout_args` is the tool's own sign-out (`["auth", "logout"]`), run for
the owner on the profile's machine (`integration.owner_step` with `step:
"logout"`, under the profile's own way in), so a sign-in with another
account or other access starts clean; once it exits 0 the profile is kept
as signed out until a check passes again. It needs a node that says
`integration_runtime_v3`.

`login_args`, `test_args`, `test_cleanup_args`, `logout_args` and `vault.unlock_args` are
the host's own setup steps, run for the owner and never by an agent: they
may run what `blocked_subcommands` and `blocked_flags` keep from agents
(Microsoft 365 blocks `login` for agents and signs its owner in with
`["login", "--authType", "deviceCode", "--output", "json"]`).

`telegram_auth` (`{ "modes": ["qr", "phone"] }`) is the built-in Telegram's alone: a plugin
of your own is refused it. The hosting machine signs in itself, straight to Telegram, by a QR
or a phone number and code (and a cloud password), and seals the session with the profile's
secrets there. It takes no `login_args` or `logout_args`, needs `test_mcp_tool`, and asks for
nothing: it signs in with Pill's own Telegram app, so it has no `fields` or `secrets`. Only a
machine whose Pill says `integration_telegram_auth`, and `integration_telegram_default_app` (it
holds that app, as every official build does), is sent one.

`permissions` (optional, on any way) says in words what each level lets agents
do, and is what "Can do" lists as the member connects and on the profile:

```json
"permissions": {
  "read_only": ["Read tickets and their comments", "Look up customers and organizations"],
  "standard": ["Read tickets, customers and organizations", "Reply to, assign and solve tickets"]
}
```

Two to five short lines a level, and only levels in
`runtime.capability_tiers`. A way that words one level words every level it
offers: one left out falls back to its plain line, beside lists that say more.
Say everything the level allows, including what a
lower level also allows; two levels held to the same rules and scopes say the
same list. Write what agents can do, never a scope:
`oauth.scopes` and `remote_mcp_oauth.scopes` are what the sign-in asks the
service for, and are never shown. A way with no `permissions` says the level's
own plain line ("Reads and makes changes").

`scan_hint` (optional, on a `qr_code` way only) says where on the phone the
code is scanned, and is shown under the QR: `"In WhatsApp, open Linked
Devices and tap Link a Device."`. One line, not blank, at most 120
characters.

`local_secret_import` (optional) is a built-in's alone: a plugin of your own
is refused it. On the owner's one click the hosting machine reads the way's
one secret itself, read-only, from an app signed in there, and keeps it
sealed beside the profile's other secrets: the value never crosses the wire
and is never shown or typed. It names one of a closed list of importers Pill
carries in its own code, never a path or a query:

| `local_secret_import` | Reads | Only for |
|---|---|---|
| `flighty_macos_app` | The account token in the Flighty app for macOS's own database, kept as `FLIGHTY_TOKEN` | `dev.pill.flighty`, on macOS |

Such a way is `api_key_guided` with exactly one secret, a text one whose
`env` is the importer's own, and its `os_support` is the importer's one
system (`["macos"]`). The import is the whole sign-in: no `fields`,
`login_args`, `login_stdin_code`, `login_complete_args`, `oauth` or `vault`
beside it. The way's test still runs, as for any `api_key_guided` way. Only
a machine whose Pill says `integration_local_secret_import` is asked to read
one; an older one is told to update first.

No manifest says anything of **Use existing sign-in**: it is Pill's own, for
twelve built-ins alone. As the Connect sheet of one opens, the machine
chosen looks for the sign-in that built-in's own CLI or app keeps there, and
the sheet offers it. Nothing is copied until the owner presses. Then the
machine copies the sign-in into a profile folder of its own, runs the way's
own test there, and makes it the profile's only if the test passes; a copy
that does not pass is deleted and the profile is as it was. So is it where
the owner cancels meanwhile (`integration.profile_local_signin_cancel`, by
the press's own `attempt`), and where the machine stops half way: it is put
right at the next start. Whose sign-in it is goes on the profile in the same
write as the check that passed. No secret, path or program output leaves the
machine, and no Keychain is asked: a CLI that keeps its sign-in there reads
as not signed in.

| Built-in | Read on the machine | Not taken |
|---|---|---|
| AWS | The `default` profile's key in `~/.aws/credentials`, else `~/.aws/config`; sealed | A profile that either file gives a role, IAM Identity Center or a credential program; anything set in either file's `[DEFAULT]`, which every profile shares; files the AWS CLI itself could not read |
| GitHub | The active `github.com` account in `gh/hosts.yml` | Other hosts and accounts |
| Cloudflare | `cloudflare/config/default.json`, where it holds no `refresh_token` | A sign-in that renews itself, which is what `cf auth login` gives; named profiles |
| Google Cloud | The active account in `gcloud`'s `credentials.db`, with its project, region and zone | Other accounts; one that impersonates a service account or reads its credentials elsewhere |
| Vercel | `com.vercel.cli/auth.json`, where it holds no `refreshToken` | A sign-in that renews itself, which is what `vercel login` gives now |
| Fly.io | `access_token` in `~/.fly/config.yml`; sealed | |
| Railway | `user.token` in `~/.railway/config.json`; sealed | The hour-long token `railway login` gives now |
| Netlify | The current user's token in `netlify/config.json`; sealed | |
| Heroku | `api.heroku.com` in `~/.netrc`; sealed | |
| PlanetScale | `~/.config/planetscale/access-token`, on Linux | |
| Tailscale | Nothing: `tailscale status` must say it is running | |
| Dia | Nothing: said to be there, and set up by its macOS permission | |

A sign-in whose refresh token is replaced as it is used (Cloudflare,
Vercel, Railway's hour-long one) is never offered: Pill checks a profile
about every 15 minutes, and the first program to renew a shared one signs the
other out.

Each file must be a plain one of the owner's own that nobody else may write
(gcloud's two settings files may be their group's to write, but only where
that is still the owner alone: a group of their own with nobody else in it, or
a folder on the way that lets nobody else through), reached through no link from the home folder on. gcloud's database is
read from a private copy of the files that were checked, the log SQLite keeps
beside it included.

A mode does not show an access list, so those are looked at too, on the file
and on each folder on the way (from the home, or the folder the CLI's own
variable names). A sign-in is refused where its file has one, or
none can be ruled out, unless a folder on the way shuts everyone else out: the
owner's, with no permission for anyone else in its mode (`0700`), and with no
such list itself.

| System | No list | Anything else |
|---|---|---|
| Linux | Neither a POSIX access list nor a default one (`ENODATA`) | Refused, a file system that keeps none of these lists included: it may keep others |
| macOS | No extended access list (`ENOENT`), on a volume that keeps them (`_PC_EXTENDED_SECURITY_NP`), or one whose every entry denies, as macOS's own `everyone deny delete` on a home does | Refused: any entry that allows, one of a kind not known, a list that cannot be read, or a volume that keeps none (some network homes) |

Google Cloud's copy is the same token the machine's own `gcloud` signs in with,
and `gcloud auth revoke` ends every sign-in the account gave `gcloud`, on every
machine. So a profile that has a copy is marked, in its own folder, and signing
it out never runs `gcloud`: Pill's copy goes, with the profile's folder and kept
secrets, and the machine's own sign-in stays. Signed in again as the same
account, it is marked still, for a new token is revoked with the old. Once it
has signed in as another account, the shared one is taken out of the profile,
the log SQLite keeps beside its database emptied, then the mark goes, and its
sign-out revokes as any does. While another program reads that database its log
cannot be emptied: the mark stays until the next sign-in.

A Google Cloud profile that was signed in on its own is held to the same as it
is signed out. Where any account in it is also one the machine's own `gcloud`
is signed in to, whatever its case, `gcloud` is not run: Pill's copy goes, every
account in the profile with it, and nothing is revoked at Google. Another
account that was in the profile stays valid there until it is revoked at Google,
and the sign-out says so. The machine's own accounts are those in
`~/.config/gcloud` and, where the node's environment sets `CLOUDSDK_CONFIG`, in
the folder it names. Where the accounts of any of these cannot be read, nothing
is revoked either, and the sign-out says so. With no account in both, or no
`gcloud` sign-in on the machine, `gcloud auth revoke --all` runs. No other
built-in's sign-out is held back this way.

Where the machine is gone or silent before it says how an adoption went, the
profile may have either sign-in: it is kept as not checked yet, under no
account's name, until a check says. Not where it was signed in another way
meanwhile, or where the order was never sent.

Only a hub that offers `feat:local_signin_adopt`
asks, and only a machine whose Pill says `integration_local_signin_adopt`.

`import_from` (optional, on one of `auth.providers`) is a built-in's alone too: a
plugin of your own is refused it. It names other built-ins whose connected
profiles this way can be set up from, on the owner's one press
(`integration.profile_import`):

```jsonc
"import_from": [
  { "integration_id": "dev.pill.emails",      // a built-in's manifest id
    "provider_id": "fastmail",                // its way in; left out where it has one
    "fields": { "email": "email" },           // this way's field: the other's
    "secrets": { "password": "password" },    // this way's secret: the other's
    "scope_mismatch_hint": "..." }            // said where the vendor refuses it (below)
]
```

Every field and secret the way requires is named, each a text one, on an
`api_key_guided` or `oauth_pkce` way whose secrets a machine keeps. The new
profile is made with the values first; the secret then goes one of two ways,
never to a screen, an answer or a log:

- One the other profile's machine keeps is copied there by that machine
  (`integration_profile_secret_copy`), so both profiles are on it.
- An OAuth client's own secret, which the hub keeps with the other profile's
  sign-in, is handed to the new profile's machine by the hub. The other's
  tokens never are.

A profile whose copied values are not the other's is refused.

`scope_mismatch_hint` is one line of at most 200 characters. On an
`api_key_guided` way it is said where the vendor refuses what was copied. On an
`oauth_pkce` way it is said while the page waits for the approval: a client that
takes one account alone (Google's personal one) refuses any other on its own
page, and Pill hears nothing of it.

`setup_steps` (optional, on one of `auth.providers`) is what that way alone
needs done at the vendor before signing in (Google's CalDAV API turned on),
in the shape of the integration's own `setup_steps`. The sign-in sheet draws
them in their place, by the same rules, for that way.

A live sign-in may ask its owner for something: a poll's `parsed.prompt` says what (`phone`,
`code` or `password`), and `integration.owner_step_input` (`integration_owner_step_input` for a
thread, never with a password) answers it. The answer goes to the sign-in's own machine and is
kept nowhere.

A `browser_session` way's `login_args` opens a window on the owner's own
screen, and runs at a terminal: its standard input and output are a
pseudo-terminal on the profile's machine, its standard error a pipe (so
uber-cli's `uber login`, which opens its window only when `stdin` and
`stdout` are terminals, opens it there rather than asking for `--phone`).
Nothing is typed into that terminal (but for a `device_code` way's one key,
[`login_terminal_enter_on`](#device-sign-ins)), output processing is off, and
it is never the node's own. The setup sheet runs it as a live sign-in
(`integration.owner_step_start`, ended when the sheet closes). The
session's 15 minutes is Pill's ceiling, not the CLI's wait: `uber login`
gives up after its own `--wait`, 5 minutes (`300` s) unless the way's
`login_args` passes a longer one (it takes 30 to 900), and then exits 1
saying the sign-in was not finished in time, which the sheet shows as the
step failing. Every other step, and every agent's run, stays on pipes.
Only a machine whose Pill says `integration_owner_step_terminal` (macOS
and Linux) is sent such a sign-in; an older one is told to update first,
never left to run it on pipes.

**A sign-in finished with a pasted code.** Some tools sign in from any browser, with nothing listening on the
machine: they print a page, the member approves there, and the page shows
a code to give back. Such an `oauth_pkce` way says where the code goes,
one way or the other:

```jsonc
// The tool waits for the code on its standard input (gcloud).
"login_args": ["auth", "login", "--no-launch-browser", "--force"],
"login_stdin_code": true

// The tool prints the page and ends; a second step takes the code (Firebase).
"login_args": ["login", "--no-localhost"],
"login_complete_args": ["login", "{code}"]
```

`{code}` is exactly one whole argument of `login_complete_args`, filled in
on the profile's machine alone. The setup sheet opens the page, takes the
code in one field and hands it over once: it is never recorded, never kept
in the browser's outbox, never logged, and scrubbed from everything the
tool prints. A code is at most 4096 bytes with no space or control
character; one that starts with `-` is refused as an argument unless the
argument before it is `--`. A way like this needs no `oauth`: the tool
brings its own client. Only a machine whose Pill says
`integration_owner_step_input` is sent one; an older one is told to update
first.

#### Device sign-ins

A `device_code` way signs in with the tool's own command or, where the
tool's own would not keep each profile's sign-in apart, with none.

**The tool's own (`login_args`).** What it prints is read as it comes: the
code, the page to enter it on and how long it works, from its JSON or its
words. An address in words is taken for the page only if nothing says it is
something else (terms, a privacy policy, documentation, a changelog,
releases), and one the tool says it opens, or whose path is a sign-in's,
replaces one that is not. Five keys, each optional and only beside
`login_args`:

| key | |
|---|---|
| `login_url_only` | `true`: the tool prints a page to approve on and no code (`flyctl auth login`), so setup shows the page alone. |
| `login_complete_args` | With `login_url_only`, never with `login_terminal`: the page may show a code instead, to a member approving anywhere but on the profile's machine (`["auth", "login", "--code", "{code}"]`). `login_args` keep running and finish by themselves once approved on that machine; setup also shows a field for the code, and a code given there finishes the sign-in in this second step. One the tool turns down can be pasted again. `{code}` is as above, and needs `integration_owner_step_input`. |
| `login_same_network` | `true`: the service takes the approval only from the network the profile's machine is on (`heroku login` compares addresses), so setup says so unless the member is at that machine. |
| `login_terminal` | `true`: the tool refuses to sign in without a terminal (`netlify login`), so it gets one, as a `browser_session` way's does. Needs `integration_owner_step_terminal`. |
| `login_terminal_enter_on` | With `login_terminal`: what the tool prints before it waits for a key (`"Press any key"`, `heroku login`), 1 to 64 printable ASCII characters. Once either of its outputs holds these words the machine types one line end into the terminal, once; nothing else is ever typed. Needs `integration_owner_step_terminal_enter`. |

**The machine's own (`oauth`).** With `device_url`, `token_url`, `client_id`
and `token_env`, and no `login_args`, the profile's machine runs OAuth's
device grant (RFC 8628) itself and no program: PlanetScale's `pscale auth
login` keeps one Keychain entry for every profile, and reads
`PLANETSCALE_API_TOKEN` instead where it is set.

```json
"oauth": {
  "device_url": "https://auth.example.com/oauth/authorize_device",
  "token_url": "https://auth.example.com/oauth/token",
  "revoke_url": "https://auth.example.com/oauth/revoke",
  "client_id": "a-public-client-id",
  "scopes": ["read_user"],
  "token_env": "EXAMPLE_API_TOKEN"
}
```

The access token is kept with the profile's secrets on that machine, under
`token_env`, and never reaches the hub or a screen; every run, and
`test_args`, need it. A sign-out posts it to `revoke_url`, if there is one,
and forgets it. It must be a bearer token, and is not renewed: once the
service ends it, the check fails and the owner signs in again. It is for a
`cli` alone, needs `test_args`, and takes no `secrets`, `logout_args` or
`aws_sso`; its addresses, client id and scopes (one list) are written out,
each address `https` on a host `permissions.network` names. Such a profile
keeps this way in: another is added to sign in another way. It needs a node
that says `integration_oauth_device`.

**A stdio MCP server's own check.** Many `stdio_mcp` servers ignore their
arguments, read their key only when a tool is called, and exit `0` once
their input closes, so `test_args` cannot prove a key there. Such a way
gives `test_mcp_tool` instead: one cheap, read-only tool and its fixed
arguments.

```json
"test_mcp_tool": {
  "name": "perplexity_search",
  "arguments": { "query": "Perplexity API", "max_results": 1, "max_tokens_per_page": 256 }
}
```

The hosting machine starts the server in the profile, with the profile's
variables and kept secrets, as the owner's own step. It sends
`initialize`, then `tools/list`, and calls the tool only if the server
lists it with `annotations.readOnlyHint: true` and not
`destructiveHint: true`. A JSON-RPC error or an `isError` answer fails the
check, as does an answer that does not say what the way's
`test_json_match` says (see `test_json_match` above). The answer's text,
with every kept value scrubbed, is the reason setup shows. The first line
of the server's stderr is added only where the tool never answered (the
server would not start, broke the handshake, listed no such read-only
tool or went quiet), never beside the tool's own answer, where it is only a log (FastMCP's `INFO: Processing
request of type ListToolsRequest`). The server and everything it started are ended afterwards.
The name is spelled as MCP spells one (`A-Z`, `a-z`, `0-9`, `_`, `-` and
`.`, at most 128 characters). The arguments are sent as written, at most
4 KiB as JSON, and never hold a secret, since the server reads its secrets
from its environment. `test_mcp_tool` is only for
`runtime.mode: "stdio_mcp"`, or an `api_key_guided` way of a
`runtime.mode: "remote_mcp"` server, and never on the same way as
`test_args`. A
`stdio_mcp` way with neither is checked by its handshake alone
(`initialize` and one `tools/list` page). One with `test_args`
(EdgarTools' `--test`) runs them like any program's. Where a manifest has
several ways in, the profile must name its own: a probe never falls back
to the handshake alone. A node older than this check is never sent one:
the hub asks for that machine's pill.dev to be updated.

**A hosted MCP server's key check.** An `api_key_guided` way of a
`remote_mcp` integration runs no program, so it takes no `test_args`,
`test_cleanup_args`, `login_args` or `logout_args`, and must give
`test_mcp_tool`: a server may list its tools to anyone, so a listing never
proves the key. The hub itself opens a session with the server over
HTTPS, the key sent as `auth.remote_mcp_api_key` says, lists its tools and
calls the check tool once, only where a Read-only grant may call it (see
`read_only_enforcement` under [hosted MCP servers](#hosted-mcp-servers)).
A `401` says the key was refused; a JSON-RPC error or an `isError` answer
fails the check, and the key itself is never in what setup shows.

For a few built-in integrations whose free tools never read the key, Pill
also knows an address of the service's own that does. After the tool call the
hub sends that address one `GET` with the key in a header, both as the member
tests the profile and in the background health check. It is always a public
`https://` address whose host the manifest names in `permissions.network`,
and a redirect is never followed. A `401` there says the key was refused; any
other answer that proves nothing fails the check and keeps the key. Where a
successful answer would be billed, it fails the check too, and Pill stops
checking that profile in the background until a test passes. No manifest field
asks for this, and a plugin of your own is never checked this way: its key goes
to its own server alone.

OAuth addresses (`authorize_url`, `token_url`, `device_url` and
`revoke_url`) may name a field in braces; filled with a profile's values,
each is checked again when it is used: a public `https://` host, no user,
and each value a plain name (letters, digits, `.`, `_`, `-`), so a value
never adds a path, a query, a fragment or another host. A host on this
machine or its network (`localhost`, a private or tailnet address,
`*.local`, `*.internal`, `*.home.arpa`, a single label) is refused for
an address pill itself is sent to, while a `url` field may name one: a
self-hosted server the tool reaches.

A profile keeps its way in (`provider`) and its non-secret values
(`fields`, by input name). The hub checks them against that way's
`fields`: only the fields and ports it asks for, each one line with no
ASCII control character (`\r` and `\n` included), a select one of its
options, a port 1 to 65535, a `url` an `https://` address with a host and
no user, a `host` a plain host name with an optional `:port`, a `pattern`
matched whole; each `required` field given. `U+0085`, `U+2028` and
`U+2029` count as control characters too.
Each value then reaches the program in its field's `env`.

### Hosted MCP servers

A `remote_mcp` integration is called by the hub itself. Its sign-in and
its tools are held to these rules, whatever the server says:

- **Its address.** `runtime.remote_mcp_url` is a public `https://`
  address. It may name a `select` field of the way in, whole (`{region}`)
  or by a `vars` part (`{region.tld}`), and no other input: each option's
  value is a plain DNS name piece (letters, digits, `.`, `_`, `-`, no
  `..`, no `.` at either end), so every host it reaches is the manifest's
  own and is listed in `permissions.network`. It is filled in one pass and
  checked again whole when the hub calls it.
  A vendor that gives each company its own subdomain may instead name one
  `text` field, once, as the one name right after `https://` and before a
  fixed domain of two or more names
  (`https://{subdomain}.example.com/mcp`), and no other placeholder; never
  in a `remote_mcp_servers` bundle. The path is fixed, with no query or
  fragment. The field is required, its `pattern` takes one DNS label alone
  (BambooHR's manifest has one to copy), and `permissions.network` names
  `*.example.com`, that very domain. Whatever the pattern says, the
  hub takes only a lowercase DNS label (1 to 63 letters, digits and `-`,
  never `xn--`; upper case is refused, not folded) and reads the finished
  address back: `https` to exactly that name under that domain, with no
  user or port. The domain is one the vendor runs: a shared suffix
  (`co.uk`, `github.io`) would let a typed name reach a stranger.
  The last case is the member's own server
  (`auth.remote_mcp_api_key.allow_custom_host: true`): only for one server
  in `remote_mcp_url`, never a `remote_mcp_servers` bundle, and only where
  every way in is `api_key_guided` and says `allow_custom_host`. Right
  after `https://` the address may then name one required `url` field
  (`https://{endpoint}`, `https://{server}/fixed/path`) or a `host` field
  followed by its own port or a written one
  (`https://{host}:{port}/services/mcp`, `https://{host}:8089/mcp`); any
  other placeholder is a `select`. The rest is a fixed path: no user,
  query, fragment, `.` or `..` piece, or escape that hides one
  (`%2e`, `%2f`). The member's value is held to a public `https://`
  address when the profile is saved and again each time the hub calls it,
  no redirect is followed, and the key is kept for that host and port
  alone: a profile whose address changes is asked for its key again.
- **Discovery.** The server's `WWW-Authenticate: Bearer` challenge may
  name its RFC 9728 metadata; it is read there only on the server's own
  origin. Where it names none, or a public `https://` one on another origin
  (never fetched), the server's own
  `/.well-known/oauth-protected-resource<path>` is read, then the root. The
  metadata's `resource` must be the server's address exactly, and each
  authorization server's RFC 8414 metadata must name the issuer asked for
  exactly, offer PKCE `S256`, and keep every endpoint on a public
  `https://` host with no fragment. Any mismatch stops the sign-in.
- **Where it signs in.** The authorization server, and its authorization,
  token and registration endpoints, must be on the server's own origin or
  on a host `permissions.network` names, at the standard port. Any other is
  refused, an authorization server before it is asked anything, and the
  error names the host to add, so list every host your server's sign-in
  uses. A sign-in kept already goes on renewing where it was made. Where
  the address is one company's subdomain, only a host written out whole
  counts: another company's subdomain is refused, though the `*.` covers
  it.
- **Coming back.** The address the browser returns to must carry this
  sign-in's `state`. Its `iss` (RFC 9207), where it has one, must be the
  authorization server; one with none is refused where the server's metadata
  says it always sends it (`authorization_response_iss_parameter_supported`).
- **Where it connects.** Each host is resolved once, every address it
  gives must be public (never private, loopback, link-local, tailnet or
  cloud metadata), and the connection is made to those addresses alone,
  so a name that answers differently later (DNS rebinding) never reaches
  inside. HTTPS only.
- **Whose sign-in.** A sign-in is kept for the address it was made at: its
  host, port and path (`/tenant-a/mcp` and `/tenant-b/mcp` never share one),
  or its whole origin where that is the `resource` the server declares. A new
  version of the plugin that moves the server to another path asks for a new
  sign-in. A profile whose region or subdomain changes is signed out at once,
  until its owner signs in again: its tokens are never sent, or renewed,
  for the new address, and a sign-in under way for the old one is refused.
  A kept client secret goes only to the issuer it was kept for: where the
  new address signs in at another issuer (BambooHR's, one per subdomain)
  it is asked for again; where both share one, it is used again for the
  same client.
- **Tokens.** Every authorization, code exchange and refresh names the server
  as its RFC 8707 `resource`, just as the server's metadata writes it. A JWT
  access token that names an audience (an `aud` that is not empty) must name
  this server, or one of `token_audiences` on the issuer's own origin (a
  built-in's may be on a subdomain of the issuer's host, or, in a token whose
  `iss` is that issuer, be a name that is no address or the root of this
  server's own origin, or, where `iss` is that issuer or the root of its
  origin, a name that ends in any UUID), or, for a built-in alone, the
  `audience` of a `sibling_audiences` entry for this very server: on another
  host under one registrable domain with the server's and the issuer's, in a
  token whose `iss` is that issuer or the entry's optional pinned `issuer`,
  which counts only byte for byte and on the token endpoint's own origin. What
  was granted is the
  token answer's `scope` together with a JWT access token's `scope` and `scp`
  claims (`scp` is how Microsoft Entra ID and Okta say it; each a
  space-separated string or a list of strings), which are read whether or not
  the answer says `scope`, so neither the answer nor one claim can ever hide a
  wider grant. An answer `scope` that is not a string, or a claim that can't be
  read, never verifies a Read-only grant; an answer `scope` of `null` says
  nothing. A claim that names nothing (`null`, blank or an empty list) is
  passed over where the answer says what was granted, and otherwise verifies
  nothing. Where nothing says what was granted, the scopes asked for count (RFC
  6749 5.1), unless `require_granted_scope` is set. A refresh asks for no
  scopes, so it renews what was granted even where that is less than was asked
  for. Its answer is read the same way; where it says nothing of the grant, the
  one before it stands (RFC 6749 6). A Read-only grant held by scopes holds
  only while the latest grant said does. A token endpoint that fails
  for now (a 403, 404 or 5xx, or no answer) signs nobody out, and a token still
  good is used meanwhile. No redirect is followed, and answers are read to a
  size limit.
- **Tools.** A tool whose `_meta.ui.visibility` is given and does not
  list `"model"`, or whose `_meta["openai/visibility"]` is given and is not
  `"public"` (an MCP App's own button), is hidden from agents and refused
  if called. `_meta` is taken out of every tool agents see and out
  of every call's result and content, so a token meant for an app's view
  never reaches a model. A tool that is unknown or listed twice is refused.
  Where `runtime.tier_tools` lists the grant's level (or one above it),
  only the tools it names are listed or called, at every level.
- **Fixed headers.** `runtime.remote_mcp_headers` names up to 16 headers
  the hub sends with every MCP request to the server (each of a
  bundle's), for a switch the vendor reads from one:
  `{"x-vendor-mode": "split"}`. A name is lower case (a letter, then
  letters, digits and `-`, at most 64, not ending in `-`) and never one a
  sign-in, the connection or the MCP transport sets (`authorization`,
  `cookie`, `host`, `content-type`, `mcp-*`, `proxy-*`, `sec-*`; the
  schema lists every one). A value is 1 to 256 printable ASCII
  characters, no space at either end, written out: no `{` or `}`, and
  never a secret, since a manifest is public. They go to the MCP server
  alone: finding the sign-in, registering a client and the token requests
  carry none. Where they change, an open session is ended and opened
  again. A plugin of the owner's own may name them too, held to the same
  checks.
- **Several servers, one sign-in.** `runtime.remote_mcp_servers` names a
  bundle instead of `remote_mcp_url`: one to 16 servers, each
  `{ "id", "name"?, "url" }`, behind the profile's one sign-in (Google
  Workspace's Gmail, Drive, Calendar... servers share one Google grant).
  Each is a server of its own to a thread, named `<integration>_<id>`
  (`google-workspace_gmail`). Ids are a lowercase letter, then lowercase
  letters and digits (no `-` or `_`, so no two profiles' servers read as
  one name), at most 24; ids and addresses are each named once; each
  address is held as `remote_mcp_url` is, and each host written out is in
  `permissions.network`, since every one is sent the sign-in.
  The sign-in is found at the first. Before the browser is opened, every
  other server's RFC 9728 metadata is read (its `resource` its own
  address) and must name that same authorization server, or the sign-in
  stops. The kept sign-in remembers which servers it was made for: one a
  later manifest adds is signed out until the owner signs in again. The
  first must take the new token; the others are tried at the same time,
  each for at most 8 s, and one that does not take it or does not answer
  (an API not turned on in the account) leaves the rest usable. Only
  packages pill ships may name a bundle: a plugin of the owner's own is
  refused one (its approval does not list every host the sign-in goes
  to yet) and names one server in `remote_mcp_url`.
- **Confirmations (elicitation).** The hub answers a server's
  `elicitation/create` itself, never the harness: as a session opens it
  says it takes form elicitation alone (`capabilities.elicitation:
  {"form": {}}`), whatever the harness said. Each request is read
  strictly (form mode only, never `url`; a message of at most 2,000
  characters; at most 16 fields, each a string, number, integer, boolean or
  a pick from at most 32 options) and the sign-in's own secrets scrubbed
  from it, then the owner is asked in **Inbox**, on the asking thread: one
  approval carrying the server's message, then each field once it is
  approved. The ask is addressed to the member who started the thread
  (else the workspace's owner), never to a Hive or a parent thread, even
  for a project's thread or a helper, and only that member answers it,
  never their Assistant for them, and each yes is for that one
  confirmation (an `always` is taken as a yes); it
  names where it acts as `{integration} · {server name} · {host}` (the
  server's name where a bundle gives one). A yes is marked used before the server hears it and is
  sent as `accept` with the fields' values held to their types; a no, or
  an answer that does not fit its field, as `decline`; an ask nobody
  answers before the call's own time runs out (less a few seconds to send
  the answer), or that is withdrawn, as `cancel`, and the ask is
  withdrawn. The answer is posted under a fresh sign-in, renewed once
  where the server refuses it. A harness never answers one: a response
  from it that carries an elicitation's `action`, or names an
  elicitation the hub is answering, is refused. Anything else is
  declined unasked.
  So a server's send, share and delete tools that need a confirmation
  (Google Workspace's `/mcp/v1`) can be offered.

`auth.remote_mcp_oauth` is optional, and only for `remote_mcp_oauth`:

| key | |
|---|---|
| `registration` | `auto` (left out): the member's own client where `client_id` is given, else a Client ID Metadata Document where the server takes one and `cimd_url` names it, else dynamic client registration (RFC 7591, a public client with a loopback redirect). `dcr`, `cimd` or `byo_client`: that one only. |
| `cimd_url` | The document's address, which is the client id: a public `https://` address with a path, no query, no fragment. `cimd` takes no secret and no other client id. |
| `client_id` | Written out, or one field whole (`{client_id}`). `byo_client` needs it. |
| `client_secret` | One text secret whole (`{client_secret}`), never a secret written out. Needs `client_id`. |
| `redirect_uri` | A loopback address (`http://127.0.0.1:port/`, `localhost`, `[::1]`) or a public `https://` one, or one field whole. Written here, it is the only one used. Left out: the hub's own callback, or a pasted-back `http://127.0.0.1:51180/`; where the server refuses to register one, the next is tried, `http://localhost:51180/callback` last. A client the member made (`client_id`) is sent one address: the hub's own callback where its name is a public one, else `https://app.pill.link/oauth/callback` where the screen can have its return, else `fallback_redirect_uri`. |
| `fallback_redirect_uri` | A built-in's alone, with `client_id` and no `redirect_uri`: as `oauth.fallback_redirect_uri` (Xero: `http://localhost:51122/`, since it takes no `127.0.0.1`). |
| `token_endpoint_auth_method` | `none`, `client_secret_basic` or `client_secret_post`. Left out: agreed with the server, and refused where it takes none of them. A declared `none` (a public PKCE app) is taken even where the server lists only secret methods, as Xero does: the sign-in still needs PKCE `S256` and never sends a secret. |
| `scopes` | One list, or a list per level, as `oauth.scopes`. Left out: the server's own. |
| `read_only_enforcement` | What holds a Read-only grant, never advisory: `tool_annotations` (left out: only tools with `readOnlyHint: true` and never `destructiveHint: true`), `oauth_scopes` (a sign-in with the `read_only` scopes alone, checked against what was granted) or `both`. `oauth_scopes` and `both` need `read_only` in `runtime.capability_tiers` and a `read_only` list in `scopes`. |
| `token_audiences` | Audiences a JWT access token may name in `aud` besides the server's own address (RFC 9728 `resource`), for an authorization server that mints every token for one audience of its own (Xero: `https://identity.xero.com/resources`). Each written out whole: a public `https://` address, no user, query, fragment, placeholder or wildcard, on a host in `permissions.network`. The hub takes one only where it is on the discovered issuer's own origin (scheme, host and port), matched exactly; for an integration Pill ships, also on a subdomain of the issuer's host, on the same port (Zoom: `https://oauth.zoom.us` under `https://zoom.us`). An integration Pill ships may also list a name that is no address (ElevenLabs: `elevenlabs-api`; 1 to 128 letters, digits, `-` and `_`, the first a letter or digit), or the root of the server's own origin (Attio: `https://mcp.attio.com` for `https://mcp.attio.com/mcp`; never another path, host or port), each taken only in a token whose `iss` is the discovered issuer. Or it may list a name that ends in `/{uuid}`, which stands for any one UUID in lower case (Atlassian names the member's site: `ari:cloud:jira::site/{uuid}`), taken only in a token whose `iss` is the discovered issuer or the root of its origin. In any other plugin `{uuid}` is refused with the manifest. Any other `aud` is refused: the root of the server's origin too, unless it is listed. |
| `sibling_audiences` | Audiences on a host beside the server's own that a JWT access token may name in `aud`, each for one server alone. A list of `{ "resource", "audience", "issuer"? }` (Drata: `https://mcp.drata.com`, `https://mcp-us.drata.com` and `https://drata-prod.us.auth0.com/`). Only an integration Pill ships may list any: in any other plugin one is refused with the manifest. Each address is written out whole: a public `https://` address, no user, query, fragment, placeholder or wildcard, on a host in `permissions.network`. The hub takes `audience` only at the server whose address is `resource`, so one region's never counts at another's; only where its host is beside both that server's and the discovered issuer's (another host under one registrable domain by the Public Suffix List, the same port, never an IP address); and only in a token whose `iss` is the discovered issuer or the pinned `issuer`. `issuer` is optional: the `iss` the tokens carry where the metadata names a proxy, matched byte for byte, and only on the exact origin (scheme, host and port) of the discovered token endpoint. The discovered issuer still counts beside it, it widens no other rule, and one server has one at most. No entry may be listed twice, nor one server given two pins, in another spelling (host case, `:443`, a bare `/`) either. All of it is held again at every refresh. |
| `require_granted_scope` | `true`: a Read-only grant held by scopes counts only where the server said what it granted (the token answer's `scope`, or a JWT access token's `scope` or `scp` claim). An opaque token whose answer leaves `scope` out, or a JWT with neither claim, then verifies nothing. Left out (`false`): a server that says nothing is taken to have granted what was asked for. Only with `read_only_enforcement` `oauth_scopes` or `both`. |
| `extra_params` | Up to 8 more query parameters for the authorization address, for a server that wants one said there before it lets a sign-in renew itself (Dropbox: `"token_access_type": "offline"`, or the sign-in ends after four hours). Held to the same rule as `oauth.extra_params`: keys are lower case (`^[a-z][a-z0-9_]{0,31}$`), values plain (`^[A-Za-z0-9._~-]{1,64}$`), and never one reserved for the sign-in itself: `response_type`, `client_id`, `client_secret`, `redirect_uri`, `scope`, `state`, `code_challenge`, `code_challenge_method`, `resource`, `request`, `request_uri`, `response_mode`, `code_verifier`, `grant_type`, `refresh_token`, `access_token` or `audience`. The hub checks them again as it makes the address, and stops the sign-in where the server's own authorization address already carries one. Never a secret: the address is opened in a browser. |

```json
{
  "auth": {
    "flow": "remote_mcp_oauth",
    "remote_mcp_oauth": {
      "scopes": {
        "read_only": ["simulators.read", "apps.read", "offline_access"],
        "standard": ["simulators.read", "simulators.write", "apps.read", "apps.write", "offline_access"]
      },
      "read_only_enforcement": "both"
    }
  }
}
```

`auth.remote_mcp_api_key` is optional, and only for `api_key_guided` on a
`remote_mcp` runtime. A key goes to one server, never a bundle. Every key
may be left out: the way's one secret, sent as `Authorization: Bearer
<key>`, a Read-only grant held by tool annotations.

| key | |
|---|---|
| `secret` | The secret sent, by name: one required text secret of the way. Left out: the way's only secret. |
| `header` | The header it goes in, written exactly in lower case: `authorization` (left out, as `Bearer <key>` or as `auth_scheme` says), `x-api-key`, `api-key` or `x-browser-use-api-key` (each the key bare). No other header is taken. |
| `auth_scheme` | The word before the key in `authorization`: `bearer` (left out, `Authorization: Bearer <key>`) or `api_key` (`Authorization: ApiKey <key>`, as Elasticsearch and Kibana take one). No other word is taken, and it is refused beside any other `header`. A fixed header the server wants as well (Kibana's `kbn-xsrf: true`) goes in `runtime.remote_mcp_headers`. |
| `read_only_enforcement` | What holds a Read-only grant, never advisory: `tool_annotations` (left out: only tools with `readOnlyHint: true` and never `destructiveHint: true`) or `tool_allowlist` (only the tools `read_only_tools` names, and never one with `destructiveHint: true`, for a server that annotates nothing). |
| `read_only_tools` | The tools a Read-only grant may list and call: 1 to 64 tool names, each named once. Needed with `tool_allowlist`, refused otherwise; the way's `test_mcp_tool` must be one of them. Never beside `runtime.tier_tools.read_only` (with `tool_annotations`, that list holds a Read-only grant instead), and every one is named by `runtime.tier_tools.standard` and `admin` where they are listed. |
| `allow_custom_host` | `true`: the server is the member's own, named in `runtime.remote_mcp_url` by a `url` or `host` field (see **Its address** above). Left out (`false`): the address is the manifest's. |
| `test_reaches_only` | `true`: the way's `test_mcp_tool` never reads the key (the server answers it for anyone, and its only call that reads one is billed or changes something). A test that passes then says the server was reached, never that it took the key. Left out (`false`): `test_mcp_tool` proves the key. |

```json
{
  "auth": {
    "flow": "api_key_guided",
    "secrets": [{ "name": "api_key", "env": "EXAMPLE_API_KEY", "label": "API key", "create_url": "https://example.com/keys" }],
    "test_mcp_tool": { "name": "list_things", "arguments": {} },
    "remote_mcp_api_key": {
      "header": "x-api-key",
      "read_only_enforcement": "tool_allowlist",
      "read_only_tools": ["list_things", "get_thing"]
    }
  }
}
```

### What a sign-in asks for

A sign-in is drawn from two lists, in this order:

- **`fields`**: what the member types or picks that is **not secret**: a
  site, a server, an email, a region, an organization, a client ID. Kept
  with the profile and shown again on a second sign-in.
- **`secrets`**: what goes into pill's sealed secret prompt: a key, a
  token, a password. It reaches the program only in its `env` variable,
  is never shown again and never leaves the machine that keeps it.

| `fields[]` key | |
|---|---|
| `name` | The input's name, `snake_case`: unique among the fields, their ports and the secrets of one way in. |
| `label` | The vendor's own name for it, in sentence case: "Site", "AccessKey ID". |
| `type` | `text` (left out), `email`, `url` (an `https://` address), `host` (a server's name) or `select`. |
| `env` | Where the program reads it. Left out when the value goes into a config the node renders. |
| `default`, `placeholder`, `hint`, `pattern`, `required` | As on a secret. `required` defaults to `true`. An optional field left blank takes its `default`, also when a value kept before is cleared: for a field that may stay empty, give a `placeholder` and no `default`. |
| `code` | An identifier or a path: set in code type. |
| `options`, `none` | `select` only. Each option is `{ value, label, hint?, set?, vars? }`: `set` moves other inputs by name (`{ "imap_port": 993 }`; another `select` only to one of its own options), `vars` gives named parts an address may use (`{ "app": "app.datadoghq.eu" }`). `none` is what it says before a choice. |
| `port` | `host` only: `{ name, default, env? }`, a port beside the server's name. |
| `create_url`, `create_label`, `create_note`, `permissions` | For a value made on a page that is not secret (an access key's ID, an app's client ID). |

| `secrets[]` key | |
|---|---|
| `name`, `env`, `label` | Its keystore key, its variable, and the vendor's name for it. |
| `kind` | `text` (left out), or `file`: a key file (a service account's JSON), kept sealed like any secret and written to a private file on the hosting machine only while a command runs, its path given in `env`. |
| `create_url` | The exact `https://` page where it is made. |
| `create_label` | The step's title, where "Create a/an " and the label is not it: "Create an AccessKey pair". |
| `create_note` | One line on where to look on that page. Not drawn where the sheet draws `setup_steps`: put what the member must do in the steps. A client from before the guide still shows it. |
| `permissions` | What to tick on that page, by level, in the vendor's own words: `{ "read_only": ["Zone: Read"], "standard": ["Zone: Read", "DNS: Edit"] }`. Written to be read, never as a raw tag: "Repository: Read", not `read:repository`. Only levels in `runtime.capability_tiers`. |
| `hint`, `placeholder`, `pattern`, `required` | As before. |

Inputs that share a `create_url` are one step. A `create_url` (and an
`oauth` address) may name another input of the same way in braces:
`https://{server}/settings/user/security` (a `url` or `host` field gives
its host and path, a `text` field its value) or
`https://{site.app}/organization-settings/api-keys` (a `vars` entry of the
option picked). A secret is never put into an address. `oauth.client_id`
may be one field whole, `{client_id}`, where the member brings their own
app (WHOOP).

An address is at most 2 KiB (2048 bytes) and names at most six distinct
inputs; longer, or naming more, is refused before any placeholder in it is
filled in.

Inputs are not tied to one flow: a browser sign-in may ask for a server
first (GitLab), and a vault for its address (OpenBao).

A rendered config file (Himalaya's, vdirsyncer's) only ever holds the
values of `fields` and `preset`. A secret is read from the environment or
a command at run time, never written into a file. Where an integration's
ways reach different kinds of backend (Calendar & Contacts: iCloud and
Fastmail by address, Nextcloud by server and user, Google by its own
client), each way gives the values its backend needs, and the config is
rendered from the template for that way (`profiles.seed_files[].providers`),
not from one shared set of names.

### Several ways in

Where an integration is reached in more than one way (a calendar at
iCloud, at Google or on a server of its own; GitLab by browser or by
token), `auth` lists `providers`, two or more, instead of `flow`. Each is a
whole sign-in of its own flow, with the keys above:

```jsonc
"auth": {
  "providers_label": "Provider",            // "How to connect" for methods
  "providers": [
    { "id": "icloud", "name": "iCloud", "note": "With an app-specific password",
      "flow": "api_key_guided",
      "fields": [{ "name": "email", "label": "Apple Account email", "type": "email" }],
      "secrets": [{ "name": "password", "env": "VDIRSYNCER_PASSWORD", "label": "App-specific password",
                    "create_url": "https://account.apple.com" }],
      "preset": { "caldav_url": "https://caldav.icloud.com" },
      "test_args": ["--version"] },
    { "id": "custom", "name": "Another server", "note": "With its address and your password",
      "flow": "api_key_guided",
      "fields": [{ "name": "caldav_url", "label": "Calendar address", "type": "url" }, ...],
      ... }
  ]
}
```

- `auth` has `flow` or `providers`, never both. A provider's `id` is
  unique and never changes once shipped: a profile remembers it, "Sign in
  again" keeps it, and another way is another profile.
- `preset` gives a way's fixed values under the input names another way
  asks for, so the program gets the same named values whichever way was
  taken. It never holds a secret.
- `env_overrides` sets variables of the way's own on every run of its
  profiles, their sign-in, sign-out and check too: the tool's switch for
  the kind of account (`{ "MS365_MCP_ORG_MODE": "true" }`, Microsoft 365's
  work accounts). At most 8, values plain (letters, digits,
  `. _ , : + -`), and never a variable a profile, a secret, an input,
  `runtime.env_overrides` or a level sets, nor one pill reserves. Never
  for `remote_mcp`.
- A way that is `api_key_guided` may leave out `test_args` when the
  program has no call that proves the key, and the hub proves it with a
  probe of its own (`SITE_CHECKS` in `crates/hub/src/integrations.rs`). A
  single way always gives one,
  or, for a `stdio_mcp` server, `test_mcp_tool`. Every `api_key_guided`
  way of a `remote_mcp` server gives `test_mcp_tool`, and never
  `test_args` (see **A hosted MCP server's key check** above).
- `instead` recommends another integration over that one way, as
  `{ id, says }`: Email's Gmail way recommends Google Workspace. The sheet
  names it above the way's own fields, which stay usable, with a button that
  sets it up. Unlike the manifest's own `instead`, `says` is one whole
  sentence, of at most 180 characters and ending in a stop, with no
  invisible characters (bidi or zero-width marks). `id` is another
  integration, never this one; where the catalog does not show it, nothing
  is recommended.
- A manifest with only `flow` and `secrets` is drawn as it always was.

### What a removed profile leaves

A machine keeps a profile's folder and secrets under its slug, so a profile of
the same slug added later must find nothing of the one before. The hub notes
each machine a profile is used on before the first order that may leave anything
there, and keeps that list across its own restarts.

- **Removed, or its integration disconnected:** what it kept goes from every one
  of those machines, the ones it was moved off included. So does what the profile
  made for a Git account kept, as that account is removed.
- **Given another slug:** what it kept under the old one goes the same way. It is
  not checked any more, and signs in again under the new one. A sign-in the hub
  itself keeps stays, and is handed over again.
- **Moved to another machine:** its sign-in stays on the machine it left until
  the profile is removed. Nothing runs there under it any more, but for what ends
  or asks after something it began there (a cloud session, a spend request).
- **A machine away, or that refuses:** it is asked twice more, then the owner's
  assistant is told, once for each integration and machine. Until that machine
  says it is done, no order, trigger or MCP server of a profile added under that
  slug starts there: its first one has the old sign-in wiped first, or is refused.
  Nobody is told of a machine where the profile made for a Git account left no
  sign-in, as with a token the hub keeps: it was never used there, or only health
  checked. It is asked the same way, and a failure is only logged. One tested
  before the hub kept this list, and not used since, may have left a sign-in
  there, so its owner's assistant is told.
- **A part the machine could not delete** (a program shut its user out of it, and
  it was moved aside) is told to the owner's assistant and holds nobody up:
  nothing of it is under the profile's name any more.

Not covered: a machine a profile had left before the hub kept this list, and one
that is no longer paired.

### Browser extensions

`flow: "extension_pair"` is for a tool driven through a browser extension
that talks to the integration's own helper program on the same machine
(Your Browser, through BrowserSkill). Setup has three steps: install the
extension from its store, pair it with a one-time link, and verify it live
until a real round trip works. Everything is described in
`auth.extension_pair`:

| Key | |
|---|---|
| `extension_name` | The extension's name, as its store shows it, with who makes it. |
| `stores`, `stores_label` | One per browser: `{ browser, name, label, url }`. `name` is the choice ("Chrome"), `label` the store's button ("Chrome Web Store"), `url` its page, opened in that browser. `browser` is one of `chrome`, `edge`, `brave`, `chromium`, `opera`, `vivaldi`, `firefox`, `safari`, each once. `stores_label` names the choice ("Browser" left out). A store's page is on that browser's own store: the Chrome Web Store for Chrome (and Brave, Chromium and Vivaldi), Edge Add-ons for Edge, Opera's, Mozilla's and Apple's for theirs. |
| `trust_disclosure` | What the member trusts, said before anything runs: one entry per paragraph, the first the one they agree to. May name `{browser}` and `{machine}`. |
| `enable_instructions` | Said while the extension is awaited: "Add the extension to {browser}, then turn on its connection." |
| `daemon_args`, `stop_args` | Start the helper's local service when it is not running (`["daemon", "start"]`; left out, `pair_args` starts it), and stop it (`["daemon", "stop"]`). `stop_args` runs for a cancelled setup; left out, only a service the hosting machine started itself is ended. It also runs after Pill updates the program, where `profiles.config_dir_scope` is `per_machine` and there is no `daemon_args`: once every browser `browsers_args` lists says `"session_count": 0` and no call of Pill's is running, the old version's service is stopped, and `verify_args` must start it from the new one. A service whose version Pill never noted is stopped once too, if a browser is paired. On Linux the service is started in a systemd scope of its own where there is a user session, so restarting the node leaves it running. |
| `pair_args`, `pair_link_regex` | The program's own command that prints a one-time pairing link (`["daemon", "pair"]`), and how the link is found in its output. The link is a secret: it is never shown, logged or kept. The machine that made it puts it on its own clipboard; only where the member is at that machine and its clipboard tool fails does the page they have open there copy it. It never goes to another device. |
| `pair_ttl_secs` | How long a link lasts: 30 to 3600 seconds, 300 left out. |
| `pair_instructions` | Where in the extension the link is pasted. |
| `pair_note`, `test_note` | The pairing and test rows' second lines: why it is paired, what the test does. A line's limits: at most 56 characters, no space at either end, no full stop. `test_note` comes with a smoke test, and only then. |
| `pair_optional` | Whether an unpaired connection may still finish setup. Left out, `false`: pairing is part of connecting. |
| `pair_replace_args` | Prints a link that replaces one browser's pairing, for "Pair again": holds `{browser_id}`. |
| `verify_args`, `verify_poll_ms` | A read-only health check, polled while setup waits (500 to 60000 ms, 2000 left out). |
| `browsers_args` | Lists the connected browsers, as JSON (`["browsers", "--json"]`): an array, or an object with the array under `browsers`, `items`, `data` or `connected`. Give each its `session_count`, the number of sessions open in it: `stop_args` runs after an update only while every one says `0`, and a count left out is taken for one open. |
| `devices_args` | Lists the pairings kept, as JSON (`["daemon", "devices", "--json"]`): each with its browser's id (`browser_id`) and its `status`, `active` once the browser proved it. Give it where `browsers_args` does not say which browsers are paired; left out, only what `browsers_args` says counts. |
| `smoke_test_args`, `smoke_cleanup_args` | A short live round trip, and what undoes it: a smoke test always has its cleanup, so the session is always stopped. `smoke_test_args` may hold `{browser_id}`, to test one paired browser; `smoke_cleanup_args` may hold `{session_id}`, the session the smoke test started. |
| `revoke_args`, `revoke_one_args` | Revoke every pairing (when the integration is disconnected), and one browser's (when its profile is removed; holds `{browser_id}`). |

Each argument list takes at most its own placeholder, whole: `{session_id}`
in `smoke_cleanup_args`, `{browser_id}` in `revoke_one_args`,
`pair_replace_args` and (optionally) `smoke_test_args`, and none anywhere
else.

The words the sheet shows may name only `{browser}` and `{machine}`
(`trust_disclosure`, `enable_instructions`, `pair_instructions`), lower
case and whole; the two notes name nothing.

The browser is one machine's, so an `extension_pair` integration runs
`mode: "cli"` with `execution_locality: "local_host_only"`, `per_machine`
true. Other machines and sandboxes reach it through the machine that
keeps it by default, until the member turns that off in Settings. Where
the tool runs one service per machine for every
browser paired there (Your Browser's `bsk`, on port 52800),
`profiles.multi_profile` is `true` and `profiles.config_dir_scope` is
`per_machine`: one config folder per machine, each profile one paired
browser, addressed by `{browser_id}`.

**Setup-only lists.** Every list in `extension_pair` is the program's own,
run argv-only, by the hosting machine's setup and by nothing else. An
agent's call never reaches them: the subcommands that pair, revoke or
rotate a pairing belong in `blocked_subcommands` (Your Browser blocks
`daemon pair`, `daemon revoke` and `daemon rotate`), and these lists are
not checked against it, since setup is what runs them. The runner also
scrubs anything `pair_link_regex` matches from every output of
the program, an agent's call included, so a link printed by mistake never
reaches a transcript.

## Project access

An integration holds one or more named profiles (`GitHub · Work`,
`GitHub · Personal`). A project reaches an integration only through a
grant, and a grant carries a capability tier from the integration's
`capability_tiers` (`read_only`, `standard` or `admin`):

- **A specific profile**: `(integration, profile, tier)`. The project's
  threads see and use that profile only.
- **The whole integration** (`all_profiles`): `(integration, all_profiles,
  tier)`. Every profile of it, including ones added later.

A profile a project is not granted is invisible to that project's threads.
When a thread needs an integration or a profile its project has not been
granted, it asks with `integration_request_access`: the member sees the
integration, the profile and the tier asked for in Inbox, and
approving it adds the grant.

## Event triggers

`triggers[]` declares events a routine can wait on: `prs.opened`,
`messages.new`, `deploys.failed`. They are outbound only. There are three
kinds, and the schema accepts no other field, so nothing can declare a
listener:

- **`stream`**: `command_args` starts a long-running call that keeps an
  outbound connection open (WebSocket, SSE, long-poll, or a local watch
  such as IMAP IDLE or `imsg watch`) and prints one JSON event per line.
  `pill-node` supervises it, restarts it with backoff, and stops it when
  the routine pauses. A stream has no `poll_interval_secs`.
- **`poll`**: `command_args` runs every `poll_interval_secs` (at least 5;
  the member may slow it) and prints what is new since `{cursor}`, as a
  JSON array or one JSON object per line, oldest first (or as set by
  `items_path` and `order`, see
  [Poll pages: envelope and order](#poll-pages-envelope-and-order)).
  `cursor_field` names the field that becomes the next cursor. The cursor
  is kept durably per profile.
- **`mcp_poll`**: a `poll` of an MCP server (`runtime.mode` `stdio_mcp` or
  `remote_mcp`), and the only kind one takes. It runs no command: it calls
  one of the server's own tools that only reads
  ([Polling an MCP tool](#polling-an-mcp-tool-mcp_poll)).

`dedupe_key` names the field that identifies an event, so one already seen
is never passed on twice. Join 2 to 4 with `+` to know an event by all of them
together: with `id+updated_at` an issue is an event again each time it is
updated. Put the id that never changes first: a `newest_first` page tells an
item that changed from an older one by that first field alone. (The event's `item_id` is then the values joined with U+001F.) An event missing
one of them is known by its whole payload instead. `event_schema` describes an event's payload. pill
wraps each event as `{integration_id, profile_id, event_type, item_id,
cursor, timestamp, payload}` and hands it to routines. Routines bring
debounce, caps, quiet hours and loop prevention with them. A trigger runs on
the node that hosts the integration (a remote MCP's in the hub, which holds
its sign-in); the agent it wakes runs wherever its project runs.

On a node, a trigger runs in the OS's own sandbox, as
[a call from elsewhere](#where-it-runs-nodes-sandboxes-and-the-hub) does:
it reads no file of the person's own, no OS keychain answers it, and it
reaches only `permissions.network`. A tool that needs more of its machine has
to say so, or its trigger fails at every poll: it is `local_host_only` or
`macos_node_only`, or declares `permissions.files` or
`permissions.os_permissions`. Its triggers then run as the machine's own runs
do, still with the manifest's words alone and every check of them kept.
Declare a folder of the person's own that a CLI has to read (iMessage's
`~/Library/Messages`). A state folder that a variable can move into the
profile's own need not be declared, unless the CLI also needs something else
the sandbox denies.

**Scheduled polls and filter scripts.** A routine can also call any
integration on a schedule and run a filter script over what comes back
before an agent is woken:

1. The routine runs the call (through the hub when the integration lives on
   another node).
2. The filter script drops what was seen before and what does not matter,
   in code.
3. If nothing passes, the run ends as `skipped`. No agent wakes and no
   model tokens are spent. Otherwise only what passed is handed to the
   agent.

A filter or trigger script written or changed by an agent waits for the
member's approval in Inbox before it runs. `filter_script_supported:
false` marks a trigger whose events must reach the agent whole.

### Poll pages: envelope and order

By default a poll prints its page as a top-level JSON array of objects, or
as one JSON object per line (blank lines skipped), **oldest first**. Two
optional fields on a `poll` trigger cover APIs that page another way:

| Field | Default | Meaning |
| --- | --- | --- |
| `items_path` | left out | A dotted path to the array of events when the poll prints **one JSON object**: `"data"` for `{"object": "list", "data": [...]}`, `"result.items"` for a nested list. Each part is ASCII letters, digits, `_` or `-` (a digit-only part without leading zeros indexes an array: `pages.0.events`, never `pages.01.events`); at most 16 parts and 256 bytes. |
| `order` | `"oldest_first"` | `"oldest_first"` or `"newest_first"`. With `"newest_first"` the node reverses each page before reading it, so events still go out oldest first and the cursor moves to the **newest** event in one poll. It expects the cursor flag to return the events *immediately newer* than the cursor (as Stripe's `--ending-before` does); an API that returns the newest page past the cursor would skip events in a burst larger than one page. |

Rules:

- Both fields are only for `poll` and `mcp_poll`. A `stream` takes no `items_path`, and
  its `order` can only be `"oldest_first"` (left out, normally). The
  manifest check and the schema both refuse anything else.
- With `items_path` set, the whole output must be one JSON object, and the
  value at the path must be an array of objects. If the path is missing,
  is not an array, or holds anything other than objects, the poll fails
  and its cursor does not move. Empty output counts as no events.
  Some APIs leave the list out when it is empty: Search Console's answer has
  no `rows`. Say so with `"missing_items_empty": true`, and a missing last part
  of the path is an empty list. A missing parent (`data` in `data.rows`) still
  fails. So does an answer that reads as an error, itself or any object on the
  way to the path: a field named `error...` or `fault`, a `message`, a status or
  code of 400 or more, a `status` of `error` or `failed`, or `success` or `ok`
  that is false. Leave it out otherwise: a missing path is how one written wrong
  is found.
  (With `diff_fields`, it may hold a map instead: `items_key_field`, below.)
- Without `items_path`, the old rules apply exactly. Leaving both fields
  out keeps a manifest's behaviour, and its wire form, exactly as before.
- Each poll reads at most 256 items of its page, starting from the
  oldest (counting items already seen). If a page has more, the cursor
  stops on the 256th item read, and the next poll continues from there.
- **The same newest page each time** (`newest_first` and no `{cursor}`). When an
  item is deleted, an older one slides onto the end of the page. It is noted and
  not passed on: it stands below something seen before, unchanged, on a page
  that lists no more than it did. An item whose id is known already is passed on
  wherever it is listed, when another field of its `dedupe_key` changed, and says
  nothing of those below it. If nothing on the page is as it was, all of it is
  passed on.
- **Catching up.** A first poll that reads by `{cursor}` passes nothing on until
  one finds nothing new, for at most 50 polls. A `newest_first` page is caught
  up as soon as it is read, if it holds at most 256 items, so a busy mailbox is
  heard from its second poll.

How priming works with a newest-first API that pages by `--ending-before
{cursor}` (Stripe's `events list`):

1. The first poll has no cursor, so the flag holding `{cursor}` is dropped
   and the API returns its newest page (`evt_100`, ..., `evt_1`). The node
   reverses it, notes every event as seen, passes nothing on, and sets the
   cursor to `evt_100`. The page was read from its newest, so the trigger is
   caught up.
2. The next poll (`--ending-before evt_100`) returns `"data": []`: no past
   events are passed on.
3. Later, `[evt_103, evt_102, evt_101]` arrives. It is reversed and all
   three go out oldest first in one poll, and the cursor moves to
   `evt_103`.

```json
{
  "triggers": [
    {
      "kind": "poll",
      "id": "payments.succeeded",
      "name": "Payment succeeded",
      "command_args": ["events", "list", "--type", "payment_intent.succeeded", "--ending-before", "{cursor}", "--limit", "100"],
      "poll_interval_secs": 60,
      "cursor_field": "id",
      "dedupe_key": "id",
      "items_path": "data",
      "order": "newest_first"
    }
  ]
}
```

### Poll quiet ending: `empty_exit`

Some CLIs end a list that found nothing with an error code instead of an
empty page: jira-cli's `issue list` exits `1` and prints `No result found
for given query` to stderr. By default a non-zero exit fails the poll, so a
quiet poll would show as failed every interval. `empty_exit` names that
ending, and the node then reads it as an empty page:

| Field | Rules |
| --- | --- |
| `code` | The exit code that means "nothing found": 1 to 255. |
| `stderr_contains` | Text its stderr holds when nothing was found: one line, not blank, at most 128 bytes. |

The node reads a poll as empty only when all three hold: the exit code
matches, stdout is empty (only white space), and stderr contains the text.
Any other ending is still a failure (a rate limit is still a rate limit),
so a sign-in or network error is never read as quiet. `poll` only: a
`stream` refuses it.

```json
"empty_exit": { "code": 1, "stderr_contains": "No result found" }
```

### How an answer is read: exit codes, empty output

A poll that ends with 0 printed its answer. Two fields cover a program that says
so another way (`empty_exit` covers one that found nothing and ends with another
code):

| Field | Meaning |
| --- | --- |
| `accepted_exit_codes` | Up to 8 codes, 1 to 255, its program may end with and still have printed its answer: `bao status` ends with 2 for a sealed vault, and prints the same JSON. It counts only when what it printed is one whole JSON object or array. Anything else is still a failure. |
| `empty_stdout` | Up to 4 texts it prints, whole, when it found nothing and ends with 0: `""` for nothing at all, else its words (`"No workflow runs found"`). Read as an empty list, so a first poll of one is a baseline and what comes next is new. Without it, blank output says nothing of a state, and words are a failure. |

Both are a `poll`'s alone.

### What may be kept: `field_allowlist` and `retention`

An answer can hold a secret, or data its provider lets nobody keep. With
`field_allowlist`, only the fields it names are read, and the rest goes before
anything is kept, compared or passed on:

```json
"field_allowlist": ["id", "name", "status", "spec.name", "domains.name"]
```

- Up to 64 dotted paths. A field named is kept whole. A path goes through each
  item of a list on its way (`domains.name` keeps each domain's name alone).
- It names every field the trigger reads: `cursor_field`, `dedupe_key`,
  `diff_fields`, and what `filter_fields` read of an item (`snapshot.<path>`).
  The manifest is refused otherwise.
- Why a poll failed then says nothing the program or server said: not its output,
  its error output, a tool's `isError` text or its `error_field`, for any of them
  may hold another field. It keeps the exit code, and how long it was told to
  wait. Run the command yourself to read the rest.

A trigger keeps cursors, the ids it has seen and the fields it watches, on the
machine that runs it (a hosted server's in the hub). An integration's
[`retention`](#retention) holds for those too. With `derived_max_days`,
what was not read again within that many days is forgotten, whether or not the
trigger still runs. With `purge_on_disconnect`, all of it goes when the profile
is disconnected, removed or signed out; a machine that is away then is asked once
it is back.

### Values within a query or a JSON argument

A value put into a query's text could end its string and add to the query. Write
where it goes so that it cannot:

| Placeholder | Becomes |
| --- | --- |
| `{quoted:<name>}` | The value as a double-quoted literal, its `"` and `\` escaped. For GraphQL, GROQ and KQL. |
| `{sql:<name>}` | The value as a single-quoted literal. For SQL and HogQL, whose dialects escape apart: a value with a `'` or a `\` is refused. |
| `{json:<name>}` | One of the trigger's `json_args`, filled and written as one JSON word. |

```json
"command_args": ["api", "listSiteDeploys", "--data", "{json:body}"],
"json_args": { "body": { "site_id": "{param:site}", "per_page": 50 } }
```

```json
"command_args": ["documents", "query", "*[_type == {quoted:type} && _updatedAt > {quoted:cursor}] | order(_updatedAt asc)"],
"cursor_start": "1970-01-01T00:00:00Z"
```

- `cursor` names the cursor; no parameter may be called that beside these.
- `{quoted:...}` and `{sql:...}` bring their own quotes: they stand outside every
  string of the query, and touch no quote, letter, `@` or other placeholder. A
  query that uses them holds no block string (`"""`), `$$` string or `/*`
  comment, no backslash before a quote in a string, and no quote or value in a
  line comment (`#`, `//`, `--`): query languages read each of these apart. It fills
  nothing as plain text beside them: not `{cursor}`, nor a `string` parameter as
  `{param:<name>}`. They work in `command_args`, in `json_args` and in an `mcp_poll`'s `tool_args`.
- A parameter within a query in `command_args` is `required`: the query would go
  whole without it. So is `cursor_start`, what the cursor is until there is one,
  when a query there reads `{quoted:cursor}`.
- `json_args` hold up to 4 objects or arrays, a `poll`'s alone, filled exactly as
  [`tool_args`](#polling-an-mcp-tool-mcp_poll) are: a value keeps its type, and
  one whose parameter is not set is left out with its name.
- `{json:<name>}` is a word of its own or a flag's whole value
  (`--data={json:body}`).

A machine on an older Pill is never sent a trigger that uses any of these three
sections: the trigger waits, and says to update it.

### Parameters: `params`

A trigger watches everything its command returns. `params` lets a routine
narrow the call itself, to one repository or one flight:

```json
"command_args": ["search", "prs", "--repo", "{param:repo}", "--created", ">{cursor}", "--json", "number,url"],
"params": {
  "repo": {
    "type": "string",
    "description": "Only this repository, as OWNER/REPO. Left out: every repository.",
    "pattern": "[A-Za-z0-9][A-Za-z0-9_-]*/[A-Za-z0-9._-]+",
    "max_len": 140,
    "flag": "--repo"
  }
}
```

| Field | Default | Rules |
| --- | --- | --- |
| `type` | | `string`, `integer` (as `42` or `-5` is written, never `042` or `+42`) or `boolean` (`true` or `false`). |
| `description` | | What it is, for whoever fills it: one line. |
| `required` | `false` | A routine that leaves it out is refused. |
| `pattern` | | A `string`'s: a regular expression the **whole** value matches, whether or not it says `^` and `$`. Rust's `regex` syntax, at most 512 bytes. |
| `max_len` | `256` | A `string`'s longest, in bytes: at most 1024. |
| `flag` | | The flag it is the value of, just before it in `command_args`. Never with `mcp_poll`. |

At most 16 per trigger, each named in lower-case letters, digits and `_`,
and each used in `command_args` as `{param:<name>}`. A value only ever
fills an argument, never a shell's words:

- **Not set.** The word that holds the parameter is left out, with the
  `flag` before it, as `{cursor}` is on a first poll. `--repo={param:repo}`
  goes whole and needs no `flag`.
- **Never beside `{cursor}`.** A word that fills both is refused: a first poll
  has no cursor, and would drop the parameter with it.
- **Never a subcommand.** A parameter is a flag's value, or a word of its
  own that is not the first and, for a `string`, has a `pattern`.
- **Never a flag, a path or a second line.** A value that is empty, starts
  with `-`, holds a control character (tab, line break, NUL) or names a path
  outside the integration's folder is refused. One exception: an `integer`
  with a `flag` may be negative.
- **Filled once.** A value that itself says `{cursor}` or `{param:x}` stays
  that text.

The hub checks the values, and the filled command against the manifest's
blocked subcommands and flags, when the routine is saved and each time it is
sent. The machine that runs it checks both again before every run. Changing a
parameter starts the trigger's state afresh: the next poll only takes note.

### Filters: `filter_fields`

`filter_fields` names the parts of an event a routine may filter on without
a script, as dotted paths into its payload (at most 32). Leave it out and
the trigger takes no filter. Name only fields the output really carries: a
filter on one that is never there passes nothing on.

```json
"filter_fields": ["chat_jid", "sender_name", "is_from_me"]
```

A routine then gives a [`match_filter`](#routines-the-trigger-and-gate-json-shapes).
It is read in code on the machine that runs the trigger: no script, no agent
and no model tokens, and an event that does not match never leaves that
machine. `filter_script_supported: false` is about scripts alone and does not
refuse one.

### Polling a state: `diff_fields`

Some commands print what is so now, not what is new: `uber rides status`,
a flight, a build. A `poll` with `diff_fields` watches such a state and
passes on an event only when one of those fields changes:

```json
{
  "triggers": [
    {
      "kind": "poll",
      "id": "rides.status_changed",
      "name": "Ride status changed",
      "command_args": ["rides", "status", "--json"],
      "poll_interval_secs": 15,
      "items_path": "result",
      "dedupe_key": "trip.uuid",
      "diff_fields": ["state", "trip.status"],
      "subscription_only": true,
      "filter_fields": ["changed_fields", "current.state", "snapshot.trip.status"]
    }
  ]
}
```

- **What it prints.** One JSON value, or the one at `items_path`: an object;
  `null`, for nothing now (every watched field is then null, or the list is
  empty); or an array of at most 1,000 objects, told apart by `dedupe_key`,
  which an array must have. Anything else, a missing `items_path` included,
  fails the poll and changes nothing (`missing_items_empty` works here too, for
  a list). So does one object with none of the `diff_fields`, and an array where
  an item had one at the last poll and nothing has any now: its shape changed,
  and no change would be seen. An array whose items never had one still tells
  what is added and removed. Name at least one field that is always there;
  `null`, there or on the way to it, counts, and one object that is `{}` is
  nothing now. `empty_exit` says it found nothing, as
  `null` does. Blank output says nothing about the state: it changes nothing,
  and does not count as the first poll.
- **The first poll takes note** and passes nothing on.
- **Then each change is one event**, with this payload:

  ```json
  {
    "change": "changed",
    "previous": { "state": "Dispatching", "trip.status": null },
    "current": { "state": "OnTrip", "trip.status": "EnRoute" },
    "changed_fields": ["state", "trip.status"],
    "snapshot": { "state": "OnTrip", "trip": { "status": "EnRoute" } }
  }
  ```

  `previous` and `current` are keyed by the whole path. `item_id` is the value at `dedupe_key`. If the event
  would pass 64 KiB, `snapshot` is null and `snapshot_dropped` is true.
- **An array is compared item by item**, by `dedupe_key`. `change` says what
  happened to each: `changed`; `added`, for one not listed before (`previous`
  is null); or `removed`, for one no longer listed (`current` and `snapshot`
  are null, `previous` is what it was). A command that lists only the newest
  few drops old items as new ones come, and each is a `removed` event. Set
  `"emit_removed": false` for such a list: one that goes off it is no event, and
  stays known, so it is no `added` one if it comes back. Leave it on where
  leaving the list means something (an open pull request that was closed), and
  let a listener filter on `change` (`not_eq` `removed`). An object is always
  `changed`.
- **A `removed` event has only `previous`.** A filter on `current.<field>` or
  `snapshot.<path>` therefore passes on additions and changes and never a
  removal. To let a listener pick removals too, watch the field it would pick by
  (`diff_fields`) and name `previous.<field>` in `filter_fields`.
- **A map of items.** Where `items_path` holds an object whose values are the
  items (`{"Peer": {"<key>": {...}}}`), `items_key_field` names the field each
  is given its key as (`"items_key_field": "peer_key"`). An item that has a field
  of that name already fails the poll.
- **Choose fields that hold still.** A countdown, a position or a timestamp
  is a change at every poll.
- **Filters** read that payload: `change`, `changed_fields` (with `contains`),
  `current.<field>` and `previous.<field>` for a watched field with no dot
  in it, and `snapshot.<path>` for any other.
- It takes no `cursor_field`, `{cursor}` or `order`, and is never a `stream`.

The watched fields of the last poll are kept with the trigger's cursors, on
the machine that runs it, readable by its user alone. Changing `diff_fields`
starts them afresh.

### Not for routines: `subscription_only`

A routine stays on until someone turns it off, so its trigger runs around the
clock. Where that is not safe (a private API that may close the account of
whoever polls it all day), set `"subscription_only": true`. The hub then
refuses the trigger to every routine and View, when one is saved and each time
it would be sent. Only a live subscription, which ends by itself, may use it.

### Live subscriptions

A thread waits on a trigger with `integration_subscribe`: one chat, one
repository, one ride. It names the integration, the trigger, and, as a routine
does, `params` and a `filter` on the trigger's `filter_fields`. Each event that
matches wakes the thread; those within `debounce_ms` come as one message. It
ends after `ttl_secs` (two hours unless it says, a day at most) or
`max_events`, when its thread is archived, or when the thread may no longer
use the profile. No one is asked for a yes: only what the manifest declares
runs, on a profile the thread may use already. A hub offers it by the product
feature `integration_subscriptions`, which every hub says unless told to
leave it out.

There, a trigger runs once on its machine for everyone who listens to it with
the same parameters: routines, Views and threads. The hub reads each one's
filter, so write `filter_fields` for what a listener would pick by: of an event
too long to pass on whole, those fields are kept, up to 1 KB each.

### Polling an MCP tool: `mcp_poll`

An MCP server's trigger calls one of its tools every `poll_interval_secs`:

```json
{
  "triggers": [
    {
      "kind": "mcp_poll",
      "id": "messages.new",
      "name": "New message in a chat",
      "tool_name": "list_messages",
      "tool_args": { "chat_id": "{param:chat}", "topic_id": "{param:topic}", "limit": 50 },
      "params": {
        "chat": { "type": "string", "description": "The chat's id or username", "required": true },
        "topic": { "type": "integer", "description": "One topic of a forum" }
      },
      "poll_interval_secs": 20,
      "items_path": "results",
      "order": "newest_first",
      "dedupe_key": "id",
      "empty_text_match": ["No messages found"],
      "error_text_match": ["An error occurred"]
    }
  ]
}
```

| Field | Default | Rules |
| --- | --- | --- |
| `tool_name` | | Required. The tool, by the exact name its server lists. |
| `server_id` | | Required on a bundle, refused elsewhere: which of `runtime.remote_mcp_servers`, by its `id`. |
| `tool_args` | `{}` | The tool's arguments: at most 4 KiB, nested at most 8 deep. |
| `empty_text_match` | | Up to 8 texts (128 bytes each). An answer that is no JSON and holds one means nothing was found. |
| `error_text_match` | | Up to 8 texts. An answer that is no JSON and holds one means the tool failed. Looked for first. |
| `error_field` | | A dotted path in the tool's JSON that is there only when it failed. A flag works too (`truncated`): `true` is a failure, said by the field's name. |
| `text_format` | `json` | What the tool's text answers are written in. `indented`: laid out as YAML is, with texts unquoted; for a `remote_mcp` only, since a machine on an older Pill reads JSON alone. JSON is read whichever it is. |

It takes no `command_args` or `empty_exit`, and none of these fields is taken
by the other kinds. `items_path`, `order`, `cursor_field`, `dedupe_key`,
`diff_fields`, `params`, `filter_fields` and `subscription_only` mean what they
do for a `poll`.

**Only a tool that reads.** Three checks, each on its own:

1. The manifest is refused where the tool's name says it changes something
   (`send_message`, `run_query`). Where the way in gives
   `remote_mcp_api_key.read_only_tools`, that list decides instead: a tool not
   on it is refused, whatever its name.
2. Before its first call in a session, the server's own `tools/list` must give
   the tool once, with `readOnlyHint: true` and no `destructiveHint: true`. A
   server that annotates nothing needs `read_only_tools` or
   [`runtime.tier_tools.read_only`](#runtime) to name the tool; one that says
   `readOnlyHint: false` is refused whatever that list says.
3. A remote MCP's tool must also be allowed at the level the place is given.

A trigger whose tool fails 2 or 3 calls nothing, and says why.

**Arguments.** `{cursor}` and `{param:<name>}` are filled in text values, never
in an argument's name:

- `"{param:topic}"`, a parameter whole, becomes it in its own type: `7`, `true`
  or `"seven"`. A cursor is always text.
- Within a longer text (`"after:{cursor}"`) it is put in as text. A `string`
  parameter used so needs a `pattern`: the tool may read that text as a query.
- A value whose parameter is not set, or that reads `{cursor}` on a first poll,
  is left out with its name. One text never fills both. An object left with
  nothing in it for that goes too (`"assignee": { "$is": "{param:assignee}" }`);
  one you write empty, and a list, stay.
- Values are put into the JSON itself, never pasted into its text, so none can
  add an argument, close a string or change a type. They are held to `type`,
  `pattern` and `max_len` as any parameter; there are no flags, so an `integer`
  may be negative and `flag` is refused.

**What to know an event by.** A poll that is not of a state needs `cursor_field`
or `dedupe_key`. Many tools have no way to ask for what is new: give
`dedupe_key` alone and let each poll read the newest page. Pick a page and an
interval that a busy hour does not outrun, since what falls between is missed.

**Reading the answer.** JSON is read from `structuredContent`, else from the
first text in `content` that is JSON, or is JSON after a first blank line (a
server that heads its answer with the request it made). With
`text_format: "indented"`, only the first text in `content` is read, as JSON
whole or as objects and lists laid out as in YAML: one field a line, a list's
items each under a `-`, a text of several lines under a `|` (or `|2`, which says
how much further in it is). A text is taken as it stands, quotes, colons and all
(`title: Fix: the login`), so a real YAML document may not read. `null`, `true`,
`false`, whole numbers, `[]` and `{}` are what they say, even where someone wrote
one as a title. A line that fits nowhere makes the whole answer a failure. Then:

- `isError: true` is always a failure. So are an empty answer, and words that
  neither list names. A failure moves no cursor and changes no baseline.
- The two text lists read only an answer with no JSON in it (and what stands
  before the blank line), never the JSON: a message someone wrote may say
  "An error occurred". For the same reason, an `indented` answer of several
  lines that does not read is a failure whatever it says.
- An `indented` answer of plain fields alone that names an error
  (`Error: Unauthorized`) or a `Retry-After` is a failure or a wait, with no
  `error_field` needed.
- An answer that says it is rate limited, and a `429`, make the trigger wait,
  as long as `Retry-After` says where it does.
- What the server says is scrubbed of the profile's secrets before it is read,
  and again once JSON is read out of a text.

**Where it runs.** A `stdio_mcp` server's on the machine that keeps the profile,
exactly as a thread's session of it is hosted: the same install, profile and
sandbox. It shares a thread's live session where there is one. Otherwise it
keeps one session of its own, which ends as soon as a thread opens one, so a
server that allows a single session at a time stays the threads'. A
`remote_mcp` server's runs in the hub, under the profile's own sign-in, renewed
as a thread's is.

A hub offers this by the product feature `integration_mcp_triggers`: every hub
does, unless told to leave it out (`PILL_HUB_FEATURES=-integration_mcp_triggers`).
There the catalog names no such trigger, and a routine or subscription that asks
for one is refused. A machine on an older Pill is never
sent one: the trigger waits, and says to update it.

### Triggers, or why none

A manifest says outright whether it offers triggers:

| `triggers_policy` | Needs |
| --- | --- |
| `"enabled"` | At least one entry in `triggers`. |
| `"none"` | No `triggers`, and `triggers_none_reason`: `"stateless_local_tool"` (a local tool or action utility with no server-side stream of events to follow: a file converter, a linter, a browser an agent drives; the files or sign-ins it works with may persist), `"reference_lookup"` (reference reading; nothing in it happens to the member), `"write_only_action"` (it only acts, with nothing to read back), `"no_upstream_read_api"` (its upstream offers no way to read what is new) or `"sensitive_or_owner_opt_out"` (it must not be watched: a password vault, or the owner ruled it out). |

`scripts/audit-integrations.mjs` refuses one that contradicts itself, and a
built-in that says neither. The built-ins still waiting on a trigger are named
in its `PENDING_TRIGGER_ALLOWLIST`, and each says why under `## Triggers` in
its `AUDIT.md`. That list only shrinks: one that now declares triggers or
`"none"`, or is gone, has to come off it.

### Routines: the trigger and gate JSON shapes

A routine names a trigger in its `when`, and can make its gate call an
integration first with `gate.integration_poll`. The schemas of
`routine_create`, `routine_update` and `routine_propose` include
`when.kind: "integration_trigger"` with its fields; `gate.integration_poll`
is still left out of every tool schema, to keep the routine tools within
their size ceilings. This section is the reference for both: each field's
default and rules.

**`when`: `{"kind": "integration_trigger", ...}`**

```json
{
  "kind": "integration_trigger",
  "integration_id": "github",
  "profile_id": "work",
  "trigger_id": "prs.opened",
  "poll_interval_secs": 300,
  "debounce_ms": 5000,
  "coalesce": true,
  "params": { "repo": "octo/app" },
  "match_filter": {
    "clauses": [
      { "field": "author.login", "op": "not_eq", "value": "dependabot" },
      { "field": "title", "op": "contains", "value": "hotfix", "case_insensitive": true }
    ]
  }
}
```

| Field | Required | Default | Rules |
| --- | --- | --- | --- |
| `integration_id` | yes | | The catalog id (`github`, `stripe`): lower-case letters, digits, `-`, `_`, `.`; at most 128 bytes. |
| `profile_id` | yes | | The profile's row id (`ipr_...`) or its slug (`work`; `default` for an integration without profiles). |
| `trigger_id` | yes | | One of the manifest's `triggers[].id`. |
| `poll_interval_secs` | no | the manifest's | `poll` only: 5 to 86400. It can slow the manifest's interval but never speed it up: a value faster than the manifest's is refused when the routine is saved, not clamped. The interval used is the largest of this value, the manifest's `poll_interval_secs` and 5. A `stream` refuses it. |
| `debounce_ms` | no | 5000 | 1000 to 3600000. The minimum gap between two runs. With `coalesce` on, events arriving in the gap wait and fold into the next run; with it off, they are dropped and counted. |
| `coalesce` | no | `true` | Events that arrive during the wait fold into one run. Their payloads are kept oldest first, up to the run's limits. `false`: events that arrive during the wait are dropped (and counted as dropped), not queued. |
| `params` | no | `{}` | Values for the trigger's own [`params`](#parameters-params), each a string (`"42"`, `"true"`). A name it does not declare, a missing required one or a value it does not allow is refused when the routine is saved. |
| `match_filter` | no | | `clauses`: 1 to 16, **all** of which an event must match. See below. |

Each clause is `{field, op, value, case_insensitive}`. `field` is one of the
trigger's [`filter_fields`](#filters-filter_fields):

| `op` | Matches when | `value` |
| --- | --- | --- |
| `eq` | the field is the value | text, number, boolean or null (null: also a field that is not there) |
| `not_eq` | it is not (a field that is not there matches, unless the value is null) | the same |
| `in` | it is one of the values | a list of 1 to 64 |
| `contains` | its text holds the text, or its list holds the value | not empty |
| `prefix` | its text starts with the text | text, not empty |

`case_insensitive` (default `false`) compares text whatever its case. A
number or a boolean matches its own text too, so `42` and `"42"` are the same
id. An event a filter leaves out counts as seen: changing the filter later
does not bring it back. `params` and `match_filter` together are at most 4 KiB
as JSON, so whoever approves the routine can read all of it.

**WhatsApp contacts.** `chat_jid` and `sender_jid` are phone JIDs
(`15551234567@s.whatsapp.net`) wherever this device knows the contact's number,
and stay a LID (`…@lid`) where it does not. To follow someone it may not know
by number, name both: `{"field": "chat_jid", "op": "in", "value":
["15551234567@s.whatsapp.net", "111222333@lid"]}`.

**Going back to an older Pill.** A version from before `params` and
`match_filter` cannot apply them. A routine that uses either is saved with
`#narrowed` after its `trigger_id`, so that version leaves it waiting instead of
waking it for every event. If that version changed the routine meanwhile, what
narrowed it is gone: after updating again it still waits, and says to set its
trigger again. Never write `#narrowed` yourself.

When a routine is created, proposed or updated, the hub checks it against
the catalog first. The integration must exist, and the trigger must be one of
its own. Its `command_args` must pass the manifest's blocked subcommands and
flags; an `mcp_poll`'s parameters must fill its `tool_args`. A
routine with a gate counts as filtered, so a trigger with
`filter_script_supported: false` refuses one. The record then checks that
the routine's place has been given that integration's profile (Settings,
Integrations). A routine an agent writes or changes waits for the member's
approval in Inbox. Losing access later, or a signed-out profile, stops the
trigger; the routine then shows *waiting* and says why. Regaining access
starts the trigger again.

The trigger runs on the machine that keeps the profile (a remote MCP's in the
hub), never as a webhook.
`routine.reset_position` starts its cursor and seen events from scratch:
the next poll primes again and passes nothing from the past. Removing the
routine deletes its state on that machine. State unused for 90 days is
pruned when the machine starts.

Each event reaches the routine as one JSON line:
`{integration_id, profile_id, event_type, item_id, cursor, timestamp,
payload}`. `event_type` is the trigger's id. The payload has every profile
secret scrubbed, and is dropped (`payload_dropped: true`) if the line would
exceed 64 KiB.

**`gate.integration_poll`**

```json
{
  "mode": "output",
  "script": { "kind": "inline", "interpreter": "/usr/bin/python3", "content": "import json, sys\nprs = json.load(sys.stdin)\nnew = [p for p in prs if p['isDraft'] is False]\nprint(json.dumps(new) if new else '')\n" },
  "integration_poll": {
    "integration_id": "github",
    "profile_id": "work",
    "args": ["pr", "list", "--json", "number,title,isDraft"]
  }
}
```

| Field | Required | Default | Rules |
| --- | --- | --- | --- |
| `integration_id` | yes | | As above. |
| `profile_id` | yes | | As above. |
| `args` | no | `[]` | The integration's own arguments, with no shell: at most 64, each at most 4096 bytes, with no control characters. They must pass the manifest's blocked subcommands, flags and argument prefixes. |
| `tier` | no | the lowest that works | `read_only`, `standard` or `admin`. Left out: the lowest level whose subcommand lists allow `args` (usually the best choice). An explicit level must itself allow `args`: `read_only` runs only the commands the manifest lists in `tier_subcommands.read_only`, or anything on a profile whose own level is `read_only`; a manifest with no such list refuses `read_only` on a `standard` or `admin` profile. It is never above the level the routine's place is given. Both rules are checked each time the call runs, not when the routine is saved, so a wrong level saves cleanly and then fails every run. |

A gate with `integration_poll` must use `"mode": "output"`. Its timeout
covers the call and the script separately, so it counts twice against the
routine's total program time (570 s). Each run goes in two phases:

1. **The call.** The hub plans the call for the routine's place, at the
   chosen level, and sends it to the machine that keeps the profile. If
   the gate runs on another machine, that is allowed only where the
   integration may be reached from elsewhere (by default, unless its
   owner turned that off), and the call is then held in the host's own
   sandbox.
   Output is capped at 64 KiB and scrubbed of every profile secret before
   it leaves the host. A failed, cut-off or refused call fails the gate
   loudly.
2. **The filter.** Empty output skips the run right away: no script, no
   agent, no model tokens, and no daily run used. Otherwise the output is
   given to `gate.script` on standard input, and also in
   `PILL_TRIGGER_PAYLOAD` when it is at most 16 KiB (if not,
   `PILL_TRIGGER_PAYLOAD_STDIN_ONLY=1` is set). `PILL_INTEGRATION_ID` and
   `PILL_INTEGRATION_PROFILE_ID` name the source. The script skips by
   printing nothing or `{"skip": true}`. Anything else it prints wakes the
   agent, and only that filtered output is passed on.

The Inbox approval for such a routine shows the call word for word:
integration, profile, level, and the arguments as a JSON list. It also
notes that only what the script prints goes on.

## Where it runs: nodes, sandboxes and the hub

- **Placement.** With several nodes, setup offers the nodes an integration
  can run on, filtered by `os_support` and `execution_locality`. Its
  profiles and secrets live on that node. The hub and the node hold to
  `os_support` too: the hub refuses a connection's default machine, a
  profile's machine and an install on a machine whose system it does not
  name ("Apple Notes runs on Macs only: Box is a Linux machine"; a machine
  of unknown system is let through), and the node refuses the install
  itself before anything is looked for, written or run ("Runs on Macs
  only").
- **From anywhere, through the hub.** Unless its owner turned it off, a thread
  on another node or in a cloud sandbox calls an integration through the
  hub, with the `integration_exec` tool or the small `pill-tool` command
  pill puts on the sandbox's `PATH`. The hub checks the project's grant for
  that profile and tier and forwards the call to the hosting node. That
  node runs it as argv, in the profile's environment, and streams back
  scrubbed output.
- **No credentials leave the hosting node.** The sandbox gets output, never
  a key, a token or a config folder. Scrubbing holds what a program prints,
  not what code of a caller's does with a key it can read: so a program is
  given a caller's files only where its manifest takes them
  (`runtime.allow_input_files`), never those its manifest says it would run
  as code (`runtime.blocked_input_files`), and only in the sandbox below,
  whichever machine the call comes from: no list of names covers all a
  build tool runs, and there it starts no package manager or shell to run
  them.
- **A call from elsewhere runs in the OS's own sandbox.** On the hosting
  node it runs in a folder of its own, empty but for the files its caller
  gave it, and the OS holds it there:
  `sandbox-exec` on macOS (writes only to its own run and profile folders;
  no reads of pill's data or the person's private folders such as `~/.ssh`,
  `~/.aws`, `~/Documents` or `~/Library/Keychains`; `HOME` is moved there
  only by `profiles.isolate_home`), Landlock on Linux (reads only the system's folders, the
  program's own and its run's; writes only its run and profile folders).
  A node that cannot apply it (no `sandbox-exec`, a kernel without
  Landlock) refuses the call rather than run it unconfined.
- **What a call from elsewhere leaves in its profile is kept from later
  runs, where pill can tell.** A call from elsewhere may write its
  profile's folder, so pill guards the places programs load code from on
  their own:
  - A run on this machine never starts in the profile's folder: it starts
    in a new empty folder of its own, or with `run_folder` in its thread's.
    Nothing left in the profile's `home` (`bunfig.toml`, `.env`, `.npmrc`) is
    ever in the folder it starts in.
  - Where `HOME` is the profile's (on Linux and Windows, and on macOS with
    `profiles.isolate_home`), every run has Python's user site
    off (`PYTHONNOUSERSITE=1`, so a planted `*.pth` or `usercustomize.py`
    never runs), Node's global module folders off
    (`NODE_OPTIONS=--no-global-search-paths`, which needs Node 16.10 or
    later: an older one refuses to start), and `zsh`'s startup files
    off (`ZDOTDIR=/dev/null`), however late something is planted. A
    machine whose own `/etc/zsh/zshenv` sets `ZDOTDIR` again undoes the
    last: the folder it most often names is in the next list.
  - No run of a profile starts while its folder holds one of these, and no
    manifest may name a file or folder in one: Node's `home/.node_modules`
    or `home/.node_libraries`; Bun's global `home/.bunfig.toml` or
    `config/.bunfig.toml`, which its package manager reads (an
    `[install] registry` there would fetch packages from anywhere); a
    RubyGems user folder (`home/.gem/<engine>`, `data/gem/<engine>`); or a
    shell's startup files (`home/.zshenv`, `config/zsh`,
    `home/.config/zsh`, `config/fish`, `data/fish/vendor_conf.d`,
    `data/fish/vendor_functions.d`, `home/.profile`, `home/.bash_profile`,
    `home/.bash_login`, `home/.bash_logout`, `home/.bashrc`). The run is
    refused, naming what it found, until it is removed.
  - A run on this machine has a cache (`XDG_CACHE_HOME`, `DENO_DIR`, and
    each `extra_dir_envs` folder in `cache`) and a `TMPDIR` that no call
    from elsewhere reads or writes: modules, packages and programs kept
    there are only ever its own.
  - Git's global config is an empty file of each run's own
    (`GIT_CONFIG_GLOBAL`), so a command one run sets there
    (`core.fsmonitor`, `credential.helper`) is gone before the next.

  Not covered: a tool's own config files in the profile that name commands
  to run (a cloud CLI's plugins or sign-in helpers), and a cache it keeps
  outside `XDG_CACHE_HOME` (in `~/.cache` by name, or where `{{cache_dir}}`
  put it). A call from elsewhere can still change those for later runs of
  its profile, but for the tools of the list below.

  The node keeps its own list of built-in CLIs this is closed for (every one
  with no sign-in, and those whose sign-in it can bring in by itself): from
  elsewhere, every folder such a tool is given is the run's own, empty and
  gone with it, but for one some of them keep from one such call to the next
  (their cache, `work` or `elsewhere` in the profile), which no run on this
  machine may be pointed at, with `extra_dir_envs`, `file_envs`, `config_dir_env`,
  `config_dir_flag` and `{profile_dir}` at the same places in it. No
  manifest can ask for it. `SECURITY.md` names them.
- **A call from elsewhere names no host path.** The hub, before it sends
  the call, and the node again refuse any word, or any value inside one
  (after `=`, `@`, a long flag's `:`, or a short flag's attached value),
  that names a path out of the run's folder: `/`, `\`, `~`, a `..`
  component (`..:x`, `./..$HOME/x` too), a rooted drive (`C:\x`; a
  drive-relative `C:x` on a Windows host), a `file:` or `fileb:` address,
  any scheme's address rooted on the host (`custom:///etc/x`), or a
  variable a program expands into a path (`$HOME/x`, `${HOME}`,
  `${UNSET:-/etc/passwd}`, `%USERPROFILE%\x`; a bare or chained
  `%USERPROFILE%` or `%HOMEDRIVE%%HOMEPATH%` on a Windows host alone, so
  `%foo%` and `--s=%foo%` pass on macOS and Linux, read by the hub from
  the hosting node's OS). Under the manifest's switches,
  a bare `$HOME` too (`runtime.block_bare_env_vars`), and a single-colon
  scheme or coder aimed at a host path (`runtime.block_coder_paths`:
  `text:/etc/passwd`, `concat:a.ts|/etc/passwd`) or a host path spelled
  with percent-escapes (`%2Fetc%2Fpasswd`), and what only FFmpeg reads as a
  path (`runtime.block_ffmpeg_paths`: `a.wav|/x`, `k:v: ../x`). FFmpeg's stream
  specifiers (`-c:v`, `-c:a:0`) and plain values (`owner:branch`,
  `arn:aws:s3:::bucket`, `X:100-200`, `$50`) pass. The value of one of the
  manifest's `runtime.non_path_flags` (`gh`'s `--jq` filter) is read with
  fewer heuristics: never split at `=` nor read as a cluster, still
  refused a rooted, `~`, `..`, `@/`-file or variable path. So is a positional
  word of one of its `runtime.non_path_positionals` (`gh search code
  /tx/info`), which may start with one `/`. Exactly `file:///dev/stdin`, a
  word of its own or a long flag's `=` value, passes where the call may be
  given `stdin` (above Read-only, or `runtime.allow_read_only_stdin`), on a
  macOS or Linux host, unless `runtime.block_coder_paths` is on: a CLI that
  takes no `-` reads what was piped to it by that name
  (`aws cloudformation validate-template --template-body
  file:///dev/stdin`). It reads words, never a language or
  coder grammar embedded in one: the OS sandbox above stays the backstop.
- **A call from elsewhere reaches only its manifest's hosts and runs only
  its own program.** Its network goes through a proxy of its own to the
  hosts `permissions.network` names (ports 80 and 443 and those
  `runtime.egress_ports` declares, public addresses alone), the OS denying
  every other connection but, on a Mac, one to each local socket
  `permissions.unix_sockets` names. A plain `http://`
  request carrying a credential header (`Authorization`, `Cookie`,
  `Private-Token`, `Token`, `X-Api-Key`, `X-Honeycomb-Team`, any name
  ending `-token`, `-key`, `-secret` and the like) is refused with
  `403 Forbidden` before its host is looked up or dialed. `CONNECT`
  reaches port 443 and the declared ports alone and carries TLS alone:
  `CONNECT` to port 80 is refused, so Node's `fetch` (undici), which tunnels even a plain
  `http://` request through `CONNECT`, gets `403` for one; call the
  vendor's API over HTTPS. Not inspected: a credential put in a plain
  `http://` request's query string or body (`?private_token=`,
  `?api_key=`). An audited built-in whose protocol dials addresses, not
  names (Telegram's MTProto), names public ranges in
  `permissions.network_cidrs`: `CONNECT` on port 443 to an address in one
  is opened with no name looked up and carries any protocol, never a plain
  `http://` or absolute-form `https://` request; a custom manifest that
  names one is refused. And it may run only its
  program, that program's interpreter and loader, the folder the package
  was installed in, and the helpers `runtime.exec_helpers` names, found the
  same way (a helper whose `#!` line runs a shell is refused; Pill's own
  `pill-printenv` is one file beside `pill-node`, let in without its folder). A shell,
  `ssh`, `git` or `curl` from a shared `bin` is refused.
- **Everything is reached from elsewhere by default.** Every connected
  integration is reached through the hub from other nodes and sandboxes
  until its connection's owner turns "Other machines and sandboxes" off in
  Settings; a manifest cannot block it. Each still runs on the machine that
  keeps it; Pill never copies your sign-in files or saved secrets to other
  machines or sandboxes, and agents still need a project access grant
  before calling it. `hub_direct` ones (remote MCP) are called by the hub
  itself. When the owner turned it off, a call from elsewhere asks them in
  Inbox to turn it back on, once; a "no" stands until the switch moves.
- **What a call from elsewhere can still see.** Containment keeps a tool's
  files and secrets on its host, not what the tool itself returns. A CLI
  whose commands print downstream credentials, or that loads a local
  project's config, can still hand that data back to the caller within the
  level it was granted. Keep such CLIs to projects you trust, or turn
  "Other machines and sandboxes" off for them.

## Agent-Managed Sandbox Nodes on Cloud & Infrastructure Integrations

A cloud, VPS or hypervisor integration (Hetzner Cloud, DigitalOcean,
Vultr, Linode, Hostinger, Contabo, Proxmox VE, AWS, Azure, Alibaba Cloud)
can do more than list servers: an agent can spin one up for a job, such as
a web server, a database or a game server, and attach it to pill as an
**Agent-Managed Sandbox Node**. A dedicated agent session then manages
and maintains that server natively. The integration says how, in
`agent_hints.agent_managed_node`. It is guidance told to agents: it
grants nothing, and pill's own `agent_node_attach` tool does the
attaching.

### Two kinds of cloud compute

| | Cloud sandbox providers | Agent-managed nodes |
|---|---|---|
| What | General-purpose, on-demand compute pools (boat.dev, a sandbox provider plugin, see [place.md](place.md)) | One workload's own server, made by an agent through a cloud integration |
| Where a member sees it | Place pickers, `sandbox:auto`, heavy-job failover | Settings, Places, Cloud sandboxes, under the integration's name, tagged **Agent Managed**; hidden while there are none |
| Who may target it | Any thread its project allows | Only the project that made it (and helpers its thread starts), by `node:<id>` |
| Never | | Listed under Machines, offered in a Place picker, picked by `sandbox:auto` or used for heavy-job failover |

### The schema

```jsonc
"agent_hints": {
  "summary_line": "...",
  "agent_managed_node": {
    "supported": true,                                    // required; always true (leave the block out otherwise)
    "transports": ["ssh_tunnel", "outbound_join"],        // optional; a non-empty subset, each once; left out: both
    "cloud_init_flag": "--user-data",                    // optional; the program's flag that takes cloud-init as its text
    "provisioning_steps": ["...", "..."],                 // required; 1 to 16 steps, each one line, at most 400 characters
    "ssh_key_setup": "...",                               // optional; one line, at most 800 characters
    "firewall_guidance": "...",                           // optional; one line, at most 800 characters
    "session_guidance": "...",                            // optional; one line, at most 800 characters
    "teardown_command": "..."                             // optional; one line, at most 400 characters
  }
}
```

Every text is one line: nonblank, no space at either end, no newline or
control character, and no invisible character (bidi or zero-width marks).
`cloud_init_flag` is one flag (`-x` or `--name`, at most
64 characters), never a value: the flag that takes the cloud-init text
itself (`--user-data '<cloud-init text>'`), never one that reads a file or
stdin, since a run passes words alone. A program with no such flag leaves
it out; its hint then offers `ssh_tunnel` alone unless it runs the attach
answer's install and join in the guest another way (a guest agent, as
Proxmox does; a post-install script, as Hostinger does), which a LAN,
homelab or tailnet host needs, since `ssh_tunnel` never dials one. A step
is one command or one instruction, written as the integration's own
program takes it, with `<...>` placeholders:
`hcloud server create --name <label> ...`. No step is listed twice. The
Rust validator and the JSON Schema hold the same rules of form (each text
one line, the flag's shape and length, the counts and lengths in the block
above, no step twice), and any other key is refused. Neither checks the
advice on what the cloud-init flag reads or which transports a host can
take: that is the author's to follow, and the built-ins' regression tests
hold theirs to it.

| Field | Say |
|---|---|
| `provisioning_steps` | The whole path, in order: pick a size, image and region; read the project's `hub_ssh_public_key` from `agent_node_list` and register it once (or reuse the entry with its fingerprint); create the server with that key, cloud-init, a tag (`pill-managed`) and a firewall; wait for it to run and for SSH and cloud-init to finish; `agent_node_attach` with the integration's catalog id (`integration_id`: a built-in's id without `dev.pill.`, a plugin of your own its `id`) and no key or key path; then hand the workload to a dedicated session that targets `node:<managed_node_id>`. |
| `ssh_key_setup` | The project's one key: `hub_ssh_public_key` from `agent_node_list`, registered with the provider once per project and reused by fingerprint for every later server (some providers refuse the same key twice), or put in the server's `authorized_keys` at creation where the provider keeps no keys (or takes none of its type). No key and no key path go to `agent_node_attach`; the hub dials with the key it keeps for the project. Never a key the agent makes, never the owner's own, and never deleted at teardown, since the project's other servers use it. |
| `firewall_guidance` | SSH from the hub's address only, then the workload's own ports. `ssh_tunnel` needs port 22 inbound and nothing else; `outbound_join` needs nothing inbound. |
| `session_guidance` | When a dedicated session on the node fits (a long-lived, stateful server) and when an ephemeral cloud sandbox does (builds, tests, one-off jobs), and how to keep the server clean: config in git, services in systemd or Docker Compose, no secrets in shell history. |
| `teardown_command` | The exact command that destroys the server after `agent_node_detach`, so nothing bills silently, and what else to delete (its firewall or security group; never the project's shared key). Where the provider bills by term rather than by the hour (Hostinger), say how to stop the renewal. |

### Two transports

Both work behind NAT, and neither opens a port on the hub or uses a
webhook.

- **`ssh_tunnel` (the default).** The agent creates the server with the
  project's `hub_ssh_public_key` (from `agent_node_list`) in its
  `authorized_keys` and calls `agent_node_attach` with `transport:
  "ssh_tunnel"` and `ssh` (`host`, and `user` or `port` where they are not
  `root` and 22). It passes no key and no key path: the hub keeps one key
  per project and dials with it. The hub dials the server's public address
  only (never a loopback, private, CGNAT/Tailscale or link-local one),
  uploads and checks a `pill-node` that matches its own version, opens a
  reverse tunnel back to itself (`ssh -R`), and runs `pill-node join
  --join-stdin` through it with a single-use token on stdin. A public VPS
  needs nothing but SSH, and no Tailscale.
- **`outbound_join`.** For a LAN, homelab or tailnet host the hub may not
  reach (a Proxmox guest), `agent_node_attach` with `transport:
  "outbound_join"` mints a single-use, short-lived join token scoped to
  that node, and returns the join command and a cloud-init snippet that
  runs it on the server. Use them as the tool returns them, never a
  command written by hand. The server dials the hub itself.

List only what the provider supports. A public cloud does both; a
provider with no user data at creation still does `ssh_tunnel`. A
hypervisor whose guests sit on a LAN or tailnet (Proxmox VE) lists
`outbound_join` alone, since `ssh_tunnel` never dials a private address.

### Permissions: Ask first

`agent_node_attach` raises a plain-English Inbox Ask before it attaches
anything: the integration, the profile, the server's label or host, the
project and the purpose. It skips the Ask only where the member set
**Agent-managed sandboxes** to **Auto-allow** (rather than **Ask
first**) on that integration profile ("Skip the prompt when attaching
servers agents create."; `allow_agent_managed_nodes`). Making the server
is the integration's own call, held to the member's grants like any
other: a step that buys something for a whole term (a Hostinger VPS)
says to ask the owner first.

An agent-managed node runs in its own trust tier: no reach into the
owner's local files or local-only integrations unless the owner grants it.
`agent_node_detach`, or **Disconnect** in Places, revokes it at once and
says whether the server itself is still running and billing.

### Security and cost checklist

- [ ] The project's `hub_ssh_public_key` from `agent_node_list`,
      registered once and reused by fingerprint; no key and no key path
      passed to `agent_node_attach`; never the owner's own key; kept at
      teardown for the project's other servers.
- [ ] SSH allowed from the hub only; the workload's own ports only; for
      `outbound_join`, nothing inbound. A hypervisor's own API (Proxmox's
      8006) is never opened to the internet.
- [ ] A tag or label (`pill-managed`) on everything the agent makes, so it
      can be found and removed.
- [ ] Password login off in cloud-init where the provider demands a root
      password (Linode).
- [ ] A `teardown_command` that leaves nothing billing, and steps that
      say which actions bill (create, resize, purchase) so the agent
      confirms them first.
- [ ] Cloud-init passed as its text where the program takes it
      (`--user-data '<cloud-init text>'`), never a file name:
      `integration_exec` takes words alone, so no file the agent writes is
      where a run reads, no stdin reaches the program, and a proxied run
      refuses a `file:` word. A program that reads user data only from a
      file or stdin (`hcloud server create --user-data-from-file`) gets no
      `cloud_init_flag`; its hint then offers `transports: ["ssh_tunnel"]`
      alone (`ssh_tunnel` needs nothing but the project's key at creation)
      unless it runs the attach answer's install and join in the guest
      another way (a guest agent, as Proxmox does; a post-install script,
      as Hostinger does), which a LAN, homelab or tailnet host needs, since
      `ssh_tunnel` never dials one.
- [ ] No secret in a step, a flag or user data: the provider's token stays
      in the profile; cloud-init holds only what the server needs.
- [ ] Nothing here loosens `blocked_subcommands`, `blocked_flags` or
      `permissions`: a provider's own `ssh` command that passes options to
      `ssh` (`hcloud server ssh`) stays what its audit says.

### A worked example

A custom plugin for a provider whose program is `exc`:

```json
{
  "spec": 1,
  "id": "dev.example.cloud",
  "name": "Example Cloud",
  "version": "0.1.0",
  "kind": "integration",
  "publisher": "Your name",
  "icon": "icon.svg",
  "summary": "Example Cloud servers, firewalls and volumes",
  "tags": ["cloud", "servers", "vps"],
  "setup_url": "https://console.example.com/api-tokens",
  "setup_note": "Create a read and write API token for this project.",
  "category": "software_cloud",
  "subcategory": "cloud_servers",
  "tier": "custom",
  "license": "Apache-2.0",
  "upstream_repo": "https://github.com/example/exc",
  "binary_name": "exc",
  "install": {
    "strategy": "github_release",
    "version": "1.4.0",
    "download_urls": {
      "darwin_arm64": "https://github.com/example/exc/releases/download/v1.4.0/exc_1.4.0_darwin_arm64.tar.gz",
      "linux_x86_64": "https://github.com/example/exc/releases/download/v1.4.0/exc_1.4.0_linux_amd64.tar.gz"
    },
    "sha256": {
      "darwin_arm64": "0000000000000000000000000000000000000000000000000000000000000000",
      "linux_x86_64": "0000000000000000000000000000000000000000000000000000000000000000"
    },
    "asset_pattern": "exc",
    "no_auto_update": true
  },
  "runtime": {
    "mode": "cli",
    "command": "exc",
    "blocked_subcommands": [["config", "set"], ["auth", "login"]],
    "blocked_flags": [{ "flag": "--api-url" }, { "flag": "--config" }],
    "os_support": ["macos", "linux"],
    "execution_locality": "any_node",
    "capability_tiers": ["read_only", "standard"]
  },
  "profiles": {
    "multi_profile": true,
    "isolation": "xdg_env",
    "default_profile": "default"
  },
  "auth": {
    "flow": "api_key_guided",
    "secrets": [
      {
        "name": "token",
        "env": "EXC_TOKEN",
        "label": "API token",
        "create_url": "https://console.example.com/api-tokens"
      }
    ],
    "test_args": ["account", "show", "--json"]
  },
  "agent_hints": {
    "summary_line": "Example Cloud: create, resize and delete servers, firewalls and volumes.",
    "recommend_when": "Use for Example Cloud servers: create, resize or delete them, attach volumes and set firewalls. Not for DNS.",
    "capability_tags": ["cloud", "servers", "firewalls"],
    "quick_examples": ["exc server list --json"],
    "safety_notes": ["create, resize and delete bill or destroy: confirm with the member first."],
    "agent_managed_node": {
      "supported": true,
      "transports": ["ssh_tunnel", "outbound_join"],
      "cloud_init_flag": "--user-data",
      "provisioning_steps": [
        "Pick a size, image and region: exc size list --json, exc image list --json and exc region list --json.",
        "Read the project's key: hub_ssh_public_key from agent_node_list. Reuse its entry when exc ssh-key list --json shows the same fingerprint; else register it once: exc ssh-key create --name pill-<project> --public-key '<hub_ssh_public_key>' --json",
        "Create the firewall first: exc firewall create --name pill-node-<label> (see firewall_guidance).",
        "Create the server; the user data is its text, as a run reads no file: exc server create --name <label> --size <size> --image ubuntu-24.04 --region <region> --ssh-key pill-<project> --firewall pill-node-<label> --user-data '<cloud-init text>' --tag pill-managed --json",
        "Poll exc server show <label> --json until it is running, read its public IPv4, then wait until port 22 answers and cloud-init has finished.",
        "Attach it with agent_node_attach: integration_id dev.example.cloud, this profile, transport ssh_tunnel, ssh.host <ipv4>, ssh.user root, and no key or key path (the hub dials with the project's own key). The owner is asked first unless the profile allows agent-managed nodes.",
        "Start a dedicated session that targets node:<managed_node_id> for the workload; keep provisioning, cost and teardown in this thread."
      ],
      "ssh_key_setup": "Use the project's key: read hub_ssh_public_key from agent_node_list, register it once per project (exc ssh-key create --public-key) and reuse that entry, found by its fingerprint, for every later server. Pass no key and no key path to agent_node_attach; the hub dials with the project's own key. Never use the owner's own keys, and keep the shared entry at teardown.",
      "firewall_guidance": "exc firewall create --name pill-node-<label> --allow tcp:22:<hub egress IP>/32, then the workload's own ports. ssh_tunnel needs only 22 inbound; outbound_join needs nothing inbound.",
      "session_guidance": "A dedicated agent session on the node fits a long-lived, stateful server; builds, tests and one-off jobs belong in an ephemeral cloud sandbox. Keep config in git and services in systemd or Docker Compose.",
      "teardown_command": "exc server delete <label> --yes (then exc firewall delete pill-node-<label>; keep the project's shared SSH key)"
    }
  },
  "permissions": {
    "network": ["api.example.com"]
  }
}
```

The sums are placeholders: put the real SHA-256 of each file you pin. The
built-ins under `plugins/integrations/` (`hetzner-cloud`, `digitalocean`,
`vultr`, `linode`, `hostinger`, `proxmox`, `aws`, `azure`,
`alibaba-cloud`) are working references, each
with an `AUDIT.md` that names the commands its steps use.

## Starter examples

### An open-source CLI, with profiles and a poll trigger

```json
{
  "spec": 1,
  "id": "dev.example.acme",
  "name": "Acme",
  "version": "0.1.0",
  "kind": "integration",
  "publisher": "Your name",
  "icon": "icon.svg",
  "summary": "Acme deploys, logs and rollbacks.",
  "tags": ["deploys", "logs"],
  "setup_url": "https://acme.example.com/settings/tokens",
  "setup_note": "Create a token with the deploys:read scope.",
  "category": "software_cloud",
  "subcategory": "app_hosting",
  "tier": "open_source_cli",
  "license": "Apache-2.0",
  "upstream_repo": "https://github.com/example/acme-cli",
  "binary_name": "acme",
  "install": {
    "strategy": "github_release",
    "version": "2.4.1",
    "download_urls": {
      "darwin_arm64": "https://github.com/example/acme-cli/releases/download/v2.4.1/acme_2.4.1_macOS_arm64.tar.gz",
      "linux_x86_64": "https://github.com/example/acme-cli/releases/download/v2.4.1/acme_2.4.1_linux_amd64.tar.gz"
    },
    "sha256": {
      "darwin_arm64": "0000000000000000000000000000000000000000000000000000000000000000",
      "linux_x86_64": "0000000000000000000000000000000000000000000000000000000000000000"
    },
    "asset_pattern": "bin/acme",
    "no_auto_update": true
  },
  "runtime": {
    "mode": "cli",
    "command": "acme",
    "env_overrides": {
      "ACME_TELEMETRY": "off",
      "ACME_NO_UPDATE_NOTIFIER": "1",
      "ACME_PAGER": ""
    },
    "blocked_subcommands": [["update"], ["listen"]],
    "blocked_flags": [{ "flag": "--insecure" }],
    "os_support": ["macos", "linux"],
    "execution_locality": "any_node",
    "capability_tiers": ["read_only", "standard", "admin"]
  },
  "profiles": {
    "multi_profile": true,
    "isolation": "config_dir_flag",
    "config_dir_flag": "--config-dir",
    "default_profile": "default"
  },
  "auth": {
    "flow": "api_key_guided",
    "secrets": [
      {
        "name": "token",
        "env": "ACME_TOKEN",
        "label": "API token",
        "create_url": "https://acme.example.com/settings/tokens",
        "placeholder": "acme_..."
      }
    ],
    "test_args": ["whoami", "--json"]
  },
  "triggers": [
    {
      "kind": "poll",
      "id": "deploys.failed",
      "name": "Deploy failed",
      "command_args": ["deploys", "list", "--status", "failed", "--after={cursor}", "--json"],
      "poll_interval_secs": 30,
      "cursor_field": "finished_at",
      "dedupe_key": "id"
    }
  ],
  "agent_hints": {
    "summary_line": "Acme: list deploys, read logs, roll back.",
    "capability_tags": ["deploys", "logs", "rollback"],
    "quick_examples": ["acme deploys list --project web --json"],
    "safety_notes": ["Rollback changes production: confirm with the member first."]
  },
  "permissions": {
    "network": ["api.acme.example.com"]
  }
}
```

The sums are placeholders: put the real SHA-256 of each file you pin.
These two examples show built-ins. In your own package, set
`"tier": "custom"`: a custom package that claims a reserved tier is refused
when it loads.

### An official hosted remote MCP

```json
{
  "spec": 1,
  "id": "dev.example.notion",
  "name": "Notion",
  "version": "0.1.0",
  "kind": "integration",
  "publisher": "Your name",
  "icon": "icon.svg",
  "summary": "Notion pages and databases, through Notion's hosted MCP server.",
  "category": "files_documents",
  "tier": "official_remote_mcp",
  "license": "LicenseRef-Proprietary-Remote-MCP",
  "runtime": {
    "mode": "remote_mcp",
    "remote_mcp_url": "https://mcp.notion.com/mcp",
    "os_support": ["macos", "linux", "windows"],
    "execution_locality": "hub_direct",
    "capability_tiers": ["read_only", "standard"]
  },
  "profiles": {
    "multi_profile": true,
    "isolation": "oauth_token_set"
  },
  "auth": {
    "flow": "remote_mcp_oauth"
  },
  "agent_hints": {
    "summary_line": "Notion: search, read and edit pages and databases.",
    "capability_tags": ["docs", "wiki", "databases"],
    "safety_notes": ["Closed-source hosted server: what it is sent leaves this workspace."]
  },
  "permissions": {
    "network": ["mcp.notion.com"]
  }
}
```

A remote MCP has no `install` and no program. Its `triggers` are of kind
`mcp_poll`.

## Conformance checklist

Before an integration is offered:

1. **The tier.** A package you write uses `"tier": "custom"`.
2. **The schema passes.** Validate with any Draft 2020-12 validator, for
   example `check-jsonschema --schemafile docs/plugins/pill-plugin.schema.json pill-plugin.json`.
   In this repository, `cargo test -p pill-plugin --test schema_validation`
   checks every package under `plugins/` and every manifest shown in these
   guides.
3. **Provenance.** `upstream_repo` is the official source, `license` is
   what it ships under, and every `sha256` was computed from the downloaded
   file itself.
4. **Telemetry and updates.** Every opt-out the upstream documents is in
   `env_overrides`, and every self-update command is in
   `blocked_subcommands`.
5. **Network.** `permissions.network` lists only the hosts it calls.
6. **Secrets.** Secrets are read only from the `env` variables `auth`
   names, and none is printed.
7. **Triggers.** A poll's output carries `cursor_field` and `dedupe_key`, or
   it watches a state with `diff_fields`. Every `filter_fields` entry is in
   the output. An `mcp_poll` names a tool its server lists with
   `readOnlyHint: true` (or the manifest's own list of reads names), and says how an empty or failed answer reads. With no triggers, `triggers_policy` says why.
   A stream reconnects by itself and prints only JSON lines.
8. **Agents.** `summary_line` reads well on its own. Destructive commands
   are named in `safety_notes`, and `capability_tiers` says which tiers
   exist.
9. **The icon.** One SVG of plain shapes, painted `none`, `currentColor` or
   a literal hex / numeric `rgb()`/`rgba()` colour; no scripts, links,
   styles, images, `url()` or `var()`. A near-black brand mark is drawn in
   `currentColor`, so it reads in Dark and Light alike.

`pill plugin test <path>` runs these checks once the integration host
ships; it runs channel packages today.

## Adding your own

The owner adds a package of their own in Settings, Integrations, **Add
custom plugin**: the full path of its `pill-plugin.json` (or one under
`~/`) on one of their machines.

- **Read on that machine, checked on the hub.** The file must be named
  `pill-plugin.json` where every link leads, be a regular file of at most
  256 KiB, and be an integration's manifest that is not built in. Its icon,
  when it names one, must be an SVG inside the package's own folder, a
  regular file under 8 KiB with no doctype, entity, script, style,
  foreignObject, event handler, link (`href`), `url(` or `javascript:`. The machine
  sends its text with the manifest; the hub checks it again and keeps it
  with what it added (an icon changed later shows once the plugin is
  updated, or removed and added again). Screens draw only its plain shapes (paths,
  circles, rectangles, lines, polygons and groups), painted `none`,
  `currentColor` (the text's colour, so a black mark reads in Dark and
  Light alike) or the brand's own colours as hex (`#F38020`) or numeric
  `rgb()`/`rgba()`; never scripts, links, styles, images, `url(...)` or
  `var(...)`. An icon with anything else shows the default one. The hub then holds the
  manifest to every check above: the `custom` tier, no `allow_scripts`, no
  `git_url` or `git_rev`, no `with`, no `max_download_bytes` or
  `max_unpacked_bytes`, no `permissions.network_cidrs`, no
  `runtime.run_folder` or `runtime.remote_browser`, an id of your own
  (never `dev.pill.` or a built-in's), and, where its install links a
  program into Pill's own installs, a program name no built-in looks for
  there (see [`install`](#install)). A machine whose pill.dev is from
  before plugins of your own is told to update first.
- **Added as checked.** **Check file** says what the plugin adds: its
  name, kind and icon, the machine or hosted server it runs on (**Hosted
  server** where a profile gives the server's host), and where it is
  listed. Everything its manifest says it runs and reaches is under
  **Technical details**, closed until it is opened. **What it runs**: its
  program and fixed arguments, or a hosted server's address with what the
  manifest gives any setup field it names (every value of a `select`, so
  every host it can lead to is read there; the default of a field, or of a
  `host` field's `port`), the variables set on
  every run, what installing it downloads or installs (with the Python a
  `uv` install pins, `install.python`), each trigger's
  arguments, the files and variables each profile adds (**More variables**:
  `profiles.config_dir_env`, `.extra_dir_envs`, `.file_envs`, each
  field's, and `profiles.profile_env_var` only under the
  `keychain_namespace` and `oauth_token_set` isolations, the only ones
  that set it), the variables its secrets reach it in (**Secret
  variables**: `auth.secrets[].env`, `auth.vault.session_env` and
  `auth.oauth.token_env`, by name alone; their values stay in the
  keystore). **Sign-in**: its sign-in, check, sign-out, vault and
  extension steps (which run for your setup outside the blocklists agents
  are held to), and what each browser sign-in sets (**Addresses**: the
  page `auth.oauth` opens and where it gets tokens from, with what the
  manifest gives any setup field an address names, or for a device
  sign-in its machine runs where it gets a code and tokens from and where
  it signs out, or for a hosted server the hosts besides the server's own
  its sign-in may use: those `permissions.network` names that its address
  leads to by no choice, a `*.` as it is written (at a company's typed
  subdomain, only those written out whole); **Parameters**: the `extra_params` of `auth.oauth` or
  `auth.remote_mcp_oauth`; its scopes at each level offered, or that none
  are specified there, so the server grants its default or, for a hosted
  server, Pill asks for what the server lists; its client's id; and for a
  hosted server how its client is got and proves itself, the redirect
  URI, what limits Read-only and whose tokens it accepts; never a client
  secret; and only of a sign-in Pill itself makes, never of an `oauth` a
  program's own sign-in leaves unread). **Machine access**, where it uses
  anything of its machine's own: **Needs**, a Mac for `macos_node_only`;
  **Files**, those outside its own folders (`permissions.files`); and
  **Mac permissions** (`permissions.os_permissions`). **Other machines**:
  whether they may use it through its own (**Access**, with a line of its
  own where its MCP server, or a command-line tool's triggers, run outside
  the sandbox there), and what such a call is
  allowed: **Helper programs**, what else it may start
  (`runtime.exec_helpers`); **Network**, the hosts it may reach
  (`permissions.network`), plus the site or server a profile names, or
  that alone where the manifest lists no host, or **None** for a
  program that reaches no network; and **Extra ports**, those
  besides 443 (`runtime.egress_ports`), each with how it is held to TLS.
  A port a profile gives (`port_field`) is said by its field's name, with
  every port the manifest itself may fill it with (its default, a
  preset's and a choice's) that such a call may name, or **from setup**
  where there is none. All three are shown whether other machines may use
  it or not; a hosted server has none of them, nor any **Machine
  access**: the hub calls it itself. **Plugin file**: where it is, and the `manifest_sha256` of
  the text checked. A hosted server's `remote_mcp_headers` are checked by
  the hub and shown nowhere. Every C0 and C1 control, format character (bidi marks,
  zero-width characters), the line and paragraph separators `U+2028` and
  `U+2029`, and the fillers that draw as blank (Hangul's `U+115F`,
  `U+1160`, `U+3164` and `U+FFA0`, and Braille's blank `U+2800`) are
  shown as `\u{...}` escapes, never
  hidden. **Add plugin** passes the
  hash back (`integration.plugin_add`'s `manifest_sha256`) with the file's
  real path, and the hub refuses the add if the file on the machine changed
  in between: check it again, then add it.
- **In test until approved.** A plugin added starts in test: no agent runs
  it, finds it in the catalog, has it suggested, asks for access to it or
  sets a routine off it, and it cannot be connected by hand. **Approve**
  connects it on its machine with the levels its manifest offers
  (`standard` where it names none), so access can be given at once.
- **The hub keeps what passed.** The text checked when it was added is
  what every run is planned from: an edit to the file afterwards changes
  nothing until the plugin is updated, or removed and added again.
- **Updating it in place** (`integration.plugin_update`, with the
  `plugin`'s id and the `manifest_sha256` its check answered) puts an
  approved plugin's edited file in force and keeps its connection,
  profiles, access, Allow once grants and secrets. The owner's alone, from
  a paired device as an approval is; no agent has a tool for it, and
  Settings has no button for it yet.
  - **What was seen is what is used.** `integration.plugin_check` of an
    approved plugin's own file answers `update` too: the hash in force
    (`installed_sha256`), what the file changes of it (`changes`), and why
    it would be refused, if it would (`refused`, never said to an agent).
    The update reads the file once more, from the machine and path it was
    added from alone, and keeps the very text it hashed: a hash that is not
    the one given, a link that leads to another folder, or another id is
    refused. As with an approval, the package's own scripts are pinned by
    their folder, not by hash.
  - **What changed**, in the check and in the update's answer, is a list of
    `{ what, added, removed }`: `program` (with its fixed arguments),
    `server`, `network`, `other_machines`, `helpers`, `unix_sockets`,
    `files`, `levels`, `level_commands`, `blocked` (a line removed is allowed from now on),
    `triggers`, `install`, `variables`, `more_variables`,
    `secret_variables`, `setup` and `sign_ins`; anything else is named by
    its place alone, under `other` (`agent_hints.safety_notes`). What a
    setup field gives a hosted server's address is said under `server`, as
    the address is; a macOS permission (`permissions.os_permissions`) under
    `files`; and under `other_machines`, that it runs only on a Mac or on
    the machine it is set up on, and that its triggers, or its MCP server,
    run outside the sandbox.
  - **Held to a new plugin's checks**, and refused where what is kept would
    no longer mean what it did: how it runs (`runtime.mode`); and for the
    profiles it has, the way in each uses (its flow, OAuth client,
    addresses and scopes), a secret's name, variable or kind, a field's
    type, variable or the value it is left to, a hosted server's address,
    and how profiles are kept apart (`isolation`, their folders' variables
    and paths). A server's or a sign-in's address written as it was counts
    as changed too, where a profile's choice now leads to another host. The
    refusal names each. Remove the plugin, then add it again. One in test,
    or that no longer passes its checks, is not updated either.
  - **Levels are never raised.** One no longer offered holds every
    profile, access and grant above it down to the most offered below it,
    as a built-in's new release does, and offering it again gives it back
    to nobody.
  - **At once, or not at all.** If the hub cannot keep it or the record
    does not take it, the old one stays in force. Updated, its MCP
    servers' sessions end and open again from the new manifest, and
    routines and subscriptions on its triggers run as it says now; one
    whose trigger is gone waits, or ends, and says why. A new pinned
    version or Python (`install`) is not installed by the update: run its
    install (`integration.install`) again on its machine.
- **Approving it.** The plugin's page has the same **Technical details**,
  read from the hub's kept copy, and so has **Approve**'s confirm, under
  what decides it in plain words: the plugin's kind, where it runs, the
  most it can do, and whether other machines can use it once it is
  approved. Where its machine cannot sandbox their calls, is offline, is
  gone or has not said, both say so instead of that approving
  lets them (**Approve** is not offered while the machine is offline or
  gone). If its connection cannot be made, it stays in
  test.
- **When an agent asks.** An agent asking to add or approve a plugin
  raises an ask in the Inbox, with the same few facts and the same closed
  **Technical details**, pinned to the file as it was read. What the agent
  says of where the plugin came from is said as its own word. Approving
  always means opening the ask: its row in the list has no tick.
  The hub holds to that whatever app answers: a yes sent among several
  answers (`ask.answer_many`) never approves a plugin.
- **When it no longer passes.** A kept plugin whose text no longer reads,
  no longer matches its hash or no longer passes its checks is listed in
  Settings with an error and why, as an MCP server or command-line tool as
  it was. It is never approved, connected by hand, run, or asked for by an
  agent: remove it, then add it again. A connection of the custom tier
  with no plugin kept under its id (left when the hub's whole plugins
  file is lost or does not read) is listed the same way, so it and its
  access can be removed. A built-in's connection, or one of another tier,
  never is.
- **Removing it** takes away its connection with every profile, access
  and grant of it, and wipes each profile's secrets on every machine it was
  used on ([What a removed profile leaves](#what-a-removed-profile-leaves)).
  The package's own files stay where they are.
