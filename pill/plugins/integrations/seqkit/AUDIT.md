# SeqKit — integration audit

Audit record for the built-in `dev.pill.seqkit` manifest ([pill-plugin.json](pill-plugin.json)). First audited on 2026-12-14 and deferred: SeqKit turns a file name into a program run or a network fetch (below). Re-audited and shipped on 2026-12-15, with Pill's new `runtime.blocked_arg_prefixes` guard turned on.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/shenwei356/seqkit |
| License (SPDX) | `MIT` |
| Program | `seqkit` (Go) |
| Pinned version | `2.14.0` (upstream release `v2.14.0`, 2026-09-24) |
| Why this version | Latest release (`releases/latest` is still `v2.14.0` on 2026-12-15). `seqkit version` of the pinned build prints `seqkit v2.14.0`. |

## Provenance and checksums

Strategy `github_release`: Pill downloads the platform's file over HTTPS and refuses it unless its SHA-256 matches.

| Platform | Artifact | SHA-256 | Upstream MD5 |
|---|---|---|---|
| darwin_arm64 | [seqkit_darwin_arm64.tar.gz](https://github.com/shenwei356/seqkit/releases/download/v2.14.0/seqkit_darwin_arm64.tar.gz) | `7b3a6a7c9be07a06c5b308d1aad769c09762b36b387690eed8b91b00d01503b7` | `2b335eb27f69af97a252818a85145684` |
| darwin_x86_64 | [seqkit_darwin_amd64.tar.gz](https://github.com/shenwei356/seqkit/releases/download/v2.14.0/seqkit_darwin_amd64.tar.gz) | `1187a538c2afc99b1d7e559ac094669319f3fbc3edf266fb74902637c3d913c7` | `62fcf83d80207098bde76e73cd585bc9` |
| linux_x86_64 | [seqkit_linux_amd64.tar.gz](https://github.com/shenwei356/seqkit/releases/download/v2.14.0/seqkit_linux_amd64.tar.gz) | `3d664ffb48438d1fbd3f3cfc060c71d00368a26435f1c876944aea7fcdff86b5` | `a90e1933c2a3562a3177cf8ea319c498` |
| linux_arm64 | [seqkit_linux_arm64.tar.gz](https://github.com/shenwei356/seqkit/releases/download/v2.14.0/seqkit_linux_arm64.tar.gz) | `f0f68f3b595c9fa2ef7185a93a6f16a83d7411f9027318e8987031b8646d56bf` | `4accd9491601b0b25d42261f71eb567d` |
| windows_x86_64 | [seqkit_windows_amd64.exe.tar.gz](https://github.com/shenwei356/seqkit/releases/download/v2.14.0/seqkit_windows_amd64.exe.tar.gz) | `f4501cff43292059d8a49b93289a365cd433626cac6d5a704541f080ad56773f` | `36f3823bfb5f694d319da13d054ee8a0` |

- **Where each sum came from:** upstream publishes an MD5 per archive (`<asset>.md5.txt`); GitHub publishes each asset's `digest: sha256:…`.
- **Recomputed, not copied:** all five archives and their `.md5.txt` files were downloaded in a clean cloud sandbox. Each archive's MD5 matched its upstream `.md5.txt`, and its SHA-256 was recomputed with `sha256sum` and matched GitHub's asset digest. The SHA-256 is what Pill checks; the MD5 is only the upstream's own cross-check.
- **Program inside the archive** (listed with `tar tzvf` in the same sandbox): every archive is a gzip tar with one file at its root, `seqkit` on macOS and Linux and `seqkit.exe` on Windows (the Windows asset is itself a `.tar.gz`, which the installer reads).
- **`asset_pattern`:** left out. The program is `seqkit` on four platforms and `seqkit.exe` on Windows, and the installer's placeholders have no `.exe` suffix, so no single pattern names both; with no pattern pinned, the node takes the shallowest file named `seqkit` (`seqkit.exe` on Windows) in the unpacked archive, and refuses the release if two are equally shallow. Per-platform `asset_patterns` could pin each path instead. A scratch check unpacked each real archive with `installer::extract_verified_archive_asset`, naming `seqkit` (or `seqkit.exe` on Windows): all five resolve to a regular file, and a wrong sum is refused.

## Runtime

- argv: `seqkit <caller arguments>`, no shell, `execution_locality: any_node`, `os_support`: macos, linux, windows. `mode: cli`, tier `open_source_cli`.
- `env_overrides`: none needed. Its only network calls are the opt-in update check and `xopen`'s address form, both closed (below). `SEQKIT_THREADS` only sets a thread count.
- `blocked_subcommands`:
  - `genautocomplete`: writes a shell completion script into the home folder (`--file`, by default `~/.bash_completion.d/seqkit.sh`), and its help tells the user to edit `~/.bashrc` / `~/.zshrc`. A shell-setup write, outside the job.
  - `scat`: "real time recursive concatenation and streaming of fastx files". It watches folders and only quits with `-f/--find-only`, `-T/--time-limit` or `-p/--wait-pid`, so a one-shot call never returns. `seq`, `concat` and plain input lists cover joining files.
- `blocked_arg_prefixes`: `|`, `http://`, `https://` (see [File names that run or fetch](#file-names-that-run-or-fetch)).
- `blocked_flags`:
  - `--infile-list` and its shorthand `-X`, on every call: `cmd/root.go` declares `RootCmd.PersistentFlags().StringP("infile-list", "X", ...)`, "file of input files list (one file per line)". SeqKit reads the file names from that file's contents, where the prefix rule cannot see them (below). Inputs are passed as words instead. `-X` is a persistent root flag, so no subcommand can give it another meaning, and blocking it everywhere refuses nothing else; the one-letter rule also finds it inside a cluster (`-jX`); a lower-case `-x` is another flag and is not refused.
  - `version --check-update` and `version -u`: the pinned `cmd/version.go` calls `http.Get("https://github.com/shenwei356/seqkit/releases/latest")` only when this flag is given. Both spellings are blocked, under `version` only, because `-u` is another flag elsewhere (`seq -u` upper-cases sequences). SeqKit's flag parser (cobra/pflag) has no abbreviations of long flags, and the one-letter rule also catches `-u` inside a group of short flags.
  - `bam --exec-before`/`-E` and `bam --exec-after`/`-e`, under `bam` only (added after the security review): `cmd/bam.go:1369-1370` declares `StringP("exec-after", "e", …, "execute command after reporting")` and `StringP("exec-before", "E", …)`, and every use hands the value to `BashExec` (`cmd/util.go:303-313`, `exec.Command("bash", "-c", command)`): in count mode at each `--print-freq` report and at end of input (`bam.go:235-240`, `:252-259`, even with zero records), and in field mode before the first record and after reporting (`:979-980`, `:1025`, `:1087-1142`). So `seqkit bam -f Read -E '<cmd>' any.bam` ran any shell command on the node. The value is a plain string, so no prefix can see it. All four spellings are listed, because the one-letter rule is case-sensitive; it also catches `-QE`, `-Ecmd` and `-e=cmd`, and the subcommand match skips flags, so `-E cmd bam x.bam` is refused too. `bam` has no cobra aliases and SeqKit does not enable prefix matching, so the `["bam"]` scope cannot be dodged; `BAM` matches as well (any case). Elsewhere `-e`/`-E` are other flags and still run.
- Every other command (`seq`, `stats`, `grep`, `locate`, `fx2tab`, `subseq`, `sort`, `rmdup`, `split`, `split2`, `sample`, `watch`, …) and `bam` without its exec flags only read and write local files. `bam -T` (toolbox, a YAML file or string) reads and writes its `Ref`/`Tsv`/`Yaml` paths with plain `os.Open`/`os.Create` (via `github.com/shenwei356/bio` `v0.15.2` `seqio/fai`, `fai.go:30,118,124`, `faidx.go:53`), never `xopen`, so those names never run or fetch; `bam`'s index read (`xopen.Ropen(<input> + ".bai")`, `bam.go:326,358`) starts with the input's own first byte, which the prefix rule already holds.
- **Destructive `--force`.** `split` (`split.go:173-183`), `split2` (`split2.go:253-263`), `pair` (`pair.go:106-116`) and `rename` (`rename.go:108-118`) take `-O/--out-dir <dir>` and, with `--force`, run `os.RemoveAll(<dir>)` on an existing non-empty folder before recreating it. Only `.` and `./` are spared (and, except in `pair`, the working folder itself). So `seqkit split2 -s 1 -O ~/project --force r.fq` deletes `~/project`. Not blocked, since `--force` is how a rerun replaces its own output; named in `agent_hints.safety_notes`, which tells agents to give `-O` a new, empty folder and never to pass `--force` with a folder holding anything else. A proxied call cannot reach a folder outside its run folder (`escapes`), and the OS sandbox holds it there too. Other `os.Remove`/`os.RemoveAll` calls (`split`, `faidx`, `shuffle`, `sort`, `subseq`) only delete SeqKit's own temporary files and stale `.seqkit.fai` indexes beside the input.

## File names that run or fetch

SeqKit opens every input, pattern, region, key-value and BED/GTF file through `github.com/shenwei356/xopen` `v0.4.0` (pinned in SeqKit's `go.mod`, line 33). Read in a clean cloud sandbox from the module proxy's `v0.4.0.zip` (SHA-256 `3a5fb90706c316a95a723ae87bd280073d9e98de8c189a9bcdf255fe718536aa`) and the `v2.14.0` source tarball (SHA-256 `7df95904ce438c1a1a7b1fc06f20479a169e69209ac59abae8e80c60a1e65d60`):

- `xopen.go:376-404`, `Ropen`: a name whose first byte is `|` is split on spaces and started with `exec.Command(...)`. No trimming: the `|` must be the very first byte.
- `xopen.go:346-357`, `XReader` (every other name `Ropen` opens): a name starting with `http://` or `https://` (case-sensitive `strings.HasPrefix`) is fetched with `http.Get`.
- `xopen.go:419-428`, `Wopen`/`WopenFile`: plain `os.OpenFile`, no pipe or address form. `-o '|x'` writes a file of that name.

What reaches `Ropen`, on the pinned build in an empty folder with a two-line FASTA (`seqkit_linux_amd64.tar.gz`, SHA-256 checked):

| Call | Result |
|---|---|
| `seqkit faidx x.fa -l '\|touch P1'` | ran `touch` (`P1` created) |
| `seqkit faidx x.fa '-l\|touch P2'` (attached short value) | ran (`P2` created) |
| `seqkit faidx x.fa '--region-file=\|touch P3'` | ran (`P3` created) |
| `seqkit grep -f '\|touch P5' x.fa` | ran (`P5` created) |
| `seqkit seq '\|touch P4'` (positional input) | refused by SeqKit's own `stat` of each input first; runs only if a file with that exact name exists (two calls) |
| `seqkit seq --infile-list list.txt` holding `\|touch P7` | same: each listed name is `stat`ed first, then opened through `Ropen` |
| `seqkit grep -p a x.fa -o '\|touch P6'` | nothing ran (`Wopen` has no pipe form) |
| `seqkit seq http://127.0.0.1:9/x.fa` (positional) | `stat` fails first; a flag's file (`-f`, `-l`, `--bed`) is fetched with no `stat` |

So any flag that takes a file (`faidx -l/--region-file`, `grep -f/--pattern-file`, `replace -k/--kv-file`, `subseq --bed/--gtf`, `mutate`, `tab2fx`, `sana`, `merge-slides`, `bam` and the rest), and any positional input once a file of that name exists, can start a program on the machine or fetch any address. `blocked_flags` cannot stop that: the program is chosen by a value, not by a flag or subcommand.

**The guard.** `runtime.blocked_arg_prefixes: ["|", "http://", "https://"]` makes Pill refuse, before anything starts, any caller word that starts with one of them, any ASCII case, or holds one as a value: after `=` (`--region-file=|cmd`, `-l=|cmd`), after `@`, or attached to a short flag or cluster (`-l|cmd`, `-jl|cmd`), with leading whitespace dropped and `--` hiding nothing. The same matcher (`pill_proto::integrations_exec::blocked_arg_prefix`) runs in the plugin runner (both passes), when the hub plans a run (`plan_run`), and again on the hosting node on the exact words it runs. The refusal names the prefix, never the word. Only the host's own setup steps are exempt, as with every blocked list, and SeqKit declares none.

**What the prefix rule cannot see**, and how it is closed:
- Values a program splits itself: pflag's comma-separated slice flags (`--x=a.fa,|cmd`) and the YAML of `bam -T`. Neither reaches `xopen`: no `StringSliceP` flag in SeqKit takes file names, and `bam -T`'s paths use plain `os.Open`/`os.Create` (above).
- A command given as a flag's plain value: `bam -E`/`-e`, blocked above (the only `exec.Command` in SeqKit's own code; see [Telemetry](#telemetry-self-updates-and-listeners)).
- File names read out of a file: `--infile-list`/`-X`, blocked above. `getFileListFromFile` (`cmd/util.go`) opens the list itself with `os.Open`, `stat`s each line and hands every line to `Ropen`, so a list holding `|cmd` (made by any other means) would run it. A pattern (`-f`), region (`-l`) or key-value (`-k`) file is read with `breader` for its contents, which are patterns, regions and pairs, never opened as files.
- A file literally named `|…` already on disk: every word naming it bare starts with `|` (refused). A path to it (`./|…`, `d/|…`, `d/../|…`) reaches `Ropen` unchanged, since SeqKit cleans no input name (`filepath.Clean` appears only on output folders and in `merge-slides`' output check), and its first byte is not `|`, so it is read as a plain file. Checked live in a clean cloud sandbox: `seqkit seq './|touch Q1'`, `seq 'd/../|touch Q1'`, `seq 'd/|touch Q3'`, `grep -f './|touch Q5'`, `faidx -l './|touch Q5'` and an `--infile-list` holding `./|touch Q1` all read the files and ran nothing.

## Telemetry, self-updates and listeners

- No telemetry. The `v2.14.0` source imports `net/http` only in `cmd/version.go` (re-checked in the sandbox), for the opt-in update check above, which is blocked; `xopen`'s own `http.Get` is closed by the prefix guard. No self-update command and no listener.
- **Program runs (`os/exec`), scanned separately** (in a clean cloud sandbox, the `v2.14.0` tarball, SHA-256 `7df95904…5d60` as above, and `go list -deps` of `./seqkit` for `GOOS` linux, darwin and windows). The first audit and the first scan looked for `net/http` only and missed this. Every non-standard package in the binary that imports `os/exec`, and each `exec.Command`:
  - `seqkit/cmd/util.go:304` `BashExec`: `bash -c <value>`. Its only callers are `bam`'s `--exec-before`/`--exec-after` (`bam.go:235,240,254,259,980,1025,1087,1107,1123,1142`), blocked above.
  - `github.com/shenwei356/xopen` `v0.4.0` `xopen.go:390,392`: `Ropen`'s `|` form, held by the prefix guard.
  - `github.com/mitchellh/go-homedir` `v1.1.0` `homedir.go:105,114,134`: fixed commands (`dscl … NFSHomeDirectory`, `getent passwd <uid>`, `sh -c "cd && pwd"`) that only run when `HOME` is unset to find the home folder. No caller value reaches them, and a run normally has `HOME` set (passed through, or the profile's own).
  - `seqkit/cmd/regression_test.go` imports it too, in a test file that is not built into the program.
  - Non-standard packages importing `net`: `xopen` (above), `spf13/pflag` (IP and mask flag types, parsing only) and `google/uuid` (reads interface hardware addresses for node IDs, no connection).
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent.
- Advisories: `audit-integrations.mjs --only seqkit --fail-on-advisory` asks the repository's GitHub security advisories.

## Network, sign-in and profiles

- `permissions.network`: none (`[]`). With `version --check-update` blocked and `http(s)://` names refused, SeqKit makes no network calls.
- `auth.flow: none`. Checked in a clean cloud sandbox: `seqkit stats` and `seqkit fx2tab -n -g` on a small FASTA gave the expected counts and GC content.
- Profiles: `xdg_env`, `multi_profile: false`. SeqKit keeps no state; it reads and writes only the files it is given (`split`, `split2` and `faidx` write beside their input or into `-O`; `-O <dir> --force` first empties `<dir>`, see [Runtime](#runtime)).

## Validation

Run in sandboxes, never on a personal machine:
- `audit-integrations.mjs --offline --require-icons --only seqkit`, `--offline` over all built-ins, and `--only seqkit --fail-on-advisory`.
- `cargo test --locked` for `pill-proto`, `pill-plugin` (`tests/blocked_arg_prefixes.rs`: the validator's rules, the runner refusing every spelling before anything starts while `a|b` and `regions.txt` run, setup steps exempt, a prefix in the manifest's own `runtime.args` still running, and SeqKit as shipped: every file-taking flag found in the security review with `|cmd`, `http://` and `https://`, bare and `=`, `-l|cmd`, `--infile-list`/`-X` in every spelling, `bam -E`/`--exec-before`/`-e`/`--exec-after` in every spelling (`-QE`, `-Ecmd`, `-E cmd bam`), its own examples passing; `tests/builtin_blocked_flags.rs`; `tests/schema_validation.rs`), and the hub and node tests that plan and refuse such calls.

## Known gaps and follow-ups

- Per-platform `asset_patterns` (`seqkit` / `seqkit.exe`) could pin the program's path in each archive; until then the node finds it by name (see `asset_pattern` above).
- If SeqKit moves to an `xopen` with other name forms (`ftp://`, `s3://`, a trimmed `|`), the re-audit for that version must add them to `blocked_arg_prefixes`.
