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
        keys: vec![RootKey { id: "test-redpill".into(), key: test::openssh(&test::redpill_primary()), require_uv: false, device: None }],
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
        keys: vec![RootKey { id: "test-redpill".into(), key: test::openssh(&test::redpill_primary()), require_uv: false, device: None }],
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

/// A Redpill feed of at least `bytes`, newest `1.7.0-redpill.<count>` first,
/// in plain words a person could read.
fn big_feed(dir: &Path, name: &str, bytes: usize) -> String {
    let count = 200;
    let sentence = "Projects open faster and stay put while they load. ";
    let description = sentence.repeat(bytes / count / sentence.len() + 1);
    let releases = (1..=count)
        .rev()
        .map(|n| WhatsNewRelease {
            version: format!("1.7.0-redpill.{n}"),
            released_at: "2026-12-09".into(),
            title: "Smoother updates".into(),
            summary: "Updates arrive on their own.".into(),
            highlights: vec![WhatsNewItem { id: "faster".into(), title: "Faster projects".into(), description: description.trim_end().into() }],
            sections: vec![],
        })
        .collect();
    let feed = WhatsNewFeed { schema: 1, channel: "redpill".into(), releases };
    let path = dir.join(name);
    std::fs::write(&path, feed.to_json()).unwrap();
    assert!(std::fs::metadata(&path).unwrap().len() as usize >= bytes);
    s(&path)
}

#[test]
fn a_feed_past_a_mib_is_published_and_one_past_what_a_hub_fetches_is_refused() {
    let dir = scratch("feed-size");
    let (_, red) = roots(&dir);
    let v = "v1.7.0-redpill.200";
    dist(&dir, "1.7.0-redpill.200");
    let sign_feed = |feed: &str| pr(&dir, &["whats-new", "sign", feed, "--channel", "redpill", "--root", &red, "--test-key", "redpill-primary"]);

    // Past the 1 MiB a manifest may be, well within a feed's room: taken
    // whole, said with its size, no warning.
    let grown = big_feed(&dir, "grown.json", 3 << 19);
    let out = pr(&dir, &["whats-new", "validate", &grown]);
    assert!(out.ok, "{}", out.stderr);
    assert!(!out.stderr.contains("oldest releases"), "{}", out.stderr);
    let said: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(said["bytes"].as_u64().unwrap(), std::fs::metadata(&grown).unwrap().len());
    assert_eq!(said["most_bytes"].as_u64().unwrap(), pill_release::WHATS_NEW_MOST);
    assert!(sign_feed(&grown).ok);
    let out = sign(&dir, v, "redpill", &red, "redpill-primary", &["--whats-new", &grown]);
    assert!(out.ok, "{}", out.stderr);
    let out = publish(&dir, v, &red, &["--whats-new", &grown]);
    assert!(out.ok, "{}", out.stderr);
    assert!(out.stdout.contains("channels/redpill-whats-new.json"), "{}", out.stdout);

    // Nearing what a hub fetches: still taken, with a warning.
    let near = big_feed(&dir, "near.json", pill_release::WHATS_NEW_WARN as usize + 1);
    let out = pr(&dir, &["whats-new", "validate", &near]);
    assert!(out.ok, "{}", out.stderr);
    assert!(out.stderr.contains("drop its oldest releases soon"), "{}", out.stderr);

    // Past it: no hub would fetch it, so nothing reads it to sign or publish.
    let past = big_feed(&dir, "past.json", pill_release::WHATS_NEW_MOST as usize + 1);
    for args in [vec!["whats-new", "validate", past.as_str()], vec!["whats-new", "render", past.as_str(), "--version", v]] {
        let out = pr(&dir, &args);
        assert!(!out.ok && out.stderr.contains("a hub fetches"), "{args:?}: {}", out.stderr);
    }
    let out = sign_feed(&past);
    assert!(!out.ok && out.stderr.contains("a hub fetches"), "{}", out.stderr);
    assert!(!Path::new(&format!("{past}.sig")).exists(), "never signed");
    let out = sign(&dir, v, "redpill", &red, "redpill-primary", &["--whats-new", &past]);
    assert!(!out.ok && out.stderr.contains("a hub fetches"), "{}", out.stderr);
    let out = publish(&dir, v, &red, &["--whats-new", &past]);
    assert!(!out.ok && out.stderr.contains("a hub fetches"), "{}", out.stderr);
    let out = pr(&dir, &["github-notes", v, "--dist", &s(&dir.join("dist")), "--whats-new", &past]);
    assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains("a hub fetches"), "{}", out.stderr);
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
        keys: vec![RootKey { id: "walked".into(), key: test::openssh(&own), require_uv: false, device: None }],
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

/// The oldest app is the repository's own word, by the release's commit where
/// it is there, and never an earlier one than that.
#[test]
fn a_release_is_signed_for_the_oldest_app_its_repository_says_and_never_an_earlier_one() {
    let dir = scratch("oldest-app");
    let (_, red) = roots(&dir);
    let v = "1.7.0-redpill.1";
    let d = dist(&dir, v);
    // A checkout, signed from a folder deep in it, and one from before the file.
    let (repo, deep, bare) = (dir.join("repo"), dir.join("repo/pill/scripts"), dir.join("bare"));
    for folder in [&deep, &dir.join("repo/pill/mobile"), &bare] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let compat = |min: &str| std::fs::write(repo.join("pill/mobile/ota-compat.json"), format!(r#"{{"schema_version":1,"min_native_version":"{min}","current_native_version":"9.9.9"}}"#)).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git").arg("-C").arg(&repo).args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]).args(args).output().expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let sign = |from: &Path, extra: &[&str]| {
        let _ = std::fs::remove_file(dir.join("dist/manifest.json"));
        let mut args = vec!["sign", v, "--dist", &d, "--seq", "1", "--test-key", "redpill-primary", "--root", &red, "--no-attestation", "--protocol", "1..1", "--channel", "redpill"];
        args.extend_from_slice(extra);
        pr(from, &args)
    };
    let signed_for = |out: Out| {
        assert!(out.ok, "{}", out.stderr);
        pill_release::Manifest::parse(&std::fs::read(dir.join("dist/manifest.json")).unwrap()).unwrap().min_native_version
    };
    let refused = |out: Out, why: &str| {
        assert!(!out.ok && out.stderr.contains(why), "{why:?} is not in: {}", out.stderr);
        assert!(!dir.join("dist/manifest.json").exists(), "nothing is written");
    };

    // As it is checked out, from any folder in it, or named from outside.
    compat("1.0.2");
    let root = s(&repo);
    assert_eq!(signed_for(sign(&deep, &[])).as_deref(), Some("1.0.2"));
    assert_eq!(signed_for(sign(&bare, &["--repo-root", &root])).as_deref(), Some("1.0.2"));
    assert_eq!(signed_for(sign(&bare, &[])), None);
    for later in ["1.0.2", "v1.0.10"] {
        assert_eq!(signed_for(sign(&deep, &["--min-native-version", later])).as_deref(), Some(later.trim_start_matches('v')));
    }
    for (from, extra) in [(&deep, vec![]), (&bare, vec!["--repo-root", root.as_str()])] {
        refused(sign(from, &[extra, vec!["--min-native-version", "1.0.1"]].concat()), "1.0.1, is below 1.0.2, which this checkout's pill/mobile/ota-compat.json");
    }
    refused(sign(&bare, &["--repo-root", &s(&bare)]), "ota-compat.json");
    refused(sign(&bare, &["--repo-root", &s(&bare), "--min-native-version", "9.0.0"]), "ota-compat.json");

    // The release's commit wins over what is checked out, whichever is later.
    git(&["init", "-q"]);
    std::fs::remove_file(repo.join("pill/mobile/ota-compat.json")).unwrap();
    git(&["commit", "-q", "--allow-empty", "-m", "before the file"]);
    let before = git(&["rev-parse", "HEAD"]);
    compat("1.0.5");
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "the release"]);
    let release = git(&["rev-parse", "HEAD"]);
    for checked_out in ["1.0.0", "2.0.0"] {
        compat(checked_out);
        assert_eq!(signed_for(sign(&deep, &["--commit", &release])).as_deref(), Some("1.0.5"));
        refused(sign(&deep, &["--commit", &release, "--min-native-version", "1.0.4"]), "1.0.4, is below 1.0.5, which the commit's");
        // Older than the file: any app, unless one is asked for.
        assert_eq!(signed_for(sign(&deep, &["--commit", &before])), None);
        assert_eq!(signed_for(sign(&deep, &["--commit", &before, "--min-native-version", "1.0.1"])).as_deref(), Some("1.0.1"));
    }
    // One this repository does not have is not the checkout's: nothing is signed, whatever is asked for.
    let gone = "ab".repeat(20);
    for extra in [&[][..], &["--min-native-version", "9.0.0"][..]] {
        for (from, named) in [(&deep, vec![]), (&bare, vec!["--repo-root", root.as_str()])] {
            refused(sign(from, &[named, vec!["--commit", &gone], extra.to_vec()].concat()), &format!("does not have the commit {gone}, which says the oldest app its web UI runs in: fetch it"));
        }
    }

    // A checkout from before the file, signing a newer commit: the commit's all the same.
    compat("1.0.5");
    git(&["checkout", "-q", "-f", &before]);
    std::fs::create_dir_all(&deep).unwrap();
    assert!(!repo.join("pill/mobile/ota-compat.json").exists());
    assert_eq!(signed_for(sign(&deep, &["--commit", &release])).as_deref(), Some("1.0.5"));
    refused(sign(&deep, &["--commit", &release, "--min-native-version", "1.0.4"]), "1.0.4, is below 1.0.5, which the commit's");
    assert_eq!(signed_for(sign(&deep, &[])), None);
    std::fs::create_dir_all(repo.join("pill/mobile")).unwrap();

    // Files alone, with no repository, say what they hold, and only when they are named for a commit they cannot show.
    let files = dir.join("files");
    std::fs::create_dir_all(files.join("pill/mobile")).unwrap();
    std::fs::write(files.join("pill/mobile/ota-compat.json"), r#"{"schema_version":1,"min_native_version":"1.0.3"}"#).unwrap();
    assert_eq!(signed_for(sign(&files, &[])).as_deref(), Some("1.0.3"));
    refused(sign(&files, &["--commit", &release]), "is no Git repository, so what");
    let out = sign(&files, &["--commit", &release, "--repo-root", &s(&files)]);
    assert!(out.stderr.contains("is no Git repository: the oldest app is as its"), "{}", out.stderr);
    assert_eq!(signed_for(out).as_deref(), Some("1.0.3"));

    // A file that cannot be read says nothing, and nothing is signed on it.
    for bad in ["{", r#"{"schema_version":2,"min_native_version":"1.0.2"}"#, r#"{"schema_version":1,"min_native_version":"1.0"}"#] {
        std::fs::write(repo.join("pill/mobile/ota-compat.json"), bad).unwrap();
        for extra in [&[][..], &["--min-native-version", "9.0.0"][..]] {
            refused(sign(&deep, extra), "this checkout's pill/mobile/ota-compat.json");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A `git` that fails is said to have failed: never a commit that is missing,
/// a file that is not there, or no repository at all.
#[cfg(unix)]
#[test]
fn a_git_that_fails_stops_the_signing() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("git-fails");
    let (_, red) = roots(&dir);
    let d = dist(&dir, "1.7.0-redpill.1");
    let run = |path: &str, extra: &[&str]| {
        let mut args = vec!["sign", "1.7.0-redpill.1", "--dist", &d, "--seq", "1", "--test-key", "redpill-primary", "--root", &red, "--no-attestation", "--protocol", "1..1", "--channel", "redpill"];
        args.extend_from_slice(extra);
        let out = Command::new(env!("CARGO_BIN_EXE_pill-release")).args(args).current_dir(&dir).env("PATH", path).output().expect("pill-release runs");
        Out { ok: out.status.success(), stdout: String::from_utf8_lossy(&out.stdout).into_owned(), stderr: String::from_utf8_lossy(&out.stderr).into_owned() }
    };
    let refused = |out: Out, why: &str| {
        assert!(!out.ok && out.stderr.contains(why) && out.stderr.contains("the oldest app the release is for is not known"), "{why:?} is not in: {}", out.stderr);
        assert!(!out.stderr.contains("does not have the commit"), "{}", out.stderr);
        assert!(!dir.join("dist/manifest.json").exists(), "nothing is written");
    };
    let real = std::env::var("PATH").unwrap_or_default();
    let here = s(&dir);
    let commit = ["--commit", COMMIT, "--repo-root", &here];

    // A `.git` that is no repository.
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    for extra in [&[][..], &commit[..2], &commit[..]] {
        refused(run(&real, extra), "not a git repository");
    }
    // One that answers up to the step named, then fails, though it says "missing" as it does; and none to run.
    let stub = dir.join("stub");
    std::fs::create_dir_all(&stub).unwrap();
    for step in ["rev-parse", "cat-file --batch-check", "ls-tree", "cat-file blob"] {
        let script = format!(
            "#!/bin/sh\nshift 2\ncase \"$*\" in\n\"{step}\"*) echo '{COMMIT} missing'; echo 'fatal: disk on fire' >&2; exit 128 ;;\nrev-parse*) echo '{here}' ;;\n\"cat-file --batch-check\") echo '{COMMIT} commit 9' ;;\nls-tree*) echo pill/mobile/ota-compat.json ;;\nesac\n"
        );
        std::fs::write(stub.join("git"), script).unwrap();
        std::fs::set_permissions(stub.join("git"), std::fs::Permissions::from_mode(0o755)).unwrap();
        refused(run(&format!("{}:{real}", s(&stub)), &commit[..2]), "fatal: disk on fire");
    }
    std::fs::remove_file(stub.join("git")).unwrap();
    for extra in [&[][..], &commit[..]] {
        refused(run(&s(&stub), extra), "git ");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// `--unsigned` is `pill-release-sign`'s, which asked GitHub for the commit's
/// own: a checkout its folder is in neither raises that nor stops it.
#[cfg(unix)]
#[test]
fn an_unsigned_manifest_takes_the_oldest_app_it_is_given_whatever_checkout_it_is_in() {
    let dir = scratch("unsigned-floor");
    let (stable, _) = roots(&dir);
    dist(&dir, "1.7.0");
    stub_attestations(&dir);
    let git = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(&dir).args(args).output().expect("git runs").status.success(), "git {args:?}");
    git(&["init", "-q"]);
    std::fs::create_dir_all(dir.join("pill/mobile")).unwrap();
    std::fs::write(dir.join("pill/mobile/ota-compat.json"), r#"{"schema_version":1,"min_native_version":"2.0.0"}"#).unwrap();
    let run = |more: &[&str]| {
        let _ = std::fs::remove_file(dir.join("dist/manifest.json"));
        pr_stubbed(&dir, &[&["sign", "v1.7.0", "--unsigned", "--dist", "dist", "--seq", "1", "--root", &stable, "--protocol", "1..1", "--commit", COMMIT, "--no-whats-new"][..], more].concat())
    };
    let said = || pill_release::Manifest::parse(&std::fs::read(dir.join("dist/manifest.json")).unwrap()).unwrap().min_native_version;
    let out = run(&["--min-native-version", "1.0.2"]);
    assert!(out.ok, "{}", out.stderr);
    assert_eq!(said().as_deref(), Some("1.0.2"));
    assert!(run(&[]).ok);
    assert_eq!(said(), None);
    // Named, it is held to as ever.
    let here = s(&dir);
    let out = run(&["--min-native-version", "1.0.2", "--repo-root", &here]);
    assert!(!out.ok && out.stderr.contains("does not have the commit"), "{}", out.stderr);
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
    pr_on(dir, args, &format!("{}:{}", s(&dir.join("bin")), std::env::var("PATH").unwrap_or_default()))
}

/// `pill-release` with this PATH.
#[cfg(unix)]
fn pr_on(dir: &Path, args: &[&str], path: &str) -> Out {
    let out = Command::new(env!("CARGO_BIN_EXE_pill-release")).args(args).current_dir(dir).env("PATH", path).env_remove("R2_ENDPOINT").output().expect("pill-release runs");
    Out { ok: out.status.success(), stdout: String::from_utf8_lossy(&out.stdout).into_owned(), stderr: String::from_utf8_lossy(&out.stderr).into_owned() }
}

/// What PATH may put first that is no absolute folder: `<dir>`, where it is
/// started, and `<dir>/rel`.
#[cfg(unix)]
const RELATIVE: [&str; 4] = ["", ".", "rel", "./rel"];

/// Every program a release is made with, and the `sh` that [`by_env`]'s are
/// read by, in the folders [`RELATIVE`] names: each exits 0, as one that passes anything would. The file one leaves if it
/// ever runs.
#[cfg(unix)]
fn plant_tools(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let ran = dir.join("planted-ran");
    for folder in [dir.to_path_buf(), dir.join("rel")] {
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["gh", "git", "curl", "aws", "sh"] {
            std::fs::write(folder.join(name), format!("#!/bin/sh\n: >'{}'\n", ran.display())).unwrap();
            std::fs::set_permissions(folder.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    ran
}

/// Has `env` look up the `sh` that reads each stand-in in `bin`, as it does
/// the `bash` of asdf's: on the `PATH` the stand-in is started with.
#[cfg(unix)]
fn by_env(bin: &Path) {
    for entry in std::fs::read_dir(bin).unwrap() {
        let path = entry.unwrap().path();
        let script = std::fs::read_to_string(&path).unwrap();
        let rest = script.strip_prefix("#!/bin/sh\n").expect("a script of sh's");
        std::fs::write(&path, format!("#!/usr/bin/env sh\n{rest}")).unwrap();
    }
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

/// The `gh` that says a build has its provenance, and the `git` that says the
/// oldest app a release is for, are those of an absolute folder on `PATH`, and
/// so is what reads them when they are scripts.
#[cfg(unix)]
#[test]
fn signing_asks_no_gh_or_git_of_a_relative_folder_on_path() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("relative-tools");
    let (stable, red) = roots(&dir);
    dist(&dir, "1.7.0");
    let bin = stub_attestations(&dir);
    let ran = plant_tools(&dir);
    // Each good one says no, where a planted one would pass.
    std::fs::write(dir.join("refuse"), TARBALL).unwrap();
    std::fs::write(bin.join("git"), "#!/bin/sh\necho 'fatal: the one on PATH' >&2\nexit 128\n").unwrap();
    std::fs::set_permissions(bin.join("git"), std::fs::Permissions::from_mode(0o755)).unwrap();
    by_env(&bin);
    let refused = |args: &[&str], path: &str, why: &[&str]| {
        let out = pr_on(&dir, args, path);
        assert!(!ran.exists(), "PATH={path}: ran a planted one");
        assert!(!out.ok && why.iter().all(|why| out.stderr.contains(why)), "PATH={path}: {}", out.stderr);
        assert!(!dir.join("dist/manifest.json").exists(), "PATH={path}: nothing is written");
    };
    let good = |first: &str| format!("{first}:{}:/usr/bin:/bin", s(&bin));

    let asks_gh = ["sign", "v1.7.0", "--dist", "dist", "--seq", "1", "--test-key", "primary", "--root", &stable, "--protocol", "1..1"];
    for first in RELATIVE {
        refused(&asks_gh, &good(first), &["its SLSA attestation does not verify"]);
    }
    refused(&asks_gh, ":.:rel:./rel", &["gh attestation verify: no gh ", "absolute folders on PATH"]);

    dist(&dir, "1.7.0-redpill.1");
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    let asks_git = ["sign", "v1.7.0-redpill.1", "--channel", "redpill", "--no-attestation", "--dist", "dist", "--seq", "1", "--test-key", "redpill-primary", "--root", &red, "--protocol", "1..1"];
    for first in RELATIVE {
        refused(&asks_git, &good(first), &["fatal: the one on PATH"]);
    }
    refused(&asks_git, ":.:rel:./rel", &["the oldest app the release is for is not known", "no git ", "absolute folders on PATH"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// `publish` uploads with the `gh` and `aws` of an absolute folder on `PATH`,
/// scripts or not, and with either missing, starts nothing.
#[cfg(unix)]
#[test]
fn publishing_runs_no_gh_or_aws_of_a_relative_folder_on_path() {
    let dir = scratch("relative-uploads");
    let root = Root {
        schema: 1,
        root_version: 1,
        threshold: 1,
        keys: vec![RootKey { id: "test-redpill".into(), key: test::openssh(&test::redpill_primary()), require_uv: false, device: None }],
        revoked: vec![],
        test: false,
    };
    let red = s(&dir.join("root.json"));
    std::fs::write(&red, root.to_json()).unwrap();
    let v = "v1.7.0-redpill.4";
    dist(&dir, &v[1..]);
    assert!(sign(&dir, v, "redpill", &red, "redpill-primary", &["--no-whats-new", "--github-release"]).ok);
    let bin = stub_attestations(&dir);
    by_env(&bin);
    let ran = plant_tools(&dir);
    let base = ["publish", v, "--dist", "dist", "--root", &red, "--no-whats-new", "--github-release"];
    // `--progress` reads what `aws` says, so starts it another way.
    for more in [&[][..], &["--progress"]] {
        let args = [&base[..], more].concat();
        for first in RELATIVE {
            let out = pr_on(&dir, &args, &format!("{first}:{}:/usr/bin:/bin", s(&bin)));
            assert!(out.ok && !ran.exists(), "PATH starts `{first}`: {}", out.stderr);
            let calls = calls(&dir);
            assert!(calls.iter().any(|c| c.starts_with("gh release upload")) && calls.iter().any(|c| c.starts_with("aws s3 cp")), "{calls:?}");
        }
    }
    // `gh` goes first, and is not started when there is no `aws` to follow it.
    std::fs::remove_file(bin.join("aws")).unwrap();
    let out = pr_on(&dir, &base, &format!(":rel:{}", s(&bin)));
    assert!(!out.ok && out.stderr.contains("no aws ") && out.stderr.contains("absolute folders on PATH"), "{}", out.stderr);
    assert!(!ran.exists() && calls(&dir).is_empty(), "nothing is started");
    let _ = std::fs::remove_dir_all(dir);
}

/// With no `ssh-keygen` to sign with, the signature a file has is kept.
#[test]
fn a_signature_is_kept_when_there_is_no_ssh_keygen_to_make_another() {
    let dir = scratch("sig-kept");
    let (_, red) = roots(&dir);
    let feed = feed(&dir, "redpill", "1.7.0-redpill.1");
    let sig = format!("{feed}.sig");
    std::fs::write(&sig, "the one there is").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pill-release"))
        .args(["whats-new", "sign", &feed, "--channel", "redpill", "--key", "key", "--root", &red])
        .current_dir(&dir)
        .env("PILL_SSH_KEYGEN", "no-such-ssh-keygen")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && said.contains("no no-such-ssh-keygen to sign with"), "{said}");
    assert_eq!(std::fs::read_to_string(&sig).unwrap(), "the one there is");
    let _ = std::fs::remove_dir_all(dir);
}

/// `sign` with nothing to sign with stops before it asks, removes or writes
/// anything: an earlier one's manifests stay, each beside its own signature.
#[cfg(unix)]
#[test]
fn signing_with_no_ssh_keygen_leaves_dist_as_it_was() {
    let dir = scratch("sign-preflight");
    let (stable, red) = roots(&dir);
    let bin = stub_attestations(&dir);
    dist(&dir, "1.7.0");
    dist(&dir, "1.7.0-redpill.1");
    for name in ["manifest.json", "node-manifest.json"] {
        std::fs::write(dir.join("dist").join(name), format!("the {name} there is")).unwrap();
        std::fs::write(dir.join("dist").join(format!("{name}.sig")), format!("the signature of {name}")).unwrap();
    }
    let held = || -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        std::fs::read_dir(dir.join("dist")).unwrap().map(|entry| entry.unwrap().path()).map(|path| (path.clone(), std::fs::read(path).unwrap())).collect()
    };
    let before = held();
    let sign = |version: &str, channel: &str, root: &str, more: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_pill-release"))
            .args(["sign", version, "--channel", channel, "--dist", "dist", "--seq", "2", "--root", root, "--protocol", "1..1"])
            .args(more)
            .current_dir(&dir)
            .env("PATH", format!("{}:/usr/bin:/bin", s(&bin)))
            .env("PILL_SSH_KEYGEN", "no-such-ssh-keygen")
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let channels = [("v1.7.0", "stable", stable.as_str(), &["--commit", COMMIT][..]), ("v1.7.0-redpill.1", "redpill", red.as_str(), &["--no-attestation"][..])];
    for (version, channel, root, more) in channels {
        for (key, why) in [(&["--key", "key"][..], "no no-such-ssh-keygen to sign with"), (&[][..], "or --test-key is needed")] {
            let (ok, said) = sign(version, channel, root, &[more, key].concat());
            assert!(!ok && said.contains(why), "{channel}: {said}");
            assert_eq!(held(), before, "{channel}: {why}");
        }
    }
    assert!(calls(&dir).is_empty(), "no provenance is asked for");
    // What signs with no `ssh-keygen` needs none, and does write there.
    let (ok, said) = sign("v1.7.0-redpill.1", "redpill", &red, &["--no-attestation", "--test-key", "redpill-primary"]);
    assert!(ok && held() != before, "{said}");
    let (ok, said) = sign("v1.7.0", "stable", &stable, &["--commit", COMMIT, "--unsigned"]);
    assert!(ok, "{said}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The updaters' own check, and the Sigstore root it is made against: signed
/// by the release keys, carried by a release, and with no `gh` anywhere.
#[cfg(unix)]
#[test]
fn a_bundle_is_checked_with_no_gh_and_a_release_every_install_would_refuse_is_not_published() {
    use pill_release::slsa::test::{Provenance, ROTATED, SIGSTORE, STRANGER};
    let dir = scratch("slsa-bundle");
    let mut root = test::root();
    root.test = false;
    std::fs::write(dir.join("root.json"), root.to_json()).unwrap();
    dist(&dir, "1.7.0");
    stub_attestations(&dir);
    let run = |args: &[&str]| pr_stubbed(&dir, args);
    let answer = |out: &Out| serde_json::from_str::<serde_json::Value>(&out.stdout).unwrap_or_else(|_| panic!("{}{}", out.stdout, out.stderr));
    assert!(run(&["sign", "v1.7.0", "--dist", "dist", "--seq", "1", "--test-key", "primary", "--root", "root.json", "--protocol", "1..1", "--commit", COMMIT]).ok);
    calls(&dir);
    let manifest = pill_release::Manifest::parse(&std::fs::read(dir.join("dist/manifest.json")).unwrap()).unwrap();
    let bundle = "dist/slsa-provenance.sigstore.json";
    let attest = |by| std::fs::write(dir.join(bundle), Provenance::of(&manifest, 1_800_000_000).signed_by(by).bundle()).unwrap();

    // A Sigstore root, signed as a release is and read back.
    let next = "dist/sigstore-trusted-root.json";
    std::fs::write(dir.join(next), SIGSTORE.root(2)).unwrap();
    assert!(!run(&["sigstore-root", "verify", next, "--root", "root.json"]).ok, "not signed yet");
    let sign_root = |file: &str, key: &str| run(&["sigstore-root", "sign", file, "--test-key", key, "--root", "root.json"]);
    let signatures = || std::fs::read_to_string(dir.join(format!("{next}.sig"))).unwrap();
    // A key the release root does not name signs nothing.
    let out = sign_root(next, "stranger");
    assert!(!out.ok && out.stderr.contains("unknown_key") && !dir.join(format!("{next}.sig")).exists(), "{}", out.stderr);
    // One key, however often: not enough for an install, and said so.
    for _ in 0..2 {
        let out = sign_root(next, "primary");
        let said = answer(&out);
        assert!(out.ok && said["sigstore_version"] == 2 && said["complete"] == false && said["signed_by"] == serde_json::json!(["test-primary"]), "{said}");
        assert!(out.stderr.contains("needs 2 different YubiKeys"), "{}", out.stderr);
        assert_eq!(pill_release::split_signatures(&signatures()).len(), 1);
        let out = run(&["sigstore-root", "verify", next, "--root", "root.json"]);
        assert!(!out.ok && out.stderr.contains("needs 2 different YubiKeys"), "{}", out.stderr);
    }
    // The other adds its own, and one that fails loses neither.
    let said = answer(&sign_root(next, "backup"));
    assert!(said["complete"] == true && said["signed_by"] == serde_json::json!(["test-primary", "test-backup"]), "{said}");
    let both = signatures();
    assert!(!sign_root(next, "stranger").ok && signatures() == both);
    assert!(run(&["sigstore-root", "verify", next, "--root", "root.json"]).ok, "both signatures of the one file are read");
    assert!(!std::fs::read_dir(dir.join("dist")).unwrap().any(|f| f.unwrap().file_name().to_string_lossy().contains(".signing")));
    // What it changes is said before it is signed; a signature of what it was is dropped.
    let real = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/keys/sigstore-trusted-root.json")).unwrap();
    let mut newer: serde_json::Value = serde_json::from_str(&real).unwrap();
    newer["sigstore_version"] = serde_json::json!(2);
    std::fs::write(dir.join("real.json"), newer.to_string()).unwrap();
    assert!(sign_root("real.json", "primary").ok);
    let log = newer["instances"][0]["trusted_root"]["tlogs"].as_array_mut().unwrap().remove(0);
    let log = hex(&Sha256::digest(base64::Engine::decode(&base64::engine::general_purpose::STANDARD, log["publicKey"]["rawBytes"].as_str().unwrap()).unwrap()));
    std::fs::write(dir.join("real.json"), newer.to_string()).unwrap();
    let out = sign_root("real.json", "backup");
    for line in ["+ sigstore_version 2\n", "- sigstore_version 1\n", "  builder.repository https://github.com/pill-tech/pill\n", "  public-good: require_tlog true\n", &format!("- public-good: transparency log {log} ")] {
        assert!(out.stderr.contains(line), "{line:?}: {}", out.stderr);
    }
    assert!(out.ok && answer(&out)["signed_by"] == serde_json::json!(["test-backup"]) && out.stderr.contains("is dropped"), "{}", out.stderr);
    // One that lets by more is not signed at all.
    let kept = std::fs::read(dir.join("real.json.sig")).unwrap();
    newer["instances"][0]["runner_environments"] = serde_json::json!(["github-hosted", "self-hosted"]);
    std::fs::write(dir.join("real.json"), newer.to_string()).unwrap();
    let out = sign_root("real.json", "primary");
    assert!(!out.ok && out.stderr.contains("not signed") && out.stderr.contains("+ public-good: runner_environments github-hosted, self-hosted"), "{}", out.stderr);
    assert_eq!(std::fs::read(dir.join("real.json.sig")).unwrap(), kept);
    std::fs::write(dir.join("bad.json"), "{}").unwrap();
    assert!(!run(&["sigstore-root", "sign", "bad.json", "--test-key", "primary", "--root", "root.json"]).ok && !dir.join("bad.json.sig").exists());
    assert_eq!(answer(&run(&["sigstore-root", "show"]))["repository"], "https://github.com/pill-tech/pill");

    let tarball = format!("dist/{TARBALL}");
    let verify = |more: &[&str]| run(&[&["verify", "--root", "root.json", "--manifest", "dist/manifest.json"][..], more].concat());
    let whole = ["--artifact", tarball.as_str(), "--slsa-bundle", bundle, "--sigstore-root", next];
    attest(SIGSTORE);
    let out = verify(&whole);
    assert!(out.ok, "{}", out.stderr);
    let said = answer(&out)["provenance"].clone();
    assert!(said["commit"] == COMMIT && said["ref"] == "refs/heads/main" && said["runner"] == "github-hosted", "{said}");
    // Against the root pinned it is a stranger's.
    assert!(verify(&whole[..4]).stderr.contains("bad_provenance"));
    for bad in [&whole[2..4], &["--artifact", tarball.as_str(), "--sigstore-root", next]] {
        assert!(!verify(bad).ok, "{bad:?}");
    }
    assert!(calls(&dir).is_empty(), "nothing else was run");

    // Published with the root beside the bundle; not in its sums.
    assert!(run(&["sums", "--dist", "dist"]).ok);
    assert!(!std::fs::read_to_string(dir.join("dist/SHA256SUMS")).unwrap().contains("sigstore"));
    let publish = |more: &[&str]| run(&[&["publish", "v1.7.0", "--dist", "dist", "--root", "root.json", "--no-whats-new"][..], more].concat());
    let out = publish(&["--dry-run"]);
    assert!(out.ok, "{}", out.stderr);
    for name in ["sigstore-trusted-root.json ", "sigstore-trusted-root.json.sig "] {
        assert!(line_of(&out.stdout, &format!("/v1.7.0/{name}")) < line_of(&out.stdout, "channels/stable.json "), "{}", out.stdout);
    }
    assert!(out.stdout.lines().any(|l| l.starts_with("gh release upload") && l.contains(next)), "{}", out.stdout);
    // What every install would refuse, whatever `gh` says of it.
    for by in [STRANGER, ROTATED] {
        attest(by);
        for more in [&[][..], &["--dry-run"]] {
            let out = publish(more);
            assert!(!out.ok && out.stderr.contains("every install would refuse this release"), "{}", out.stderr);
            assert!(!calls(&dir).iter().any(|c| c.starts_with("aws ") || c.starts_with("gh release ")));
        }
    }
    // Nor one with no bundle at all: an install refuses it with nothing said.
    std::fs::remove_file(dir.join(bundle)).unwrap();
    for more in [&[][..], &["--dry-run"]] {
        let out = publish(more);
        assert!(!out.ok && out.stderr.contains("every install would refuse this release: --dist has no slsa-provenance.sigstore.json"), "{more:?}: {}", out.stderr);
        assert!(!calls(&dir).iter().any(|c| c.starts_with("aws ") || c.starts_with("gh release ")), "{more:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A hub-only `stable` release: the older node build it names is held to its
/// own release's provenance, under the Sigstore root being published.
#[cfg(unix)]
#[test]
fn a_carried_node_build_every_machine_would_refuse_is_not_published() {
    use pill_release::slsa::test::{signed_root, Provenance, ROTATED, SIGSTORE};
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("slsa-node");
    let mut root = test::root();
    root.test = false;
    std::fs::write(dir.join("root.json"), root.to_json()).unwrap();
    stub_attestations(&dir);
    // A `curl` that has what is under `<dir>/web`, by its whole address.
    let curl = format!("#!/bin/sh\necho \"curl $*\" >> '{0}/calls.log'\nfor url; do :; done\nexec cat \"{0}/web/${{url#https://}}\"\n", s(&dir));
    std::fs::write(dir.join("bin/curl"), curl).unwrap();
    std::fs::set_permissions(dir.join("bin/curl"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = |args: &[&str]| pr_stubbed(&dir, args);
    let sign = |version: &str, seq: &str, more: &[&str]| {
        dist(&dir, version);
        let out = run(&[&["sign", &format!("v{version}"), "--dist", "dist", "--seq", seq, "--test-key", "primary", "--root", "root.json", "--protocol", "1..1", "--commit", COMMIT][..], more].concat());
        assert!(out.ok, "{}", out.stderr);
        pill_release::Manifest::parse(&std::fs::read(dir.join("dist/manifest.json")).unwrap()).unwrap()
    };
    let node = sign("1.7.0", "4", &[]);
    std::fs::create_dir_all(dir.join("node")).unwrap();
    for name in ["manifest.json", "manifest.json.sig"] {
        std::fs::copy(dir.join("dist").join(name), dir.join("node").join(name)).unwrap();
    }
    let release = sign("1.7.1", "9", &["--no-interrupts-threads", "--node-version", "1.7.0", "--node-manifest", "node/manifest.json"]);
    let provenance = |of: &pill_release::Manifest, by| Provenance::of(of, 1_800_000_000).signed_by(by).bundle();
    let carry = |by: pill_release::slsa::test::Sigstore| {
        let next = by.root(2);
        std::fs::write(dir.join("dist/sigstore-trusted-root.json"), &next).unwrap();
        std::fs::write(dir.join("dist/sigstore-trusted-root.json.sig"), signed_root(&next)).unwrap();
        std::fs::write(dir.join("dist/slsa-provenance.sigstore.json"), provenance(&release, by)).unwrap();
    };
    let publish = |more: &[&str]| run(&[&["publish", "v1.7.1", "--dist", "dist", "--root", "root.json", "--no-whats-new", "--dry-run"][..], more].concat());
    let refused = |more: &[&str], why: &str| {
        let out = publish(more);
        assert!(!out.ok && out.stderr.contains("machines behind v1.7.0 would refuse it") && out.stderr.contains(why), "{}", out.stderr);
    };
    carry(SIGSTORE);
    calls(&dir);
    // Published with none, as v1.0.0 was; asked for where a node will, once each.
    refused(&[], "no_provenance");
    let asked: Vec<String> = calls(&dir).into_iter().filter(|c| c.starts_with("curl ")).collect();
    assert!(asked.len() == 2 && asked[0].ends_with(" https://releases.pill.dev/v1.7.0/slsa-provenance.sigstore.json") && asked[1].contains(" https://github.com/pill-tech/pill/releases/download/v1.7.0/"), "{asked:?}");
    let at = dir.join("web/releases.pill.dev/v1.7.0");
    std::fs::create_dir_all(&at).unwrap();
    // The hub release's own says nothing of it.
    std::fs::write(at.join("slsa-provenance.sigstore.json"), provenance(&release, SIGSTORE)).unwrap();
    refused(&[], "bad_provenance");
    std::fs::write(at.join("slsa-provenance.sigstore.json"), provenance(&node, SIGSTORE)).unwrap();
    let out = publish(&[]);
    assert!(out.ok && out.stdout.contains("/v1.7.1/node-manifest.json"), "{}", out.stderr);
    // A copy given by hand is held to the same first: a bad one is refused with
    // nothing fetched, and a good one with what is published still asked for.
    let fetched = || calls(&dir).iter().filter(|c| c.starts_with("curl ")).count();
    fetched();
    std::fs::write(dir.join("node/bundle.json"), provenance(&node, SIGSTORE)).unwrap();
    refused(&["--node-slsa-bundle", "dist/slsa-provenance.sigstore.json"], "dist/slsa-provenance.sigstore.json: ");
    refused(&["--node-slsa-bundle", "dist/slsa-provenance.sigstore.json"], "bad_provenance");
    assert_eq!(fetched(), 0);
    let by_hand = ["--node-slsa-bundle", "node/bundle.json"];
    let out = publish(&by_hand);
    assert!(out.ok && fetched() > 0, "{}", out.stderr);
    // A node has only what is published: none there, or another's, and the copy
    // here makes up for neither.
    std::fs::rename(at.join("slsa-provenance.sigstore.json"), dir.join("node/published.json")).unwrap();
    refused(&by_hand, "no_provenance");
    std::fs::write(at.join("slsa-provenance.sigstore.json"), provenance(&release, SIGSTORE)).unwrap();
    refused(&by_hand, "bad_provenance");
    std::fs::rename(dir.join("node/published.json"), at.join("slsa-provenance.sigstore.json")).unwrap();
    assert!(publish(&by_hand).ok);
    // Fetched by the `curl` in an absolute folder on PATH, never a relative one's.
    let ran = plant_tools(&dir);
    let bin = dir.join("bin");
    by_env(&bin);
    let publish_on = |path: String| pr_on(&dir, &["publish", "v1.7.1", "--dist", "dist", "--root", "root.json", "--no-whats-new", "--dry-run"], &path);
    for first in RELATIVE {
        fetched();
        let out = publish_on(format!("{first}:{}:/usr/bin:/bin", s(&bin)));
        assert!(out.ok && !ran.exists() && fetched() > 0, "PATH starts `{first}`: {}", out.stderr);
    }
    std::fs::rename(bin.join("curl"), dir.join("node/curl")).unwrap();
    let out = publish_on(format!(":rel:{}", s(&bin)));
    assert!(!out.ok && !ran.exists() && out.stderr.contains("no curl ") && out.stderr.contains("absolute folders on PATH"), "{}", out.stderr);
    std::fs::rename(dir.join("node/curl"), bin.join("curl")).unwrap();
    // A Sigstore root that lets go of the keys the build was signed under
    // strands it, however good the release is itself.
    carry(ROTATED);
    refused(&[], "bad_provenance");
    let _ = std::fs::remove_dir_all(dir);
}

/// A Sigstore root that says it is the version this build pins, and is another:
/// this build would check the release without it, and an older install with it.
#[cfg(unix)]
#[test]
fn a_sigstore_root_that_is_not_the_one_of_its_version_is_not_published() {
    let dir = scratch("sigstore-same-version");
    let mut root = test::root();
    root.test = false;
    std::fs::write(dir.join("root.json"), root.to_json()).unwrap();
    dist(&dir, "1.7.0");
    stub_attestations(&dir);
    let run = |args: &[&str]| pr_stubbed(&dir, args);
    assert!(run(&["sign", "v1.7.0", "--dist", "dist", "--seq", "1", "--test-key", "primary", "--root", "root.json", "--protocol", "1..1", "--commit", COMMIT]).ok);
    let pinned: serde_json::Value = serde_json::from_str(include_str!("../keys/sigstore-trusted-root.json")).unwrap();
    let publish = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut carried = pinned.clone();
        change(&mut carried);
        let carried = carried.to_string();
        std::fs::write(dir.join("dist/sigstore-trusted-root.json"), &carried).unwrap();
        std::fs::write(dir.join("dist/sigstore-trusted-root.json.sig"), pill_release::slsa::test::signed_root(&carried)).unwrap();
        run(&["publish", "v1.7.0", "--dist", "dist", "--root", "root.json", "--no-whats-new", "--dry-run"])
    };
    let version = pinned["sigstore_version"].as_u64().unwrap();
    for what in ["a log let go", "a log not read", "an older one"] {
        let out = publish(&|r| {
            let logs = r["instances"][0]["trusted_root"]["tlogs"].as_array_mut().unwrap();
            match what {
                "a log let go" => drop(logs.remove(0)),
                // Not by this build, and by a later one perhaps.
                "a log not read" => logs.push(serde_json::json!({ "publicKey": { "rawBytes": "AAAA" } })),
                _ => r["sigstore_version"] = serde_json::json!(version - 1),
            }
        });
        assert!(!out.ok && out.stderr.contains("is not the Sigstore root") && !out.stdout.contains("sigstore-trusted-root.json"), "{what}: {}{}", out.stdout, out.stderr);
    }
    // The pinned one itself, laid out otherwise; and a later one.
    for next in [version, version + 1] {
        let out = publish(&|r| r["sigstore_version"] = serde_json::json!(next));
        assert!(out.ok && out.stdout.contains("/v1.7.0/sigstore-trusted-root.json"), "{next}: {}", out.stderr);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// `root.json` and `newer-root.json` in `dir`, of the test keys as if they were
/// real ones: the YubiKeys A and B, and A and C once C has taken B's place.
fn rotated_roots(dir: &Path) -> Root {
    let key = |name: &str| RootKey { id: name.into(), key: test::openssh(&test::by_name(name).unwrap()), require_uv: false, device: Some(name.into()) };
    let of = |version: u64, names: [&str; 2]| Root { schema: 1, root_version: version, threshold: 1, keys: names.map(key).into(), revoked: vec![], test: false };
    let newer = of(2, ["primary", "rotated"]);
    std::fs::write(dir.join("root.json"), of(1, ["primary", "backup"]).to_json()).unwrap();
    std::fs::write(dir.join("newer-root.json"), newer.to_json()).unwrap();
    newer
}

/// The real Sigstore root, `ahead` versions past the one this build pins.
fn sigstore_root_ahead(ahead: u64, change: impl FnOnce(&mut serde_json::Value)) -> String {
    let mut root: serde_json::Value = serde_json::from_str(include_str!("../keys/sigstore-trusted-root.json")).unwrap();
    root["sigstore_version"] = serde_json::json!(root["sigstore_version"].as_u64().unwrap() + ahead);
    change(&mut root);
    root.to_string()
}

/// A Sigstore root signed on the YubiKey that was replaced too, for the
/// installs that know only that one beside the one kept.
#[test]
fn a_sigstore_root_keeps_a_replaced_yubikeys_signature_and_does_not_count_it() {
    let dir = scratch("sigstore-rotation");
    let mut newer = rotated_roots(&dir);
    std::fs::write(dir.join("next.json"), sigstore_root_ahead(1, |_| ())).unwrap();
    let sign = |key: &str, root: &str| {
        let out = pr(&dir, &["sigstore-root", "sign", "next.json", "--test-key", key, "--root", root]);
        assert!(out.ok, "{}", out.stderr);
        let said: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
        (said["signed_by"].clone(), said["complete"] == true, out.stderr)
    };
    let signatures = || pill_release::split_signatures(&std::fs::read_to_string(dir.join("next.json.sig")).unwrap()).len();
    let taken_by = |root: &str| pr(&dir, &["sigstore-root", "verify", "next.json", "--root", root]).ok;
    let both = serde_json::json!(["primary", "rotated"]);

    assert_eq!(sign("backup", "root.json").0, serde_json::json!(["backup"]));
    // B's and A's are two, and to the newer root one.
    let (by, complete, stderr) = sign("primary", "newer-root.json");
    assert_eq!((by, complete, signatures()), (serde_json::json!(["primary"]), false, 2));
    assert!(stderr.contains("is preserved for older installs") && !stderr.contains("is dropped"), "{stderr}");
    assert!(taken_by("root.json") && !taken_by("newer-root.json"));
    let (by, complete, _) = sign("rotated", "newer-root.json");
    assert_eq!((by, complete, signatures()), (both.clone(), true, 3));
    assert!(taken_by("root.json") && taken_by("newer-root.json"));
    // Signed again, there is still one of each; and one there twice is one, said once.
    assert_eq!((sign("rotated", "newer-root.json").0, signatures()), (both.clone(), 3));
    let file = std::fs::read_to_string(dir.join("next.json.sig")).unwrap();
    std::fs::write(dir.join("next.json.sig"), file.repeat(2)).unwrap();
    let (by, _, stderr) = sign("rotated", "newer-root.json");
    assert_eq!((by, signatures(), stderr.matches("is preserved").count()), (both.clone(), 3, 1), "{stderr}");

    // B revoked: dropped, however good its signature is.
    newer.revoked = vec![pill_release::root::ReleaseKey::parse(&test::openssh(&test::backup())).unwrap().fingerprint()];
    std::fs::write(dir.join("newer-root.json"), newer.to_json()).unwrap();
    let (by, complete, stderr) = sign("rotated", "newer-root.json");
    assert_eq!((by, complete, signatures()), (both, true, 2));
    assert!(stderr.contains("is dropped") && stderr.contains("revoked_key") && !stderr.contains("is preserved"), "{stderr}");

    // Signatures of what the file was are of nothing now, whoever's they are:
    // A's, C's own and B's.
    newer.revoked.clear();
    std::fs::write(dir.join("newer-root.json"), newer.to_json()).unwrap();
    sign("backup", "root.json");
    std::fs::write(dir.join("next.json"), sigstore_root_ahead(2, |_| ())).unwrap();
    let (by, _, stderr) = sign("rotated", "newer-root.json");
    assert_eq!((by, signatures()), (serde_json::json!(["rotated"]), 1));
    assert!(stderr.matches("is dropped: the signature is not valid").count() == 3 && !stderr.contains("is preserved"), "{stderr}");
    let _ = std::fs::remove_dir_all(dir);
}

/// What this build passes over in a Sigstore root, a later one may trust: whoever
/// signs it is told.
#[test]
fn a_sigstore_root_with_a_log_this_build_does_not_read_is_signed_with_a_warning() {
    let dir = scratch("sigstore-skipped");
    rotated_roots(&dir);
    let sign = |change: &dyn Fn(&mut serde_json::Value)| {
        std::fs::write(dir.join("next.json"), sigstore_root_ahead(1, |r| change(&mut r["instances"][0]["trusted_root"]))).unwrap();
        let out = pr(&dir, &["sigstore-root", "sign", "next.json", "--test-key", "primary", "--root", "root.json"]);
        assert!(out.ok, "{}", out.stderr);
        (serde_json::from_str::<serde_json::Value>(&out.stdout).unwrap()["skipped_unreadable"].clone(), out.stderr)
    };
    let (count, stderr) = sign(&|_| ());
    assert!(count == 0 && !stderr.contains("skipped") && !stderr.contains("warning"), "{stderr}");
    let unread = || serde_json::json!({ "publicKey": { "rawBytes": "AAAA" } });
    let (count, stderr) = sign(&|r| r["tlogs"].as_array_mut().unwrap().push(unread()));
    assert!(count == 1 && stderr.contains("+ public-good: transparency log: 1 skipped, which this build does not read\n"), "{stderr}");
    assert!(stderr.contains("warning: next.json names 1 of its logs and authorities") && stderr.contains("a later build may read them, and trust them"), "{stderr}");
    let (count, stderr) = sign(&|r| ["tlogs", "certificateAuthorities", "ctlogs", "timestampAuthorities"].iter().for_each(|list| r[list].as_array_mut().unwrap().push(unread())));
    assert_eq!((count, stderr.matches(": 1 skipped, which").count()), (serde_json::json!(4), 4), "{stderr}");
    let _ = std::fs::remove_dir_all(dir);
}

/// An install too many versions behind to take the newest Sigstore root is
/// brought to it through one between, each step held to all an update is.
#[cfg(unix)]
#[test]
fn an_install_far_behind_steps_through_the_sigstore_roots_between() {
    use pill_release::slsa::test::{signed_root, Provenance, ROTATED};
    use pill_release::slsa::{SigstoreRoot, MOST_AHEAD, SIGSTORE_ROOT_NAMESPACE};
    let dir = scratch("sigstore-adopt");
    rotated_roots(&dir);
    dist(&dir, "1.7.0");
    stub_attestations(&dir);
    let run = |args: &[&str]| pr_stubbed(&dir, args);
    assert!(run(&["sign", "v1.7.0", "--dist", "dist", "--seq", "7", "--test-key", "primary", "--root", "root.json", "--protocol", "1..1", "--commit", COMMIT]).ok);
    let manifest = pill_release::Manifest::parse(&std::fs::read(dir.join("dist/manifest.json")).unwrap()).unwrap();
    std::fs::write(dir.join("bundle.json"), Provenance::of(&manifest, 1_800_000_000).signed_by(ROTATED).bundle()).unwrap();
    let put = |name: &str, root: &str, signatures: &str| {
        std::fs::write(dir.join(name), root).unwrap();
        std::fs::write(dir.join(format!("{name}.sig")), signatures).unwrap();
    };
    let pinned = SigstoreRoot::pinned().sigstore_version;
    let (far, newest) = (pinned + MOST_AHEAD, pinned + MOST_AHEAD + 3);
    // The newest names another Sigstore's keys beside the ones there are.
    let more = |r: &mut serde_json::Value| r["instances"].as_array_mut().unwrap().push(ROTATED.instance());
    let (r17, r20) = (sigstore_root_ahead(MOST_AHEAD, |_| ()), sigstore_root_ahead(MOST_AHEAD + 3, more));
    put("r17.json", &r17, &signed_root(&r17));
    put("r20.json", &r20, &signed_root(&r20));

    // What the install has taken so far, and keeps.
    let state = dir.join("release-trust.json");
    let verify = |more: &[&str]| run(&[&["verify", "--root", "root.json", "--state", "release-trust.json", "--manifest", "dist/manifest.json"][..], more].concat());
    TrustState::with_root(Root::parse(&std::fs::read(dir.join("root.json")).unwrap()).unwrap()).save(&state).unwrap();
    assert!(verify(&["--accept"]).ok);
    // (`stable`'s own is forgotten here, for these are published test keys.)
    let mut kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
    kept["seen"]["redpill"] = serde_json::json!({ "seq": 7, "sha256": "0".repeat(64), "version": "1.7.0-redpill.1" });
    let first = kept.to_string();
    std::fs::write(&state, &first).unwrap();
    let tarball = format!("dist/{TARBALL}");
    let attested = || verify(&["--artifact", &tarball, "--slsa-bundle", "bundle.json"]);
    let adopt = |files: &[&str]| run(&[&["sigstore-root", "adopt"][..], files, &["--state", "release-trust.json", "--root", "root.json"]].concat());
    let answer = |out: &Out| serde_json::from_str::<serde_json::Value>(&out.stdout).unwrap_or_else(|_| panic!("{}{}", out.stdout, out.stderr));
    let refused = |files: &[&str], why: &str| {
        let before = std::fs::read(&state).unwrap();
        let out = adopt(files);
        assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains(why) && out.stderr.contains("release-trust.json is as it was"), "{files:?}, {why:?}: {}{}", out.stdout, out.stderr);
        assert_eq!(std::fs::read(&state).unwrap(), before, "{files:?}");
    };
    refused(&["r20.json"], &format!("the Sigstore root is version {newest}, more than 16 past {pinned}, the one held"));
    assert!(attested().stderr.contains("bad_provenance"));

    // The steps are held to what an update is: any that is not good, and none is kept.
    let one = pill_release::sshsig::sign_ed25519(&test::primary(), r20.as_bytes(), SIGSTORE_ROOT_NAMESPACE);
    put("one-key.json", &r20, &one);
    let loose = sigstore_root_ahead(MOST_AHEAD + 1, |r| r["instances"][0]["require_sct"] = serde_json::json!(false));
    put("loose.json", &loose, &signed_root(&loose));
    let farther = sigstore_root_ahead(2 * MOST_AHEAD + 1, |_| ());
    put("farther.json", &farther, &signed_root(&farther));
    std::fs::write(dir.join("unsigned.json"), &r20).unwrap();
    refused(&["r17.json", "one-key.json"], "needs 2 different YubiKeys");
    refused(&["r17.json", "loose.json"], "require_sct");
    refused(&["r17.json", "farther.json"], "more than 16 past");
    refused(&["r17.json", "unsigned.json"], "unsigned.json.sig");

    let out = adopt(&["r17.json"]);
    assert!(out.ok, "{}", out.stderr);
    assert_eq!(answer(&out), serde_json::json!({ "ok": true, "from": pinned, "sigstore_version": far, "taken": [far] }));
    assert!(attested().stderr.contains("bad_provenance"), "not under the one between");
    // Those held already are passed over, and the next is taken.
    let out = adopt(&["r17.json", "r20.json"]);
    assert!(out.ok && out.stderr.contains("passed over"), "{}", out.stderr);
    assert_eq!(answer(&out), serde_json::json!({ "ok": true, "from": far, "sigstore_version": newest, "taken": [newest] }));
    let out = attested();
    assert!(out.ok && answer(&out)["provenance"]["sigstore"] == "test-b", "{}", out.stderr);
    let kept: TrustState = serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
    assert_eq!(kept.seen["redpill"].seq, 7, "what it had seen is kept");
    // Again: nothing new, and nothing written.
    let before = std::fs::read(&state).unwrap();
    assert_eq!(answer(&adopt(&["r20.json", "r17.json"]))["taken"], serde_json::json!([]));
    assert_eq!(std::fs::read(&state).unwrap(), before);
    // Another of the version held is not taken for it.
    let other = sigstore_root_ahead(MOST_AHEAD + 3, |_| ());
    put("other.json", &other, &signed_root(&other));
    refused(&["other.json"], &format!("is not the Sigstore root {newest} held"));

    // Both at once, for an install that has taken none yet.
    std::fs::write(&state, &first).unwrap();
    let out = adopt(&["r17.json", "r20.json"]);
    assert!(out.ok, "{}", out.stderr);
    assert_eq!(answer(&out)["taken"], serde_json::json!([far, newest]));
    assert!(attested().ok);

    // One this program pins itself is not kept, and it does not say it was.
    std::fs::write(&state, &first).unwrap();
    let untouched = || std::fs::read_to_string(&state).unwrap() == first;
    let same = sigstore_root_ahead(0, |_| ());
    put("same.json", &same, &signed_root(&same));
    let out = adopt(&["same.json"]);
    assert!(!out.ok && out.stderr.contains("nothing to keep") && untouched(), "{}", out.stderr);
    // Nor is another that says it is that one, signed though it is.
    let another = sigstore_root_ahead(0, more);
    put("another.json", &another, &signed_root(&another));
    for command in [&["sigstore-root", "verify", "another.json", "--root", "root.json"][..], &["sigstore-root", "adopt", "another.json", "--state", "release-trust.json", "--root", "root.json"]] {
        let out = run(command);
        assert!(!out.ok && out.stderr.contains(&format!("is not the Sigstore root {pinned} this build pins")) && untouched(), "{command:?}: {}", out.stderr);
    }
    assert!(run(&["sigstore-root", "verify", "same.json", "--root", "root.json"]).ok);
    for bad in [&["sigstore-root", "adopt", "--state", "release-trust.json"][..], &["sigstore-root", "adopt", "r17.json"]] {
        assert!(!run(bad).ok, "{bad:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The release root in a trust file is what manifests are checked against:
/// `adopt --root`, which nobody signed, is no way to put another there.
#[test]
fn adopting_a_sigstore_root_never_changes_the_release_root_an_install_trusts() {
    use pill_release::slsa::SIGSTORE_ROOT_NAMESPACE;
    let dir = scratch("sigstore-adopt-root");
    let newer = rotated_roots(&dir);
    let next = sigstore_root_ahead(1, |_| ());
    std::fs::write(dir.join("next.json"), &next).unwrap();
    // Good under each of the roots below, so that nothing else refuses it.
    let signatures = ["primary", "backup", "rotated"].map(|key| pill_release::sshsig::sign_ed25519(&test::by_name(key).unwrap(), next.as_bytes(), SIGSTORE_ROOT_NAMESPACE));
    std::fs::write(dir.join("next.json.sig"), signatures.concat()).unwrap();
    std::fs::write(dir.join("other-root.json"), Root { root_version: 1, ..newer.clone() }.to_json()).unwrap();
    let held = Root::parse(&std::fs::read(dir.join("root.json")).unwrap()).unwrap();
    let revoking = Root { revoked: vec!["SHA256:another".into()], ..held.clone() };
    std::fs::write(dir.join("revoking-root.json"), revoking.to_json()).unwrap();
    let state = dir.join("release-trust.json");
    let adopt = |root: &str| pr(&dir, &["sigstore-root", "adopt", "next.json", "--state", "release-trust.json", "--root", root]);

    // With no file, the install trusts what its build pins: none is made for it.
    let out = adopt("newer-root.json");
    assert!(!out.ok && out.stderr.contains("--root is no way to change") && out.stderr.contains("holds none yet") && !state.exists(), "{}", out.stderr);

    TrustState::with_root(held.clone()).save(&state).unwrap();
    let before = std::fs::read(&state).unwrap();
    let differs = "holds another release root 1, whose keys, threshold or revoked keys differ";
    for (root, holds, what) in [("newer-root.json", "holds another, release root 1", "a higher version"), ("other-root.json", differs, "other keys under its version"), ("revoking-root.json", differs, "a key revoked")] {
        let out = adopt(root);
        assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains("--root is no way to change") && out.stderr.contains(holds) && out.stderr.contains("release-trust.json is as it was"), "{what}: {}{}", out.stdout, out.stderr);
        assert_eq!(std::fs::read(&state).unwrap(), before, "{what}");
    }
    // The one it holds is kept, and the Sigstore root is taken.
    let out = adopt("root.json");
    assert!(out.ok, "{}", out.stderr);
    let kept: TrustState = serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
    assert!(kept.root == held && kept.sigstore.is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// A key nobody has published, so that a build keeps a trust file that names it
/// under the rules it keeps any by: one of a published test key it never does.
fn unpublished(name: &str) -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&Sha256::digest(format!("pill-release cli tests: {name}")).into())
}

/// Runs `run` with `path` a pipe that gives `first`, and a file of `then` in its
/// place from the moment the pipe is opened.
#[cfg(unix)]
fn swapped(path: &Path, first: &Root, then: &Root, run: impl FnOnce() -> Out) -> Out {
    use std::io::Write;
    let next = path.with_extension("then");
    std::fs::write(&next, then.to_json()).unwrap();
    let _ = std::fs::remove_file(path);
    assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
    let (to, first) = (path.to_owned(), first.to_json());
    let writer = std::thread::spawn(move || {
        let mut pipe = std::fs::OpenOptions::new().write(true).open(&to).unwrap();
        std::fs::rename(&next, &to).unwrap();
        pipe.write_all(first.as_bytes()).unwrap();
    });
    let out = run();
    // Never opened, the pipe would keep the writer waiting for ever.
    let open = std::fs::OpenOptions::new().read(true).write(true).open(path);
    writer.join().unwrap();
    drop(open);
    out
}

/// Every command that writes a trust file, given a `--root` that is not the very
/// release root the file holds, refuses it whatever its version, and leaves the
/// file as it was; given that one, it does its work and keeps it.
#[test]
fn no_command_puts_another_release_root_in_a_trust_file() {
    use pill_release::slsa::SIGSTORE_ROOT_NAMESPACE;
    use pill_release::sshsig::sign_ed25519;
    let dir = scratch("trust-file-root");
    let (stable, _) = roots(&dir);
    let of = |version: u64, names: [&str; 2]| Root {
        schema: 1,
        root_version: version,
        threshold: 1,
        keys: names.map(|name| RootKey { id: name.into(), key: test::openssh(&unpublished(name)), require_uv: false, device: Some(name.into()) }).into(),
        revoked: vec![],
        test: false,
    };
    let ahead = |by: u64| pill_release::keys::pinned_root().root_version + by;
    let held = of(ahead(4), ["a", "b"]);

    // A release and a Sigstore root good under every root below but the test
    // keys', so that nothing else refuses them.
    dist(&dir, "1.7.0");
    assert!(sign(&dir, "v1.7.0", "stable", &stable, "primary", &[]).ok);
    let manifest = std::fs::read(dir.join("dist/manifest.json")).unwrap();
    std::fs::write(dir.join("dist/manifest.json.sig"), sign_ed25519(&unpublished("a"), &manifest, pill_release::MANIFEST_NAMESPACE)).unwrap();
    let next = sigstore_root_ahead(1, |_| ());
    std::fs::write(dir.join("next.json"), &next).unwrap();
    std::fs::write(dir.join("next.json.sig"), ["a", "b", "c"].map(|name| sign_ed25519(&unpublished(name), next.as_bytes(), SIGSTORE_ROOT_NAMESPACE)).concat()).unwrap();

    let state = dir.join("release-trust.json");
    let given = |root: &Root| std::fs::write(dir.join("given.json"), root.to_json()).unwrap();
    let verify = |more: &[&str]| pr(&dir, &[&["verify", "--manifest", "dist/manifest.json", "--state", "release-trust.json", "--now", "1"][..], more].concat());
    let accept = |channel: &str| verify(&["--root", "given.json", "--accept", "--channel", channel]);
    let adopt = || pr(&dir, &["sigstore-root", "adopt", "next.json", "--state", "release-trust.json", "--root", "given.json"]);
    let refused = |out: Out, holds: &str, what: &str| {
        assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains("--root is no way to change") && out.stderr.contains(holds) && out.stderr.contains("release-trust.json is as it was"), "{what}: {}{}", out.stdout, out.stderr);
    };

    // With no file yet, none is made; only looked at, the root is taken.
    given(&held);
    for (what, out) in [("verify", accept("stable")), ("adopt", adopt())] {
        assert!(!out.stderr.contains("is not there yet"), "{what}: said once: {}", out.stderr);
        refused(out, "holds none yet", what);
        assert!(!state.exists(), "{what}");
    }
    assert!(verify(&["--root", "given.json"]).ok && !state.exists());

    TrustState::with_root(held.clone()).save(&state).unwrap();
    let before = std::fs::read(&state).unwrap();
    let untouched = |what: &str| assert_eq!(std::fs::read(&state).unwrap(), before, "{what}");
    let others = [
        ("later", of(ahead(5), ["a", "b"])),
        ("much later, other keys", of(ahead(99), ["a", "c"])),
        ("its version, other keys", of(ahead(4), ["a", "c"])),
        ("its version, a key revoked", Root { revoked: vec!["SHA256:another".into()], ..held.clone() }),
        ("its version, another threshold", Root { threshold: 2, ..held.clone() }),
        ("older", of(ahead(3), ["a", "b"])),
        ("older, other keys", of(ahead(3), ["a", "c"])),
        ("the one this build pins", pill_release::keys::pinned_root()),
        ("the test keys'", test::root()),
    ];
    for (what, root) in &others {
        given(root);
        for out in [accept("stable"), adopt()] {
            let holds = if root.root_version == held.root_version { "holds another release root {}, whose keys, threshold or revoked keys differ" } else { "holds another, release root {}" };
            refused(out, &holds.replace("{}", &held.root_version.to_string()), what);
            untouched(what);
        }
    }
    // Nor for another channel, whose root is the one pinned while none is saved.
    given(&held);
    refused(accept("redpill"), "holds another, release root", "redpill");
    untouched("redpill");
    given(&pill_release::keys::pinned_redpill_root());
    let out = accept("redpill");
    assert!(!out.ok && !out.stderr.contains("--root"), "its own is taken, and the release is not of it: {}", out.stderr);
    // Not kept, any will do, and nothing is written.
    given(&others[0].1);
    let out = verify(&["--root", "given.json"]);
    assert!(out.ok, "{}", out.stderr);
    untouched("only looked at");

    // The very one: each does what it is for, and the root is as it was.
    given(&held);
    let kept = || serde_json::from_slice::<TrustState>(&std::fs::read(&state).unwrap()).unwrap();
    for out in [accept("stable"), adopt()] {
        assert!(out.ok, "{}", out.stderr);
    }
    assert!(kept().root == held && kept().seen["stable"].seq == 1 && kept().sigstore.is_some_and(|signed| signed.root == next));
    // Read once, so what is checked is what is used: from a pipe, which gives it
    // only once, and from a file that is another by the time it is read again.
    #[cfg(unix)]
    {
        let fresh = || TrustState::with_root(held.clone()).save(&state).unwrap();
        let accepting = ["verify", "--manifest", "dist/manifest.json", "--state", "release-trust.json", "--now", "1", "--accept"];
        let adopting = ["sigstore-root", "adopt", "next.json", "--state", "release-trust.json"];
        for args in [&accepting[..], &adopting[..]] {
            fresh();
            // As the docs say to take it: the trust file's own `root`.
            let root = serde_json::from_slice::<serde_json::Value>(&std::fs::read(&state).unwrap()).unwrap()["root"].to_string();
            std::fs::write(dir.join("own-root.json"), root).unwrap();
            let piped = "cat own-root.json | \"$0\" \"$@\" --root /dev/stdin";
            let out = Command::new("sh").args(["-c", piped, env!("CARGO_BIN_EXE_pill-release")]).args(args).current_dir(&dir).output().unwrap();
            assert!(out.status.success() && kept().root == held, "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
            assert_ne!(std::fs::read(&state).unwrap(), before, "{args:?}: kept what it took");

            let args = [args, &["--root", "given.json"]].concat();
            let another = &others[1].1;
            fresh();
            let out = swapped(&dir.join("given.json"), &held, another, || pr(&dir, &args));
            assert!(out.ok && kept().root == held, "{args:?}: {}", out.stderr);
            fresh();
            refused(swapped(&dir.join("given.json"), another, &held, || pr(&dir, &args)), "holds another, release root", "swapped");
            untouched("swapped");
        }
    }

    // One older than this build pins, too: that is what `--root` is for.
    let old = of(ahead(0) - 1, ["a", "b"]);
    TrustState::with_root(old.clone()).save(&state).unwrap();
    given(&old);
    let out = adopt();
    assert!(out.ok && kept().root == old, "{}", out.stderr);

    // A file that does not read is no file to write over; nor, only looked at,
    // one that has seen no release, under which an older one would pass.
    given(&held);
    std::fs::write(&state, "{ \"root\":").unwrap();
    for out in [accept("stable"), adopt(), verify(&["--root", "given.json"])] {
        assert!(!out.ok && out.stderr.contains("release-trust.json: "), "{}", out.stderr);
        assert_eq!(std::fs::read(&state).unwrap(), b"{ \"root\":");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Signed again by touch alone, a key's signature made with its PIN stays: an
/// install may ask for the PIN though the root signed under does not.
#[cfg(unix)]
#[test]
fn signing_a_sigstore_root_by_touch_alone_keeps_the_signature_made_with_the_pin() {
    use pill_release::slsa::SIGSTORE_ROOT_NAMESPACE;
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("sigstore-pin");
    let sk = |flags: u8, counter: u32, message: &str| pill_release::sshsig::sign_sk_for_tests(&unpublished("stick"), "ssh:pill-release", flags, counter, message.as_bytes(), SIGSTORE_ROOT_NAMESPACE);
    let key = pill_release::sshsig::PublicKey::SkEd25519 { key: unpublished("stick").verifying_key().to_bytes(), application: "ssh:pill-release".into() }.to_openssh();
    let root = Root { schema: 1, root_version: 1, threshold: 1, keys: vec![RootKey { id: "stick".into(), key, require_uv: false, device: Some("stick".into()) }], revoked: vec![], test: false };
    std::fs::write(dir.join("root.json"), root.to_json()).unwrap();
    let next = sigstore_root_ahead(1, |_| ());
    std::fs::write(dir.join("next.json"), &next).unwrap();
    // An `ssh-keygen` that signs with what is in `made`.
    let keygen = dir.join("ssh-keygen");
    std::fs::write(&keygen, "#!/bin/sh\nfor file; do :; done\ncp made \"$file.sig\"\n").unwrap();
    std::fs::set_permissions(&keygen, std::fs::Permissions::from_mode(0o755)).unwrap();
    let signed = |made: &str| {
        std::fs::write(dir.join("made"), made).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_pill-release"))
            .args(["sigstore-root", "sign", "next.json", "--key", "stick", "--root", "root.json"])
            .current_dir(&dir)
            .env("PILL_SSH_KEYGEN", &keygen)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let said: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(said["signed_by"], serde_json::json!(["stick"]));
        pill_release::split_signatures(&std::fs::read_to_string(dir.join("next.json.sig")).unwrap()).into_iter().map(|sig| sig.trim_end().to_owned()).collect::<Vec<_>>()
    };
    let [touched, touched_again, with_pin, with_pin_again] = [(1, 1), (1, 2), (5, 3), (5, 4)].map(|(flags, counter)| sk(flags, counter, &next));
    let one = |sig: &str| vec![sig.trim_end().to_owned()];
    assert_eq!(signed(&touched), one(&touched));
    assert_eq!(signed(&touched_again), one(&touched_again), "the one just made, of two as good");
    assert_eq!(signed(&with_pin), one(&with_pin));
    assert_eq!(signed(&touched), one(&with_pin));
    assert_eq!(signed(&with_pin_again), one(&with_pin_again));
    let _ = std::fs::remove_dir_all(dir);
}

/// Signing runs the `ssh-keygen` in an absolute folder on `PATH`, never one of
/// the folder it is started in, whatever `PATH` puts first. Not on macOS, where
/// Homebrew's would come before `PATH`.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn signing_runs_no_ssh_keygen_of_a_relative_folder_on_path() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("keygen-path");
    let place = |folder: &str, mode: u32, script: &str| {
        let folder = dir.join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("ssh-keygen");
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(mode)).unwrap();
        (s(&folder), s(&program))
    };
    let ran = dir.join("planted-ran");
    let planted = format!("#!/bin/sh\n: >'{}'\nexit 3\n", ran.display());
    place("", 0o755, &planted);
    place("bin", 0o755, &planted);
    // What `env` would read the good one with, were its PATH this one's.
    for folder in ["", "bin"] {
        std::fs::copy(dir.join("ssh-keygen"), dir.join(folder).join("sh")).unwrap();
    }
    // Passed over as the system does: it may not be run.
    let (plain, _) = place("plain", 0o644, &planted);
    // Says what it was run as, and fails: what it signs is no matter here.
    let (good, program) = place("good", 0o755, "#!/usr/bin/env sh\necho \"ran as $0\" >&2\nexit 9\n");
    std::fs::write(dir.join("next.json"), sigstore_root_ahead(1, |_| ())).unwrap();
    rotated_roots(&dir);
    let sign = |path: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_pill-release"))
            .args(["sigstore-root", "sign", "next.json", "--key", "stick", "--root", "root.json"])
            .current_dir(&dir)
            .env_remove("PILL_SSH_KEYGEN")
            .env("PATH", path)
            .output()
            .unwrap();
        assert!(!out.status.success() && !ran.exists(), "PATH={path}: ran a planted one");
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    for first in ["", ".", "bin", "./bin", plain.as_str()] {
        let said = sign(&format!("{first}:{good}:/usr/bin:/bin"));
        assert!(said.contains(&format!("signing with {program}")) && said.contains(&format!("ran as {program}")), "PATH starts `{first}`: {said}");
    }
    let said = sign(":.:bin");
    assert!(said.contains("absolute folders on PATH") && said.contains("PILL_SSH_KEYGEN"), "{said}");
    let _ = std::fs::remove_dir_all(dir);
}

/// `sigstore-root verify` takes a signature file as an install does, which reads
/// its bytes as they are and fetches only so many.
#[test]
fn a_sigstore_root_an_install_could_not_read_does_not_verify() {
    use pill_release::slsa::{MOST, SIGSTORE_ROOT_NAMESPACE};
    const SITE: &str = "release-sign.pill.dev";
    let dir = scratch("sigstore-raw");
    let mut root = rotated_roots(&dir);
    root.keys[1] = RootKey { id: "web".into(), key: test::webauthn_line(&test::webauthn_primary(), SITE), require_uv: true, device: Some("web".into()) };
    std::fs::write(dir.join("root.json"), root.to_json()).unwrap();
    let next = sigstore_root_ahead(1, |_| ());
    let sign = |next: &str| {
        let web = pill_release::webauthn::sign_webauthn_for_tests(&test::webauthn_primary(), SITE, 5, next.as_bytes(), SIGSTORE_ROOT_NAMESPACE, false).to_armored();
        pill_release::sshsig::sign_ed25519(&test::primary(), next.as_bytes(), SIGSTORE_ROOT_NAMESPACE) + &web
    };
    let verify = |next: &str, sig: &str| {
        std::fs::write(dir.join("next.json"), next).unwrap();
        std::fs::write(dir.join("next.json.sig"), sig).unwrap();
        // What an install makes of the very same bytes.
        let install = TrustState::with_root(root.clone()).advance_sigstore(next.as_bytes(), &pill_release::slsa::signatures_of(sig.as_bytes()));
        (pr(&dir, &["sigstore-root", "verify", "next.json", "--root", "root.json"]), install.is_ok())
    };
    let good = sign(&next);
    let (out, install) = verify(&next, &good);
    assert!(out.ok && install, "{}", out.stderr);
    for (what, sig) in [("no last line end", good.trim_end().to_owned()), ("other line ends", good.replace('\n', "\r\n"))] {
        let (out, install) = verify(&next, &sig);
        assert!(!out.ok && !install && out.stderr.contains("needs 2 different YubiKeys"), "{what}: {}", out.stderr);
    }
    // As much as an install fetches, and a byte more, of either file.
    let most = MOST as usize;
    let filled = |text: &str, to: usize| format!("{text}{}", " ".repeat(to - text.len()));
    let (full, over) = (filled(&next, most), filled(&next, most + 1));
    assert!(verify(&next, &filled(&good, most)).0.ok && verify(&full, &sign(&full)).0.ok);
    for (file, out) in [("next.json.sig", verify(&next, &filled(&good, most + 1)).0), ("next.json", verify(&over, &sign(&over)).0)] {
        assert!(!out.ok && out.stderr.contains(&format!("{file}: more than {MOST} bytes")), "{file}: {}", out.stderr);
    }
    // Nor is one signed that none would fetch whole.
    for (next, fits) in [(&full, true), (&over, false)] {
        std::fs::write(dir.join("next.json"), next).unwrap();
        let _ = std::fs::remove_file(dir.join("next.json.sig"));
        let out = pr(&dir, &["sigstore-root", "sign", "next.json", "--test-key", "primary", "--root", "root.json"]);
        assert_eq!((out.ok, dir.join("next.json.sig").exists()), (fits, fits), "{}", out.stderr);
        assert_eq!(out.stderr.contains(&format!("next.json: more than {MOST} bytes")), !fits, "{}", out.stderr);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// One whose version was not raised is told of before a YubiKey is touched:
/// every install would pass it over, and nothing would publish it.
#[test]
fn a_sigstore_root_changed_under_a_version_there_is_is_not_signed() {
    let dir = scratch("sigstore-not-raised");
    rotated_roots(&dir);
    let sign = |next: &str| {
        std::fs::write(dir.join("next.json"), next).unwrap();
        pr(&dir, &["sigstore-root", "sign", "next.json", "--test-key", "primary", "--root", "root.json"])
    };
    let let_go = |r: &mut serde_json::Value| drop(r["instances"][0]["trusted_root"]["tlogs"].as_array_mut().unwrap().remove(0));
    let older = |r: &mut serde_json::Value| r["sigstore_version"] = serde_json::json!(r["sigstore_version"].as_u64().unwrap() - 1);
    for (what, next) in [("changed", sigstore_root_ahead(0, let_go)), ("older", sigstore_root_ahead(0, older))] {
        let out = sign(&next);
        assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains("not signed: next.json says it is version") && out.stderr.contains("raise its `sigstore_version`"), "{what}: {}", out.stderr);
        assert!(!dir.join("next.json.sig").exists() && !dir.join("next.json.signing").exists(), "{what}");
    }
    // The pinned one itself, and a changed one that is later.
    for next in [sigstore_root_ahead(0, |_| ()), sigstore_root_ahead(1, let_go)] {
        let out = sign(&next);
        assert!(out.ok, "{}", out.stderr);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A new root says which YubiKey holds each key, and who makes one that does
/// not is told what it cannot do.
#[test]
fn a_root_made_says_which_yubikey_holds_each_key() {
    let dir = scratch("root-device");
    for (name, key) in [("a", test::primary()), ("b", test::backup())] {
        std::fs::write(dir.join(format!("{name}.pub")), format!("{} {name}\n", test::openssh(&key))).unwrap();
    }
    let new = |more: &[&str]| pr(&dir, &[&["root", "new", "--key", "a.pub"][..], more].concat());
    let out = new(&["--device", "stick-2", "--key", "b.pub", "--device", "stick-3"]);
    let root = Root::parse(out.stdout.as_bytes()).unwrap();
    assert_eq!(root.keys.iter().map(|k| k.signer_device()).collect::<Vec<_>>(), [Some("stick-2"), Some("stick-3")]);
    assert!(out.ok && out.stderr.is_empty(), "{}", out.stderr);
    let out = new(&["--key", "b.pub"]);
    assert!(out.ok && !out.stdout.contains("device") && out.stderr.contains("does not say which YubiKey holds a, b"), "{}", out.stderr);
    let out = new(&["--key", "b.pub", "--device", "stick-2"]);
    assert!(!out.ok && out.stderr.contains("once for each --key"), "{}", out.stderr);
    let _ = std::fs::remove_dir_all(dir);
}

/// What a release build is asked: that it pins the roots of its own source.
#[test]
fn a_build_says_whether_its_roots_are_the_ones_committed() {
    let dir = scratch("as-committed");
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("keys");
    let names = ["root.json", "redpill-root.json", "sigstore-trusted-root.json"];
    let ask = || pr(&dir, &["root", "as-committed", &s(&dir)]);
    let reset = || names.iter().for_each(|name| assert!(std::fs::copy(committed.join(name), dir.join(name)).is_ok()));
    reset();
    if !pill_release::keys::ROOT_FROM_ENV && !pill_release::keys::REDPILL_ROOT_FROM_ENV && option_env!("PILL_SIGSTORE_ROOT_JSON").is_none() {
        assert!(ask().ok, "{}", ask().stderr);
    }
    for (name, version) in names.into_iter().zip(["root_version", "root_version", "sigstore_version"]) {
        reset();
        let mut other: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join(name)).unwrap()).unwrap();
        other[version] = serde_json::json!(7);
        std::fs::write(dir.join(name), other.to_string()).unwrap();
        assert!(!ask().ok, "{name}");
    }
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
    TrustState::with_root(test::root()).save(&dir.join("state.json")).unwrap();
    let before = std::fs::read(dir.join("state.json")).unwrap();
    let out = run(&["--slsa", "--state", "state.json", "--accept"]);
    assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains("does not verify"), "{}", out.stderr);
    assert_eq!(std::fs::read(dir.join("state.json")).unwrap(), before);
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

const INSTALLERS: [&str; 2] = ["install.sh", "install.ps1"];

/// This repository's own installer, baking in `root`'s keys.
fn installer(name: &str, root: &Root) -> String {
    let mut text = match name {
        "install.sh" => include_str!("../../../scripts/install.sh"),
        _ => include_str!("../../../scripts/install.ps1"),
    }
    .to_owned();
    for (block, keys) in [("RELEASE", root.allowed_signers("pill-release")), ("WEBAUTHN", root.webauthn_keys().unwrap())] {
        let begin = format!("# BEGIN PILL {block} KEYS\n");
        let from = text.find(&begin).unwrap() + begin.len();
        let to = text.find(&format!("# END PILL {block} KEYS\n")).unwrap();
        text.replace_range(from..to, &keys);
    }
    text
}

/// Both installers in `<dir>/dist`, as `release.yml` puts them there before
/// the sums are made.
fn put_installers(dir: &Path, root: &Root) {
    for name in INSTALLERS {
        std::fs::write(dir.join("dist").join(name), installer(name, root)).unwrap();
    }
}

/// The scripts as they are, against the root this build pins: what a release
/// cut from here would be held to, found out before one is.
#[test]
fn this_repositorys_installers_are_ones_publish_takes() {
    let dir = scratch("installers-ours");
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts");
    let out = pr(&dir, &["installers", &s(&scripts.join("install.sh")), &s(&scripts.join("install.ps1"))]);
    assert!(out.ok, "{}", out.stderr);
    // Another root's keys are not theirs; no file at all is no answer.
    let (stable, _) = roots(&dir);
    let out = pr(&dir, &["installers", "--root", &stable, &s(&scripts.join("install.sh"))]);
    assert!(!out.ok && out.stderr.contains("are not the release root's"), "{}", out.stderr);
    assert!(!pr(&dir, &["installers"]).ok);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_stable_release_publishes_its_installers_and_moves_pill_devs_after_the_channel() {
    let dir = scratch("installers-order");
    let (stable, _) = roots(&dir);
    put_installers(&dir, &test::root());
    dist(&dir, "1.7.0");
    let sums = std::fs::read_to_string(dir.join("dist/SHA256SUMS")).unwrap();
    assert!(INSTALLERS.iter().all(|name| sums.contains(&format!("  {name}\n"))), "{sums}");
    let commit = "0123456789abcdef0123456789abcdef01234567";
    assert!(sign(&dir, "v1.7.0", "stable", &stable, "primary", &["--commit", commit]).ok);
    // Signed for by their sums, and no artifact: an older client reads no new
    // kind of file.
    let text = std::fs::read_to_string(dir.join("dist/manifest.json")).unwrap();
    let sum = |name: &str| hex(&Sha256::digest(installer(name, &test::root())));
    let line = format!("  \"installers\": {{\"install.ps1\":\"{}\",\"install.sh\":\"{}\"}},\n  \"artifacts\": [\n", sum("install.ps1"), sum("install.sh"));
    assert!(text.contains(&line), "{text}");
    assert!(pill_release::Manifest::parse(text.as_bytes()).unwrap().artifacts.iter().all(|a| !a.name.starts_with("install.")), "{text}");

    let out = publish(&dir, "v1.7.0", &stable, &["--no-whats-new"]);
    assert!(out.ok, "{}", out.stderr);
    let d = s(&dir.join("dist"));
    let at = |line: String| out.stdout.lines().position(|l| l == line).unwrap_or_else(|| panic!("no {line:?} in:\n{}", out.stdout));
    let first_pointer = line_of(&out.stdout, "/v1.7.0/manifest.json ").min(line_of(&out.stdout, "/channels/stable.json "));
    let last_pointer = line_of(&out.stdout, "/channels/stable.json ").max(line_of(&out.stdout, "/channels/stable.json.sig "));
    for name in INSTALLERS {
        let own = at(format!("aws s3 cp {d}/{name} s3://releases-pill-dev/v1.7.0/{name} --endpoint-url $R2_ENDPOINT --cache-control public, max-age=31536000, immutable --content-type text/plain; charset=utf-8"));
        let live = at(format!("aws s3 cp {d}/{name} s3://releases-pill-dev/channels/stable/{name} --endpoint-url $R2_ENDPOINT --cache-control public, max-age=60, must-revalidate --content-type text/plain; charset=utf-8"));
        assert!(own < first_pointer && last_pointer < live, "{name}:\n{}", out.stdout);
    }

    // A folder that neither holds nor lists them: signed and published as
    // before.
    for name in INSTALLERS {
        std::fs::remove_file(dir.join("dist").join(name)).unwrap();
    }
    dist(&dir, "1.7.0");
    assert!(sign(&dir, "v1.7.0", "stable", &stable, "primary", &["--commit", commit]).ok);
    assert!(!std::fs::read_to_string(dir.join("dist/manifest.json")).unwrap().contains("installers"));
    let out = publish(&dir, "v1.7.0", &stable, &["--no-whats-new"]);
    assert!(out.ok && !out.stdout.contains("install."), "{}\n{}", out.stdout, out.stderr);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_redpill_release_never_publishes_an_installer() {
    let dir = scratch("installers-redpill");
    let (_, red) = roots(&dir);
    let v = "1.7.0-redpill.1";
    put_installers(&dir, &test::root());
    dist(&dir, v);
    assert!(sign(&dir, v, "redpill", &red, "redpill-primary", &[]).ok);
    assert!(!std::fs::read_to_string(dir.join("dist/manifest.json")).unwrap().contains("install"), "nor signs for one");
    let out = publish(&dir, v, &red, &["--no-whats-new"]);
    assert!(out.ok && !out.stdout.contains("install."), "{}\n{}", out.stdout, out.stderr);
    let _ = std::fs::remove_dir_all(dir);
}

/// Each rule `pill.dev` holds an installer to, broken one at a time in one
/// that is summed as it is: it is not signed for, and beside a manifest signed
/// already nothing is said to be published.
#[test]
fn an_installer_pill_dev_would_not_serve_stops_the_whole_publication() {
    let dir = scratch("installers-refused");
    let (stable, _) = roots(&dir);
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let root = test::root();
    let (sh, ps1) = (installer("install.sh", &root), installer("install.ps1", &root));
    let sign = || sign(&dir, "v1.7.0", "stable", &stable, "primary", &["--commit", commit]);
    put_installers(&dir, &root);
    dist(&dir, "1.7.0");
    assert!(sign().ok);
    let try_with = |name: &str, bytes: &[u8]| {
        put_installers(&dir, &root);
        std::fs::write(dir.join("dist").join(name), bytes).unwrap();
        dist(&dir, "1.7.0");
        [sign(), publish(&dir, "v1.7.0", &stable, &["--no-whats-new"])]
    };
    let key = root.allowed_signers("pill-release").lines().next().unwrap().to_owned();
    let end = "# END PILL RELEASE KEYS\n";
    let mut refused: Vec<(&str, &str, Vec<u8>, &str)> = Vec::new();
    for (name, text) in [("install.sh", &sh), ("install.ps1", &ps1)] {
        let mut say = |what, bytes: Vec<u8>, why| refused.push((name, what, bytes, why));
        say("too short", text.as_bytes()[..1023].to_vec(), "it is 1023 bytes");
        say("too long", [text.as_bytes(), &vec![b'\n'; 524_289 - text.len()]].concat(), "it is 524289 bytes");
        say("a byte order mark", [b"\xEF\xBB\xBF", text.as_bytes()].concat(), "byte order mark");
        say("not UTF-8", text.replacen("Installs", "Install\u{1}", 1).into_bytes().into_iter().map(|b| if b == 1 { 0xFF } else { b }).collect(), "not UTF-8 text");
        say("a NUL", text.replacen("Installs", "Installs\0", 1).into_bytes(), "not UTF-8 text");
        say("no END line", text.replacen(end, "", 1).into_bytes(), "one PILL RELEASE KEYS block");
        say("two blocks", text.replacen(end, &format!("{end}# BEGIN PILL RELEASE KEYS\n{end}"), 1).into_bytes(), "one PILL RELEASE KEYS block");
        say("no WebAuthn block", text.replacen("# BEGIN PILL WEBAUTHN KEYS\n", "", 1).into_bytes(), "one PILL WEBAUTHN KEYS block");
        say("a key short", text.replacen(&format!("{key}\n"), "", 1).into_bytes(), "PILL RELEASE KEYS are not the release root's");
        say("a key more", text.replacen(end, &format!("{key}\n{end}"), 1).into_bytes(), "PILL RELEASE KEYS are not the release root's");
        say("a WebAuthn key more", text.replacen("# END PILL WEBAUTHN KEYS\n", "mine example.com 1 AAAA\n# END PILL WEBAUTHN KEYS\n", 1).into_bytes(), "PILL WEBAUTHN KEYS are not the release root's");
    }
    let mut say = |name, what, text: String, why| refused.push((name, what, text.into_bytes(), why));
    say("install.sh", "a first line ended the Windows way", sh.replacen('\n', "\r\n", 1), "its first line");
    say("install.sh", "another shell", sh.replacen("#!/usr/bin/env bash", "#!/bin/sh", 1), "its first line");
    say("install.sh", "a carriage return further on", sh.replacen("set -euo pipefail\n", "set -euo pipefail\r\n", 1), "carriage return");
    say("install.sh", "cut short", sh.strip_suffix("main \"$@\"\n").unwrap().to_owned(), "its last line");
    say("install.sh", "more after main", format!("{sh}echo more\n"), "its last line");
    say("install.sh", "main in a comment", format!("{}# main \"$@\"\n", sh.strip_suffix("main \"$@\"\n").unwrap()), "its last line");
    say("install.ps1", "a web page", format!("<!doctype html>\n{ps1}"), "as a web page does");
    for needed in ["param(", "$ErrorActionPreference", "https://releases.pill.dev"] {
        say("install.ps1", needed, ps1.replace(needed, "x"), needed);
    }
    for (name, what, bytes, why) in &refused {
        for (did, out) in ["signed", "published"].iter().zip(try_with(name, bytes)) {
            assert!(!out.ok && out.stdout.is_empty(), "{name}, {what}: {did}\n{}", out.stdout);
            assert!(out.stderr.contains(&format!("{name}: ")) && out.stderr.contains(why), "{name}, {what}: {}", out.stderr);
        }
    }
    // What each allows: blank lines at the end, a script saved the Windows
    // way for PowerShell, and the longest there may be.
    let longest = format!("{sh}{}", "\n".repeat(524_288 - sh.len()));
    for (name, text) in [("install.sh", format!("{sh}\n\n")), ("install.sh", longest), ("install.ps1", ps1.replace('\n', "\r\n"))] {
        for out in try_with(name, text.as_bytes()) {
            assert!(out.ok, "{name}: {}", out.stderr);
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn an_installer_is_published_only_as_summed_and_attested() {
    let dir = scratch("installers-slsa");
    let mut root = test::root();
    root.test = false;
    std::fs::write(dir.join("root.json"), root.to_json()).unwrap();
    put_installers(&dir, &root);
    dist(&dir, "1.7.0");
    std::fs::write(dir.join("dist/slsa-provenance.sigstore.json"), "{}").unwrap();
    stub_attestations(&dir);
    assert!(pr_stubbed(&dir, &["sign", "v1.7.0", "--dist", "dist", "--seq", "1", "--test-key", "primary", "--root", "root.json", "--protocol", "1..1", "--commit", COMMIT]).ok);
    calls(&dir);
    let publish = |more: &[&str]| pr_stubbed(&dir, &[&["publish", "v1.7.0", "--dist", "dist", "--root", "root.json", "--no-whats-new"][..], more].concat());
    let up = |call: &String| call.starts_with("aws ") || call.starts_with("gh release ");
    let bundle = " --bundle dist/slsa-provenance.sigstore.json";

    // Each asked of GitHub and of the bundle before anything is made public.
    let out = publish(&[]);
    assert!(out.ok, "{}", out.stderr);
    let said = calls(&dir);
    let first_up = said.iter().position(up).expect("published");
    for name in INSTALLERS {
        for more in ["", bundle] {
            assert!(said[..first_up].contains(&asked(name, more)), "{name}{more}: {said:?}");
        }
        assert!(said.last().unwrap().contains("/channels/stable/install.ps1 ") && said.iter().any(|c| c.contains(&format!("/channels/stable/{name} "))), "{said:?}");
    }
    // One without, by either: nothing is published.
    for name in INSTALLERS {
        for more in ["", bundle] {
            std::fs::write(dir.join("refuse"), asked(name, more).replacen("gh ", "", 1)).unwrap();
            let out = publish(&[]);
            assert!(!out.ok && out.stderr.contains(&format!("{name}: its SLSA attestation does not verify")), "{name}{more}: {}", out.stderr);
            assert!(!calls(&dir).iter().any(up), "{name}{more}");
        }
    }
    std::fs::remove_file(dir.join("refuse")).unwrap();

    let sums = std::fs::read_to_string(dir.join("dist/SHA256SUMS")).unwrap();
    let refused = |more: &[&str], why: &str| {
        let out = publish(more);
        assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains(why), "{why}: {}", out.stderr);
        assert!(!calls(&dir).iter().any(up), "{why}");
    };
    for name in INSTALLERS {
        let path = dir.join("dist").join(name);
        let whole = std::fs::read_to_string(&path).unwrap();
        // Not the bytes summed, though a script it would take.
        std::fs::write(&path, whole.replacen("Installs pill", "Installs Pill", 1)).unwrap();
        for more in [&[][..], &["--dry-run"]] {
            refused(more, &format!("{name}: its SHA-256 is"));
        }
        // Listed and gone.
        std::fs::remove_file(&path).unwrap();
        refused(&[], &format!("SHA256SUMS lists {name}"));
        std::fs::write(&path, whole).unwrap();
        // There and not listed.
        let without: String = sums.lines().filter(|l| !l.ends_with(&format!("  {name}"))).map(|l| format!("{l}\n")).collect();
        std::fs::write(dir.join("dist/SHA256SUMS"), &without).unwrap();
        refused(&["--dry-run"], &format!("{name} is in dist, and no SHA256SUMS there lists it"));
        // Listed twice, once as something else.
        std::fs::write(dir.join("dist/SHA256SUMS"), format!("{sums}{}  {name}\n", "0".repeat(64))).unwrap();
        refused(&[], &format!("{name}: its SHA-256 is"));
        std::fs::write(dir.join("dist/SHA256SUMS"), &sums).unwrap();
    }
    // With no sums at all a dry run says what it would do; publishing does not.
    std::fs::remove_file(dir.join("dist/SHA256SUMS")).unwrap();
    assert!(publish(&["--dry-run"]).ok);
    refused(&[], "no SHA256SUMS there lists it");
    let _ = std::fs::remove_dir_all(dir);
}

/// A folder for v1.7.0 to sign and publish with the stand-ins: its root (not
/// marked as the test keys', or `publish` refuses it) in `root.json`.
#[cfg(unix)]
fn stubbed_release(name: &str) -> (PathBuf, Root) {
    let dir = scratch(name);
    let mut root = test::root();
    root.test = false;
    std::fs::write(dir.join("root.json"), root.to_json()).unwrap();
    dist(&dir, "1.7.0");
    stub_attestations(&dir);
    (dir, root)
}

#[cfg(unix)]
fn sign_stubbed(dir: &Path) -> Out {
    pr_stubbed(dir, &["sign", "v1.7.0", "--dist", "dist", "--seq", "1", "--test-key", "primary", "--root", "root.json", "--protocol", "1..1", "--commit", COMMIT])
}

#[cfg(unix)]
fn publish_stubbed(dir: &Path, more: &[&str]) -> Out {
    pr_stubbed(dir, &[&["publish", "v1.7.0", "--dist", "dist", "--root", "root.json", "--no-whats-new"][..], more].concat())
}

/// `--progress` says how far `sign` and `publish` are, on stderr alone, and
/// changes nothing else; without it, or in a dry run, nothing is said.
#[cfg(unix)]
#[test]
fn progress_is_said_when_asked_for_and_changes_nothing_else() {
    let (dir, _) = stubbed_release("progress");
    let split = |out: &Out| {
        let (said, rest): (Vec<&str>, Vec<&str>) = out.stderr.lines().partition(|l| l.starts_with("PILL_PROGRESS "));
        let said: Vec<serde_json::Value> = said.iter().map(|l| serde_json::from_str(&l["PILL_PROGRESS ".len()..]).unwrap()).collect();
        (said, rest.join("\n"))
    };
    let checked = |item: &str, done: u64| serde_json::json!({ "phase": "verify", "done": done, "total": 2, "item": item });
    let verified = [checked("SHA256SUMS", 0), checked("SHA256SUMS", 1), checked(TARBALL, 1), checked(TARBALL, 2)];

    let sign = |more: &[&str]| pr_stubbed(&dir, &[&["sign", "v1.7.0", "--dist", "dist", "--seq", "1", "--test-key", "primary", "--root", "root.json", "--protocol", "1..1", "--commit", COMMIT, "--now", "1800000000"][..], more].concat());
    let (plain, asked_plain) = (sign(&[]), calls(&dir));
    let manifest = std::fs::read(dir.join("dist/manifest.json")).unwrap();
    let (loud, asked_loud) = (sign(&["--progress"]), calls(&dir));
    assert!(plain.ok && loud.ok, "{}\n{}", plain.stderr, loud.stderr);
    assert_eq!((split(&plain).0.len(), split(&loud).0), (0, verified.to_vec()));
    assert_eq!((&plain.stdout, split(&plain).1, asked_plain), (&loud.stdout, split(&loud).1, asked_loud));
    assert_eq!(std::fs::read(dir.join("dist/manifest.json")).unwrap(), manifest);

    assert!(sign_stubbed(&dir).ok);
    calls(&dir);
    let (plain, asked_plain) = (publish_stubbed(&dir, &[]), calls(&dir));
    let (loud, asked_loud) = (publish_stubbed(&dir, &["--progress"]), calls(&dir));
    assert!(plain.ok && loud.ok, "{}\n{}", plain.stderr, loud.stderr);
    assert_eq!((split(&plain).0.len(), &plain.stdout, split(&plain).1, asked_plain), (0, &loud.stdout, split(&loud).1, asked_loud));
    let said = split(&loud).0;
    assert_eq!(said[..4], verified);
    // Two of each step: before it, and after with its bytes.
    let (uploads, steps) = (&said[4..], 8);
    assert_eq!(uploads.len(), steps * 2, "{uploads:?}");
    let total = uploads[0]["total_bytes"].as_u64().unwrap();
    let mut bytes = 0;
    for (n, event) in uploads.iter().enumerate() {
        assert_eq!((&event["phase"], &event["done"], &event["total"], &event["total_bytes"]), (&"upload".into(), &n.div_ceil(2).into(), &steps.into(), &total.into()), "{event}");
        assert!(event["bytes"].as_u64().unwrap() >= bytes, "{uploads:?}");
        bytes = event["bytes"].as_u64().unwrap();
    }
    assert_eq!(bytes, total);
    let items: Vec<&str> = uploads.iter().step_by(2).filter_map(|e| e["item"].as_str()).collect();
    assert_eq!(items, ["GitHub release assets", "Publish GitHub release", TARBALL, "SHA256SUMS", "manifest.json", "manifest.json.sig", "channels/stable.json", "channels/stable.json.sig"]);

    let dry = publish_stubbed(&dir, &["--progress", "--dry-run"]);
    assert!(dry.ok && split(&dry).0.is_empty() && dry.stdout == plain.stdout.replace("noise\n", ""), "{}\n{}", dry.stdout, dry.stderr);
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn an_installer_is_signed_for_only_with_its_provenance() {
    let (dir, root) = stubbed_release("installers-sign");
    put_installers(&dir, &root);
    dist(&dir, "1.7.0");
    let out = sign_stubbed(&dir);
    assert!(out.ok && !out.stderr.contains("left out of the manifest"), "{}", out.stderr);
    let said = calls(&dir);
    for file in ["SHA256SUMS", TARBALL, "install.sh", "install.ps1"] {
        assert!(said.contains(&asked(file, "")), "{file}: {said:?}");
    }
    for name in INSTALLERS {
        std::fs::remove_file(dir.join("dist/manifest.json")).unwrap();
        std::fs::write(dir.join("refuse"), format!("dist/{name}")).unwrap();
        let out = sign_stubbed(&dir);
        assert!(!out.ok && out.stderr.contains(&format!("{name}: its SLSA attestation does not verify")), "{name}: {}", out.stderr);
        assert!(!dir.join("dist/manifest.json").exists(), "{name}: signed");
        std::fs::remove_file(dir.join("refuse")).unwrap();
        assert!(sign_stubbed(&dir).ok);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Everything else about each folder here is in order (summed, attested, the
/// root's keys): only the signed manifest says otherwise.
#[cfg(unix)]
#[test]
fn a_release_is_published_with_exactly_the_installers_signed_for() {
    let (dir, root) = stubbed_release("installers-signed");
    let at = |name: &str| dir.join("dist").join(name);
    let refused = |what: &str, why: &str| {
        dist(&dir, "1.7.0");
        for more in [&["--dry-run"][..], &[]] {
            let out = publish_stubbed(&dir, more);
            assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains(why), "{what} {more:?}: {}\n{}", out.stdout, out.stderr);
            assert!(calls(&dir).is_empty(), "{what} {more:?}: something was asked or published");
        }
    };
    put_installers(&dir, &root);
    dist(&dir, "1.7.0");
    assert!(sign_stubbed(&dir).ok);
    calls(&dir);
    for name in INSTALLERS {
        let whole = std::fs::read_to_string(at(name)).unwrap();
        std::fs::write(at(name), whole.replacen("Installs pill", "Installs Pill", 1)).unwrap();
        refused("changed", &format!("{name}: its SHA-256 is"));
        refused("changed", "the signed manifest says");
        // One gone leaves the other alone.
        std::fs::remove_file(at(name)).unwrap();
        refused("one gone", "alone: a stable release carries both install.sh and install.ps1, or neither");
        std::fs::write(at(name), whole).unwrap();
    }
    for name in INSTALLERS {
        std::fs::remove_file(at(name)).unwrap();
    }
    refused("both gone", "the signed manifest names install.ps1, and the release's folder does not hold it");
    put_installers(&dir, &root);
    dist(&dir, "1.7.0");
    assert!(publish_stubbed(&dir, &[]).ok, "as signed for");
    calls(&dir);

    // One more than was signed for: by hand, as `sign` signs for no one alone.
    let whole = pill_release::Manifest::parse(&std::fs::read(at("manifest.json")).unwrap()).unwrap();
    for name in INSTALLERS {
        let mut less = whole.clone();
        less.installers.remove(name).unwrap();
        std::fs::write(at("manifest.json"), less.render()).unwrap();
        let sig = pill_release::sshsig::sign_ed25519(&test::primary(), less.render().as_bytes(), pill_release::MANIFEST_NAMESPACE);
        std::fs::write(at("manifest.json.sig"), sig).unwrap();
        refused("more", &format!("{name} is in the release's folder, and the signed manifest does not name it"));
    }

    // A manifest from before `installers` names none: published as it was.
    for name in INSTALLERS {
        std::fs::remove_file(at(name)).unwrap();
    }
    dist(&dir, "1.7.0");
    assert!(sign_stubbed(&dir).ok);
    calls(&dir);
    put_installers(&dir, &root);
    dist(&dir, "1.7.0");
    let out = publish_stubbed(&dir, &[]);
    assert!(out.ok, "{}", out.stderr);
    let said = calls(&dir);
    for name in INSTALLERS {
        for folder in ["v1.7.0", "channels/stable"] {
            assert!(said.iter().any(|c| c.contains(&format!("s3://releases-pill-dev/{folder}/{name} "))), "{folder}/{name}: {said:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// `mirror.yml` mirrors both, so one alone is refused from the start, by a
/// manifest from before `installers` too.
#[cfg(unix)]
#[test]
fn one_installer_alone_is_neither_signed_for_nor_published() {
    let (dir, root) = stubbed_release("installers-alone");
    assert!(sign_stubbed(&dir).ok, "with neither");
    calls(&dir);
    for name in INSTALLERS {
        put_installers(&dir, &root);
        let other = INSTALLERS.into_iter().find(|other| *other != name).unwrap();
        std::fs::remove_file(dir.join("dist").join(other)).unwrap();
        dist(&dir, "1.7.0");
        for (did, out) in [("signed", sign_stubbed(&dir)), ("published", publish_stubbed(&dir, &[])), ("published", publish_stubbed(&dir, &["--dry-run"]))] {
            assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains(&format!("dist holds {name} alone")), "{name}: {did}\n{}", out.stderr);
        }
        assert!(!calls(&dir).iter().any(|c| c.starts_with("aws ") || c.starts_with("gh release ")), "{name}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A folder, and a pipe that a read would wait on for ever.
#[cfg(unix)]
#[test]
fn an_installer_that_is_no_regular_file_is_neither_signed_for_nor_published() {
    let (dir, root) = stubbed_release("installers-kind");
    put_installers(&dir, &root);
    dist(&dir, "1.7.0");
    assert!(sign_stubbed(&dir).ok);
    calls(&dir);
    for name in INSTALLERS {
        let path = dir.join("dist").join(name);
        for kind in ["mkdir", "mkfifo"] {
            std::fs::remove_file(&path).unwrap();
            assert!(Command::new(kind).arg(&path).status().unwrap().success());
            for (did, out) in [("signed", sign_stubbed(&dir)), ("published", publish_stubbed(&dir, &[]))] {
                assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains(&format!("{name}: dist/{name} is not a regular file")), "{name}, {kind}: {did}\n{}", out.stderr);
            }
            assert!(!calls(&dir).iter().any(|c| c.starts_with("aws ") || c.starts_with("gh release ")), "{name}, {kind}");
            let gone = if kind == "mkdir" { std::fs::remove_dir(&path) } else { std::fs::remove_file(&path) };
            gone.unwrap();
            std::fs::write(&path, installer(name, &root)).unwrap();
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The node build a hub-only stable release carries is signed again without
/// its installers: they may trust a key that is no longer the root's.
#[test]
fn a_carried_node_builds_installers_are_not_signed_for_again() {
    let dir = scratch("node-manifest-installers");
    let (stable, _) = roots(&dir);
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let read = |name: &str| std::fs::read_to_string(dir.join("dist").join(name)).unwrap();
    let parse = |text: &str| pill_release::Manifest::parse(text.as_bytes()).unwrap();
    put_installers(&dir, &test::root());
    dist(&dir, "1.7.0");
    let out = sign(&dir, "v1.7.0", "stable", &stable, "primary", &["--commit", commit, "--seq", "4", "--now", "1000"]);
    assert!(out.ok, "{}", out.stderr);
    let built = parse(&read("manifest.json"));
    assert_eq!(built.installers.len(), 2);
    std::fs::create_dir_all(dir.join("node")).unwrap();
    for name in ["manifest.json", "manifest.json.sig"] {
        std::fs::copy(dir.join("dist").join(name), dir.join("node").join(name)).unwrap();
    }

    dist(&dir, "1.7.1");
    let node_manifest = s(&dir.join("node/manifest.json"));
    let out = sign(&dir, "v1.7.1", "stable", &stable, "primary", &["--commit", commit, "--seq", "9", "--no-interrupts-threads", "--node-version", "1.7.0", "--node-manifest", &node_manifest]);
    assert!(out.ok, "{}", out.stderr);
    let release = parse(&read("manifest.json"));
    assert_eq!(release.installers.len(), 2, "the release's own are signed for");
    let text = read("node-manifest.json");
    assert!(!text.contains("\"installers\""), "{text}");
    let mut same = parse(&text);
    assert_eq!((same.manifest_seq, same.expires_at), (8, release.expires_at));
    (same.manifest_seq, same.expires_at, same.installers) = (built.manifest_seq, built.expires_at, built.installers.clone());
    assert_eq!(same, built, "otherwise the very build");
    let state = TrustState::with_channel_root("stable", test::root()).unwrap();
    let check = pill_release::Check { channel: "stable", now: release.published_at, current: None, allow_downgrade: false };
    assert!(state.verify(text.as_bytes(), &[read("node-manifest.json.sig")], &check).is_ok());
    let out = publish(&dir, "v1.7.1", &stable, &["--no-whats-new"]);
    assert!(out.ok && out.stdout.contains("/v1.7.1/node-manifest.json "), "{}\n{}", out.stdout, out.stderr);
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn an_installer_that_is_a_link_is_neither_signed_for_nor_published() {
    let (dir, root) = stubbed_release("installers-link");
    put_installers(&dir, &root);
    dist(&dir, "1.7.0");
    assert!(sign_stubbed(&dir).ok);
    calls(&dir);
    for name in INSTALLERS {
        let (path, elsewhere) = (dir.join("dist").join(name), dir.join(name));
        std::fs::rename(&path, &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
        // To the very bytes summed and signed for, then to nothing.
        for what in ["a link", "a link that dangles"] {
            for (did, out) in [("signed", sign_stubbed(&dir)), ("published", publish_stubbed(&dir, &[])), ("published", publish_stubbed(&dir, &["--dry-run"]))] {
                assert!(!out.ok && out.stdout.is_empty() && out.stderr.contains(&format!("{name}: dist/{name} is a symbolic link")), "{name}, {what}: {did}\n{}", out.stderr);
            }
            assert!(!calls(&dir).iter().any(|c| c.starts_with("aws ") || c.starts_with("gh release ")), "{name}, {what}");
            let _ = std::fs::remove_file(&elsewhere);
        }
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, installer(name, &root)).unwrap();
    }
    assert!(publish_stubbed(&dir, &[]).ok);
    let _ = std::fs::remove_dir_all(dir);
}
