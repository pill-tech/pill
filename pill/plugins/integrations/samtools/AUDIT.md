# Samtools — integration audit

Audit record for the built-in `dev.pill.samtools` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-14.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/samtools/samtools |
| License (SPDX) | `MIT` (Samtools' `LICENSE` is the MIT/Expat License. HTSlib, built with it, is MIT/Expat outside `cram/` and Modified 3-Clause BSD inside it, per `htslib-1.25/LICENSE`.) |
| Program | `samtools` (C, built on HTSlib) |
| Pinned version | `1.25` (upstream release `1.25`, 2026-10-27) |
| Why this version | Latest release (`releases/latest` is `1.25`), which is also Homebrew's `samtools` stable (`1.25`, with `htslib` `1.25`). `samtools --version` prints `samtools 1.25` / `Using htslib 1.25`. |

## Provenance and install

Strategy `brew_fallback`: Homebrew installs formula `samtools`, and at Connect Pill refuses a version older than `1.25` (`1.25` or later is taken, as Homebrew installs its formula's current release). On a machine without Homebrew, a `samtools` already on the `PATH` is taken as it is, its version not checked. There is no checksum pin of Pill's own; Homebrew checks its bottles and source against the formula's SHA-256. Upstream ships source only (`samtools-1.25.tar.bz2`), with no prebuilt binaries for `github_release`.

- **Homebrew** (`formulae.brew.sh/api/formula/samtools.json`, read in a clean cloud sandbox): stable `1.25`, not deprecated, depends on `htslib` (`1.25`, which depends on `libdeflate` and `xz`). Bottles exist for `arm64_golden_gate`, `arm64_tahoe`, `arm64_sequoia`, `arm64_linux` and `x86_64_linux`; Intel Macs build from source, as `setup_note` says.
- **Upstream source** (for the audit below): `samtools-1.25.tar.bz2` from the GitHub release, SHA-256 `8bbd2b3cb447953149a74ab0b00e3ec4e88a789a27b8373a31fa6b5b2dee02b1`, recomputed in a clean cloud sandbox and equal to GitHub's asset digest. It was built there (`./configure && make`, with libcurl, S3, GCS, libdeflate, lzma, bzip2 and curses) to read the program's own help.
- `os_support`: macos, linux (Homebrew on Linux). Homebrew has no Windows build.

## Runtime

- argv: `samtools <caller arguments>`, no shell, `execution_locality: any_node`. `mode: cli`, tier `open_source_cli`.
- `env_overrides`: none needed (see Telemetry).
- `blocked_subcommands`:
  - `tview`: the interactive text alignment viewer. It draws with curses and waits for keys by default (`-d C`), so a one-shot call has no terminal to draw on and never returns.
- Every other command of the pinned build (listed by `samtools` with no arguments in that sandbox build) is a one-shot file operation: indexing (`dict`, `faidx`, `fqidx`, `index`), editing (`calmd`, `fixmate`, `reheader`, `targetcut`, `addreplacerg`, `markdup`, `ampliconclip`), file operations (`collate`, `cat`, `consensus`, `merge`, `mpileup`, `sort`, `split`, `quickcheck`, `fastq`, `fasta`, `import`, `reference`, `reset`), statistics (`bedcov`, `coverage`, `depth`, `flagstat`, `idxstats`, `cram-size`, `phase`, `stats`, `ampliconstats`, `checksum`) and viewing (`flags`, `head`, `view`, `depad`, `samples`). None is a server, an updater or a listener.
- Writes the agent should confirm (in `safety_notes`): `index` writes a `.bai`/`.csi` beside its input, and `reheader --in-place` rewrites a file. `addreplacerg`, `sort`, `merge` and the rest write only where `-o` points.

## Telemetry, self-updates and listeners

- No telemetry and no self-update: Samtools and HTSlib contact the network only to read an input the caller gives as a URL (below).
- Environment HTSlib reads (`getenv` in the `1.25` source): `REF_PATH` and `REF_CACHE` (where CRAM references are looked up), `HTS_PATH` (where HTSlib looks for plugins; the HTSlib 1.25 built from source in the sandbox reports `plugins=no`. That is the sandbox build, not Homebrew's `htslib` bottle, which was not inspected and may be built with plugins. `HTS_PATH` never reaches the program either way), the retry and speed settings `HTS_RETRY_*` and `HTS_LOW_SPEED_*`, cloud credentials (`AWS_*`, `HTS_S3_*`, `GCS_OAUTH_TOKEN`, `GCS_REQUESTER_PAYS_PROJECT`, `HTS_AUTH_LOCATION`), `HTS_ALLOW_UNENCRYPTED_AUTHORIZATION_HEADER`, `CURL_CA_BUNDLE`, `HOME`, `TMPDIR` and `COLUMNS`. Pill passes only the profile's variables, the baseline, `env_overrides` and its short safe list (`PATH`, `HOME`, `USER`, `LANG`, `TZ`, `TMPDIR` and the TLS certificate variables). So no cloud credential, plugin path or unencrypted-auth switch reaches it, and the manifest sets none.
- `LISTEN_FDS` / `LISTEN_PID` appear only in `htslib-1.25/ref_cache/main.c` (HTSlib's separate `ref-cache` server, which is not part of the `samtools` program).
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent.
- Advisories: `audit-integrations.mjs --only samtools --fail-on-advisory` checks the repository's GitHub security advisories.

## Network, sign-in and profiles

- `permissions.network`: none (`[]`). Samtools makes no network call on its own. Through 1.21, HTSlib fetched missing CRAM references from the EBI's registry by default; 1.22 removed that fallback (`doc/samtools.1`: "Version 1.21 and earlier defaulted to using the EBI's CRAM reference server if no REF_PATH was specified. This default has been removed"; HTSlib `NEWS`). In `1.25`, `cram/cram_io.c` looks a reference up only in `REF_CACHE`, `REF_PATH` (neither reaches the program) or a local file named by the header's `@SQ UR:` tag, and it refuses a remote `UR:` (`"UR tags pointing to remote files are not supported"`). The EBI address survives only in `ref_cache/`, the separate `ref-cache` server. `safety_notes` says to pass the reference FASTA.
- Inputs given as `https://`, `ftp://`, `s3://` or `gs://` addresses are read over the network by HTSlib (libcurl). Those hosts are the caller's own and are not listed. `safety_notes` limits this to addresses the member gave; S3/GCS buckets that need credentials cannot be read, since no credential reaches the program.
- `auth.flow: none`.
- Profiles: `xdg_env`, `multi_profile: false`. Samtools keeps no state of its own.

## Coder paths from another machine (`runtime.block_coder_paths`)

htslib, which samtools reads every file through, opens more than plain paths: `preload:` (`preload:/etc/passwd` reads the whole file into memory first), `crypt4gh:` (`crypt4gh:/x` decrypts through a helper), `file:` and `data:` addresses, and URLs (`https://`, `ftp://`, `s3://`, `gs://`) through its libcurl plugin. A call from another machine or a sandbox is already refused any word naming a host path (`/x`, `../x`, `~/x`, `file:`), but `preload:/etc/passwd` starts with a letter and passed. The manifest now sets `"block_coder_paths": true`, so such a call is refused any single-colon scheme aimed at a host path, and any `scheme://` address (the manifest names no network host, so none of them could fetch anyway), on the hub before it is sent and on the node again.

Regions still pass: `chr1:100000-200000`, `X:100-200` (on macOS and Linux hosts; a drive-relative `X:` is refused only on a Windows host, where samtools is not offered), `chrUn_KI270302v1:1-100`, `{chr1}:1-100` and HLA contigs (`HLA-A*01:01:01:01`), as do `-@4`, `--reference=ref.fa` and htslib's `out.bam##idx##out.bam.bai`. A run on the member's own machine is not held to it. The manifest declares no `triggers`, which the switch never goes with.

## Validation

Run in isolated Linux sandboxes, never on a personal machine:
- `audit-integrations.mjs --offline --require-icons --only <slugs>`, `--offline` over all built-ins, `--self-test`, and `--only <slugs> --fail-on-advisory` (live latest-version, OSV and GitHub advisory lookups).
- `cargo test --locked -p pill-plugin --no-fail-fast`, and a scratch test, run only in the sandbox's throwaway copy: `from_json` plus `check(Some(package_dir), true)`, a JSON round trip, and the runner's `check_blocked_subcommands`. `tview` is refused, also in upper case; `view`, `flagstat` and `sort` run.

## Known gaps and follow-ups

- `brew_fallback` has no checksum pin of Pill's own, and Intel Macs compile from source. Upstream publishes no prebuilt binaries to pin instead.
- Bioconda ships prebuilt `samtools` for more platforms but is not an install strategy Pill has.

## Deferred: SeqKit & NCBI BLAST+

This audit covered SeqKit, Samtools and a check on NCBI BLAST+. Only Samtools ships.

### SeqKit (`shenwei356/seqkit` v2.14.0): deferred

**Update, 2026-12-15:** shipped in a follow-up, behind Pill's new `runtime.blocked_arg_prefixes` guard (`|`, `http://`, `https://`) and a block on `--infile-list`/`-X`. See [SeqKit's audit](../seqkit/AUDIT.md). The record below is the original deferral as it was.

SeqKit opens every input and pattern file through `github.com/shenwei356/xopen` `v0.4.0` (pinned in SeqKit's `go.mod`), and that library turns a file name into a network fetch or a program run:
- `xopen.go:346-357`, `XReader`: a name starting with `http://` or `https://` is fetched with `http.Get`. Any file argument becomes a network request to any host, so `permissions.network: []` would not hold.
- `xopen.go:376-398`, `Ropen`: a name starting with `|` is split on spaces and started with `exec.Command(cmdStrs[0], cmdStrs[1:]...)`. Any file argument, including a pattern or list file, runs a program on the node.

Sandbox proof (the pinned `seqkit_linux_amd64.tar.gz`, SHA-256 checked), in an empty folder with a two-line FASTA:

```
$ seqkit faidx x.fa -l '|touch PWNED'
[WARN] 0 patterns loaded from file
[INFO] create or read FASTA index ...
[INFO] create FASTA index for x.fa
exit=0
-rw-r--r-- 1 user user 0 Dec 14 08:34 PWNED
```

The `-l` (region list file) argument ran `touch PWNED`. `blocked_flags` cannot stop this, because the program is chosen by a value, not by a flag or subcommand. So a manifest that runs agents' arguments through `seqkit` would be arbitrary program execution on the node. The package was removed rather than shipped weakened. A follow-up tracked bringing it back, for example by having Pill refuse argument values that start with `|` or name a URL for this tool, or by an upstream switch that turns `xopen`'s pipe and URL forms off.

### NCBI BLAST+: deferred, no package

Evidence, gathered in clean cloud sandboxes:
- **Many programs, no wrapper.** The official `ncbi-blast-2.17.0+-x64-linux.tar.gz` (296 MB) holds 28 separate files in `bin/`: `blastn`, `blastp`, `blastx`, `tblastn`, `tblastx`, `psiblast`, `deltablast`, `rpsblast`, `rpstblastn`, `makeblastdb`, `blastdbcmd`, `blastdbcheck`, `blastdb_aliastool`, `blast_formatter`, `dustmasker`, `segmasker`, `windowmasker`, `makembindex`, `makeprofiledb`, `convert2blastmask`, the `_vdb` variants and `.pl`/`.py`/`.sh` helper scripts. There is no single wrapper program, and a manifest runs one `binary_name`/`runtime.command`.
- **Homebrew is not a good install.** `blast` `2.17.0` is not deprecated yet, but the formula carries `deprecation_date: 2027-03-31` (the API gives no reason), the same date as its TLS dependency `mbedtls@3`, which is reaching end of life. It also `conflicts_with "proj"` ("both install a `libproj.a` library").
- **Official binaries are off the allowed download hosts.** NCBI publishes builds only on `ftp.ncbi.nlm.nih.gov/blast/executables/blast+/`, which is not in `audit-integrations.mjs`'s `OFFICIAL_DOWNLOADS`. `ncbi/blast_plus_docs` has no GitHub releases, so `latestUpstream` has no tag to compare with.

## Read-only level

Read-only runs the subcommands that report (`runtime.tier_subcommands.read_only`): `flagstat`, `idxstats`, `stats`, `view`, `head`, `depth`, `coverage`, `bedcov`, `quickcheck`, `samples`, `flags`. Their aliases (`flagstats`, `idxstat`, `stat`, `flag`) and every subcommand that writes (`sort`, `index`, `merge`, `reheader`, `faidx`, …) need Standard. The output switches of those subcommands are `tier: "read_only"` entries, with every long prefix glibc's `getopt_long` takes, computed from the 1.25 option tables (an ambiguous prefix fails in samtools itself):

- `view`: `-o`, `--output` (exact: `--outp…` is ambiguous with `--output-fmt`), `-U`, `--output-u` … `--output-unselected`, `--uno` … `--unoutput`, `--sav` … `--save-counts`
- `stats`: `-S`, `--split` (exact: `--split-prefix`)
- `depth`, `samples`: `-o` (no long form)
- `coverage`: `-o`, `--output` (exact)

`--write-index` only writes beside an `-o` output. Residuals, the same class (htslib saving an index it built or fetched):
- Reading a remote input (`https://`, `s3://`) with a region saves its index into the working folder (htslib's `HTS_IDX_SAVE_REMOTE`).
- A reference FASTA with no `.fai` beside it gets one written, by any reference htslib opens for a CRAM input, not only the named switches: `view -T`/`--reference` (`sam_view.c`, `fai_path`), `stats -r` (`stats.c`, `fai_load`) and `samples -f` (`bam_samples.c`) make htslib build and save `<ref>.fai` (`faidx.c`). `depth`, `coverage` and `bedcov` keep the global `--reference` (`SAM_OPT_GLOBAL_OPTIONS`, `bam2depth.c:768`, `coverage.c:344`, `bedcov.c:143`), and a CRAM header's `@SQ UR:` naming a local path loads it with no flag at all: `cram_populate_ref` reads `UR:` and calls `refs_load_fai`, which builds a missing `.fai` (`cram/cram_io.c:2253-2259, 2814-2842`, htslib 1.25 as bundled with samtools 1.25). Checked on samtools 1.19.2 with htslib: `stats -r` and `view -T` each wrote one.

Checked against samtools 1.25 built from its release tarball: every prefix of `view --output`, `--output-unselected`, `--unoutput`, `--save-counts`, `stats --split` and `coverage --output` was run, and the spellings it accepts are exactly the blocked ones; `view -o`, `view --output-u`, `view --sav`, `depth -o`, `coverage --output`, `samples -o` and `stats -S` each wrote a file.

## Working folder (`runtime.run_folder`: `thread`)

A call on the thread's own machine starts in the thread's folder, so relative names in the examples work and what the tool writes is kept. It is not confined there, as before: it could always be given any full path. What is new is what it finds where it starts. Traced on 2026-12-26 (`strace -f -e trace=%file`, Linux x86_64, in a folder of its own): `samtools sort -o s.bam s.sam` opened `s.sam` and `s.bam`, and looked for its own `s.bam.tmp`, nothing else there.

## Input lists read from stdin or an inline list (2026-12-22)

Package `0.1.1`. Probed with samtools 1.19.2 (Ubuntu's) in a clean cloud sandbox; the pinned 1.25 reads these the same way (htslib's `hts_readlines` and `samples`' own list reader).

- **No standard input** (`runtime.deny_stdin`): a call that pipes any is refused on the hub and again on the node. samtools reads a call's stdin as more than alignments: `merge -b -` and `cat -b -` read input lists from it; `samples` with no file arguments reads a list of BAM paths from it (`samples -h -i` printed a host BAM's header and index state), and `samples -F -` read a list of FASTA paths and **wrote** a `.fai` index next to a host FASTA. SAM text on stdin (`view -b -`) goes with it, which also closes the `@SQ UR:` reference load noted above for a piped header.
- **`merge -b` and `cat -b`** are blocked on those subcommands for every caller and level: htslib also reads a value starting with `:` as an inline comma-separated list (`:a.bam,/x/b.bam`), from the call's words alone, where the path check for calls from other machines does not look. Name the inputs as arguments instead (`merge -o out.bam a.bam b.bam`). `view -b` (BAM output) and `depth -b` (a BED file of regions) are other options and stay.
- `mpileup -b`/`--bam-list`, `coverage -b`/`--bam-list` and `depth -f` also take a list, but read it with `fopen`: `-` is a file named `-` and `:a,b` a file of that name (both refused as missing in the same sandbox). From another machine the list must sit in the call's own empty folder, so these stay.
- Regression tests: `crates/plugin/tests/response_file_expansion.rs`; the stdin refusal in `pill-hub` (`a_cli_that_denies_stdin_takes_none_at_any_level`).
