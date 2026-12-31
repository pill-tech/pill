//! `pill-release`: the maintainer's side of a release.
//!
//! ```text
//! pill-release sums --dist <dir>                     writes <dir>/SHA256SUMS
//! pill-release sign <vX.Y.Z> --dist <dir> --seq <n>  checks CI's SHA256SUMS and SLSA attestations, writes
//!     [--key <yubikey handle> | --test-key <name>]   manifest.json and signs it on the YubiKey (touch + PIN)
//!     [--channel stable|redpill] [--expires-days 30] [--commit <sha>]
//!     [--notes <text> | --notes-file <f> | --whats-new <changelog.json>]
//!     [--base-url https://releases.pill.dev] [--repo pill-tech/pill] [--protocol 1..1]
//!     [--min-node-version <v>] [--min-native-version <v>] [--repo-root <dir>] [--schema-version <n>] [--now <unix>] [--no-attestation] [--github-release]
//!     [--interrupts-threads | --no-interrupts-threads] [--node-version <v>] [--node-manifest <f> [--node-seq <n>]]
//!     [--deny-self-hosted-runners] [--progress]
//! pill-release sign <vX.Y.Z> --dist <dir> --seq <n> --commit <sha> --unsigned …
//!     the same checks and the same manifest.json, left for `pill-release-sign` to have signed in a browser
//! pill-release verify --manifest <f> --sig <f> [--sig <f>] [--root <f>] [--state <f>] [--channel stable|redpill]
//!     [--current <v>] [--allow-downgrade] [--artifact <file>] [--now <unix>] [--accept]
//!     [--slsa [--repo pill-tech/pill] [--signer-workflow <repo>/.github/workflows/release.yml]
//!      [--source-digest <sha>] [--deny-self-hosted-runners] [--bundle <slsa-provenance.sigstore.json>]]
//!     [--slsa-bundle <slsa-provenance.sigstore.json> [--sigstore-root <f>]]   the updaters' own check: no gh, no network
//!     --accept keeps in --state that the manifest was taken: with --root, only where that is the very one --state holds
//! pill-release publish <vX.Y.Z> --dist <dir> [--repo pill-tech/pill] [--bucket releases-pill-dev]
//!     (--whats-new <changelog.json> [--whats-new-sig <f>] | --no-whats-new) [--github-release] [--dry-run]
//!     [--deny-self-hosted-runners] [--progress] [--node-slsa-bundle <slsa-provenance.sigstore.json>]
//! pill-release installers <install.sh> <install.ps1> [--root <f>] [--channel stable]
//!     checks the installers as `publish` does before it puts them where pill.dev serves them from
//! pill-release whats-new validate <changelog.json>
//! pill-release whats-new render <changelog.json> --version <vX.Y.Z>   the release's notes, in Markdown
//! pill-release whats-new sign <changelog.json> [--channel stable] (--key <f> | --test-key <name>) [--root <f>]
//! pill-release github-notes <vX.Y.Z> --dist <dir> [--repo pill-tech/pill] [--whats-new <changelog.json>]
//!     a GitHub Release's body: Download & Install (the files in <dir>/SHA256SUMS), then the What's New
//! pill-release root test | root new --key <a.pub> --device <a> --key <b.pub> --device <b> [--threshold 1] [--require-uv]
//!     --device names the YubiKey that holds the key before it: the same name for every key of one YubiKey
//! pill-release root sign <root.json> (--key <handle> | --test-key <name>)
//! pill-release root no-test-keys [--root <f>] [--channel stable]   fails when the root names a published test key
//! pill-release sigstore-root show                  the Sigstore root this build pins
//! pill-release root as-committed <keys dir>        fails unless the roots this build pins are that folder's
//! pill-release sigstore-root sign <f> (--key <handle> | --test-key <name>) [--root <f>]   shows what a newer one
//!     changes, then signs it: once on each YubiKey, each added to <f>.sig
//! pill-release sigstore-root verify <f> [--root <f>]   that <f>.sig is by the stable release keys, and this build reads it
//! pill-release sigstore-root adopt <f>... --state <release-trust.json> [--root <f>]   takes signed ones into an install's
//!     trust file, in the order given, each as an update would: for one too far behind to take the newest at once.
//!     --root is the release root that file holds, to keep it where this build pins a later one: never another
//! pill-release allowed-signers [--root <f>] [--channel stable]   what install.sh bakes in
//! pill-release webauthn-keys [--root <f>] [--channel stable]     and of the WebAuthn keys (nothing when there are none)
//! ```
//!
//! Each channel is signed for, and checked against, its own root
//! (`pill_release::keys::pinned_root_for`): `stable` on the YubiKeys,
//! `redpill` (internal dogfood builds) with its software key. A version is
//! of its channel: `MAJOR.MINOR.PATCH-redpill.N` on `redpill`, never
//! `redpill` on `stable`, so the two never share a release's files. A
//! `redpill` release is published to R2 alone: no GitHub Release, and no
//! GitHub mirror in its manifest, unless `--github-release` is given to both
//! `sign` and `publish` (then a pre-release, never GitHub's Latest). Its
//! builds come from boat.dev, not `release.yml`, so `--no-attestation` is
//! taken for `redpill`; a `stable` release is always attested.
//!
//! SLSA provenance is checked by `gh attestation verify`, as this
//! repository's `release.yml`'s: by `sign` before it signs (with `--commit`,
//! as that commit's, and `SHA256SUMS`'s too), by `publish` again for every
//! artifact of a `stable` release, and for `SHA256SUMS` where it is in
//! `--dist`, before anything is made public, and by
//! `verify --slsa --artifact <f>` for a file already downloaded. The commit
//! is the one the signed manifest names, unless `--source-digest` says
//! another; with neither a full one, `verify --slsa` and a stable `publish`
//! refuse. `--deny-self-hosted-runners` also refuses provenance made on a
//! self-hosted runner. `release.yml` attaches the attestation itself to the
//! release, `slsa-provenance.sigstore.json`: made after `SHA256SUMS`, so not
//! listed there. Where it is in `--dist` it is checked as well, and `publish`
//! uploads it to `v<version>/`, as it does `SHA256SUMS`; `verify --slsa
//! --bundle <f>` reads it in place of GitHub's API.
//!
//! `verify --slsa-bundle <f>` is the check a `stable` hub, node and desktop app
//! make before they take an update (`pill_release::slsa`): this program's own,
//! with no `gh` and no network. `publish` makes it too, of every artifact, and
//! refuses a `stable` release those installs would refuse. What a bundle is
//! checked against, the Sigstore root, changes when Sigstore's keys do
//! (pill/docs/sigstore-root.md): a newer one is signed with `sigstore-root sign`
//! on two different YubiKeys, and put in `--dist` with its `.sig`, and `publish` puts both beside the
//! bundle, where an install however old finds them.
//!
//! A `stable` release carries its commit's `install.sh` and `install.ps1`,
//! which `release.yml` puts in `--dist` beside its artifacts: in `SHA256SUMS`
//! and the provenance, and by SHA-256 in the manifest's `installers`, which
//! `pill.dev` checks what it serves against. `sign` and `publish` hold each to
//! its sum and provenance, and to what `pill.dev` serves it by (its size, its
//! first and last lines, the root's own keys baked in: `check_installer`).
//! `publish` also refuses, before anything is made public, a folder whose
//! installers are not exactly the ones signed for; a manifest from before
//! `installers` signs for none, and is published as it was. It uploads them
//! to `v<version>/`, and once the channel names the release to
//! `channels/stable/`, where `pill.dev/install.sh` and
//! `pill.dev/install.ps1` are read from. A folder holds both or neither:
//! one alone is refused, and one with neither is published without them, as
//! before. A `redpill` release never publishes them: they install `stable`.
//!
//! Every release ships its What's New: `sign --whats-new` puts the release's
//! notes in the manifest and signs the feed (`<changelog.json>.sig`, under
//! `pill-whats-new`, by the channel's key); `publish` needs `--whats-new`
//! with an entry for the version and that signature, checks it as a hub
//! will, uploads both beside the channel file, and gives a GitHub Release
//! the notes as its body, below a Download & Install block linking the
//! release's own installers (`pill_release::github_notes`; the feed itself
//! stays What's New alone). `--no-whats-new` is the explicit way round it.
//! A feed past what a hub fetches (`WHATS_NEW_MOST`, 8 MiB) is refused by
//! every command that reads one, and one past half of it is warned on
//! stderr: time to drop its oldest releases.
//!
//! A release's web UI is offered to apps installed long before it: `sign`
//! names the oldest it runs in, `min_native_version`, as
//! `pill/mobile/ota-compat.json` says it, and refuses a lower
//! `--min-native-version`, as `pill-release-sign` does. The file is read in
//! the repository `sign` is run in, or `--repo-root <dir>`: as the release's
//! `--commit` has it, whatever is checked out, else as it is checked out. A
//! commit the repository does not have, or a `git` that fails, stops the
//! release: fetch the commit first. Outside a repository, and for a commit
//! from before that file, the version is `--min-native-version`'s, or none;
//! so it is with `--unsigned`, whose caller has asked GitHub, unless
//! `--repo-root` is given.
//!
//! A hub-only release (`--no-interrupts-threads`) naming an older node
//! build (`--node-version`) carries that build's manifest, re-signed: `sign`
//! needs `--node-manifest <f>` (the build's signed manifest, `<f>.sig`
//! beside it), checks it is that build's, of the channel and by its root,
//! and writes `node-manifest.json` (and its `.sig`) into `--dist`: the same
//! manifest, expiring no sooner than the new one, under a seq of its own
//! (`--node-seq`, else `--seq` less one) above the copy's and below the
//! release's. `publish` refuses such a
//! release without it, and uploads it as `v<version>/node-manifest.json`,
//! where a hub looks first for the build a release names. A build named
//! never expires before the release naming it, so machines behind can
//! always catch up (pill/docs/distribution.md, "Hub-only releases"). Its
//! provenance is its own release's: a `stable` `publish` fetches that
//! (`curl`), from where a node will, and refuses a build whose files it does
//! not attest. `--node-slsa-bundle` is a copy to check first, with no network:
//! never in place of what is published, for a node has only that.
//!
//! `sign` and `publish` say how far they are with `--progress`, for
//! `pill-release-sign` to show: a line on stderr before and after each file
//! checked and each step published, and as `aws` uploads one, each
//! `PILL_PROGRESS ` and a JSON object (`phase`, `done`, `total`, `item`, and
//! of an upload `bytes` and `total_bytes`). It changes nothing they check or
//! do, nor the order; a dry run has none to say.
//!
//! No private key is read by this program. `--key` names an SSH key file,
//! usually a YubiKey's key handle (`ssh-keygen -K`): `ssh-keygen -Y sign`
//! does the signing, on the YubiKey, and asks for the touch and the PIN.
//! That `ssh-keygen` is `PILL_SSH_KEYGEN`, else on macOS Homebrew's
//! (`/opt/homebrew/bin`, then `/usr/local/bin`: Apple's has no FIDO2), else
//! the one in the absolute folders on `PATH` ([`pill_release::keygen`]).
//! `--test-key` signs with one of the published test keys, for the tests
//! and the e2e alone; `publish` refuses anything signed under a test root.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use pill_release::github_notes::render_github_release_notes;
use pill_release::keygen;
use pill_release::keys::{self, test};
use pill_release::manifest::{is_native_version, native_floor, web_ui_name, Artifact, Manifest, ProtocolRange, INSTALL_PS1, INSTALL_SH, MANIFEST_SCHEMA, OTA_COMPAT, WEB_UI_KIND};
use pill_release::programs;
use pill_release::root::{Root, RootKey, ROOT_NAMESPACE, ROOT_SCHEMA};
use pill_release::slsa::{self, SigstoreRoot, BUNDLE as SLSA_BUNDLE, ROOT_UPDATE, SIGSTORE_ROOT_NAMESPACE};
use pill_release::sshsig::{sign_ed25519, PublicKey};
use pill_release::trust::{self, sha256_file, Check, TrustState};
use pill_release::{check_feed_size, split_signatures, Error, Version, WhatsNewFeed, MANIFEST_NAMESPACE, WHATS_NEW_MOST, WHATS_NEW_NAMESPACE};
use serde_json::json;
use sha2::{Digest, Sha256};

/// The GitHub repository releases are built, attested and published in.
const DEFAULT_REPO: &str = "pill-tech/pill";

const VALUED: &[&str] = &[
    "dist", "seq", "key", "test-key", "channel", "expires-days", "commit", "notes-file", "base-url", "repo", "protocol",
    "min-node-version", "min-native-version", "schema-version", "now", "manifest", "sig", "root", "state", "current", "artifact", "bucket", "threshold",
    "notes", "whats-new", "whats-new-sig", "version", "node-version", "node-manifest", "node-seq",
    "signer-workflow", "source-digest", "bundle", "repo-root", "slsa-bundle", "sigstore-root", "node-slsa-bundle", "device",
];

/// The options that take no value. Any other is refused: a check asked for
/// by a name mistyped is never one passed over.
const SWITCHES: &[&str] = &[
    "accept", "allow-downgrade", "deny-self-hosted-runners", "dry-run", "github-release", "interrupts-threads", "no-attestation",
    "no-interrupts-threads", "no-whats-new", "progress", "require-uv", "slsa", "unsigned",
];

/// The re-signed manifest of the older node build a hub-only release names,
/// in the release's folder: `v<version>/node-manifest.json` once published.
const NODE_MANIFEST: &str = "node-manifest.json";

/// How many bytes `pill.dev` takes an installer to be.
const INSTALLER_BYTES: std::ops::RangeInclusive<usize> = 1024..=524_288;

struct Args {
    words: Vec<String>,
    options: HashMap<String, Vec<String>>,
    switches: Vec<String>,
}

impl Args {
    fn parse(given: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut args = Args { words: Vec::new(), options: HashMap::new(), switches: Vec::new() };
        let mut given = given.peekable();
        while let Some(word) = given.next() {
            match word.strip_prefix("--") {
                Some(name) if VALUED.contains(&name) => {
                    let value = given.next().ok_or(format!("--{name} needs a value"))?;
                    args.options.entry(name.to_owned()).or_default().push(value);
                }
                Some(name) if SWITCHES.contains(&name) => args.switches.push(name.to_owned()),
                Some(name) if !name.is_empty() => return Err(format!("--{name} is no option of pill-release")),
                _ => args.words.push(word),
            }
        }
        Ok(args)
    }

    fn one(&self, name: &str) -> Option<&str> {
        self.options.get(name).and_then(|v| v.last()).map(String::as_str)
    }

    fn all(&self, name: &str) -> Vec<String> {
        self.options.get(name).cloned().unwrap_or_default()
    }

    fn need(&self, name: &str) -> Result<&str, String> {
        self.one(name).ok_or(format!("--{name} is needed"))
    }

    fn on(&self, name: &str) -> bool {
        self.switches.iter().any(|s| s == name)
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|err| format!("{}: {err}", path.display()))
}

/// `--root`, else `channel`'s pinned root. A channel with no root of its
/// own is refused, `--root` or not.
fn root_of(args: &Args, channel: &str) -> Result<Root, String> {
    let pinned = keys::pinned_root_for(channel).map_err(fail)?;
    match args.one("root") {
        Some(path) => Root::parse(&read(Path::new(path))?).map_err(|e| e.to_string()),
        None => Ok(pinned),
    }
}

/// The trust state in the file at `path`, just as it is there: not yet made to
/// agree with the roots this build pins. None where there is no file.
fn saved_state(path: &Path) -> Result<Option<TrustState>, String> {
    let bytes = match std::fs::read(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        read => read.map_err(|err| format!("{}: {err}", path.display()))?,
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|err| format!("{}: {err}", path.display()))
}

/// Refuses `--root` in a command that writes the trust state at `path`, unless
/// it is the very root `saved` there holds for `channel`. Nobody signed it, and
/// what is written is what an install checks its next manifest against. `given`
/// is what the caller read there and goes on to use: read again, a pipe is empty
/// and a file may hold another.
fn only_the_root_held(args: &Args, given: &Root, channel: &str, path: &Path, saved: Option<&TrustState>) -> Result<(), String> {
    if args.one("root").is_none() {
        return Ok(());
    }
    let held = saved.map(|saved| saved.root_for(channel)).transpose().map_err(fail)?;
    let holds = match held {
        Some(held) if held == *given => return Ok(()),
        Some(held) if held.root_version == given.root_version => format!("holds another release root {}, whose keys, threshold or revoked keys differ", held.root_version),
        Some(held) => format!("holds another, release root {}", held.root_version),
        None => "holds none yet".to_owned(),
    };
    Err(format!("--root is no way to change the release root an install trusts, and {} {holds}: leave --root out, or install a newer release over this one\n{0} is as it was", path.display()))
}

/// A What's New feed from a file, checked whole and for its size
/// ([`check_feed_size`]: refused past what a hub fetches, warned on stderr
/// when nearing it), with its length in bytes.
fn read_feed(path: &str) -> Result<(WhatsNewFeed, u64), String> {
    let bytes = read(Path::new(path))?;
    let len = bytes.len() as u64;
    if let Some(warning) = check_feed_size(len).map_err(|e| format!("{path}: {e}"))? {
        eprintln!("{path}: {warning}");
    }
    let feed = WhatsNewFeed::parse(&bytes).map_err(|e| format!("{path}: {e}"))?;
    Ok((feed, len))
}

/// A What's New feed from a file, checked whole and of `channel`.
fn whats_new_of(path: &str, channel: &str) -> Result<WhatsNewFeed, String> {
    let (feed, _) = read_feed(path)?;
    if feed.channel != channel {
        return Err(format!("{path} is the `{}` channel's What's New, not `{channel}`'s", feed.channel));
    }
    Ok(feed)
}

/// Whether a release of `channel` goes to GitHub too: `stable` always,
/// `redpill` only with `--github-release`.
fn on_github(args: &Args, channel: &str) -> bool {
    channel != keys::REDPILL_CHANNEL || args.on("github-release")
}

/// The key file `--key` names and the `ssh-keygen` to sign for `channel` with.
fn signer<'a>(args: &'a Args, channel: &str) -> Result<(&'a str, PathBuf), String> {
    let needed = if channel == keys::REDPILL_CHANNEL { "--key (the Redpill signing key's file) or --test-key is needed" } else { "--key (the YubiKey's key handle) or --test-key is needed" };
    Ok((args.one("key").ok_or(needed)?, keygen::ssh_keygen()?))
}

/// Signs `file` under `namespace` for `channel`: with a test key here, or
/// with an SSH key file through `ssh-keygen -Y sign` (a YubiKey's handle
/// for `stable`, the Redpill signing key for `redpill`). Answers the
/// armored signature, also written to `<file>.sig`.
fn sign_file(args: &Args, file: &Path, namespace: &str, channel: &str) -> Result<String, String> {
    let sig_path = PathBuf::from(format!("{}.sig", file.display()));
    if let Some(name) = args.one("test-key") {
        let key = test::by_name(name).ok_or(format!("no test key `{name}` ({})", test::NAMES.join(", ")))?;
        let armored = sign_ed25519(&key, &read(file)?, namespace);
        std::fs::write(&sig_path, &armored).map_err(|err| format!("{}: {err}", sig_path.display()))?;
        return Ok(armored);
    }
    let redpill = channel == keys::REDPILL_CHANNEL;
    // Before the signature there is goes: with nothing to sign with, it stays.
    let (key, program) = signer(args, channel)?;
    let _ = std::fs::remove_file(&sig_path);
    if redpill {
        eprintln!("pill-release: signing with {} and the Redpill signing key", program.display());
    } else {
        eprintln!("pill-release: signing with {}; touch the YubiKey and give its PIN when asked", program.display());
    }
    let ran = programs::command(&program).args(["-Y", "sign", "-f", key, "-n", namespace]).arg(file).status();
    let failed = match ran {
        Ok(status) if status.success() => None,
        Ok(status) => Some(format!("{} -Y sign failed ({status})", program.display())),
        Err(err) => Some(format!("{}: {err}", program.display())),
    };
    if let Some(failed) = failed {
        // The hint is of FIDO2 (YubiKeys), nothing a Redpill key needs.
        let hint = if redpill { None } else { keygen::failure_hint(&program, cfg!(target_os = "macos")) };
        return Err(match hint {
            Some(hint) => format!("{failed}: {hint}"),
            None => failed,
        });
    }
    String::from_utf8(read(&sig_path)?).map_err(|_| "the signature is not text".into())
}

/// A full commit, as an attestation names one.
fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A workflow file as an attestation's signer is named, whole:
/// `<owner>/<repo>/.github/workflows/<file>.yml`. A part of one is refused:
/// `gh` before 2.102.0 takes it for the start of any other's.
fn is_workflow(text: &str) -> bool {
    let plain = |part: &str| !part.is_empty() && !part.starts_with('.') && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    let parts: Vec<&str> = text.split('/').collect();
    let [owner, repo, ".github", "workflows", file] = parts[..] else { return false };
    // A repository's name may start with a dot (`.github`).
    let named = plain(owner) && plain(repo.strip_prefix('.').unwrap_or(repo)) && plain(file);
    named && [".yml", ".yaml"].iter().any(|ext| file.ends_with(ext))
}

/// Whose SLSA provenance a file must have.
struct Slsa<'a> {
    repo: &'a str,
    workflow: String,
    /// The full commit it was built from; any of the repository's when None,
    /// which only `sign` with no `--commit` asks for.
    commit: Option<&'a str>,
    deny_self_hosted: bool,
}

impl<'a> Slsa<'a> {
    /// `--repo`'s `release.yml`, from `commit`, which the caller has checked
    /// is a full one: never dropped here for not being.
    fn of(args: &'a Args, commit: Option<&'a str>) -> Slsa<'a> {
        let repo = args.one("repo").unwrap_or(DEFAULT_REPO);
        Slsa {
            repo,
            workflow: format!("{repo}/.github/workflows/release.yml"),
            commit,
            deny_self_hosted: args.on("deny-self-hosted-runners"),
        }
    }

    /// Asks `gh` for `path`'s provenance: GitHub's, or `bundle`'s.
    fn check(&self, path: &Path, name: &str, bundle: Option<&Path>) -> Result<(), String> {
        let gh = programs::find("gh").map_err(|err| format!("gh attestation verify: {err}"))?;
        let mut verify = programs::command(&gh);
        verify.args(["attestation", "verify"]).arg(path).args(["--repo", self.repo, "--signer-workflow", &self.workflow]);
        if let Some(commit) = self.commit {
            verify.args(["--source-digest", commit]);
        }
        if self.deny_self_hosted {
            verify.arg("--deny-self-hosted-runners");
        }
        if let Some(bundle) = bundle {
            verify.arg("--bundle").arg(bundle);
        }
        // Its answer on stderr: stdout is this program's own.
        let status = verify.stdout(std::io::stderr()).status().map_err(|err| format!("gh attestation verify: {err}"))?;
        if !status.success() {
            let from = bundle.map(|b| format!(" against {}", b.display())).unwrap_or_default();
            return Err(format!("{name}: its SLSA attestation does not verify{from} ({status})"));
        }
        Ok(())
    }
}

/// The signatures in the file at `path`, one after another, to be written again:
/// their ends are made good. Never to check the file by, for an install takes it
/// as it is ([`slsa::signatures_of`]).
fn signatures_in(path: &Path) -> Result<Vec<String>, String> {
    // Each ends its line, so that one more may follow it.
    Ok(split_signatures(&String::from_utf8_lossy(&read(path)?)).into_iter().map(|sig| format!("{}\n", sig.trim_end())).collect())
}

/// The file at `path`, if an install would fetch one of its size.
fn read_as_fetched(path: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).and_then(|file| file.take(slsa::MOST + 1).read_to_end(&mut bytes)).map_err(|err| format!("{}: {err}", path.display()))?;
    if bytes.len() as u64 > slsa::MOST {
        return Err(format!("{}: more than {} bytes, the most an install fetches of it", path.display(), slsa::MOST));
    }
    Ok(bytes)
}

/// A signed Sigstore root [`adopt_sigstore_root`] checked.
struct Adopted {
    root: SigstoreRoot,
    /// It, and its signature.
    files: [PathBuf; 2],
    /// Whether it took the place of the one held: not when it is that one, or
    /// an older.
    taken: bool,
}

/// Takes the signed Sigstore root at `path` (its signature `<path>.sig`) into
/// `state`, as an update that finds it beside a release does: both files as
/// they are, and of a size it fetches. Refused, though
/// signed, when it says it is the version this build pins, or the one held,
/// and is another: an install would have one or the other by chance. `state`
/// is changed only by one that is taken.
fn adopt_sigstore_root(state: &mut TrustState, path: &Path) -> Result<Adopted, String> {
    let sig_path = PathBuf::from(format!("{}.sig", path.display()));
    let bytes = read_as_fetched(path)?;
    let signatures = slsa::signatures_of(&read_as_fetched(&sig_path)?);
    let mut next = state.clone();
    let taken = next.advance_sigstore(&bytes, &signatures).map_err(|err| format!("{}: {}", path.display(), fail(err)))?;
    let root = SigstoreRoot::parse(&bytes).map_err(fail)?;
    let (version, pinned) = (root.sigstore_version, SigstoreRoot::pinned().sigstore_version);
    if !root.test && version == pinned && !SigstoreRoot::is_pinned(&bytes) {
        return Err(format!("{} is not the Sigstore root {pinned} this build pins, though it says it is version {version}: an older install would take it, unchecked here. Put the pinned one there, or leave it out", path.display()));
    }
    if !taken && version == state.sigstore_root().sigstore_version && !state.holds_sigstore(&bytes) {
        return Err(format!("{} is not the Sigstore root {version} held, though it says it is that version", path.display()));
    }
    *state = next;
    Ok(Adopted { root, files: [path.to_owned(), sig_path], taken })
}

/// Refuses a `stable` release that an install would refuse for its
/// provenance: checked here as [`slsa::attest`] checks it there, each
/// artifact, before anything is public. So is `node`, the older node build it
/// carries the manifest of, by its own release's bundle as it is published, and
/// before that by `node_bundle`, a copy of it, where one is given. Answers the
/// Sigstore root to publish beside it, and its signature, when `dist` holds one.
fn check_as_updaters(state: &TrustState, manifest: &Manifest, dist: &Path, bundle: Option<&Path>, node: Option<&Manifest>, node_bundle: Option<&Path>) -> Result<Option<[PathBuf; 2]>, String> {
    let mut state = state.clone();
    let path = dist.join(ROOT_UPDATE);
    let found = if path.exists() { Some(adopt_sigstore_root(&mut state, &path)?) } else { None };
    // One no later than this build's is not what the release is checked against
    // below, yet an install that pins an earlier one takes it: it is the same,
    // or it is not published.
    let pinned = SigstoreRoot::pinned();
    // ([`adopt_sigstore_root`] has refused another of its very version.)
    if let Some(Adopted { root, .. }) = found.as_ref().filter(|found| !found.root.test && found.root.sigstore_version < pinned.sigstore_version) {
        return Err(format!("{} is not the Sigstore root {} this build pins, but version {}: an older install would take it, unchecked here. Put the pinned one there, or leave it out", path.display(), pinned.sigstore_version, root.sigstore_version));
    }
    if !state.needs_provenance(&manifest.channel) {
        return Ok(found.map(|found| found.files));
    }
    // An install that pins an earlier root than this build has only this one
    // to go by.
    let carried = found.as_ref().map(|found| &found.root);
    if pinned.sigstore_version > 1 && !carried.is_some_and(|root| root.test || root.sigstore_version >= pinned.sigstore_version) {
        return Err(format!("installs from before Sigstore root {} cannot check this release: put it, signed, in --dist as {ROOT_UPDATE} and {ROOT_UPDATE}.sig", pinned.sigstore_version));
    }
    match bundle {
        Some(bundle) => {
            let bytes = read(bundle)?;
            for artifact in &manifest.artifacts {
                state.verify_provenance(manifest, artifact, &bytes).map_err(|err| format!("every install would refuse this release: {}", fail(err)))?;
            }
        }
        None if slsa::DEFAULT_MODE == slsa::Mode::Enforce => return Err(format!("every install would refuse this release: --dist has no {SLSA_BUNDLE}")),
        None => eprintln!("pill-release: warning: --dist has no {SLSA_BUNDLE}, so an install that requires provenance refuses this release"),
    }
    if let Some(node) = node {
        check_node_build(&state, node, node_bundle).map_err(|err| format!("machines behind v{} would refuse it, the node build this release names: {err}", node.version))?;
    }
    Ok(found.map(|found| found.files))
}

/// Whether every file of `node`'s build has provenance, as a machine that
/// must have it asks: of what is published in the folders its manifest names.
/// `bundle`, a copy of it here, is checked first, before anything is fetched: a
/// bad one is refused at once, and a good one proves nothing a machine can
/// find, so what is published is asked all the same.
fn check_node_build(state: &TrustState, node: &Manifest, bundle: Option<&Path>) -> Result<(), String> {
    if let Some(bundle) = bundle {
        let bytes = read(bundle)?;
        for artifact in &node.artifacts {
            state.verify_provenance(node, artifact, &bytes).map_err(|err| format!("{}: {}", bundle.display(), fail(err)))?;
        }
    }
    // Asked for once, however many files are beside it.
    let had = std::cell::RefCell::new(BTreeMap::new());
    let get = |url: &str| had.borrow_mut().entry(url.to_owned()).or_insert_with(|| fetch(url)).clone();
    for artifact in &node.artifacts {
        slsa::attest_blocking(state, node, artifact, &slsa::folders([], artifact), slsa::Mode::Enforce, get).map_err(fail)?;
    }
    Ok(())
}

/// A small public file, by `curl`.
fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let most = slsa::MOST.to_string();
    let agent = concat!("pill-release/", env!("CARGO_PKG_VERSION"));
    let out = programs::command(&programs::find("curl")?)
        // `-q` is only heard first: what a `.curlrc` says is not for this.
        .args(["-q", "--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--max-time", "60", "--max-filesize", &most, "--user-agent", agent, "--url", url])
        .output()
        .map_err(|err| format!("curl: {err}"))?;
    if !out.status.success() {
        return Err(format!("{url}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    if out.stdout.len() as u64 > slsa::MOST {
        return Err(format!("{url}: more than {most} bytes"));
    }
    Ok(out.stdout)
}

/// `dist`'s [`SLSA_BUNDLE`], when it holds one.
fn slsa_bundle(dist: &Path) -> Option<PathBuf> {
    Some(dist.join(SLSA_BUNDLE)).filter(|path| path.exists())
}

fn parse_sums(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let (hash, name) = line.split_once("  ").ok_or(format!("SHA256SUMS: `{line}` is not `<sha256>  <name>`"))?;
        let name = name.trim_start_matches('*').trim();
        if hash.len() != 64 || name.contains('/') {
            return Err(format!("SHA256SUMS: `{line}` is not `<sha256>  <name>`"));
        }
        out.push((hash.to_ascii_lowercase(), name.to_owned()));
    }
    Ok(out)
}

/// The keys an installer must bake in to trust `root`'s releases, by the
/// name of their block: what `check-install-keys.sh` checks and writes.
fn installer_keys(root: &Root) -> Result<[(&'static str, String); 2], String> {
    let ssh = root.allowed_signers("pill-release");
    if ssh.is_empty() {
        return Err("the release root names no OpenSSH key for an installer to bake in".into());
    }
    Ok([("RELEASE", ssh), ("WEBAUTHN", root.webauthn_keys().map_err(fail)?)])
}

/// The lines between `text`'s `# BEGIN PILL <block> KEYS` and its END line;
/// None unless it has one of each, in that order.
fn baked_keys<'a>(text: &'a str, block: &str) -> Option<Vec<&'a str>> {
    let (begin, end) = (format!("# BEGIN PILL {block} KEYS"), format!("# END PILL {block} KEYS"));
    let lines: Vec<&str> = text.lines().collect();
    let marks: Vec<usize> = (0..lines.len()).filter(|&i| lines[i] == begin || lines[i] == end).collect();
    match marks[..] {
        [from, to] if lines[from] == begin && lines[to] == end => Some(lines[from + 1..to].to_vec()),
        _ => None,
    }
}

/// Whether `bytes` are the installer `name` as `pill.dev` takes it from
/// `channels/stable/`, baking in `keys` ([`installer_keys`]). `pill.dev` falls
/// back in silence to the copy it was deployed with when one is not, so a
/// script that changed shape is refused here, where someone sees it.
fn check_installer(name: &str, bytes: &[u8], keys: &[(&str, String)]) -> Result<(), String> {
    let refuse = |why: String| Err(format!("{name}: {why}"));
    if !INSTALLER_BYTES.contains(&bytes.len()) {
        return refuse(format!("it is {} bytes, not {} to {}", bytes.len(), INSTALLER_BYTES.start(), INSTALLER_BYTES.end()));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return refuse("it starts with a byte order mark".into());
    }
    let Some(text) = std::str::from_utf8(bytes).ok().filter(|text| !text.contains('\0')) else {
        return refuse("it is not UTF-8 text".into());
    };
    match name {
        INSTALL_SH => {
            if !text.starts_with("#!/usr/bin/env bash\n") {
                return refuse("its first line is not `#!/usr/bin/env bash`, ended by a line feed alone".into());
            }
            if text.contains('\r') {
                return refuse("it holds a carriage return, which bash reads as part of a line".into());
            }
            // Everything runs from `main`, called last: `curl | bash` cut
            // short runs nothing.
            if !text.trim_end_matches('\n').ends_with("\nmain \"$@\"") {
                return refuse("its last line is not `main \"$@\"`: a download cut short could run in part".into());
            }
        }
        INSTALL_PS1 => {
            if text.starts_with('<') {
                return refuse("it starts with `<`, as a web page does".into());
            }
            if let Some(missing) = ["param(", "$ErrorActionPreference", "https://releases.pill.dev"].into_iter().find(|needed| !text.contains(needed)) {
                return refuse(format!("it has no `{missing}`"));
            }
        }
        _ => return refuse(format!("it is not {INSTALL_SH} or {INSTALL_PS1}")),
    }
    for (block, want) in keys {
        let Some(baked) = baked_keys(text, block) else {
            return refuse(format!("it does not have one PILL {block} KEYS block"));
        };
        if !baked.iter().copied().eq(want.lines()) {
            return refuse(format!("its PILL {block} KEYS are not the release root's (pill/scripts/check-install-keys.sh)"));
        }
    }
    Ok(())
}

/// The installers in a stable release's `dist` and the SHA-256 of each, as its
/// `SHA256SUMS` (`sums`, as the caller read it) says and as `pill.dev` serves
/// it: read once, so the bytes checked are the bytes summed. Both or neither:
/// one alone is refused, and so is one that is a link or no regular file. With
/// `must_be_listed` one that no `SHA256SUMS` lists is refused; without, only
/// where there is a `SHA256SUMS`. One that is listed and not there is always
/// refused: the release was built with it.
fn installers_in(dist: &Path, sums: Option<&[(String, String)]>, root: &Root, must_be_listed: bool) -> Result<Vec<(&'static str, String)>, String> {
    let listed = sums.unwrap_or_default();
    let mut found = Vec::new();
    for name in [INSTALL_SH, INSTALL_PS1] {
        let path = dist.join(name);
        let mut hashes = listed.iter().filter(|(_, file)| file == name).map(|(hash, _)| hash).peekable();
        // The link itself, not what it names: one that dangles is not absent.
        let kind = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta.file_type(),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if hashes.peek().is_some() {
                    return Err(format!("SHA256SUMS lists {name}, and {} does not hold it", dist.display()));
                }
                continue;
            }
            Err(err) => return Err(format!("{}: {err}", path.display())),
        };
        if kind.is_symlink() {
            return Err(format!("{name}: {} is a symbolic link, not the installer itself", path.display()));
        }
        if !kind.is_file() {
            return Err(format!("{name}: {} is not a regular file", path.display()));
        }
        if hashes.peek().is_none() && (sums.is_some() || must_be_listed) {
            return Err(format!("{name} is in {}, and no SHA256SUMS there lists it", dist.display()));
        }
        let bytes = read(&path)?;
        let got = trust::hex(&Sha256::digest(&bytes));
        if let Some(hash) = hashes.find(|hash| **hash != got) {
            return Err(format!("{name}: its SHA-256 is {got}, SHA256SUMS says {hash}"));
        }
        check_installer(name, &bytes, &installer_keys(root)?)?;
        found.push((name, got));
    }
    if let [(name, _)] = &found[..] {
        return Err(format!("{} holds {name} alone: a stable release carries both {INSTALL_SH} and {INSTALL_PS1}, or neither", dist.display()));
    }
    Ok(found)
}

/// Refuses a folder whose installers (`found`) are not exactly the ones
/// `manifest` signs for: `pill.dev` serves no other. A manifest from before
/// it named any (`installers` empty) is held to nothing here.
fn installers_as_signed(manifest: &Manifest, found: &[(&'static str, String)]) -> Result<(), String> {
    if manifest.installers.is_empty() {
        return Ok(());
    }
    for (name, signed) in &manifest.installers {
        match found.iter().find(|(file, _)| file == name) {
            None => return Err(format!("the signed manifest names {name}, and the release's folder does not hold it")),
            Some((_, got)) if got != signed => return Err(format!("{name}: its SHA-256 is {got}, the signed manifest says {signed}")),
            Some(_) => {}
        }
    }
    match found.iter().find(|(name, _)| !manifest.installers.contains_key(*name)) {
        Some((name, _)) => Err(format!("{name} is in the release's folder, and the signed manifest does not name it: sign it again")),
        None => Ok(()),
    }
}

fn cmd_installers(args: &Args) -> Result<(), String> {
    let files = &args.words[1..];
    if files.is_empty() {
        return Err("installers <install.sh> <install.ps1>".into());
    }
    let keys = installer_keys(&root_of(args, args.one("channel").unwrap_or(keys::STABLE_CHANNEL))?)?;
    for file in files {
        let path = Path::new(file);
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        check_installer(&name, &read(path)?, &keys)?;
    }
    println!("{}", json!({ "ok": true, "installers": files }));
    Ok(())
}

/// `pill-v1.2.3-linux-x86_64.tar.gz` → (`cli`, `linux`, `x86_64`);
/// `pill-desktop-v1.2.3-macos-universal.tar.gz` → (`desktop`, …); an
/// installer (`.dmg`, `.AppImage`, `.deb`, `.rpm`; `.msi` for an older
/// release's manifest) → (`installer`, …); the mobile apps' web UI,
/// `pill-web-ui-v1.2.3.zip` → (`web-ui`, `any`, `any`).
fn classify(name: &str, version: &str) -> Option<(String, String, String)> {
    if name == web_ui_name(version) {
        return Some((WEB_UI_KIND.into(), "any".into(), "any".into()));
    }
    let v = format!("-v{version}-");
    let (prefix, rest) = name.split_once(&v)?;
    let (target, ext) = rest.split_once('.')?;
    // Written one way: what holds Windows' files back goes by the name.
    let (os, arch) = target.split_once('-').filter(|(os, _)| !os.contains(|c: char| c.is_ascii_uppercase()))?;
    let kind = match (prefix, ext) {
        ("pill", "tar.gz") | ("pill", "zip") => "cli",
        // Windows' is its installer, which an installed Pill updates itself
        // with (`pill/desktop/src/win_swap.rs`) and a person installs it by.
        ("pill-desktop", "tar.gz") => "desktop",
        ("pill-desktop", "exe") if os == "windows" => "desktop",
        // The Isolated VM's guest image (`pill-node vm image install
        // --release`), and where its kernel's and packages' sources are.
        ("pill-vm-image", "tar.gz") => "vm-image",
        ("pill-vm-source", "json") => "vm-source",
        // The image's programs' sources themselves (the kernel, Alpine's
        // package sources): the GPL's corresponding source, mirrored.
        ("pill-vm-gpl-sources", "tar") => "vm-gpl-sources",
        // The desktop app's installers: macOS's disk image, Linux's three
        // (Debian and Ubuntu, Fedora and openSUSE, any other). `msi` stays
        // known so an old release's manifest still reads.
        (_, "dmg" | "msi" | "AppImage" | "deb" | "rpm") => "installer",
        _ => return None,
    };
    Some((kind.into(), os.into(), arch.into()))
}

fn cmd_sums(args: &Args) -> Result<(), String> {
    let dist = PathBuf::from(args.need("dist")?);
    let mut names: Vec<String> = std::fs::read_dir(&dist)
        .map_err(|err| format!("{}: {err}", dist.display()))?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "SHA256SUMS" && n != SLSA_BUNDLE && !n.starts_with(ROOT_UPDATE) && !n.starts_with("manifest.json") && !n.starts_with(NODE_MANIFEST) && !n.ends_with(".intoto.jsonl"))
        .collect();
    names.sort();
    let mut out = String::new();
    for name in names {
        out.push_str(&format!("{}  {name}\n", sha256_file(&dist.join(&name)).map_err(|e| e.to_string())?));
    }
    std::fs::write(dist.join("SHA256SUMS"), out).map_err(|err| err.to_string())
}

/// The oldest app the release's web UI is signed for: as [`OTA_COMPAT`] says
/// it, or a later one asked for. With a commit it is that commit's word, asked
/// of the repository whatever is checked out, and a repository that cannot
/// give it stops the release: this checkout's may be lower. With no commit, or
/// for a `--repo-root` that is no Git repository, it is the file as it is
/// there. Only a commit from before the file, and a folder that is in no
/// source tree, hold `wanted` to nothing.
fn oldest_app(args: &Args, commit: Option<&str>, wanted: Option<String>) -> Result<Option<String>, String> {
    let named = args.one("repo-root");
    // `pill-release-sign` asks GitHub for the commit's own, and holds the
    // manifest to it: a checkout its folder happens to be in has no say.
    if named.is_none() && args.on("unsigned") {
        return Ok(wanted);
    }
    let (root, in_git) = match named {
        Some(dir) => (PathBuf::from(dir), Path::new(dir).join(".git").exists()),
        None => {
            let here = std::env::current_dir().map_err(|err| format!("this folder: {err}"))?;
            // Seen by its `.git`, so that a git that fails there is a failure
            // and never "no repository".
            if here.ancestors().any(|dir| dir.join(".git").exists()) {
                let top = git(&here, &["rev-parse", "--show-toplevel"], "")?;
                let top = String::from_utf8(top).map_err(|_| format!("the repository {} is in has a name that is not text", here.display()))?;
                (PathBuf::from(top.trim_end_matches(['\n', '\r'])), true)
            } else if let Some(dir) = here.ancestors().find(|dir| dir.join(OTA_COMPAT).is_file()) {
                if let Some(commit) = commit {
                    return Err(format!("{} is no Git repository, so what {commit} says of the oldest app cannot be read: sign from a clone that has the commit, or name one with --repo-root <dir>", dir.display()));
                }
                (dir.to_owned(), false)
            } else {
                return Ok(wanted);
            }
        }
    };
    let (compat, whose) = match commit {
        Some(commit) if in_git => {
            // Answered `missing`, with success, for a commit that is not
            // there: anything that goes wrong fails instead.
            let said = git(&root, &["cat-file", "--batch-check"], &format!("{commit}^{{commit}}\n"))?;
            if !String::from_utf8_lossy(&said).starts_with(&format!("{commit} commit ")) {
                return Err(format!("{} does not have the commit {commit}, which says the oldest app its web UI runs in: fetch it (git fetch origin {commit}), or name a clone that has it with --repo-root <dir>", root.display()));
            }
            if git(&root, &["ls-tree", "--full-tree", "--name-only", commit, "--", OTA_COMPAT], "")?.is_empty() {
                return Ok(wanted);
            }
            (git(&root, &["cat-file", "blob", &format!("{commit}:{OTA_COMPAT}")], "")?, "the commit's")
        }
        _ => {
            let file = root.join(OTA_COMPAT);
            // Another project's repository, or a checkout from before the file.
            if named.is_none() && std::fs::symlink_metadata(&file).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound) {
                return Ok(wanted);
            }
            if let Some(commit) = commit {
                eprintln!("pill-release: {} is no Git repository: the oldest app is as its {OTA_COMPAT} says, not as {commit}'s does", root.display());
            }
            (read(&file)?, "this checkout's")
        }
    };
    let oldest = native_floor(&compat, whose, wanted.as_deref())?;
    if wanted.is_none() {
        eprintln!("pill-release: the web UI is for apps from {oldest} ({whose} {OTA_COMPAT})");
    }
    Ok(Some(oldest))
}

/// What `git` answers in `root`, given `input`; why it failed otherwise. The
/// repository is the one at `root`, not one the environment names.
fn git(root: &Path, asked: &[&str], input: &str) -> Result<Vec<u8>, String> {
    let failed = |why: String| format!("git {} failed in {}, so the oldest app the release is for is not known: {why}", asked[0], root.display());
    let mut command = programs::command(&programs::find("git").map_err(failed)?);
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY", "GIT_INDEX_FILE"] {
        command.env_remove(name);
    }
    let mut running = command.arg("-C").arg(root).args(asked).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|err| failed(err.to_string()))?;
    // One that ends without reading says why by its exit.
    let _ = running.stdin.take().map(|mut stdin| stdin.write_all(input.as_bytes()));
    let ran = running.wait_with_output().map_err(|err| failed(err.to_string()))?;
    if ran.status.success() {
        return Ok(ran.stdout);
    }
    let said = String::from_utf8_lossy(&ran.stderr);
    Err(failed(if said.trim().is_empty() { ran.status.to_string() } else { said.trim().to_owned() }))
}

/// What a line of `--progress` starts with, on stderr.
const PROGRESS: &str = "PILL_PROGRESS ";

/// The longest line of `aws`'s held to be read: the rest of it is passed on
/// as another.
const LINE: usize = 64 * 1024;

/// How often `aws` is passed on as it uploads one file.
const UPLOAD_EVERY: Duration = Duration::from_millis(250);

/// Says one line of progress: in one write, which nothing a program run
/// beside this one says on the same stderr can come in the middle of. One
/// that cannot be said stops nothing.
fn say_progress(event: &serde_json::Value) {
    let _ = std::io::stderr().write_all(format!("{PROGRESS}{event}\n").as_bytes());
}

/// The files checked so far, said with `--progress`.
struct Checked {
    on: bool,
    done: usize,
    total: usize,
}

impl Checked {
    fn begin(&self, item: &str) {
        if self.on {
            say_progress(&json!({ "phase": "verify", "done": self.done, "total": self.total, "item": item }));
        }
    }

    fn end(&mut self, item: &str) {
        self.done += 1;
        self.begin(item);
    }
}

/// What a step of `publish` is called, and the bytes it uploads: 0 for one of
/// `gh`'s, which says nothing as it goes.
fn step_progress(step: &[String], bucket: &str) -> (String, u64) {
    let words: Vec<&str> = step.iter().map(String::as_str).collect();
    match words[..] {
        ["aws", "s3", "cp", file, to, ..] => {
            let key = to.strip_prefix(&format!("s3://{bucket}/")).unwrap_or(to);
            // The channel's own files by their whole key: a release's are
            // named the same.
            let label = if key.starts_with("channels/") { key } else { key.rsplit('/').next().unwrap_or(key) };
            (label.to_owned(), std::fs::metadata(file).map(|meta| meta.len()).unwrap_or(0))
        }
        ["gh", "release", "upload", ..] => ("GitHub release assets".into(), 0),
        ["gh", "release", "edit", ..] => ("Publish GitHub release".into(), 0),
        _ => (words.first().copied().unwrap_or_default().to_owned(), 0),
    }
}

/// `1.5 MiB`, `512 Bytes`, `~6.8 GiB` (a total `aws` is still adding up), as
/// `aws` writes a size, in bytes. What follows it is left.
fn aws_size(text: &str) -> Option<u64> {
    let mut words = text.trim_start().trim_start_matches('~').split_whitespace();
    let number: f64 = words.next()?.parse().ok()?;
    let unit: f64 = match words.next()? {
        "B" | "Byte" | "Bytes" => 1.0,
        "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "KiB" => 1024.0,
        "MiB" => 1_048_576.0,
        "GiB" => 1_073_741_824.0,
        _ => return None,
    };
    (number.is_finite() && number >= 0.0).then_some((number * unit) as u64)
}

/// The bytes `aws s3 cp` says are uploaded: `Completed 256.0 KiB/1.5 MiB
/// (1.2 MiB/s) with 1 file(s) remaining`. None for any other line.
fn aws_completed(line: &str) -> Option<u64> {
    let (done, total) = line.trim().strip_prefix("Completed ")?.split_once('/')?;
    aws_size(total)?;
    aws_size(done)
}

/// Passes on what `aws` says, but for how far it is, which goes to `seen`: it
/// writes that over itself, each ended by a carriage return alone.
fn pass_on(from: impl Read, mut to: impl Write, seen: &mpsc::Sender<u64>) {
    let mut line = Vec::new();
    let mut end = |line: &mut Vec<u8>, by: &[u8]| {
        match aws_completed(&String::from_utf8_lossy(line)) {
            Some(bytes) => drop(seen.send(bytes)),
            None if line.iter().all(u8::is_ascii_whitespace) => {}
            None => {
                line.extend_from_slice(by);
                let _ = to.write_all(line);
            }
        }
        line.clear();
    };
    for byte in BufReader::new(from).bytes().map_while(Result::ok) {
        match byte {
            b'\r' | b'\n' => end(&mut line, b"\n"),
            _ => line.push(byte),
        }
        if line.len() >= LINE {
            end(&mut line, b"");
        }
    }
    end(&mut line, b"");
}

/// Runs an `aws s3 cp` with the program `aws`, giving `seen` the bytes it has
/// uploaded as it says them, no more often than [`UPLOAD_EVERY`]. One that says
/// none is only waited for.
fn run_upload(aws: &Path, step: &[String], mut seen: impl FnMut(u64)) -> std::io::Result<ExitStatus> {
    let mut child = programs::command(aws).args(&step[1..]).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let (send, said) = mpsc::channel();
    std::thread::scope(|scope| {
        if let Some(out) = out {
            let send = send.clone();
            scope.spawn(move || pass_on(out, std::io::stdout(), &send));
        }
        if let Some(err) = err {
            let send = send.clone();
            scope.spawn(move || pass_on(err, std::io::stderr(), &send));
        }
        // Only theirs are left: `said` ends once both have been read to their
        // end.
        drop(send);
        let mut last: Option<Instant> = None;
        for bytes in said {
            if last.is_none_or(|at| at.elapsed() >= UPLOAD_EVERY) {
                last = Some(Instant::now());
                seen(bytes);
            }
        }
    });
    child.wait()
}

fn cmd_sign(args: &Args) -> Result<(), String> {
    let version = args.words.get(1).ok_or("sign <vX.Y.Z>")?.trim_start_matches('v').to_owned();
    let channel = args.one("channel").unwrap_or(keys::STABLE_CHANNEL);
    Version::parse(&version).and_then(|v| v.check_channel(channel)).map_err(fail)?;
    let dist = PathBuf::from(args.need("dist")?);
    let seq: u64 = args.need("seq")?.parse().map_err(|_| "--seq is a number")?;
    let repo = args.one("repo").unwrap_or(DEFAULT_REPO);
    let base = args.one("base-url").unwrap_or("https://releases.pill.dev").trim_end_matches('/').to_owned();
    let now: u64 = args.one("now").map(|n| n.parse().map_err(|_| "--now is unix seconds")).transpose()?.unwrap_or_else(now_secs);
    let days: u64 = args.one("expires-days").unwrap_or("30").parse().map_err(|_| "--expires-days is a number")?;
    let root = root_of(args, channel)?;
    let github = on_github(args, channel);
    let testing = args.one("test-key").is_some();
    // Redpill builds are made on boat.dev, not by `release.yml`: they have
    // no SLSA attestation to check. A stable release always has one.
    if args.on("no-attestation") && !testing && channel != keys::REDPILL_CHANNEL {
        return Err("--no-attestation is for test keys and Redpill builds only: a stable release is signed after its SLSA attestations are checked".into());
    }
    // Everything `sign` does but the signing: for `pill-release-sign`, whose
    // signatures a browser makes. The commit is then no longer taken on
    // trust: every artifact's provenance must name it.
    let unsigned = args.on("unsigned");
    let given_commit = args.one("commit");
    // Given and empty is not left out: `--commit "$(git rev-parse …)"` that
    // found nothing must stop here, not sign with nothing checked.
    if let Some(bad) = given_commit.filter(|commit| !is_commit(commit)) {
        return Err(format!("--commit is the full commit (40 lowercase hex digits) the release was built from, not `{bad}`"));
    }
    if unsigned {
        if args.one("key").is_some() || testing {
            return Err("--unsigned signs nothing: --key and --test-key do not go with it".into());
        }
        if given_commit.is_none() {
            return Err("--unsigned needs --commit, the full commit (40 lowercase hex digits) the release was built from".into());
        }
    }
    let attest = unsigned || !args.on("no-attestation");
    if !attest && args.on("deny-self-hosted-runners") {
        return Err("--deny-self-hosted-runners and --no-attestation do not go together: no attestation would be checked".into());
    }
    if channel == keys::STABLE_CHANNEL && given_commit.is_none() {
        eprintln!("pill-release: no --commit: the manifest will name none, and `publish` refuses a stable release whose manifest names no commit");
    }
    // With nothing to sign with, it stops here: what an earlier `sign` left in
    // `--dist` stays as it is, its manifest beside its own signature.
    if !unsigned && !testing {
        signer(args, channel)?;
    }

    // 1. CI's SHA256SUMS, each file checked against it.
    let sums = parse_sums(&String::from_utf8_lossy(&read(&dist.join("SHA256SUMS"))?))?;
    if sums.is_empty() {
        return Err("SHA256SUMS lists nothing".into());
    }
    // Built by this repository's release workflow, and with `--commit` from
    // that commit: the sums too, then, and the bundle the release ships must
    // say the same of them.
    let slsa = Slsa::of(args, given_commit);
    let bundle = slsa_bundle(&dist).filter(|_| attest);
    let sums_checked = attest && (slsa.commit.is_some() || bundle.is_some());
    let mut checked = Checked { on: args.on("progress"), done: 0, total: usize::from(sums_checked) + sums.len() };
    if sums_checked {
        let sums_path = dist.join("SHA256SUMS");
        checked.begin("SHA256SUMS");
        if slsa.commit.is_some() {
            slsa.check(&sums_path, "SHA256SUMS", None)?;
        }
        if let Some(bundle) = &bundle {
            slsa.check(&sums_path, "SHA256SUMS", Some(bundle))?;
        }
        checked.end("SHA256SUMS");
    }
    // The installers a stable release is signed for with, held to all that
    // `publish` holds them to: a release it would refuse is not signed.
    let installers: BTreeMap<String, String> = if channel == keys::STABLE_CHANNEL {
        installers_in(&dist, Some(&sums), &root, true)?.into_iter().map(|(name, sha256)| (name.to_owned(), sha256)).collect()
    } else {
        BTreeMap::new()
    };
    let mut artifacts = Vec::new();
    for (hash, name) in &sums {
        checked.begin(name);
        let path = dist.join(name);
        let got = sha256_file(&path).map_err(|e| e.to_string())?;
        if &got != hash {
            return Err(format!("{name}: its SHA-256 is {got}, SHA256SUMS says {hash}"));
        }
        // 2. Its SLSA provenance: with `--unsigned`, every file's, since each
        // is published beside the ones the manifest names.
        let known = classify(name, &version);
        let installer = installers.contains_key(name);
        if unsigned || (attest && (known.is_some() || installer)) {
            slsa.check(&path, name, None)?;
        }
        checked.end(name);
        if installer {
            continue;
        }
        let Some((kind, os, arch)) = known else {
            eprintln!("pill-release: {name} is not a release artifact of v{version}; left out of the manifest");
            continue;
        };
        let size = std::fs::metadata(&path).map_err(|err| err.to_string())?.len();
        artifacts.push(Artifact {
            name: name.clone(),
            os,
            arch,
            kind,
            sha256: hash.clone(),
            size,
            url: format!("{base}/v{version}/{name}"),
            // A release with no GitHub Release has no mirror there.
            mirrors: if github { vec![format!("https://github.com/{repo}/releases/download/v{version}/{name}")] } else { Vec::new() },
        });
    }
    let (pmin, pmax) = match args.one("protocol") {
        Some(range) => {
            let (a, b) = range.split_once("..").unwrap_or((range, range));
            (a.parse().map_err(|_| "--protocol is `min..max`")?, b.parse().map_err(|_| "--protocol is `min..max`")?)
        }
        None => {
            let built = ProtocolRange::from_wire_source(WIRE_SOURCE).map_err(|e| e.to_string())?;
            (built.min, built.max)
        }
    };
    // The notes said outright win; else the release's What's New, which
    // must tell of this release.
    let feed = args.one("whats-new").map(|path| whats_new_of(path, channel)).transpose()?;
    if let (Some(feed), Some(path)) = (&feed, args.one("whats-new")) {
        if feed.release(&version).is_none() {
            return Err(format!("{path} has no entry for v{version}: write its What's New first"));
        }
    }
    let notes = match (args.one("notes"), args.one("notes-file"), &feed) {
        (Some(_), Some(_), _) => return Err("--notes or --notes-file, not both".into()),
        (Some(text), None, _) => text.to_owned(),
        (None, Some(path), _) => String::from_utf8_lossy(&read(Path::new(path))?).into_owned(),
        (None, None, Some(feed)) => feed.render_markdown(&version).map_err(|e| e.to_string())?,
        (None, None, None) => String::new(),
    };
    // Whether taking it restarts the machines' engines. Said outright, or
    // left out (read as interrupting) for a manifest that says nothing.
    let interrupts_threads = match (args.on("interrupts-threads"), args.on("no-interrupts-threads")) {
        (true, true) => return Err("--interrupts-threads or --no-interrupts-threads, not both".into()),
        (true, false) => Some(true),
        (false, true) => Some(false),
        (false, false) => None,
    };
    let node_version = match args.one("node-version") {
        Some(v) => {
            let v = v.trim_start_matches('v');
            Version::parse(v).map_err(|e| format!("--node-version: {e}"))?;
            v.to_owned()
        }
        None => String::new(),
    };
    // The oldest iOS or Android app the web UI runs in.
    let min_native_version = match args.one("min-native-version") {
        Some(v) => {
            let plain = v.strip_prefix('v').unwrap_or(v);
            if !is_native_version(plain) {
                return Err(format!("--min-native-version: `{v}` is not an app's version (MAJOR.MINOR.PATCH alone)"));
            }
            Some(plain.to_owned())
        }
        None => None,
    };
    let min_native_version = oldest_app(args, given_commit, min_native_version)?;
    let manifest = Manifest {
        schema: MANIFEST_SCHEMA,
        channel: channel.to_owned(),
        version: version.clone(),
        manifest_seq: seq,
        published_at: now,
        expires_at: now + days * 86_400,
        root_version: root.root_version,
        commit: given_commit.unwrap_or_default().to_owned(),
        protocol_range: ProtocolRange { min: pmin, max: pmax },
        min_node_version: args.one("min-node-version").unwrap_or("0.1.0").to_owned(),
        min_native_version,
        schema_version: args.one("schema-version").unwrap_or("0").parse().map_err(|_| "--schema-version is a number")?,
        notes,
        interrupts_threads,
        node_version,
        installers,
        artifacts,
    };
    if unsigned {
        if manifest.names_older_node_build() {
            return Err("--unsigned does not carry an older node build's manifest: sign a hub-only release with pill-release sign".into());
        }
        if manifest.artifacts.is_empty() {
            return Err(format!("SHA256SUMS names no artifact of v{version}"));
        }
        let path = dist.join("manifest.json");
        std::fs::write(&path, manifest.render()).map_err(|err| format!("{}: {err}", path.display()))?;
        println!("{}", json!({ "ok": true, "manifest": path, "version": version, "manifest_seq": seq, "signed": false }));
        return Ok(());
    }
    // The node build a hub-only release names, carried re-signed: checked
    // before anything is signed, so a release that cannot carry it is never
    // half-made.
    let state = TrustState::with_channel_root(channel, root.clone()).map_err(fail)?;
    let carried = carried_node_manifest(args, &state, &manifest, root.root_version)?;
    let carried_path = dist.join(NODE_MANIFEST);
    for stale in [carried_path.clone(), PathBuf::from(format!("{}.sig", carried_path.display()))] {
        match std::fs::remove_file(&stale) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("{}: {err}", stale.display())),
        }
    }
    let path = dist.join("manifest.json");
    std::fs::write(&path, manifest.render()).map_err(|err| err.to_string())?;
    // 3. The YubiKey signs.
    let sig = sign_file(args, &path, MANIFEST_NAMESPACE, channel)?;
    // 4. Checked as every install will check it.
    let bytes = read(&path)?;
    state
        .verify(&bytes, &[sig], &Check { channel, now, current: None, allow_downgrade: false })
        .map_err(|e| format!("the signed manifest does not verify under the {channel} root: {e}"))?;
    // 4b. The node build it names, re-signed by the same key, checked as a
    // hub and a node will check it.
    let node_manifest = match carried {
        Some(carried) => {
            std::fs::write(&carried_path, carried.render()).map_err(|err| format!("{}: {err}", carried_path.display()))?;
            let sig = sign_file(args, &carried_path, MANIFEST_NAMESPACE, channel)?;
            state
                .verify(&read(&carried_path)?, &[sig], &Check { channel, now, current: None, allow_downgrade: false })
                .map_err(|e| format!("the re-signed node build v{} does not verify under the {channel} root: {e}", carried.version))?;
            Some(carried_path.display().to_string())
        }
        None => None,
    };
    // 5. The What's New feed, signed by the same key, checked as a hub will.
    let feed_sig = match args.one("whats-new") {
        Some(feed) => {
            let feed = Path::new(feed);
            let sig = sign_file(args, feed, WHATS_NEW_NAMESPACE, channel)?;
            state.verify_whats_new(channel, &read(feed)?, &[sig]).map_err(|e| format!("the signed What's New does not verify under the {channel} root: {e}"))?;
            Some(format!("{}.sig", feed.display()))
        }
        None => None,
    };
    println!("{}", json!({ "ok": true, "manifest": path, "sig": format!("{}.sig", path.display()), "version": version, "manifest_seq": seq, "whats_new_sig": feed_sig, "node_manifest": node_manifest }));
    Ok(())
}

/// The manifest of the node build `manifest` names, to carry re-signed:
/// None unless `manifest` is a hub-only release naming an older build
/// ([`Manifest::names_older_node_build`]), and then `--node-manifest`'s, which must
/// be signed by the channel's root (`<f>.sig`; expired or not: it is signed
/// again), of the channel, and of exactly that build. Answered as it is,
/// but expiring no sooner than `manifest`, of the root it is signed under
/// now, and under a seq of its own (`--node-seq`, else the release's seq
/// less one): above the copy given and below the release's. Its `installers`
/// are cleared: nothing here holds those older scripts to the root's keys of
/// today, and signed again they would be `pill.dev`'s to serve, whatever key
/// was rotated out or revoked since. A re-sign is a
/// new manifest, so a new seq, as every re-sign of a channel's is: a machine
/// that took one copy (and rolled back) takes a later one, and a verifier
/// that took the release never takes the copy in its place.
fn carried_node_manifest(args: &Args, state: &TrustState, manifest: &Manifest, root_version: u64) -> Result<Option<Manifest>, String> {
    let given = args.one("node-manifest");
    if !manifest.names_older_node_build() {
        if given.is_some() {
            eprintln!("pill-release: v{} names no older node build: --node-manifest is not carried", manifest.version);
        }
        return Ok(None);
    }
    let node = &manifest.node_version;
    let path = given.ok_or(format!(
        "v{} keeps threads running and names the older node build v{node}: carry its manifest (--node-manifest <v{node}'s manifest.json>, its .sig beside it) so machines behind can take it as long as v{} is offered, or release with --interrupts-threads",
        manifest.version, manifest.version
    ))?;
    let bytes = read(Path::new(path))?;
    let sig = String::from_utf8_lossy(&read(Path::new(&format!("{path}.sig")))?).into_owned();
    let mut carried = state.verify_pinned(&manifest.channel, &bytes, &[sig]).map_err(|e| format!("{path}: does not verify under the {} root: {e}", manifest.channel))?;
    if carried.version != *node {
        return Err(format!("{path} is the manifest of v{}, not of the node build v{node} named", carried.version));
    }
    let node_seq: u64 = match args.one("node-seq") {
        Some(n) => n.parse().map_err(|_| "--node-seq is a number")?,
        None => manifest.manifest_seq.checked_sub(1).ok_or("--seq 0 leaves no seq below it for the node build carried: give --seq above --node-seq")?,
    };
    if node_seq <= carried.manifest_seq || node_seq >= manifest.manifest_seq {
        return Err(format!(
            "the node build v{node} carried is signed under a seq above its copy's ({}) and below the release's ({}): --node-seq {node_seq} is not (space --seq and --node-seq so that {} < --node-seq < --seq)",
            carried.manifest_seq, manifest.manifest_seq, carried.manifest_seq
        ));
    }
    carried.manifest_seq = node_seq;
    carried.expires_at = carried.expires_at.max(manifest.expires_at);
    carried.root_version = carried.root_version.max(root_version);
    carried.installers.clear();
    Ok(Some(carried))
}

/// `pill_proto::wire`'s source. The node line's frames this build speaks
/// (`WIRE_MIN_VERSION..WIRE_VERSION`) are read from it for a manifest's
/// default `protocol_range`, so the two never drift. Read from the source,
/// not linked, so the release crate stays out of pill-proto's dependencies
/// in the node's and the desktop app's lockfiles.
const WIRE_SOURCE: &str = include_str!("../../../proto/src/wire.rs");

fn cmd_verify(args: &Args) -> Result<(), String> {
    // Never passed over in silence: each of these says what provenance to
    // ask for, and only `--slsa` asks for any, of the one file named.
    let slsa = args.on("slsa");
    if slsa && args.one("artifact").is_none() {
        return Err("--slsa checks the provenance of a file: --artifact <file> is needed".into());
    }
    if !slsa {
        let valued = ["repo", "signer-workflow", "source-digest", "bundle"].into_iter().find(|name| args.one(name).is_some());
        if let Some(name) = valued.or(Some("deny-self-hosted-runners").filter(|name| args.on(name))) {
            return Err(format!("--{name} is of the SLSA provenance: --slsa is needed to check it"));
        }
    }
    let slsa_bundle = args.one("slsa-bundle");
    if slsa_bundle.is_some() && args.one("artifact").is_none() {
        return Err("--slsa-bundle proves where a file was built: --artifact <file> is needed".into());
    }
    if slsa_bundle.is_none() && args.one("sigstore-root").is_some() {
        return Err("--sigstore-root is what a bundle is checked against: --slsa-bundle is needed".into());
    }
    if let Some(digest) = args.one("source-digest").filter(|digest| !is_commit(digest)) {
        return Err(format!("--source-digest is a full commit (40 lowercase hex digits), not `{digest}`"));
    }
    let manifest_path = PathBuf::from(args.need("manifest")?);
    let bytes = read(&manifest_path)?;
    let mut sigs = Vec::new();
    for s in args.all("sig") {
        sigs.push(String::from_utf8_lossy(&read(Path::new(&s))?).into_owned());
    }
    if sigs.is_empty() {
        sigs.push(String::from_utf8_lossy(&read(Path::new(&format!("{}.sig", manifest_path.display())))?).into_owned());
    }
    let state_path = args.one("state").map(PathBuf::from);
    // The state is made to agree with the channel's pinned root (or
    // `--root`, which stands in for it); `--root` is then the root that
    // channel is checked against.
    let channel = args.one("channel").unwrap_or(keys::STABLE_CHANNEL);
    let pinned = root_of(args, channel)?;
    // Only looked at, any will do; saved, it would be what the install trusts.
    if let Some(path) = state_path.as_ref().filter(|_| args.on("accept") && args.one("root").is_some()) {
        only_the_root_held(args, &pinned, channel, path, saved_state(path)?.as_ref())?;
    }
    let mut state = match (&state_path, args.one("root")) {
        // The state kept, with `--root` for this channel alone: every other
        // channel's root (walked forward or not) stays as it was.
        // One that does not read is refused, not taken for one that has seen
        // no release: an older one would pass.
        (Some(path), Some(_)) => {
            let mut held = TrustState::load_channel_with(path, channel, &pinned).map_err(fail)?;
            held.set_channel_root(channel, pinned).map_err(fail)?;
            held
        }
        (Some(path), None) => TrustState::load_channel_with(path, channel, &pinned).map_err(fail)?,
        (None, _) => TrustState::with_channel_root(channel, pinned).map_err(fail)?,
    };
    let now: u64 = args.one("now").map(|n| n.parse().map_err(|_| "--now is unix seconds")).transpose()?.unwrap_or_else(now_secs);
    let check = Check { channel, now, current: args.one("current"), allow_downgrade: args.on("allow-downgrade") };
    let manifest = state.verify(&bytes, &sigs, &check).map_err(fail)?;
    if let Some(path) = args.one("sigstore-root") {
        adopt_sigstore_root(&mut state, Path::new(path))?;
    }
    let mut sha256 = None;
    let mut attested = None;
    if let Some(file) = args.one("artifact") {
        let path = Path::new(file);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let artifact = manifest.artifacts.iter().find(|a| a.name == name).ok_or_else(|| fail(Error::Malformed(format!("{name} is not in the manifest"))))?;
        trust::verify_file(path, artifact).map_err(fail)?;
        sha256 = Some(artifact.sha256.clone());
        if slsa {
            let commit = args.one("source-digest").unwrap_or(&manifest.commit);
            if !is_commit(commit) {
                return Err(format!("the signed manifest names no full commit (`{commit}`), so --slsa has none to require: say which with --source-digest"));
            }
            let mut wanted = Slsa::of(args, Some(commit));
            if let Some(workflow) = args.one("signer-workflow") {
                wanted.workflow = workflow.to_owned();
            }
            if !is_workflow(&wanted.workflow) {
                return Err(format!("`{}` is not a whole workflow's name: --signer-workflow is <owner>/<repo>/.github/workflows/<file>.yml, and --repo <owner>/<repo>", wanted.workflow));
            }
            wanted.check(path, &name, args.one("bundle").map(Path::new))?;
        }
        if let Some(bundle) = slsa_bundle {
            if !is_commit(&manifest.commit) {
                return Err(format!("the signed manifest names no full commit (`{}`), so nothing says what {name} must have been built from", manifest.commit));
            }
            attested = Some(state.verify_provenance(&manifest, artifact, &read(Path::new(bundle))?).map_err(fail)?);
        }
    }
    if args.on("accept") {
        state.accept(&manifest, &bytes);
        if let Some(path) = &state_path {
            state.save(path).map_err(|e| e.to_string())?;
        }
    }
    let mut said = json!({ "ok": true, "version": manifest.version, "manifest_seq": manifest.manifest_seq, "channel": manifest.channel, "commit": manifest.commit });
    // What the signed manifest says of the file, for whoever goes on to use it.
    if let Some(sha256) = sha256 {
        said["sha256"] = json!(sha256);
    }
    if slsa {
        said["slsa"] = json!(true);
    }
    if let Some(by) = attested {
        said["provenance"] = json!({ "sigstore": by.instance, "repository": by.repository, "ref": by.git_ref, "commit": by.commit, "runner": by.runner, "signed_at": by.signed_at });
    }
    println!("{said}");
    Ok(())
}

fn fail(err: Error) -> String {
    format!("{} [{}]", err, err.code())
}

fn cmd_publish(args: &Args) -> Result<(), String> {
    let version = args.words.get(1).ok_or("publish <vX.Y.Z>")?.trim_start_matches('v').to_owned();
    let dist = PathBuf::from(args.need("dist")?);
    let repo = args.one("repo").unwrap_or(DEFAULT_REPO);
    let bucket = args.one("bucket").unwrap_or("releases-pill-dev");
    let dry = args.on("dry-run");
    let bytes = read(&dist.join("manifest.json"))?;
    let manifest = Manifest::parse(&bytes).map_err(|e| e.to_string())?;
    if manifest.version != version {
        return Err(format!("manifest.json is v{}, not v{version}", manifest.version));
    }
    let channel = manifest.channel.as_str();
    Version::parse(&version).and_then(|v| v.check_channel(channel)).map_err(fail)?;
    let root = root_of(args, channel)?;
    if root.test && !dry {
        let enroll = if channel == keys::REDPILL_CHANNEL { "the Redpill signing key (pill/crates/release/keys/redpill-root.json)" } else { "the YubiKeys (pill/crates/release/keys/root.json)" };
        return Err(format!("this build's {channel} release root is the test keys': enroll {enroll} before publishing"));
    }
    let sig = String::from_utf8_lossy(&read(&dist.join("manifest.json.sig"))?).into_owned();
    let state = TrustState::with_channel_root(channel, root.clone()).map_err(fail)?;
    let now = now_secs();
    state.verify(&bytes, &[sig], &Check { channel, now, current: None, allow_downgrade: false }).map_err(fail)?;
    // A hub-only release naming an older node build is never published
    // without that build's manifest, re-signed by `sign` to expire no sooner
    // than it: else machines behind are stranded once the build's own
    // manifest expires.
    let node_manifest = if manifest.names_older_node_build() {
        let path = dist.join(NODE_MANIFEST);
        let node = &manifest.node_version;
        let missing = |err: String| format!("v{version} names the older node build v{node}, and carries no manifest of it ({err}): sign it again with --node-manifest");
        let carried_bytes = read(&path).map_err(missing)?;
        let carried_sig = String::from_utf8_lossy(&read(Path::new(&format!("{}.sig", path.display()))).map_err(missing)?).into_owned();
        let carried = state
            .verify(&carried_bytes, &[carried_sig], &Check { channel, now, current: None, allow_downgrade: true })
            .map_err(|e| format!("{}: does not verify under the {channel} root: {e}", path.display()))?;
        if carried.version != *node {
            return Err(format!("{} is the manifest of v{}, not of the node build v{node} that v{version} names", path.display(), carried.version));
        }
        if carried.expires_at < manifest.expires_at {
            return Err(format!("{}: the node build v{node} expires before v{version} does: sign it again with --node-manifest", path.display()));
        }
        if carried.manifest_seq >= manifest.manifest_seq {
            return Err(format!("{}: the node build v{node} is signed under seq {}, not below v{version}'s {}: sign it again with --node-seq below --seq", path.display(), carried.manifest_seq, manifest.manifest_seq));
        }
        Some((path, carried))
    } else {
        None
    };
    // GitHub as the signed manifest says: its artifacts name mirrors there
    // only when `sign` was told the release goes there too.
    let github = on_github(args, channel);
    let mirrored = manifest.artifacts.iter().any(|a| a.mirrors.iter().any(|m| m.starts_with("https://github.com/")));
    if mirrored != github {
        return Err(if mirrored {
            format!("the signed manifest names GitHub mirrors, but this {channel} release is not published to GitHub: pass --github-release, or sign it again without")
        } else {
            format!("the signed manifest names no GitHub mirror, but this {channel} release would be published to GitHub: sign it again with --github-release")
        });
    }
    // The channel's What's New, which must tell of this release and be
    // signed by the channel's key, checked as a hub will check it.
    let whats_new = match (args.one("whats-new"), args.on("no-whats-new")) {
        (Some(_), true) => return Err("--whats-new or --no-whats-new, not both".into()),
        (None, false) => return Err("every release ships its What's New: --whats-new <changelog.json> (or --no-whats-new, said outright)".into()),
        (None, true) => None,
        (Some(path), false) => {
            let feed = whats_new_of(path, channel)?;
            if feed.release(&version).is_none() {
                return Err(format!("{path} has no entry for v{version}: write its What's New first"));
            }
            let sig_path = args.one("whats-new-sig").map(str::to_owned).unwrap_or_else(|| format!("{path}.sig"));
            let feed_sig = String::from_utf8_lossy(&read(Path::new(&sig_path))?).into_owned();
            state.verify_whats_new(channel, &read(Path::new(path))?, &[feed_sig]).map_err(|e| format!("{path}: its signature ({sig_path}) does not verify under the {channel} root: {e}"))?;
            Some((path.to_owned(), sig_path, feed))
        }
    };
    // A stable release's files are the ones its manifest names, built by
    // `release.yml` from the commit it names, and its bundle says so of each:
    // asked again here, however long ago it was signed, before the first
    // step makes anything public. (A Redpill build has no attestation.)
    let stable = channel == keys::STABLE_CHANNEL;
    let bundle = slsa_bundle(&dist).filter(|_| stable);
    let sums = Some(dist.join("SHA256SUMS")).filter(|path| path.is_file());
    if stable && !is_commit(&manifest.commit) {
        return Err(format!("manifest.json names no full commit (`{}`), so nothing says what its files were built from: sign it again with --commit", manifest.commit));
    }
    let installers = if stable {
        let listed = sums.as_ref().map(|path| parse_sums(&String::from_utf8_lossy(&read(path)?))).transpose()?;
        let found = installers_in(&dist, listed.as_deref(), &root, !dry)?;
        installers_as_signed(&manifest, &found)?;
        found
    } else {
        Vec::new()
    };
    // As the installs that will take it check it, with the Sigstore root it
    // carries for those that need one.
    let carried = node_manifest.as_ref().map(|(_, carried)| carried);
    let sigstore_root = if stable { check_as_updaters(&state, &manifest, &dist, bundle.as_deref(), carried, args.one("node-slsa-bundle").map(Path::new))? } else { None };
    let progress = args.on("progress") && !dry;
    if stable && !dry {
        let slsa = Slsa::of(args, Some(&manifest.commit));
        let mut checked = Checked { on: progress, done: 0, total: usize::from(sums.is_some()) + manifest.artifacts.len() + installers.len() };
        if let Some(sums) = &sums {
            checked.begin("SHA256SUMS");
            slsa.check(sums, "SHA256SUMS", None)?;
            if let Some(bundle) = &bundle {
                slsa.check(sums, "SHA256SUMS", Some(bundle))?;
            }
            checked.end("SHA256SUMS");
        }
        for artifact in &manifest.artifacts {
            checked.begin(&artifact.name);
            let path = dist.join(&artifact.name);
            trust::verify_file(&path, artifact).map_err(fail)?;
            slsa.check(&path, &artifact.name, None)?;
            if let Some(bundle) = &bundle {
                slsa.check(&path, &artifact.name, Some(bundle))?;
            }
            checked.end(&artifact.name);
        }
        for (name, _) in &installers {
            checked.begin(name);
            let path = dist.join(name);
            slsa.check(&path, name, None)?;
            if let Some(bundle) = &bundle {
                slsa.check(&path, name, Some(bundle))?;
            }
            checked.end(name);
        }
    }
    let tag = format!("v{version}");
    let mut steps: Vec<Vec<String>> = Vec::new();
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let manifest_file = dist.join("manifest.json").display().to_string();
    let sig_file = dist.join("manifest.json.sig").display().to_string();
    // A `redpill` release is internal: R2 alone, unless `--github-release`,
    // and then a pre-release that never becomes GitHub's Latest.
    let carried_files = node_manifest.as_ref().map(|(path, _)| (path.display().to_string(), format!("{}.sig", path.display())));
    if github {
        let mut upload = s(&["gh", "release", "upload", &tag, &manifest_file, &sig_file]);
        if let Some((file, sig)) = &carried_files {
            upload.extend([file.clone(), sig.clone()]);
        }
        upload.extend(sigstore_root.iter().flatten().map(|path| path.display().to_string()));
        upload.extend(s(&["--clobber", "--repo", repo]));
        steps.push(upload);
        let mut edit = s(&["gh", "release", "edit", &tag]);
        // The release's body is its Download & Install block and its What's
        // New, never CI's draft text. Rendered either way; written only when
        // it is published, so a dry run leaves nothing behind in the dist
        // folder.
        if let Some((_, _, feed)) = &whats_new {
            let notes = dist.join("release-notes.md");
            let whats_new_md = feed.render_markdown(&version).map_err(|e| e.to_string())?;
            let names: Vec<&str> = manifest.artifacts.iter().map(|a| a.name.as_str()).collect();
            let markdown = render_github_release_notes(repo, &version, &names, Some(&whats_new_md)).map_err(|e| e.to_string())?;
            if !dry {
                std::fs::write(&notes, markdown).map_err(|err| format!("{}: {err}", notes.display()))?;
            }
            edit.extend(s(&["--notes-file", &notes.display().to_string()]));
        }
        edit.push("--draft=false".into());
        if channel == keys::REDPILL_CHANNEL {
            edit.extend(s(&["--prerelease", "--latest=false"]));
        }
        edit.extend(s(&["--repo", repo]));
        steps.push(edit);
    }
    let endpoint = std::env::var("R2_ENDPOINT").unwrap_or_else(|_| "$R2_ENDPOINT".into());
    for artifact in &manifest.artifacts {
        let file = dist.join(&artifact.name).display().to_string();
        steps.push(s(&["aws", "s3", "cp", &file, &format!("s3://{bucket}/{tag}/{}", artifact.name), "--endpoint-url", &endpoint, "--cache-control", "public, max-age=31536000, immutable"]));
    }
    // Their sums and provenance beside them. (GitHub's draft has both from CI
    // already.)
    if let Some(sums) = &sums {
        steps.push(s(&[
            "aws", "s3", "cp", &sums.display().to_string(), &format!("s3://{bucket}/{tag}/SHA256SUMS"), "--endpoint-url", &endpoint,
            "--cache-control", "public, max-age=31536000, immutable", "--content-type", "text/plain",
        ]));
    }
    if let Some(bundle) = &bundle {
        steps.push(s(&[
            "aws", "s3", "cp", &bundle.display().to_string(), &format!("s3://{bucket}/{tag}/{SLSA_BUNDLE}"), "--endpoint-url", &endpoint,
            "--cache-control", "public, max-age=31536000, immutable", "--content-type", "application/json",
        ]));
    }
    for path in sigstore_root.iter().flatten() {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        steps.push(s(&["aws", "s3", "cp", &path.display().to_string(), &format!("s3://{bucket}/{tag}/{name}"), "--endpoint-url", &endpoint, "--cache-control", "public, max-age=31536000, immutable"]));
    }
    let put_installer = |name: &str, folder: &str, cache: &str| {
        s(&[
            "aws", "s3", "cp", &dist.join(name).display().to_string(), &format!("s3://{bucket}/{folder}/{name}"), "--endpoint-url", &endpoint,
            "--cache-control", cache, "--content-type", "text/plain; charset=utf-8",
        ])
    };
    for (name, _) in &installers {
        steps.push(put_installer(name, &tag, "public, max-age=31536000, immutable"));
    }
    // The node build it names, re-signed, in this release's own folder:
    // before the channel's mirror names the release.
    let mut files = vec![(manifest_file.clone(), "manifest.json".to_owned()), (sig_file.clone(), "manifest.json.sig".to_owned())];
    if let Some((file, sig)) = &carried_files {
        files.extend([(file.clone(), NODE_MANIFEST.to_owned()), (sig.clone(), format!("{NODE_MANIFEST}.sig"))]);
    }
    for (file, name) in &files {
        steps.push(s(&["aws", "s3", "cp", file, &format!("s3://{bucket}/{tag}/{name}"), "--endpoint-url", &endpoint, "--cache-control", "public, max-age=31536000, immutable"]));
    }
    // The What's New and its signature before the channel's mirror, so a
    // release found is never without its notes.
    if let Some((feed, feed_sig, _)) = &whats_new {
        for (file, name, kind) in [(feed, format!("channels/{channel}-whats-new.json"), "application/json"), (feed_sig, format!("channels/{channel}-whats-new.json.sig"), "text/plain")] {
            steps.push(s(&[
                "aws", "s3", "cp", file, &format!("s3://{bucket}/{name}"), "--endpoint-url", &endpoint,
                "--cache-control", "public, max-age=60, must-revalidate", "--content-type", kind,
            ]));
        }
    }
    // The channel's mirror, once everything it names is in place.
    for (file, name) in [(&manifest_file, format!("channels/{channel}.json")), (&sig_file, format!("channels/{channel}.json.sig"))] {
        steps.push(s(&["aws", "s3", "cp", file, &format!("s3://{bucket}/{name}"), "--endpoint-url", &endpoint, "--cache-control", "public, max-age=60"]));
    }
    // What pill.dev serves, once the channel names the release it came with:
    // a new installer never runs against the release before it.
    for (name, _) in &installers {
        steps.push(put_installer(name, "channels/stable", "public, max-age=60, must-revalidate"));
    }
    let sizes: Vec<(String, u64)> = if progress { steps.iter().map(|step| step_progress(step, bucket)).collect() } else { Vec::new() };
    let total_bytes: u64 = sizes.iter().map(|(_, bytes)| bytes).sum();
    let mut done_bytes = 0;
    // Every program found before the first step runs: one that is missing
    // leaves nothing half published.
    let mut found = BTreeMap::new();
    for step in steps.iter().filter(|_| !dry) {
        if !found.contains_key(&step[0]) {
            found.insert(&step[0], programs::find(&step[0])?);
        }
    }
    for (n, step) in steps.iter().enumerate() {
        println!("{}", step.join(" "));
        if dry {
            continue;
        }
        let size = sizes.get(n);
        let say = |done: usize, bytes: u64| {
            if let Some((item, _)) = size {
                say_progress(&json!({ "phase": "upload", "done": done, "total": steps.len(), "bytes": bytes, "total_bytes": total_bytes, "item": item }));
            }
        };
        say(n, done_bytes);
        let program = &found[&step[0]];
        let ran = match size {
            Some((_, bytes)) if step[0] == "aws" => run_upload(program, step, |in_file| say(n, done_bytes + in_file.min(*bytes))),
            _ => programs::command(program).args(&step[1..]).status(),
        };
        let status = ran.map_err(|err| format!("{}: {err}", step[0]))?;
        if !status.success() {
            return Err(format!("`{}` failed ({status})", step.join(" ")));
        }
        done_bytes += size.map_or(0, |(_, bytes)| *bytes);
        say(n + 1, done_bytes);
    }
    Ok(())
}

fn cmd_whats_new(args: &Args) -> Result<(), String> {
    let usage = "whats-new validate <changelog.json> | whats-new render <changelog.json> --version <vX.Y.Z> | whats-new sign <changelog.json> --channel <channel> (--key <f> | --test-key <name>)";
    let path = args.words.get(2).ok_or(usage)?;
    let (feed, bytes) = read_feed(path)?;
    match args.words.get(1).map(String::as_str) {
        Some("validate") => {
            let versions: Vec<&str> = feed.releases.iter().map(|r| r.version.as_str()).collect();
            println!("{}", json!({ "ok": true, "channel": feed.channel, "releases": versions, "bytes": bytes, "most_bytes": WHATS_NEW_MOST }));
            Ok(())
        }
        Some("render") => {
            print!("{}", feed.render_markdown(args.need("version")?).map_err(|e| e.to_string())?);
            Ok(())
        }
        Some("sign") => {
            // Signed by the feed's own channel's key, under its own namespace.
            let channel = args.one("channel").unwrap_or(keys::STABLE_CHANNEL);
            if feed.channel != channel {
                return Err(format!("{path} is the `{}` channel's What's New, not `{channel}`'s", feed.channel));
            }
            let root = root_of(args, channel)?;
            let file = Path::new(path);
            let sig = sign_file(args, file, WHATS_NEW_NAMESPACE, channel)?;
            let state = TrustState::with_channel_root(channel, root).map_err(fail)?;
            state.verify_whats_new(channel, &read(file)?, &[sig]).map_err(|e| format!("the signed What's New does not verify under the {channel} root: {e}"))?;
            println!("{}", json!({ "ok": true, "channel": channel, "sig": format!("{path}.sig") }));
            Ok(())
        }
        _ => Err(usage.into()),
    }
}

/// A GitHub Release's body, as `publish` writes it, for CI's draft: the
/// Download & Install block from the files `sums` listed, then the
/// version's What's New when `--whats-new` is given.
fn cmd_github_notes(args: &Args) -> Result<(), String> {
    let version = args.words.get(1).ok_or("github-notes <vX.Y.Z> --dist <dir> [--repo <owner/name>] [--whats-new <changelog.json>]")?.trim_start_matches('v').to_owned();
    let dist = PathBuf::from(args.need("dist")?);
    let repo = args.one("repo").unwrap_or(DEFAULT_REPO);
    let sums = String::from_utf8(read(&dist.join("SHA256SUMS"))?).map_err(|_| "SHA256SUMS is not text".to_owned())?;
    let names: Vec<String> = parse_sums(&sums)?.into_iter().map(|(_, name)| name).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let whats_new = match args.one("whats-new") {
        Some(path) => Some(read_feed(path)?.0.render_markdown(&version).map_err(|e| format!("{path}: {e}"))?),
        None => None,
    };
    print!("{}", render_github_release_notes(repo, &version, &names, whats_new.as_deref()).map_err(|e| e.to_string())?);
    Ok(())
}

/// Says which keys of `root` can sign releases and never a Sigstore root.
fn warn_of_no_device(root: &Root) {
    let unsaid = root.without_a_device();
    if !unsaid.is_empty() {
        eprintln!("pill-release: warning: this root does not say which YubiKey holds {}: a Sigstore root signed with one is refused. Give each its `device` (--device), the same for every key of one YubiKey", unsaid.join(", "));
    }
}

fn cmd_root(args: &Args) -> Result<(), String> {
    match args.words.get(1).map(String::as_str) {
        Some("test") => {
            print!("{}", test::root().to_json());
            Ok(())
        }
        Some("new") => {
            let (mut keys_out, devices) = (Vec::new(), args.all("device"));
            if !devices.is_empty() && devices.len() != args.all("key").len() {
                return Err("--device is given once for each --key, in their order: the YubiKey that holds it".into());
            }
            for (i, path) in args.all("key").iter().enumerate() {
                let text = String::from_utf8_lossy(&read(Path::new(path))?).into_owned();
                let key = PublicKey::parse_openssh(&text).map_err(|e| e.to_string())?;
                let id = text.split_whitespace().nth(2).map(str::to_owned).unwrap_or_else(|| format!("key-{}", i + 1));
                keys_out.push(RootKey { id, key: key.to_openssh(), require_uv: args.on("require-uv"), device: devices.get(i).cloned() });
            }
            let threshold: u32 = args.one("threshold").unwrap_or("1").parse().map_err(|_| "--threshold is a number")?;
            let root = Root { schema: ROOT_SCHEMA, root_version: 1, threshold, keys: keys_out, revoked: Vec::new(), test: false };
            Root::parse(root.to_json().as_bytes()).map_err(|e| e.to_string())?;
            warn_of_no_device(&root);
            print!("{}", root.to_json());
            Ok(())
        }
        Some("no-test-keys") => {
            let channel = args.one("channel").unwrap_or(keys::STABLE_CHANNEL);
            let root = root_of(args, channel)?;
            if root.test || test::names_a_published_key(&root) {
                return Err(format!("the {channel} root names a published test key: anyone can sign as it"));
            }
            println!("{}", json!({ "ok": true, "channel": channel, "keys": root.keys.len() }));
            Ok(())
        }
        Some("sign") => {
            let path = PathBuf::from(args.words.get(2).ok_or("root sign <root.json>")?);
            let (root, channel) = (Root::parse(&read(&path)?).map_err(|e| e.to_string())?, args.one("channel").unwrap_or(keys::STABLE_CHANNEL));
            if channel == keys::STABLE_CHANNEL && !root.test {
                warn_of_no_device(&root);
            }
            let sig = sign_file(args, &path, ROOT_NAMESPACE, channel)?;
            print!("{sig}");
            Ok(())
        }
        Some("as-committed") => {
            // What this very build pins, however it was made: one given a root
            // at compile time (`PILL_RELEASE_ROOT_JSON` and its like) pins
            // another than the source it says it is of.
            let keys_dir = PathBuf::from(args.words.get(2).ok_or("root as-committed <keys dir>")?);
            for (name, channel) in [("root.json", keys::STABLE_CHANNEL), ("redpill-root.json", keys::REDPILL_CHANNEL)] {
                if keys::pinned_root_for(channel).map_err(fail)? != Root::parse(&read(&keys_dir.join(name))?).map_err(fail)? {
                    return Err(format!("the {channel} root this build pins is not {name}'s"));
                }
            }
            if SigstoreRoot::pinned() != SigstoreRoot::parse(&read(&keys_dir.join(ROOT_UPDATE))?).map_err(fail)? {
                return Err(format!("the Sigstore root this build pins is not {ROOT_UPDATE}'s"));
            }
            println!("{}", json!({ "ok": true }));
            Ok(())
        }
        _ => Err("root test | root new --key <a.pub> --device <a> --key <b.pub> --device <b> | root sign <root.json> | root no-test-keys | root as-committed <keys dir>".into()),
    }
}

/// Says what the Sigstore root at `path` changes of the one this build pins,
/// signs it with one YubiKey, and adds that to the signatures of it already in
/// `<path>.sig`: an install takes it once two different YubiKeys have signed.
fn sign_sigstore_root(args: &Args, path: &Path) -> Result<(), String> {
    // One this build cannot check a bundle with, or that an install would
    // refuse, or not fetch whole, is never signed.
    let bytes = read_as_fetched(path)?;
    let root = SigstoreRoot::parse(&bytes).map_err(fail)?;
    let pinned = SigstoreRoot::pinned();
    let (new, old) = (root.describe(), pinned.describe());
    eprintln!("{}, beside the Sigstore root this build pins (+ new, - gone):", path.display());
    for line in &new {
        eprintln!("{} {line}", if old.contains(line) { ' ' } else { '+' });
    }
    for line in old.iter().filter(|line| !new.contains(line)) {
        eprintln!("- {line}");
    }
    let skipped = root.skipped_unreadable();
    if skipped > 0 {
        eprintln!("pill-release: warning: {} names {skipped} of its logs and authorities in a way this build does not read (`skipped` above). They are passed over here, but a later build may read them, and trust them: do not sign it unless Sigstore's own root has every one", path.display());
    }
    let looser = root.loosens(&pinned);
    if !root.test && !looser.is_empty() {
        return Err(format!("not signed: every install refuses a Sigstore root that changes more than Sigstore's keys: {}", looser.join("; ")));
    }
    // Nor one under a version that is taken: installs that have it would pass
    // this one over, and nothing publishes it.
    let (version, held) = (root.sigstore_version, pinned.sigstore_version);
    if !root.test && (version < held || version == held && !SigstoreRoot::is_pinned(&bytes)) {
        return Err(format!("not signed: {} says it is version {version}, and is not the Sigstore root {held} this build pins: raise its `sigstore_version` above {held}", path.display()));
    }
    let release = root_of(args, keys::STABLE_CHANNEL)?;
    let sig_path = PathBuf::from(format!("{}.sig", path.display()));
    let held = if sig_path.exists() { signatures_in(&sig_path)? } else { Vec::new() };
    // Signed as it was shown, in a copy: the signatures there are, are not
    // lost to one that fails.
    let copy = PathBuf::from(format!("{}.signing", path.display()));
    trust::write_atomic(&copy, &bytes).map_err(fail)?;
    let made = sign_file(args, &copy, SIGSTORE_ROOT_NAMESPACE, keys::STABLE_CHANNEL);
    for left in [copy.clone(), PathBuf::from(format!("{}.sig", copy.display()))] {
        let _ = std::fs::remove_file(left);
    }
    let made = made?;
    let (by, with_pin) = release.signer_and_pin(&bytes, SIGSTORE_ROOT_NAMESPACE, &made).map_err(|err| format!("not kept: {}", fail(err)))?;
    // Those of these very bytes, each key's once, and this key's the one just
    // made, unless only the one there was made with its PIN: by the keys trusted
    // still, and by any this root does not name, for an install that holds an
    // older one may have only those to go by.
    let others = held.into_iter().filter(|sig| release.signer_and_pin(&bytes, SIGSTORE_ROOT_NAMESPACE, sig).map_or(true, |(key, pin)| key.id != by.id || pin && !with_pin));
    let all: Vec<String> = others.chain([made]).collect();
    let signatures = slsa::kept_signatures(&release, &bytes, &all);
    let mut said = BTreeSet::new();
    // The same one twice is one.
    for sig in all.iter().filter(|sig| said.insert(*sig)) {
        let file = sig_path.display();
        // The key that made it, where this root does not name it; or why it is
        // good for nothing.
        let unnamed = match release.signer(&bytes, SIGSTORE_ROOT_NAMESPACE, sig) {
            Ok(_) => Ok(None),
            Err(Error::UnknownKey(_)) => release.unnamed_signer(&bytes, SIGSTORE_ROOT_NAMESPACE, sig).map(|(key, _)| Some(key)),
            Err(err) => Err(err),
        };
        match (unnamed, signatures.contains(sig)) {
            (Err(err), _) => eprintln!("pill-release: a signature in {file} is dropped: {}", fail(err)),
            (Ok(_), false) => eprintln!("pill-release: a signature in {file} is dropped: its key has another there, or there are more than an install keeps"),
            (Ok(Some(key)), true) => eprintln!("pill-release: a signature in {file} by {key}, a key this release root does not name, is preserved for older installs that may know it: it counts for nothing here"),
            (Ok(None), true) => {}
        }
    }
    let signed_by: Vec<&str> = signatures.iter().filter_map(|sig| release.signer(&bytes, SIGSTORE_ROOT_NAMESPACE, sig).ok()).map(|key| key.id.as_str()).collect();
    trust::write_atomic(&sig_path, signatures.concat().as_bytes()).map_err(fail)?;
    let taken = TrustState::with_root(release.clone()).advance_sigstore(&bytes, &signatures);
    if let Err(err) = &taken {
        eprintln!("pill-release: no install takes it yet: {err}");
    }
    println!("{}", json!({ "ok": true, "sigstore_version": root.sigstore_version, "signed_by": signed_by, "complete": taken.is_ok(), "skipped_unreadable": skipped }));
    Ok(())
}

/// Takes the signed Sigstore roots at `files`, in turn, into the trust state an
/// install keeps at `--state`, each held to all an update holds one to: for an
/// install too far behind ([`slsa::MOST_AHEAD`]) to take the newest at once.
/// All of them or none: the file is written once, when every one has passed.
///
/// The release root in the file is what a manifest is checked against too, so
/// `--root`, which nobody signed, never puts another there: it may only be the
/// one the file holds. With none given, the one this build pins takes the place
/// of an older one, as at the start of any build that pins it.
fn adopt_sigstore_roots(args: &Args, files: &[String]) -> Result<(), String> {
    let state_path = PathBuf::from(args.need("state")?);
    let kept = saved_state(&state_path)?;
    let given = root_of(args, keys::STABLE_CHANNEL)?;
    only_the_root_held(args, &given, keys::STABLE_CHANNEL, &state_path, kept.as_ref())?;
    if kept.is_none() {
        eprintln!("pill-release: {} is not there yet: an install that has taken no update has none, so check the folder is right", state_path.display());
    }
    let mut state = TrustState::load_channel_with(&state_path, keys::STABLE_CHANNEL, &given).map_err(fail)?;
    // Made to agree with the release root pinned here, as a build that pins it
    // does at its next start: said below, for here another program does it.
    let other_root = kept.as_ref().is_some_and(|kept| kept.root != state.root);
    let from = state.sigstore_root().sigstore_version;
    let mut taken = Vec::new();
    for file in files {
        let held = state.sigstore_root().sigstore_version;
        let adopted = adopt_sigstore_root(&mut state, Path::new(file)).map_err(|err| format!("{err}\n{} is as it was", state_path.display()))?;
        let version = adopted.root.sigstore_version;
        if adopted.taken {
            taken.push(version);
        } else {
            eprintln!("pill-release: {file} is version {version}, and {held} is held: passed over");
        }
    }
    // Held only because this program pins it, and the install may not.
    if state.sigstore.is_none() {
        return Err(format!("nothing to keep in {}: this pill-release pins Sigstore root {from} itself, and none of these is later. Use the pill-release of the version the install runs, or install a newer release over it", state_path.display()));
    }
    if !taken.is_empty() {
        state.save(&state_path).map_err(fail)?;
        if other_root {
            eprintln!("pill-release: warning: {} now holds release root {}, which this pill-release pins, in place of the one it had", state_path.display(), state.root.root_version);
        }
    }
    println!("{}", json!({ "ok": true, "from": from, "sigstore_version": state.sigstore_root().sigstore_version, "taken": taken }));
    Ok(())
}

fn cmd_sigstore_root(args: &Args) -> Result<(), String> {
    let usage = "sigstore-root show | sigstore-root sign <f> (--key <handle> | --test-key <name>) | sigstore-root verify <f> | sigstore-root adopt <f>... --state <release-trust.json>";
    let said = |root: &SigstoreRoot| {
        let instances: Vec<&str> = root.instances.iter().map(|i| i.id.as_str()).collect();
        println!("{}", json!({ "ok": true, "sigstore_version": root.sigstore_version, "repository": root.builder.repository, "workflow": root.builder.workflow, "instances": instances }));
        Ok(())
    };
    let file = || args.words.get(2).map(PathBuf::from).ok_or(usage);
    match args.words.get(1).map(String::as_str) {
        Some("show") => said(&SigstoreRoot::pinned()),
        Some("sign") => sign_sigstore_root(args, &file()?),
        Some("verify") => {
            let mut state = TrustState::with_root(root_of(args, keys::STABLE_CHANNEL)?);
            said(&adopt_sigstore_root(&mut state, &file()?)?.root)
        }
        Some("adopt") => {
            file()?;
            adopt_sigstore_roots(args, &args.words[2..])
        }
        _ => Err(usage.into()),
    }
}

fn run() -> Result<(), String> {
    // `--version` alone, before `--version <v>` (a valued option) is read.
    if matches!(std::env::args().nth(1).as_deref(), Some("--version" | "-V")) && std::env::args().count() == 2 {
        println!("pill-release {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let args = Args::parse(std::env::args().skip(1))?;
    match args.words.first().map(String::as_str) {
        Some("sums") => cmd_sums(&args),
        Some("sign") => cmd_sign(&args),
        Some("verify") => cmd_verify(&args),
        Some("publish") => cmd_publish(&args),
        Some("installers") => cmd_installers(&args),
        Some("whats-new") => cmd_whats_new(&args),
        Some("github-notes") => cmd_github_notes(&args),
        Some("root") => cmd_root(&args),
        Some("sigstore-root") => cmd_sigstore_root(&args),
        Some("allowed-signers") => {
            print!("{}", root_of(&args, args.one("channel").unwrap_or(keys::STABLE_CHANNEL))?.allowed_signers("pill-release"));
            Ok(())
        }
        Some("webauthn-keys") => {
            print!("{}", root_of(&args, args.one("channel").unwrap_or(keys::STABLE_CHANNEL))?.webauthn_keys().map_err(fail)?);
            Ok(())
        }
        Some("--version") | Some("version") => {
            println!("pill-release {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => Err("pill-release sums | sign | verify | publish | installers | whats-new | github-notes | root | allowed-signers | webauthn-keys (see the source's header)".into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("pill-release: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_default_protocol_range_is_pill_protos() {
        use super::ProtocolRange;
        let of = |text: &str| ProtocolRange::from_wire_source(text).map(|r| (r.min, r.max));
        of(super::WIRE_SOURCE).unwrap();
        let (min, max) = ("pub const WIRE_MIN_VERSION: u32 = 2;\n", "pub const WIRE_VERSION: u32 = 3; // newest\n");
        assert_eq!(of(&format!("{max}{min}")).unwrap(), (2, 3));
        for bad in [String::new(), min.into(), max.into(), format!("{min}{max}{max}"), min.replace("= 2", "= 4") + max, min.replace("= 2", "= 0") + max, min.replace("= 2", "= x") + max] {
            assert!(of(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn how_far_aws_is_is_read_from_what_it_says() {
        use super::aws_completed;
        for (line, bytes) in [
            ("Completed 1 Byte/512 Bytes (1.2 KiB/s) with 1 file(s) remaining", 1),
            ("Completed 512 Bytes/512 Bytes (1.2 KiB/s) with 1 file(s) remaining   ", 512),
            ("Completed 256.0 KiB/1.5 MiB (1.2 MiB/s) with 1 file(s) remaining", 262_144),
            ("Completed 1.5 MiB/~6.8 GiB (9 MiB/s) with ~2 file(s) remaining (calculating...)", 1_572_864),
            ("Completed 2.0 GiB/6.8 GiB (9 MiB/s) with 1 file(s) remaining", 2_147_483_648),
            ("Completed 5 B/9 B", 5),
            ("Completed 2 KB/3 MB", 2_000),
            ("Completed 2.5 MB/3 GB", 2_500_000),
            ("Completed 1.2 GB/3 GB", 1_200_000_000),
        ] {
            assert_eq!(aws_completed(line), Some(bytes), "{line}");
        }
        for line in ["", "Completed", "Completed 1 file(s) with 2 file(s) remaining", "Completed x MiB/3 MiB", "Completed 1 MiB/much", "Completed 1 furlong/2 MiB", "Completed -1 MiB/2 MiB", "Completed NaN MiB/2 MiB", "upload: a to s3://b/a", "upload failed: a to s3://b/a Completed 1 MiB/2 MiB"] {
            assert_eq!(aws_completed(line), None, "{line}");
        }
    }

    #[test]
    fn what_aws_says_is_passed_on_but_for_how_far_it_is() {
        let (send, seen) = std::sync::mpsc::channel();
        let mut out = Vec::new();
        super::pass_on(&b"warning: slow\nCompleted 1.0 KiB/2.0 KiB (1 KiB/s) with 1 file(s) remaining\rCompleted 2.0 KiB/2.0 KiB (1 KiB/s) with 1 file(s) remaining\r      \nupload: a to s3://b/a\ncut short"[..], &mut out, &send);
        drop(send);
        assert_eq!(seen.iter().collect::<Vec<_>>(), [1024, 2048]);
        assert_eq!(String::from_utf8(out).unwrap(), "warning: slow\nupload: a to s3://b/a\ncut short");
    }

    #[test]
    fn a_line_with_no_end_is_passed_on_whole() {
        let (send, seen) = std::sync::mpsc::channel();
        let (long, mut out) = (vec![b'x'; 3 * super::LINE + 7], Vec::new());
        super::pass_on(&long[..], &mut out, &send);
        drop(send);
        assert!(out == long && seen.iter().next().is_none());
    }

    #[test]
    fn a_step_is_named_for_what_it_publishes() {
        let file = std::env::temp_dir().join(format!("pill-release-step-{}", std::process::id()));
        std::fs::write(&file, "12345").unwrap();
        let path = file.display().to_string();
        let of = |step: &[&str]| super::step_progress(&step.iter().map(|w| w.to_string()).collect::<Vec<_>>(), "b");
        assert_eq!(of(&["aws", "s3", "cp", &path, "s3://b/v1.2.3/Pill.dmg", "--endpoint-url", "x"]), ("Pill.dmg".into(), 5));
        assert_eq!(of(&["aws", "s3", "cp", &path, "s3://b/channels/stable.json"]), ("channels/stable.json".into(), 5));
        assert_eq!(of(&["aws", "s3", "cp", &path, "s3://b/channels/stable/install.sh"]), ("channels/stable/install.sh".into(), 5));
        assert_eq!(of(&["gh", "release", "upload", "v1.2.3"]), ("GitHub release assets".into(), 0));
        assert_eq!(of(&["gh", "release", "edit", "v1.2.3"]), ("Publish GitHub release".into(), 0));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_guest_image_and_its_sources_are_artifacts_of_their_own_kind() {
        let kind = |name: &str| super::classify(name, "1.2.3").map(|(k, o, a)| format!("{k} {o} {a}"));
        assert_eq!(kind("pill-vm-image-v1.2.3-linux-aarch64.tar.gz").as_deref(), Some("vm-image linux aarch64"));
        assert_eq!(kind("pill-vm-image-v1.2.3-linux-x86_64.tar.gz").as_deref(), Some("vm-image linux x86_64"));
        assert_eq!(kind("pill-vm-source-v1.2.3-linux-x86_64.json").as_deref(), Some("vm-source linux x86_64"));
        assert_eq!(kind("pill-vm-gpl-sources-v1.2.3-linux-x86_64.tar").as_deref(), Some("vm-gpl-sources linux x86_64"));
        assert_eq!(kind("pill-v1.2.3-linux-x86_64.tar.gz").as_deref(), Some("cli linux x86_64"));
        assert_eq!(kind("pill-vm-image-v1.2.4-linux-x86_64.tar.gz"), None);
    }

    #[test]
    fn the_web_ui_bundle_is_one_artifact_for_every_system() {
        let kind = |name: &str| super::classify(name, "1.2.3").map(|(k, o, a)| format!("{k} {o} {a}"));
        assert_eq!(kind("pill-web-ui-v1.2.3.zip").as_deref(), Some("web-ui any any"));
        // Another version's, another form's, and one that names a system are not it.
        for name in ["pill-web-ui-v1.2.4.zip", "pill-web-ui-v1.2.3.tar.gz", "pill-web-ui-v1.2.3-linux-x86_64.zip", "pill-web-ui-1.2.3.zip", "x-pill-web-ui-v1.2.3.zip"] {
            assert_eq!(kind(name), None, "{name}");
        }
        assert_eq!(super::classify("pill-web-ui-v1.2.3-redpill.4.zip", "1.2.3-redpill.4").map(|c| c.0).as_deref(), Some("web-ui"));
    }

    #[test]
    fn each_desktop_installer_is_an_installer_for_its_os_and_arch() {
        let kind = |name: &str| super::classify(name, "1.2.3").map(|(k, o, a)| format!("{k} {o} {a}"));
        assert_eq!(kind("Pill-v1.2.3-macos-universal.dmg").as_deref(), Some("installer macos universal"));
        for arch in ["x86_64", "aarch64"] {
            for ext in ["deb", "rpm", "AppImage"] {
                let name = format!("Pill-v1.2.3-linux-{arch}.{ext}");
                assert_eq!(kind(&name), Some(format!("installer linux {arch}")), "{name}");
            }
            let shell = format!("pill-desktop-v1.2.3-linux-{arch}.tar.gz");
            assert_eq!(kind(&shell), Some(format!("desktop linux {arch}")), "{shell}");
        }
        assert_eq!(kind("pill-desktop-v1.2.3-macos-universal.tar.gz").as_deref(), Some("desktop macos universal"));
        // Windows' installer is what its app updates itself with; no other `.exe` is a release's.
        assert_eq!(kind("pill-desktop-v1.2.3-windows-x86_64.exe").as_deref(), Some("desktop windows x86_64"));
        assert_eq!(kind("pill-v1.2.3-windows-x86_64.tar.gz").as_deref(), Some("cli windows x86_64"));
        for name in ["pill-v1.2.3-windows-x86_64.exe", "Pill-v1.2.3-windows-x86_64.exe", "pill-v1.2.3-windows-x86_64.sums", "pill-desktop-v1.2.3-linux-x86_64.exe", "pill-desktop-v1.2.3-Windows-x86_64.exe", "pill-v1.2.3-WINDOWS-x86_64.tar.gz"] {
            assert_eq!(kind(name), None, "{name}");
        }
        // Another version's, and a kind of file no release has, are not taken.
        assert_eq!(kind("Pill-v1.2.4-linux-x86_64.rpm"), None);
        assert_eq!(kind("Pill-v1.2.3-linux-x86_64.snap"), None);
    }

    #[test]
    fn every_release_url_names_the_one_repo() {
        let github = format!("https://github.com/{}/releases", super::DEFAULT_REPO);
        let sources = [
            ("pill/scripts/install.sh", include_str!("../../../../scripts/install.sh")),
            ("pill/scripts/install.ps1", include_str!("../../../../scripts/install.ps1")),
            ("pill/crates/hub/src/release.rs", include_str!("../../../hub/src/release.rs")),
        ];
        // Split so this file does not name the old repo itself.
        let stale = ["pill", "-dev/pill"].concat();
        for (path, text) in sources {
            assert!(text.contains(&github), "{path} does not fetch from {github}");
            assert!(!text.contains(&stale), "{path} still names {stale}");
        }
    }
}
