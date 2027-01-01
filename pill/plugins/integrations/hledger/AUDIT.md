# Audit: hledger (`dev.pill.hledger`)

Audited 2026-12-18. Downloads, checksums and runs were done in clean cloud sandboxes.

| | |
|---|---|
| Upstream | https://github.com/hledgerorg/hledger (moved from `simonmichael/hledger`; GitHub redirects) |
| License | `GPL-3.0-or-later` |
| Program | `hledger` (`open_source_cli`, runtime `cli`) |
| Pin | `github_release` at exactly `2.0`, `no_auto_update: true` |
| Auth | `none` |
| Category | `business_finance` / `accounting_finance` |

## License and how it runs

hledger is GPL-3.0-or-later. Pill downloads upstream's own release archive, checks its SHA-256, and runs the
`hledger` program in it **unmodified, as a separate program**: arguments in, text out. Pill neither links to hledger
nor changes, rebuilds or redistributes it inside its own code, so hledger's license stays hledger's and does not
reach Pill's. Its source is the upstream repository above, at tag `2.0`.

## Provenance

GitHub release `2.0` (published 2026-12-02, not a pre-release; 1.99.x were pre-releases). Homebrew's `hledger`
formula is at the same `2.0`.

| Platform | File | SHA-256 |
|---|---|---|
| `darwin_arm64` | `hledger-mac-arm64.tar.gz` | `0316f54817cef7a608bed8ef6a548930ccea0be5102339958c62e2f69d9b6bd2` |
| `darwin_x86_64` | `hledger-mac-x64.tar.gz` | `a6cf8c3915baaf400e9c82b7abd5899640c4f2467b3f46e6d7a41c81be305981` |
| `linux_x86_64` | `hledger-linux-x64.tar.gz` | `59863ba8f20c9db697b152472a4f962322b62f368751a7ef9ba305ef77cffc70` |
| `windows_x86_64` | `hledger-windows-x64.zip` | `6f75d41cc6ac560cb4661906d8af12f0c431ab30a122fb66bb482d369f0b4008` |

- Each sum was computed from a fresh download and is identical to the `sha256:` digest GitHub's release API lists
  for the asset.
- Layout: each tar.gz holds `hledger`, `hledger-ui` and `hledger-web` at its top, with man pages and info files; the
  zip holds `hledger.exe`, `hledger-ui.exe` and `hledger-web.exe`. `asset_pattern` is `hledger`, and
  `asset_patterns.windows_x86_64` is `hledger.exe`. Only `hledger` is linked; `hledger-ui` (a terminal UI) and
  `hledger-web` (a web server) are never run.
- The Linux build is a static x86-64 ELF (`file`: "statically linked"); `hledger --version` prints
  `hledger 2.0, linux-x86_64`.
- No Linux arm64 build is published for 2.0 (only a test build under another tag), so `linux_arm64` is not offered.
- Largest download 70 MB (macOS arm64), about 280 MB unpacked: within the default limits.

## Live run (2026-12-18)

In a clean cloud sandbox (Ubuntu 24.04, x86-64), the Linux archive was downloaded from its pinned address, its
SHA-256 checked (`OK`), and `hledger` alone unpacked from it. On a four-transaction test journal (opening balance,
a coffee, a client payment, a hosting bill, and a balance assertion of `6153.00 EUR` on the bank account):

- `bal`, `bs`, `is`, `reg expenses`, `check`, `stats`, `accounts` and `print -O json` all ran and exited 0;
- `bs` showed assets `6153.00 EUR`, the asserted balance, and `is` showed revenue `1200.00 EUR`, expenses
  `47.00 EUR` and net `1153.00 EUR`;
- `check` passed its default checks (parseable, autobalanced, assertions, lots), and `stats` read 4 transactions, 5 accounts
  and 1 commodity.

## Commands

hledger runs any `hledger-<name>` program on the `PATH` as `hledger <name>` (add-ons). So both levels list the
commands they may run (`tier_subcommands`), and nothing else runs, add-ons included:

- **Read-only** (`read_only`): the reports and checks, each by its name and its own short alias:
  `accounts`/`acc`, `activity`, `aregister`/`areg`, `balance`/`bal`, `balancesheet`/`bs`,
  `balancesheetequity`/`bse`, `cashflow`/`cf`, `check`, `close`, `codes`, `commodities`/`comm`,
  `descriptions`/`desc`, `diff`, `files`, `holdings`, `incomestatement`/`is`, `notes`, `payees`, `prices`, `print`,
  `register`/`reg`, `rewrite`, `roi`, `stats`, `tags`, `transactions`/`tx`. `close` and `rewrite` print entries and
  never write the journal.
- **Standard**: all of those, plus `import` (adds new transactions from CSV files to the journal) and `init`
  (writes starter journal files).

Blocked at every level (`blocked_subcommands`), as well as left off both lists:

| Command | Why |
|---|---|
| `repl` | an interactive prompt whose `!SHELLCMD` runs a shell command (`hledger` quick reference: "repl commands: HLEDGERCMD !SHELLCMD") |
| `run` | runs hledger commands read from files or the command line, past the level's list |
| `get` | "runs getdata and getprices helper scripts" to fetch data: someone else's code |
| `ui`, `web` | add-ons: a full-screen terminal UI, and a web server that listens for connections |
| `add` | terminal prompts, which a call can't answer |
| `setup` | makes a network request for the latest release |

Blocked flags. hledger parses with cmdargs, which takes **any unambiguous prefix of a long flag** (`--vi` is
`--view`), and Pill matches flags by their exact name. So every spelling that one of the 39 allowed commands
accepts is listed on its own. Each prefix was tried against hledger 2.0 under every allowed command (2026-12-19),
and any spelling one command took is blocked everywhere:

| Flag | Spellings blocked | Level | Why |
|---|---|---|---|
| `--view` | `--v`, `--vi`, `--vie`, `--view` | every | writes a report and opens it in the system's default viewer (a web browser for HTML) |
| `--webman` | `--we`, `--web`, `--webm`, `--webma`, `--webman` | every | opens the manual in a web browser |
| `--man`, `--info` | `--m`, `--ma`, `--man`; `--info` | every | start `man` or `info` |
| `--write-lang` | `--wr` through `--write-lang` (9) | every | writes a translation file into the config folder |
| `--output-file` | `-o`, `--ou` through `--output-file` (10) | every | writes the report to a file: a file that holds a rules file's `source` line runs a command once read (below); the report comes back on screen anyway |
| `--conf` | `--con`, `--conf` | every | adds every option a file holds, `-o` included |
| `--get` (`import`) | `-g`, `--g`, `--ge`, `--get` | every, under `import` | `import --get` runs the same `getdata` and `getprices` helper scripts as `get` |
| `--new` | `--n`, `--ne`, `--new` | Read-only | `print --new` records the latest dates seen in `.latest.<file>` beside the journal |

`--i` through `--inf` and `--o` through `--output-f` (except under `stats`, which lists them above) were ambiguous
under every command, so hledger refuses them itself. The flags `-n`/`--no-conf` and the `--no-c...` prefixes only
turn the config file off.

Values Pill refuses, whatever flag carries them:

| Rule | Why |
|---|---|
| `blocked_arg_substrings: [".rules"]` | Since 1.50 a CSV rules file's `source \| CMD` line runs `CMD` through the shell when hledger reads the file. A call may not name one (`-f x.rules`, `--rules=x.rules`); `-f bank.csv` still reads a sibling `bank.csv.rules` |
| `blocked_arg_prefixes: ["rules:"]` | the reader prefix that reads any file as rules |
| `blocked_arg_prefixes: ["@"]` | `@FILE` makes hledger read more arguments from a file, which Pill would never see |
| `tier_runtime.read_only.args: ["--no-conf"]` | At Read-only every call starts `hledger --no-conf --RTS ...` (general flags may come before the command; checked), so a `hledger.conf` found upward from the working folder adds nothing; a caller may not pass `--no-conf` itself |
| `runtime.args: ["--RTS"]` | Ends GHC runtime options ahead of every caller word, so a caller's `+RTS -S<file>` can't write a file (see "GHC runtime options") |

**Still open:** a journal that `include`s a rules file runs that file's `source` command when the journal is read,
and the `include` line is inside the journal, where no rule on the call's words sees it. At Standard, `import` given
no data files reads every `rules/*.rules` file beside the journal and runs their `source` commands, even with
`--dry-run`; the call names no rules file, so no argument rule can stop it. That is Standard-only and reads the
member's own files. The only rules file a call can put there is `init`'s sample
(`rules/bankofireland-checking.csv.rules`), which has no `source` line, and `init` never replaces a file that exists.
A tip and a safety note say both. At Standard, a `hledger.conf` in
or above the working folder still adds its options.

Since the command must be the first word of a call, an agent writes `hledger bal -f /books/main.journal`, never
`hledger -f /books/main.journal bal`; a safety note says so.

## GHC runtime options

Probed 2026-12-22 on the pinned `linux_x86_64` release (SHA-256 checked) in a clean cloud sandbox.

hledger is a Haskell program. `hledger +RTS --info` reports `GHC version 9.12.2` and `Flag -with-rtsopts -T`, and the
release takes every runtime option from the command line, unsafe ones included: upstream links the executable with
`-threaded -rtsopts -with-rtsopts=-T` (`hledger/hledger.cabal:228` at tag `2.0`, under no platform condition, so on
every platform). Among those options, several write a file (GHC 9.12.2 `rts/RtsFlags.c`): `+RTS -S<file>`,
`-s<file>` and `-t<file>` write a statistics file wherever their argument points (`:1426-1451`), `-hT` writes a heap
profile to `hledger.hp` in the working folder (or `<stem>.hp` anywhere with `-po<stem>`: `:1461-1477`,
`rts/ProfHeap.c:447-465`), and `-l -ol<file>` writes an eventlog to the named file (`:428`, `:1738-1750`).
`runtime.blocked_flags` cannot fence them: `-s`, `-S` and `-t` are everyday hledger flags (`-s/--strict`,
`-S/--sort-amount`, `-t/--tree`), and GHC reads those letters as runtime options only inside a `+RTS` block, before
hledger sees its argv, so a block on the letters would refuse everyday calls and still not say which words the
runtime takes. The Read-only pin `--no-conf` does not touch them either.

- Without a fence, each of the three statistics options wrote the named file and hledger exited 0, at Read-only
  (`hledger --no-conf +RTS -S<file> -RTS bal -f J`, and behind the command: `hledger --no-conf bal -f J +RTS
  -S<file>`) and at Standard alike, including a path outside the working folder.
- `runtime.args` is `["--RTS"]`. The argv is the level's pins, then `runtime.args`, then the caller's words:
  `hledger --no-conf --RTS <caller words>` at Read-only and `hledger --RTS <caller words>` at Standard. `--RTS` tells
  the runtime to stop reading runtime options (GHC 9.12.2 `rts/RtsFlags.c:781-786`: "The '--RTS' argument disables
  all future +RTS ... -RTS processing.") and is itself taken out of the argv, so hledger never sees it. Every later
  word, `+RTS` included, goes to hledger unread.
- With `--RTS` in place, all three statistics options exit 1 and write nothing at both levels: before the command
  (`command +RTS is not recognised`), after it (`Unknown flag: -/`), and behind a repeated `--RTS` (`Unknown flag:
  --RTS`).
- The fence changes no call: `bal`, `bs`, `is -M`, `reg -O json`, `print`, `accounts`, `stats`, `files`,
  `--version` and `bal -f J -- assets` exit 0 at both levels, `bal` and `reg -O json` print byte for byte what they
  printed without it, `check -s` runs its strict checks (exit 1 on the test journal's undeclared accounts), and `init`
  and `import --dry-run` still run at Standard.
- The command is still the caller's first word. `tier_subcommands` reads the caller's words alone (`allowlisted` in
  `pill/crates/proto/src/integrations_exec.rs`). `blocked_subcommands` reads `fixed ++ manifest ++ caller`
  (`blocked_prefix`), and its matcher closes a manifest flag's value list where the caller's words start
  (`matches`), so `--RTS` never swallows the caller's subcommand.
- The runtime also reads options from a `GHCRTS` environment variable, which `--RTS` does not fence: `GHCRTS=-S<file>`
  still wrote with `--RTS` first. The runner clears the environment before each run, `env_overrides` sets only
  `NO_COLOR`, and hledger declares no secrets, so no caller can set it; `GHCRTS` is also in `DANGEROUS_ENV`, so no
  manifest override, secret or profile variable may ever name it, and the node refuses it at every run.
- Maintenance: re-probe on every hledger version bump. If upstream links with `-rtsopts=ignoreAll`, the runtime
  leaves `--RTS` in the argv, where hledger would refuse it as an unknown flag on every call (fail closed).
- `hledger-ui` and `hledger-web` in the same archive are GHC programs too, but Pill never runs them.

## Files it reads

- The journal is the file `-f` names. Pill runs hledger with an environment of its own: `LEDGER_FILE` is not passed
  through, and on Linux `HOME` is the profile's own folder, so `~/.hledger.journal` is never the member's there. On macOS
  `HOME` stays the user's own, and on Windows hledger asks the system for the user's folder and ignores `HOME`, so on
  both a call without `-f` reads the member's `~/.hledger.journal`. The setup note and a safety note
  ask for `-f` with an absolute path on every call.
- Journals may `include` other files, a CSV file reads its `.rules` file, and `import` with no data files reads
  every `rules/*.rules` beside the journal; a rules file's `source` line can run a command (above). `import` writes
  the journal. `init` (Standard) writes starter files: journals, `data/` and `prices/` with starter scripts for `get`
  (blocked), and `rules/` with a sample rules file.
- A `hledger.conf` found upward from the working folder, or in the config folder, adds options to every command,
  including ones that write (`-o`); Read-only pins `--no-conf`.

## Includes in a piped journal

Probed 2026-12-23 on the pinned `linux_x86_64` release (SHA-256 checked) in a clean cloud sandbox, then through the
node's own runner, a call from elsewhere held by Landlock. A journal on standard input (`-f -`) may `include` a file
like any other, and no rule on the call's words sees that line.

- **What it reaches:** `include /path/x.journal` prints that journal, by an absolute path, a relative one or a
  pattern (`x.jou*`). A file that is no journal fails the run (exit 1), and the error quotes the line it stopped at:
  the first line of `/etc/passwd`, or of any text file. `files` lists the paths alone. A CSV file needs its `.rules`
  beside it, and an included rules file's `source` command runs.
- **No guard upstream:** hledger 2.0 has no flag that turns `include` off or limits it. Its help for the general
  flags, `bal`, `print`, `import` and `check` names none, and `--no-include`, `--no-includes`, `--sandbox`, `--safe`
  and `--restricted` are all unknown (exit 1). `--no-conf` changes nothing here. `-f timedot:-` and `-f csv:-` refuse
  the line, but they read another format, so they cannot be pinned.
- **Read-only takes no standard input** (`runtime.allow_read_only_stdin` is not set), so this is Standard's alone; a
  journal that is a file already may include others at both levels.
- **From another machine or a sandbox,** the OS sandbox holds the run. On Linux a journal in the member's home was
  refused (`openFile: permission denied`), and a `source` command did not run (`/bin/sh: posix_spawnp: permission
  denied`: a confined run starts its own program alone). The system's own folders stay readable, `/etc` and `/opt`
  among them, so a world-readable file there can still be included. macOS is held by the same list of programs and by
  its denied folders; that was not run live.
- **On the member's own machine** nothing holds an include, or a `source` command, but the person's own rights. A
  safety note says to read a journal first.

## Coder paths from another machine (`runtime.block_coder_paths`)

hledger reads a file named after a reader prefix in that format: `csv:/etc/passwd`, `ssv:`, `tsv:`, `journal:`, `timeclock:~/x`, `timedot:` (and `rules:`, which `blocked_arg_prefixes` refuses outright). A call from another machine or a sandbox was already refused a word starting with a host path (`-f /books/x.journal` from elsewhere included), but `-f csv:/etc/passwd` starts with a letter and passed. The manifest now sets `"block_coder_paths": true`, so such a call is refused any single-colon prefix aimed at a host path (`--file=journal:/etc/x`, `-fcsv:/etc/passwd` too), any `:` or quote before one, and any `scheme://` address, on the hub before it is sent and on the node again.

Its queries were checked against the rule and still pass: account names (`expenses:food`, `assets:bank:checking`), `acct:^assets`, `desc:coffee`, `payee:Acme Co`, `date:2026/01..2026/02`, `date:2026-11`, `amt:>100`, `tag:client=acme` and `expr:desc:a AND acct:b`. A query whose pattern itself starts with `/`, `~` or `..` (`desc:/x`) is refused from elsewhere, as a path would be; a regex alias (`--alias=/old/=new`) already was. An escaped regex is too: `cur:\$` and `desc:\.com` start their pattern with `\`, which the rule reads as a Windows path, so a call from another machine or a sandbox is refused one (an accepted trade-off: the same query runs on the member's own machine, and from elsewhere `cur:USD` or `desc:example.com` say the same for ordinary names). A run on the member's own machine is not held to it. The manifest declares no `triggers`.

## Telemetry, updates and network

- No telemetry and no update check. hledger itself makes one network request, in `setup` (blocked); `get` and
  `import --get` run helper scripts that may reach any host (blocked), and a rules file's `source` command can too. `env_overrides`: `NO_COLOR=1`
  for plain output; Pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`,
  `DISABLE_TELEMETRY=1`) applies on top.
- `permissions.network`: none.
- No webhooks: `web` is blocked, there are no triggers, and `permissions.public_webhook` is absent.

## Profiles

`multi_profile: false`, `isolation: xdg_env`: hledger keeps no account and no sign-in; its config folder follows
`XDG_CONFIG_HOME`.

Since 2027-01-01 a call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone
with the run. `hledger.conf` is in the profile on every system, and on Linux the default journal is too
(`home/.hledger.journal`; on macOS and Windows that is the member's own, see "Files it reads"). A journal may name a
command (`source |cmd` in the rules it includes): one such a call left ran at the next run on the machine itself, at
Read-only too, where nothing confines it (checked with the pinned version on Linux). So a call from elsewhere
passes its journal as an input file with `-f`, and finds none the profile keeps; what `add` or `import` writes to the
default journal from elsewhere is lost with the call. The node's first start that does this moves the profiles' folder,
where any file is in it, to `integrations/set-aside/hledger-<id>` in its data, and never deletes that, since a journal
may be there; one with nothing in it but empty folders is deleted. Look through it, and put a journal back in the
profile's `home` only if you know its every line. Removing the profile deletes its part of it too.
