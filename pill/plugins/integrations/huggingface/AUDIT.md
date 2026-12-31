# Hugging Face: audit

| | |
|---|---|
| Upstream | https://github.com/huggingface/huggingface_hub (`hf`, Python) |
| License | `Apache-2.0` |
| Install | `uv`: `huggingface_hub==2.7.0` (latest stable at audit, released 2026-12-10) |
| PyPI sums | wheel `huggingface_hub-2.7.0-py3-none-any.whl` sha256 `25ba03433b07d6283d9e2e44dec70dc81995018c2800d72653dcb2ec2a2f8ad6`; sdist `huggingface_hub-2.7.0.tar.gz` sha256 `b26eb4d291078cb7dfa29f7673e58c9656e2f6cdefb6af7ea409b2e372e52e4c` |
| Sign-in | `api_key_guided`: `HF_TOKEN`, tested with `hf auth whoami --format json` |
| Audited | 2026-12-13, `hf` 2.7.0 installed in a sandbox and its help read |

## Checks

- **Pinned.** `uv` installs exactly `huggingface_hub==2.7.0`; the PyPI
  sums above were read from PyPI's JSON API for the record (uv checks the
  index's hashes itself; pill keeps no SHA-256 for `uv`).
- **Telemetry and updates.** `HF_HUB_DISABLE_TELEMETRY=1`,
  `HF_HUB_DISABLE_UPDATE_CHECK=1` and `HF_HUB_DISABLE_EXPERIMENTAL_WARNING=1`
  (all read in `huggingface_hub/constants.py` 2.7.0). `hf update`
  (self-update) is blocked.
- **Code loading.** `hf extensions install|update|exec` and `hf ext
  install|update|exec` (install, re-fetch at its latest commit or run a
  third-party CLI extension) and `hf skills add|update` (write skill files
  into agent folders, `-g` globally) are blocked at every level. `hf <name>`
  and the group's registered name reach extensions too, so every level runs
  only the commands it lists: see
  [below](#extensions-run-as-hf-name-runtimetier_subcommands-2026-12-31).
- **Read-only.** Runs only commands that read, whatever the profile's token
  may do: see
  [below](#read-only-commands-runtimetier_subcommandsread_only-2026-12-31).
- **Profiles.** `xdg_env` plus `HF_HOME` per profile, so each profile has
  its own stored token and cache. The token reaches `hf` only as `HF_TOKEN`.
- **Revoking and printing tokens.** `hf auth revoke` and `hf auth token` are
  blocked at every level: see
  [below](#blocked-token-commands-runtimeblocked_subcommands-2026-12-29).
- **Another token, and the machine's folders.** `--token`, `--local-dir` and
  `--cache-dir` are refused at Read-only: see
  [below](#blocked-flags-runtimeblocked_flags-2026-12-31).
- **Printing a local file.** `hf models card`, `hf datasets card` and `hf
  spaces card` are blocked at every level: see
  [below](#blocked-card-commands-runtimeblocked_subcommands-2026-12-31). So is
  `--revision` on `hf cache verify`: see
  [below](#blocked-flags-runtimeblocked_flags-2026-12-31).
- **The token in a job's environment.** The `hf jobs` commands that start or
  schedule a job refuse `-e`/`--env` with `HF_TOKEN` in the value, and
  `--env-file`, at every level: see
  [below](#a-jobs-environment-blocked_flag_value_substrings-and-blocked_flags-2026-12-31).
- **Paid actions.** `hf jobs`, `hf endpoints` and `hf sandbox` spend money
  on the member's account; they stay available (no artificial fences) and
  the safety notes ask for confirmation of cost.
- **Network.** `huggingface.co`, `*.huggingface.co` and `*.hf.co` (Xet and
  CDN storage).
- **Triggers.** One poll: see [below](#triggers).

## Triggers

One poll of a read. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `jobs.status_changed` | `hf jobs ps --all --namespace {param:namespace} --limit 100 --format json` | 30 s | `id`; watches `status` |

- **How it was checked.** Run on 2026-12-27 on the pinned 2.7.0 (Linux x86-64) in a network namespace whose only way out was a `CONNECT` proxy taking port 443 alone, as a trigger's network is, against a local stand-in for the API. No Hugging Face account was used. An empty list prints `[]`, and the hint about a longer list goes to stderr.
- **What Pill reads.** `field_allowlist` names every field; the rest goes as the answer is read, before anything is compared, kept or passed on. Each job's `environment` is printed as it was set, and a value put there and not in `secrets` is in clear; `command` and `arguments` can hold one too. None of the three is read, nor `secrets`, `labels` or the job's SSH address.
- **`--all` is needed**: without it a job that ends goes off the list and never says how. `ps` is an alias of `list`. The CLI replaces `status` with its stage, one word.
- **The first 100 alone** (`emit_removed: false`): a job that goes off the list is no event. The order isn't documented; newest first is assumed, and is still to be checked on a live account.

## Blocked token commands (`runtime.blocked_subcommands`, 2026-12-29)

Refused at every level (`blocked_subcommands` has no per-level form). Neither
has an alias in the pinned 2.7.0 (`cli/auth.py`).

- **`hf auth revoke <token>...`** revokes, for good, every token it is given.
  It takes them as plain arguments, so no blocked flag catches them, and
  sends `POST /api/credentials/revoke` with no `Authorization` header
  (`revoke_tokens`, `_login.py`), so the profile's read token never limited
  it. No agent needs it: the member revokes a token on the Hub's settings
  page.
- **`hf auth token`** prints the profile's own token. digitalocean, flyctl and
  heroku block theirs too.

## Blocked card commands (`runtime.blocked_subcommands`, 2026-12-31)

`hf models card`, `hf datasets card` and `hf spaces card` print a repo's
`README.md`, but when their argument is the path of a file they open that file
instead (`RepoCard.load`, `repocard.py`). Run on 2.7.0, each printed all of
`/proc/self/environ`, the profile's `HF_TOKEN` in it. Refused at every level,
as `hf auth token` is. None has an alias in the pinned 2.7.0 (`cli/models.py`,
`cli/datasets.py`, `cli/spaces.py`).

A card can still be read:

- **Standard and Admin:** `hf cp hf://<repo>/README.md -` prints it, with
  `datasets/` or `spaces/` ahead of the repo for those. The source of a copy to
  `-` can only be a file on the Hub (`_run_cp`, `cli/_cp.py`).
- **Every level:** `hf download <repo> README.md` saves it in the profile's
  cache and prints the file's path.

This stops reads that print a local file by accident or by a planted argument.
It doesn't keep the token from a Standard or Admin caller set on having it:
those levels may upload the machine's files and hand jobs its environment.

## Extensions run as `hf <name>` (`runtime.tier_subcommands`, 2026-12-31)

`hf` takes a first word that is none of its own commands as an extension's
name (`dispatch_unknown_top_level_extension`, `cli/extensions.py`, 2.7.0). An
installed one runs at once, with the profile's `HF_TOKEN` in its environment.
For any other it looks for `huggingface/hf-<name>` on GitHub, asks `Install
it? [y/N]`, and on a `y` from `stdin` installs and runs it. 2.7.0 has no
variable or flag that turns this off, and blocking `hf extensions install`
never stopped it.

So every level has a list, and a call runs only if its first words are on it,
word for word:

- **Standard and Admin** list `hf`'s own top-level commands (`_LAZY_COMMANDS`
  and `_LAZY_GROUPS`, `cli/hf.py`, with the alias `ext`; `update` is blocked).
  Both lists are the same: they keep extensions out and hold back no command
  of `hf`'s own.
- **Read-only** lists the commands that only read: see
  [below](#read-only-commands-runtimetier_subcommandsread_only-2026-12-31).

The words are read as typed, so a call that starts with a flag is refused:
`hf version`, not `hf --version`, and `hf <command> --help`, not `hf --help`.

What that closes, at all three levels:

- **`hf <name>`**: `<name>` is on no list, so no extension runs that way,
  neither one the member installed nor one a call put there.
- **The group's registered name.** `hf` registers the group as the one name
  `extensions | ext` (`cli/hf.py`) and looks a first word up as registered
  before it looks for an alias (`get_command`, `cli/_cli_utils.py`), so that
  whole name, given as one word, reaches `install`, `exec` and `update`.
  `blocked_subcommands` can't name it, since its words take no spaces. No list
  holds it.
- **A planted extension.** `hf` keeps extensions in
  `~/.local/share/hf/extensions`, not in `HF_HOME`, and runs the program an
  extension's `manifest.json` names (`executable_path`), whatever it is. At
  Standard and Admin `hf download --local-dir`, `hf cp`, `hf repos cp`, `hf
  buckets cp`, `hf sync` and `hf buckets sync` can write that file; at
  Read-only nothing can (`--local-dir` is refused there). What they leave
  can't be run: `hf <name>` is on no list, and `extensions exec` and `ext
  exec` are blocked.

**Other CLIs.** The other built-ins that `uv` installs and that block
subcommands were read at their pinned versions for the same gap: `adeu`,
`apple-notes`, `azure`, `citeurl`, `comfyui`, `linode`, `marimo`, `mlflow` and
`prowler`. None takes a command name with a `|` or a space in it as one word.

## Read-only commands (`runtime.tier_subcommands.read_only`, 2026-12-31)

Each was read in the pinned 2.7.0 (`cli/*.py`, and the `HfApi` methods it
calls): it reads from the Hub or this machine, and changes nothing on the Hub.
`download` writes the files it fetches to the profile's own cache (`HF_HOME`),
and nowhere else: the flags that name another folder are
[refused](#blocked-flags-runtimeblocked_flags-2026-12-31). The list holds with
any token, so a Read-only grant may use a profile that can write.

88 commands:

- `download`
- `env`
- `version`
- `auth`: `whoami`, `list`, `ls`
- `billing`: `credits info`
- `buckets`: `list`, `ls`, `info`
- `cache`: `list`, `ls`, `verify`
- `collections`: `list`, `ls`, `info`
- `datasets`: `list`, `ls`, `leaderboard`, `info`, `parquet`
- `discussions`: `list`, `ls`, `info`, `diff`
- `endpoints`: `list`, `ls`, `hardware`, `catalog list`, `catalog ls`, `list-catalog`
- `extensions`: `list`, `ls`, `search`
- `ext`: `list`, `ls`, `search`
- `jobs`: `list`, `ls`, `ps`, `logs`, `stats`, `hardware`, `inspect`, `wait`, `scheduled list`, `scheduled ls`, `scheduled ps`, `scheduled inspect`
- `models`: `list`, `ls`, `info`
- `papers`: `list`, `ls`, `search`, `info`, `read`
- `repos`: `list`, `ls`, `tag list`, `tag ls`
- `resource-groups`: `list`, `ls`, `info`
- `sandbox`: `pool list`, `pool ls`, `process list`, `process ls`
- `skills`: `preview`, `list`, `ls`
- `spaces`: `list`, `ls`, `info`, `templates`, `search`, `wait`, `hardware`, `logs`, `zero-gpu quota`, `volumes list`, `volumes ls`, `secrets list`, `secrets ls`, `variables list`, `variables ls`
- `webhooks`: `list`, `ls`

Left out on purpose:

- **Writes:** `upload`, `cp`, `sync`, `repos cp`, `buckets cp`, `buckets sync`
  and every command that creates, changes or deletes something on the Hub.
  The copies run both ways. `download` reads files from a repo; a bucket's
  files need Standard.
- **Paid compute:** `jobs run`, `rerun` and `uv`, `endpoints deploy` and
  `resume`, `sandbox create` and `exec`, and the like. `billing credits
  purchase-link` makes a payment link.
- **This machine:** `auth login`, `logout` and `switch` change the kept
  tokens, `cache rm` and `prune` delete downloads, and `extensions remove`
  deletes an extension.
- **`datasets sql`** runs any SQL given to it in DuckDB, which can read and
  write local files. Standard and Admin keep it: see
  [below](#datasets-sql-at-standard-and-admin-2026-12-31).
- **`webhooks info`** prints the webhook's signing secret (`WebhookInfo.secret`,
  `hf_api.py`). `webhooks list` leaves that out, but prints each webhook's
  URL: see below.
- **`endpoints describe`** prints the API's whole answer (`endpoint.raw`).
  The API's own schema gives it a `secrets` map and the image registry's
  `credentials`, and doesn't say their values are left out. `endpoints list`
  prints chosen fields, neither of these among them.
- **`models card`, `datasets card` and `spaces card`** print a local file when
  their argument is the path of one, and are
  [blocked at every level](#blocked-card-commands-runtimeblocked_subcommands-2026-12-31).
  `hf download <repo> README.md` prints only the saved file's path, so a caller
  on the hosting machine can open it, and one on another machine can't read a
  card's text at Read-only.

Some reads show what the member put in clear, or part of a secret:

- a job's `environment` (`jobs list`, `jobs inspect`, `jobs scheduled`), logs,
  and a Space's variables;
- `webhooks list`: each webhook's URL, which can hold a secret of its own (a
  Slack webhook's does);
- `auth list`: the first 3 and last 4 characters of each token kept in the
  profile (`auth_list`, `_login.py`).

Of a Space's secrets, `hf` reads the name, the description and the time of the
last change alone (`SpaceSecret`, `_space_api.py`). A job's `secrets` it prints
as the API sends them (`JobInfo.secrets` and `JobSpec.secrets`,
`_jobs_api.py`), and so leaves nothing out itself: Hugging Face documents them
as encrypted, and its API's schema gives names alone.

## Blocked flags (`runtime.blocked_flags`, 2026-12-31)

- `--token` (global, Read-only)
- `--local-dir` (global, Read-only)
- `--cache-dir` (global, Read-only)
- `cache verify --revision` (every level)
- `--env-file` on `jobs run`, `jobs uv run`, `jobs scheduled run` and `jobs
  scheduled uv run` (every level): see
  [below](#a-jobs-environment-blocked_flag_value_substrings-and-blocked_flags-2026-12-31)

### `--token`

The Read-only list allows only commands that read, but nearly all of them take
`--token`, which `hf` uses over `HF_TOKEN` (`utils/_headers.py`,
`get_token_to_send`). A caller could have read as another account, past the
one the member connected. Refused at Read-only, on every command.

- **Spellings.** Read in the pinned 2.7.0 and run there: every command that
  signs its calls with a token given on the command line takes it as `--token`
  (`TokenOpt`, `cli/_cli_utils.py`), with no short form or alias. Only
  `hf auth revoke` takes tokens as plain arguments. The parser (Click) takes no
  shortened long flag (`--tok` is an error), so one entry holds them all.
- **Read-only alone.** A Standard or Admin run may already write, and a
  program `hf` starts may take a `--token` of its own, which a block at every
  level would refuse.
- **Whose `--token` it is, at Standard and Admin.** `hf jobs run` leaves
  everything after the image to the program. `hf sandbox exec` and `hf sandbox
  spawn` do so only after `--`: `hf sandbox exec <id> -- prog --token ...`.
  Without the `--` they take the flag for themselves, as do `hf jobs uv run`,
  `hf jobs scheduled run` and `hf jobs scheduled uv run`: the call is signed
  with that token and the program never sees the flag. So a Standard run can
  act as another account with a token its caller passes, even by accident.
- **Not a way around it.** `hf auth login` and `hf auth switch` change the
  token kept in the profile's `HF_HOME`; `HF_TOKEN`, set on every run, is read
  first (`get_token`, `utils/_auth.py`), and Read-only lists neither.
  `--token-name` names a kept token and is left alone. `--forward-hf-token`
  (`hf sandbox create`) sends the profile's own.

### `--local-dir`, `--cache-dir` and `cache verify --revision`

Every option of the 88 Read-only commands was read in the pinned 2.7.0, from
the parser itself. `--local-dir` and `--cache-dir` alone are there to name a
folder of the machine; `--revision` can be made to name a file. None has a
short form or an alias.

- **`--local-dir`** (`download`, `cache verify`). `download` writes a repo's
  files over whatever the folder holds, and the caller picks the repo: over
  `hf`'s own code, for one, which the next call runs with the profile's token.
  `cache verify --fail-on-extra-files` prints the name of every file in it.
- **`--cache-dir`** (`download`, `cache list`, `cache verify`). `download`
  makes a cache in any folder; the other two read one there.
- **`--revision` on `cache verify`**. It is looked up as a file in the cache's
  `refs`, and a path leads out of there (`_resolve_commit_hash_from_cache`,
  `utils/_verification.py`): the file's text is taken for a commit and printed
  in the error. Run on 2.7.0, it printed the token kept in `HF_HOME` and all of
  `/proc/self/environ`, and with a file that holds a folder's path it listed
  that folder. `cache verify` still checks the default revision, and no level
  can check another.

`--local-dir` and `--cache-dir` are refused at Read-only alone: a Standard or
Admin run may write files anyway. `cache verify --revision` is refused at every
level, since what it prints can be the profile's own token, as with `hf auth
token`.

**Still open: `--revision` on `download`,** also written
`hf://<repo>@<revision>`. When the Hub can't be reached, or answers with an
error such as a missing or gated repo, `download` looks the revision up as a
file in the same way (`file_download.py`, `_snapshot_download.py`). It prints
the text only if that text is itself a path out of the cache, such as one that
starts with `/`: run on 2.7.0, it did not print a kept token. It is left alone
because a download at a pinned version is an everyday read. `download` would
also save the commit's hash at such a path, but only for a revision the Hub
knows, and the Hub answered 404 to every one tried that starts with `/` or
holds `..` (2026-12-31). The other commands that take `--revision` only send
it to the Hub.

## A job's environment (`blocked_flag_value_substrings` and `blocked_flags`, 2026-12-31)

`hf jobs run`, `hf jobs uv run`, `hf jobs scheduled run` and `hf jobs scheduled
uv run` take `-e`/`--env` and `--env-file`. No other `jobs` command does (read
from the parser in the pinned 2.7.0; `jobs rerun` takes neither). A name given
without a value, such as `-e HF_TOKEN` or a line `HF_TOKEN` in the file, gets
its value from `hf`'s own environment (`parse_env_map`, `cli/_cli_utils.py`),
where the profile's token is. `hf` then prints the job's environment in clear
(`_print_job_summary`, `cli/jobs.py`): on stdout with `--dry-run`, on stderr
before a real job is sent. The Hub keeps it in clear too, where `jobs list` and
`jobs inspect` print it.

Run on 2.7.0 with a made-up token, all four commands printed it for `-e
HF_TOKEN`, `--env HF_TOKEN`, `--env-file /proc/self/environ` and an
`--env-file` holding the line `HF_TOKEN`. With `-s HF_TOKEN` and
`--secrets-file` they printed `***`.

Refused on those four commands, at every level:

- **`-e` and `--env` with `HF_TOKEN` in the value**, any ASCII case
  (`runtime.blocked_flag_value_substrings`).
- **`--env-file`**, whatever the file (`runtime.blocked_flags`): Pill doesn't
  read the file, so it can't tell a safe one from `/proc/self/environ`.

What to use: `-e NAME=value` for a plain value, `-s HF_TOKEN` for the token,
and `-s` or `--secrets-file` for any other secret.

What it costs:

- **Any value with `HF_TOKEN` in it** is refused, such as `-e
  HF_TOKEN_PATH=/x`.
- **Words after the value count as values too**, up to the next flag; `--` is
  not one. `hf jobs run -e FOO=bar python:3.12 python x.py HF_TOKEN` is
  refused. With another flag after the `-e` value, such as `-e FOO=bar --flavor
  cpu-basic`, it runs.
- **The job's own flags are read as `hf`'s.** A `-e`, `--env` or `--env-file`
  that belongs to the job's program is held to the same rules, and a cluster of
  short flags with an `e` in it counts as `-e`: `bash -ec "... $HF_TOKEN"` is
  refused, `bash -c` is not. Only `jobs run` leaves the flags after the image
  to the program; run on 2.7.0, the other three took a trailing `-e HF_TOKEN`
  for themselves and printed the token.

This stops the token being printed by accident or by a planted argument. It
doesn't keep it from a Standard or Admin caller set on having it: `-s HF_TOKEN`
hands it to a job that runs what the caller chose.

## `datasets sql` at Standard and Admin (2026-12-31)

`hf datasets sql` is left out of Read-only and runs at Standard and Admin. It
hands the caller's SQL to DuckDB and limits only DuckDB's dot commands
(`_raise_on_forbidden_query`, `_dataset_viewer.py`), so a query can read and
write any file the run can reach.

- **As Pill installs it, it doesn't run.** `huggingface_hub` names `duckdb` in
  its test and development extras alone, and Pill installs none of them. On a
  fresh `uv` install of 2.7.0 it stopped with `DuckDB is required`.
- **With DuckDB there, it reads local files.** `hf` uses the Python module, or
  else a `duckdb` program on `PATH`. Run on 2.7.0 with the module added, `SELECT
  content FROM read_text('<path>')` printed a local file, and with
  `/proc/self/environ` the profile's `HF_TOKEN`. The `duckdb` program was read
  in the source, not run.

Accepted: querying datasets is what the command is for, no flag of it narrows
what a query may read, and those levels already read and write the machine's
files (`upload`, `cp`, `sync`, `download --local-dir`).

## Re-audit

Bump `install.version` after reading the release notes; re-check the
`HF_HUB_*` opt-outs in `constants.py` and the command list for new
self-update or extension commands, and for any new way to pass, print or
revoke a token. Then match both kinds of list to the new version:

- **Standard and Admin:** the top-level commands in `cli/hf.py`. A new one is
  refused until listed, and one `hf` drops must go, since its name would then
  be an extension's.
- **Read-only:** every command and alias in `cli/*.py`. Read each new or
  changed one, and the `HfApi` methods it calls, before listing it: it may not
  write, spend, run what it is given, print a secret or print a local file.
  Read its options too: one that names a folder or a file of the machine is
  kept from Read-only in `blocked_flags`.
  Keep the list above the same as the manifest's (a test compares them).

Check too which `jobs` commands take `-e`, `--env` or `--env-file`: each needs
its own entries. In the manifest the longer command comes first, so that a call
is refused by its own entry.

## Sign-in sheet (2026-12-14)

The key keeps its keystore name, variable and page. It gains the sign-in sheet's own wording where the vendor provides it: the vendor's name for the key, the step title and where to look on the page (`create_label`, `create_note`), and the vendor's own permission names per level (`permissions`).
