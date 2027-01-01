# Beancount: audit

Audited 2026-12-18. The install and every query below ran in a clean cloud sandbox, against a generated set of books with EUR and USD accounts, with the network cut off for the queries.

| | |
|---|---|
| Upstream | https://github.com/beancount/beanquery (the `bean-query` program), on https://github.com/beancount/beancount |
| License | `GPL-2.0-only` (both). Pill installs and runs them unmodified, as separate programs. No GPL code is copied into, linked with or shipped inside Pill. |
| Program | `bean-query` (open_source_cli, runtime `cli`) |
| Pin | `uv` `beanquery` at exactly `0.2.0`, with `beancount==3.2.3` as a constraint, `no_auto_update: true`, wheels only (`--no-build`) |
| Auth | `none` |
| Category | `business_finance` / `accounting_finance` |
| Access | Read-only, the only level offered |

## Why bean-query

Beancount keeps double-entry books as plain-text files, which suits books kept in Git. Its own checker, `bean-check`, only validates. `bean-query` (from `beanquery`, which Beancount 3 moved its query language into) loads and validates the same books and also answers every report this integration is for:

- balance checks
- trial balance
- balance sheet
- profit and loss
- account registers
- conversions at the books' own exchange rates

Running one program keeps one pinned install. `beanquery` 0.2.0 asks only for `beancount>=2.3.4`, so the install pins `beancount==3.2.3` (the newest release) through a constraint.

## Provenance

PyPI's published digests, re-read and re-hashed in the sandbox. None of the files is yanked.

| File | Size | SHA-256 |
|---|---|---|
| `beanquery-0.2.0-py3-none-any.whl` | 108,224 | `980b7a328486d58cfd3e8fa98983fd501c33cf3a9be67f8b1e16c81e94018a3c` |
| `beanquery-0.2.0.tar.gz` | 99,399 | `2d72b50a39003435c7fed183666572b8ea878b9860499d0f196b38469384cd2c` |
| `beancount-3.2.3-cp312-cp312-manylinux2014_x86_64.manylinux_2_17_x86_64.manylinux_2_28_x86_64.whl` | 439,712 | `60a8febabd2e128c51ca1f8cdb4f86b02fd83fa20cfe9ecd74be5b1a32c3d40b` |
| `beancount-3.2.3-cp312-cp312-manylinux2014_aarch64.manylinux_2_17_aarch64.manylinux_2_28_aarch64.whl` | 437,750 | `89e66a583b8d6d5e5e23246eb0b0d2049fff9bcbaa40cc2569ac88e90bc8c95c` |
| `beancount-3.2.3-cp312-cp312-macosx_11_0_arm64.whl` | 431,680 | `6b6490ac316e8f32b7f35c6088536140265ef43c5fd7555d7cb346d2b47e2862` |
| `beancount-3.2.3.tar.gz` | 590,847 | `f52c4d237bcb092cbf02a29373d3e59d95349c2828a91491818ae437ee220f74` |

Beancount publishes binary wheels for CPython 3.10 to 3.14 on macOS (Intel and Apple silicon) and Linux (x86_64 and arm64), so `--no-build` never compiles it. The other dependencies are pure-Python or binary wheels too:

- `click` (BSD-3-Clause)
- `python-dateutil` (BSD-3-Clause)
- `regex` (Apache-2.0 AND CNRI-Python)
- `TatSu-LTS` (BSD-style)
- `tzdata` (Apache-2.0)

Only `beanquery` and `beancount` are pinned. These five are not, so each install resolves their newest compatible wheels, as the other `uv` installs here do. The sandbox install resolved `click` 8.5.1, `python-dateutil` 4.0.0, `regex` 2026.12.10, `TatSu-LTS` 5.16.0 and `tzdata` 2026.6.

Install command, exactly as Pill builds it:

```
uv tool install --no-cache --no-build --constraints <install>/constraints.txt beanquery==0.2.0
```

`constraints.txt` holds `beancount==3.2.3`. Only `bean-query` is linked into the install's `bin`. Beancount's own `bean-check`, `bean-doctor`, `bean-example`, `bean-format` and `treeify` stay inside the tool's environment and are never run.

## What it was checked against

A ledger laid out the way this integration describes:

- `main.beancount`: options, account openings, and `include "prices/*.beancount"` and `include "journals/*.beancount"`
- `journals/2026-01.beancount` to `journals/2026-03.beancount`
- `prices/2026.beancount`: USD to EUR rates

It holds share capital, rent, a USD invoice and its payment, USD hosting, a USD to EUR conversion at a price, an EUR invoice with VAT, and two balance assertions.

| Check | Query | Result |
|---|---|---|
| Balance check | `.errors` | `(no errors)` |
| Trial balance | `SELECT account, sum(position) ... GROUP BY account` | Each currency kept apart: `Assets:Bank:EUR` 9440.00 EUR, `Assets:Bank:USD` 2880.00 USD, `Income:Consulting` -5000.00 USD and -2521.01 EUR |
| Postings net to zero | `SELECT sum(weight)` | Zero in every currency |
| Balance sheet | `BALANCES AT cost FROM CLOSE ON 2026-03-31 WHERE account ~ '^(Assets\|Liabilities\|Equity)'` | Assets, liabilities and equity only |
| Profit and loss in EUR | `sum(convert(position, 'EUR', date))` over `Income` and `Expenses` | Consulting -7071.01 EUR (5000 USD at 0.91), hosting 109.20 EUR, rent 2400.00 EUR |
| Account register | `JOURNAL 'Assets:Bank:EUR'`, and a `SELECT ... balance` register for the USD account | Every line with its running balance, to 9440.00 EUR and 2880.00 USD |
| Exchange rates | `convert(sum(position), 'EUR', 2026-03-31)` | 15118.40 EUR of assets at the 0.93 rate |
| Broken books | `.errors` on a copy with one leg off by 0.01 and a wrong balance assertion | Both errors reported |
| A month alone | `.errors` on `journals/2026-01.beancount` | Fails: its accounts are opened in `main.beancount` |

The SHA-256 of every file in the books was the same before and after all of these runs, and no file was added.

## Writes

The program reports and never edits a book. Its only ways to write a file are refused:

- `-o FILE` / `--output FILE`: opens `FILE` for writing before the query runs. Blocked in every spelling (`runtime.blocked_flags`, which also finds `-o` inside a cluster such as `-qo`).
- `.output FILE`: the query shell's command does the same. Any word holding `.output` is refused, in any case (`runtime.blocked_arg_substrings`).

The sandbox run showed why: both truncate the named file.

Beancount keeps a load cache (`.main.beancount.picklecache`) beside the books when a load takes over a second, and reads it back on the next load. `BEANCOUNT_DISABLE_LOAD_CACHE=1` (`runtime.env_overrides`) turns it off, so no file is left beside the books. With the cache off, Beancount removes a stale cache file of its own if one is there, and touches nothing else.

## A book is code

Loading a book can run Python on the machine:

- A `plugin "module"` line imports and runs that module when the books load.
- Beancount's own bundled plugins run text from the book as Python too. `check_average_cost`, `check_commodity` and `commodity_attr` pass the plugin's configuration string to Python's `eval` (`beancount/plugins/check_average_cost.py:50`, `check_commodity.py:120`, `commodity_attr.py:44` in 3.2.3). So a `plugin` line naming one of Beancount's own plugins can still run any code.
- With `option "insert_pythonpath" "TRUE"`, a module sitting next to the books can load as a plugin.
- An `include` line pulls in another file, with all of the above.

That is Beancount's design, not something a wrapper can switch off. Query only books whose every line you trust, and review `plugin`, `option` and `include` lines in a change as you would code. The tip and the agent's safety notes say the same, and tell an agent never to point it at attachments, cloned repositories or downloaded files outside the member's books folder.

Calls run on the machine that keeps the books. Like every connected integration, it is reachable from the owner's other machines and sandboxes by default (each project still needs an access grant), and the owner can turn that off with the "Other machines and sandboxes" switch in Settings. A call from elsewhere runs in a scratch folder of its own on that machine and is refused any word naming a path outside it (a `csv:` or `beancount:` prefix included, see below), so it cannot point Beancount at the books folder or any other host file, and queries from elsewhere cannot read the member's books.

## Paths

A run's working folder is a fresh, empty folder made for that run and removed when it ends, not the books, so every example names `main.beancount` by its absolute path, and the safety notes say to.

Any word holding `/proc/` is refused (`runtime.blocked_arg_substrings`). On Linux, files under `/proc` are written by running programs, such as another process's environment. Read as a book, their lines would come back in the error messages. The rule matches the text anywhere in a word, in any case, so `//proc/`, `/./proc/`, `../../proc/` and `beancount:/proc/...` are all refused. Ordinary paths, such as a `dev` or `processes` folder, are untouched.

Any word holding `/fd/` is refused too. On Linux `/dev/fd` is a link to `/proc/self/fd`, so `/dev/fd/../status` is a file under `/proc` with no `/proc/` in its name. Checked on 2026-12-23 with the pinned release on Linux x86_64:

| File argument | Before this rule |
|---|---|
| `/dev/fd/../environ`, `beancount:/dev/fd/../environ` | Not reached: Beancount shortens the path to `/dev/environ` before opening it |
| `csv:/dev/fd/../status` with a `SELECT` | **Printed**: `bean-query` also reads a CSV file as a table, and opens that path as written |
| `csv:/dev/fd/../environ`, `csv:/dev//fd/../environ` | Opened. A one-line file has no rows, so nothing was printed; one with a line break in it would have rows |

A path through that link always holds `/fd/`, however the rest is spelled (`/dev//fd/`, `/dev/./fd/`), which is why the rule is not `/dev/fd/`. The cost is that books kept in a folder named exactly `fd` are refused.

A tab or line break inside a word hides nothing. `bean-query` drops them before it opens a file, so the words are also checked with them dropped: `/pr<TAB>oc/self/environ` is refused as `/proc/self/environ` is.

One thing these rules do not catch is a link made first (`ln -s /proc/self/environ x`, then `x`): no rule on the words can see where it leads.

## Prefixed paths from another machine (`runtime.block_coder_paths`)

`bean-query` takes a file with a prefix saying how to read it: `beancount:/books/main.beancount`, or `csv:/etc/passwd`, which reads any CSV-like file as a table (`CREATE TABLE ... USING 'csv:/x'` opens one too). A call from another machine or a sandbox was already refused a word starting with a host path, but `csv:/etc/passwd` starts with a letter and passed that check, leaving only the sandbox the run is held in. With `"block_coder_paths": true` such a call is refused any prefix aimed at a host path, any `:` or quote before one, and any `scheme://` address. Spaces and control characters before a path, at the start of a word or after a quote, hide nothing: `bean-query` drops them, so `USING ' /x.csv'` is refused as `USING '/x.csv'` is.

Reports still pass, account names and dates included. From elsewhere, a query whose quoted text starts with `/`, `\`, `~`, `../`, `..\` or `..:`, after any spaces, is refused as a path would be; a plain `'..'` passes after `~` or in a list (`IN ('..', 'x')`), and names no file; right after an `=` it is refused, as a folder's name would be. A pattern that starts with a regex escape, such as `'\d+'`, is refused too, since the rule reads its `\` as a Windows path (an accepted trade-off, as for hledger: the same query runs on the member's own machine, and from elsewhere `'[0-9]+'` says the same). A call on the member's own machine is not held to this. The manifest declares no `triggers`.

## Variables in a path from another machine (`runtime.block_bare_env_vars`)

Beancount expands `~` and `$NAME` in the file it is given (`beancount/loader.py:114`), so `$HOME-old/main.beancount` opens a file in a folder beside the home folder. On a Mac that is the member's own home. `$HOME/x` and `${HOME}` were already refused from another machine or a sandbox, but `$HOME-old/x` and `beancount:$HOME-old/x` passed the word check, leaving only the sandbox the run is held in. With `"block_bare_env_vars": true` such a call is refused any word that starts with a variable, or has one after a `:`, `=` or quote. A `$` that ends a pattern (`'^Assets:Bank$'`) still passes. An unset variable is left as written, never emptied, so none can turn `.$NAME.` into `..`. A call on the member's own machine is not held to this.

## Encrypted files

A file ending in `.gpg`, or one ending in `.asc` that holds a PGP message, is decrypted with `gpg --batch --decrypt` before it is read (`beancount/utils/encryption.py:71`). That applies both to the file named and to one a book includes. On Linux, a run's home folder is the integration's own, so `gpg` finds no keys and fails. On a Mac, the run keeps the member's home folder, so `gpg` uses the member's own keys and agent and can decrypt. The safety notes say to name an encrypted book only when the member asks for it.

## Start-up file

`bean-query` runs the commands in `~/.config/beanquery/init` before each query, if that file exists. On a Mac, the run keeps the member's home folder, so this is the member's own file. On Linux, the run's home folder is the integration's own, where no such file is made. Pill never writes it.

## Telemetry

None. Neither package has telemetry, analytics or crash reporting. The queries ran with the network cut off. Pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies as well.

## Updates

No self-update command exists. A new version is a re-pin of `version` and the constraint.

## Network

None.

## Credentials

None. It reads files on the machine it runs on.

## Platforms

macOS and Linux. Windows wheels exist, but Windows was not checked.
