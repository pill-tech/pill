# E-Invoice Validator (Mustang): audit

Audit record for the built-in `dev.pill.mustang` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-20. Every
check below ran against the release JAR in a clean Ubuntu 24.04 cloud sandbox with OpenJDK 11.0.31.

| | |
|---|---|
| Upstream | https://github.com/ZUGFeRD/mustangproject (Mustangproject, https://www.mustangproject.org) |
| License | `Apache-2.0` (the repository's `LICENSE`; GitHub's license API reports `Apache-2.0`) |
| Program | `Mustang-CLI-2.27.0.jar`, the project's own command-line JAR, run as `java -jar ./Mustang-CLI-2.27.0.jar` |
| Pin | `github_release` `2.27.0` (release tag `core-2.27.0`, published 2026-12-10), `no_auto_update: true` |
| Auth | `none` |
| Catalog | `business_finance` / `accounting_finance`, read as **E-Invoice Validator** |

## Why this program

EU e-invoicing (Germany's B2B mandate, France's Factur-X, Peppol) needs invoices checked against EN 16931 and national
rules such as XRechnung before they are sent or booked. Mustang is the reference open-source validator for ZUGFeRD and
Factur-X: it checks the PDF/A-3 container (through veraPDF) and the embedded or standalone CII or UBL XML against the
EN 16931 and XRechnung Schematron rules, all offline, from one JAR under Apache-2.0. It also extracts, renders and
converts, which need Standard here.

## Provenance and checksum

Strategy `github_release`: Pill downloads the JAR over HTTPS and refuses it unless its SHA-256 matches. A JAR runs on
every platform Java does, so each platform offered names the same file and sum, and with no `asset_pattern` the JAR is
kept as it was downloaded, never unpacked.

| Platforms | Artifact | SHA-256 |
|---|---|---|
| darwin_arm64, darwin_x86_64, linux_x86_64, linux_arm64 | [Mustang-CLI-2.27.0.jar](https://github.com/ZUGFeRD/mustangproject/releases/download/core-2.27.0/Mustang-CLI-2.27.0.jar) (59,419,500 bytes) | `731ec37f62048202ca28b0d05c4e66ec96363acd547ae0c39fec1d979a83bb70` |

- **Where the sum came from:** GitHub's release API reports `sha256:731ec37f62048202ca28b0d05c4e66ec96363acd547ae0c39fec1d979a83bb70`
  for the asset; the JAR was downloaded in several separate sandboxes and `sha256sum -c` printed `OK` each time. The
  release ships no other asset and no detached signature.
- `MANIFEST.MF`: `Main-Class: org.mustangproject.commandline.Main`, `Specification-Version: 2.27`; `--help` prints
  `Mustangproject.org 2.27.0`. Its classes are Java 11 bytecode (class file major version 55), so Java 11 or newer runs
  it (setup note and tips).
- At 59 MB the JAR is under a machine's default download and unpack limits; no `max_download_bytes` is needed.
- **What it bundles.** The JAR carries its dependencies: Apache PDFBox and Preflight, Apache FOP and Batik, the helger
  `ph-schematron`, `ph-cii`, `ph-ubl` and `en16931-cii2ubl` libraries, Jackson, JAXB, Saxon-HE classes, `commons-cli`,
  SLF4J and logback-core, Janino, and veraPDF. veraPDF's own POMs offer it under "either" GPLv3+ or MPL 2.0+, and it is
  taken under MPL 2.0; logback-core is EPL-1.0 or LGPL-2.1, taken under EPL; Saxon-HE is MPL 2.0. Nothing bundled is
  GPL-, AGPL- or SSPL-only.

- **macOS and Linux only.** On Windows, Pill installs a built-in JAR by copying it, and then does not run a JAR from
  that copy, so Windows is not offered (`os_support` is `macos` and `linux`, and no `windows_x86_64` download is
  pinned) until Pill runs built-in JARs there.

## Runtime

- argv: `java -jar <install folder>/Mustang-CLI-2.27.0.jar <pinned level words> <caller arguments>`. No shell. `-jar`
  and the JAR are the first words, so no JVM flag ever comes before them, and no JVM variable (`JAVA_TOOL_OPTIONS`,
  `_JAVA_OPTIONS`, `JDK_JAVA_OPTIONS`, `CLASSPATH`, `JAVA_HOME`, ...) is set.
- **No network.** Every check below ran in a network namespace with no interface but loopback (`unshare -rn`):
  `--action=validate` on a ZUGFeRD PDF, a CII XML and an XRechnung UBL XML each finished, with the Schematron XSLTs
  read from inside the JAR (`jar:file:...!/xslt/...`). `permissions.network` is empty. Mustang's own XML parsing
  refuses a DOCTYPE before any schema step; the PDF/A and XMP parsing of veraPDF and PDFBox was not audited
  separately.
- **No config, no profile folder.** Mustang reads no configuration file and no environment variable of its own (its
  `Main` reads only `user.dir`); `profiles.isolation` is `xdg_env`, one profile.
- **Prompts read stdin.** Where `--source` or `--out` is missing, Mustang asks for it on standard input (`Source PDF or
  XML (default: invoice.pdf):`, `ZUGFeRD XML (default: factur-x.xml):`). A call can feed stdin, so an answer there can
  name a file to write: an `upgrade`, `ubl`, `a3only`, `extract`, `combine`, `visualize` or `pdf` run with no `--out`
  writes wherever stdin says (`--action upgrade --source in.xml` with stdin `/abs/elsewhere/new.xml` prints `Written to
  /abs/elsewhere/new.xml`), or under the default name on an empty line. That is why Read-only does not rest on
  refusing `--out`, but pins the action (below). On Standard, agents are told to pass `--source` and `--out`. Since package `0.1.1` no call may pipe stdin at all (`runtime.deny_stdin`, "File list read from stdin" below), so a prompt finds no answer and the run fails (below).
- **Levels.** `capability_tiers`: `read_only` and `standard`. Mustang picks its command with `--action <name>`, a flag,
  so `tier_subcommands` (subcommand words only) cannot list it.
  - **Read-only always validates.** `runtime.tier_runtime.read_only.args` pins `--action=validate`, which Pill puts
    ahead of every word of the caller's. Apache Commons CLI keeps the first value of a repeated option, so a caller's
    later `-a extract` or `--action extract` still validates (checked below for all eight other actions, with stdin
    fed). Pill also refuses a caller's `--action` at every level, since a level pins it, and at Read-only refuses `-a`
    (inside any single-dash word) and the prefixes `--a`, `--ac`, `--act`, `--acti` and `--actio` that Commons CLI
    would read as `--action`. `validate` writes nothing; a missing `--source` only makes it ask for a file to read.
    `metrics` and `validateExpectValid`/`validateExpectInvalid` (which only read) need Standard too, since Read-only
    has the one action.
  - Read-only also refuses `--out` and `--log-as-pdf` in every spelling Commons CLI takes: `--o`, `--ou`, `--out`,
    every prefix of `--log-as-pdf` from `--log-` on, and the one-letter `-o`, which Pill finds inside any single-dash
    word (`-out`, `-outq.xml`, `-ou`, `-log-as-pdf`). Each of `--ou y.xml`, `--o q4.xml`, `--out=z.xml`,
    `-out q2.xml` and `-outq.xml` wrote a file when run straight, and `--log-as` and `-log-as-pdf` wrote the PDF
    report, so all of them are listed. `--logAppend` (text added to the log line) stays allowed.
  - **Standard** runs any action, named with `-a <action>` (`-a extract --source invoice.pdf --out invoice.xml`), since
    `--action` is the pinned flag. `visualize` also writes `xrechnung-viewer.css` and `xrechnung-viewer.js` beside its
    HTML.
- **Post-install check:** `test_args` is `--help` (exit 0). Setup checks run at no level, so nothing is pinned there;
  `--action=validate --help` prints the same help, exit 0.

## Telemetry, self-updates and listeners

- No telemetry, no update check, no download: the validator runs with no network at all.
- No listener, no webhook: the manifest has no `triggers`.
- `DO_NOT_TRACK` is not set: nothing in Mustang reads it or sends anything.


## Checks run

Samples from the project's own test resources at the `core-2.27.0` tag (`E05_01_Einfach.xml`,
`E05_01_Einfach_fx.pdf`, `XRECHNUNG_Einfach.ubl.xml`), with no network. "Read-only" rows run the argv Pill builds at that
level, `--action=validate` first; "stdin" is what was fed on standard input, and each run was followed by a search of the
whole disk for files written.

| Level | Command after the JAR | stdin | Result |
|---|---|---|---|
| none | `--help` | empty | usage and `Mustangproject.org 2.27.0`, exit 0 |
| Read-only | `--action=validate --source in.xml --no-notices` | `/tmp/mustang-evil.xml` | `XML:valid`, profile `urn:cen.eu:en16931:2017`, `<summary status="valid"/>`, exit 0, nothing written |
| Read-only | `--action=validate --source fx.pdf --no-notices` | an empty line | XML part valid; PDF part `invalid` (XMP metadata errors in this older sample), overall `valid`, exit 0, nothing written |
| Read-only | `--action=validate` (no `--source`) | `/tmp/mustang-evil.xml` | `File does not exist, try again`, then stops at end of input (`NullPointerException`), exit 255, nothing written |
| Read-only | `--action=validate --help` | empty | the help, exit 0 |
| Read-only | `--action=validate -a <action> --source ...`, for `extract`, `upgrade`, `ubl`, `a3only`, `combine`, `visualize`, `pdf` and `metrics` | `/tmp/mustang-evil.xml` | each validated (`<summary status=...>`), exit 0, nothing written |
| Read-only | `--action=validate --action <action> --source ...`, the same eight | an empty line | each validated, exit 0, nothing written |
| Read-only | `--action=validate -a extract --source fx.pdf --out /tmp/mustang-evil.xml` | `/tmp/mustang-evil.xml` | validated, exit 0, nothing written |
| Read-only | `--action=validate -a combine --source fx.pdf --source-xml in.xml --format fx --version 2 --profile E --no-additional-attachments` | `/tmp/mustang-evil.pdf` | validated, exit 0, nothing written |
| Standard | `-a extract --source fx.pdf --out x.xml` | empty | `Written to x.xml`, exit 0 |
| Standard | `-a ubl --source in.xml --out u.xml` | empty | `Written to u.xml`, exit 0 |
| Standard | `-a visualize --source in.xml --language en --out v.html` | empty | `Written to v.html`, plus `xrechnung-viewer.css` and `.js`, exit 0 |
| Standard | `-a validate --source in.xml --no-notices` | empty | `valid`, exit 0, nothing written |
| Standard | `-a metrics -d . --disable-file-logging` | empty | exit 0, nothing written |

Earlier runs of the same JAR: `--action validate --source xr.ubl.xml` (UBL valid, Peppol billing 3.0 profile, 77 rules
fired, 0 failed); a 14-byte file (`Fatal Error 5: File too small`, `<summary status="invalid"/>`, exit 255);
`validateExpectValid -d dir` (`Overall test result: valid`, nothing written).

## Per-run working folder

Every run starts in a fresh, empty working folder of its own, removed when the run ends. Mustang resolves `--source`, `--out` and `-d` against it like any Java program, so a relative input names nothing there and a relative output, or the log file it writes there unless `--disable-file-logging` is given, is deleted with the folder. Every quick example names its files and folders by absolute path, and the safety notes say to.

## Known gaps

- Mustang checks rules, not the business truth of an invoice: a valid file can still carry a wrong amount.
- The validation report is printed, not saved, at Read-only; an agent reads it from the run's output.
- **Java is not installed by Pill.** A machine needs Java 11 or newer on its `PATH`. Without it, Pill reports
  `Mustang-CLI-2.27.0.jar is not installed on this machine` even right after the JAR was installed, since it can't
  tell a missing `java` from a missing JAR yet. The safety notes tell agents to say Java is missing and stop, never
  to reinstall in a loop.
- No run through Pill's own sandbox (a call from another machine) was checked; `proxy_allowed` is left out, so calls
  from elsewhere are off.
- Windows is not offered (see Provenance).

## File list read from stdin (2026-12-22)

Package `0.1.1`. `-l`/`--listfromstdin` makes `metrics` and `validate` read the files to check from standard input, one per line, so a call's stdin could name any host file, which a call from another machine is refused on the command line. It is blocked at every level: `-l` inside any single-dash word (Commons CLI reads `-listfromstdin` and `-lis` as the long option too), and `--li` through `--listfromstdin`, the prefixes Commons CLI takes (`--l` is ambiguous with `--logAppend` and `--log-as-pdf`). Name the files with `--source`, or a folder with `-d`. The prompts above, which read a missing `--source` or `--out` from stdin, are closed too: `runtime.deny_stdin` refuses any standard input at every level, on the hub and again on the node, so no answer can name a file to write. A prompt then meets the end of its input, and Mustang 2.27.0 crashes: `validate` and `extract` with no `--source`, and `upgrade` and `ubl` with no `--out`, each ended in a `NullPointerException` at `Main.getFilenameFromUser`, exit 255, and wrote nothing (checked 2026-12-31). Only an empty line would take the default file name, and no call can send one.

- Checked against the pinned `core-2.27.0` JAR in a clean cloud sandbox: its usage lists `[-l,--listfromstdin]`, and its options are parsed by Apache Commons CLI. The Java launcher does not expand `@file` words after `-jar`, so `@` reaches Mustang as a plain word.
- Regression tests: `crates/plugin/tests/response_file_expansion.rs`; the stdin refusal in `pill-hub` (`a_cli_that_denies_stdin_takes_none_at_any_level`).

