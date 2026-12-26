//! `pill-release`: the maintainer's side of a release.
//!
//! ```text
//! pill-release sums --dist <dir>                     writes <dir>/SHA256SUMS
//! pill-release sign <vX.Y.Z> --dist <dir> --seq <n>  checks CI's SHA256SUMS and SLSA attestations, writes
//!     [--key <yubikey handle> | --test-key <name>]   manifest.json and signs it on the YubiKey (touch + PIN)
//!     [--channel stable|redpill] [--expires-days 30] [--commit <sha>]
//!     [--notes <text> | --notes-file <f> | --whats-new <changelog.json>]
//!     [--base-url https://releases.pill.dev] [--repo pill-tech/pill] [--protocol 1..1]
//!     [--min-node-version <v>] [--min-native-version <v>] [--schema-version <n>] [--now <unix>] [--no-attestation] [--github-release]
//!     [--interrupts-threads | --no-interrupts-threads] [--node-version <v>] [--node-manifest <f> [--node-seq <n>]]
//!     [--deny-self-hosted-runners]
//! pill-release sign <vX.Y.Z> --dist <dir> --seq <n> --commit <sha> --unsigned …
//!     the same checks and the same manifest.json, left for `pill-release-sign` to have signed in a browser
//! pill-release verify --manifest <f> --sig <f> [--sig <f>] [--root <f>] [--state <f>] [--channel stable|redpill]
//!     [--current <v>] [--allow-downgrade] [--artifact <file>] [--now <unix>] [--accept]
//!     [--slsa [--repo pill-tech/pill] [--signer-workflow <repo>/.github/workflows/release.yml]
//!      [--source-digest <sha>] [--deny-self-hosted-runners] [--bundle <slsa-provenance.sigstore.json>]]
//! pill-release publish <vX.Y.Z> --dist <dir> [--repo pill-tech/pill] [--bucket releases-pill-dev]
//!     (--whats-new <changelog.json> [--whats-new-sig <f>] | --no-whats-new) [--github-release] [--dry-run]
//!     [--deny-self-hosted-runners]
//! pill-release whats-new validate <changelog.json>
//! pill-release whats-new render <changelog.json> --version <vX.Y.Z>   the release's notes, in Markdown
//! pill-release whats-new sign <changelog.json> [--channel stable] (--key <f> | --test-key <name>) [--root <f>]
//! pill-release github-notes <vX.Y.Z> --dist <dir> [--repo pill-tech/pill] [--whats-new <changelog.json>]
//!     a GitHub Release's body: Download & Install (the files in <dir>/SHA256SUMS), then the What's New
//! pill-release root test | root new --key <a.pub> --key <b.pub> [--threshold 1] [--require-uv]
//! pill-release root sign <root.json> (--key <handle> | --test-key <name>)
//! pill-release root no-test-keys [--root <f>] [--channel stable]   fails when the root names a published test key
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
//! Every release ships its What's New: `sign --whats-new` puts the release's
//! notes in the manifest and signs the feed (`<changelog.json>.sig`, under
//! `pill-whats-new`, by the channel's key); `publish` needs `--whats-new`
//! with an entry for the version and that signature, checks it as a hub
//! will, uploads both beside the channel file, and gives a GitHub Release
//! the notes as its body, below a Download & Install block linking the
//! release's own installers (`pill_release::github_notes`; the feed itself
//! stays What's New alone). `--no-whats-new` is the explicit way round it.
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
//! always catch up (pill/docs/distribution.md, "Hub-only releases").
//!
//! No private key is read by this program. `--key` names an SSH key file,
//! usually a YubiKey's key handle (`ssh-keygen -K`): `ssh-keygen -Y sign`
//! does the signing, on the YubiKey, and asks for the touch and the PIN.
//! That `ssh-keygen` is `PILL_SSH_KEYGEN`, else on macOS Homebrew's
//! (`/opt/homebrew/bin`, then `/usr/local/bin`: Apple's has no FIDO2), else
//! the one on `PATH` ([`pill_release::keygen`]).
//! `--test-key` signs with one of the published test keys, for the tests
//! and the e2e alone; `publish` refuses anything signed under a test root.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use pill_release::github_notes::render_github_release_notes;
use pill_release::keygen;
use pill_release::keys::{self, test};
use pill_release::manifest::{is_native_version, web_ui_name, Artifact, Manifest, ProtocolRange, MANIFEST_SCHEMA, WEB_UI_KIND};
use pill_release::root::{Root, RootKey, ROOT_NAMESPACE, ROOT_SCHEMA};
use pill_release::sshsig::{sign_ed25519, PublicKey};
use pill_release::trust::{self, sha256_file, Check, TrustState};
use pill_release::{Error, Version, WhatsNewFeed, MANIFEST_NAMESPACE, WHATS_NEW_NAMESPACE};
use serde_json::json;

/// The GitHub repository releases are built, attested and published in.
const DEFAULT_REPO: &str = "pill-tech/pill";

const VALUED: &[&str] = &[
    "dist", "seq", "key", "test-key", "channel", "expires-days", "commit", "notes-file", "base-url", "repo", "protocol",
    "min-node-version", "min-native-version", "schema-version", "now", "manifest", "sig", "root", "state", "current", "artifact", "bucket", "threshold",
    "notes", "whats-new", "whats-new-sig", "version", "node-version", "node-manifest", "node-seq",
    "signer-workflow", "source-digest", "bundle",
];

/// The options that take no value. Any other is refused: a check asked for
/// by a name mistyped is never one passed over.
const SWITCHES: &[&str] = &[
    "accept", "allow-downgrade", "deny-self-hosted-runners", "dry-run", "github-release", "interrupts-threads", "no-attestation",
    "no-interrupts-threads", "no-whats-new", "require-uv", "slsa", "unsigned",
];

/// The re-signed manifest of the older node build a hub-only release names,
/// in the release's folder: `v<version>/node-manifest.json` once published.
const NODE_MANIFEST: &str = "node-manifest.json";

/// The Sigstore bundle of the release's SLSA provenance, which `release.yml`
/// attaches: one attestation of `SHA256SUMS` and every file it lists.
const SLSA_BUNDLE: &str = "slsa-provenance.sigstore.json";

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

/// A What's New feed from a file, checked whole and of `channel`.
fn whats_new_of(path: &str, channel: &str) -> Result<WhatsNewFeed, String> {
    let feed = WhatsNewFeed::parse(&read(Path::new(path))?).map_err(|e| format!("{path}: {e}"))?;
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
    let needed = if redpill { "--key (the Redpill signing key's file) or --test-key is needed" } else { "--key (the YubiKey's key handle) or --test-key is needed" };
    let key = args.one("key").ok_or(needed)?;
    let _ = std::fs::remove_file(&sig_path);
    let program = keygen::ssh_keygen();
    if redpill {
        eprintln!("pill-release: signing with {} and the Redpill signing key", program.display());
    } else {
        eprintln!("pill-release: signing with {}; touch the YubiKey and give its PIN when asked", program.display());
    }
    let ran = Command::new(&program).args(["-Y", "sign", "-f", key, "-n", namespace]).arg(file).status();
    let failed = match ran {
        Ok(status) if status.success() => None,
        Ok(status) => Some(format!("{} -Y sign failed ({status})", program.display())),
        Err(err) => Some(format!("{}: {err}", program.display())),
    };
    if let Some(failed) = failed {
        let path = std::env::var_os("PATH");
        // The hint is of FIDO2 (YubiKeys), nothing a Redpill key needs.
        let hint = if redpill { None } else { keygen::failure_hint(&program, cfg!(target_os = "macos"), path.as_deref(), Path::is_file) };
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
        let mut verify = Command::new("gh");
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
    let (os, arch) = target.split_once('-')?;
    let kind = match (prefix, ext) {
        ("pill", "tar.gz") | ("pill", "zip") => "cli",
        ("pill-desktop", "tar.gz") => "desktop",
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
        .filter(|n| n != "SHA256SUMS" && n != SLSA_BUNDLE && !n.starts_with("manifest.json") && !n.starts_with(NODE_MANIFEST) && !n.ends_with(".intoto.jsonl"))
        .collect();
    names.sort();
    let mut out = String::new();
    for name in names {
        out.push_str(&format!("{}  {name}\n", sha256_file(&dist.join(&name)).map_err(|e| e.to_string())?));
    }
    std::fs::write(dist.join("SHA256SUMS"), out).map_err(|err| err.to_string())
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

    // 1. CI's SHA256SUMS, each file checked against it.
    let sums = parse_sums(&String::from_utf8_lossy(&read(&dist.join("SHA256SUMS"))?))?;
    if sums.is_empty() {
        return Err("SHA256SUMS lists nothing".into());
    }
    // Built by this repository's release workflow, and with `--commit` from
    // that commit: the sums too, then, and the bundle the release ships must
    // say the same of them.
    let slsa = Slsa::of(args, given_commit);
    if attest {
        let sums_path = dist.join("SHA256SUMS");
        if slsa.commit.is_some() {
            slsa.check(&sums_path, "SHA256SUMS", None)?;
        }
        if let Some(bundle) = slsa_bundle(&dist) {
            slsa.check(&sums_path, "SHA256SUMS", Some(&bundle))?;
        }
    }
    let mut artifacts = Vec::new();
    for (hash, name) in &sums {
        let path = dist.join(name);
        let got = sha256_file(&path).map_err(|e| e.to_string())?;
        if &got != hash {
            return Err(format!("{name}: its SHA-256 is {got}, SHA256SUMS says {hash}"));
        }
        // 2. Its SLSA provenance: with `--unsigned`, every file's, since each
        // is published beside the ones the manifest names.
        let known = classify(name, &version);
        if unsigned || (known.is_some() && attest) {
            slsa.check(&path, name, None)?;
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
    // The oldest iOS or Android app the web UI runs in, when said.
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
/// less one): above the copy given and below the release's. A re-sign is a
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
    let mut state = match (&state_path, args.one("root")) {
        // The state kept, with `--root` for this channel alone: every other
        // channel's root (walked forward or not) stays as it was.
        (_, Some(_)) => match state_path.as_ref().and_then(|path| TrustState::load_channel_with(path, channel, &pinned).ok()) {
            Some(mut held) => {
                held.set_channel_root(channel, pinned).map_err(fail)?;
                held
            }
            None => TrustState::with_channel_root(channel, pinned).map_err(fail)?,
        },
        (Some(path), None) => TrustState::load_channel_with(path, channel, &pinned).map_err(fail)?,
        (None, None) => TrustState::with_channel_root(channel, pinned).map_err(fail)?,
    };
    let now: u64 = args.one("now").map(|n| n.parse().map_err(|_| "--now is unix seconds")).transpose()?.unwrap_or_else(now_secs);
    let check = Check { channel, now, current: args.one("current"), allow_downgrade: args.on("allow-downgrade") };
    let manifest = state.verify(&bytes, &sigs, &check).map_err(fail)?;
    let mut sha256 = None;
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
    let state = TrustState::with_channel_root(channel, root).map_err(fail)?;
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
        Some(path)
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
    if stable && !dry {
        let slsa = Slsa::of(args, Some(&manifest.commit));
        if let Some(sums) = &sums {
            slsa.check(sums, "SHA256SUMS", None)?;
            if let Some(bundle) = &bundle {
                slsa.check(sums, "SHA256SUMS", Some(bundle))?;
            }
        }
        for artifact in &manifest.artifacts {
            let path = dist.join(&artifact.name);
            trust::verify_file(&path, artifact).map_err(fail)?;
            slsa.check(&path, &artifact.name, None)?;
            if let Some(bundle) = &bundle {
                slsa.check(&path, &artifact.name, Some(bundle))?;
            }
        }
    }
    let tag = format!("v{version}");
    let mut steps: Vec<Vec<String>> = Vec::new();
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let manifest_file = dist.join("manifest.json").display().to_string();
    let sig_file = dist.join("manifest.json.sig").display().to_string();
    // A `redpill` release is internal: R2 alone, unless `--github-release`,
    // and then a pre-release that never becomes GitHub's Latest.
    let carried_files = node_manifest.as_ref().map(|path| (path.display().to_string(), format!("{}.sig", path.display())));
    if github {
        let mut upload = s(&["gh", "release", "upload", &tag, &manifest_file, &sig_file]);
        if let Some((file, sig)) = &carried_files {
            upload.extend([file.clone(), sig.clone()]);
        }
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
    // The channel's mirror last, once everything it names is in place.
    for (file, name) in [(&manifest_file, format!("channels/{channel}.json")), (&sig_file, format!("channels/{channel}.json.sig"))] {
        steps.push(s(&["aws", "s3", "cp", file, &format!("s3://{bucket}/{name}"), "--endpoint-url", &endpoint, "--cache-control", "public, max-age=60"]));
    }
    for step in &steps {
        println!("{}", step.join(" "));
        if dry {
            continue;
        }
        let status = Command::new(&step[0]).args(&step[1..]).status().map_err(|err| format!("{}: {err}", step[0]))?;
        if !status.success() {
            return Err(format!("`{}` failed ({status})", step.join(" ")));
        }
    }
    Ok(())
}

fn cmd_whats_new(args: &Args) -> Result<(), String> {
    let usage = "whats-new validate <changelog.json> | whats-new render <changelog.json> --version <vX.Y.Z> | whats-new sign <changelog.json> --channel <channel> (--key <f> | --test-key <name>)";
    let path = args.words.get(2).ok_or(usage)?;
    let feed = WhatsNewFeed::parse(&read(Path::new(path))?).map_err(|e| format!("{path}: {e}"))?;
    match args.words.get(1).map(String::as_str) {
        Some("validate") => {
            let versions: Vec<&str> = feed.releases.iter().map(|r| r.version.as_str()).collect();
            println!("{}", json!({ "ok": true, "channel": feed.channel, "releases": versions }));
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
        Some(path) => Some(WhatsNewFeed::parse(&read(Path::new(path))?).map_err(|e| format!("{path}: {e}"))?.render_markdown(&version).map_err(|e| format!("{path}: {e}"))?),
        None => None,
    };
    print!("{}", render_github_release_notes(repo, &version, &names, whats_new.as_deref()).map_err(|e| e.to_string())?);
    Ok(())
}

fn cmd_root(args: &Args) -> Result<(), String> {
    match args.words.get(1).map(String::as_str) {
        Some("test") => {
            print!("{}", test::root().to_json());
            Ok(())
        }
        Some("new") => {
            let mut keys_out = Vec::new();
            for (i, path) in args.all("key").iter().enumerate() {
                let text = String::from_utf8_lossy(&read(Path::new(path))?).into_owned();
                let key = PublicKey::parse_openssh(&text).map_err(|e| e.to_string())?;
                let id = text.split_whitespace().nth(2).map(str::to_owned).unwrap_or_else(|| format!("key-{}", i + 1));
                keys_out.push(RootKey { id, key: key.to_openssh(), require_uv: args.on("require-uv") });
            }
            let threshold: u32 = args.one("threshold").unwrap_or("1").parse().map_err(|_| "--threshold is a number")?;
            let root = Root { schema: ROOT_SCHEMA, root_version: 1, threshold, keys: keys_out, revoked: Vec::new(), test: false };
            Root::parse(root.to_json().as_bytes()).map_err(|e| e.to_string())?;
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
            Root::parse(&read(&path)?).map_err(|e| e.to_string())?;
            let sig = sign_file(args, &path, ROOT_NAMESPACE, args.one("channel").unwrap_or(keys::STABLE_CHANNEL))?;
            print!("{sig}");
            Ok(())
        }
        _ => Err("root test | root new --key <a.pub> --key <b.pub> | root sign <root.json> | root no-test-keys".into()),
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
        Some("whats-new") => cmd_whats_new(&args),
        Some("github-notes") => cmd_github_notes(&args),
        Some("root") => cmd_root(&args),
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
        _ => Err("pill-release sums | sign | verify | publish | whats-new | github-notes | root | allowed-signers | webauthn-keys (see the source's header)".into()),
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
