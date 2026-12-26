//! `pill-release` as a maintainer runs it, with the test keys: each
//! channel's versions, the What's New every release ships (signed, checked,
//! uploaded before the channel file, the GitHub Release's body), Redpill
//! on R2 alone unless asked, and never GitHub's Latest.

use std::path::{Path, PathBuf};
use std::process::Command;

use pill_release::keys::test;
use pill_release::root::{Root, RootKey};
use pill_release::trust::TrustState;
use pill_release::{WhatsNewFeed, WhatsNewItem, WhatsNewRelease};
use sha2::{Digest, Sha256};

struct Out {
    ok: bool,
    stdout: String,
    stderr: String,
}

fn pr(dir: &Path, args: &[&str]) -> Out {
    let out = Command::new(env!("CARGO_BIN_EXE_pill-release")).args(args).current_dir(dir).env_remove("R2_ENDPOINT").output().expect("pill-release runs");
    Out { ok: out.status.success(), stdout: String::from_utf8_lossy(&out.stdout).into_owned(), stderr: String::from_utf8_lossy(&out.stderr).into_owned() }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-release-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("dist")).unwrap();
    dir
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

/// The roots the test keys sign for: stable's two, Redpill's stand-in.
fn roots(dir: &Path) -> (String, String) {
    let stable = dir.join("stable-root.json");
    std::fs::write(&stable, test::root().to_json()).unwrap();
    let redpill = Root {
        schema: 1,
        root_version: 1,
        threshold: 1,
        keys: vec![RootKey { id: "test-redpill".into(), key: test::openssh(&test::redpill_primary()), require_uv: false }],
        revoked: vec![],
        test: true,
    };
    let red = dir.join("redpill-root.json");
    std::fs::write(&red, redpill.to_json()).unwrap();
    (s(&stable), s(&red))
}

fn feed(dir: &Path, channel: &str, version: &str) -> String {
    let feed = WhatsNewFeed {
        schema: 1,
        channel: channel.into(),
        releases: vec![WhatsNewRelease {
            version: version.into(),
            released_at: "2026-12-09".into(),
            title: "Smoother updates".into(),
            summary: "Updates arrive on their own & say what changed.".into(),
            highlights: vec![WhatsNewItem { id: "auto-updates".into(), title: "Updates on their own".into(), description: "No more checking by hand.".into() }],
            sections: vec![],
        }],
    };
    let path = dir.join(format!("{channel}.json"));
    std::fs::write(&path, feed.to_json()).unwrap();
    s(&path)
}

/// A dist folder with one CLI tarball of `version` and its SHA256SUMS.
fn dist(dir: &Path, version: &str) -> String {
    let d = dir.join("dist");
    std::fs::write(d.join(format!("pill-v{version}-linux-x86_64.tar.gz")), b"the tarball").unwrap();
    assert!(pr(dir, &["sums", "--dist", &s(&d)]).ok);
    s(&d)
}

fn sign(dir: &Path, version: &str, channel: &str, root: &str, key: &str, extra: &[&str]) -> Out {
    let d = s(&dir.join("dist"));
    let mut args = vec!["sign", version, "--dist", &d, "--seq", "1", "--test-key", key, "--root", root, "--no-attestation", "--protocol", "1..1", "--channel", channel];
    args.extend_from_slice(extra);
    pr(dir, &args)
}

fn publish(dir: &Path, version: &str, root: &str, extra: &[&str]) -> Out {
    let d = s(&dir.join("dist"));
    let mut args = vec!["publish", version, "--dist", &d, "--root", root, "--dry-run"];
    args.extend_from_slice(extra);
    pr(dir, &args)
}

fn line_of(out: &str, needle: &str) -> usize {
    out.lines().position(|l| l.contains(needle)).unwrap_or_else(|| panic!("no line with {needle:?} in:\n{out}"))
}

#[test]
fn a_version_is_of_its_channel_when_signed_and_published() {
    let dir = scratch("versions");
    let (stable, red) = roots(&dir);
    dist(&dir, "1.7.0-redpill.1");
    let out = sign(&dir, "v1.7.0-redpill.1", "stable", &stable, "primary", &[]);
    assert!(!out.ok && out.stderr.contains("names redpill"), "{}", out.stderr);
    dist(&dir, "1.7.0");
    let out = sign(&dir, "v1.7.0", "redpill", &red, "redpill-primary", &[]);
    assert!(!out.ok && out.stderr.contains("Redpill build"), "{}", out.stderr);
    for bad in ["v1.7.0-redpill.0", "v1.7.0-redpill", "v1.7", "v1.7.0-"] {
        let out = sign(&dir, bad, "redpill", &red, "redpill-primary", &[]);
        assert!(!out.ok, "{bad}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_redpill_release_goes_to_r2_alone_with_its_signed_whats_new() {
    let dir = scratch("redpill");
    let (_, red) = roots(&dir);
    let v = "1.7.0-redpill.1";
    dist(&dir, v);
    let feed = feed(&dir, "redpill", v);
    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &["--whats-new", &feed]);
    assert!(out.ok, "{}", out.stderr);
    // The manifest's notes are the release's What's New; no GitHub mirror.
    let manifest = pill_release::Manifest::parse(&std::fs::read(dir.join("dist/manifest.json")).unwrap()).unwrap();
    assert!(manifest.notes.starts_with("## Smoother updates\n\n_v1.7.0-redpill.1 — 2026-12-09_"), "{}", manifest.notes);
    assert!(manifest.artifacts.iter().all(|a| a.mirrors.is_empty()), "{:?}", manifest.artifacts);
    // The feed was signed beside it, by the channel's key, as a hub checks it.
    let sig = std::fs::read_to_string(format!("{feed}.sig")).unwrap();
    let state = TrustState::with_channel_root("redpill", Root::parse(&std::fs::read(&red).unwrap()).unwrap()).unwrap();
    assert_eq!(state.verify_whats_new("redpill", &std::fs::read(&feed).unwrap(), std::slice::from_ref(&sig)).unwrap().releases[0].version, v);
    // Never as a manifest: another namespace.
    assert!(state.verify(&std::fs::read(&feed).unwrap(), &[sig], &pill_release::Check { channel: "redpill", now: 0, current: None, allow_downgrade: false }).is_err());

    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed]);
    assert!(out.ok, "{}", out.stderr);
    assert!(!out.stdout.contains("gh release"), "R2 alone:\n{}", out.stdout);
    let feed_at = line_of(&out.stdout, "s3://releases-pill-dev/channels/redpill-whats-new.json ");
    let sig_at = line_of(&out.stdout, "s3://releases-pill-dev/channels/redpill-whats-new.json.sig");
    let channel_at = line_of(&out.stdout, "s3://releases-pill-dev/channels/redpill.json ");
    assert!(feed_at < channel_at && sig_at < channel_at, "the notes before the channel:\n{}", out.stdout);
    assert!(out.stdout.lines().nth(feed_at).unwrap().contains("public, max-age=60, must-revalidate"));
    assert!(out.stdout.lines().nth(sig_at).unwrap().contains("public, max-age=60, must-revalidate"));
    assert!(out.stdout.contains("s3://releases-pill-dev/v1.7.0-redpill.1/manifest.json"), "its own versioned path:\n{}", out.stdout);
    // Its sums where there are any; a folder without them is published too.
    assert!(line_of(&out.stdout, "s3://releases-pill-dev/v1.7.0-redpill.1/SHA256SUMS ") < channel_at, "{}", out.stdout);
    std::fs::remove_file(dir.join("dist/SHA256SUMS")).unwrap();
    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed]);
    assert!(out.ok && !out.stdout.contains("SHA256SUMS"), "{}\n{}", out.stdout, out.stderr);

    // A GitHub release asked of publish alone: the signed manifest says no.
    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed, "--github-release"]);
    assert!(!out.ok && out.stderr.contains("no GitHub mirror"), "{}", out.stderr);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_redpill_release_on_github_is_a_prerelease_never_latest_with_its_notes() {
    let dir = scratch("redpill-github");
    let (_, red) = roots(&dir);
    let v = "1.7.0-redpill.2";
    dist(&dir, v);
    let feed = feed(&dir, "redpill", v);
    assert!(sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &["--whats-new", &feed, "--github-release"]).ok);
    // Signed for GitHub, published without: refused the other way too.
    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed]);
    assert!(!out.ok && out.stderr.contains("names GitHub mirrors"), "{}", out.stderr);
    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed, "--github-release"]);
    assert!(out.ok, "{}", out.stderr);
    let edit = out.stdout.lines().find(|l| l.starts_with("gh release edit")).expect("a GitHub edit");
    assert!(edit.contains("--prerelease --latest=false"), "{edit}");
    assert!(edit.contains("--notes-file") && edit.contains("release-notes.md"), "{edit}");
    // A dry run only says what it would run: no notes file is left in dist.
    assert!(!dir.join("dist/release-notes.md").exists(), "a dry run writes nothing");
    let _ = std::fs::remove_dir_all(dir);
}

/// Stand-ins for `gh` and `aws` in `<dir>/bin`, for a publish that runs
/// its steps: each logs what it was asked to `<dir>/calls.log`, and `gh`
/// copies the `--notes-file` it is given to `<dir>/notes-seen.md` as it
/// reads it (failing if it is not there).
#[cfg(unix)]
fn stub_tools(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let (log, seen) = (s(&dir.join("calls.log")), s(&dir.join("notes-seen.md")));
    let gh = format!(
        "#!/bin/sh\necho \"gh $*\" >> '{log}'\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = --notes-file ]; then cp \"$2\" '{seen}' || exit 3; fi\n  shift\ndone\n"
    );
    let aws = format!("#!/bin/sh\necho \"aws $*\" >> '{log}'\n");
    for (name, script) in [("gh", gh), ("aws", aws)] {
        let path = bin.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    bin
}

#[cfg(unix)]
#[test]
fn a_published_github_release_writes_its_notes_before_gh_reads_them() {
    let dir = scratch("published-notes");
    // `publish` refuses a test root unless it is a dry run: the Redpill
    // test key in a root not marked as the test keys'.
    let root = Root {
        schema: 1,
        root_version: 1,
        threshold: 1,
        keys: vec![RootKey { id: "test-redpill".into(), key: test::openssh(&test::redpill_primary()), require_uv: false }],
        revoked: vec![],
        test: false,
    };
    let red = dir.join("redpill-real-root.json");
    std::fs::write(&red, root.to_json()).unwrap();
    let red = s(&red);
    let v = "1.7.0-redpill.4";
    dist(&dir, v);
    let feed = feed(&dir, "redpill", v);
    assert!(sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &["--whats-new", &feed, "--github-release"]).ok);
    let bin = stub_tools(&dir);
    let path = format!("{}:{}", s(&bin), std::env::var("PATH").unwrap_or_default());
    let d = s(&dir.join("dist"));
    let out = Command::new(env!("CARGO_BIN_EXE_pill-release"))
        .args(["publish", &format!("v{v}"), "--dist", &d, "--root", &red, "--whats-new", &feed, "--github-release"])
        .current_dir(&dir)
        .env("PATH", path)
        .env_remove("R2_ENDPOINT")
        .output()
        .expect("pill-release runs");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // Written in dist, and there when `gh release edit` read it.
    let notes = std::fs::read_to_string(dir.join("dist/release-notes.md")).expect("release-notes.md written");
    // Download & Install first, then the What's New below a rule.
    assert!(notes.starts_with("## Download & Install\n"), "{notes}");
    assert!(notes.contains("\n---\n\n## Smoother updates\n\n_v1.7.0-redpill.4 — 2026-12-09_"), "{notes}");
    assert!(notes.contains("https://github.com/pill-tech/pill/releases/download/v1.7.0-redpill.4/manifest.json.sig"), "{notes}");
    assert_eq!(std::fs::read_to_string(dir.join("notes-seen.md")).expect("gh was given the notes"), notes);
    let calls = std::fs::read_to_string(dir.join("calls.log")).unwrap();
    let edit = calls.lines().position(|l| l.starts_with("gh release edit") && l.contains("--notes-file")).expect("gh release edit ran");
    assert!(calls.lines().position(|l| l.starts_with("gh release upload")).is_some_and(|u| u < edit), "{calls}");
    assert!(calls.lines().position(|l| l.contains("channels/redpill.json ")).is_some_and(|c| c > edit), "{calls}");
    // Its sums go up, and no provenance is asked for: a Redpill build has none.
    assert!(calls.lines().any(|l| l.starts_with("aws ") && l.contains("/v1.7.0-redpill.4/SHA256SUMS ")) && !calls.contains("attestation"), "{calls}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_stable_release_on_github_carries_its_notes_and_stays_a_full_release() {
    let dir = scratch("stable");
    let (stable, _) = roots(&dir);
    dist(&dir, "1.7.0");
    let feed = feed(&dir, "stable", "1.7.0");
    let commit = "0123456789abcdef0123456789abcdef01234567";
    assert!(sign(&dir, "v1.7.0", "stable", &stable, "primary", &["--whats-new", &feed, "--commit", commit]).ok);
    let out = publish(&dir, "v1.7.0", &stable, &["--whats-new", &feed]);
    assert!(out.ok, "{}", out.stderr);
    let edit = out.stdout.lines().find(|l| l.starts_with("gh release edit")).expect("a GitHub edit");
    assert!(edit.contains("--notes-file") && !edit.contains("--prerelease") && !edit.contains("--latest"), "{edit}");
    assert!(line_of(&out.stdout, "--notes-file") < line_of(&out.stdout, "channels/stable.json "));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn github_notes_link_the_drafts_own_installers_above_its_whats_new() {
    let dir = scratch("github-notes");
    let d = dir.join("dist");
    for name in ["Pill-v1.0.0-macos-universal.dmg", "Pill-v1.0.0-linux-x86_64.deb", "Pill-v1.0.0-linux-aarch64.deb", "Pill-v1.0.0-linux-x86_64.AppImage", "pill-v1.0.0-linux-x86_64.tar.gz"] {
        std::fs::write(d.join(name), name.as_bytes()).unwrap();
    }
    assert!(pr(&dir, &["sums", "--dist", &s(&d)]).ok);
    let feed = feed(&dir, "stable", "1.0.0");
    let out = pr(&dir, &["github-notes", "v1.0.0", "--dist", &s(&d), "--whats-new", &feed]);
    assert!(out.ok, "{}", out.stderr);
    let body = out.stdout;
    let url = |name: &str| format!("https://github.com/pill-tech/pill/releases/download/v1.0.0/{name}");
    assert!(body.starts_with("## Download & Install\n\n### macOS\n"), "{body}");
    assert!(body.contains(&format!("({})", url("Pill-v1.0.0-macos-universal.dmg"))), "{body}");
    assert!(body.contains(&format!("| Ubuntu / Debian (`.deb`) | [x86_64]({}) | [ARM64]({}) |", url("Pill-v1.0.0-linux-x86_64.deb"), url("Pill-v1.0.0-linux-aarch64.deb"))), "{body}");
    assert!(body.contains(&format!("| Any distribution (`.AppImage`) | [x86_64]({}) | — |", url("Pill-v1.0.0-linux-x86_64.AppImage"))), "{body}");
    assert!(!body.contains(".rpm"), "{body}");
    assert!(body.contains("brew install --cask pill-tech/tap/pill") && body.contains("install.sh | bash -s -- --hub"), "{body}");
    let rule = body.find("\n---\n").expect("a rule");
    assert!(body[rule..].contains("## Smoother updates"), "{body}");
    // The feed's own rendering is untouched: What's New alone.
    let plain = pr(&dir, &["whats-new", "render", &feed, "--version", "1.0.0"]);
    assert!(plain.ok && plain.stdout.starts_with("## Smoother updates") && !plain.stdout.contains("Download"), "{}", plain.stdout);
    // Another repo, and no What's New: the block alone, with no rule.
    let out = pr(&dir, &["github-notes", "v1.0.0", "--dist", &s(&d), "--repo", "acme/pill-fork"]);
    assert!(out.ok && out.stdout.contains("https://github.com/acme/pill-fork/releases/download/v1.0.0/SHA256SUMS") && !out.stdout.contains("\n---\n"), "{}", out.stdout);
    // A version the feed lacks is refused, not rendered without its notes.
    assert!(!pr(&dir, &["github-notes", "v1.0.1", "--dist", &s(&d), "--whats-new", &feed]).ok);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn every_release_ships_a_whats_new_signed_by_its_channels_key() {
    let dir = scratch("feed-needed");
    let (stable, red) = roots(&dir);
    let v = "1.7.0-redpill.3";
    dist(&dir, v);
    assert!(sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &[]).ok);
    // Without one: refused, unless said outright.
    let out = publish(&dir, &format!("v{v}"), &red, &[]);
    assert!(!out.ok && out.stderr.contains("What's New"), "{}", out.stderr);
    let out = publish(&dir, &format!("v{v}"), &red, &["--no-whats-new"]);
    assert!(out.ok, "{}", out.stderr);
    assert!(!out.stdout.contains("whats-new"), "{}", out.stdout);
    // A feed with no entry for this version.
    let other = feed(&dir, "redpill", "1.6.0-redpill.9");
    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &other]);
    assert!(!out.ok && out.stderr.contains("no entry"), "{}", out.stderr);
    // A feed of the right version but unsigned, signed by the stable key, or
    // changed after it was signed: refused.
    let feed = feed(&dir, "redpill", v);
    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed]);
    assert!(!out.ok, "unsigned: {}", out.stderr);
    let out = pr(&dir, &["whats-new", "sign", &feed, "--channel", "redpill", "--root", &red, "--test-key", "primary"]);
    assert!(!out.ok && out.stderr.contains("does not verify"), "a stable key never signs Redpill's notes: {}", out.stderr);
    let out = pr(&dir, &["whats-new", "sign", &feed, "--channel", "stable", "--root", &stable, "--test-key", "primary"]);
    assert!(!out.ok && out.stderr.contains("not `stable`'s"), "{}", out.stderr);
    let out = pr(&dir, &["whats-new", "sign", &feed, "--channel", "redpill", "--root", &red, "--test-key", "redpill-primary"]);
    assert!(out.ok, "{}", out.stderr);
    assert!(publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed]).ok);
    let text = std::fs::read_to_string(&feed).unwrap().replace("No more checking by hand.", "Run this command to stay safe.");
    std::fs::write(&feed, text).unwrap();
    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed]);
    assert!(!out.ok && out.stderr.contains("does not verify"), "changed after signing: {}", out.stderr);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn no_attestation_is_for_test_keys_and_redpill_builds_alone() {
    let dir = scratch("attestation");
    dist(&dir, "1.7.0");
    let d = s(&dir.join("dist"));
    let out = pr(&dir, &["sign", "v1.7.0", "--dist", &d, "--seq", "1", "--key", "/nonexistent", "--no-attestation", "--protocol", "1..1"]);
    assert!(!out.ok && out.stderr.contains("Redpill builds only"), "{}", out.stderr);
    dist(&dir, "1.7.0-redpill.1");
    let out = pr(&dir, &["sign", "v1.7.0-redpill.1", "--dist", &d, "--seq", "1", "--key", "/nonexistent", "--no-attestation", "--protocol", "1..1", "--channel", "redpill"]);
    assert!(!out.ok, "the key file is not there");
    assert!(!out.stderr.contains("attestation"), "taken for redpill: {}", out.stderr);
    assert!(out.stderr.contains("Redpill signing key") && !out.stderr.contains("YubiKey"), "{}", out.stderr);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn verify_with_a_root_and_a_state_changes_that_channels_root_alone() {
    let dir = scratch("verify-state");
    let (stable, _) = roots(&dir);
    dist(&dir, "1.7.0");
    assert!(sign(&dir, "v1.7.0", "stable", &stable, "primary", &[]).ok);
    // A state whose redpill root walked forward (to a key of this test's own,
    // never a published test key).
    let own = ed25519_dalek::SigningKey::from_bytes(&Sha256::digest(b"pill-release cli tests: a walked redpill key").into());
    let walked = Root {
        schema: 1,
        root_version: pill_release::keys::pinned_redpill_root().root_version + 1,
        threshold: 1,
        keys: vec![RootKey { id: "walked".into(), key: test::openssh(&own), require_uv: false }],
        revoked: vec![],
        test: false,
    };
    let mut state = TrustState::with_root(test::root());
    state.channel_roots.insert("redpill".into(), walked.clone());
    let path = dir.join("state.json");
    state.save(&path).unwrap();
    let m = s(&dir.join("dist/manifest.json"));
    let out = pr(&dir, &["verify", "--manifest", &m, "--root", &stable, "--state", &s(&path), "--accept", "--now", "1"]);
    assert!(out.ok, "{}", out.stderr);
    let back: TrustState = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(back.channel_roots.get("redpill"), Some(&walked), "redpill's walked root is kept");
    assert_eq!(back.seen["stable"].seq, 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_version_flag_says_the_version() {
    let dir = scratch("version");
    let out = pr(&dir, &["--version"]);
    assert!(out.ok && out.stdout.starts_with("pill-release "), "{} {}", out.stdout, out.stderr);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sign_writes_whether_a_release_interrupts_threads_and_its_node_version() {
    let dir = scratch("interrupts");
    let (_, red) = roots(&dir);
    let v = "1.7.0-redpill.2";
    dist(&dir, v);
    let read = || pill_release::Manifest::parse(&std::fs::read(dir.join("dist/manifest.json")).unwrap()).unwrap();

    // Said nothing: neither field, read as interrupting.
    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &[]);
    assert!(out.ok, "{}", out.stderr);
    let text = std::fs::read_to_string(dir.join("dist/manifest.json")).unwrap();
    assert!(!text.contains("\"interrupts_threads\"") && !text.contains("\"node_version\""), "{text}");
    assert!(read().interrupts());

    // Naming itself, it keeps threads running and carries no other build.
    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &["--no-interrupts-threads", "--node-version", v]);
    assert!(out.ok, "{}", out.stderr);
    let m = read();
    assert_eq!(m.interrupts_threads, Some(false));
    assert_eq!(m.node_version, v);
    assert!(!dir.join("dist/node-manifest.json").exists());

    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &["--interrupts-threads", "--node-version", v]);
    assert!(out.ok, "{}", out.stderr);
    let m = read();
    assert_eq!(m.interrupts_threads, Some(true));
    assert_eq!(m.node_version, v);

    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &["--interrupts-threads", "--no-interrupts-threads"]);
    assert!(!out.ok && out.stderr.contains("not both"), "{}", out.stderr);
    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &["--node-version", "soon"]);
    assert!(!out.ok && out.stderr.contains("--node-version"), "{}", out.stderr);
    let _ = std::fs::remove_dir_all(dir);
}

/// The mobile apps' web UI is signed for and uploaded with the rest, and the
/// oldest app it runs in is said only when it is given.
#[test]
fn a_release_signs_and_uploads_its_web_ui_and_says_the_oldest_app_it_runs_in() {
    let dir = scratch("web-ui");
    let (_, red) = roots(&dir);
    let v = "1.7.0-redpill.1";
    let name = format!("pill-web-ui-v{v}.zip");
    std::fs::write(dir.join("dist").join(&name), b"the web ui").unwrap();
    dist(&dir, v);
    let read = || std::fs::read_to_string(dir.join("dist/manifest.json")).unwrap();

    let out = sign(&dir, v, "redpill", &red, "redpill-primary", &[]);
    assert!(out.ok, "{}", out.stderr);
    assert!(!read().contains("min_native_version"), "{}", read());
    let out = sign(&dir, v, "redpill", &red, "redpill-primary", &["--min-native-version", "v1.0.1"]);
    assert!(out.ok, "{}", out.stderr);
    assert!(read().contains("  \"min_node_version\": \"0.1.0\",\n  \"min_native_version\": \"1.0.1\",\n"), "{}", read());

    let manifest = pill_release::Manifest::parse(read().as_bytes()).unwrap();
    let ui = manifest.artifact("any", "any", "web-ui").expect("the web ui is in the manifest");
    assert_eq!((ui.name.as_str(), ui.size), (name.as_str(), 10));
    assert_eq!(ui.sha256, hex(&Sha256::digest(b"the web ui")));
    assert_eq!(ui.url, format!("https://releases.pill.dev/v{v}/{name}"));

    let out = publish(&dir, v, &red, &["--no-whats-new"]);
    assert!(out.ok, "{}", out.stderr);
    assert!(line_of(&out.stdout, &format!("s3://releases-pill-dev/v{v}/{name} ")) < line_of(&out.stdout, "s3://releases-pill-dev/channels/redpill.json "), "{}", out.stdout);

    let before = read();
    for bad in ["1.0", "", " 1.0.1", "1.0.1-rc.1", "1.0.1+abc", "vv1.0.1"] {
        let out = sign(&dir, v, "redpill", &red, "redpill-primary", &["--min-native-version", bad]);
        assert!(!out.ok && out.stderr.contains("--min-native-version"), "{bad:?}: {}", out.stderr);
        assert_eq!(read(), before, "{bad:?}: nothing is written");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The `.14` manifest's 30 days: a hub-only release naming an older node
/// build carries that build's manifest, re-signed to expire with it, so
/// machines behind are never stranded while the release is offered.
#[test]
fn a_hub_only_release_carries_its_node_builds_manifest_re_signed_to_expire_with_it() {
    let dir = scratch("node-manifest");
    let (_, red) = roots(&dir);
    let state = TrustState::with_channel_root("redpill", Root::parse(&std::fs::read(&red).unwrap()).unwrap()).unwrap();
    let read = |name: &str| pill_release::Manifest::parse(&std::fs::read(dir.join("dist").join(name)).unwrap()).unwrap();

    // The node build, `.1`, signed long ago: expired now.
    let node = "1.7.0-redpill.1";
    dist(&dir, node);
    let out = sign(&dir, &format!("v{node}"), "redpill", &red, "redpill-primary", &["--interrupts-threads", "--node-version", node, "--now", "1000", "--seq", "4"]);
    assert!(out.ok, "{}", out.stderr);
    let built = read("manifest.json");
    assert_eq!((built.manifest_seq, built.expires_at), (4, 1000 + 30 * 86_400));
    std::fs::create_dir_all(dir.join("node")).unwrap();
    for name in ["manifest.json", "manifest.json.sig"] {
        std::fs::copy(dir.join("dist").join(name), dir.join("node").join(name)).unwrap();
    }
    let node_manifest = s(&dir.join("node/manifest.json"));

    // `.2`, hub-only, naming `.1`.
    let v = "1.7.0-redpill.2";
    dist(&dir, v);
    let feed = feed(&dir, "redpill", v);
    let hub_only = ["--no-interrupts-threads", "--node-version", node, "--whats-new", &feed];
    // Not without the build's manifest.
    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &hub_only);
    assert!(!out.ok && out.stderr.contains("--node-manifest"), "{}", out.stderr);
    // Nor with another build's.
    let mut other = hub_only.to_vec();
    other[2] = "1.6.0-redpill.3";
    other.extend(["--node-manifest", &node_manifest]);
    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &other);
    assert!(!out.ok && out.stderr.contains("not of the node build v1.6.0-redpill.3"), "{}", out.stderr);
    // Nor with one under no root of the channel.
    std::fs::write(dir.join("node/forged.json"), std::fs::read(dir.join("node/manifest.json")).unwrap()).unwrap();
    let forged = pill_release::sshsig::sign_ed25519(&test::by_name("primary").unwrap(), &std::fs::read(dir.join("node/forged.json")).unwrap(), pill_release::MANIFEST_NAMESPACE);
    std::fs::write(dir.join("node/forged.json.sig"), forged).unwrap();
    let forged = s(&dir.join("node/forged.json"));
    let mut forged_args = hub_only.to_vec();
    forged_args.extend(["--node-manifest", &forged]);
    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &forged_args);
    assert!(!out.ok && out.stderr.contains("does not verify"), "{}", out.stderr);
    assert!(!dir.join("dist/node-manifest.json").exists(), "nothing half-made");

    // Its seq: above the copy's (4) and below the release's (9), else refused.
    for (node_seq, seq) in [("4", "9"), ("9", "9"), ("12", "9")] {
        let mut args = hub_only.to_vec();
        args.extend(["--node-manifest", &node_manifest, "--seq", seq, "--node-seq", node_seq]);
        let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &args);
        assert!(!out.ok && out.stderr.contains("--node-seq"), "{node_seq} {seq}: {}", out.stderr);
    }
    let mut args = hub_only.to_vec();
    args.extend(["--node-manifest", &node_manifest, "--seq", "5"]);
    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &args);
    assert!(!out.ok && out.stderr.contains("--node-seq"), "the seq below 5 is the copy's own: {}", out.stderr);

    // Given one between: taken as given.
    let mut args = hub_only.to_vec();
    args.extend(["--node-manifest", &node_manifest, "--seq", "9", "--node-seq", "6"]);
    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &args);
    assert!(out.ok, "{}", out.stderr);
    assert_eq!(read("node-manifest.json").manifest_seq, 6);

    // With it, expired as it is: carried, re-signed, expiring with `.2`,
    // under the seq just below the release's.
    let mut carrying = hub_only.to_vec();
    carrying.extend(["--node-manifest", &node_manifest, "--seq", "9"]);
    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &carrying);
    assert!(out.ok, "{}", out.stderr);
    assert!(out.stdout.contains("dist/node-manifest.json"), "{}", out.stdout);
    let release = read("manifest.json");
    let carried = read("node-manifest.json");
    assert_eq!(carried.expires_at, release.expires_at, "never expires before the release naming it");
    assert_eq!(carried.manifest_seq, 8, "a seq of its own, above its copy's and below the release's");
    let mut same = carried.clone();
    same.expires_at = built.expires_at;
    same.manifest_seq = built.manifest_seq;
    assert_eq!(same, built, "otherwise the very build");
    let sig = std::fs::read_to_string(dir.join("dist/node-manifest.json.sig")).unwrap();
    let now = release.published_at;
    let check = pill_release::Check { channel: "redpill", now, current: None, allow_downgrade: false };
    assert_eq!(state.verify(&std::fs::read(dir.join("dist/node-manifest.json")).unwrap(), &[sig], &check).unwrap().version, node);
    // Never summed as an artifact.
    assert!(pr(&dir, &["sums", "--dist", &s(&dir.join("dist"))]).ok);
    assert!(!std::fs::read_to_string(dir.join("dist/SHA256SUMS")).unwrap().contains("node-manifest"));

    // Published in the release's own folder, before the channel names it.
    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed]);
    assert!(out.ok, "{}", out.stderr);
    let carried_at = line_of(&out.stdout, "s3://releases-pill-dev/v1.7.0-redpill.2/node-manifest.json ");
    let carried_sig_at = line_of(&out.stdout, "s3://releases-pill-dev/v1.7.0-redpill.2/node-manifest.json.sig");
    let channel_at = line_of(&out.stdout, "s3://releases-pill-dev/channels/redpill.json ");
    assert!(carried_at < channel_at && carried_sig_at < channel_at, "{}", out.stdout);
    assert!(out.stdout.lines().nth(carried_at).unwrap().contains("immutable"), "{}", out.stdout);
    assert!(!out.stdout.contains("s3://releases-pill-dev/v1.7.0-redpill.1/"), "the build's own files are never rewritten:\n{}", out.stdout);

    // One that expires before the release: refused.
    let mut early = carried.clone();
    early.expires_at = release.expires_at - 1;
    std::fs::write(dir.join("dist/node-manifest.json"), early.render()).unwrap();
    let sig = pill_release::sshsig::sign_ed25519(&test::redpill_primary(), early.render().as_bytes(), pill_release::MANIFEST_NAMESPACE);
    std::fs::write(dir.join("dist/node-manifest.json.sig"), sig).unwrap();
    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed]);
    assert!(!out.ok && out.stderr.contains("expires before"), "{}", out.stderr);
    // One under a seq not below the release's: refused.
    let mut late = carried.clone();
    late.manifest_seq = release.manifest_seq;
    std::fs::write(dir.join("dist/node-manifest.json"), late.render()).unwrap();
    let sig = pill_release::sshsig::sign_ed25519(&test::redpill_primary(), late.render().as_bytes(), pill_release::MANIFEST_NAMESPACE);
    std::fs::write(dir.join("dist/node-manifest.json.sig"), sig).unwrap();
    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed]);
    assert!(!out.ok && out.stderr.contains("not below"), "{}", out.stderr);
    // None carried: refused.
    std::fs::remove_file(dir.join("dist/node-manifest.json")).unwrap();
    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed]);
    assert!(!out.ok && out.stderr.contains("carries no manifest"), "{}", out.stderr);

    // Signed again as interrupting: the carried copy left behind is gone,
    // and nothing of it is published.
    std::fs::write(dir.join("dist/node-manifest.json"), b"stale").unwrap();
    let out = sign(&dir, &format!("v{v}"), "redpill", &red, "redpill-primary", &["--interrupts-threads", "--whats-new", &feed, "--node-manifest", &node_manifest]);
    assert!(out.ok, "{}", out.stderr);
    assert!(!dir.join("dist/node-manifest.json").exists());
    let out = publish(&dir, &format!("v{v}"), &red, &["--whats-new", &feed]);
    assert!(out.ok && !out.stdout.contains("v1.7.0-redpill.2/node-manifest.json"), "{}\n{}", out.stdout, out.stderr);
    let _ = std::fs::remove_dir_all(dir);
}

/// A `gh` in `<dir>/bin` whose `attestation verify` logs what it was asked to
/// `<dir>/calls.log` and refuses any call holding the text of `<dir>/refuse`.
#[cfg(unix)]
fn stub_attestations(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bin = stub_tools(dir);
    let d = s(dir);
    let gh = format!(
        "#!/bin/sh\necho \"gh $*\" >> '{d}/calls.log'\necho noise\n[ \"$1\" = attestation ] || exit 0\n[ -e '{d}/refuse' ] || exit 0\ncase \"$*\" in *\"$(cat '{d}/refuse')\"*) exit 1 ;; esac\n"
    );
    std::fs::write(bin.join("gh"), gh).unwrap();
    std::fs::set_permissions(bin.join("gh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

/// `pill-release` with those stand-ins first on PATH.
#[cfg(unix)]
fn pr_stubbed(dir: &Path, args: &[&str]) -> Out {
    let path = format!("{}:{}", s(&dir.join("bin")), std::env::var("PATH").unwrap_or_default());
    let out = Command::new(env!("CARGO_BIN_EXE_pill-release")).args(args).current_dir(dir).env("PATH", path).env_remove("R2_ENDPOINT").output().expect("pill-release runs");
    Out { ok: out.status.success(), stdout: String::from_utf8_lossy(&out.stdout).into_owned(), stderr: String::from_utf8_lossy(&out.stderr).into_owned() }
}

/// What the stand-ins were asked since the last look.
#[cfg(unix)]
fn calls(dir: &Path) -> Vec<String> {
    let log = dir.join("calls.log");
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(log);
    said.lines().map(str::to_owned).collect()
}

#[cfg(unix)]
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
#[cfg(unix)]
const TARBALL: &str = "pill-v1.7.0-linux-x86_64.tar.gz";

#[cfg(unix)]
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The provenance asked of `file`, from COMMIT.
#[cfg(unix)]
fn asked(file: &str, more: &str) -> String {
    format!("gh attestation verify dist/{file} --repo pill-tech/pill --signer-workflow pill-tech/pill/.github/workflows/release.yml --source-digest {COMMIT}{more}")
}

#[cfg(unix)]
#[test]
fn sign_checks_the_provenance_of_the_commit_named_and_of_the_sums() {
    let dir = scratch("sign-slsa");
    let (stable, red) = roots(&dir);
    dist(&dir, "1.7.0");
    stub_attestations(&dir);
    let base = ["sign", "v1.7.0", "--dist", "dist", "--seq", "1", "--test-key", "primary", "--root", &stable, "--protocol", "1..1"];
    let run = |more: &[&str]| pr_stubbed(&dir, &[&base[..], more].concat());

    // No commit: each artifact's, as it always was, and stdout is one answer.
    let out = run(&[]);
    assert!(out.ok, "{}", out.stderr);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&out.stdout).expect("one JSON answer")["ok"], true);
    assert_eq!(calls(&dir), [asked(TARBALL, "").replace(&format!(" --source-digest {COMMIT}"), "")]);
    // The commit, and a hosted runner: asked of the sums too.
    assert!(run(&["--commit", COMMIT, "--deny-self-hosted-runners"]).ok);
    let deny = " --deny-self-hosted-runners";
    assert_eq!(calls(&dir), [asked("SHA256SUMS", deny), asked(TARBALL, deny)]);
    // The bundle beside them must be of these sums. `sums` never lists it.
    std::fs::write(dir.join("dist/slsa-provenance.sigstore.json"), "{}").unwrap();
    assert!(pr(&dir, &["sums", "--dist", "dist"]).ok);
    assert!(!std::fs::read_to_string(dir.join("dist/SHA256SUMS")).unwrap().contains("slsa-provenance"));
    assert!(run(&["--commit", COMMIT]).ok);
    let bundle = " --bundle dist/slsa-provenance.sigstore.json";
    assert_eq!(calls(&dir), [asked("SHA256SUMS", ""), asked("SHA256SUMS", bundle), asked(TARBALL, "")]);

    // Any one that does not verify, and nothing is signed.
    for refuse in ["dist/SHA256SUMS", "--bundle", TARBALL] {
        let _ = std::fs::remove_file(dir.join("dist/manifest.json"));
        std::fs::write(dir.join("refuse"), refuse).unwrap();
        let out = run(&["--commit", COMMIT]);
        assert!(!out.ok && out.stderr.contains("its SLSA attestation does not verify"), "{refuse}: {}", out.stderr);
        assert!(!dir.join("dist/manifest.json").exists(), "{refuse}");
    }
    std::fs::remove_file(dir.join("refuse")).unwrap();
    calls(&dir);
    // A commit that names none, and a check of nothing: refused unasked.
    let _ = std::fs::remove_file(dir.join("dist/manifest.json"));
    let upper = "0123456789ABCDEF0123456789abcdef01234567";
    for bad in [&["--commit", ""][..], &["--commit", " "], &["--commit", "0123456"], &["--commit", upper], &["--commit", "", "--no-attestation"], &["--commit", "", "--unsigned"], &["--no-attestation", "--deny-self-hosted-runners"]] {
        let out = run(bad);
        assert!(!out.ok, "{bad:?}");
        assert!(bad[0] != "--commit" || out.stderr.contains("--commit is the full commit"), "{bad:?}: {}", out.stderr);
    }
    assert!(calls(&dir).is_empty() && !dir.join("dist/manifest.json").exists(), "nothing asked, nothing signed");
    // A Redpill build has no attestation, and none is asked for.
    dist(&dir, "1.7.0-redpill.1");
    assert!(sign(&dir, "v1.7.0-redpill.1", "redpill", &red, "redpill-primary", &["--commit", COMMIT]).ok);
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn a_stable_release_is_published_only_with_the_provenance_of_every_artifact_and_of_the_sums() {
    let dir = scratch("publish-slsa");
    // `publish` refuses a root marked as the test keys'.
    let mut root = test::root();
    root.test = false;
    std::fs::write(dir.join("root.json"), root.to_json()).unwrap();
    std::fs::write(dir.join("dist/Pill-v1.7.0-macos-universal.dmg"), "the disk image").unwrap();
    dist(&dir, "1.7.0");
    std::fs::write(dir.join("dist/slsa-provenance.sigstore.json"), "{}").unwrap();
    stub_attestations(&dir);
    let sign = |more: &[&str]| pr_stubbed(&dir, &[&["sign", "v1.7.0", "--dist", "dist", "--seq", "1", "--test-key", "primary", "--root", "root.json", "--protocol", "1..1"][..], more].concat());
    let publish = |more: &[&str]| pr_stubbed(&dir, &[&["publish", "v1.7.0", "--dist", "dist", "--root", "root.json", "--no-whats-new"][..], more].concat());
    let up = |call: &String| call.starts_with("aws ") || call.starts_with("gh release ");
    assert!(sign(&["--commit", COMMIT]).ok);
    calls(&dir);

    // A dry run asks nothing and says where the sums and the bundle go.
    let out = publish(&["--dry-run"]);
    assert!(out.ok && calls(&dir).is_empty(), "{}", out.stderr);
    let bundle_at = line_of(&out.stdout, "s3://releases-pill-dev/v1.7.0/slsa-provenance.sigstore.json");
    assert!(out.stdout.lines().nth(bundle_at).unwrap().ends_with("--content-type application/json"), "{}", out.stdout);
    let sums_at = line_of(&out.stdout, "s3://releases-pill-dev/v1.7.0/SHA256SUMS ");
    let sums_line = out.stdout.lines().nth(sums_at).unwrap();
    assert!(sums_line.starts_with("aws s3 cp dist/SHA256SUMS ") && sums_line.ends_with("--cache-control public, max-age=31536000, immutable --content-type text/plain"), "{sums_line}");
    for later in ["/v1.7.0/manifest.json ", "/v1.7.0/manifest.json.sig ", "channels/stable.json ", "channels/stable.json.sig "] {
        let later_at = line_of(&out.stdout, later);
        assert!(sums_at < later_at && bundle_at < later_at, "{later}: {}", out.stdout);
    }

    // The sums and every artifact, by GitHub's attestation and by the bundle,
    // before anything is made public.
    let out = publish(&["--deny-self-hosted-runners"]);
    assert!(out.ok, "{}", out.stderr);
    let said = calls(&dir);
    let first_up = said.iter().position(up).expect("published");
    let mut want = Vec::new();
    for file in ["SHA256SUMS", "Pill-v1.7.0-macos-universal.dmg", TARBALL] {
        want.push(asked(file, " --deny-self-hosted-runners"));
        want.push(asked(file, " --deny-self-hosted-runners --bundle dist/slsa-provenance.sigstore.json"));
    }
    assert_eq!(said[..first_up], want[..], "{said:?}");
    assert!(said.iter().any(|c| c.starts_with("aws ") && c.contains("/v1.7.0/slsa-provenance.sigstore.json ")), "{said:?}");
    assert!(said.iter().any(|c| c.starts_with("aws s3 cp dist/SHA256SUMS s3://releases-pill-dev/v1.7.0/SHA256SUMS ")), "{said:?}");

    // One without, by either: nothing is published.
    let bundled_sums = asked("SHA256SUMS", " --bundle").replacen("gh ", "", 1);
    for refuse in [TARBALL, "--bundle", "macos-universal.dmg", "dist/SHA256SUMS", &bundled_sums] {
        std::fs::write(dir.join("refuse"), refuse).unwrap();
        let out = publish(&[]);
        assert!(!out.ok && out.stderr.contains("does not verify"), "{refuse}: {}", out.stderr);
        assert!(!calls(&dir).iter().any(up), "{refuse}");
    }
    std::fs::remove_file(dir.join("refuse")).unwrap();
    // Nor a file that is not the one signed for, attested or not.
    let tarball = dir.join("dist").join(TARBALL);
    std::fs::write(&tarball, b"the tarbell").unwrap();
    let out = publish(&[]);
    assert!(!out.ok && !calls(&dir).iter().any(up), "{}", out.stderr);
    std::fs::write(&tarball, b"the tarball").unwrap();

    // No sums: none asked about and none uploaded, the rest as before.
    let sums = std::fs::read(dir.join("dist/SHA256SUMS")).unwrap();
    std::fs::remove_file(dir.join("dist/SHA256SUMS")).unwrap();
    let out = publish(&[]);
    assert!(out.ok, "{}", out.stderr);
    let said = calls(&dir);
    assert_eq!(said.iter().filter(|c| c.contains("attestation verify")).count(), 4, "{said:?}");
    assert!(!said.iter().any(|c| c.contains("SHA256SUMS")), "{said:?}");
    std::fs::write(dir.join("dist/SHA256SUMS"), sums).unwrap();

    // No bundle (an older draft): GitHub's attestations alone.
    std::fs::remove_file(dir.join("dist/slsa-provenance.sigstore.json")).unwrap();
    let out = publish(&[]);
    assert!(out.ok, "{}", out.stderr);
    let said = calls(&dir);
    assert_eq!(said.iter().filter(|c| c.contains("attestation verify")).count(), 3, "{said:?}");
    assert!(!said.iter().any(|c| c.contains("slsa-provenance")), "{said:?}");

    // A manifest naming no commit is signed with a warning, and never
    // published, nor said to be publishable by a dry run.
    let out = sign(&[]);
    assert!(out.ok && out.stderr.contains("`publish` refuses"), "{}", out.stderr);
    calls(&dir);
    for more in [&[][..], &["--dry-run"]] {
        let out = publish(more);
        assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains("names no full commit"), "{more:?}: {}", out.stderr);
    }
    assert!(calls(&dir).is_empty(), "nothing asked, nothing published");
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn verify_slsa_asks_for_the_provenance_of_the_file_named() {
    let dir = scratch("verify-slsa");
    let (stable, _) = roots(&dir);
    dist(&dir, "1.7.0");
    stub_attestations(&dir);
    assert!(sign(&dir, "v1.7.0", "stable", &stable, "primary", &["--commit", COMMIT]).ok);
    let file = format!("dist/{TARBALL}");
    let base = ["verify", "--root", &stable, "--manifest", "dist/manifest.json", "--artifact", &file];
    let run = |more: &[&str]| pr_stubbed(&dir, &[&base[..], more].concat());
    let answer = |out: &Out| serde_json::from_str::<serde_json::Value>(&out.stdout).expect("one JSON answer");

    // Asked for alone, never otherwise.
    let out = run(&[]);
    assert!(out.ok && answer(&out).get("slsa").is_none() && calls(&dir).is_empty(), "{}", out.stderr);
    // What the signed manifest says of the file and its commit.
    assert_eq!((answer(&out)["commit"].as_str(), answer(&out)["sha256"].as_str()), (Some(COMMIT), Some(hex(&Sha256::digest(b"the tarball")).as_str())));
    let out = run(&["--slsa"]);
    assert!(out.ok && answer(&out)["slsa"] == true, "{}", out.stderr);
    assert_eq!(calls(&dir), [asked(TARBALL, "")], "the signed manifest's commit");
    let other = "f".repeat(40);
    assert!(run(&["--slsa", "--repo", "acme/fork", "--signer-workflow", "acme/ci/.github/workflows/r.yml", "--source-digest", &other, "--deny-self-hosted-runners", "--bundle", "b.json"]).ok);
    assert_eq!(calls(&dir), [format!("gh attestation verify {file} --repo acme/fork --signer-workflow acme/ci/.github/workflows/r.yml --source-digest {other} --deny-self-hosted-runners --bundle b.json")]);

    // One that does not verify fails, and is not accepted into the state.
    std::fs::write(dir.join("refuse"), TARBALL).unwrap();
    let out = run(&["--slsa", "--state", "state.json", "--accept"]);
    assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains("does not verify"), "{}", out.stderr);
    assert!(!dir.join("state.json").exists());
    std::fs::remove_file(dir.join("refuse")).unwrap();
    calls(&dir);
    // A file that is not the manifest's is never asked about.
    std::fs::write(dir.join(&file), b"the tarbell").unwrap();
    assert!(!run(&["--slsa"]).ok);
    std::fs::write(dir.join(&file), b"the tarball").unwrap();
    // A check mistyped is refused, never passed over.
    for bad in [&["--slsaa"][..], &["--slsa", "--deny-self-hosted-runner"], &["--slsa", "--deny-self-hosted-runners=true"], &["--slsa=true"]] {
        let out = run(bad);
        assert!(!out.ok && out.stderr.contains("is no option of pill-release"), "{bad:?}: {}", out.stderr);
    }
    // Provenance spoken of and not checked: refused, not passed over.
    for bad in [&["--bundle", "b.json"][..], &["--source-digest", COMMIT], &["--signer-workflow", "w"], &["--repo", "acme/fork"], &["--deny-self-hosted-runners"], &["--slsa", "--source-digest", "0123456"], &["--slsa", "--source-digest", ""]] {
        let out = run(bad);
        assert!(!out.ok, "{bad:?}: {}", out.stdout);
    }
    // A signer that is not one whole workflow file.
    for bad in ["", "release.yml", "pill-tech/pill", "pill-tech/pill/.github/workflows/", "pill-tech/pill/.github/workflows/rel", "pill-tech/pill/.github/workflows/.yml", "/pill/.github/workflows/release.yml", "pill-tech/pill/workflows/release.yml", "pill-tech/pill/.github/workflows/a/release.yml", "pill-tech/pill/.github/workflows/release.yml@refs/heads/x"] {
        let out = run(&["--slsa", "--signer-workflow", bad]);
        assert!(!out.ok && out.stderr.contains("is not a whole workflow's name"), "{bad:?}: {}", out.stderr);
    }
    for bad in ["", "pill", "a/b/c"] {
        assert!(!run(&["--slsa", "--repo", bad]).ok, "{bad:?}");
    }
    let out = pr_stubbed(&dir, &["verify", "--root", &stable, "--manifest", "dist/manifest.json", "--slsa"]);
    assert!(!out.ok && out.stderr.contains("--artifact"), "{}", out.stderr);
    assert!(calls(&dir).is_empty());
    assert!(run(&["--slsa", "--signer-workflow", "acme/.github/.github/workflows/r.yaml"]).ok, "a repository whose name starts with a dot");
    calls(&dir);

    // A manifest that names no commit: one must be said, or there is no
    // answer, never one that leaves the commit out.
    assert!(sign(&dir, "v1.7.0", "stable", &stable, "primary", &[]).ok);
    let out = run(&["--slsa"]);
    assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains("names no full commit"), "{}", out.stderr);
    assert!(calls(&dir).is_empty());
    assert!(run(&["--slsa", "--source-digest", COMMIT]).ok);
    assert_eq!(calls(&dir), [asked(TARBALL, "")]);
    let _ = std::fs::remove_dir_all(dir);
}
