//! Handoffs end to end, with the system's git: shallow `--depth=1`
//! "sandboxes" cloned from a bare `origin`, a branch published from one and
//! fetched into others (same base, a drifted base bridged by the hub's
//! cache, a fix round), and the Hive's merge pushed to `origin` as a
//! fast-forward alone. Every repository is a folder of the test's own.

use std::path::{Path, PathBuf};
use std::process::Command;

use pill_git_handoff::{
    bundle_header, check_lease, is_protected_branch, is_protected_tag, named_branch, origin_branch, parse_ls_remote, rewritable_branch, sha256_file, unique_name, ApplyRequest, BaseCheck, BridgeFiles, BridgeLimits, BridgePackFile, BridgePlan, BundleImport, Deleted, ExportRequest, Git, PushOptions, Pushed, Remote, TagDeleted, UnjoinedBridge, BRIDGE_COMMITS_MOST,
    DELETE_BATCH_MOST, DROPPED_PIN_TTL, UNSHALLOW_COMMITS_MOST, ZERO_OID,
};
use pill_proto::wire::{GIT_HANDOFF_BRIDGE_MOST, GIT_HANDOFF_BRIDGE_PACKS_MOST, GIT_HANDOFF_BRIDGE_SINGLE_MOST, GIT_HANDOFF_BUNDLE_MOST, GIT_HANDOFF_LEGACY_BUNDLE_MOST};

/// A folder removed when the test ends.
struct Dir(PathBuf);

impl Dir {
    fn new(what: &str) -> Dir {
        let dir = std::env::temp_dir().join(unique_name(&format!("pill-gho-{what}-")));
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// No upkeep left running behind a command: it would pack a repository's
/// loose objects and remove their folders while a test reads them.
const NO_UPKEEP: [&str; 4] = ["-c", "gc.auto=0", "-c", "maintenance.auto=false"];

/// Runs git as a person would, its output's first line.
fn sh(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=Pill Test", "-c", "user.email=test@pill.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main", "-c", "protocol.file.allow=always"])
        .args(NO_UPKEEP)
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?} in {}: {}", dir.display(), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Whether git succeeds.
fn sh_ok(dir: &Path, args: &[&str]) -> bool {
    Command::new("git").args(args).current_dir(dir).output().unwrap().status.success()
}

fn commit_file(repo: &Path, name: &str, body: &str, message: &str) -> String {
    std::fs::write(repo.join(name), body).unwrap();
    sh(repo, &["add", "--", name]);
    sh(repo, &["commit", "-q", "-m", message]);
    sh(repo, &["rev-parse", "HEAD"])
}

/// A bare repository at `at` to push to. Its own config says it does no
/// upkeep after a push: git hands the other side none of a push's `-c`.
fn init_bare(at: &Path) {
    sh(at.parent().unwrap(), &["init", "-q", "--bare", "-b", "main", at.to_str().unwrap()]);
    sh(at, &["config", "receive.autogc", "false"]);
}

/// A bare `origin` with `main` at B0, and a working clone to advance it.
fn origin(tmp: &Dir) -> (PathBuf, PathBuf, String) {
    let bare = tmp.at("origin.git");
    init_bare(&bare);
    let dev = tmp.at("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit_file(&dev, "README.md", "hello\n", "B-root");
    let b0 = commit_file(&dev, "lib.txt", "one\ntwo\nthree\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    (bare, dev, b0)
}

fn file_url(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// A cloud sandbox's checkout: `--depth=1` from origin.
fn sandbox(tmp: &Dir, name: &str, bare: &Path) -> PathBuf {
    let at = tmp.at(name);
    sh(&tmp.0, &["clone", "-q", "--depth=1", &file_url(bare), at.to_str().unwrap()]);
    assert_eq!(sh(&at, &["rev-parse", "--is-shallow-repository"]), "true");
    at
}

fn export(git: &Git, repo: &Path, branch: Option<&str>, out: &Path) -> pill_proto::wire::GitExportInfo {
    git.export(&ExportRequest { folder: repo, branch, commit: None, base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out }).unwrap()
}

fn check(git: &Git, repo: &Path, base: &str) -> BaseCheck {
    git.check_base(repo, base).unwrap()
}

fn local(bare: &Path) -> Remote {
    Remote { url: file_url(bare), auth: None, allow_local: true }
}

/// Fetches a handoff into `repo` as the hub would: every prerequisite its
/// bundle needs checked, a bridge built from the hub's cache for those it
/// lacks.
fn fetch_into(git: &Git, tmp: &Dir, cache: &Path, bare: &Path, repo: &Path, info: &pill_proto::wire::GitExportInfo, bundle: &Path) -> pill_git_handoff::Applied {
    fetch_within(git, tmp, cache, bare, repo, info, bundle, BRIDGE_COMMITS_MOST).unwrap().0
}

/// [`fetch_into`], bridging at most `most` commits: what was fetched, and
/// the bridge built for it, if any.
#[allow(clippy::too_many_arguments)]
fn fetch_within(git: &Git, tmp: &Dir, cache: &Path, bare: &Path, repo: &Path, info: &pill_proto::wire::GitExportInfo, bundle: &Path, most: usize) -> Result<(pill_git_handoff::Applied, Option<BridgePlan>), String> {
    fetch_by(git, git, tmp, cache, bare, repo, info, bundle, most)
}

type Fetch = fn(&Git, &Dir, &Path, &Path, &Path, &pill_proto::wire::GitExportInfo, &Path, usize) -> Result<(pill_git_handoff::Applied, Option<BridgePlan>), String>;

/// [`fetch_within`] as a node lands one: git kept to the receiver's folder.
#[allow(clippy::too_many_arguments)]
fn fetch_kept(git: &Git, tmp: &Dir, cache: &Path, bare: &Path, repo: &Path, info: &pill_proto::wire::GitExportInfo, bundle: &Path, most: usize) -> Result<(pill_git_handoff::Applied, Option<BridgePlan>), String> {
    fetch_by(&git.clone().within(&repo.canonicalize().unwrap()), git, tmp, cache, bare, repo, info, bundle, most)
}

#[allow(clippy::too_many_arguments)]
fn fetch_by(applies: &Git, git: &Git, tmp: &Dir, cache: &Path, bare: &Path, repo: &Path, info: &pill_proto::wire::GitExportInfo, bundle: &Path, most: usize) -> Result<(pill_git_handoff::Applied, Option<BridgePlan>), String> {
    let (needs, _) = bundle_header(bundle)?;
    let checked = git.check_prerequisites(repo, &info.base_commit, &needs)?;
    assert_eq!(checked.has_base, checked.missing_prerequisites.iter().all(|sha| *sha != info.base_commit), "the base is missing exactly when it is not held: {checked:?}");
    let pack = tmp.at(&unique_name("bridge-"));
    let plan = if checked.missing_prerequisites.is_empty() {
        None
    } else {
        git.sync_cache(cache, &local(bare))?;
        Some(git.build_bridge_for(cache, &checked.missing_prerequisites, Some(&info.base_commit), &checked, most, GIT_HANDOFF_BRIDGE_MOST, &pack)?)
    };
    let target = format!("refs/pill/handoffs/{}", info.branch);
    let bridge = plan.as_ref().map(|plan| BridgeFiles { pack: &pack, sha256: &plan.sha256, extra_packs: &[], new_shallow_roots: &plan.new_shallow_roots, drop_shallow_roots: &plan.drop_shallow_roots });
    let applied = applies.apply(&ApplyRequest { folder: repo, branch: &info.branch, bundle, bundle_sha256: &info.bundle_sha256, bridge, target_ref: &target, expected_commit: &info.commit, checkout: false, reads_only: true })?;
    Ok((applied, plan))
}

/// A full clone of origin, as a person's: its own branches to merge in.
fn full_clone(tmp: &Dir, name: &str, bare: &Path) -> PathBuf {
    let at = tmp.at(name);
    sh(&tmp.0, &["clone", "-q", &file_url(bare), at.to_str().unwrap()]);
    at
}

/// A branch `branch` in `publisher` at origin's `main`, a side commit made
/// on `side_from` merged into it, bundled: its base is origin's `main`,
/// and its bundle needs `side_from` too.
fn merge_handoff(git: &Git, tmp: &Dir, publisher: &Path, branch: &str, side_from: &str) -> (pill_proto::wire::GitExportInfo, PathBuf, Vec<String>) {
    sh(publisher, &["fetch", "-q", "origin"]);
    sh(publisher, &["checkout", "-q", "-b", &format!("{branch}-side"), side_from]);
    commit_file(publisher, &format!("{}.txt", branch.replace('/', "-")), "side\n", "S1");
    sh(publisher, &["checkout", "-q", "-b", branch, "origin/main"]);
    sh(publisher, &["merge", "-q", "--no-ff", "-m", "M", &format!("{branch}-side")]);
    let bundle = tmp.at(&format!("{}.bundle", branch.replace('/', "-")));
    let info = export(git, publisher, Some(branch), &bundle);
    let (needs, _) = bundle_header(&bundle).unwrap();
    (info, bundle, needs)
}

/// Whether a repository's history and objects are whole, as far as its
/// shallow boundary goes.
fn whole(repo: &Path) -> bool {
    sh_ok(repo, &["fsck", "--connectivity-only", "--no-progress"])
}

fn shallow_of(repo: &Path) -> Vec<String> {
    let mut roots: Vec<String> = std::fs::read_to_string(repo.join(".git/shallow")).unwrap_or_default().lines().map(str::to_owned).collect();
    roots.sort();
    roots
}

fn sorted(mut shas: Vec<String>) -> Vec<String> {
    shas.sort();
    shas
}

#[test]
fn a_branch_goes_from_one_shallow_sandbox_to_another_drifted_one_and_the_hive_pushes_the_merge() {
    let tmp = Dir::new("flow");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);

    // 1. Same base: A and B both cloned at B0.
    let a = sandbox(&tmp, "sandbox-a", &bare);
    let b = sandbox(&tmp, "sandbox-b", &bare);
    sh(&a, &["checkout", "-q", "-b", "feat/x"]);
    commit_file(&a, "lib.txt", "one\nTWO\nthree\n", "C1");
    let c2 = commit_file(&a, "new.txt", "new\n", "C2");
    let bundle = tmp.at("c2.bundle");
    let info = export(&git, &a, None, &bundle);
    assert_eq!((info.branch.as_str(), info.commit.as_str(), info.base_commit.as_str(), info.base_ref.as_str()), ("feat/x", c2.as_str(), b0.as_str(), "origin/HEAD"));
    assert_eq!(info.commit_count, 2);
    assert_eq!(info.subjects, ["C2", "C1"]);
    assert_eq!(info.files_changed, ["lib.txt", "new.txt"]);
    assert!(info.is_shallow && !info.dirty);
    assert_eq!(info.origin_url.as_deref(), Some(file_url(&bare).as_str()));
    assert_eq!(sha256_file(&bundle).unwrap(), info.bundle_sha256);

    let cache = tmp.at("hub/cache/prj/abc.git");
    let got = fetch_into(&git, &tmp, &cache, &bare, &b, &info, &bundle);
    assert!(!got.bridged, "B holds B0: nothing to bridge");
    assert_eq!(got.commit, c2);
    assert_eq!(sh(&b, &["rev-parse", "refs/pill/handoffs/feat/x"]), c2);
    assert_eq!(sh(&b, &["diff", "--name-only", &format!("{b0}..{c2}")]), "lib.txt\nnew.txt");
    assert_eq!(sh(&b, &["rev-parse", "HEAD"]), b0, "nothing checked out for a reader");

    // 2. Drift: origin advances B0 -> B1 -> B2; C is cloned at B2 alone.
    commit_file(&dev, "other.txt", "b1\n", "B1");
    let b2 = commit_file(&dev, "other.txt", "b1\nb2\n", "B2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let c = sandbox(&tmp, "sandbox-c", &bare);
    assert!(!git.check_base(&c, &b0).unwrap().has_base, "C's depth-1 history does not reach B0");
    let got = fetch_into(&git, &tmp, &cache, &bare, &c, &info, &bundle);
    assert!(got.bridged, "the hub bridged B0..B2");
    assert_eq!(sh(&c, &["rev-parse", "refs/pill/handoffs/feat/x"]), c2);
    assert!(sh_ok(&c, &["cat-file", "-e", &format!("{b0}^{{commit}}")]), "C holds B0 now");
    assert_eq!(sh(&c, &["merge-base", &b2, &c2]), b0, "the merge base is the handoff's base");
    assert_eq!(sh(&c, &["diff", "--name-only", &format!("{b0}..{c2}")]), "lib.txt\nnew.txt");
    assert_eq!(sh(&c, &["log", "--format=%s", &format!("{b0}..{b2}")]), "B2\nB1");
    let shallow = std::fs::read_to_string(c.join(".git/shallow")).unwrap();
    assert_eq!(shallow.trim(), b0, "the boundary moved from B2 down to B0");
    assert!(sh_ok(&c, &["fsck", "--connectivity-only", "--no-progress"]), "C's repository is whole");

    // 3. Fix round: A commits C3 and publishes again; C fetches it over C2.
    let c3 = commit_file(&a, "new.txt", "new\nfixed\n", "C3 fix");
    let bundle3 = tmp.at("c3.bundle");
    let info3 = export(&git, &a, Some("feat/x"), &bundle3);
    assert_eq!((info3.commit.as_str(), info3.base_commit.as_str(), info3.commit_count), (c3.as_str(), b0.as_str(), 3));
    let got = fetch_into(&git, &tmp, &cache, &bare, &c, &info3, &bundle3);
    assert!(!got.bridged, "C holds B0 since the last fetch");
    assert_eq!(sh(&c, &["rev-parse", "refs/pill/handoffs/feat/x"]), c3);
    // A rewritten fix round (amended) still lands on the handoff ref.
    sh(&a, &["commit", "-q", "--amend", "-m", "C3 fix, amended"]);
    let c3b = sh(&a, &["rev-parse", "HEAD"]);
    let bundle3b = tmp.at("c3b.bundle");
    let info3b = export(&git, &a, Some("feat/x"), &bundle3b);
    fetch_into(&git, &tmp, &cache, &bare, &c, &info3b, &bundle3b);
    assert_eq!(sh(&c, &["rev-parse", "refs/pill/handoffs/feat/x"]), c3b);

    // 4. The Hive merges the handoff onto main (M1) in C, publishes it, and
    //    the hub pushes it to origin as a fast-forward.
    sh(&c, &["merge", "-q", "--no-ff", "-m", "M1", "refs/pill/handoffs/feat/x"]);
    let m1 = sh(&c, &["rev-parse", "HEAD"]);
    let merged = tmp.at("m1.bundle");
    let info_m = export(&git, &c, Some("main"), &merged);
    assert_eq!((info_m.commit.as_str(), info_m.base_commit.as_str()), (m1.as_str(), b2.as_str()));
    git.sync_cache(&cache, &local(&bare)).unwrap();
    git.import_bundle(&cache, &merged, "main", "refs/pill/handoffs/push-1", &m1).unwrap();
    let pushed = git.push_fast_forward(&cache, &local(&bare), &m1, "main").unwrap();
    assert_eq!((pushed.old.as_deref(), pushed.new.as_str(), pushed.pushed), (Some(b2.as_str()), m1.as_str(), true));
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), m1, "origin advanced to M1");
    // Again: nothing to do.
    assert!(!git.push_fast_forward(&cache, &local(&bare), &m1, "main").unwrap().pushed);

    // 5. Not a fast-forward: C3b (built on B0) is refused onto main (at M1),
    //    and origin is left as it was.
    git.import_bundle(&cache, &bundle3b, "feat/x", "refs/pill/handoffs/push-2", &c3b).unwrap();
    let refused = git.push_fast_forward(&cache, &local(&bare), &c3b, "main").unwrap_err();
    assert!(refused.contains("not a fast-forward"), "{refused}");
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), m1);
    // A new branch is made.
    let made = git.push_fast_forward(&cache, &local(&bare), &c3b, "review/x").unwrap();
    assert_eq!((made.old, made.pushed), (None, true));
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/review/x"]), c3b);

    // No sandbox holds a key or an askpass: nothing of the hub's reached them.
    for repo in [&a, &b, &c] {
        let config = std::fs::read_to_string(repo.join(".git/config")).unwrap();
        assert!(!config.contains("askpass") && !config.contains("credential") && !config.contains('@'), "{config}");
    }
}

#[test]
fn a_full_receiver_behind_the_base_gets_a_thin_bridge_and_stays_whole() {
    let tmp = Dir::new("full");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    // The receiver: a full clone at B0, while origin moves to B1 and the
    // publisher branches from B1.
    let full = tmp.at("full");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), full.to_str().unwrap()]);
    let b1 = commit_file(&dev, "lib.txt", "one\ntwo\nthree\nfour\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let a = sandbox(&tmp, "a", &bare);
    sh(&a, &["checkout", "-q", "-b", "feat/y"]);
    let c1 = commit_file(&a, "y.txt", "y\n", "C1");
    let bundle = tmp.at("y.bundle");
    let info = export(&git, &a, None, &bundle);
    assert_eq!(info.base_commit, b1);
    let checked = check(&git, &full, &b1);
    assert!(!checked.has_base && !checked.is_shallow);
    assert_eq!(checked.head_commit.as_deref(), Some(b0.as_str()));
    let got = fetch_into(&git, &tmp, &tmp.at("cache.git"), &bare, &full, &info, &bundle);
    assert!(got.bridged);
    assert_eq!(sh(&full, &["rev-parse", "refs/pill/handoffs/feat/y"]), c1);
    assert_eq!(sh(&full, &["rev-parse", "--is-shallow-repository"]), "false", "a full clone stays full");
    assert!(sh_ok(&full, &["fsck", "--connectivity-only", "--no-progress"]));
}

#[test]
fn a_handoff_more_than_a_mebibyte_travels_whole() {
    let tmp = Dir::new("big");
    let git = Git::default();
    let (bare, _dev, _b0) = origin(&tmp);
    let a = sandbox(&tmp, "a", &bare);
    let b = sandbox(&tmp, "b", &bare);
    sh(&a, &["checkout", "-q", "-b", "feat/big"]);
    // 3 MiB that does not compress.
    let mut seed = 0x9e3779b97f4a7c15u64;
    let body: Vec<u8> = (0..3 << 20)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed & 0xff) as u8
        })
        .collect();
    std::fs::write(a.join("blob.bin"), &body).unwrap();
    sh(&a, &["add", "blob.bin"]);
    sh(&a, &["commit", "-q", "-m", "big"]);
    let bundle = tmp.at("big.bundle");
    let info = export(&git, &a, None, &bundle);
    assert!(info.bundle_bytes > 1 << 20, "{}", info.bundle_bytes);
    // Cut into 1 MiB pieces and put together again, as the wire carries it.
    let bytes = std::fs::read(&bundle).unwrap();
    let pieces: Vec<&[u8]> = bytes.chunks(pill_proto::wire::ATTACHMENT_PIECE_MOST as usize).collect();
    assert!(pieces.len() >= 3);
    let rejoined = tmp.at("rejoined.bundle");
    std::fs::write(&rejoined, pieces.concat()).unwrap();
    fetch_into(&git, &tmp, &tmp.at("cache.git"), &bare, &b, &info, &rejoined);
    assert!(!sh(&b, &["show", "refs/pill/handoffs/feat/big:blob.bin"]).is_empty());
    assert_eq!(sh(&b, &["rev-parse", "refs/pill/handoffs/feat/big:blob.bin"]), sh(&a, &["rev-parse", "HEAD:blob.bin"]));
    // Too large for the receiver's limit: refused at export, nothing left.
    let small = tmp.at("small.bundle");
    let refused = git.export(&ExportRequest { folder: &a, branch: None, commit: None, base: None, max_bytes: 1 << 20, skip_dirty: false, out: &small }).unwrap_err();
    assert!(refused.contains("past the 1 MiB"), "{refused}");
    assert!(!small.exists());
}

/// A large file changed a little goes as a delta, in a bundle that may be
/// large as in one an older hub or a checkpoint takes. Of a branch and of a
/// detached commit alike.
#[test]
fn a_large_file_changed_a_little_stays_small_in_a_bundle_of_either_limit() {
    let tmp = Dir::new("large-file");
    let (_, dev, _) = origin(&tmp);
    let mut seed = 0x2545f4914f6cdd1du64;
    let mut body: Vec<u8> = (0..(33 << 20) / 8)
        .flat_map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed.to_le_bytes()
        })
        .collect();
    let keep = |body: &[u8], message: &str| {
        std::fs::write(dev.join("frozen.bin"), body).unwrap();
        sh(&dev, &["add", "--", "frozen.bin"]);
        sh(&dev, &["commit", "-q", "-m", message]);
        sh(&dev, &["rev-parse", "HEAD"])
    };
    let base = keep(&body, "Frozen");
    body[1 << 20] ^= 1;
    let head = keep(&body, "Frozen again");
    let git = Git::default();
    for commit in [None, Some(head.as_str())] {
        for max_bytes in [GIT_HANDOFF_LEGACY_BUNDLE_MOST, GIT_HANDOFF_BUNDLE_MOST] {
            let out = tmp.at("large.bundle");
            let bytes = git.export(&ExportRequest { folder: &dev, branch: Some("main"), commit, base: Some(&base), max_bytes, skip_dirty: false, out: &out }).unwrap().bundle_bytes;
            assert!(bytes < 1 << 20, "{commit:?} of at most {max_bytes}: {bytes}");
        }
    }
}

#[test]
fn tampered_bundles_unsafe_names_and_empty_branches_are_refused() {
    let tmp = Dir::new("refuse");
    let git = Git::default();
    let (bare, _dev, b0) = origin(&tmp);
    let a = sandbox(&tmp, "a", &bare);
    let b = sandbox(&tmp, "b", &bare);

    // Nothing past the base.
    sh(&a, &["checkout", "-q", "-b", "feat/empty"]);
    let none = git.export(&ExportRequest { folder: &a, branch: None, commit: None, base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &tmp.at("none.bundle") }).unwrap_err();
    assert!(none.contains("no commits past its base"), "{none}");

    // Option injection and ranges, as branch, base or target.
    for branch in ["--upload-pack=touch /tmp/pwned", "-b", "a..b", "x@{1}", "has space", "HEAD"] {
        assert!(git.export(&ExportRequest { folder: &a, branch: Some(branch), commit: None, base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &tmp.at("x.bundle") }).is_err(), "{branch}");
    }
    assert!(git.export(&ExportRequest { folder: &a, branch: None, commit: None, base: Some("--output=/tmp/x"), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &tmp.at("x.bundle") }).is_err());
    assert!(git.check_base(&a, "--all").is_err() && git.check_base(&a, &b0[..20]).is_err());

    let c1 = commit_file(&a, "z.txt", "z\n", "C1");
    let bundle = tmp.at("z.bundle");
    let info = export(&git, &a, None, &bundle);
    let apply = |target: &str, sha: &str, expected: &str, bundle: &Path, checkout: bool, reads_only: bool| {
        git.apply(&ApplyRequest { folder: &b, branch: "feat/empty", bundle, bundle_sha256: sha, bridge: None, target_ref: target, expected_commit: expected, checkout, reads_only })
    };
    // Origin's tracking refs and tags are landings now (`git_fetch`); another
    // remote's refs, notes, a pull ref, HEAD or an empty name never are.
    for target in ["refs/notes/v1", "refs/remotes/upstream/main", "refs/pull/1/head", "refs/tags/", "HEAD", "-refs/heads/x", "refs/heads/../x", "refs/pill/handoffs/"] {
        assert!(apply(target, &info.bundle_sha256, &c1, &bundle, false, false).is_err(), "{target}");
    }
    // A bundle changed on the way.
    let mut bytes = std::fs::read(&bundle).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    let tampered = tmp.at("tampered.bundle");
    std::fs::write(&tampered, &bytes).unwrap();
    let why = apply("refs/pill/handoffs/feat/empty", &info.bundle_sha256, &c1, &tampered, false, false).unwrap_err();
    assert!(why.contains("digest does not match"), "{why}");
    assert!(!sh_ok(&b, &["rev-parse", "--verify", "--quiet", "refs/pill/handoffs/feat/empty"]), "nothing landed");
    // A commit the bundle does not carry.
    let why = apply("refs/pill/handoffs/feat/empty", &info.bundle_sha256, &"e".repeat(40), &bundle, false, false).unwrap_err();
    assert!(why.contains("not"), "{why}");
    // A reader is never checked out for.
    let why = apply("refs/pill/handoffs/feat/empty", &info.bundle_sha256, &c1, &bundle, true, true).unwrap_err();
    assert!(why.contains("only reads"), "{why}");
    // A writer over changes is refused; clean, it is checked out.
    std::fs::write(b.join("lib.txt"), "changed\n").unwrap();
    let why = apply("refs/heads/review/z", &info.bundle_sha256, &c1, &bundle, true, false).unwrap_err();
    assert!(why.contains("has changes"), "{why}");
    sh(&b, &["checkout", "-q", "--", "lib.txt"]);
    let got = apply("refs/heads/review/z", &info.bundle_sha256, &c1, &bundle, true, false).unwrap();
    assert!(got.checked_out);
    assert_eq!(sh(&b, &["symbolic-ref", "--short", "HEAD"]), "review/z");
    assert_eq!(sh(&b, &["rev-parse", "HEAD"]), c1);
    // The branch checked out is never fetched over.
    let why = apply("refs/heads/review/z", &info.bundle_sha256, &c1, &bundle, false, false).unwrap_err();
    assert!(why.contains("checked out here"), "{why}");
    // A bridge pack changed on the way is refused before anything lands.
    let pack = tmp.at("bad.pack");
    std::fs::write(&pack, b"PACK not really").unwrap();
    let roots = vec![b0.clone()];
    let why = git
        .apply(&ApplyRequest {
            folder: &b,
            branch: "feat/empty",
            bundle: &bundle,
            bundle_sha256: &info.bundle_sha256,
            bridge: Some(BridgeFiles { pack: &pack, sha256: &"0".repeat(64), extra_packs: &[], new_shallow_roots: &roots, drop_shallow_roots: &[] }),
            target_ref: "refs/pill/handoffs/other",
            expected_commit: &c1,
            checkout: false,
            reads_only: true,
        })
        .unwrap_err();
    assert!(why.contains("bridge pack's digest"), "{why}");
}

#[test]
fn a_base_not_on_origin_is_never_bridged_or_pushed() {
    let tmp = Dir::new("orphan");
    let git = Git::default();
    let (bare, _dev, _b0) = origin(&tmp);
    let a = sandbox(&tmp, "a", &bare);
    // A base only A has: a local commit on main, then a branch from it.
    let local_base = commit_file(&a, "local.txt", "l\n", "local main");
    sh(&a, &["checkout", "-q", "-b", "feat/o"]);
    let c1 = commit_file(&a, "o.txt", "o\n", "C1");
    let bundle = tmp.at("o.bundle");
    let info = git.export(&ExportRequest { folder: &a, branch: None, commit: None, base: Some("main"), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &bundle }).unwrap();
    assert_eq!(info.base_commit, local_base);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let b = sandbox(&tmp, "b", &bare);
    let checked = check(&git, &b, &local_base);
    let why = git.build_bridge(&cache, &local_base, &checked, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &tmp.at("p.pack")).unwrap_err();
    assert!(why.contains("not on origin"), "{why}");
    let why = git.import_bundle(&cache, &bundle, "feat/o", "refs/pill/handoffs/x", &c1).unwrap_err();
    assert!(why.contains("not on origin"), "{why}");
}

/// A full clone (every thread's worktree checkout is one) whose HEAD is a
/// commit of its own, behind a handoff's base: bridged thin against what
/// it shares with origin, never made shallow; and refused, never made
/// shallow, when it shares nothing the hub knows.
#[test]
fn a_full_checkout_with_its_own_head_is_bridged_thin_and_never_made_shallow() {
    let tmp = Dir::new("full-own");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let full = tmp.at("full");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), full.to_str().unwrap()]);
    let mine = commit_file(&full, "mine.txt", "mine\n", "local, never pushed");
    // origin moves on; a sandbox branches from there.
    let b1 = commit_file(&dev, "lib.txt", "one\ntwo\nthree\nfour\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let a = sandbox(&tmp, "a", &bare);
    sh(&a, &["checkout", "-q", "-b", "feat/z"]);
    let c1 = commit_file(&a, "z.txt", "z\n", "C1");
    let bundle = tmp.at("z.bundle");
    let info = export(&git, &a, None, &bundle);
    assert_eq!(info.base_commit, b1);
    let (needs, carries) = pill_git_handoff::bundle_header(&bundle).unwrap();
    assert_eq!((needs, carries), (vec![b1.clone()], vec![(c1.clone(), "refs/heads/feat/z".to_owned())]));

    let checked = check(&git, &full, &b1);
    assert!(!checked.has_base && !checked.is_shallow);
    assert_eq!(checked.head_commit.as_deref(), Some(mine.as_str()));
    assert!(checked.known_commits.contains(&b0), "{:?}", checked.known_commits);
    let cache = tmp.at("hub/cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let plan = git.build_bridge(&cache, &b1, &checked, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &tmp.at("p.pack")).unwrap();
    assert!(plan.new_shallow_roots.is_empty() && plan.drop_shallow_roots.is_empty(), "{plan:?}");
    let got = fetch_into(&git, &tmp, &cache, &bare, &full, &info, &bundle);
    assert!(got.bridged);
    assert_eq!(got.shallow, Some(false), "a full checkout says it has no boundary");
    assert_eq!(sh(&full, &["rev-parse", "refs/pill/handoffs/feat/z"]), c1);
    assert_eq!(sh(&full, &["rev-parse", "--is-shallow-repository"]), "false", "a full clone stays full");
    assert!(!full.join(".git/shallow").exists());
    assert_eq!(sh(&full, &["merge-base", "main", "refs/pill/handoffs/feat/z"]), b0, "the real common ancestor");
    assert_eq!(sh(&full, &["rev-list", "--count", "main"]), "3", "all of main's history is still there");
    assert!(sh_ok(&full, &["fsck", "--connectivity-only", "--no-progress"]));

    // Whatever a bridge says, a full checkout is never made shallow.
    let roots = vec![b1.clone()];
    let why = git
        .apply(&ApplyRequest {
            folder: &full,
            branch: "feat/z",
            bundle: &bundle,
            bundle_sha256: &info.bundle_sha256,
            bridge: Some(BridgeFiles { pack: &tmp.at("p.pack"), sha256: &sha256_file(&tmp.at("p.pack")).unwrap(), extra_packs: &[], new_shallow_roots: &roots, drop_shallow_roots: &[] }),
            target_ref: "refs/pill/handoffs/other",
            expected_commit: &c1,
            checkout: false,
            reads_only: true,
        })
        .unwrap_err();
    assert!(why.contains("full"), "{why}");
    assert!(!full.join(".git/shallow").exists());

    // A full checkout that shares nothing the hub knows: refused, plainly.
    let lone = tmp.at("lone");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), lone.to_str().unwrap()]);
    commit_file(&lone, "mine.txt", "mine\n", "local, never pushed");
    sh(&lone, &["remote", "set-head", "origin", "-d"]);
    sh(&lone, &["update-ref", "-d", "refs/remotes/origin/main"]);
    let lone_checked = check(&git, &lone, &b1);
    assert!(!lone_checked.is_shallow && lone_checked.known_commits.is_empty(), "{lone_checked:?}");
    let why = git.build_bridge(&cache, &b1, &lone_checked, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &tmp.at("q.pack")).unwrap_err();
    assert!(why.contains("git fetch origin") && !why.contains("branch_fetch"), "{why}");
    assert!(!lone.join(".git/shallow").exists());
}

/// A bridge cut short (its pack in, its shallow boundary not moved) leaves
/// the base present but unwalkable: that reads as missing, and the next
/// fetch bridges it again.
#[test]
fn a_base_left_disconnected_by_a_cut_short_bridge_is_bridged_again() {
    let tmp = Dir::new("cut-short");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let a = sandbox(&tmp, "a", &bare);
    sh(&a, &["checkout", "-q", "-b", "feat/c"]);
    commit_file(&a, "c.txt", "c\n", "C1");
    let bundle = tmp.at("c.bundle");
    let info = export(&git, &a, None, &bundle);
    commit_file(&dev, "other.txt", "b1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let c = sandbox(&tmp, "c", &bare);
    let checked = check(&git, &c, &b0);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let pack = tmp.at("cut.pack");
    git.build_bridge(&cache, &b0, &checked, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap();
    // The pack goes in; the shallow boundary never moves.
    let out = Command::new("git").args(["index-pack", "--stdin", "--fix-thin"]).current_dir(&c).stdin(std::fs::File::open(&pack).unwrap()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(sh_ok(&c, &["cat-file", "-e", &format!("{b0}^{{commit}}")]), "B0's commit is there");
    assert!(!git.check_base(&c, &b0).unwrap().has_base, "but not walkable: missing");
    let got = fetch_into(&git, &tmp, &cache, &bare, &c, &info, &bundle);
    assert!(got.bridged);
    assert!(git.check_base(&c, &b0).unwrap().has_base);
    assert!(sh_ok(&c, &["fsck", "--connectivity-only", "--no-progress"]));
}

/// Where a full checkout's HEAD meets origin is always the first commit it
/// reports, however many remote branches come before it; and a full
/// checkout too far behind is told to fetch, a shallow one to start anew.
#[test]
fn a_full_checkouts_meeting_point_comes_first_and_each_is_told_how_to_catch_up() {
    let tmp = Dir::new("known-first");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let full = tmp.at("full");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), full.to_str().unwrap()]);
    commit_file(&full, "mine.txt", "mine\n", "local, never pushed");
    // Forty remote branches that sort before origin/main, each at a commit
    // of its own.
    sh(&full, &["checkout", "-q", "-b", "side", &b0]);
    for n in 0..40 {
        let sha = commit_file(&full, "side.txt", &format!("{n}\n"), &format!("side {n}"));
        sh(&full, &["update-ref", &format!("refs/remotes/origin/a{n:02}"), &sha]);
    }
    sh(&full, &["checkout", "-q", "main"]);
    // No origin/HEAD: where HEAD meets origin is found from the first
    // remote branch, and origin/main (holding B0) sorts past the most.
    sh(&full, &["remote", "set-head", "origin", "-d"]);
    let b1 = commit_file(&dev, "lib.txt", "B1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let checked = check(&git, &full, &b1);
    assert_eq!(checked.known_commits.len(), pill_git_handoff::KNOWN_COMMITS_MOST);
    assert_eq!(checked.known_commits[0], b0, "where HEAD meets origin/HEAD, first: {:?}", &checked.known_commits[..3]);

    // Past the most commits a bridge carries: a full checkout is told to fetch.
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let why = git.build_bridge(&cache, &b1, &checked, 0, GIT_HANDOFF_BRIDGE_MOST, &tmp.at("p.pack")).unwrap_err();
    assert!(why.contains("git fetch origin") && !why.contains("branch_fetch"), "{why}");
    // A shallow one, to unshallow or start from a newer checkout.
    commit_file(&dev, "lib.txt", "B2\n", "B2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let late = sandbox(&tmp, "late", &bare);
    let checked = check(&git, &late, &b0);
    let why = git.build_bridge(&cache, &b0, &checked, 0, GIT_HANDOFF_BRIDGE_MOST, &tmp.at("q.pack")).unwrap_err();
    assert!(why.contains("git_fetch with unshallow: true") && why.contains("newer checkout"), "{why}");
}

/// Adds `n` commits on top of origin's `main` in the bare repository itself,
/// in one git run: its new tip.
fn grow_main(bare: &Path, n: usize) -> String {
    let from = sh(bare, &["rev-parse", "refs/heads/main"]);
    let at: u64 = sh(bare, &["log", "-1", "--format=%ct", "refs/heads/main"]).parse().unwrap();
    let mut stream = String::new();
    for i in 1..=n {
        let (said, body) = (format!("G{i}"), format!("{i}\n"));
        stream += &format!("commit refs/heads/main\ncommitter Pill Test <test@pill.invalid> {} +0000\ndata {}\n{said}\n", at + i as u64, said.len());
        if i == 1 {
            stream += &format!("from {from}\n");
        }
        stream += &format!("M 100644 inline grown.txt\ndata {}\n{body}\n", body.len());
    }
    let stream_at = bare.with_extension("stream");
    std::fs::write(&stream_at, stream).unwrap();
    let out = Command::new("git").args(NO_UPKEEP).args(["fast-import", "--quiet"]).current_dir(bare).stdin(std::fs::File::open(&stream_at).unwrap()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    sh(bare, &["rev-parse", "refs/heads/main"])
}

/// A full checkout further behind a handoff's base than a shallow one is
/// ever bridged: refused past the most it is given, saying what it can do;
/// within it, bridged whole, left full, its history joined.
#[test]
fn a_full_checkout_is_bridged_past_what_a_shallow_one_is() {
    let tmp = Dir::new("full-far");
    let git = Git::default();
    let (bare, _dev, b0) = origin(&tmp);
    let full = full_clone(&tmp, "full", &bare);
    let mine = commit_file(&full, "mine.txt", "mine\n", "local, never pushed");
    let behind = BRIDGE_COMMITS_MOST + 5;
    let tip = grow_main(&bare, behind);
    let a = sandbox(&tmp, "a", &bare);
    sh(&a, &["checkout", "-q", "-b", "feat/far"]);
    let c1 = commit_file(&a, "far.txt", "far\n", "C1");
    let bundle = tmp.at("far.bundle");
    let info = export(&git, &a, None, &bundle);
    assert_eq!(info.base_commit, tip);
    let cache = tmp.at("cache.git");

    let why = fetch_within(&git, &tmp, &cache, &bare, &full, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap_err();
    assert!(why.contains(&format!("more than {BRIDGE_COMMITS_MOST} commits from the handoff's base")), "{why}");
    assert!(why.contains("git fetch origin") && why.contains("origin credentials") && !why.contains("branch_fetch"), "{why}");
    assert!(sh(&full, &["for-each-ref", "refs/pill/"]).is_empty(), "nothing applied");

    // Exactly as many as it may, then.
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &full, &info, &bundle, behind).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged);
    assert_eq!(plan.commits, behind, "{plan:?}");
    assert!(plan.new_shallow_roots.is_empty() && plan.drop_shallow_roots.is_empty(), "{plan:?}");
    assert_eq!(sh(&full, &["rev-parse", "--is-shallow-repository"]), "false");
    assert!(!full.join(".git/shallow").exists());
    assert_eq!(sh(&full, &["rev-parse", "refs/pill/handoffs/feat/far"]), c1);
    assert_eq!(sh(&full, &["merge-base", &mine, &c1]), b0);
    assert!(fsck_full(&full));
}

/// What `git_fetch` landed on its own refs is known to be shared with
/// origin, so the next bridge carries only what came after it; never a
/// handoff's own ref, and neither those nor origin's branches crowd the
/// other out, however many there are.
#[test]
fn what_git_fetch_landed_is_known_and_bridged_from() {
    let tmp = Dir::new("known-fetched");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let full = full_clone(&tmp, "full", &bare);
    let mine = commit_file(&full, "mine.txt", "mine\n", "local, never pushed");
    let push = |n: usize| {
        let sha = commit_file(&dev, "lib.txt", &format!("C{n}\n"), &format!("C{n}"));
        sh(&dev, &["push", "-q", "origin", "main"]);
        sha
    };
    // origin/main (and origin/HEAD) at C1, a commit landed at C3, and a
    // branch served from the hub's cache at C4; origin itself at C6.
    let c1 = push(1);
    sh(&full, &["fetch", "-q", "origin"]);
    push(2);
    let c3 = push(3);
    let land = |onto: String| sh(&full, &["fetch", "-q", &file_url(&bare), &format!("main:{onto}")]);
    land(format!("refs/pill/handoffs/commits/{}", &c3[..12]));
    let c4 = push(4);
    land("refs/pill/handoffs/origin/main".to_owned());
    push(5);
    let c6 = push(6);
    // A handoff fetched, never on origin, and a tag's own object.
    sh(&full, &["update-ref", "refs/pill/handoffs/feat/own", &mine]);
    sh(&full, &["tag", "-a", "-m", "t", "noted", &b0]);
    let tag = sh(&full, &["rev-parse", "refs/tags/noted"]);
    sh(&full, &["update-ref", "refs/pill/handoffs/commits/noted", &tag]);
    // More branches of origin's than are named, each newer than those.
    let later = |n: u64| {
        let date = format!("@{} +0000", 4_000_000_000 + n);
        let out = Command::new("git")
            .args(["-c", "user.name=Pill Test", "-c", "user.email=test@pill.invalid", "commit-tree", "-p", &b0, "-m", &format!("side {n}"), &format!("{b0}^{{tree}}")])
            .current_dir(&full)
            .env("GIT_COMMITTER_DATE", date)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let branches: Vec<String> = (0..40).map(later).collect();
    for (n, sha) in branches.iter().enumerate() {
        sh(&full, &["update-ref", &format!("refs/remotes/origin/a{n:02}"), sha]);
    }

    let checked = check(&git, &full, &c6);
    let known = &checked.known_commits;
    assert_eq!((known.len(), &known[0]), (pill_git_handoff::KNOWN_COMMITS_MOST, &b0), "where HEAD meets origin, first: {known:?}");
    for (what, sha) in [("origin/HEAD's", &c1), ("the commit landed", &c3), ("the branch landed", &c4)] {
        assert!(known.contains(sha), "{what}: {known:?}");
    }
    assert!(!known.contains(&mine) && !known.contains(&tag), "{known:?}");
    // Two commits past C4, where six are past HEAD.
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let cut = |checked: &BaseCheck| git.build_bridge_for(&cache, std::slice::from_ref(&c6), Some(&c6), checked, 2, GIT_HANDOFF_BRIDGE_MOST, &tmp.at(&unique_name("known-")));
    assert_eq!(cut(&checked).unwrap().commits, 2);
    assert!(cut(&BaseCheck { known_commits: vec![b0.clone(), c1.clone()], ..checked.clone() }).unwrap_err().contains("more than 2 commits"));

    // As many landed commits, newer still: origin's own are not left out.
    for n in 40..80 {
        let sha = later(n);
        sh(&full, &["update-ref", &format!("refs/pill/handoffs/commits/{}", &sha[..12]), &sha]);
    }
    let known = check(&git, &full, &c6).known_commits;
    assert_eq!((known.len(), &known[0]), (pill_git_handoff::KNOWN_COMMITS_MOST, &b0), "{known:?}");
    assert!(known.contains(&c1), "{known:?}");
    let of_origin = known.iter().filter(|sha| branches.contains(sha)).count();
    assert!((14..=16).contains(&of_origin), "half each: {of_origin} of {known:?}");
}

/// Wave J: a depth-1 sandbox holds the handoff's base (its shallow root),
/// but the bundle also needs an older commit a merge in it brings (its
/// side branch's parent, below the sandbox's boundary). Bridging the base
/// alone left `git bundle verify` failing; every missing prerequisite is
/// bridged now, and the boundary deepens to it.
#[test]
fn a_prerequisite_older_than_a_held_base_is_bridged_and_the_boundary_deepens() {
    let tmp = Dir::new("wave-j");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    commit_file(&dev, "other.txt", "b1\n", "B1");
    let b2 = commit_file(&dev, "other.txt", "b1\nb2\n", "B2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let publisher = full_clone(&tmp, "pub", &bare);
    let (info, bundle, needs) = merge_handoff(&git, &tmp, &publisher, "feat/j", &b0);
    assert_eq!(info.base_commit, b2);
    assert_eq!(sorted(needs.clone()), sorted(vec![b2.clone(), b0.clone()]), "the bundle needs its base and the side's parent");

    // The sandbox, cloned at B2: it holds the base, and lacks B0.
    let r = sandbox(&tmp, "r", &bare);
    let checked = git.check_prerequisites(&r, &b2, &needs).unwrap();
    assert!(checked.has_base, "{checked:?}");
    assert_eq!(checked.missing_prerequisites, std::slice::from_ref(&b0));
    // A check of the base alone says nothing is missing: what fell before.
    let base_only = check(&git, &r, &b2);
    assert!(base_only.has_base && base_only.missing_prerequisites.is_empty());
    let unbridged = git.apply(&ApplyRequest { folder: &r, branch: &info.branch, bundle: &bundle, bundle_sha256: &info.bundle_sha256, bridge: None, target_ref: "refs/pill/handoffs/before", expected_commit: &info.commit, checkout: false, reads_only: true }).unwrap_err();
    assert!(unbridged.contains("does not fit"), "{unbridged}");
    // A node from before (its base alone checked): the hub judges B0
    // missing from its boundary.
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    assert_eq!(git.infer_missing_prerequisites(&cache, &needs, &b2, true, &base_only).unwrap(), std::slice::from_ref(&b0));

    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    let plan = plan.expect("bridged");
    assert!(got.bridged && plan.ancestor, "{plan:?}");
    assert_eq!((plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice()), (std::slice::from_ref(&b0), std::slice::from_ref(&b2)));
    assert_eq!(shallow_of(&r), std::slice::from_ref(&b0), "the boundary deepened to B0");
    assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/feat/j"]), info.commit);
    assert!(sh_ok(&r, &["bundle", "verify", bundle.to_str().unwrap()]));
    assert!(whole(&r));
    assert_eq!(sh(&r, &["merge-base", &b2, &info.commit]), b2);
    // Fetched again: nothing is missing, nothing bridged.
    let (again, plan) = fetch_within(&git, &tmp, &cache, &bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert!(!again.bridged && plan.is_none());
}

/// A bundle needing its base and a side branch's commit merged into main
/// (neither an ancestor nor a descendant of the sandbox's boundary), for a
/// sandbox holding neither, and one holding the base alone: each gets all
/// it lacks in one bridge.
#[test]
fn every_missing_prerequisite_of_a_merge_is_bridged_whichever_the_sandbox_holds() {
    let tmp = Dir::new("multi");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let root = sh(&dev, &["rev-parse", &format!("{b0}^")]);
    let b1 = commit_file(&dev, "lib.txt", "B1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    // An old sandbox at B1, before main merges a side branch made on B-root.
    let old = sandbox(&tmp, "old", &bare);
    sh(&dev, &["checkout", "-q", "-b", "side", &root]);
    let p1 = commit_file(&dev, "side.txt", "p1\n", "P1");
    sh(&dev, &["checkout", "-q", "main"]);
    sh(&dev, &["merge", "-q", "--no-ff", "-m", "B2", "side"]);
    let b2 = sh(&dev, &["rev-parse", "HEAD"]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    // The handoff: a branch at B2 merging a commit made on P1.
    let publisher = full_clone(&tmp, "pub", &bare);
    let (info, bundle, needs) = merge_handoff(&git, &tmp, &publisher, "feat/m", &p1);
    assert_eq!(info.base_commit, b2);
    assert_eq!(sorted(needs.clone()), sorted(vec![b2.clone(), p1.clone()]));
    let cache = tmp.at("cache.git");

    // Neither held: B2 bridged up from B1, P1 alone as a new root.
    let checked = git.check_prerequisites(&old, &b2, &needs).unwrap();
    assert!(!checked.has_base);
    assert_eq!(sorted(checked.missing_prerequisites.clone()), sorted(vec![b2.clone(), p1.clone()]));
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &old, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && !plan.ancestor, "{plan:?}");
    assert_eq!(plan.commits, 2, "B2 and P1: {plan:?}");
    assert_eq!(shallow_of(&old), sorted(vec![b1.clone(), p1.clone()]));
    assert!(whole(&old));
    assert_eq!(sh(&old, &["merge-base", &b1, &info.commit]), b1);
    assert_eq!(sh(&old, &["merge-base", &b2, &info.commit]), b2);
    assert_eq!(sh(&old, &["rev-parse", "refs/pill/handoffs/feat/m"]), info.commit);

    // The base held (cloned at B2), P1 below its boundary: the way from P1
    // up to B2, B2's boundary dropped.
    let new = sandbox(&tmp, "new", &bare);
    let checked = git.check_prerequisites(&new, &b2, &needs).unwrap();
    assert!(checked.has_base);
    assert_eq!(checked.missing_prerequisites, std::slice::from_ref(&p1));
    git.sync_cache(&cache, &local(&bare)).unwrap();
    assert_eq!(git.infer_missing_prerequisites(&cache, &needs, &b2, true, &check(&git, &new, &b2)).unwrap(), std::slice::from_ref(&p1), "judged alike for a node from before");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &new, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.ancestor);
    assert_eq!(plan.drop_shallow_roots, std::slice::from_ref(&b2));
    assert!(!shallow_of(&new).contains(&b2) && shallow_of(&new).contains(&p1), "{:?}", shallow_of(&new));
    assert!(whole(&new));
    assert_eq!(sh(&new, &["merge-base", &b2, &info.commit]), b2);
}

/// main raced far past an old merge parent: a prerequisite beside the base
/// further than a bridge carries comes alone, as a new shallow root; and so
/// does the base itself that far, said unjoined.
#[test]
fn an_old_secondary_prerequisite_past_the_most_comes_alone_and_so_does_the_base() {
    let tmp = Dir::new("far");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let a = sandbox(&tmp, "a", &bare);
    sh(&a, &["checkout", "-q", "-b", "feat/old"]);
    commit_file(&a, "old.txt", "old\n", "O1");
    let old_bundle = tmp.at("old.bundle");
    let old_info = export(&git, &a, None, &old_bundle);
    assert_eq!(old_info.base_commit, b0);
    let mut b4 = String::new();
    for n in 1..=4 {
        b4 = commit_file(&dev, "other.txt", &format!("b{n}\n"), &format!("B{n}"));
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let publisher = full_clone(&tmp, "pub", &bare);
    let (info, bundle, needs) = merge_handoff(&git, &tmp, &publisher, "feat/far", &b0);
    assert_eq!(info.base_commit, b4);
    assert_eq!(sorted(needs), sorted(vec![b4.clone(), b0.clone()]));
    let r = sandbox(&tmp, "r", &bare);
    let cache = tmp.at("cache.git");

    // B0 is five commits from B4, past the two carried: B0 alone.
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &r, &info, &bundle, 2).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged);
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice()), (1, std::slice::from_ref(&b0)), "{plan:?}");
    assert!(plan.drop_shallow_roots.is_empty());
    assert_eq!(shallow_of(&r), sorted(vec![b0.clone(), b4.clone()]));
    assert!(whole(&r));
    assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/feat/far"]), info.commit);

    // The handoff built on B0 itself, for a sandbox at B4: B0 alone too.
    let late = sandbox(&tmp, "late", &bare);
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &late, &old_info, &old_bundle, 2).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && !plan.ancestor, "{plan:?}");
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.unjoined), (1, std::slice::from_ref(&b0), Some(UnjoinedBridge::Drifted)), "{plan:?}");
    assert_eq!(shallow_of(&late), sorted(vec![b0.clone(), b4.clone()]));
    assert_eq!(sh(&late, &["diff", "--name-only", &format!("{b0}..{}", old_info.commit)]), "old.txt");
    assert!(fsck_full(&late));
}

/// A full checkout behind both the base and a side commit merged into
/// main gets one thin bridge for both, and stays full.
#[test]
fn a_full_checkout_missing_several_prerequisites_gets_one_thin_bridge_and_stays_whole() {
    let tmp = Dir::new("full-multi");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let root = sh(&dev, &["rev-parse", &format!("{b0}^")]);
    let full = full_clone(&tmp, "full", &bare);
    commit_file(&dev, "lib.txt", "B1\n", "B1");
    sh(&dev, &["checkout", "-q", "-b", "side", &root]);
    let p1 = commit_file(&dev, "side.txt", "p1\n", "P1");
    sh(&dev, &["checkout", "-q", "main"]);
    sh(&dev, &["merge", "-q", "--no-ff", "-m", "B2", "side"]);
    let b2 = sh(&dev, &["rev-parse", "HEAD"]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    let publisher = full_clone(&tmp, "pub", &bare);
    let (info, bundle, needs) = merge_handoff(&git, &tmp, &publisher, "feat/f", &p1);
    assert_eq!(sorted(needs.clone()), sorted(vec![b2.clone(), p1.clone()]));

    let checked = git.check_prerequisites(&full, &b2, &needs).unwrap();
    assert!(!checked.has_base && !checked.is_shallow);
    assert_eq!(sorted(checked.missing_prerequisites.clone()), sorted(vec![b2.clone(), p1.clone()]));
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    assert_eq!(sorted(git.infer_missing_prerequisites(&cache, &needs, &b2, false, &check(&git, &full, &b2)).unwrap()), sorted(vec![b2.clone(), p1.clone()]));
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &full, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.new_shallow_roots.is_empty() && plan.drop_shallow_roots.is_empty(), "{plan:?}");
    assert_eq!(plan.commits, 3, "B1, P1 and B2: {plan:?}");
    assert_eq!(sh(&full, &["rev-parse", "--is-shallow-repository"]), "false", "a full clone stays full");
    assert!(whole(&full));
    assert_eq!(sh(&full, &["rev-parse", "refs/pill/handoffs/feat/f"]), info.commit);
    assert_eq!(sh(&full, &["merge-base", &b0, &info.commit]), b0);
}

/// A node from before, in a working sandbox: its HEAD is a commit of its
/// own the hub never saw, its history pulled past its clone's boundary,
/// and it holds the base. What the base reaches above the boundary is held;
/// what lies below the boundary is missing.
#[test]
fn a_legacy_sandboxs_held_base_anchors_what_it_holds_above_its_boundary() {
    let tmp = Dir::new("anchor");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let b1 = commit_file(&dev, "other.txt", "b1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let s = sandbox(&tmp, "s", &bare);
    let b2 = commit_file(&dev, "other.txt", "b1\nb2\n", "B2");
    let b3 = commit_file(&dev, "other.txt", "b1\nb2\nb3\n", "B3");
    sh(&dev, &["push", "-q", "origin", "main"]);
    sh(&s, &["fetch", "-q", "origin"]);
    sh(&s, &["checkout", "-q", "-b", "work", "origin/main"]);
    let own = commit_file(&s, "mine.txt", "mine\n", "never pushed");
    let checked = check(&git, &s, &b3);
    assert!(checked.has_base && checked.is_shallow);
    assert_eq!(checked.shallow_roots, std::slice::from_ref(&b1), "the boundary stayed at B1");
    assert_eq!(checked.head_commit.as_deref(), Some(own.as_str()));
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    assert!(!git.has_commit(&cache, &own), "the hub never saw its HEAD");
    // B2 lies under the base, above the boundary: held. B0 lies below it.
    let needs = vec![b3.clone(), b2.clone(), b1.clone(), b0.clone()];
    assert_eq!(git.infer_missing_prerequisites(&cache, &needs, &b3, true, &checked).unwrap(), std::slice::from_ref(&b0));
    // And what a node that checks them all says.
    assert_eq!(git.check_prerequisites(&s, &b3, &needs).unwrap().missing_prerequisites, std::slice::from_ref(&b0));
    // Not holding the base, nothing anchors B2: it reads as missing.
    assert_eq!(git.infer_missing_prerequisites(&cache, &needs, &b3, false, &checked).unwrap(), vec![b3.clone(), b2.clone(), b0.clone()]);
}

/// Each part within the most, together past it: the base's part is
/// bridged whole, and the old merge parent beside it comes alone.
#[test]
fn a_secondary_prerequisite_that_would_take_the_bridge_past_the_most_comes_alone() {
    let tmp = Dir::new("budget");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let b1 = commit_file(&dev, "other.txt", "b1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let old = sandbox(&tmp, "old", &bare);
    commit_file(&dev, "other.txt", "b1\nb2\n", "B2");
    let b3 = commit_file(&dev, "other.txt", "b1\nb2\nb3\n", "B3");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let publisher = full_clone(&tmp, "pub", &bare);
    let (info, bundle, needs) = merge_handoff(&git, &tmp, &publisher, "feat/budget", &b0);
    assert_eq!(info.base_commit, b3);
    assert_eq!(sorted(needs), sorted(vec![b3.clone(), b0.clone()]));
    let cache = tmp.at("cache.git");
    // B3's part (B2, B3) and B0's (B0, B1) are two each: four past three.
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &old, &info, &bundle, 3).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && !plan.ancestor, "{plan:?}");
    assert_eq!(plan.commits, 3, "B2, B3 and B0 alone: {plan:?}");
    assert_eq!(plan.new_shallow_roots, std::slice::from_ref(&b0));
    assert!(plan.drop_shallow_roots.is_empty());
    assert_eq!(shallow_of(&old), sorted(vec![b0.clone(), b1.clone()]));
    assert!(whole(&old));
    assert_eq!(sh(&old, &["rev-parse", "refs/pill/handoffs/feat/budget"]), info.commit);
    assert_eq!(sh(&old, &["merge-base", &b3, &info.commit]), b3);
}

/// An empty folder `git init`ed (a reader's sandbox with no checkout).
fn empty_repo(tmp: &Dir, name: &str) -> PathBuf {
    let at = tmp.at(name);
    std::fs::create_dir_all(&at).unwrap();
    sh(&at, &["init", "-q"]);
    at
}

/// Whether a pack (no thin one) holds `object`: indexed into a bare probe
/// of its own.
fn pack_holds(tmp: &Dir, pack: &Path, object: &str) -> bool {
    let probe = tmp.at(&unique_name("probe-"));
    sh(&tmp.0, &["init", "-q", "--bare", probe.to_str().unwrap()]);
    let out = Command::new("git").args(["index-pack", "--stdin"]).current_dir(&probe).stdin(std::fs::File::open(pack).unwrap()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    sh_ok(&probe, &["cat-file", "-e", object])
}

/// An empty pack is its 12-byte header and 20-byte trailer alone.
const EMPTY_PACK: u64 = 32;

#[test]
fn an_empty_git_init_repo_is_bridged_from_nothing_and_again_on_top() {
    let tmp = Dir::new("empty");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let a = sandbox(&tmp, "a", &bare);
    sh(&a, &["checkout", "-q", "-b", "feat/e"]);
    commit_file(&a, "lib.txt", "one\nTWO\nthree\n", "C1");
    let bundle = tmp.at("e.bundle");
    let info = export(&git, &a, None, &bundle);
    assert_eq!(info.base_commit, b0);

    let empty = empty_repo(&tmp, "reader");
    assert!(git.is_empty_repo(&empty).unwrap());
    let checked = check(&git, &empty, &b0);
    assert!(checked.is_shallow && !checked.has_base, "{checked:?}");
    assert!(checked.head_commit.is_none() && checked.shallow_roots.is_empty() && checked.known_commits.is_empty(), "{checked:?}");
    let cache = tmp.at("cache.git");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &empty, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.bytes > EMPTY_PACK, "{plan:?}");
    assert_eq!(plan.new_shallow_roots, std::slice::from_ref(&b0));
    assert_eq!(shallow_of(&empty), vec![b0.clone()]);
    assert!(whole(&empty));
    assert_eq!(sh(&empty, &["rev-parse", "refs/pill/handoffs/feat/e"]), info.commit);
    assert_eq!(sh(&empty, &["diff", "--name-only", &format!("{b0}..{}", info.commit)]), "lib.txt");
    assert!(!git.is_empty_repo(&empty).unwrap(), "it holds commits now");

    // A newer handoff, on a newer base, lands on top of it.
    commit_file(&dev, "other.txt", "b1\n", "B1");
    let b1 = sh(&dev, &["rev-parse", "HEAD"]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    let b = sandbox(&tmp, "b", &bare);
    sh(&b, &["checkout", "-q", "-b", "feat/f"]);
    commit_file(&b, "f.txt", "f\n", "F1");
    let bundle2 = tmp.at("f.bundle");
    let info2 = export(&git, &b, None, &bundle2);
    assert_eq!(info2.base_commit, b1);
    let checked = check(&git, &empty, &b1);
    assert!(checked.is_shallow && !checked.has_base);
    assert_eq!(checked.shallow_roots, std::slice::from_ref(&b0));
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &empty, &info2, &bundle2, BRIDGE_COMMITS_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.bytes > EMPTY_PACK, "{plan:?}");
    assert_eq!(plan.commits, 1, "B1 alone, up from B0: {plan:?}");
    assert_eq!(shallow_of(&empty), vec![b0.clone()]);
    assert!(whole(&empty));
    assert_eq!(sh(&empty, &["rev-parse", "refs/pill/handoffs/feat/f"]), info2.commit);
    assert_eq!(sh(&empty, &["merge-base", &b1, &info2.commit]), b1);
    assert_eq!(sh(&empty, &["rev-parse", "refs/pill/handoffs/feat/e"]), info.commit, "the first handoff stays");
}

#[test]
fn an_empty_git_init_repo_gets_every_prerequisite_of_a_merge() {
    let tmp = Dir::new("empty-merge");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let root = sh(&dev, &["rev-parse", &format!("{b0}^")]);
    sh(&dev, &["checkout", "-q", "-b", "side", &root]);
    let p1 = commit_file(&dev, "side.txt", "p1\n", "P1");
    sh(&dev, &["checkout", "-q", "main"]);
    sh(&dev, &["merge", "-q", "--no-ff", "-m", "B1", "side"]);
    let b1 = sh(&dev, &["rev-parse", "HEAD"]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    let publisher = full_clone(&tmp, "pub", &bare);
    let (info, bundle, needs) = merge_handoff(&git, &tmp, &publisher, "feat/m", &p1);
    assert_eq!(info.base_commit, b1);
    assert_eq!(sorted(needs.clone()), sorted(vec![b1.clone(), p1.clone()]));

    let empty = empty_repo(&tmp, "reader");
    let checked = git.check_prerequisites(&empty, &b1, &needs).unwrap();
    assert!(checked.is_shallow && !checked.has_base);
    assert_eq!(sorted(checked.missing_prerequisites.clone()), sorted(needs.clone()));
    let cache = tmp.at("cache.git");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &empty, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.bytes > EMPTY_PACK, "{plan:?}");
    assert_eq!(shallow_of(&empty), sorted(vec![b1.clone(), p1.clone()]));
    assert!(whole(&empty));
    assert_eq!(sh(&empty, &["rev-parse", "refs/pill/handoffs/feat/m"]), info.commit);
    assert_eq!(sh(&empty, &["merge-base", &b1, &info.commit]), b1);
}

#[test]
fn a_full_repo_on_an_orphan_branch_is_not_empty_and_never_made_shallow() {
    let tmp = Dir::new("orphan");
    let git = Git::default();
    let (bare, _dev, b0) = origin(&tmp);
    let a = sandbox(&tmp, "a", &bare);
    sh(&a, &["checkout", "-q", "-b", "feat/o"]);
    let c1 = commit_file(&a, "o.txt", "o\n", "C1");
    let bundle = tmp.at("o.bundle");
    let info = export(&git, &a, None, &bundle);

    let full = full_clone(&tmp, "full", &bare);
    sh(&full, &["checkout", "-q", "--orphan", "fresh"]);
    assert!(git.resolve(&full, "HEAD").is_none(), "HEAD is unborn");
    assert!(!git.is_empty_repo(&full).unwrap(), "main still holds commits");
    let checked = check(&git, &full, &b0);
    assert!(!checked.is_shallow && checked.head_commit.is_none(), "{checked:?}");
    assert!(checked.known_commits.contains(&b0), "{checked:?}");
    // Whatever a bridge says, it is never made shallow.
    let pack = tmp.at("any.pack");
    std::fs::write(&pack, b"not a pack").unwrap();
    let sha = sha256_file(&pack).unwrap();
    let roots = vec![b0.clone()];
    let refused = git
        .apply(&ApplyRequest {
            folder: &full,
            branch: &info.branch,
            bundle: &bundle,
            bundle_sha256: &info.bundle_sha256,
            bridge: Some(BridgeFiles { pack: &pack, sha256: &sha, extra_packs: &[], new_shallow_roots: &roots, drop_shallow_roots: &[] }),
            target_ref: "refs/pill/handoffs/feat/o",
            expected_commit: &c1,
            checkout: false,
            reads_only: true,
        })
        .unwrap_err();
    assert!(refused.contains("full"), "{refused}");
    assert_eq!(sh(&full, &["rev-parse", "--is-shallow-repository"]), "false");
    assert!(!full.join(".git/shallow").exists());
}

#[test]
fn a_base_named_in_the_shallow_file_without_its_objects_is_bridged_whole() {
    let tmp = Dir::new("stray-root");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let a = sandbox(&tmp, "a", &bare);
    sh(&a, &["checkout", "-q", "-b", "feat/d"]);
    commit_file(&a, "d.txt", "d\n", "C1");
    let bundle = tmp.at("d.bundle");
    let info = export(&git, &a, None, &bundle);
    let (needs, _) = bundle_header(&bundle).unwrap();
    let b1 = commit_file(&dev, "other.txt", "b1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();

    // A node that checks: the stray root is not said to be held.
    let r = sandbox(&tmp, "r", &bare);
    let mut stray = std::fs::OpenOptions::new().append(true).open(r.join(".git/shallow")).unwrap();
    std::io::Write::write_all(&mut stray, format!("{b0}\n").as_bytes()).unwrap();
    drop(stray);
    assert!(!sh_ok(&r, &["cat-file", "-e", &format!("{b0}^{{commit}}")]), "B0's objects are not there");
    let checked = git.check_prerequisites(&r, &b0, &needs).unwrap();
    assert!(checked.is_shallow && !checked.has_base);
    assert_eq!(checked.shallow_roots, std::slice::from_ref(&b1), "only the connected root");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.bytes > EMPTY_PACK, "{plan:?}");
    assert!(whole(&r));
    assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/feat/d"]), info.commit);
    assert_eq!(sh(&r, &["diff", "--name-only", &format!("{b0}..{}", info.commit)]), "d.txt");

    // A node from before reports `.git/shallow` raw: the hub still packs
    // the base whole.
    let old = empty_repo(&tmp, "old");
    std::fs::write(old.join(".git/shallow"), format!("{b0}\n")).unwrap();
    let raw = BaseCheck { has_base: false, is_shallow: true, shallow_roots: vec![b0.clone()], ..Default::default() };
    let pack = tmp.at("old.pack");
    let plan = git.build_bridge_for(&cache, std::slice::from_ref(&b0), Some(&b0), &raw, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap();
    assert!(plan.bytes > EMPTY_PACK, "{plan:?}");
    assert_eq!(plan.new_shallow_roots, std::slice::from_ref(&b0));
    let tree = sh(&cache, &["rev-parse", &format!("{b0}^{{tree}}")]);
    assert!(pack_holds(&tmp, &pack, &tree), "B0's tree is packed: B0 was not taken as held");
    let target = format!("refs/pill/handoffs/{}", info.branch);
    let applied = git
        .apply(&ApplyRequest {
            folder: &old,
            branch: &info.branch,
            bundle: &bundle,
            bundle_sha256: &info.bundle_sha256,
            bridge: Some(BridgeFiles { pack: &pack, sha256: &plan.sha256, extra_packs: &[], new_shallow_roots: &plan.new_shallow_roots, drop_shallow_roots: &plan.drop_shallow_roots }),
            target_ref: &target,
            expected_commit: &info.commit,
            checkout: false,
            reads_only: true,
        })
        .unwrap();
    assert!(applied.bridged);
    assert!(whole(&old));
    assert_eq!(shallow_of(&old), vec![b0.clone()]);

    // And judged so for a node from before prerequisites were asked.
    assert_eq!(git.infer_missing_prerequisites(&cache, std::slice::from_ref(&b0), &b0, false, &raw).unwrap(), std::slice::from_ref(&b0));
    // A second prerequisite below the stray base, for R as a node from
    // before reports it (its boundary raw: B1, connected, and the stray B0;
    // its HEAD at B1): its HEAD reaches B-root, but B-root lies below its
    // boundary, so it is missing; B1, a boundary commit, is held.
    let b_root = sh(&cache, &["rev-parse", &format!("{b0}^")]);
    let legacy = BaseCheck { has_base: false, is_shallow: true, shallow_roots: vec![b1.clone(), b0.clone()], head_commit: Some(b1.clone()), ..Default::default() };
    let needs = vec![b0.clone(), b_root.clone(), b1.clone()];
    assert_eq!(git.infer_missing_prerequisites(&cache, &needs, &b0, false, &legacy).unwrap(), vec![b0.clone(), b_root.clone()]);
}

/// Whether `git fsck --full` finds a repository whole.
fn fsck_full(repo: &Path) -> bool {
    sh_ok(repo, &["fsck", "--full", "--no-progress"])
}

/// The files of a repository's object store, by name.
fn packs_of(repo: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(repo.join(".git/objects/pack")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// A handoff published from a depth-1 sandbox that merged a side branch it
/// fetched `--depth=1`: origin's main is at B2, its `side` branch P -> S1
/// on B2; the publisher holds S1 as a shallow root, never P, so the bundle's
/// header names B2 alone and never P. `then` commits on top of the merge
/// before it is published. Returns the export, its bundle, B2, P and S1.
fn hidden_parent_handoff(git: &Git, tmp: &Dir, bare: &Path, dev: &Path, then: impl FnOnce(&Path)) -> (pill_proto::wire::GitExportInfo, PathBuf, String, String, String) {
    let b2 = sh(dev, &["rev-parse", "main"]);
    sh(dev, &["checkout", "-q", "-b", "side", &b2]);
    let p = commit_file(dev, "p.txt", "p\n", "P");
    let s1 = commit_file(dev, "s.txt", "s\n", "S1");
    sh(dev, &["checkout", "-q", "main"]);
    sh(dev, &["push", "-q", "origin", "side"]);
    let publisher = sandbox(tmp, "publisher", bare);
    sh(&publisher, &["fetch", "-q", "--depth=1", "origin", "side:refs/remotes/origin/side"]);
    assert!(shallow_of(&publisher).contains(&s1), "the publisher holds S1 without P");
    sh(&publisher, &["checkout", "-q", "-b", "feat/h", "origin/main"]);
    sh(&publisher, &["merge", "-q", "--no-ff", "--allow-unrelated-histories", "-m", "M", "origin/side"]);
    then(&publisher);
    let bundle = tmp.at("h.bundle");
    let info = export(git, &publisher, None, &bundle);
    assert_eq!(info.base_commit, b2);
    let (needs, _) = bundle_header(&bundle).unwrap();
    assert_eq!(needs, std::slice::from_ref(&b2), "the header never names P");
    (info, bundle, b2, p, s1)
}

/// `itm_01MA6QRP0YKC2HCRQPF0PM3175`: a bundle from a shallow publisher
/// carries a commit whose parent its header never names. A shallow
/// receiver (holding the base, bridged to it alone, or with no commit at
/// all) has that commit cut off as a new shallow root and fetches whole; a
/// full checkout is never made shallow for it; a fetch that fails even so
/// leaves the boundary exactly as it was.
#[test]
fn a_shallow_publishers_hidden_parents_are_cut_off_on_a_shallow_receiver_alone() {
    for fetch in [fetch_within as Fetch, fetch_kept] {
        a_shallow_publishers_hidden_parents_are_cut_off_on_a_shallow_receiver_alone_by(fetch);
    }
}

fn a_shallow_publishers_hidden_parents_are_cut_off_on_a_shallow_receiver_alone_by(fetch_within: Fetch) {
    let tmp = Dir::new("hidden");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let b_root = sh(&dev, &["rev-parse", &format!("{b0}^")]);
    // A branch beside main, from B-root, for a receiver whose boundary is
    // neither under nor over the base.
    sh(&dev, &["checkout", "-q", "-b", "other", &b_root]);
    commit_file(&dev, "o.txt", "o\n", "O1");
    sh(&dev, &["checkout", "-q", "main"]);
    commit_file(&dev, "other.txt", "b2\n", "B2");
    sh(&dev, &["push", "-q", "origin", "main", "other"]);
    let (info, bundle, b2, p, s1) = hidden_parent_handoff(&git, &tmp, &bare, &dev, |_| {});
    let cache = tmp.at("cache.git");
    let landed = |repo: &Path| {
        assert_eq!(sh(repo, &["rev-parse", "refs/pill/handoffs/feat/h"]), info.commit);
        assert!(fsck_full(repo), "{} is whole", repo.display());
        assert_eq!(sh(repo, &["diff", "--name-only", &format!("{b2}..{}", info.commit)]), "p.txt\ns.txt");
        assert!(!sh_ok(repo, &["cat-file", "-e", &format!("{p}^{{commit}}")]), "P never came");
    };

    // Holding the base: nothing to bridge, S1 cut off.
    let r = sandbox(&tmp, "r", &bare);
    let before = packs_of(&r);
    assert_eq!(git.hidden_parent_cuts(&r, &bundle, &info.commit).unwrap(), std::slice::from_ref(&s1));
    assert_eq!(git.clone().within(&r.canonicalize().unwrap()).hidden_parent_cuts(&r, &bundle, &info.commit).unwrap(), std::slice::from_ref(&s1), "kept to its folder");
    assert_eq!(packs_of(&r), before, "looking into the bundle wrote nothing here");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert!(!got.bridged && plan.is_none());
    assert_eq!(shallow_of(&r), sorted(vec![b2.clone(), s1.clone()]));
    assert_eq!(got.shallow, Some(true), "its fetch cut roots: it says a boundary is left");
    landed(&r);
    // Again: the first fetch goes through, nothing more is cut.
    fetch_within(&git, &tmp, &cache, &bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert_eq!(shallow_of(&r), sorted(vec![b2.clone(), s1.clone()]));

    // A depth-1 checkout of `other`: the base bridged down to B-root,
    // where `other` meets main (so its own boundary goes), S1 cut off.
    let beside = tmp.at("beside");
    sh(&tmp.0, &["clone", "-q", "--depth=1", "--branch", "other", &file_url(&bare), beside.to_str().unwrap()]);
    let o1 = sh(&beside, &["rev-parse", "HEAD"]);
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &beside, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && !plan.ancestor);
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice()), (4, &[][..], std::slice::from_ref(&o1)), "B2, B0, B-root and O1: {plan:?}");
    assert_eq!(shallow_of(&beside), std::slice::from_ref(&s1));
    assert_eq!(sh(&beside, &["merge-base", &o1, &b2]), b_root);
    landed(&beside);

    // An empty `git init`: bridged from nothing, S1 cut off.
    let empty = empty_repo(&tmp, "reader");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &bare, &empty, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert!(got.bridged && plan.unwrap().new_shallow_roots == std::slice::from_ref(&b2));
    assert_eq!(shallow_of(&empty), sorted(vec![b2.clone(), s1.clone()]));
    landed(&empty);

    // A full checkout of main alone (no `side`): it lacks P, holds the
    // base, and is never made shallow; its fetch's failure is said.
    let full = tmp.at("full");
    sh(&tmp.0, &["clone", "-q", "--single-branch", &file_url(&bare), full.to_str().unwrap()]);
    assert!(!sh_ok(&full, &["cat-file", "-e", &format!("{p}^{{commit}}")]));
    let why = fetch_within(&git, &tmp, &cache, &bare, &full, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap_err();
    // (All git says, the bundle it was given named and all.)
    assert!(why.contains("could not be fetched") && why.contains("did not send all necessary objects") && !why.contains("a place that is not"), "{why}");
    assert_eq!(sh(&full, &["rev-parse", "--is-shallow-repository"]), "false");
    assert!(!full.join(".git/shallow").exists());
    assert!(!sh_ok(&full, &["rev-parse", "--verify", "--quiet", "refs/pill/handoffs/feat/h"]));

    // A fetch that fails even with S1 cut off (onto a branch of the
    // receiver's own that it may only fast-forward, at a commit of its
    // own): the boundary is put back exactly as it was.
    let own = sandbox(&tmp, "own", &bare);
    let mine = commit_file(&own, "mine.txt", "mine\n", "never pushed");
    sh(&own, &["branch", "review/h", &mine]);
    sh(&own, &["checkout", "-q", "--detach", &b2]);
    let boundary = shallow_of(&own);
    assert_eq!(boundary, std::slice::from_ref(&b2));
    let why = git
        .apply(&ApplyRequest { folder: &own, branch: &info.branch, bundle: &bundle, bundle_sha256: &info.bundle_sha256, bridge: None, target_ref: "refs/heads/review/h", expected_commit: &info.commit, checkout: false, reads_only: false })
        .unwrap_err();
    assert!(why.contains("could not be fetched"), "{why}");
    assert_eq!(shallow_of(&own), boundary, "the boundary is as it was");
    assert_eq!(sh(&own, &["rev-parse", "refs/heads/review/h"]), mine);
    assert!(whole(&own));
}

/// A shallow receiver with a submodule checked out that fetches submodules
/// on demand takes a hidden-parent handoff moving that submodule to a
/// commit its origin never had: no submodule is fetched, so nothing fails
/// once the handoff's ref has moved.
#[test]
fn a_hidden_parent_fetch_never_fetches_a_submodule() {
    for fetch in [fetch_within as Fetch, fetch_kept] {
        a_hidden_parent_fetch_never_fetches_a_submodule_by(fetch);
    }
}

fn a_hidden_parent_fetch_never_fetches_a_submodule_by(fetch_within: Fetch) {
    let tmp = Dir::new("hidden-sub");
    let git = Git::default();
    let (bare, dev, _b0) = origin(&tmp);
    let sub_bare = tmp.at("sub.git");
    init_bare(&sub_bare);
    let sub_dev = tmp.at("sub-dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&sub_bare), sub_dev.to_str().unwrap()]);
    sh(&sub_dev, &["checkout", "-q", "-b", "main"]);
    commit_file(&sub_dev, "s.txt", "s0\n", "S0");
    sh(&sub_dev, &["push", "-q", "origin", "main"]);
    sh(&dev, &["submodule", "--quiet", "add", &file_url(&sub_bare), "sub"]);
    sh(&dev, &["commit", "-q", "-m", "B2"]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    let never = "5".repeat(40);
    let (info, bundle, b2, _p, s1) = hidden_parent_handoff(&git, &tmp, &bare, &dev, |publisher| {
        sh(publisher, &["update-index", "--cacheinfo", &format!("160000,{never},sub")]);
        sh(publisher, &["commit", "-q", "-m", "sub moved"]);
    });
    let r = sandbox(&tmp, "r", &bare);
    sh(&r, &["submodule", "--quiet", "update", "--init"]);
    sh(&r, &["config", "fetch.recurseSubmodules", "on-demand"]);
    sh(&r, &["config", "protocol.file.allow", "always"]);
    let s0 = sh(&r.join("sub"), &["rev-parse", "HEAD"]);
    let (got, plan) = fetch_within(&git, &tmp, &tmp.at("cache.git"), &bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert!(!got.bridged && plan.is_none());
    assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/feat/h"]), info.commit);
    assert_eq!(sh(&r, &["rev-parse", &format!("{}:sub", info.commit)]), never);
    assert_eq!(shallow_of(&r), sorted(vec![b2, s1]));
    assert!(fsck_full(&r));
    assert_eq!(sh(&r.join("sub"), &["rev-parse", "HEAD"]), s0, "the submodule is left as it was");
}

/// A fetch after the cut that lands the handoff's ref at its commit, yet
/// says it failed (a git that fails a later step of it): the error is
/// said, and the new shallow root stays, as the landed commit needs it.
#[cfg(unix)]
#[test]
fn a_retry_that_lands_the_handoff_yet_fails_keeps_its_cut() {
    let tmp = Dir::new("landed");
    let (bare, dev, _b0) = origin(&tmp);
    commit_file(&dev, "other.txt", "b2\n", "B2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let (info, bundle, b2, _p, s1) = hidden_parent_handoff(&Git::default(), &tmp, &bare, &dev, |_| {});
    // A git that runs every command, and says the second fetch failed.
    let real = String::from_utf8(Command::new("sh").args(["-c", "command -v git"]).output().unwrap().stdout).unwrap().trim().to_owned();
    let mark = tmp.at("fetched-once");
    let wrapper = tmp.at("git-fails-late");
    let script = format!(
        "#!/bin/sh\n'{real}' \"$@\"\nrc=$?\ncase \" $* \" in *\" fetch \"*)\n  if [ -e '{mark}' ]; then exit 1; fi\n  : > '{mark}' ;;\nesac\nexit $rc\n",
        mark = mark.display()
    );
    // Written by a child of its own: this process never holds the script
    // open for writing, so running it is never refused as busy.
    let mut child = Command::new("sh").args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh", wrapper.to_str().unwrap()]).stdin(std::process::Stdio::piped()).spawn().unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), script.as_bytes()).unwrap();
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    let git = Git::new(&wrapper);
    let r = sandbox(&tmp, "r", &bare);
    let target = "refs/pill/handoffs/feat/h";
    let why = git
        .apply(&ApplyRequest { folder: &r, branch: &info.branch, bundle: &bundle, bundle_sha256: &info.bundle_sha256, bridge: None, target_ref: target, expected_commit: &info.commit, checkout: false, reads_only: true })
        .unwrap_err();
    assert!(why.contains("could not be fetched"), "{why}");
    assert!(mark.exists(), "the first fetch ran");
    assert_eq!(sh(&r, &["rev-parse", target]), info.commit, "the retry landed it");
    assert_eq!(shallow_of(&r), sorted(vec![b2, s1]), "and the root its commit needs stays");
    assert!(fsck_full(&r));
}

/// A prerequisite beside the base whose way up to the boundary would leave
/// a later one no room, even alone, comes alone itself; one an earlier
/// target's commits hold already is skipped, and claims no room.
#[test]
fn an_earlier_prerequisite_never_starves_a_later_one_and_a_held_one_is_skipped() {
    let tmp = Dir::new("reserve");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let mut b = vec![b0.clone()];
    for n in 1..=4 {
        b.push(commit_file(&dev, "other.txt", &format!("b{n}\n"), &format!("B{n}")));
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let (b1, b2, b4) = (b[1].clone(), b[2].clone(), b[4].clone());
    let s = sandbox(&tmp, "s", &bare);
    let checked = check(&git, &s, &b4);
    assert_eq!(checked.shallow_roots, std::slice::from_ref(&b4));
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();

    // B1's way up to B4 is four commits, all there is room for; B0 then has
    // none, even alone. B1 comes alone instead, and so does B0.
    let pack = tmp.at("two.pack");
    let plan = git.build_bridge_for(&cache, &[b1.clone(), b0.clone()], None, &checked, 4, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap();
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.ancestor), (2, std::slice::from_ref(&b0), false), "{plan:?}");
    assert!(plan.drop_shallow_roots.is_empty());
    let out = Command::new("git").args(["index-pack", "--stdin", "--fix-thin"]).current_dir(&s).stdin(std::fs::File::open(&pack).unwrap()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    std::fs::write(s.join(".git/shallow"), format!("{b0}\n{b4}\n")).unwrap();
    assert!(whole(&s));
    assert!(git.has_connected_commit(&s, &b1) && git.has_connected_commit(&s, &b0));

    // B2 lies on B1's way: skipped, and kept no room, so B1's way fits.
    for most in [4, BRIDGE_COMMITS_MOST] {
        let plan = git.build_bridge_for(&cache, &[b1.clone(), b2.clone()], None, &checked, most, GIT_HANDOFF_BRIDGE_MOST, &tmp.at(&unique_name("held-"))).unwrap();
        assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice(), plan.ancestor), (4, std::slice::from_ref(&b1), std::slice::from_ref(&b4), true), "{plan:?}");
    }
}

/// `itm_01MA8ZDSCHZXQMDXC3QNBK5C1C`'s history: origin's main at B0 (with
/// `shared.txt`), then B1 (its last line changed), B2 and B3; and a pushed
/// branch `wip/c` from B0: C1 (its first line changed), C2 and C3. A merge
/// of the two is clean only through their merge base B0.
struct Diverged {
    bare: PathBuf,
    dev: PathBuf,
    b0: String,
    c: [String; 3],
    b: [String; 3],
}

fn diverged(tmp: &Dir) -> Diverged {
    let (bare, dev, _) = origin(tmp);
    let b0 = commit_file(&dev, "shared.txt", "1\n2\n3\n4\n5\n6\n7\n8\n", "B0'");
    sh(&dev, &["checkout", "-q", "-b", "wip/c"]);
    let c = [commit_file(&dev, "shared.txt", "one\n2\n3\n4\n5\n6\n7\n8\n", "C1"), commit_file(&dev, "c.txt", "c2\n", "C2"), commit_file(&dev, "c.txt", "c3\n", "C3")];
    sh(&dev, &["checkout", "-q", "main"]);
    let b = [commit_file(&dev, "shared.txt", "1\n2\n3\n4\n5\n6\n7\neight\n", "B1"), commit_file(&dev, "b.txt", "b2\n", "B2"), commit_file(&dev, "b.txt", "b3\n", "B3")];
    sh(&dev, &["push", "-q", "origin", "main", "wip/c"]);
    Diverged { bare, dev, b0, c, b }
}

/// The item's delta handoff: a full publisher's `feat/t` on `wip/c` at C3,
/// B2 merged into it (M) and T on top, bundled from C3. Its bundle needs C3
/// and B0 (B1's parent). Returns its export, its bundle and M.
fn delta_handoff(git: &Git, tmp: &Dir, d: &Diverged) -> (pill_proto::wire::GitExportInfo, PathBuf, String) {
    let publisher = full_clone(tmp, &unique_name("pub-"), &d.bare);
    sh(&publisher, &["checkout", "-q", "-b", "feat/t", "origin/wip/c"]);
    sh(&publisher, &["merge", "-q", "--no-ff", "-m", "M", &d.b[1]]);
    let m = sh(&publisher, &["rev-parse", "HEAD"]);
    commit_file(&publisher, "t.txt", "t\n", "T");
    let bundle = tmp.at(&unique_name("t-"));
    let info = git.export(&ExportRequest { folder: &publisher, branch: Some("feat/t"), commit: None, base: Some("origin/wip/c"), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &bundle }).unwrap();
    assert_eq!(info.base_commit, d.c[2]);
    let (needs, _) = bundle_header(&bundle).unwrap();
    assert_eq!(sorted(needs), sorted(vec![d.c[2].clone(), d.b0.clone()]));
    (info, bundle, m)
}

/// `wip/c` itself as a handoff from a full publisher, with `then` committed
/// on top first: based on B0, its bundle carries C1 up.
fn wip_handoff(git: &Git, tmp: &Dir, d: &Diverged, then: impl FnOnce(&Path)) -> (pill_proto::wire::GitExportInfo, PathBuf) {
    let publisher = full_clone(tmp, &unique_name("pub-"), &d.bare);
    sh(&publisher, &["checkout", "-q", "-b", "wip/c", "origin/wip/c"]);
    then(&publisher);
    let bundle = tmp.at(&unique_name("c-"));
    let info = export(git, &publisher, Some("wip/c"), &bundle);
    assert_eq!(info.base_commit, d.b0);
    assert_eq!(bundle_header(&bundle).unwrap().0, std::slice::from_ref(&d.b0));
    (info, bundle)
}

/// What `git show --remerge-diff` says a merge changed past its automatic
/// merge: nothing for a clean merge whose merge base is found.
fn remerge(repo: &Path, merge: &str) -> String {
    sh(repo, &["show", "--remerge-diff", "--stat", "--format=", merge])
}

/// A depth-1 sandbox at B3 as the old bridge left it after the item's
/// delta handoff: main deepened to B0, and C3 held alone as a shallow root
/// (its parent C2 missing).
fn cut_at_c3(tmp: &Dir, name: &str, d: &Diverged) -> PathBuf {
    let r = sandbox(tmp, name, &d.bare);
    sh(&r, &["fetch", "-q", "--deepen=3", "origin"]);
    sh(&r, &["fetch", "-q", "--depth=1", "origin", "wip/c:refs/remotes/origin/wip/c"]);
    assert_eq!(shallow_of(&r), sorted(vec![d.b0.clone(), d.c[2].clone()]));
    assert!(!sh_ok(&r, &["cat-file", "-e", &format!("{}^{{commit}}", d.c[1])]), "C2 is missing");
    r
}

/// `itm_01MA8ZDSCHZXQMDXC3QNBK5C1C`: a shallow sandbox at main's B3 fetches
/// a delta handoff based on C3, on a pushed branch beside main. The hub
/// bridges both C3 and B3 down to B0, where they meet: C3 is never cut off
/// as a shallow root, so `git merge-base` and `--remerge-diff` work.
#[test]
fn a_delta_handoff_based_beside_the_sandboxs_main_is_bridged_down_to_where_they_meet() {
    let tmp = Dir::new("diverged");
    let git = Git::default();
    let d = diverged(&tmp);
    let [c1, c2, c3] = d.c.clone();
    let [_, b2, b3] = d.b.clone();
    let (info, bundle, m) = delta_handoff(&git, &tmp, &d);
    let r = sandbox(&tmp, "r", &d.bare);
    assert_eq!(shallow_of(&r), std::slice::from_ref(&b3));
    let checked = git.check_prerequisites(&r, &c3, &bundle_header(&bundle).unwrap().0).unwrap();
    assert_eq!(sorted(checked.missing_prerequisites), sorted(vec![c3.clone(), d.b0.clone()]));
    let cache = tmp.at("cache.git");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && !plan.ancestor, "{plan:?}");
    assert_eq!(plan.commits, 7, "C1-C3, B1-B3 and B0: {plan:?}");
    assert_eq!((plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice()), (std::slice::from_ref(&d.b0), std::slice::from_ref(&b3)));
    assert_eq!(shallow_of(&r), std::slice::from_ref(&d.b0), "C3 is no shallow root");
    assert!(git.has_connected_commit(&r, &c2) && git.has_connected_commit(&r, &c1));
    assert_eq!(sh(&r, &["merge-base", &c3, &b2]), d.b0);
    assert_eq!(sh(&r, &["merge-base", &c3, &b3]), d.b0);
    assert_eq!(remerge(&r, &m), "", "a clean merge: no spurious deletions");
    assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/feat/t"]), info.commit);
    assert!(fsck_full(&r));
    // Fetched again: nothing is missing, nothing bridged or moved.
    let (again, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert!(!again.bridged && plan.is_none());
    assert_eq!(shallow_of(&r), std::slice::from_ref(&d.b0));
}

/// The way down to where a diverged target meets the boundary counts
/// against the most a bridge carries: the base past it comes alone, as a
/// new shallow root, and the plan says the histories are not joined; so
/// does a prerequisite beside the base, as before. Within it, exactly, both
/// are bridged whole.
#[test]
fn a_diverged_base_or_prerequisite_past_the_most_comes_alone_as_a_shallow_root() {
    let tmp = Dir::new("diverged-most");
    let git = Git::default();
    let d = diverged(&tmp);
    let [_, _, c3] = d.c.clone();
    let [_, _, b3] = d.b.clone();
    let cache = tmp.at("cache.git");

    // The base: seven commits down to B0, past six, and past five (its
    // listing cut short): C3 comes alone, and B0, which the bundle needs
    // too, is still bridged up to B3 (four commits).
    let (info, bundle, m) = delta_handoff(&git, &tmp, &d);
    for (name, most) in [("r-6", 6), ("r-5", 5)] {
        let r = sandbox(&tmp, name, &d.bare);
        let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &info, &bundle, most).unwrap();
        let plan = plan.unwrap();
        assert!(got.bridged && plan.unjoined_beside, "{most}: {plan:?}");
        assert_eq!(plan.commits, 5, "{most}: C3, B1-B3 and B0: {plan:?}");
        assert_eq!((sorted(plan.new_shallow_roots), plan.drop_shallow_roots.as_slice()), (sorted(vec![d.b0.clone(), c3.clone()]), std::slice::from_ref(&b3)), "{most}");
        assert_eq!(shallow_of(&r), sorted(vec![d.b0.clone(), c3.clone()]), "{most}");
        assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/feat/t"]), info.commit);
        assert_eq!(sh(&r, &["diff", "--name-only", &format!("{m}..{}", info.commit)]), "t.txt");
        assert_eq!(sh(&r, &["diff", "--name-only", &format!("{c3}..{}", info.commit)]), "b.txt\nshared.txt\nt.txt");
        assert!(!sh_ok(&r, &["merge-base", &c3, &b3]), "{most}: not joined");
        assert!(fsck_full(&r), "{most}");
    }
    // A bridge that may carry nothing still refuses, the boundary untouched.
    let r = sandbox(&tmp, "r", &d.bare);
    let why = fetch_within(&git, &tmp, &cache, &d.bare, &r, &info, &bundle, 0).unwrap_err();
    assert!(why.contains("past the 0 the hub bridges"), "{why}");
    assert_eq!(shallow_of(&r), std::slice::from_ref(&b3), "nothing moved");
    assert!(!sh_ok(&r, &["rev-parse", "--verify", "--quiet", "refs/pill/handoffs/feat/t"]));
    // Seven, exactly within seven.
    let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &info, &bundle, 7).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.commits == 7 && !plan.unjoined_beside, "{plan:?}");
    assert_eq!(shallow_of(&r), std::slice::from_ref(&d.b0));
    assert!(fsck_full(&r));

    // C3 as a prerequisite beside the base (no primary base among the
    // targets), for a sandbox at B3: past six, it comes alone, as a new
    // shallow root, and the boundary is otherwise left alone.
    let s = sandbox(&tmp, "s", &d.bare);
    let checked = check(&git, &s, &b3);
    assert_eq!(checked.shallow_roots, std::slice::from_ref(&b3));
    git.sync_cache(&cache, &local(&d.bare)).unwrap();
    for most in [6, 5] {
        let plan = git.build_bridge_for(&cache, std::slice::from_ref(&c3), None, &checked, most, GIT_HANDOFF_BRIDGE_MOST, &tmp.at(&unique_name("alone-"))).unwrap();
        assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.ancestor), (1, std::slice::from_ref(&c3), false), "{most}: {plan:?}");
        assert!(plan.drop_shallow_roots.is_empty() && !plan.unjoined_beside, "said of the base alone: {plan:?}");
    }
    // Within the most: bridged down to B0 with B3, which leaves the
    // boundary; installed, the sandbox is whole and C3 meets B3 at B0.
    let pack = tmp.at("way.pack");
    for most in [7, BRIDGE_COMMITS_MOST] {
        let plan = git.build_bridge_for(&cache, std::slice::from_ref(&c3), None, &checked, most, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap();
        assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice(), plan.ancestor), (7, std::slice::from_ref(&d.b0), std::slice::from_ref(&b3), false), "{plan:?}");
    }
    let out = Command::new("git").args(["index-pack", "--stdin", "--fix-thin"]).current_dir(&s).stdin(std::fs::File::open(&pack).unwrap()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    std::fs::write(s.join(".git/shallow"), format!("{}\n", d.b0)).unwrap();
    assert!(fsck_full(&s));
    assert!(git.has_connected_commit(&s, &c3));
    assert_eq!(sh(&s, &["merge-base", &c3, &b3]), d.b0);
}

/// `itm_01MA97Q3P49DN01R8979H4S80M`: a shallow sandbox at main's B3 that
/// also holds a side root S1 (on `side`, branched off C2, fetched
/// `--depth=1`). C3 is beside both: seven commits down to B0 with its
/// HEAD's root, three down to C2 with S1. HEAD's way is taken while it
/// fits the most a bridge carries; past it, the side root's way that fits
/// is taken instead, for the base and a prerequisite beside it alike,
/// rather than bringing C3 alone. Neither fitting, or HEAD's way leaving a
/// later target no room and no side root there, the base comes alone.
#[test]
fn a_side_root_that_fits_is_taken_over_a_heads_way_past_the_most() {
    let tmp = Dir::new("two-roots");
    let git = Git::default();
    let d = diverged(&tmp);
    let [_, c2, c3] = d.c.clone();
    let [_, _, b3] = d.b.clone();
    sh(&d.dev, &["checkout", "-q", "-b", "side", &c2]);
    let s1 = commit_file(&d.dev, "s.txt", "s1\n", "S1");
    // A commit beside every root, sharing no history: a later target that
    // needs a slot of its own.
    sh(&d.dev, &["checkout", "-q", "--orphan", "lone"]);
    sh(&d.dev, &["commit", "-q", "-m", "O"]);
    let lone = sh(&d.dev, &["rev-parse", "HEAD"]);
    sh(&d.dev, &["checkout", "-q", "-f", "main"]);
    sh(&d.dev, &["push", "-q", "origin", "side", "lone"]);
    let receiver = |name: &str| {
        let r = sandbox(&tmp, name, &d.bare);
        sh(&r, &["fetch", "-q", "--depth=1", "origin", "side:refs/remotes/origin/side"]);
        assert_eq!(shallow_of(&r), sorted(vec![b3.clone(), s1.clone()]));
        assert_eq!(sh(&r, &["rev-parse", "HEAD"]), b3);
        r
    };
    // A handoff on `wip/c` at C3: its bundle needs C3 alone.
    let publisher = full_clone(&tmp, "pub", &d.bare);
    sh(&publisher, &["checkout", "-q", "-b", "feat/u", "origin/wip/c"]);
    commit_file(&publisher, "u.txt", "u\n", "U");
    let bundle = tmp.at("u.bundle");
    let info = git.export(&ExportRequest { folder: &publisher, branch: Some("feat/u"), commit: None, base: Some("origin/wip/c"), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &bundle }).unwrap();
    assert_eq!(info.base_commit, c3);
    assert_eq!(bundle_header(&bundle).unwrap().0, std::slice::from_ref(&c3));
    let cache = tmp.at("cache.git");

    // The base, neither way within two: alone, as a new shallow root, the
    // boundary otherwise left as it was.
    let r = receiver("r-none");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &info, &bundle, 2).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.unjoined_beside && !plan.ancestor, "{plan:?}");
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice()), (1, std::slice::from_ref(&c3)), "{plan:?}");
    assert!(plan.drop_shallow_roots.is_empty() && plan.unjoined_head.is_none(), "said once, of all it holds: {plan:?}");
    assert_eq!(shallow_of(&r), sorted(vec![b3.clone(), s1.clone(), c3.clone()]));
    assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/feat/u"]), info.commit);
    assert_eq!(sh(&r, &["diff", "--name-only", &format!("{c3}..{}", info.commit)]), "u.txt");
    assert!(fsck_full(&r));

    // The base, HEAD's way within the most: bridged down to B0 through B3,
    // which leaves the boundary; S1 is left as it was.
    for (name, most) in [("r-7", 7), ("r-most", BRIDGE_COMMITS_MOST)] {
        let r = receiver(name);
        let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &info, &bundle, most).unwrap();
        let plan = plan.unwrap();
        assert!(got.bridged && !plan.ancestor && !plan.unjoined_beside, "{most}: {plan:?}");
        assert_eq!((plan.commits, plan.unjoined_head), (7, None), "{most}: C1-C3, B1-B3 and B0: {plan:?}");
        assert_eq!((plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice()), (std::slice::from_ref(&d.b0), std::slice::from_ref(&b3)), "{most}: {plan:?}");
        assert_eq!(shallow_of(&r), sorted(vec![d.b0.clone(), s1.clone()]), "{most}: S1 untouched");
        assert_eq!(sh(&r, &["merge-base", &c3, &b3]), d.b0);
        assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/feat/u"]), info.commit);
        assert!(fsck_full(&r), "{most}");
    }

    // The base, HEAD's way past the most but S1's within it: bridged down
    // to C2 through S1, which leaves the boundary; B3 is left as it was,
    // and the plan says HEAD is not joined.
    for (name, most) in [("r-5", 5), ("r-3", 3)] {
        let r = receiver(name);
        let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &info, &bundle, most).unwrap();
        let plan = plan.unwrap();
        assert!(got.bridged && !plan.ancestor && !plan.unjoined_beside, "{most}: {plan:?}");
        assert_eq!((plan.commits, plan.unjoined, plan.unjoined_head), (3, None, Some(UnjoinedBridge::Beside)), "{most}: C3, S1 and C2: {plan:?}");
        assert!(!sh_ok(&r, &["merge-base", "HEAD", &c3]) && !sh_ok(&r, &["merge-base", "HEAD", &info.commit]), "{most}");
        assert_eq!((plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice()), (std::slice::from_ref(&c2), std::slice::from_ref(&s1)), "{most}: {plan:?}");
        assert_eq!(shallow_of(&r), sorted(vec![b3.clone(), c2.clone()]), "{most}: B3 untouched");
        assert_eq!(sh(&r, &["merge-base", &c3, &s1]), c2);
        assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/feat/u"]), info.commit);
        assert!(fsck_full(&r), "{most}");
    }

    // C3 as a prerequisite beside the base (no primary base among the
    // targets), HEAD's way past five: bridged through S1, never alone.
    let s = receiver("s");
    let checked = check(&git, &s, &b3);
    assert_eq!(sorted(checked.shallow_roots.clone()), sorted(vec![b3.clone(), s1.clone()]));
    git.sync_cache(&cache, &local(&d.bare)).unwrap();
    let pack = tmp.at("side.pack");
    let plan = git.build_bridge_for(&cache, std::slice::from_ref(&c3), None, &checked, 5, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap();
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice(), plan.ancestor), (3, std::slice::from_ref(&c2), std::slice::from_ref(&s1), false), "{plan:?}");
    let out = Command::new("git").args(["index-pack", "--stdin", "--fix-thin"]).current_dir(&s).stdin(std::fs::File::open(&pack).unwrap()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    std::fs::write(s.join(".git/shallow"), format!("{b3}\n{c2}\n")).unwrap();
    assert!(fsck_full(&s));
    assert!(git.has_connected_commit(&s, &c3));
    assert_eq!(sh(&s, &["merge-base", &c3, &s1]), c2);

    // C3 with a later target beside everything: HEAD's way and the later
    // target's slot (eight) pass seven, S1's (four) do not, so C3 is
    // bridged through S1 and the later target comes alone after it.
    let t = receiver("t");
    let checked = check(&git, &t, &b3);
    let plan = git.build_bridge_for(&cache, &[c3.clone(), lone.clone()], None, &checked, 7, GIT_HANDOFF_BRIDGE_MOST, &tmp.at(&unique_name("two-"))).unwrap();
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice(), plan.ancestor), (4, std::slice::from_ref(&c2), std::slice::from_ref(&s1), false), "{plan:?}");

    // The same with C3 the primary base: HEAD's way alone (seven) fits
    // seven, but leaves the later target no room (eight, refused); the
    // later slot ranks the ways, so C3 goes through S1 and the later target
    // comes alone after it (four), never refused.
    let pack = tmp.at("primary-two.pack");
    let plan = git.build_bridge_for(&cache, &[c3.clone(), lone.clone()], Some(&c3), &checked, 7, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap();
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice(), plan.ancestor), (4, std::slice::from_ref(&c2), std::slice::from_ref(&s1), false), "{plan:?}");
    let u = receiver("u");
    let out = Command::new("git").args(["index-pack", "--stdin", "--fix-thin"]).current_dir(&u).stdin(std::fs::File::open(&pack).unwrap()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    std::fs::write(u.join(".git/shallow"), format!("{b3}\n{c2}\n")).unwrap();
    assert!(fsck_full(&u));
    assert!(git.has_connected_commit(&u, &c3) && git.has_connected_commit(&u, &lone));
    assert_eq!(sh(&u, &["merge-base", &c3, &s1]), c2);
    assert!(!sh_ok(&u, &["merge-base", "HEAD", &c3]));
    assert_eq!((plan.unjoined, plan.unjoined_head), (None, Some(UnjoinedBridge::Beside)), "{plan:?}");

    // The same with no side root to go through: HEAD's way (seven) fits
    // seven only by leaving the later target no room, so C3 comes alone and
    // the later target after it. With room for both, HEAD's way is taken.
    let v = sandbox(&tmp, "v", &d.bare);
    let checked = check(&git, &v, &b3);
    assert_eq!(checked.shallow_roots, std::slice::from_ref(&b3));
    let pack = tmp.at("slot.pack");
    let plan = git.build_bridge_for(&cache, &[c3.clone(), lone.clone()], Some(&c3), &checked, 8, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap();
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice(), plan.unjoined_beside), (8, std::slice::from_ref(&d.b0), std::slice::from_ref(&b3), false), "{plan:?}");
    let plan = git.build_bridge_for(&cache, &[c3.clone(), lone.clone()], Some(&c3), &checked, 7, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap();
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.unjoined_beside), (2, std::slice::from_ref(&c3), true), "{plan:?}");
    assert!(plan.drop_shallow_roots.is_empty(), "{plan:?}");
    let out = Command::new("git").args(["index-pack", "--stdin", "--fix-thin"]).current_dir(&v).stdin(std::fs::File::open(&pack).unwrap()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    std::fs::write(v.join(".git/shallow"), format!("{b3}\n{c3}\n")).unwrap();
    assert!(fsck_full(&v));
    assert!(git.has_connected_commit(&v, &c3) && git.has_connected_commit(&v, &lone));

    // C3 with a later target inside both ways (C2): it keeps no slot, so
    // HEAD's way (seven) fits seven and is taken over S1's, and C2 rides
    // along in it, never alone.
    for primary in [None, Some(c3.as_str())] {
        let plan = git.build_bridge_for(&cache, &[c3.clone(), c2.clone()], primary, &checked, 7, GIT_HANDOFF_BRIDGE_MOST, &tmp.at(&unique_name("inside-"))).unwrap();
        assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice(), plan.ancestor), (7, std::slice::from_ref(&d.b0), std::slice::from_ref(&b3), false), "{primary:?}: {plan:?}");
    }
}

/// `itm_01MAM3BXNEX08K1D5B1EQR2WPN`: a sandbox started one deep on `dev`
/// fetches handoffs made on `main`, further from `dev` than one bridge
/// carries (here six commits, their way being seven). The first brings its
/// base alone, as a side root the histories are not joined at; every later
/// one on `main`, or on a branch off it, is bridged through that root.
#[test]
fn a_sandbox_on_dev_fetches_handoffs_on_a_far_main_and_the_next_go_through_its_side_root() {
    let tmp = Dir::new("dev-main");
    let git = Git::default();
    let d = diverged(&tmp);
    let [_, b2, b3] = d.b.clone();
    let dev_tip = d.c[2].clone();
    sh(&d.dev, &["push", "-q", "origin", "wip/c:refs/heads/dev"]);
    let r = tmp.at("r");
    sh(&tmp.0, &["clone", "-q", "--depth=1", "--branch", "dev", &file_url(&d.bare), r.to_str().unwrap()]);
    assert_eq!(shallow_of(&r), std::slice::from_ref(&dev_tip));
    let cache = tmp.at("cache.git");
    // A handoff of one commit on origin's `on`, its base that branch's tip.
    let handoff = |branch: &str, on: &str| {
        let publisher = full_clone(&tmp, &unique_name("pub-"), &d.bare);
        sh(&publisher, &["checkout", "-q", "-b", branch, on]);
        commit_file(&publisher, &format!("{branch}.txt"), "f\n", branch);
        let bundle = tmp.at(&unique_name("f-"));
        let info = git.export(&ExportRequest { folder: &publisher, branch: Some(branch), commit: None, base: Some(on), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &bundle }).unwrap();
        (info, bundle)
    };
    let reads = |info: &pill_proto::wire::GitExportInfo| {
        assert_eq!(sh(&r, &["rev-parse", &format!("refs/pill/handoffs/{}", info.branch)]), info.commit);
        assert_eq!(sh(&r, &["diff", "--name-only", &format!("{}..{}", info.base_commit, info.commit)]), format!("{}.txt", info.branch));
        assert_eq!(sh(&r, &["rev-parse", "HEAD"]), dev_tip);
        assert!(fsck_full(&r), "{}", info.branch);
    };

    let (one, bundle) = handoff("one", "origin/main");
    assert_eq!(one.base_commit, b3);
    let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &one, &bundle, 6).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.unjoined_beside && plan.commits == 1, "{plan:?}");
    assert_eq!(shallow_of(&r), sorted(vec![dev_tip.clone(), b3.clone()]));
    reads(&one);

    // main moves on: the next is bridged up from the side root.
    sh(&d.dev, &["checkout", "-q", "main"]);
    commit_file(&d.dev, "b.txt", "b4\n", "B4");
    let b5 = commit_file(&d.dev, "b.txt", "b5\n", "B5");
    sh(&d.dev, &["push", "-q", "origin", "main"]);
    let (two, bundle) = handoff("two", "origin/main");
    assert_eq!(two.base_commit, b5);
    let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &two, &bundle, 6).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && !plan.unjoined_beside && plan.new_shallow_roots.is_empty(), "{plan:?}");
    assert_eq!(plan.commits, 2, "B4 and B5: {plan:?}");
    assert_eq!(sh(&r, &["merge-base", &one.commit, &two.commit]), b3);
    reads(&two);

    // One based on a branch off B2, beside both roots: joined to main's
    // through the side root (three commits), never past the most to dev's.
    sh(&d.dev, &["checkout", "-q", "-b", "rel", &b2]);
    let r1 = commit_file(&d.dev, "rel.txt", "r1\n", "R1");
    sh(&d.dev, &["push", "-q", "origin", "rel"]);
    let (three, bundle) = handoff("three", "origin/rel");
    assert_eq!(three.base_commit, r1);
    let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &three, &bundle, 6).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && !plan.unjoined_beside, "{plan:?}");
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice()), (3, std::slice::from_ref(&b2), std::slice::from_ref(&b3)), "{plan:?}");
    assert_eq!(plan.unjoined_head, Some(UnjoinedBridge::Beside), "{plan:?}");
    assert!(!sh_ok(&r, &["merge-base", "HEAD", &three.commit]));
    assert_eq!(shallow_of(&r), sorted(vec![dev_tip.clone(), b2.clone()]));
    assert_eq!(sh(&r, &["merge-base", &two.commit, &three.commit]), b2);
    reads(&three);
}

/// A feature forked at B2 that merged main's B3 in, for a sandbox on `dev`
/// (here six commits a bridge, B3's way being seven): its bundle needs its
/// base B3 and B3's own parent B2, and both come alone. B2 is then the
/// shallow root, not B3, and the plan still says nothing is joined.
#[test]
fn a_base_and_its_parent_both_come_alone_and_are_said_unjoined() {
    let tmp = Dir::new("both-alone");
    let git = Git::default();
    let d = diverged(&tmp);
    let [_, b2, b3] = d.b.clone();
    let dev_tip = d.c[2].clone();
    let publisher = full_clone(&tmp, "pub", &d.bare);
    let (info, bundle, needs) = merge_handoff(&git, &tmp, &publisher, "feat/m", &b2);
    assert_eq!((info.base_commit.as_str(), sorted(needs)), (b3.as_str(), sorted(vec![b3.clone(), b2.clone()])));
    let cache = tmp.at("cache.git");
    let on_dev = |name: &str| {
        let r = tmp.at(name);
        sh(&tmp.0, &["clone", "-q", "--depth=1", "--branch", "wip/c", &file_url(&d.bare), r.to_str().unwrap()]);
        r
    };

    let r = on_dev("r-6");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &info, &bundle, 6).unwrap();
    let plan = plan.unwrap();
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice()), (2, std::slice::from_ref(&b2)), "{plan:?}");
    assert!(got.bridged && plan.unjoined_beside && plan.drop_shallow_roots.is_empty(), "{plan:?}");
    assert_eq!(shallow_of(&r), sorted(vec![dev_tip.clone(), b2.clone()]));
    assert!(!sh_ok(&r, &["merge-base", "HEAD", &b3]) && !sh_ok(&r, &["merge-base", "HEAD", &info.commit]));
    assert_eq!(sh(&r, &["diff", "--name-only", &format!("{b3}..{}", info.commit)]), "feat-m.txt");
    assert!(fsck_full(&r));

    // Seven, exactly within seven: joined, and said so.
    let r = on_dev("r-7");
    let (_, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &info, &bundle, 7).unwrap();
    let plan = plan.unwrap();
    assert!(plan.commits == 7 && !plan.unjoined_beside, "{plan:?}");
    assert_eq!(sh(&r, &["merge-base", "HEAD", &info.commit]), d.b0);
}

/// A side root a far base left never keeps out the sandbox's own branch: on
/// `dev` with main's B3 fetched alone, a feature of `dev` based on the fork
/// point B0 is bridged up to `dev`'s own root (four commits; seven to both,
/// past six), and B3 stays a root. Both fitting, both are deepened.
#[test]
fn a_drifted_base_under_two_roots_takes_the_one_that_fits_when_both_do_not() {
    let tmp = Dir::new("drifted-two");
    let git = Git::default();
    let d = diverged(&tmp);
    let [b1, b2, b3] = d.b.clone();
    let [c1, _, c3] = d.c.clone();
    sh(&d.dev, &["checkout", "-q", "--orphan", "lone"]);
    sh(&d.dev, &["commit", "-q", "-m", "O"]);
    let lone = sh(&d.dev, &["rev-parse", "HEAD"]);
    sh(&d.dev, &["push", "-q", "origin", "lone"]);
    let cache = tmp.at("cache.git");
    let publisher = full_clone(&tmp, "pub", &d.bare);
    sh(&publisher, &["checkout", "-q", "-b", "feat/main", "origin/main"]);
    commit_file(&publisher, "m.txt", "m\n", "M1");
    let main_bundle = tmp.at("m.bundle");
    let on_main = export(&git, &publisher, Some("feat/main"), &main_bundle);
    assert_eq!(on_main.base_commit, b3);
    let (on_dev, dev_bundle) = wip_handoff(&git, &tmp, &d, |p| {
        commit_file(p, "d.txt", "d\n", "D");
    });

    for (name, most, commits, dropped, left) in [("r-6", 6, 4, vec![c3.clone()], vec![d.b0.clone(), b3.clone()]), ("r-7", 7, 7, vec![b3.clone(), c3.clone()], vec![d.b0.clone()])] {
        let r = tmp.at(name);
        sh(&tmp.0, &["clone", "-q", "--depth=1", "--branch", "wip/c", &file_url(&d.bare), r.to_str().unwrap()]);
        // First main's handoff, past six: B3 is left a side root.
        let (_, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &on_main, &main_bundle, 6).unwrap();
        assert!(plan.unwrap().unjoined_beside);
        assert_eq!(shallow_of(&r), sorted(vec![b3.clone(), c3.clone()]));

        let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &on_dev, &dev_bundle, most).unwrap();
        let plan = plan.unwrap();
        assert!(got.bridged && plan.ancestor && !plan.unjoined_beside && plan.unjoined_head.is_none(), "{most}: {plan:?}");
        assert_eq!((plan.commits, plan.new_shallow_roots.as_slice()), (commits, std::slice::from_ref(&d.b0)), "{most}: {plan:?}");
        assert_eq!(sorted(plan.drop_shallow_roots), sorted(dropped), "{most}");
        assert_eq!(shallow_of(&r), sorted(left), "{most}");
        assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/wip/c"]), on_dev.commit);
        assert_eq!(sh(&r, &["merge-base", "HEAD", &on_dev.commit]), c3);
        assert_eq!(sh(&r, &["merge-base", "HEAD", &d.b0]), d.b0);
        assert_eq!(sh_ok(&r, &["merge-base", "HEAD", &b3]), most == 7, "{most}: main's side joined only when both fit");
        assert!(fsck_full(&r), "{most}");
    }

    // The plans alone, for a receiver of the roots and HEAD named, and one
    // that names origin's commits it knows too.
    let plan_knowing = |known: &[&String], roots: &[&String], head: &String, targets: &[String], primary: Option<&str>, most: usize| {
        let named = |commits: &[&String]| commits.iter().map(|c| (*c).clone()).collect::<Vec<_>>();
        let receiver = BaseCheck { is_shallow: true, head_commit: Some(head.clone()), shallow_roots: named(roots), known_commits: named(known), ..BaseCheck::default() };
        git.build_bridge_for(&cache, targets, primary, &receiver, most, GIT_HANDOFF_BRIDGE_MOST, &tmp.at(&unique_name("plan-")))
    };
    let plan = |roots: [&String; 2], head: &String, targets: &[String], primary: Option<&str>, most: usize| plan_knowing(&[], &roots, head, targets, primary, most);
    let base = std::slice::from_ref(&d.b0);
    let primary = Some(d.b0.as_str());
    // HEAD's root is taken wherever it is listed.
    for roots in [[&b3, &c3], [&c3, &b3]] {
        for head in [&b3, &c3] {
            let got = plan(roots, head, base, primary, 6).unwrap();
            assert_eq!((got.commits, got.drop_shallow_roots.as_slice(), got.unjoined_head), (4, std::slice::from_ref(head), None), "{got:?}");
        }
    }
    // HEAD's own past the most, a nearer root (C1) within it.
    let got = plan([&c3, &c1], &c3, base, primary, 3).unwrap();
    assert_eq!((got.commits, got.new_shallow_roots.as_slice(), got.drop_shallow_roots.as_slice()), (2, base, std::slice::from_ref(&c1)), "{got:?}");
    // C1 lies under HEAD on origin, but HEAD is cut off at C3 here.
    assert_eq!((got.unjoined, got.unjoined_head), (None, Some(UnjoinedBridge::Drifted)), "{got:?}");
    assert!(!got.head_unknown, "{got:?}");
    // The same of a base beside both, HEAD's way (seven) past the most.
    // Within it HEAD's is taken, though C1's is the shorter.
    let beside = std::slice::from_ref(&b3);
    let got = plan([&c3, &c1], &c3, beside, Some(&b3), 6).unwrap();
    assert_eq!((got.commits, got.drop_shallow_roots.as_slice(), got.unjoined_head, got.head_unknown), (5, std::slice::from_ref(&c1), Some(UnjoinedBridge::Beside), false), "{got:?}");
    for most in [7, BRIDGE_COMMITS_MOST] {
        for roots in [[&c3, &c1], [&c1, &c3]] {
            let got = plan(roots, &c3, beside, Some(&b3), most).unwrap();
            assert_eq!((got.commits, got.new_shallow_roots.as_slice(), got.unjoined, got.unjoined_head), (7, base, None, None), "{most}: {got:?}");
            assert_eq!(sorted(got.drop_shallow_roots), sorted(vec![c1.clone(), c3.clone()]), "{most}");
        }
    }
    // So under three roots no one bridge takes them all of: C3's way (four)
    // before C1's (two), cut off from HEAD here.
    for roots in [[&c3, &c1, &b3], [&b3, &c1, &c3]] {
        let got = plan_knowing(&[], &roots, &c3, base, primary, 6).unwrap();
        assert_eq!((got.commits, got.unjoined, got.unjoined_head), (4, None, None), "{got:?}");
        assert_eq!(sorted(got.drop_shallow_roots), sorted(vec![c1.clone(), c3.clone()]), "{roots:?}");
    }

    // A HEAD the cache never had, a local commit: a base joined to C1 and not
    // to C3, where origin's commits there are, may be off it, and the plan
    // says so and that it is a doubt.
    let local = "1".repeat(40);
    for known in [&[&c3][..], &[&c3, &c1]] {
        let got = plan_knowing(known, &[&c3, &c1], &local, base, primary, 3).unwrap();
        assert_eq!((got.commits, got.unjoined, got.unjoined_head, got.head_unknown), (2, None, Some(UnjoinedBridge::Drifted), true), "{known:?}: {got:?}");
        let got = plan_knowing(known, &[&c3, &c1], &local, beside, Some(&b3), 6).unwrap();
        assert_eq!((got.commits, got.unjoined, got.unjoined_head, got.head_unknown), (5, None, Some(UnjoinedBridge::Beside), true), "{known:?}: {got:?}");
    }
    // Ahead of one root and under a known one.
    let between = |known: &String| plan_knowing(&[known], &[&b1, &b3], &local, std::slice::from_ref(&b2), Some(&b2), 1).unwrap();
    let got = between(&b3);
    assert_eq!((got.commits, got.unjoined, got.unjoined_head, got.head_unknown), (1, None, Some(UnjoinedBridge::Drifted), true), "{got:?}");
    // Said of none joined to all that origin's commits there are on, of a
    // prerequisite alone, nor of a root that shares no history with the base.
    let joined = [
        between(&b1),
        plan_knowing(&[&c1], &[&c3, &c1], &local, base, primary, 3).unwrap(),
        plan_knowing(&[&c3, &c1], &[&c3, &c1], &local, base, primary, 4).unwrap(),
        plan_knowing(&[&c3], &[&c3, &c1], &local, base, None, 3).unwrap(),
        plan_knowing(&[&lone, &c1], &[&lone, &c1], &local, base, primary, 3).unwrap(),
    ];
    for got in joined {
        assert_eq!((got.unjoined, got.unjoined_head, got.head_unknown), (None, None, false), "{got:?}");
    }
    // Nor with none of origin's commits named, of a HEAD that shares no
    // history with the base on origin, and of a base that is only a
    // prerequisite.
    for (roots, head, primary) in [([&c3, &c1], &local, primary), ([&lone, &c1], &lone, primary), ([&c3, &c1], &c3, None)] {
        let got = plan(roots, head, base, primary, 3).unwrap();
        assert_eq!((got.commits, got.unjoined, got.unjoined_head), (2, None, None), "{got:?}");
    }
    // Both fit seven, but leave a later target no room: one root does.
    let got = plan([&b3, &c3], &c3, &[d.b0.clone(), lone.clone()], primary, 7).unwrap();
    assert_eq!((got.commits, got.drop_shallow_roots.as_slice()), (5, std::slice::from_ref(&c3)), "{got:?}");
    // None fits: the base alone, said unjoined, and a prerequisite alone.
    let got = plan([&b3, &c3], &c3, base, primary, 3).unwrap();
    assert_eq!((got.commits, got.new_shallow_roots.as_slice(), got.ancestor), (1, base, false), "{got:?}");
    assert_eq!((got.unjoined, got.unjoined_beside), (Some(UnjoinedBridge::Drifted), false), "{got:?}");
    let got = plan([&b3, &c3], &c3, base, None, 3).unwrap();
    assert_eq!((got.commits, got.new_shallow_roots.as_slice(), got.ancestor), (1, base, false), "{got:?}");
    assert!(got.drop_shallow_roots.is_empty() && !got.unjoined_beside, "{got:?}");
}

/// origin's main in one line, `n` commits from its root up, a branch
/// `at-<i>` at each: origin and the commits, the root first.
fn line(tmp: &Dir, n: usize) -> (PathBuf, Vec<String>) {
    let (bare, dev, b0) = origin(tmp);
    let mut c = vec![sh(&dev, &["rev-parse", "main~1"]), b0];
    while c.len() < n {
        let i = c.len();
        c.push(commit_file(&dev, "line.txt", &format!("{i}\n"), &format!("C{i}")));
    }
    let refs: Vec<String> = c.iter().enumerate().map(|(i, sha)| format!("{sha}:refs/heads/at-{i}")).collect();
    sh(&dev, &[&["push", "-q", "origin", "main"], refs.iter().map(String::as_str).collect::<Vec<_>>().as_slice()].concat());
    (bare, c)
}

/// A sandbox's checkout of [`line`], one deep at its commit `i`.
fn at_line(tmp: &Dir, name: &str, bare: &Path, i: usize) -> PathBuf {
    let at = tmp.at(name);
    sh(&tmp.0, &["clone", "-q", "--depth=1", "--branch", &format!("at-{i}"), &file_url(bare), at.to_str().unwrap()]);
    at
}

/// `commit` of origin's fetched into `repo` as `git_fetch` does, its first
/// parent the base, bridging at most `most` commits: the bridge, if any.
fn fetch_commit(git: &Git, tmp: &Dir, cache: &Path, bare: &Path, repo: &Path, commit: &str, most: usize) -> Option<BridgePlan> {
    git.sync_cache(cache, &local(bare)).unwrap();
    let out = tmp.at(&unique_name("fetch-"));
    let carried = unique_name("pill-fetch/");
    let base = git.bundle_commit(cache, commit, &carried, GIT_HANDOFF_BRIDGE_SINGLE_MOST, &out).unwrap();
    let (needs, _) = bundle_header(&out).unwrap();
    let checked = git.check_prerequisites(repo, &base, &needs).unwrap();
    let pack = tmp.at(&unique_name("bridge-"));
    let plan = (!checked.missing_prerequisites.is_empty()).then(|| git.build_bridge_for(cache, &checked.missing_prerequisites, Some(&base), &checked, most, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap());
    let bridge = plan.as_ref().map(|p| BridgeFiles { pack: &pack, sha256: &p.sha256, extra_packs: &[], new_shallow_roots: &p.new_shallow_roots, drop_shallow_roots: &p.drop_shallow_roots });
    let target = format!("refs/pill/handoffs/commits/{}", &commit[..12]);
    git.apply(&ApplyRequest { folder: repo, branch: &carried, bundle: &out, bundle_sha256: &sha256_file(&out).unwrap(), bridge, target_ref: &target, expected_commit: commit, checkout: false, reads_only: true }).unwrap();
    assert_eq!(sh(repo, &["rev-parse", &target]), commit);
    assert!(fsck_full(repo));
    plan
}

/// A commit pinned far under a sandbox's checkout (`git_fetch` of one 1,610
/// back, past the 1,000 a bridge carries) lands cut off, said drifted past;
/// one near it is then bridged from it, and unshallowing joins it all.
/// Exactly within the most, it is joined as ever.
#[test]
fn a_base_far_under_the_boundary_comes_alone_and_the_next_near_it_go_through_it() {
    let tmp = Dir::new("far-under");
    let git = Git::default();
    let (bare, c) = line(&tmp, 10);
    let cache = tmp.at("cache.git");

    // C7 to C9: three, exactly within three.
    let r = at_line(&tmp, "near", &bare, 9);
    let plan = fetch_commit(&git, &tmp, &cache, &bare, &r, &c[8], 3).unwrap();
    assert_eq!((plan.commits, plan.unjoined, plan.ancestor), (3, None, true), "{plan:?}");
    assert_eq!((plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice()), (&c[7..8], &c[9..10]), "{plan:?}");

    // C6 to C9: four, one past it.
    let r = at_line(&tmp, "past", &bare, 9);
    let plan = fetch_commit(&git, &tmp, &cache, &bare, &r, &c[7], 3).unwrap();
    assert_eq!((plan.commits, plan.unjoined), (1, Some(UnjoinedBridge::Drifted)), "{plan:?}");

    let r = at_line(&tmp, "r", &bare, 9);
    let plan = fetch_commit(&git, &tmp, &cache, &bare, &r, &c[2], 3).unwrap();
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.is_empty()), (1, &c[1..2], true), "{plan:?}");
    assert_eq!((plan.unjoined, plan.unjoined_beside, plan.ancestor), (Some(UnjoinedBridge::Drifted), false, false), "{plan:?}");
    assert_eq!(shallow_of(&r), sorted(vec![c[1].clone(), c[9].clone()]));
    assert_eq!(sh(&r, &["show", "--format=%s", "--name-only", &c[2]]), "C2\n\nline.txt");
    assert_eq!(sh(&r, &["diff", "--name-only", &format!("{}..HEAD", c[2])]), "line.txt");
    assert!(!sh_ok(&r, &["merge-base", "HEAD", &c[2]]));

    // C3 and C4, over C2: never the six down from HEAD's own boundary.
    let plan = fetch_commit(&git, &tmp, &cache, &bare, &r, &c[5], 3).unwrap();
    assert_eq!((plan.commits, plan.unjoined, plan.ancestor), (2, None, false), "{plan:?}");
    assert!(plan.new_shallow_roots.is_empty() && plan.drop_shallow_roots.is_empty(), "{plan:?}");
    assert_eq!(sh(&r, &["merge-base", &c[2], &c[5]]), c[2]);

    let (_, plan) = unshallow_within(&git, &tmp, &cache, &bare, &r, &c[9], "main", UNSHALLOW_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST).unwrap();
    assert_eq!(sorted(plan.unwrap().drop_shallow_roots), sorted(vec![c[1].clone(), c[9].clone()]));
    assert!(!is_shallow(&r) && fsck_full(&r));
    assert_eq!((sh(&r, &["merge-base", "HEAD", &c[5]]), count(&r, "HEAD")), (c[5].clone(), 10));
}

/// A sandbox from an old snapshot, far behind what it fetches: it lands cut
/// off, said ahead; the next commits are bridged from it, and unshallowing
/// joins them to the checkout. Exactly within the most, it is joined.
#[test]
fn a_base_far_over_the_boundary_comes_alone_and_the_next_go_on_from_it() {
    let tmp = Dir::new("far-over");
    let git = Git::default();
    let (bare, c) = line(&tmp, 11);
    let cache = tmp.at("cache.git");

    // C2 to C4: three, exactly within three; then C2 to C5, one past it.
    let r = at_line(&tmp, "near", &bare, 1);
    let plan = fetch_commit(&git, &tmp, &cache, &bare, &r, &c[5], 3).unwrap();
    assert_eq!((plan.commits, plan.unjoined, plan.new_shallow_roots.len()), (3, None, 0), "{plan:?}");
    assert_eq!(sh(&r, &["merge-base", "HEAD", &c[5]]), c[1]);
    let r = at_line(&tmp, "past", &bare, 1);
    let plan = fetch_commit(&git, &tmp, &cache, &bare, &r, &c[6], 3).unwrap();
    assert_eq!((plan.commits, plan.unjoined), (1, Some(UnjoinedBridge::Behind)), "{plan:?}");

    let r = at_line(&tmp, "r", &bare, 1);
    let plan = fetch_commit(&git, &tmp, &cache, &bare, &r, &c[8], 3).unwrap();
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.is_empty()), (1, &c[7..8], true), "{plan:?}");
    assert_eq!((plan.unjoined, plan.unjoined_beside, plan.ancestor), (Some(UnjoinedBridge::Behind), false, false), "{plan:?}");
    assert_eq!(shallow_of(&r), sorted(vec![c[1].clone(), c[7].clone()]));
    assert!(!sh_ok(&r, &["merge-base", "HEAD", &c[8]]));

    // C9 alone, on C8.
    let plan = fetch_commit(&git, &tmp, &cache, &bare, &r, &c[10], 3).unwrap();
    assert_eq!((plan.commits, plan.unjoined, plan.new_shallow_roots.len()), (1, None, 0), "{plan:?}");
    assert_eq!(sh(&r, &["merge-base", &c[8], &c[10]]), c[8]);

    unshallow_within(&git, &tmp, &cache, &bare, &r, &c[10], "main", UNSHALLOW_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST).unwrap();
    assert!(!is_shallow(&r) && fsck_full(&r));
    assert_eq!((sh(&r, &["merge-base", "HEAD", &c[10]]), count(&r, &c[10])), (c[1].clone(), 11));
}

/// origin's very first commit, far under the boundary: nothing is under it
/// to cut off, so it is no shallow root, and it is still said unjoined.
#[test]
fn a_first_commit_far_under_the_boundary_is_no_root_and_still_said_unjoined() {
    let tmp = Dir::new("far-first");
    let git = Git::default();
    let (bare, c) = line(&tmp, 10);
    let r = at_line(&tmp, "r", &bare, 9);
    let plan = fetch_commit(&git, &tmp, &tmp.at("cache.git"), &bare, &r, &c[1], 3).unwrap();
    assert_eq!((plan.commits, plan.new_shallow_roots.len(), plan.unjoined), (1, 0, Some(UnjoinedBridge::Drifted)), "{plan:?}");
    assert_eq!(shallow_of(&r), &c[9..10]);
    assert_eq!(count(&r, &c[1]), 2);
    assert!(!sh_ok(&r, &["merge-base", "HEAD", &c[1]]));
}

/// A base between two boundary commits of one line (a far fetch left one of
/// them) is joined to the side that fits; of two that fit, to the one HEAD
/// is on, then the nearer. Joined to the side HEAD is not on, HEAD's being
/// too far, it is said so. Neither fitting, it comes alone, said as it lies
/// from HEAD's.
#[test]
fn a_base_between_two_boundary_commits_is_joined_to_the_side_that_fits() {
    let tmp = Dir::new("between");
    let git = Git::default();
    let (bare, c) = line(&tmp, 10);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let plan = |roots: &[usize], head: Option<usize>, targets: &[usize], most: usize| {
        let receiver = BaseCheck { is_shallow: true, head_commit: head.map(|i| c[i].clone()), shallow_roots: roots.iter().map(|i| c[*i].clone()).collect(), ..BaseCheck::default() };
        let targets: Vec<String> = targets.iter().map(|i| c[*i].clone()).collect();
        git.build_bridge_for(&cache, &targets, Some(&targets[0]), &receiver, most, GIT_HANDOFF_BRIDGE_MOST, &tmp.at(&unique_name("plan-")))
    };
    let up = |most: usize, head: Option<usize>, t: usize, commits: usize, off_head: Option<UnjoinedBridge>| {
        for roots in [[1, 9], [9, 1]] {
            let got = plan(&roots, head, &[t], most).unwrap();
            assert_eq!((got.commits, got.ancestor, got.unjoined), (commits, false, None), "{got:?}");
            assert_eq!(got.unjoined_head, off_head, "{got:?}");
            assert!(got.new_shallow_roots.is_empty() && got.drop_shallow_roots.is_empty(), "{got:?}");
        }
    };
    let down = |most: usize, head: Option<usize>, t: usize, commits: usize, off_head: Option<UnjoinedBridge>| {
        for roots in [[1, 9], [9, 1]] {
            let got = plan(&roots, head, &[t], most).unwrap();
            assert_eq!((got.commits, got.ancestor, got.unjoined), (commits, true, None), "{got:?}");
            assert_eq!(got.unjoined_head, off_head, "{got:?}");
            assert_eq!((got.new_shallow_roots.as_slice(), got.drop_shallow_roots.as_slice()), (&c[t..=t], &c[9..10]), "{got:?}");
        }
    };
    // Only one side fits: up from C1, or down from C9, wherever HEAD is.
    for head in [None, Some(1), Some(9)] {
        up(3, head, 3, 2, (head == Some(9)).then_some(UnjoinedBridge::Drifted));
        down(3, head, 7, 3, (head == Some(1)).then_some(UnjoinedBridge::Drifted));
    }
    // Both fit: HEAD's, however far; the nearer when HEAD is not known.
    down(10, Some(9), 3, 7, None);
    up(10, Some(1), 7, 6, None);
    up(10, None, 3, 2, None);
    down(10, None, 7, 3, None);
    // Neither (four up, five down).
    for (head, lies) in [(1, UnjoinedBridge::Behind), (9, UnjoinedBridge::Drifted)] {
        let got = plan(&[1, 9], Some(head), &[5], 3).unwrap();
        assert_eq!((got.commits, got.new_shallow_roots.as_slice(), got.unjoined), (1, &c[5..6], Some(lies)), "{got:?}");
        assert_eq!(got.unjoined_head, None, "said once: {got:?}");
    }
    // A base that fits but leaves a prerequisite no room, even alone, comes
    // alone too; with room for both, it is joined.
    let got = plan(&[9], Some(9), &[7, 0], 3).unwrap();
    assert_eq!((got.commits, got.new_shallow_roots.as_slice(), got.unjoined), (2, &c[7..8], Some(UnjoinedBridge::Drifted)), "{got:?}");
    let got = plan(&[9], Some(9), &[7, 0], 4).unwrap();
    assert_eq!((got.commits, got.unjoined, got.ancestor), (4, None, true), "{got:?}");
    // Nothing may be carried: refused either way.
    for (root, t) in [(9, 1), (1, 9)] {
        let why = plan(&[root], Some(root), &[t], 0).unwrap_err();
        assert!(why.contains("past the 0 the hub bridges"), "{why}");
    }
}

/// The item's Step 3 recovery: a sandbox the old bridge left with C3 as a
/// shallow root (C2 missing) fetches the earlier handoff of `wip/c` itself
/// (B0..C3). Its tip is held, so `git fetch` reads no pack: the bundle's
/// pack is installed and C3 taken out of the boundary.
#[test]
fn refetching_an_earlier_handoff_deepens_a_root_left_beside_its_base() {
    for fetch in [fetch_within as Fetch, fetch_kept] {
        refetching_an_earlier_handoff_deepens_a_root_left_beside_its_base_by(fetch);
    }
}

fn refetching_an_earlier_handoff_deepens_a_root_left_beside_its_base_by(fetch_within: Fetch) {
    let tmp = Dir::new("refetch");
    let git = Git::default();
    let d = diverged(&tmp);
    let [c1, c2, c3] = d.c.clone();
    let b2 = d.b[1].clone();
    let cache = tmp.at("cache.git");
    let r = cut_at_c3(&tmp, "r", &d);
    // The delta handoff over the cut: as the item saw it.
    let (info, bundle, m) = delta_handoff(&git, &tmp, &d);
    let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert!(!got.bridged && plan.is_none());
    assert_eq!(shallow_of(&r), sorted(vec![d.b0.clone(), c3.clone()]), "C3 and B0 are its prerequisites: left alone");
    assert!(!sh_ok(&r, &["merge-base", &c3, &b2]), "no merge base across the cut");
    assert!(remerge(&r, &m).contains("shared.txt"), "the item's spurious deletions");

    let (early, early_bundle) = wip_handoff(&git, &tmp, &d, |_| {});
    assert_eq!(early.commit, c3);
    let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &r, &early, &early_bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert!(!got.bridged && plan.is_none());
    assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/wip/c"]), c3);
    assert_eq!(shallow_of(&r), std::slice::from_ref(&d.b0), "C3 is no longer a shallow root");
    assert!(git.has_connected_commit(&r, &c2) && git.has_connected_commit(&r, &c1));
    assert_eq!(sh(&r, &["merge-base", &c3, &b2]), d.b0);
    assert_eq!(remerge(&r, &m), "");
    assert!(fsck_full(&r));
    // Again: nothing more to do.
    fetch_within(&git, &tmp, &cache, &d.bare, &r, &early, &early_bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert_eq!(shallow_of(&r), std::slice::from_ref(&d.b0));
}

/// A bundle whose new tip descends from a shallow root it carries the
/// history under: the root is taken out of the boundary once fetched.
#[test]
fn a_descendant_bundle_deepens_an_intermediate_shallow_root() {
    for fetch in [fetch_within as Fetch, fetch_kept] {
        a_descendant_bundle_deepens_an_intermediate_shallow_root_by(fetch);
    }
}

fn a_descendant_bundle_deepens_an_intermediate_shallow_root_by(fetch_within: Fetch) {
    let tmp = Dir::new("descendant");
    let git = Git::default();
    let d = diverged(&tmp);
    let [c1, _, c3] = d.c.clone();
    let b3 = d.b[2].clone();
    let r = cut_at_c3(&tmp, "r", &d);
    let mut c4 = String::new();
    let (info, bundle) = wip_handoff(&git, &tmp, &d, |publisher| c4 = commit_file(publisher, "c.txt", "c4\n", "C4"));
    assert_eq!(info.commit, c4);
    let (got, plan) = fetch_within(&git, &tmp, &tmp.at("cache.git"), &d.bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert!(!got.bridged && plan.is_none());
    assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/wip/c"]), c4);
    assert_eq!(shallow_of(&r), std::slice::from_ref(&d.b0), "C3 dropped");
    assert!(git.has_connected_commit(&r, &c1));
    assert_eq!(sh(&r, &["merge-base", &c3, &b3]), d.b0);
    assert_eq!(sh(&r, &["rev-list", "--count", &format!("{}..{c4}", d.b0)]), "4");
    assert!(fsck_full(&r));
}

/// A bundle from a shallow publisher that holds C2 as a shallow root (never
/// C1) carries C3 and C2, its header naming neither C1 nor C2: a receiver
/// holding C3 as a shallow root has it deepened to C2, which replaces it in
/// the boundary at once; C1 is never asked for.
#[test]
fn deepening_past_a_shallow_publishers_cut_makes_the_cut_the_new_root() {
    for fetch in [fetch_within as Fetch, fetch_kept] {
        deepening_past_a_shallow_publishers_cut_makes_the_cut_the_new_root_by(fetch);
    }
}

fn deepening_past_a_shallow_publishers_cut_makes_the_cut_the_new_root_by(fetch_within: Fetch) {
    let tmp = Dir::new("deepen-hidden");
    let git = Git::default();
    let d = diverged(&tmp);
    let [c1, c2, c3] = d.c.clone();
    let b3 = d.b[2].clone();
    let publisher = sandbox(&tmp, "publisher", &d.bare);
    sh(&publisher, &["fetch", "-q", "--depth=2", "origin", "wip/c:refs/remotes/origin/wip/c"]);
    assert_eq!(shallow_of(&publisher), sorted(vec![b3.clone(), c2.clone()]));
    sh(&publisher, &["checkout", "-q", "-b", "feat/d", "origin/main"]);
    sh(&publisher, &["merge", "-q", "--no-ff", "-s", "ours", "--allow-unrelated-histories", "-m", "M2", "origin/wip/c"]);
    let bundle = tmp.at("d.bundle");
    let info = export(&git, &publisher, None, &bundle);
    assert_eq!(info.base_commit, b3);
    assert_eq!(bundle_header(&bundle).unwrap().0, std::slice::from_ref(&b3), "the header never names C1");

    let r = sandbox(&tmp, "r", &d.bare);
    sh(&r, &["fetch", "-q", "--depth=1", "origin", "wip/c:refs/remotes/origin/wip/c"]);
    assert_eq!(shallow_of(&r), sorted(vec![b3.clone(), c3.clone()]));
    let (got, plan) = fetch_within(&git, &tmp, &tmp.at("cache.git"), &d.bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert!(!got.bridged && plan.is_none());
    assert_eq!(sh(&r, &["rev-parse", "refs/pill/handoffs/feat/d"]), info.commit);
    assert_eq!(shallow_of(&r), sorted(vec![b3.clone(), c2.clone()]), "C2 replaced C3");
    assert!(!sh_ok(&r, &["cat-file", "-e", &format!("{c1}^{{commit}}")]), "C1 never came");
    assert!(fsck_full(&r));
    // Again: C2's parent is still missing, so nothing moves.
    fetch_within(&git, &tmp, &tmp.at("cache.git"), &d.bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert_eq!(shallow_of(&r), sorted(vec![b3, c2]));
}

/// A full checkout of main alone (no `wip/c`) fetches the item's delta
/// handoff: one thin bridge, and it stays full, then and when fetched again.
#[test]
fn a_full_checkout_stays_whole_across_a_diverged_delta_handoff_and_its_refetch() {
    let tmp = Dir::new("diverged-full");
    let git = Git::default();
    let d = diverged(&tmp);
    let [_, _, c3] = d.c.clone();
    let b2 = d.b[1].clone();
    let full = tmp.at("full");
    sh(&tmp.0, &["clone", "-q", "--single-branch", "--branch", "main", &file_url(&d.bare), full.to_str().unwrap()]);
    assert!(!sh_ok(&full, &["cat-file", "-e", &format!("{c3}^{{commit}}")]));
    let (info, bundle, m) = delta_handoff(&git, &tmp, &d);
    let cache = tmp.at("cache.git");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &full, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.new_shallow_roots.is_empty() && plan.drop_shallow_roots.is_empty(), "{plan:?}");
    assert_eq!(plan.commits, 3, "C1-C3: {plan:?}");
    for round in 0..2 {
        assert_eq!(sh(&full, &["rev-parse", "--is-shallow-repository"]), "false", "round {round}");
        assert!(!full.join(".git/shallow").exists());
        assert_eq!(sh(&full, &["merge-base", &c3, &b2]), d.b0);
        assert_eq!(remerge(&full, &m), "");
        assert!(fsck_full(&full));
        if round == 0 {
            let (again, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &full, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
            assert!(!again.bridged && plan.is_none());
        }
    }
}

/// A criss-cross history: main B0 -> B1 (line 8) -> B2 = merge(B1, C1) ->
/// B3; `wip/c` B0 -> C1 (line 1) -> C2 = merge(C1, B1) -> C3 (line 1
/// again). C3 and B3 have two merge bases, C1 and B1: a sandbox at B3
/// fetching a delta handoff based on C3 is bridged down to B0, under both,
/// so a recursive merge builds its virtual base cleanly there.
#[test]
fn a_criss_cross_diverged_base_is_bridged_below_every_merge_base() {
    let tmp = Dir::new("criss-cross");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let b0 = commit_file(&dev, "shared.txt", "1\n2\n3\n4\n5\n6\n7\n8\n", "B0'");
    sh(&dev, &["checkout", "-q", "-b", "wip/c"]);
    let c1 = commit_file(&dev, "shared.txt", "one\n2\n3\n4\n5\n6\n7\n8\n", "C1");
    sh(&dev, &["checkout", "-q", "main"]);
    let b1 = commit_file(&dev, "shared.txt", "1\n2\n3\n4\n5\n6\n7\neight\n", "B1");
    sh(&dev, &["merge", "-q", "--no-ff", "-m", "B2", &c1]);
    sh(&dev, &["checkout", "-q", "wip/c"]);
    sh(&dev, &["merge", "-q", "--no-ff", "-m", "C2", &b1]);
    let c3 = commit_file(&dev, "shared.txt", "ONE\n2\n3\n4\n5\n6\n7\neight\n", "C3");
    sh(&dev, &["checkout", "-q", "main"]);
    let b3 = commit_file(&dev, "b.txt", "b3\n", "B3");
    sh(&dev, &["push", "-q", "origin", "main", "wip/c"]);
    assert_eq!(sorted(sh(&dev, &["merge-base", "--all", &c3, &b3]).lines().map(str::to_owned).collect()), sorted(vec![c1.clone(), b1.clone()]));

    let publisher = full_clone(&tmp, "pub", &bare);
    sh(&publisher, &["checkout", "-q", "-b", "feat/t", "origin/wip/c"]);
    sh(&publisher, &["merge", "-q", "--no-ff", "-m", "M", "origin/main"]);
    let m = sh(&publisher, &["rev-parse", "HEAD"]);
    commit_file(&publisher, "t.txt", "t\n", "T");
    let bundle = tmp.at("t.bundle");
    let info = git.export(&ExportRequest { folder: &publisher, branch: Some("feat/t"), commit: None, base: Some("origin/wip/c"), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &bundle }).unwrap();
    assert_eq!(info.base_commit, c3);

    let r = sandbox(&tmp, "r", &bare);
    let (got, plan) = fetch_within(&git, &tmp, &tmp.at("cache.git"), &bare, &r, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged, "{plan:?}");
    assert_eq!((plan.new_shallow_roots.as_slice(), plan.drop_shallow_roots.as_slice()), (std::slice::from_ref(&b0), std::slice::from_ref(&b3)), "{plan:?}");
    assert_eq!(shallow_of(&r), std::slice::from_ref(&b0), "neither merge base is a shallow root");
    assert_eq!(sorted(sh(&r, &["merge-base", "--all", &c3, &b3]).lines().map(str::to_owned).collect()), sorted(vec![c1, b1]));
    sh(&r, &["merge-tree", "--write-tree", &c3, &b3]);
    assert_eq!(remerge(&r, &m), "", "a clean merge through the virtual base");
    assert!(fsck_full(&r));
}

/// Two shallow roots one over the other on `wip/c` (C1 and C3, C2
/// missing): the earlier handoff B0..C3 drops both, C1 met on the way down
/// from C3 with its parent B0 a prerequisite held.
#[test]
fn deepening_drops_a_lower_shallow_root_met_on_the_way() {
    for fetch in [fetch_within as Fetch, fetch_kept] {
        deepening_drops_a_lower_shallow_root_met_on_the_way_by(fetch);
    }
}

fn deepening_drops_a_lower_shallow_root_met_on_the_way_by(fetch_within: Fetch) {
    let tmp = Dir::new("deepen-levels");
    let git = Git::default();
    let d = diverged(&tmp);
    let [c1, c2, c3] = d.c.clone();
    sh(&d.dev, &["push", "-q", "origin", &format!("{c1}:refs/heads/tmp/c1")]);
    let r = cut_at_c3(&tmp, "r", &d);
    sh(&r, &["fetch", "-q", "--depth=1", "origin", "tmp/c1:refs/remotes/origin/tmp/c1"]);
    assert_eq!(shallow_of(&r), sorted(vec![d.b0.clone(), c1.clone(), c3.clone()]));
    assert!(!sh_ok(&r, &["cat-file", "-e", &format!("{c2}^{{commit}}")]));
    let (early, bundle) = wip_handoff(&git, &tmp, &d, |_| {});
    let (got, plan) = fetch_within(&git, &tmp, &tmp.at("cache.git"), &d.bare, &r, &early, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert!(!got.bridged && plan.is_none());
    assert_eq!(shallow_of(&r), std::slice::from_ref(&d.b0), "C3 and C1 both dropped");
    assert!(git.has_connected_commit(&r, &c2));
    assert_eq!(sh(&r, &["merge-base", &c3, &d.b[2]]), d.b0);
    assert!(fsck_full(&r));
}

/// A git that logs every command it is asked to run, then runs it.
#[cfg(unix)]
fn logging_git(tmp: &Dir) -> (Git, PathBuf) {
    let real = String::from_utf8(Command::new("sh").args(["-c", "command -v git"]).output().unwrap().stdout).unwrap().trim().to_owned();
    let log = tmp.at("git.log");
    let wrapper = tmp.at("git-logs");
    let script = format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\nexec '{real}' \"$@\"\n", log = log.display());
    let mut child = Command::new("sh").args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh", wrapper.to_str().unwrap()]).stdin(std::process::Stdio::piped()).spawn().unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), script.as_bytes()).unwrap();
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    (Git::new(&wrapper), log)
}

/// A shallow sandbox behind a handoff's base (bridged up to it, its own
/// root left below the bundle's prerequisite) reads no pack after the
/// fetch: no scratch repository, no `verify-pack`. A fetch whose bundle
/// does carry the history under a root reads it, once.
#[cfg(unix)]
#[test]
fn a_behind_fetch_never_looks_into_the_bundles_pack() {
    let tmp = Dir::new("no-inspect");
    let d = diverged(&tmp);
    let b3 = d.b[2].clone();
    let s = sandbox(&tmp, "s", &d.bare);
    let r = cut_at_c3(&tmp, "r", &d);
    commit_file(&d.dev, "b.txt", "b4\n", "B4");
    let b5 = commit_file(&d.dev, "b.txt", "b5\n", "B5");
    sh(&d.dev, &["push", "-q", "origin", "main"]);
    let publisher = sandbox(&tmp, "publisher", &d.bare);
    sh(&publisher, &["checkout", "-q", "-b", "feat/x"]);
    commit_file(&publisher, "x.txt", "x\n", "X");
    let bundle = tmp.at("x.bundle");
    let info = export(&Git::default(), &publisher, None, &bundle);
    assert_eq!(info.base_commit, b5);

    let (git, log) = logging_git(&tmp);
    let cache = tmp.at("cache.git");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &s, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert!(got.bridged && plan.unwrap().new_shallow_roots.is_empty());
    assert_eq!(shallow_of(&s), std::slice::from_ref(&b3), "behind: the root stays below the base");
    assert!(fsck_full(&s));
    let said = std::fs::read_to_string(&log).unwrap();
    assert!(said.contains("bundle verify") && said.contains("fetch"), "the wrapper ran: {said}");
    assert!(!said.contains("verify-pack") && !said.contains("pill-gh-inspect"), "no pack looked into: {said}");

    // The earlier `wip/c` handoff, for a sandbox holding C3 as a root: its
    // pack is read once, and C3 dropped.
    std::fs::remove_file(&log).unwrap();
    let (early, early_bundle) = wip_handoff(&Git::default(), &tmp, &d, |_| {});
    fetch_within(&git, &tmp, &cache, &d.bare, &r, &early, &early_bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert_eq!(shallow_of(&r), std::slice::from_ref(&d.b0));
    let said = std::fs::read_to_string(&log).unwrap();
    assert_eq!(said.lines().filter(|l| l.starts_with("verify-pack")).count(), 1, "{said}");
}

/// origin with `wip/feat-x` at C1 (built on main), a rewrite C1' of it
/// beside, and the hub's cache holding both.
fn rewritten(tmp: &Dir) -> (PathBuf, PathBuf, PathBuf, String, String, String) {
    let (bare, dev, b0) = origin(tmp);
    sh(&dev, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit_file(&dev, "x.txt", "x\n", "C1");
    sh(&dev, &["push", "-q", "origin", "feat/x:wip/feat-x"]);
    sh(&dev, &["commit", "-q", "--amend", "-m", "C1 rewritten"]);
    let rewrite = sh(&dev, &["rev-parse", "HEAD"]);
    let cache = tmp.at("cache.git");
    let git = Git::default();
    git.sync_cache(&cache, &local(&bare)).unwrap();
    sh(&cache, &["fetch", "-q", dev.to_str().unwrap(), "+refs/heads/feat/x:refs/pill/handoffs/feat/x"]);
    (bare, dev, cache, b0, c1, rewrite)
}

#[test]
fn a_lease_is_a_full_nonzero_commit_id() {
    assert!(check_lease(&"a".repeat(40)).is_ok());
    for bad in ["", "abc1234", &"a".repeat(39), &"a".repeat(41), &"A".repeat(40), ZERO_OID, "--force", "HEAD", "main", &format!("{}g", "a".repeat(39))] {
        assert!(check_lease(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_leased_push_replaces_a_wip_branch_only_at_the_commit_leased() {
    let tmp = Dir::new("lease-push");
    let (bare, _dev, cache, b0, c1, rewrite) = rewritten(&tmp);
    let git = Git::default();
    let on_origin = |branch: &str| sh(&bare, &["rev-parse", &format!("refs/heads/{branch}")]);

    // A fast-forward alone is refused: C1' is not built on C1.
    assert!(git.push_fast_forward(&cache, &local(&bare), &rewrite, "wip/feat-x").unwrap_err().contains("not a fast-forward"));
    // A stale lease (origin is at C1, not B0): refused, nothing pushed.
    let why = git.push_with_lease(&cache, &local(&bare), &rewrite, "wip/feat-x", &b0, PushOptions::default()).unwrap_err();
    assert!(why.contains("lease mismatch") && why.contains(&c1[..12]) && why.contains(&b0[..12]), "{why}");
    assert_eq!(on_origin("wip/feat-x"), c1);
    // A short, zero or unparsable lease: refused before origin is asked.
    for bad in [&c1[..12], ZERO_OID, "", "main"] {
        assert!(git.push_with_lease(&cache, &local(&bare), &rewrite, "wip/feat-x", bad, PushOptions::default()).is_err(), "{bad:?}");
    }
    // Never a protected branch, a tag, a remote-tracking name or a forced
    // refspec; an unprotected one origin lacks is no lease's to make.
    for branch in ["main", "refs/heads/main", "MASTER", "trunk", "refs/tags/v1", "tags/v1", "origin/wip/feat-x", "release-1", "release/2", "wip/main", "+wip/feat-x"] {
        assert!(git.push_with_lease(&cache, &local(&bare), &rewrite, branch, &c1, PushOptions::default()).is_err(), "{branch}");
    }
    for branch in ["feat/x", "feat-x"] {
        let why = git.push_with_lease(&cache, &local(&bare), &rewrite, branch, &c1, PushOptions::default()).unwrap_err();
        assert!(why.contains("lease mismatch") && why.contains("no branch"), "{branch}: {why}");
    }
    assert_eq!(on_origin("main"), b0);
    // Leased at C1: replaced.
    let pushed = git.push_with_lease(&cache, &local(&bare), &rewrite, "wip/feat-x", &c1, PushOptions::default()).unwrap();
    assert_eq!(pushed, Pushed { old: Some(c1.clone()), new: rewrite.clone(), pushed: true });
    assert_eq!(on_origin("wip/feat-x"), rewrite);
    // Again, leased at where it is now: nothing to do.
    let again = git.push_with_lease(&cache, &local(&bare), &rewrite, "refs/heads/wip/feat-x", &rewrite, PushOptions::default()).unwrap();
    assert_eq!(again, Pushed { old: Some(rewrite.clone()), new: rewrite.clone(), pushed: false });
    // A lease never makes a branch.
    let why = git.push_with_lease(&cache, &local(&bare), &rewrite, "wip/feat-y", &c1, PushOptions::default()).unwrap_err();
    assert!(why.contains("lease mismatch") && why.contains("no branch"), "{why}");
    assert!(!sh_ok(&bare, &["rev-parse", "--verify", "--quiet", "refs/heads/wip/feat-y"]));
}

/// Waits out `ETXTBSY` on a script just written: a test beside this one
/// that forked while its file was open for writing holds it busy until
/// that child execs.
fn settle(script: &Path) {
    for _ in 0..500 {
        match Command::new(script).arg("--version").output() {
            Err(e) if e.raw_os_error() == Some(26) => std::thread::sleep(std::time::Duration::from_millis(10)),
            _ => return,
        }
    }
    panic!("{} stayed busy", script.display());
}

/// A `git` that does `first` (shell) before an `update-ref` whose first
/// argument is like `pattern` (`refs/*`: one ref made or moved; `-d`;
/// `--stdin`): the system's git else.
fn update_ref_git(tmp: &Dir, name: &str, pattern: &str, first: &str) -> Git {
    let bin = tmp.at(name);
    let script = format!("#!/bin/sh\nbefore=\nfor arg in \"$@\"; do\n  if [ \"$before\" = update-ref ]; then case \"$arg\" in {pattern}) {first} ;; esac; fi\n  before=$arg\ndone\nexec git \"$@\"\n");
    pill_git_handoff::write_private(&bin, script.as_bytes(), 0o700).unwrap();
    settle(&bin);
    Git::new(&bin)
}

/// A `git` that answers the `nth` `cat-file --batch-check` asked of it with
/// `missing`, saying `said` of why, as of a pack it cannot open for a moment:
/// the system's git else, before and after.
fn misses_once(tmp: &Dir, nth: usize, said: &str) -> Git {
    let dir = tmp.at(&unique_name("misses-"));
    std::fs::create_dir_all(&dir).unwrap();
    let (bin, left) = (dir.join("git"), dir.join("left"));
    std::fs::write(&left, nth.to_string()).unwrap();
    let body = format!(
        r#"#!/bin/sh
for arg in "$@"; do
  case "$arg" in --batch-check*)
    left=$(cat '{left}')
    echo $((left - 1)) > '{left}'
    if [ "$left" -eq 1 ]; then printf '%s' '{said}' >&2; exec sed 's/$/ missing/'; fi ;;
  esac
done
exec git "$@"
"#,
        left = left.display()
    );
    pill_git_handoff::write_private(&bin, body.as_bytes(), 0o700).unwrap();
    settle(&bin);
    Git::new(&bin)
}

/// A `git` that, just before a push or deletion, moves origin's `branch`
/// to `to`: another push landing between the read and the push.
fn racing_git(tmp: &Dir, bare: &Path, branch: &str, to: &str) -> Git {
    let dir = tmp.at(&unique_name("racing-"));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("git");
    let body = format!(
        r#"#!/bin/sh
for a in "$@"; do
  case "$a" in push) git --git-dir='{bare}' update-ref 'refs/heads/{branch}' '{to}'; break;; esac
done
exec git "$@"
"#,
        bare = bare.display()
    );
    pill_git_handoff::write_private(&script, body.as_bytes(), 0o700).unwrap();
    settle(&script);
    Git::new(&script)
}

#[test]
fn a_leased_replace_or_deletion_says_whether_origin_moved_or_refused_it() {
    let tmp = Dir::new("lease-race");
    let (bare, _dev, cache, b0, c1, rewrite) = rewritten(&tmp);
    let at = || sh(&bare, &["rev-parse", "refs/heads/wip/feat-x"]);
    // Read at C1, moved to B0 before the push: origin's own lease check
    // refuses it as stale, and nothing is replaced or deleted.
    let racing = racing_git(&tmp, &bare, "wip/feat-x", &b0);
    let why = racing.push_with_lease(&cache, &local(&bare), &rewrite, "wip/feat-x", &c1, PushOptions::default()).unwrap_err();
    assert!(why.starts_with("lease mismatch") && why.contains("stale info"), "{why}");
    assert_eq!(at(), b0);
    sh(&bare, &["update-ref", "refs/heads/wip/feat-x", &c1]);
    let why = racing.delete_branch(&cache, &local(&bare), "wip/feat-x", None, true).unwrap_err();
    assert!(why.starts_with("lease mismatch") && why.contains("stale info"), "{why}");
    assert_eq!(at(), b0);
    // Refused by origin itself (a ruleset, a protected branch, a hook),
    // its lease holding: said as origin's refusal, never a lease mismatch.
    sh(&bare, &["update-ref", "refs/heads/wip/feat-x", &c1]);
    let hook = bare.join("hooks").join("pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    pill_git_handoff::write_private(&hook, b"#!/bin/sh\necho 'refused by a ruleset' >&2\nexit 1\n", 0o700).unwrap();
    settle(&hook);
    let git = Git::default();
    let why = git.push_with_lease(&cache, &local(&bare), &rewrite, "wip/feat-x", &c1, PushOptions::default()).unwrap_err();
    assert!(why.starts_with("origin refused the replace of `wip/feat-x`") && why.contains("rejected") && !why.contains("lease mismatch"), "{why}");
    let why = git.delete_branch(&cache, &local(&bare), "wip/feat-x", Some(&c1), false).unwrap_err();
    assert!(why.starts_with("origin refused the deletion of `wip/feat-x`") && !why.contains("lease mismatch"), "{why}");
    assert_eq!(at(), c1);
}

#[test]
fn a_fast_forward_says_whether_origin_moved_or_refused_it() {
    let tmp = Dir::new("push-refused");
    // `main` is at B0, and C1' (`rewrite`) is built on it.
    let (bare, dev, cache, b0, c1, rewrite) = rewritten(&tmp);
    let at = |branch: &str| sh(&bare, &["for-each-ref", "--format=%(objectname)", &format!("refs/heads/{branch}")]);
    let push = |git: &Git, branch: &str| git.push_fast_forward(&cache, &local(&bare), &rewrite, branch).unwrap_err();
    // Read at B0, moved to C1 before the push: no fast-forward any more.
    let why = push(&racing_git(&tmp, &bare, "main", &c1), "main");
    assert!(why.starts_with("origin refused the push as not a fast-forward (its `main` moved)") && why.contains("non-fast-forward"), "{why}");
    assert_eq!(at("main"), c1);
    // Moved to a commit the cache lacks: git says to fetch it first.
    sh(&dev, &["checkout", "-q", "-b", "feat/other", &b0]);
    let other = commit_file(&dev, "other.txt", "other\n", "other");
    sh(&dev, &["push", "-q", "origin", "feat/other:feat/other"]);
    sh(&bare, &["update-ref", "refs/heads/main", &b0]);
    let why = push(&racing_git(&tmp, &bare, "main", &other), "main");
    assert!(why.starts_with("origin refused the push as not a fast-forward (its `main` moved)") && why.contains("fetch first"), "{why}");
    assert_eq!(at("main"), other);
    // Not there when read, made before the push: never moved on.
    let why = push(&racing_git(&tmp, &bare, "wip/new", &b0), "wip/new");
    assert!(why.starts_with("origin's `wip/new` was made meanwhile"), "{why}");
    assert_eq!(at("wip/new"), b0);
    // Refused by origin itself (a ruleset, a protected branch, a hook),
    // nothing moved: said as origin's refusal with its own words, for a
    // branch it has and for a new one.
    sh(&bare, &["update-ref", "refs/heads/main", &b0]);
    let hook = bare.join("hooks").join("pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    pill_git_handoff::write_private(&hook, b"#!/bin/sh\necho 'GH013: Repository rule violations found' >&2\nexit 1\n", 0o700).unwrap();
    settle(&hook);
    for (branch, before) in [("main", b0.as_str()), ("wip/newer", "")] {
        let why = push(&Git::default(), branch);
        assert!(why.starts_with(&format!("origin refused the push to `{branch}`: ")), "{why}");
        assert!(why.contains("GH013: Repository rule violations found") && why.contains("pre-receive hook declined"), "{why}");
        assert!(!why.contains("not a fast-forward") && !why.contains("moved"), "{why}");
        assert_eq!(at(branch), before, "{branch}");
    }
}

/// Origin's `pre-receive` hook, as `body` says: run by a push alone, never
/// as [`settle`] tries it, in the test's own folder.
fn pre_receive(bare: &Path, body: &str) {
    let hook = bare.join("hooks").join("pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&hook);
    pill_git_handoff::write_private(&hook, format!("#!/bin/sh\n[ \"$1\" = --version ] && exit 0\n{body}\n").as_bytes(), 0o700).unwrap();
    settle(&hook);
}

/// A branch or tag named in git's own words for one that moved, and a hook
/// that says them: refused is still refused, nothing moved.
#[test]
fn a_ref_named_in_gits_words_for_a_moved_one_is_still_said_refused() {
    let tmp = Dir::new("push-named");
    let (bare, _dev, cache, b0, c1, rewrite) = rewritten(&tmp);
    let (git, remote, branch, tag) = (Git::default(), local(&bare), "wip/fix-non-fast-forward-text", "non-fast-forward-text");
    let at = |name: &str| sh(&bare, &["for-each-ref", "--format=%(objectname)", name]);
    let refused = |why: String, start: &str| {
        assert!(why.starts_with(start) && why.contains("pre-receive hook declined"), "{why}");
        assert!(!why.contains("lease mismatch") && !why.contains("moved") && !why.contains("meanwhile"), "{why}");
    };
    pre_receive(&bare, "echo 'stale info: fetch first, a non-fast-forward' >&2\nexit 1");
    // New, then there already.
    refused(git.push_fast_forward(&cache, &remote, &rewrite, branch).unwrap_err(), &format!("origin refused the push to `{branch}`: "));
    assert_eq!(at(&format!("refs/heads/{branch}")), "");
    sh(&bare, &["update-ref", &format!("refs/heads/{branch}"), &b0]);
    refused(git.push_fast_forward(&cache, &remote, &rewrite, branch).unwrap_err(), &format!("origin refused the push to `{branch}`: "));
    assert_eq!(at(&format!("refs/heads/{branch}")), b0);
    sh(&bare, &["update-ref", &format!("refs/heads/{branch}"), &c1]);
    refused(git.push_with_lease(&cache, &remote, &rewrite, branch, &c1, PushOptions::default()).unwrap_err(), &format!("origin refused the replace of `{branch}`: "));
    refused(git.delete_branch(&cache, &remote, branch, None, true).unwrap_err(), &format!("origin refused the deletion of `{branch}`: "));
    let many = git.delete_branches(&cache, &remote, &[(branch.to_owned(), None)], true).unwrap();
    refused(many.failed[0].1.clone(), &format!("origin refused the deletion of `{branch}`: "));
    assert_eq!(at(&format!("refs/heads/{branch}")), c1);
    sh(&bare, &["update-ref", &format!("refs/tags/{tag}"), &b0]);
    refused(git.delete_tag(&cache, &remote, tag, None).unwrap_err(), &format!("origin refused the deletion of tag `{tag}`: "));
    assert_eq!(at(&format!("refs/tags/{tag}")), b0);
}

/// Origin taking a push that seems fine and finding the ref elsewhere, or
/// made, as it goes to lock it: moved. A name that clashes with another
/// ref's fails at the same lock, and nothing moved there: refused. Git says
/// each in other words from 2.51 on, and from 2.51 to 2.53 no more than a
/// summary: a branch made meanwhile is not told from a lock left behind.
#[test]
fn a_race_lost_at_origins_ref_lock_is_said_as_moved_and_a_name_clash_as_refused() {
    let tmp = Dir::new("push-lock");
    let (bare, dev, cache, b0, c1, rewrite) = rewritten(&tmp);
    let (git, remote) = (Git::default(), local(&bare));
    let at = |name: &str| sh(&bare, &["for-each-ref", "--format=%(objectname)", name]);
    // The hook moves the ref itself, past the lease git checked before it.
    let race = |name: &str, to: &str| pre_receive(&bare, &format!("unset GIT_QUARANTINE_PATH\ngit update-ref '{name}' '{to}'"));

    race("refs/heads/main", &c1);
    let why = git.push_fast_forward(&cache, &remote, &rewrite, "main").unwrap_err();
    assert!(why.starts_with("origin refused the push as not a fast-forward (its `main` moved)"), "{why}");
    assert!(why.contains(&format!("is at {c1} but expected {b0}")) || why.contains("[remote rejected] (incorrect old value provided)"), "{why}");
    assert_eq!(at("refs/heads/main"), c1);
    race("refs/heads/wip/new", &b0);
    let why = git.push_fast_forward(&cache, &remote, &rewrite, "wip/new").unwrap_err();
    let unsaid = why.starts_with("origin refused the push to `wip/new`: ") && why.contains("[remote rejected] (reference already exists)") && !why.contains("cannot lock ref");
    assert!(why.starts_with("origin's `wip/new` was made meanwhile") || unsaid, "{why}");
    assert_eq!(at("refs/heads/wip/new"), b0);

    race("refs/heads/wip/feat-x", &b0);
    let why = git.push_with_lease(&cache, &remote, &rewrite, "wip/feat-x", &c1, PushOptions::default()).unwrap_err();
    assert!(why.starts_with("lease mismatch: origin refused the replace (its `wip/feat-x` moved off"), "{why}");
    sh(&bare, &["update-ref", "refs/heads/wip/feat-x", &c1]);
    let why = git.delete_branch(&cache, &remote, "wip/feat-x", None, true).unwrap_err();
    assert!(why.starts_with("lease mismatch: origin refused the deletion (its `wip/feat-x` moved off"), "{why}");
    sh(&bare, &["update-ref", "refs/heads/wip/feat-x", &c1]);
    let many = git.delete_branches(&cache, &remote, &[("wip/feat-x".to_owned(), None)], true).unwrap();
    assert!(many.failed[0].1.starts_with("lease mismatch: origin refused the deletion (its `wip/feat-x` moved off"), "{:?}", many.failed);
    assert_eq!(at("refs/heads/wip/feat-x"), b0);
    sh(&bare, &["update-ref", "refs/tags/t", &c1]);
    race("refs/tags/t", &b0);
    let why = git.delete_tag(&cache, &remote, "t", None).unwrap_err();
    assert!(why.starts_with("lease mismatch: origin refused the deletion (its tag `t` moved)"), "{why}");
    assert_eq!(at("refs/tags/t"), b0);

    // A lock left behind: nothing moved, whatever git calls it.
    std::fs::remove_file(bare.join("hooks").join("pre-receive")).unwrap();
    let left = bare.join("refs/heads/wip/held.lock");
    std::fs::write(&left, "").unwrap();
    let why = git.push_fast_forward(&cache, &remote, &rewrite, "wip/held").unwrap_err();
    assert!(why.starts_with("origin refused the push to `wip/held`: ") && !why.contains("meanwhile"), "{why}");
    assert_eq!(at("refs/heads/wip/held"), "");
    std::fs::remove_file(&left).unwrap();

    // `other` is there, so `other/sub` cannot be.
    sh(&dev, &["push", "-q", "origin", &format!("{b0}:refs/heads/wip/other")]);
    let why = git.push_fast_forward(&cache, &remote, &rewrite, "wip/other/sub").unwrap_err();
    assert!(why.starts_with("origin refused the push to `wip/other/sub`: ") && (why.contains("cannot lock ref") || why.contains("[remote rejected] (refname conflict)")), "{why}");
    assert!(!why.contains("moved") && !why.contains("meanwhile"), "{why}");
    // Its own rule against a rewrite, the lease holding: refused too.
    sh(&bare, &["config", "receive.denyNonFastForwards", "true"]);
    sh(&bare, &["update-ref", "refs/heads/wip/feat-x", &c1]);
    let why = git.push_with_lease(&cache, &remote, &rewrite, "wip/feat-x", &c1, PushOptions::default()).unwrap_err();
    assert!(why.starts_with("origin refused the replace of `wip/feat-x`: ") && why.contains("[remote rejected] (non-fast-forward)"), "{why}");
    assert_eq!(at("refs/heads/wip/feat-x"), c1);
}

/// Each branch a batch deletion leaves says why in origin's own words, and
/// none says another's.
#[test]
fn a_batch_deletion_says_origins_reason_for_each_branch_and_never_anothers() {
    let tmp = Dir::new("batch-reasons");
    let (bare, _dev, cache, b0, c1, _rewrite) = rewritten(&tmp);
    let (git, remote) = (Git::default(), local(&bare));
    let made = |names: &[&str]| -> Vec<(String, Option<String>)> {
        for name in names {
            sh(&bare, &["update-ref", &format!("refs/heads/{name}"), &c1]);
        }
        names.iter().map(|name| ((*name).to_owned(), None)).collect()
    };
    let hook = bare.join("hooks").join("update");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    pill_git_handoff::write_private(&hook, b"#!/bin/sh\n[ \"$1\" = refs/heads/wip/hooked ] && exit 1\nexit 0\n", 0o700).unwrap();
    settle(&hook);
    // As the deletion lands, one goes and one moves.
    pre_receive(&bare, &format!("unset GIT_QUARANTINE_PATH\ngit update-ref -d refs/heads/wip/gone\ngit update-ref refs/heads/wip/moved {b0}"));
    let done = git.delete_branches(&cache, &remote, &made(&["wip/fine", "wip/gone", "wip/hooked", "wip/moved"]), true).unwrap();
    assert_eq!(done.deleted, [("wip/fine".to_owned(), c1.clone())]);
    let [(_, gone), (_, hooked), (_, moved)] = done.failed.as_slice() else { panic!("{done:?}") };
    assert_eq!(hooked, "origin refused the deletion of `wip/hooked`: [remote rejected] (hook declined) / remote: error: hook declined to update refs/heads/wip/hooked");
    // Git from 2.51 to 2.53 says these two in the summary alone.
    let start = "origin refused the deletion of `wip/gone`: [remote rejected] (";
    assert!(gone.starts_with(start) && (gone.ends_with(") / remote: error: cannot lock ref 'refs/heads/wip/gone': unable to resolve reference 'refs/heads/wip/gone'") || *gone == format!("{start}reference does not exist)")), "{gone}");
    let start = format!("lease mismatch: origin refused the deletion (its `wip/moved` moved off {}): [remote rejected] (", &c1[..12]);
    assert!(moved.starts_with(&start) && (moved.ends_with(&format!(") / remote: error: cannot lock ref 'refs/heads/wip/moved': is at {b0} but expected {c1}")) || *moved == format!("{start}incorrect old value provided)")), "{moved}");

    // A lock left behind. Git 2.51 leaves the whole batch for it, and says
    // so of the other branch with no reason: the lock's is not passed off as
    // its own. 2.52 and 2.53 say nothing of the lock itself.
    std::fs::remove_file(bare.join("hooks").join("pre-receive")).unwrap();
    let batch = made(&["wip/fine", "wip/held"]);
    std::fs::write(bare.join("refs/heads/wip/held.lock"), "").unwrap();
    let done = git.delete_branches(&cache, &remote, &batch, true).unwrap();
    let (held, others) = done.failed.split_last().unwrap();
    let start = "origin refused the deletion of `wip/held`: [remote rejected] (";
    let line = held.1.contains(") / remote: error: cannot lock ref 'refs/heads/wip/held': Unable to create '") && held.1.ends_with("/refs/heads/wip/held.lock': File exists.");
    assert!(held.1.starts_with(start) && (line || held.1 == format!("{start}reference already exists)")), "{held:?}");
    if done.deleted.is_empty() {
        assert_eq!(others, [("wip/fine".to_owned(), "origin refused the deletion of `wip/fine`: [remote rejected] (failed to update refs)".to_owned())]);
    } else {
        assert!(others.is_empty() && done.deleted[0].0 == "wip/fine", "{done:?}");
    }
}

/// GitHub's refusal is many lines, its reason near the end: the error, the
/// rules' address and the reason are all passed on.
#[test]
fn a_refusal_by_githubs_rules_keeps_its_error_and_its_reason() {
    let tmp = Dir::new("push-gh013");
    let (bare, _dev, cache, _b0, _c1, rewrite) = rewritten(&tmp);
    pre_receive(
        &bare,
        "cat >&2 <<'END'\nerror: GH013: Repository rule violations found for refs/heads/wip/new.\nReview all repository rules at https://github.com/o/r/rules?ref=refs%2Fheads%2Fwip%2Fnew\n\n- Cannot create ref due to creations being restricted.\n\nEND\nexit 1",
    );
    let why = Git::default().push_fast_forward(&cache, &local(&bare), &rewrite, "wip/new").unwrap_err();
    assert!(why.starts_with("origin refused the push to `wip/new`: remote: error: GH013: Repository rule violations found for refs/heads/wip/new."), "{why}");
    for kept in ["https://github.com/o/r/rules?ref=refs%2Fheads%2Fwip%2Fnew", "- Cannot create ref due to creations being restricted.", "pre-receive hook declined"] {
        assert!(why.contains(kept), "{kept}: {why}");
    }
}

#[test]
fn a_deletion_takes_a_wip_branch_alone_at_the_commit_it_is_at() {
    let tmp = Dir::new("delete");
    let (bare, dev, cache, b0, c1, rewrite) = rewritten(&tmp);
    let git = Git::default();
    let there = |branch: &str| sh_ok(&bare, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]);
    // Never main or another protected branch, a tag, or a forced refspec.
    sh(&dev, &["push", "-q", "origin", "feat/x:feat/x", "feat/x:refs/tags/v1", "feat/x:release/1"]);
    for branch in ["main", "Main", "refs/tags/v1", "tags/v1", "release-1", "release/1", "wip/main", "+wip/feat-x", "+feat/x", "refs/heads/main", "origin/feat/x"] {
        assert!(git.delete_branch(&cache, &local(&bare), branch, None, true).is_err(), "{branch}");
    }
    assert!(there("main") && there("feat/x") && there("release/1") && sh_ok(&bare, &["rev-parse", "--verify", "--quiet", "refs/tags/v1"]));
    // An unprotected branch that is no wip/<slug> is deleted as one is.
    assert_eq!(git.delete_branch(&cache, &local(&bare), "feat-x", None, true).unwrap(), Deleted { old: None, deleted: false }, "a bare name is the branch it says: none here");
    assert_eq!(git.delete_branch(&cache, &local(&bare), "refs/heads/feat/x", Some(&rewrite), false).unwrap(), Deleted { old: Some(rewrite.clone()), deleted: true });
    assert!(!there("feat/x"));
    // A stale or bad lease: refused, the branch stays.
    let why = git.delete_branch(&cache, &local(&bare), "wip/feat-x", Some(&b0), false).unwrap_err();
    assert!(why.contains("lease mismatch") && why.contains(&c1[..12]), "{why}");
    for bad in [ZERO_OID, &c1[..12]] {
        assert!(git.delete_branch(&cache, &local(&bare), "wip/feat-x", Some(bad), false).is_err(), "{bad:?}");
    }
    assert!(there("wip/feat-x"));
    // Leased at C1: gone from origin and from the cache.
    assert!(sh_ok(&cache, &["rev-parse", "--verify", "--quiet", "refs/remotes/origin/wip/feat-x"]));
    assert_eq!(git.delete_branch(&cache, &local(&bare), "wip/feat-x", Some(&c1), false).unwrap(), Deleted { old: Some(c1.clone()), deleted: true });
    assert!(!there("wip/feat-x"));
    assert!(!sh_ok(&cache, &["rev-parse", "--verify", "--quiet", "refs/remotes/origin/wip/feat-x"]), "the cache forgot it");
    // Gone already: nothing to do unleased (or with a lease implied); a
    // lease the caller named is refused.
    assert_eq!(git.delete_branch(&cache, &local(&bare), "wip/feat-x", None, true).unwrap(), Deleted { old: None, deleted: false });
    assert_eq!(git.delete_branch(&cache, &local(&bare), "wip/feat-x", Some(&c1), true).unwrap(), Deleted { old: None, deleted: false });
    let why = git.delete_branch(&cache, &local(&bare), "refs/heads/wip/feat-x", Some(&c1), false).unwrap_err();
    assert!(why.contains("lease mismatch") && why.contains("no branch"), "{why}");
    // Unleased: at whatever it is at.
    sh(&dev, &["push", "-q", "origin", "feat/x:wip/feat-z"]);
    assert!(git.delete_branch(&cache, &local(&bare), "wip/feat-z", None, true).unwrap().deleted);
    assert!(!there("wip/feat-z") && there("main"));
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), b0);
}

// ------------------------------------------------- origin read, expanded

#[test]
fn protected_branch_names_and_branch_syntax_are_held_before_origin_is_asked() {
    for (named, branch) in [("feat/x", "feat/x"), ("refs/heads/fix/y", "fix/y"), ("feat-x", "feat-x"), ("wip/a-b", "wip/a-b"), ("refs/heads/wip/a-b", "wip/a-b")] {
        assert_eq!(named_branch(named).as_deref(), Ok(branch), "{named}");
    }
    for named in ["", "+feat/x", "refs/tags/v1", "tags/v1", "origin/feat/x", "remotes/origin/x", "refs/remotes/origin/x", "wip/Feat", "wip/a/b", "a..b", "--force", "x@{1}", "HEAD", "feat/HEAD"] {
        assert!(named_branch(named).is_err(), "{named:?}");
    }
    // Whatever their case, and `heads/` (which git reads as `refs/heads/`).
    for named in ["Origin/x", "TAGS/v1", "Remotes/origin/x", "heads/main", "Heads/feat/x", "refs/heads/heads/x", "refs/heads/Refs/x"] {
        assert!(named_branch(named).unwrap_err().contains("name the branch itself"), "{named:?}");
    }
    assert_eq!(named_branch("feat/heads/x").as_deref(), Ok("feat/heads/x"), "only a leading part");
    // A read of origin takes any branch git takes, as origin lists it.
    for (named, branch) in [("wip/Feat", "wip/Feat"), ("wip/v1", "wip/v1"), ("origin/x", "origin/x"), ("refs/heads/wip/a/b", "wip/a/b"), ("main", "main")] {
        assert_eq!(origin_branch(named).as_deref(), Ok(branch), "{named}");
    }
    for named in ["", "+feat/x", "refs/tags/v1", "refs/remotes/origin/x", "a..b", "--upload-pack=x", "x@{1}", "HEAD", "feat/x.lock"] {
        assert!(origin_branch(named).is_err(), "{named:?}");
    }
    assert!(is_protected_tag("v1.4.0") && !is_protected_tag("v1.4.0-redpill.1"));
    assert!(rewritable_branch("feat/x", Some("main")).is_ok());
    assert!(rewritable_branch("dev", Some("dev")).unwrap_err().contains("origin's default branch"));
    assert!(rewritable_branch("release/3", None).unwrap_err().contains("protected"));
    // A wip slug that only starts with a release is an ordinary wip branch; a versioned one is not.
    assert_eq!(named_branch("wip/release-timing-guards").as_deref(), Ok("wip/release-timing-guards"));
    assert!(rewritable_branch("wip/release-timing-guards", Some("main")).is_ok());
    assert!(named_branch("wip/release-v1").is_err() && named_branch("wip/release-1").is_err());
    assert!(is_protected_branch("refs/heads/gh-pages", None) && !is_protected_branch("feat/gh-pages", None));
}

#[test]
fn ls_remote_output_is_read_into_branches_tags_peeled_and_the_default() {
    let (a, b, c) = ("a".repeat(40), "b".repeat(40), "c".repeat(40));
    let text = format!(
        "ref: refs/heads/trunk\tHEAD\n{a}\tHEAD\n{a}\trefs/heads/trunk\n{b}\trefs/heads/feat/x\n{a}\trefs/pull/1/head\n{c}\trefs/tags/v2\n{a}\trefs/tags/v2^{{}}\n{a}\trefs/tags/v1\nzzz\trefs/heads/bad\n{a}\trefs/heads/a..b\n"
    );
    let all = parse_ls_remote(&text, true, true);
    assert_eq!(all.default_branch.as_deref(), Some("trunk"));
    assert_eq!(all.head.as_deref(), Some(a.as_str()));
    let names: Vec<&str> = all.refs.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["refs/heads/feat/x", "refs/heads/trunk", "refs/tags/v1", "refs/tags/v2"], "no pull ref, no bad id or name, sorted");
    let v2 = all.get("refs/tags/v2").unwrap();
    assert_eq!((v2.sha.as_str(), v2.peeled.as_deref(), v2.commit(), v2.short(), v2.is_tag()), (c.as_str(), Some(a.as_str()), a.as_str(), "v2", true));
    assert_eq!(all.get("refs/tags/v1").unwrap().peeled, None, "a lightweight tag is its commit");
    assert!(parse_ls_remote(&text, true, false).refs.iter().all(|r| !r.is_tag()));
    assert!(parse_ls_remote(&text, false, true).refs.iter().all(|r| r.is_tag()));
    assert_eq!(parse_ls_remote(&text, false, false).refs.len(), 0);
}

/// origin with `main` (B0, its default), `feat/a` (A1 on B0), a
/// lightweight `v1` at B0 and an annotated `v2` at A1; the hub's cache.
fn tagged_origin(tmp: &Dir) -> (PathBuf, PathBuf, PathBuf, String, String) {
    let (bare, dev, b0) = origin(tmp);
    sh(&dev, &["checkout", "-q", "-b", "feat/a"]);
    let a1 = commit_file(&dev, "a.txt", "a\n", "A1");
    sh(&dev, &["tag", "v1", &b0]);
    sh(&dev, &["tag", "-a", "-m", "second", "v2", &a1]);
    sh(&dev, &["push", "-q", "origin", "feat/a", "v1", "v2"]);
    let cache = tmp.at("cache.git");
    (bare, dev, cache, b0, a1)
}

#[test]
fn origin_is_read_with_its_default_branch_tips_and_peeled_tags() {
    let tmp = Dir::new("ls-remote");
    let (bare, _dev, cache, b0, a1) = tagged_origin(&tmp);
    let git = Git::default();
    let refs = git.ls_remote(&cache, &local(&bare), true, true).unwrap();
    assert_eq!((refs.default_branch.as_deref(), refs.head.as_deref()), (Some("main"), Some(b0.as_str())));
    assert_eq!(refs.refs.iter().map(|r| (r.short(), r.commit())).collect::<Vec<_>>(), [("feat/a", a1.as_str()), ("main", b0.as_str()), ("v1", b0.as_str()), ("v2", a1.as_str())]);
    assert!(refs.get("refs/tags/v2").unwrap().peeled.is_some() && refs.get("refs/tags/v2").unwrap().sha != a1, "an annotated tag's own object, peeled to its commit");
    assert_eq!(git.remote_default_branch(&cache, &local(&bare)).unwrap().as_deref(), Some("main"));
    // Origin's default branch, whatever it is called, is read as it is.
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/feat/a"]);
    assert_eq!(git.remote_default_branch(&cache, &local(&bare)).unwrap().as_deref(), Some("feat/a"));
    // An origin that cannot be read is an error, never a guess.
    let gone = local(&tmp.at("nowhere.git"));
    assert!(git.remote_default_branch(&cache, &gone).unwrap_err().contains("default branch must be known"));
}

#[test]
fn origins_default_branch_is_never_replaced_or_deleted_and_an_unread_origin_refuses() {
    let tmp = Dir::new("default-branch");
    let (bare, dev, cache, _b0, a1) = tagged_origin(&tmp);
    let git = Git::default();
    sh(&dev, &["push", "-q", "origin", "feat/a:dev", "feat/a:feat/b"]);
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/dev"]);
    git.sync_cache(&cache, &local(&bare)).unwrap();
    sh(&dev, &["commit", "-q", "--amend", "-m", "A1 rewritten"]);
    let rewrite = sh(&dev, &["rev-parse", "HEAD"]);
    sh(&cache, &["fetch", "-q", dev.to_str().unwrap(), "+refs/heads/feat/a:refs/pill/handoffs/feat/a"]);
    let why = git.push_with_lease(&cache, &local(&bare), &rewrite, "dev", &a1, PushOptions::default()).unwrap_err();
    assert!(why.contains("origin's default branch"), "{why}");
    let why = git.delete_branch(&cache, &local(&bare), "refs/heads/dev", None, true).unwrap_err();
    assert!(why.contains("origin's default branch"), "{why}");
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/dev"]), a1);
    // An unprotected branch beside it is replaced, leased.
    let pushed = git.push_with_lease(&cache, &local(&bare), &rewrite, "feat/b", &a1, PushOptions::default()).unwrap();
    assert_eq!(pushed, Pushed { old: Some(a1.clone()), new: rewrite.clone(), pushed: true });
    // An origin that cannot be read: refused, fail-closed, nothing asked.
    let gone = local(&tmp.at("nowhere.git"));
    assert!(git.push_with_lease(&cache, &gone, &rewrite, "feat/b", &rewrite, PushOptions::default()).unwrap_err().contains("default branch must be known"));
    assert!(git.delete_branch(&cache, &gone, "feat/b", None, true).unwrap_err().contains("default branch must be known"));
    assert!(git.delete_branches(&cache, &gone, &[("feat/b".into(), None)], true).is_err());
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/feat/b"]), rewrite);
}

#[test]
fn a_batch_deletion_checks_every_branch_first_and_says_each_outcome() {
    let tmp = Dir::new("batch-delete");
    let (bare, dev, cache, b0, a1) = tagged_origin(&tmp);
    let git = Git::default();
    sh(&dev, &["push", "-q", "origin", "feat/a:wip/one", "feat/a:fix/two", "feat/a:chore/three", "feat/a:docs/four", "feat/a:dev"]);
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/dev"]);
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let there = |branch: &str| sh_ok(&bare, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]);
    let batch = |names: &[(&str, Option<&str>)]| names.iter().map(|(b, l)| ((*b).to_owned(), l.map(str::to_owned))).collect::<Vec<_>>();
    // One protected or default branch in the batch: nothing at all deleted.
    for bad in ["main", "dev", "release/1", "refs/tags/v1", "+fix/two"] {
        let why = git.delete_branches(&cache, &local(&bare), &batch(&[("wip/one", None), ("fix/two", None), (bad, None)]), true).unwrap_err();
        assert!(!why.is_empty(), "{bad}");
        assert!(there("wip/one") && there("fix/two"), "{bad}: nothing deleted");
    }
    // Empty, past the most, a name twice, a bad lease: refused whole.
    assert!(git.delete_branches(&cache, &local(&bare), &[], true).is_err());
    let many: Vec<(String, Option<String>)> = (0..=DELETE_BATCH_MOST).map(|n| (format!("feat/n{n}"), None)).collect();
    assert!(git.delete_branches(&cache, &local(&bare), &many, true).unwrap_err().contains("1 to 50"));
    assert!(git.delete_branches(&cache, &local(&bare), &batch(&[("fix/two", None), ("refs/heads/fix/two", None)]), true).unwrap_err().contains("twice"));
    assert!(git.delete_branches(&cache, &local(&bare), &batch(&[("fix/two", Some(ZERO_OID))]), true).is_err());
    assert!(there("fix/two"));
    // Each said: deleted, absent, or left as it is (its lease stale).
    let done = git.delete_branches(&cache, &local(&bare), &batch(&[("wip/one", None), ("fix/two", Some(&a1)), ("chore/three", Some(&b0)), ("feat/none", None), ("docs/four", None)]), true).unwrap();
    assert_eq!(done.deleted, [("wip/one".to_owned(), a1.clone()), ("fix/two".to_owned(), a1.clone()), ("docs/four".to_owned(), a1.clone())]);
    assert_eq!(done.already_absent, ["feat/none"]);
    assert_eq!(done.failed.len(), 1);
    assert!(done.failed[0].0 == "chore/three" && done.failed[0].1.contains("lease mismatch"), "{:?}", done.failed);
    assert!(!there("wip/one") && !there("fix/two") && !there("docs/four") && there("chore/three") && there("dev") && there("main"));
    assert!(!sh_ok(&cache, &["rev-parse", "--verify", "--quiet", "refs/remotes/origin/fix/two"]), "the cache forgot each deleted");
    // A branch it leased that is gone: failed unless missing is fine.
    let done = git.delete_branches(&cache, &local(&bare), &batch(&[("fix/two", Some(&a1))]), false).unwrap();
    assert!(done.deleted.is_empty() && done.failed.len() == 1 && done.failed[0].1.contains("no branch"), "{done:?}");
}

#[test]
fn an_origin_branch_or_tag_is_fetched_into_the_cache_and_bundled_one_commit() {
    let tmp = Dir::new("fetch-ref");
    let (bare, _dev, cache, b0, a1) = tagged_origin(&tmp);
    let git = Git::default();
    let got = git.fetch_origin_ref(&cache, &local(&bare), Some("feat/a"), None).unwrap();
    assert_eq!((got.remote_ref.as_str(), got.cache_ref.as_str(), got.commit.as_str()), ("refs/heads/feat/a", "refs/pill/origin/heads/feat/a", a1.as_str()));
    let tag = git.fetch_origin_ref(&cache, &local(&bare), None, Some("v2")).unwrap();
    assert_eq!((tag.cache_ref.as_str(), tag.commit.as_str()), ("refs/pill/origin/tags/v2", a1.as_str()), "an annotated tag, peeled");
    assert_eq!(git.fetch_origin_ref(&cache, &local(&bare), None, Some("refs/tags/v1")).unwrap().commit, b0);
    assert!(git.fetch_origin_ref(&cache, &local(&bare), Some("feat/none"), None).unwrap_err().contains("origin has no branch `feat/none`"));
    assert!(git.fetch_origin_ref(&cache, &local(&bare), None, Some("v9")).unwrap_err().contains("origin has no tag `v9`"));
    for (branch, tag) in [(None, None), (Some("feat/a"), Some("v1")), (Some("--upload-pack=x"), None), (None, Some("a..b")), (Some("refs/tags/v1"), None)] {
        assert!(git.fetch_origin_ref(&cache, &local(&bare), branch, tag).is_err(), "{branch:?} {tag:?}");
    }
    // Bundled alone, cut at its parent, under a ref that is gone after.
    let out = tmp.at("one.bundle");
    let base = git.bundle_commit(&cache, &a1, "pill-fetch/one", GIT_HANDOFF_BRIDGE_SINGLE_MOST, &out).unwrap();
    assert_eq!(base, b0);
    let (needs, carries) = bundle_header(&out).unwrap();
    assert_eq!(needs, std::slice::from_ref(&b0));
    assert_eq!(carries, [(a1.clone(), "refs/heads/pill-fetch/one".to_owned())]);
    assert!(!sh_ok(&cache, &["rev-parse", "--verify", "--quiet", "refs/heads/pill-fetch/one"]), "the ref it was bundled under is gone");
    // A root commit: nothing needed, measured from itself.
    let root = sh(&cache, &["rev-list", "--max-parents=0", &a1]);
    let out = tmp.at("root.bundle");
    assert_eq!(git.bundle_commit(&cache, &root, "pill-fetch/root", GIT_HANDOFF_BRIDGE_SINGLE_MOST, &out).unwrap(), root);
    assert!(bundle_header(&out).unwrap().0.is_empty());
    assert!(git.bundle_commit(&cache, &"d".repeat(40), "pill-fetch/x", GIT_HANDOFF_BRIDGE_SINGLE_MOST, &tmp.at("none.bundle")).is_err());
}

#[test]
fn a_tag_is_pushed_new_never_over_one_origin_has_and_deleted_leased() {
    let tmp = Dir::new("tags");
    let (bare, dev, cache, b0, a1) = tagged_origin(&tmp);
    let git = Git::default();
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let tag_at = |tag: &str| sh_ok(&bare, &["rev-parse", "--verify", "--quiet", &format!("refs/tags/{tag}")]).then(|| sh(&bare, &["rev-parse", &format!("refs/tags/{tag}^{{commit}}")]));
    // Lightweight, then annotated (tagged by the commit's committer).
    let light = git.push_tag(&cache, &local(&bare), "snap-3", &b0, None, PushOptions::default()).unwrap();
    assert!(!light.annotated && light.object == b0);
    assert_eq!(tag_at("snap-3").as_deref(), Some(b0.as_str()));
    let annotated = git.push_tag(&cache, &local(&bare), "refs/tags/snap-4", &a1, Some("Release four"), PushOptions::default()).unwrap();
    assert!(annotated.annotated && annotated.object != a1 && annotated.tag == "snap-4");
    assert_eq!(sh(&bare, &["cat-file", "-t", "refs/tags/snap-4"]), "tag");
    assert_eq!(tag_at("snap-4").as_deref(), Some(a1.as_str()));
    assert!(sh(&bare, &["cat-file", "-p", "refs/tags/snap-4"]).contains("tagger Pill Test <test@pill.invalid>"));
    // Never over a tag origin has, whatever it is at.
    for tag in ["snap-3", "snap-4"] {
        assert!(git.push_tag(&cache, &local(&bare), tag, &a1, None, PushOptions::default()).unwrap_err().contains("never overwritten"), "{tag}");
    }
    // A release tag: never pushed nor deleted, whoever asks; a Redpill
    // build's is.
    for tag in ["v1", "v1.4.0", "V2.0.0", "refs/tags/v3.0.0"] {
        let why = git.push_tag(&cache, &local(&bare), tag, &a1, None, PushOptions::default()).unwrap_err();
        assert!(why.contains("release tag") && why.contains("pushed"), "{tag}: {why}");
    }
    for (tag, lease) in [("v1", Some(b0.as_str())), ("v2", None), ("V2", None)] {
        let why = git.delete_tag(&cache, &local(&bare), tag, lease).unwrap_err();
        assert!(why.contains("release tag") && why.contains("deleted"), "{tag}: {why}");
    }
    assert_eq!((tag_at("v1").as_deref(), tag_at("v2").as_deref(), tag_at("v1.4.0")), (Some(b0.as_str()), Some(a1.as_str()), None));
    git.push_tag(&cache, &local(&bare), "v1.4.0-redpill.1", &a1, None, PushOptions::default()).unwrap();
    assert_eq!(tag_at("v1.4.0-redpill.1").as_deref(), Some(a1.as_str()));
    assert!(git.delete_tag(&cache, &local(&bare), "v1.4.0-redpill.1", Some(&a1)).unwrap().deleted);
    // Never a branch's name: a protected one, or one origin has.
    for (tag, said) in [("main", "protected branch"), ("release/1", "protected branch"), ("feat/a", "names a branch on origin")] {
        let why = git.push_tag(&cache, &local(&bare), tag, &a1, None, PushOptions::default()).unwrap_err();
        assert!(why.contains(said), "{tag}: {why}");
        assert_eq!(tag_at(tag), None, "{tag}");
    }
    sh(&dev, &["push", "-q", "origin", "feat/a:refs/heads/dev"]);
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/dev"]);
    assert!(git.push_tag(&cache, &local(&bare), "dev", &a1, None, PushOptions::default()).unwrap_err().contains("names a branch"));
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    // Bad names, a commit the hub lacks.
    for tag in ["", "+snap-5", "a..b", "refs/heads/snap-5", "--x"] {
        assert!(git.push_tag(&cache, &local(&bare), tag, &b0, None, PushOptions::default()).is_err(), "{tag:?}");
    }
    assert!(git.push_tag(&cache, &local(&bare), "snap-5", &"d".repeat(40), None, PushOptions::default()).is_err());
    // A repository with no_ai_attribution: no AI trailer in the message.
    let why = git.push_tag(&cache, &local(&bare), "snap-6", &a1, Some("Release\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"), PushOptions { no_ai_attribution: true }).unwrap_err();
    assert!(why.contains("message carries AI attribution") && why.contains("nothing was pushed"), "{why}");
    assert_eq!(tag_at("snap-6"), None);
    assert!(git.push_tag(&cache, &local(&bare), "snap-6", &a1, Some("Release six"), PushOptions { no_ai_attribution: true }).is_ok());
    // A deletion: leased to what it is at (its object, or the commit it names).
    let why = git.delete_tag(&cache, &local(&bare), "snap-3", Some(&a1)).unwrap_err();
    assert!(why.contains("lease mismatch"), "{why}");
    assert_eq!(git.delete_tag(&cache, &local(&bare), "snap-3", Some(&b0)).unwrap(), TagDeleted { old: Some(b0.clone()), deleted: true });
    assert_eq!(tag_at("snap-3"), None);
    assert!(git.delete_tag(&cache, &local(&bare), "snap-4", Some(&a1)).unwrap().deleted, "an annotated tag, leased at its commit");
    assert_eq!(git.delete_tag(&cache, &local(&bare), "snap-6", None).unwrap().old.map(|o| o != a1), Some(true), "its own object, unleased");
    assert_eq!(git.delete_tag(&cache, &local(&bare), "snap-3", None).unwrap(), TagDeleted { old: None, deleted: false });
    assert!(git.delete_tag(&cache, &local(&bare), "snap-3", Some(&b0)).unwrap_err().contains("no tag"));
    assert!(git.delete_tag(&cache, &local(&bare), "v1", Some(ZERO_OID)).is_err());
    assert_eq!(tag_at("v1").as_deref(), Some(b0.as_str()));
}

/// `git_fetch`'s landing refs: origin's remote-tracking ref moves as origin
/// does (forced), a tag the receiver holds is never moved.
#[test]
fn an_origin_ref_lands_on_a_remote_tracking_ref_or_a_tag_and_a_held_tag_never_moves() {
    let tmp = Dir::new("fetch-land");
    let (bare, dev, cache, b0, a1) = tagged_origin(&tmp);
    let git = Git::default();
    let repo = sandbox(&tmp, "recv", &bare);
    let deliver = |commit: &str, branch: &str, target: &str| -> Result<pill_git_handoff::Applied, String> {
        git.sync_cache(&cache, &local(&bare)).unwrap();
        let out = tmp.at(&unique_name("fetch-"));
        let base = git.bundle_commit(&cache, commit, branch, GIT_HANDOFF_BRIDGE_SINGLE_MOST, &out).unwrap();
        let (needs, _) = bundle_header(&out).unwrap();
        let checked = git.check_prerequisites(&repo, &base, &needs).unwrap();
        let pack = tmp.at(&unique_name("bridge-"));
        let plan = if checked.missing_prerequisites.is_empty() { None } else { Some(git.build_bridge_for(&cache, &checked.missing_prerequisites, Some(&base), &checked, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap()) };
        let sha = sha256_file(&out).unwrap();
        let bridge = plan.as_ref().map(|p| BridgeFiles { pack: &pack, sha256: &p.sha256, extra_packs: &[], new_shallow_roots: &p.new_shallow_roots, drop_shallow_roots: &p.drop_shallow_roots });
        git.apply(&ApplyRequest { folder: &repo, branch, bundle: &out, bundle_sha256: &sha, bridge, target_ref: target, expected_commit: commit, checkout: false, reads_only: true })
    };
    let landed = deliver(&a1, "pill-fetch/a", "refs/remotes/origin/feat/a").unwrap();
    assert_eq!(sh(&repo, &["rev-parse", "refs/remotes/origin/feat/a"]), a1);
    assert!(!landed.checked_out);
    assert_eq!(sh(&repo, &["merge-base", &a1, &b0]), b0, "bridged: the history between them holds");
    // Origin's feat/a rewritten: its remote-tracking ref follows.
    sh(&dev, &["commit", "-q", "--amend", "-m", "A1 rewritten"]);
    let rewrite = sh(&dev, &["rev-parse", "HEAD"]);
    sh(&dev, &["push", "-q", "--force", "origin", "feat/a"]);
    git.fetch_origin_ref(&cache, &local(&bare), Some("feat/a"), None).unwrap();
    deliver(&rewrite, "pill-fetch/b", "refs/remotes/origin/feat/a").unwrap();
    assert_eq!(sh(&repo, &["rev-parse", "refs/remotes/origin/feat/a"]), rewrite);
    // A tag lands; one held at another commit is never moved.
    deliver(&a1, "pill-fetch/c", "refs/tags/v2").unwrap();
    assert_eq!(sh(&repo, &["rev-parse", "refs/tags/v2^{commit}"]), a1);
    assert!(deliver(&rewrite, "pill-fetch/d", "refs/tags/v2").is_err());
    assert_eq!(sh(&repo, &["rev-parse", "refs/tags/v2^{commit}"]), a1);
}

/// A worker's fast-forward reads origin once (its default branch and the
/// branch's tip in one `ls-remote`), and a branch absent then is made
/// leased as absent: one made meanwhile, even at an ancestor, is refused
/// by origin rather than moved on and taken (#27605 M2, M11).
#[test]
fn a_branch_seen_absent_is_made_leased_as_absent_and_origin_is_read_once() {
    let tmp = Dir::new("fresh-branch");
    let (bare, dev, cache, b0, a1) = tagged_origin(&tmp);
    let git = Git::default();
    git.sync_cache(&cache, &local(&bare)).unwrap();
    assert_eq!(git.remote_branch_state(&cache, &local(&bare), "feat/a").unwrap(), (Some("main".to_owned()), Some(a1.clone())));
    assert_eq!(git.remote_branch_state(&cache, &local(&bare), "feat/new").unwrap(), (Some("main".to_owned()), None));
    assert!(git.remote_branch_state(&cache, &local(&tmp.at("nowhere.git")), "feat/a").unwrap_err().contains("default branch must be known"));
    // Absent when read, made meanwhile at an ancestor: refused, untouched.
    sh(&dev, &["push", "-q", "origin", &format!("{b0}:refs/heads/feat/new")]);
    let why = git.push_fast_forward_seen(&cache, &local(&bare), &a1, "feat/new", None, PushOptions::default()).unwrap_err();
    assert!(why.contains("made meanwhile"), "{why}");
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/feat/new"]), b0);
    // Absent and still absent: made.
    let made = git.push_fast_forward_seen(&cache, &local(&bare), &a1, "refs/heads/feat/newer", None, PushOptions::default()).unwrap();
    assert_eq!(made, Pushed { old: None, new: a1.clone(), pushed: true });
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/feat/newer"]), a1);
    // Seen at its tip: a fast-forward, unforced.
    let ff = git.push_fast_forward_seen(&cache, &local(&bare), &a1, "feat/new", Some(b0.clone()), PushOptions::default()).unwrap();
    assert_eq!(ff, Pushed { old: Some(b0.clone()), new: a1.clone(), pushed: true });
    // The plain fast-forward makes a branch leased as absent too.
    let plain = git.push_fast_forward(&cache, &local(&bare), &a1, "feat/plain").unwrap();
    assert_eq!(plain, Pushed { old: None, new: a1.clone(), pushed: true });
}

/// Origin whose `HEAD` is at a commit but names no branch (a detached
/// `HEAD`): its default branch cannot be known, so no replace, deletion
/// or worker's push goes ahead on a guess (#27605 M7). A branch deleted
/// is forgotten in the hub's cache, its `git_fetch` copy too (M12); and a
/// read fetches any branch origin lists (M3).
#[test]
fn a_detached_origin_head_refuses_what_needs_the_default_and_a_deleted_branch_is_forgotten() {
    let tmp = Dir::new("detached-head");
    let (bare, dev, cache, b0, a1) = tagged_origin(&tmp);
    let git = Git::default();
    sh(&dev, &["push", "-q", "origin", "feat/a:refs/heads/fix/gone", "feat/a:refs/heads/fix/gone2", "feat/a:refs/heads/wip/Feat", "feat/a:refs/heads/origin/x"]);
    git.sync_cache(&cache, &local(&bare)).unwrap();
    // A read takes `wip/Feat` and `origin/x`, which no write may name.
    for branch in ["wip/Feat", "origin/x"] {
        let got = git.fetch_origin_ref(&cache, &local(&bare), Some(branch), None).unwrap();
        assert_eq!((got.cache_ref, got.commit), (format!("refs/pill/origin/heads/{branch}"), a1.clone()), "{branch}");
    }
    // Deleted: the cache forgets its tracking ref and its fetched copy.
    let cached = |branch: &str| sh_ok(&cache, &["rev-parse", "--verify", "--quiet", &format!("refs/pill/origin/heads/{branch}")]);
    for branch in ["fix/gone", "fix/gone2"] {
        git.fetch_origin_ref(&cache, &local(&bare), Some(branch), None).unwrap();
        assert!(cached(branch), "{branch}");
    }
    assert!(git.delete_branch(&cache, &local(&bare), "fix/gone", None, true).unwrap().deleted);
    assert!(!cached("fix/gone") && !sh_ok(&cache, &["rev-parse", "--verify", "--quiet", "refs/remotes/origin/fix/gone"]));
    let done = git.delete_branches(&cache, &local(&bare), &[("fix/gone2".to_owned(), None)], true).unwrap();
    assert_eq!(done.deleted, [("fix/gone2".to_owned(), a1.clone())]);
    assert!(!cached("fix/gone2"));
    // HEAD detached at B0: no default branch, and every caller refuses.
    sh(&bare, &["update-ref", "--no-deref", "HEAD", &b0]);
    let refs = git.ls_remote(&cache, &local(&bare), false, false).unwrap();
    assert_eq!((refs.default_branch.as_deref(), refs.head.as_deref()), (None, Some(b0.as_str())));
    assert!(git.remote_default_branch(&cache, &local(&bare)).unwrap_err().contains("could not be determined"));
    assert!(git.remote_branch_state(&cache, &local(&bare), "feat/a").unwrap_err().contains("could not be determined"));
    assert!(git.delete_branch(&cache, &local(&bare), "feat/a", None, true).unwrap_err().contains("could not be determined"));
    let why = git.delete_branches(&cache, &local(&bare), &[("feat/a".to_owned(), None)], true).unwrap_err();
    assert!(why.contains("nothing was deleted") && why.contains("could not be determined"), "{why}");
    assert!(git.push_with_lease(&cache, &local(&bare), &b0, "feat/a", &a1, PushOptions::default()).unwrap_err().contains("could not be determined"));
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/feat/a"]), a1);
    // An empty repository (no HEAD commit) is no error, whether or not
    // its unborn HEAD is advertised.
    let empty = tmp.at("empty.git");
    init_bare(&empty);
    assert!(git.remote_default_branch(&tmp.at("empty-cache.git"), &local(&empty)).is_ok());
}

// --------------------------------------- a commit fetched by its id

/// The refs a fetch by a commit's id holds it by while it runs: none after.
fn fetch_refs(cache: &Path) -> String {
    sh(cache, &["for-each-ref", "refs/pill/fetch/"])
}

/// Origin forgets what none of its branches and tags reaches.
fn prune(bare: &Path) {
    sh(bare, &["reflog", "expire", "--expire=now", "--all"]);
    sh(bare, &["gc", "-q", "--prune=now"]);
}

/// A commit no branch is at, or none reaches any more, comes by its id, is
/// pinned while it is sent on, and leaves no ref of the fetch behind; the
/// next sync lets go of one a branch of origin's has.
#[test]
fn a_commit_is_fetched_by_its_id_whether_or_not_a_branch_is_at_it() {
    let tmp = Dir::new("fetch-commit");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    sh(&dev, &["checkout", "-q", "-b", "gone"]);
    let gone = commit_file(&dev, "gone.txt", "g\n", "G");
    sh(&dev, &["push", "-q", "origin", "gone"]);
    sh(&dev, &["push", "-q", "origin", "--delete", "gone"]);
    sh(&dev, &["checkout", "-q", "main"]);
    commit_file(&dev, "lib.txt", "past\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);

    for sha in [&b0, &gone] {
        assert_eq!(git.fetch_origin_commit(&cache, &remote, sha).unwrap(), *sha);
        assert!(git.has_connected_commit(&cache, sha));
        assert_eq!(fetch_refs(&cache), "");
    }
    assert_eq!(pinned(&cache), sorted(vec![b0.clone(), gone.clone()]));
    assert_eq!(sh(&cache, &["for-each-ref", "--format=%(refname)"]).lines().filter(|name| !name.starts_with("refs/pill/dropped/")).count(), 0, "nothing said to be a branch or tag of origin's");
    sh(&cache, &["gc", "-q", "--prune=now"]);
    assert!(git.has_connected_commit(&cache, &b0) && git.has_connected_commit(&cache, &gone), "kept by its pin alone");
    // Bundled for a receiver as any fetched commit is.
    assert_eq!(git.bundle_commit(&cache, &gone, "pill-fetch/gone", GIT_HANDOFF_BRIDGE_SINGLE_MOST, &tmp.at("gone.bundle")).unwrap(), b0);
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(pinned(&cache), std::slice::from_ref(&gone), "main has B0");
}

/// Git asks origin nothing of a commit held and reached here: origin is
/// asked all the same, so one it force-pushed away and pruned is refused,
/// and one it still has is given, whether or not it can leave files out.
#[test]
fn a_commit_the_cache_holds_is_given_only_while_origin_has_it() {
    let tmp = Dir::new("fetch-commit-held");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    sh(&dev, &["checkout", "-q", "-b", "feat"]);
    let old = commit_file(&dev, "f.txt", "old\n", "old");
    sh(&dev, &["push", "-q", "origin", "feat"]);
    git.sync_cache(&cache, &remote).unwrap();
    git.fetch_origin_ref(&cache, &remote, Some("feat"), None).unwrap();

    for filters in ["false", "true"] {
        sh(&bare, &["config", "uploadpack.allowFilter", filters]);
        for sha in [&old, &b0] {
            assert_eq!(git.fetch_origin_commit(&cache, &remote, sha).unwrap(), *sha, "allowFilter {filters}");
        }
        assert_eq!(fetch_refs(&cache), "");
    }
    // Nothing of asking origin is left in the cache: it is whole, and no
    // partial clone.
    assert!(fsck_full(&cache) && !sh(&cache, &["config", "--list", "--local"]).contains("promisor"));

    sh(&dev, &["commit", "-q", "--amend", "-m", "new"]);
    sh(&dev, &["push", "-q", "--force", "origin", "feat"]);
    prune(&bare);
    assert!(git.has_connected_commit(&cache, &old) && !git.has_commit(&bare, &old));
    for filters in ["false", "true"] {
        sh(&bare, &["config", "uploadpack.allowFilter", filters]);
        let why = git.fetch_origin_commit(&cache, &remote, &old).unwrap_err();
        assert!(why.starts_with(&format!("origin has no commit `{old}`")) && why.contains("name a `branch` or `tag` instead"), "allowFilter {filters}: {why}");
        assert_eq!(fetch_refs(&cache), "");
    }
    assert_eq!(git.fetch_origin_commit(&cache, &remote, &b0).unwrap(), b0, "what it still has is given");
}

/// A commit fetched again and again is kept by one pin, its newest: every
/// older one of its own goes, no other commit's does, and none goes before
/// the new one is there.
#[test]
fn a_commit_fetched_again_is_kept_by_its_newest_pin_alone() {
    let tmp = Dir::new("fetch-commit-again");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    let b1 = commit_file(&dev, "lib.txt", "past\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    for sha in [&b0, &b1] {
        git.fetch_origin_commit(&cache, &remote, sha).unwrap();
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let pin = |at: u64, sha: &str| format!("refs/pill/dropped/{at}-{sha}");
    let names = |sha: &str| sh(&cache, &["for-each-ref", "--format=%(refname)", &format!("refs/pill/dropped/*-{sha}")]);
    for at in [now - 300, now - 20] {
        sh(&cache, &["update-ref", &pin(at, &b0), &b0]);
    }
    sh(&cache, &["update-ref", &pin(now - 300, &b1), &b1]);
    let others = names(&b1);
    assert_eq!(others.lines().count(), 2);

    for _ in 0..2 {
        git.fetch_origin_commit(&cache, &remote, &b0).unwrap();
        let kept = names(&b0);
        let at: u64 = kept.strip_prefix("refs/pill/dropped/").and_then(|name| name.strip_suffix(&format!("-{b0}"))).and_then(|at| at.parse().ok()).unwrap_or_else(|| panic!("one alone: {kept}"));
        assert!(at >= now, "its newest: {kept}");
        assert_eq!(sh(&cache, &["rev-parse", &kept]), b0);
        assert_eq!(names(&b1), others, "another's are left");
    }
    // One made later than this call's (by another, or by a clock since set
    // back) is the one kept.
    let later = pin(now + 5_000, &b0);
    sh(&cache, &["update-ref", &later, &b0]);
    git.fetch_origin_commit(&cache, &remote, &b0).unwrap();
    assert_eq!(names(&b0), later);

    // The new one cannot be made, though the old could be let go of: what
    // was there stays, every one.
    sh(&cache, &["update-ref", &pin(now - 300, &b0), &b0]);
    let before = names(&b0);
    assert_eq!(before.lines().count(), 2);
    let makes_none = update_ref_git(&tmp, "makes-none", "refs/*", "echo 'fatal: out of luck' >&2; exit 128");
    let why = makes_none.fetch_origin_commit(&cache, &remote, &b0).unwrap_err();
    assert!(why.contains("git update-ref failed") && why.contains("out of luck"), "{why}");
    assert_eq!(names(&b0), before, "none goes before the new one is there");
    // Made, the older goes.
    git.fetch_origin_commit(&cache, &remote, &b0).unwrap();
    assert_eq!(names(&b0), later);
}

/// Cancelled as it lets go of a commit's older pins, that is let finish:
/// git ended there could leave the cache's `packed-refs.lock` behind.
#[test]
fn a_cancel_lets_the_older_pins_be_let_go_of() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let tmp = Dir::new("fetch-commit-cancel");
    let (bare, _dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    Git::default().fetch_origin_commit(&cache, &remote, &b0).unwrap();
    let old = format!("refs/pill/dropped/1-{b0}");
    sh(&cache, &["update-ref", &old, &b0]);
    sh(&cache, &["pack-refs", "--all", "--prune"]);

    let deleting = tmp.at("deleting");
    let cancel = Arc::new(AtomicBool::new(false));
    let git = update_ref_git(&tmp, "deletes-slowly", "--stdin", &format!(": > '{}'; sleep 1", deleting.display())).with_cancel(cancel.clone());
    std::thread::scope(|threads| {
        let fetching = threads.spawn(|| git.fetch_origin_commit(&cache, &remote, &b0));
        while !deleting.exists() && !fetching.is_finished() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        cancel.store(true, Ordering::Release);
        assert_eq!(fetching.join().unwrap().unwrap(), b0);
    });
    assert!(deleting.exists(), "cancelled as it let go of them");
    assert!(!sh_ok(&cache, &["rev-parse", "--verify", "--quiet", &old]), "let go of all the same");
    assert!(!cache.join("packed-refs.lock").exists());
}

/// One the cache holds with its history cut short is asked of origin, and
/// fetched again whole; or refused, where origin has it no more.
#[test]
fn a_commit_held_without_its_parent_is_fetched_again() {
    let tmp = Dir::new("fetch-commit-cut");
    let flaky = FlakyGit::new();
    let git = flaky.git();
    let (bare, dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    git.ensure_cache(&cache).unwrap();
    // The commit itself alone: neither its files nor its parent.
    let hold_cut = |sha: &str| {
        let raw = Command::new("git").args(["cat-file", "commit", sha]).current_dir(&dev).output().unwrap().stdout;
        std::fs::write(tmp.at("raw"), raw).unwrap();
        assert_eq!(sh(&cache, &["hash-object", "-t", "commit", "-w", "--literally", tmp.at("raw").to_str().unwrap()]), sha);
        assert!(git.has_commit(&cache, sha) && !git.has_connected_commit(&cache, sha));
    };
    hold_cut(&b0);
    assert_eq!(git.fetch_origin_commit(&cache, &remote, &b0).unwrap(), b0);
    assert!(git.has_connected_commit(&cache, &b0));
    assert_eq!((fetch_refs(&cache).as_str(), pinned(&cache)), ("", vec![b0.clone()]));

    // Force-pushed away on origin, and pruned there.
    sh(&dev, &["checkout", "-q", "-b", "feat"]);
    commit_file(&dev, "f.txt", "one\n", "F1");
    let old = commit_file(&dev, "f.txt", "two\n", "F2");
    sh(&dev, &["push", "-q", "origin", "feat"]);
    sh(&dev, &["push", "-q", "--force", "origin", "main:feat"]);
    prune(&bare);
    assert!(!git.has_commit(&bare, &old));
    hold_cut(&old);
    let before = flaky.args("fetch").lines().count();
    let why = git.fetch_origin_commit(&cache, &remote, &old).unwrap_err();
    assert!(why.starts_with(&format!("origin has no commit `{old}`")), "{why}");
    let args = flaky.args("fetch");
    let asked: Vec<&str> = args.lines().skip(before).collect();
    assert!(matches!(asked[..], [probe] if probe.contains("--depth=1") && probe.ends_with(&format!("+{old}:refs/pill/probe"))), "origin asked, once, and nothing fetched after it refused: {asked:?}");
    assert_eq!((fetch_refs(&cache).as_str(), pinned(&cache)), ("", vec![b0]), "nothing of it is pinned");
}

/// An annotated tag's own id is never peeled to its commit, nor a tree's or
/// a file's taken: refused, whether the cache holds it or not.
#[test]
fn what_is_no_commit_is_refused_by_its_id() {
    let tmp = Dir::new("fetch-commit-kind");
    let git = Git::default();
    let (bare, dev, cache, _b0, a1) = tagged_origin(&tmp);
    let remote = local(&bare);
    let ids = [("tag", "v2"), ("tree", "feat/a^{tree}"), ("blob", "feat/a:a.txt")].map(|(kind, rev)| (kind, sh(&dev, &["rev-parse", rev])));
    for held in [false, true] {
        for (kind, id) in &ids {
            assert_eq!(git.fetch_origin_commit(&cache, &remote, id).unwrap_err(), format!("origin's `{id}` is a {kind}, not a commit"), "held: {held}");
            assert_eq!((fetch_refs(&cache).as_str(), pinned(&cache).len()), ("", 0), "{kind}, held: {held}");
        }
        git.fetch_origin_ref(&cache, &remote, None, Some("v2")).unwrap();
    }
    assert_eq!(git.fetch_origin_commit(&cache, &remote, &a1).unwrap(), a1);
}

/// Origin's refusals are said for what they are, once; what fails for a
/// while is tried again; and no ref of the fetch outlives any of them.
#[test]
fn a_commit_origin_does_not_give_is_refused_at_once_and_said_why() {
    let tmp = Dir::new("fetch-commit-refused");
    let (bare, dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    let flaky = FlakyGit::new();
    let git = flaky.git();

    let none = "1".repeat(40);
    let missing = format!("origin has no commit `{none}` (or does not allow fetching raw commit hashes): name a `branch` or `tag` instead");
    assert_eq!(git.fetch_origin_commit(&cache, &remote, &none).unwrap_err(), missing);
    assert_eq!(flaky.tries("fetch"), 1, "never asked again");
    // An origin that gives only what it lists (protocol 0).
    sh(&dev, &["push", "-q", "origin", "main:refs/heads/kept"]);
    commit_file(&dev, "lib.txt", "past\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    sh(&dev, &["push", "-q", "origin", "--delete", "kept"]);
    sh(&cache, &["config", "protocol.version", "0"]);
    let unlisted = format!("origin does not allow fetching raw commit `{b0}`: name a `branch` or `tag` instead");
    assert_eq!(git.fetch_origin_commit(&cache, &remote, &b0).unwrap_err(), unlisted);
    assert_eq!(fetch_refs(&cache), "");
    sh(&cache, &["config", "--unset", "protocol.version"]);

    flaky.fail("fetch", 9, FORBIDDEN, false);
    let why = git.fetch_origin_commit(&cache, &remote, &b0).unwrap_err();
    assert!(why.starts_with(&format!("the hub could not fetch commit `{b0}` from ")) && why.contains("403"), "{why}");
    assert_eq!((flaky.tries("fetch"), fetch_refs(&cache).as_str()), (1, ""));
    // Landed, yet failed: its ref goes too.
    flaky.fail("fetch", 9, FORBIDDEN, true);
    git.fetch_origin_commit(&cache, &remote, &b0).unwrap_err();
    assert_eq!(fetch_refs(&cache), "");
    flaky.fail("fetch", 2, BUSY, false);
    assert_eq!(git.fetch_origin_commit(&cache, &remote, &b0).unwrap(), b0);
    assert_eq!(flaky.tries("fetch"), 3, "twice again");

    // The same of one the cache holds.
    git.sync_cache(&cache, &remote).unwrap();
    for (said, why) in [(format!("error: Server does not allow request for unadvertised object {b0}"), unlisted), (format!("fatal: remote error: upload-pack: not our ref {b0}"), missing.replace(&none, &b0))] {
        flaky.fail("fetch", 9, &said, false);
        assert_eq!(git.fetch_origin_commit(&cache, &remote, &b0).unwrap_err(), why);
        assert_eq!(flaky.tries("fetch"), 1, "{said}");
    }
    flaky.fail("fetch", 9, BUSY, false);
    assert!(git.fetch_origin_commit(&cache, &remote, &b0).unwrap_err().contains("503"), "held, and origin away: never given");
}

/// What is no full commit id is refused before git is run at all; a commit's
/// id asked for as a branch is told how to ask for it.
#[test]
fn only_a_full_commit_id_is_asked_of_origin() {
    let tmp = Dir::new("fetch-commit-names");
    let (bare, _dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    let never = Git::new(tmp.at("no-such-git"));
    for bad in ["", &b0[..12], &"A".repeat(40), &format!("{b0}0"), "--upload-pack=x", "refs/heads/main", &format!("+{b0}"), &format!("{}:x", &b0[..38])] {
        assert!(never.fetch_origin_commit(&cache, &remote, bad).unwrap_err().contains("not a full commit id"), "{bad}");
    }
    assert_eq!(never.fetch_origin_commit(&cache, &remote, &"0".repeat(40)).unwrap_err(), "the all-zero commit id names no commit");
    assert!(!cache.exists());

    let git = Git::default();
    assert_eq!(git.fetch_origin_ref(&cache, &remote, Some(&b0), None).unwrap_err(), format!("origin has no branch `{b0}` (to fetch a commit id directly, pass `commit` instead of `branch`)"));
    assert_eq!(git.fetch_origin_ref(&cache, &remote, Some(&b0[..12]), None).unwrap_err(), format!("origin has no branch `{}`", &b0[..12]));
    assert_eq!(git.fetch_origin_ref(&cache, &remote, None, Some(&b0)).unwrap_err(), format!("origin has no tag `{b0}`"));
}

// --------------------------------------- origin failing for a while

#[test]
fn a_failure_for_a_while_is_told_from_a_refusal() {
    use pill_git_handoff::is_transient_remote_error as transient;
    for said in [
        "fatal: unable to access 'https://github.com/acme/site.git/': The requested URL returned error: 500",
        "fatal: unable to access 'https://github.com/acme/site.git/': The requested URL returned error: 502",
        "error: RPC failed; HTTP 503 curl 22 The requested URL returned error: 503",
        "error: RPC failed; HTTP 504 curl 22 The requested URL returned error: 504 / fatal: expected flush after ref listing",
        "fatal: unable to access 'https://x.invalid/a.git/': The requested URL returned error: 408",
        "fatal: unable to access 'https://x.invalid/a.git/': The requested URL returned error: 429",
        "error: RPC failed; curl 56 GnuTLS recv error (-110): The TLS connection was non-properly terminated.",
        "error: RPC failed; curl 92 HTTP/2 stream 0 was not closed cleanly / fatal: early EOF",
        "fatal: the remote end hung up unexpectedly",
        "fatal: unable to access 'https://github.com/a/b/': Failed to connect to github.com port 443 after 3 ms: Connection refused",
        "fatal: unable to access 'https://github.com/a/b/': Could not resolve host: github.com",
        "fatal: unable to access 'https://github.com/a/b/': OpenSSL SSL_read: SSL_ERROR_SYSCALL, errno 0",
        "fatal: unable to access 'https://github.com/a/b/': Empty reply from server",
        "error: RPC failed; curl 18 transfer closed with outstanding read data remaining",
        "fatal: unable to access 'https://github.com/a/b/': Recv failure: Connection reset by peer",
        "fatal: unable to access 'https://github.com/a/b/': Operation timed out after 300000 milliseconds",
        "fatal: unable to access 'https://github.com/a/b/': Operation too slow. Less than 1000 bytes/sec transferred the last 15 seconds",
        "error: curl 28 the last 120 seconds",
        "fatal: unable to access 'https://github.com/a/b/': HTTP/2 stream 401 was not closed cleanly: CANCEL (err 8)",
        "fatal: unable to access 'https://github.com/a/b/': SSL connection timeout",
        "fatal: unable to access 'https://github.com/a/b/': TLS connect error: error:00000000:lib(0)::reason(0)",
        "fatal: unable to access 'https://github.com/a/b/': Server aborted the SSL handshake",
    ] {
        assert!(transient(said), "a failure for a while: {said}");
    }
    for said in [
        "fatal: unable to access 'https://github.com/a/b/': The requested URL returned error: 400",
        "fatal: unable to access 'https://github.com/a/b/': The requested URL returned error: 401",
        "fatal: unable to access 'https://github.com/a/b/': The requested URL returned error: 403",
        "fatal: unable to access 'https://github.com/a/b/': The requested URL returned error: 404",
        "error: RPC failed; HTTP 403 curl 22 The requested URL returned error: 403 / fatal: the remote end hung up unexpectedly",
        "remote: Invalid username or token. / fatal: Authentication failed for 'https://github.com/a/b/'",
        "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
        "remote: Repository not found. / fatal: repository 'https://github.com/a/b/' not found",
        "! [rejected] main -> main (non-fast-forward)",
        "! [rejected] main -> main (fetch first) / error: failed to push some refs",
        "! [remote rejected] main -> main (pre-receive hook declined)",
        "fatal: couldn't find remote ref refs/heads/gone",
        "fatal: remote error: upload-pack: not our ref 1111111111111111111111111111111111111111",
        "fatal: remote error: upload-pack: not our ref 1111111111111111111111111111111111111111 / fatal: the remote end hung up unexpectedly",
        "error: Server does not allow request for unadvertised object 1111111111111111111111111111111111111111",
        "remote: Permission to a/b.git denied to octo. / fatal: unable to access: The requested URL returned error: 503",
        "error: RPC failed; HTTP 403 curl 28 Operation too slow. Less than 1000 bytes/sec transferred the last 15 seconds",
        "fatal: unable to access 'https://github.com/a/b/': The requested URL returned error: 404 / HTTP/2 stream 3 was not closed cleanly",
        "fatal: Authentication failed for 'https://github.com/a/b/' / TLS connect error",
        "! [remote rejected] main -> main (pre-receive hook declined) / SSL connection timeout",
        "",
        "fatal: something else entirely",
    ] {
        assert!(!transient(said), "a refusal, or nothing to go on: {said}");
    }
}

/// GitHub answers its rate limits with a 403: a failure for a while, unless
/// any other word or status of a refusal comes with it.
#[test]
fn a_403_of_the_rate_limit_is_a_failure_for_a_while() {
    use pill_git_handoff::is_transient_remote_error as transient;
    for limit in ["API rate limit exceeded for user ID 1234567.", "You have exceeded a secondary rate limit."] {
        for code in ["The requested URL returned error: 403", "error: RPC failed; HTTP 403 curl 22 The requested URL returned error: 403"] {
            let said = format!("remote: {limit} / fatal: unable to access 'https://github.com/a/b/': {code}");
            assert!(transient(&said), "a failure for a while: {said}");
            for refusal in [
                "The requested URL returned error: 401",
                "The requested URL returned error: 404",
                "fatal: Authentication failed for 'https://github.com/a/b/'",
                "remote: Invalid username or token.",
                "remote: Invalid username or password.",
                "remote: Repository not found.",
                "remote: Permission to a/b.git denied to octo.",
                "remote: HTTP Basic: Access denied",
                "! [remote rejected] main -> main (pre-receive hook declined)",
            ] {
                let said = format!("{said} / {refusal}");
                assert!(!transient(&said), "a refusal: {said}");
            }
        }
    }
    // A 403 alone, or of a repository named for the limit: a refusal.
    for said in [
        "remote: Write access to repository not granted. / fatal: unable to access 'https://github.com/a/b/': The requested URL returned error: 403",
        "fatal: unable to access 'https://github.com/acme/api-rate-limit-exceeded/': The requested URL returned error: 403",
        "fatal: unable to access 'https://github.com/acme/secondary-rate-limit/': The requested URL returned error: 403",
    ] {
        assert!(!transient(said), "a refusal: {said}");
    }
}

/// A `git` that fails the first runs of a command it is told to (`fetch`,
/// `ls-remote`, `push`) saying what it is told, landing a push first when
/// told, and counts every run of each and keeps its arguments: the system's
/// git else. Told to hang first, those runs never answer, a helper of
/// theirs saying so (`<cmd>.survived`) if it is left running.
struct FlakyGit {
    dir: Dir,
}

impl FlakyGit {
    fn new() -> FlakyGit {
        let dir = Dir::new("flaky");
        let script = format!(
            r#"#!/bin/sh
state='{}'
cmd=
for arg in "$@"; do
  case "$arg" in fetch|ls-remote|push) cmd=$arg; break ;; esac
done
if [ -n "$cmd" ]; then
  printf '%s\n' "$*" >> "$state/$cmd.args"
  echo x >> "$state/$cmd.tries"
  hang=$(cat "$state/$cmd.hang" 2>/dev/null || echo 0)
  if [ "$hang" -gt 0 ]; then
    echo $((hang - 1)) > "$state/$cmd.hang"
    (sleep 4; echo x >> "$state/$cmd.survived"; sleep 60) &
    wait
  fi
  left=$(cat "$state/$cmd.fail" 2>/dev/null || echo 0)
  if [ "$left" -gt 0 ]; then
    echo $((left - 1)) > "$state/$cmd.fail"
    if [ -f "$state/$cmd.land" ]; then git "$@" >/dev/null 2>&1; fi
    said=$state/$cmd.said
    if [ "$left" -eq 1 ] && [ -f "$state/$cmd.last" ]; then said=$state/$cmd.last; fi
    grep '^!' "$said"
    grep -v '^!' "$said" >&2
    exit 128
  fi
fi
exec git "$@"
"#,
            dir.0.display()
        );
        let bin = dir.at("fake-git");
        std::fs::write(&bin, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        // Its `--version` is none of the counted commands: straight to git.
        settle(&bin);
        FlakyGit { dir }
    }

    fn git(&self) -> Git {
        Git::new(self.dir.at("fake-git")).with_retry_delays([std::time::Duration::from_millis(1); 3])
    }

    /// The next `times` runs of `cmd` fail saying `said`, a push's `!` lines
    /// on its output as `--porcelain` has them; landed first with `land`.
    fn fail(&self, cmd: &str, times: usize, said: &str, land: bool) {
        std::fs::write(self.dir.at(&format!("{cmd}.fail")), times.to_string()).unwrap();
        std::fs::write(self.dir.at(&format!("{cmd}.said")), said).unwrap();
        let landed = self.dir.at(&format!("{cmd}.land"));
        if land {
            std::fs::write(landed, "").unwrap();
        } else {
            let _ = std::fs::remove_file(landed);
        }
        for kept in ["tries", "last"] {
            let _ = std::fs::remove_file(self.dir.at(&format!("{cmd}.{kept}")));
        }
    }

    /// The last run of `cmd` that [`FlakyGit::fail`] has fail says `said`
    /// instead.
    fn last_says(&self, cmd: &str, said: &str) {
        std::fs::write(self.dir.at(&format!("{cmd}.last")), said).unwrap();
    }

    /// The next `times` runs of `cmd` never answer.
    fn hang(&self, cmd: &str, times: usize) {
        std::fs::write(self.dir.at(&format!("{cmd}.hang")), times.to_string()).unwrap();
        for kept in ["fail", "tries", "survived"] {
            let _ = std::fs::remove_file(self.dir.at(&format!("{cmd}.{kept}")));
        }
    }

    /// Whether every run of `cmd` that hung was ended with its helper: the
    /// helper would have said so by the end of this wait.
    fn all_ended(&self, cmd: &str) -> bool {
        std::thread::sleep(std::time::Duration::from_millis(4_500));
        !self.dir.at(&format!("{cmd}.survived")).exists()
    }

    fn args(&self, cmd: &str) -> String {
        std::fs::read_to_string(self.dir.at(&format!("{cmd}.args"))).unwrap_or_default()
    }

    fn tries(&self, cmd: &str) -> usize {
        std::fs::read_to_string(self.dir.at(&format!("{cmd}.tries"))).map(|t| t.lines().count()).unwrap_or(0)
    }
}

const BUSY: &str = "error: RPC failed; HTTP 503 curl 22 The requested URL returned error: 503\nfatal: expected flush after ref listing";
const FORBIDDEN: &str = "fatal: unable to access 'https://forge.invalid/a.git/': The requested URL returned error: 403";
const RATE_LIMITED: &str = "remote: API rate limit exceeded for user ID 1234567.\nfatal: unable to access 'https://forge.invalid/a.git/': The requested URL returned error: 403";

#[test]
fn a_read_of_origin_failing_for_a_while_is_tried_again_and_a_refusal_never() {
    let tmp = Dir::new("retry-read");
    let (bare, _dev, b0) = origin(&tmp);
    let cache = tmp.at("cache.git");
    let flaky = FlakyGit::new();
    let git = flaky.git();
    let remote = local(&bare);

    flaky.fail("fetch", 2, BUSY, false);
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(flaky.tries("fetch"), 3, "twice again");
    assert_eq!(sh(&cache, &["rev-parse", "refs/remotes/origin/main"]), b0);

    for (said, what) in [("fatal: unable to access 'x': The requested URL returned error: 408", "408"), ("fatal: unable to access 'x': The requested URL returned error: 429", "429"), ("fatal: the remote end hung up unexpectedly", "cut")] {
        flaky.fail("ls-remote", 1, said, false);
        assert_eq!(git.ls_remote(&cache, &remote, true, false).unwrap().default_branch.as_deref(), Some("main"), "{what}");
        assert_eq!(flaky.tries("ls-remote"), 2, "{what}");
    }
    flaky.fail("ls-remote", 1, BUSY, false);
    assert_eq!(git.remote_head(&cache, &remote, "main").unwrap().as_deref(), Some(b0.as_str()));
    assert_eq!(flaky.tries("ls-remote"), 2);
    flaky.fail("ls-remote", 1, BUSY, false);
    assert_eq!(git.remote_branch_state(&cache, &remote, "main").unwrap(), (Some("main".to_owned()), Some(b0.clone())));
    assert_eq!(flaky.tries("ls-remote"), 2);
    flaky.fail("fetch", 1, "error: RPC failed; HTTP 502 curl 22 The requested URL returned error: 502", false);
    assert_eq!(git.fetch_origin_ref(&cache, &remote, Some("main"), None).unwrap().commit, b0);
    assert_eq!(flaky.tries("fetch"), 2);

    // GitHub's rate limit, which it answers with a 403.
    flaky.fail("fetch", 1, RATE_LIMITED, false);
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(flaky.tries("fetch"), 2);

    // A refusal is said at once, never asked again.
    flaky.fail("fetch", 5, FORBIDDEN, false);
    let why = git.sync_cache(&cache, &remote).unwrap_err();
    assert!(why.contains("403"), "{why}");
    assert_eq!(flaky.tries("fetch"), 1);
    flaky.fail("ls-remote", 5, "fatal: Authentication failed for 'https://forge.invalid/a.git/'", false);
    assert!(git.ls_remote(&cache, &remote, true, false).is_err());
    assert_eq!(flaky.tries("ls-remote"), 1);
    flaky.fail("fetch", 5, "fatal: couldn't find remote ref refs/heads/gone", false);
    assert_eq!(git.fetch_origin_ref(&cache, &remote, Some("gone"), None).unwrap_err(), "origin has no branch `gone`");
    assert_eq!(flaky.tries("fetch"), 1);

    // Tried again as often as there are delays, and no more.
    flaky.fail("fetch", 9, BUSY, false);
    assert!(git.sync_cache(&cache, &remote).unwrap_err().contains("503"));
    assert_eq!(flaky.tries("fetch"), 4, "three delays: three tries again");
    flaky.fail("fetch", 9, BUSY, false);
    assert!(flaky.git().with_retry_delays(Vec::<std::time::Duration>::new()).sync_cache(&cache, &remote).is_err());
    assert_eq!(flaky.tries("fetch"), 1, "no delays: no try again");
    // Never a wait that would end past the budget.
    flaky.fail("fetch", 9, BUSY, false);
    let ms = std::time::Duration::from_millis;
    let started = std::time::Instant::now();
    assert!(flaky.git().with_retry_delays([ms(1), ms(5_000), ms(5_000)]).with_retry_budget(ms(2_000)).sync_cache(&cache, &remote).is_err());
    assert_eq!(flaky.tries("fetch"), 2, "the second wait would end past the budget");
    assert!(started.elapsed() < ms(4_000), "never waited on: {:?}", started.elapsed());
}

#[test]
fn a_fast_forward_is_tried_again_only_while_origin_fails_for_a_while_and_one_that_landed_is_taken() {
    let tmp = Dir::new("retry-push");
    let (bare, dev, b0) = origin(&tmp);
    let cache = tmp.at("cache.git");
    let flaky = FlakyGit::new();
    let git = flaky.git();
    let remote = local(&bare);
    git.sync_cache(&cache, &remote).unwrap();
    let take = |name: &str, commit: &str| {
        let bundle = tmp.at(&unique_name("b-"));
        sh(&dev, &["bundle", "create", "-q", bundle.to_str().unwrap(), &format!("{b0}..{name}")]);
        git.import_bundle(&cache, &bundle, name, &format!("refs/pill/in/{name}"), commit).unwrap();
    };
    sh(&dev, &["checkout", "-q", "-b", "feat/a"]);
    let c1 = commit_file(&dev, "a.txt", "a\n", "C1");
    take("feat/a", &c1);

    // Landed, then origin said 504: tried again, and taken as pushed.
    let landed = "error: RPC failed; HTTP 504 curl 22 The requested URL returned error: 504\nfatal: the remote end hung up unexpectedly";
    flaky.fail("push", 1, landed, true);
    let pushed = git.push_fast_forward_with(&cache, &remote, &c1, "main", PushOptions::default()).unwrap();
    assert_eq!((pushed.old.as_deref(), pushed.new.as_str(), pushed.pushed), (Some(b0.as_str()), c1.as_str(), true));
    assert_eq!(flaky.tries("push"), 2);
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), c1);
    // A branch origin did not have, landed before the 504: up to date by
    // the try again, whatever its lease, and taken as pushed.
    flaky.fail("push", 1, landed, true);
    let pushed = git.push_fast_forward_seen(&cache, &remote, &c1, "wip/feat-a", None, PushOptions::default()).unwrap();
    assert_eq!((pushed.old, pushed.pushed), (None, true));
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/wip/feat-a"]), c1);

    // Not landed, failing a while: tried again, pushed once.
    let c2 = commit_file(&dev, "a.txt", "a\nb\n", "C2");
    take("feat/a", &c2);
    flaky.fail("push", 2, BUSY, false);
    assert!(git.push_fast_forward_with(&cache, &remote, &c2, "main", PushOptions::default()).unwrap().pushed);
    assert_eq!(flaky.tries("push"), 3);
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), c2);

    // Refused: never tried again, whatever else it said.
    let c3 = commit_file(&dev, "a.txt", "a\nb\nc\n", "C3");
    take("feat/a", &c3);
    for (said, why) in [
        ("To x\n!\tc3:refs/heads/main\t[rejected] (fetch first)\nerror: failed to push some refs\nerror: RPC failed; HTTP 503", "not a fast-forward"),
        ("To x\n!\tc3:refs/heads/main\t[rejected] (non-fast-forward)", "not a fast-forward"),
        (FORBIDDEN, "403"),
        ("!\tc3:refs/heads/main\t[remote rejected] (pre-receive hook declined)", "origin refused the push to `main`: !\tc3:refs/heads/main\t[remote rejected] (pre-receive hook declined)"),
    ] {
        flaky.fail("push", 3, said, false);
        let refused = git.push_fast_forward_with(&cache, &remote, &c3, "main", PushOptions::default()).unwrap_err();
        assert!(refused.contains(why) && !refused.contains("may still have landed"), "{said}: {refused}");
        assert_eq!(flaky.tries("push"), 1, "{said}");
    }
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), c2, "nothing more went up");

    // Cut off too late to be tried again, or on every try, or where it is
    // never tried again (a replace, a tag): said to look on origin first.
    let looks = |why: String| assert!(why.starts_with("the push failed: ") && why.ends_with(" (it may still have landed: check origin with git_remote_refs before pushing again)"), "{why}");
    flaky.fail("push", 9, BUSY, false);
    looks(git.push_fast_forward_with(&cache, &remote, &c3, "main", PushOptions::default()).unwrap_err());
    assert_eq!(flaky.tries("push"), 4);
    flaky.fail("push", 9, BUSY, false);
    looks(git.push_with_lease(&cache, &remote, &c3, "wip/feat-a", &c1, PushOptions::default()).unwrap_err());
    looks(git.push_tag(&cache, &remote, "nightly-a", &c3, None, PushOptions::default()).unwrap_err());
    assert_eq!(flaky.tries("push"), 2);
    flaky.fail("push", 1, landed, true);
    looks(git.clone().with_retry_budget(std::time::Duration::ZERO).push_fast_forward_with(&cache, &remote, &c3, "main", PushOptions::default()).unwrap_err());
    assert_eq!(flaky.tries("push"), 1);
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), c3, "and it had landed");

    // A new branch whose first try, answered 504, landed only as the second
    // was at origin's lock: the second is told it was made meanwhile. Origin
    // read after says whose it is; not to be read, never "nothing was
    // pushed".
    let hint = " (it may still have landed: check origin with git_remote_refs before pushing again)";
    let raced = |name: &str| {
        flaky.fail("push", 2, landed, true);
        flaky.last_says("push", &format!("remote: error: cannot lock ref 'refs/heads/{name}': reference already exists\n!\tc3:refs/heads/{name}\t[remote rejected] (reference already exists)\nerror: failed to push some refs to 'x'"));
    };
    raced("wip/feat-b");
    assert!(git.push_fast_forward_seen(&cache, &remote, &c3, "wip/feat-b", None, PushOptions::default()).unwrap().pushed);
    assert_eq!(flaky.tries("push"), 2);
    raced("wip/feat-d");
    flaky.fail("ls-remote", 9, BUSY, false);
    let why = git.push_fast_forward_seen(&cache, &remote, &c3, "wip/feat-d", None, PushOptions::default()).unwrap_err();
    assert!(why.starts_with("origin has `wip/feat-d` now ") && why.contains("503") && why.ends_with(hint) && !why.contains("nothing was pushed"), "{why}");
    assert_eq!((flaky.tries("push"), flaky.tries("ls-remote")), (2, 4));
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/wip/feat-d"]), c3, "and it had landed");
    // Cut off on every try, and origin not to be read: said once.
    flaky.fail("push", 9, BUSY, false);
    flaky.fail("ls-remote", 9, BUSY, false);
    let why = git.push_fast_forward_seen(&cache, &remote, &c3, "wip/feat-c", None, PushOptions::default()).unwrap_err();
    assert_eq!(why.matches(hint).count(), 1, "{why}");
    looks(why);
    // Refused on its one try, the branch another's: nothing was pushed.
    flaky.fail("ls-remote", 0, "", false);
    flaky.fail("push", 0, "", false);
    let why = git.push_fast_forward_seen(&cache, &remote, &c3, "wip/feat-a", None, PushOptions::default()).unwrap_err();
    assert!(why.contains("was made meanwhile") && why.contains("nothing was pushed") && !why.contains("may still have landed"), "{why}");
    assert_eq!(flaky.tries("push"), 1);
}

/// An origin whose branches another moves as soon as a push lands on them.
#[cfg(unix)]
struct MovedOn {
    bare: PathBuf,
    /// The hub's cache, holding C1 and not C2.
    cache: PathBuf,
    /// Where `main` is.
    b0: String,
    /// The commit pushed, built on B0.
    c1: String,
    /// Another's, built on C1: on origin as `another`, and where a hook
    /// moves every `*/moved` a push lands on.
    c2: String,
}

#[cfg(unix)]
impl MovedOn {
    fn new(tmp: &Dir, git: &Git) -> MovedOn {
        use std::os::unix::fs::PermissionsExt;
        let (bare, dev, b0) = origin(tmp);
        let cache = tmp.at("cache.git");
        git.sync_cache(&cache, &local(&bare)).unwrap();
        sh(&dev, &["checkout", "-q", "-b", "feat/a"]);
        let c1 = commit_file(&dev, "a.txt", "a\n", "C1");
        let bundle = tmp.at("c1.bundle");
        sh(&dev, &["bundle", "create", "-q", bundle.to_str().unwrap(), &format!("{b0}..feat/a")]);
        git.import_bundle(&cache, &bundle, "feat/a", "refs/pill/in/feat/a", &c1).unwrap();
        let c2 = commit_file(&dev, "a.txt", "a\nb\n", "C2");
        sh(&dev, &["push", "-q", "origin", "feat/a:another"]);
        let hooks = bare.join("hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        let hook = hooks.join("post-receive");
        let script = format!("#!/bin/sh\nwhile read -r old new ref; do\n  echo \"$new $ref\" >> landed\n  case \"$ref\" in\n    */moved) git update-ref \"$ref\" {c2} ;;\n  esac\ndone\n");
        std::fs::write(&hook, script).unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        MovedOn { bare, cache, b0, c1, c2 }
    }

    /// Every push that landed, in order: `<commit> <ref>` a line.
    fn landed(&self) -> String {
        std::fs::read_to_string(self.bare.join("landed")).unwrap_or_default()
    }

    /// Puts origin's `branch` at `commit`, by no push.
    fn put(&self, branch: &str, commit: &str) {
        sh(&self.bare, &["update-ref", &format!("refs/heads/{branch}"), commit]);
    }
}

/// A new branch whose first try was cut off, and which is at another commit
/// (or gone) by the try again: whether that first try landed cannot be told
/// from where the branch is, so it is never told "nothing was pushed".
#[cfg(unix)]
#[test]
fn a_new_branch_cut_off_then_moved_by_another_is_never_told_nothing_was_pushed() {
    let tmp = Dir::new("landed-moved");
    let flaky = FlakyGit::new();
    let git = flaky.git();
    let at = MovedOn::new(&tmp, &git);
    let remote = local(&at.bare);
    let MovedOn { bare, cache, c1, c2, .. } = &at;

    let hint = " (it may still have landed: check origin with git_remote_refs before pushing again)";
    let landed = "error: RPC failed; HTTP 504 curl 22 The requested URL returned error: 504\nfatal: the remote end hung up unexpectedly";
    let unsure = |why: &str, name: &str| {
        assert!(why.starts_with(&format!("origin has `{name}` now (it was not there a moment ago), at {} and not {}: ", &c2[..12], &c1[..12])), "{why}");
        assert!(why.contains("an earlier try of this push was cut off") && !why.contains("nothing was pushed"), "{why}");
        assert_eq!(why.matches(hint).count(), 1, "{why}");
        assert!(why.ends_with(hint), "{why}");
    };
    // It landed, was cut off before origin could say so, and was moved on.
    flaky.fail("push", 1, landed, true);
    let why = git.push_fast_forward_seen(cache, &remote, c1, "wip/moved", None, PushOptions::default()).unwrap_err();
    assert_eq!(flaky.tries("push"), 2);
    assert_eq!(at.landed(), format!("{c1} refs/heads/wip/moved\n"), "the first try had landed, and it alone");
    assert_eq!(sh(bare, &["rev-parse", "refs/heads/wip/moved"]), *c2, "the other's move stands");
    unsure(&why, "wip/moved");

    // It did not land, and another made the branch: the same from here.
    flaky.fail("push", 1, BUSY, false);
    let why = git.push_fast_forward_seen(cache, &remote, c1, "another", None, PushOptions::default()).unwrap_err();
    assert_eq!(flaky.tries("push"), 2);
    unsure(&why, "another");

    // Made, then deleted again before origin was read.
    let gone = "error: failed to push some refs to 'x'\n!\tc1:refs/heads/wip/gone\t[rejected] (stale info)";
    flaky.fail("push", 2, BUSY, false);
    flaky.last_says("push", gone);
    let why = git.push_fast_forward_seen(cache, &remote, c1, "wip/gone", None, PushOptions::default()).unwrap_err();
    assert!(why.starts_with("origin had `wip/gone` a moment ago ") && why.ends_with(hint) && !why.contains("nothing was pushed"), "{why}");

    // Refused by a rule of origin's after a try that was cut off, the branch
    // still absent: none landed, and none is said to have.
    flaky.fail("push", 2, BUSY, false);
    flaky.last_says("push", "!\tc1:refs/heads/wip/ruled\t[remote rejected] (pre-receive hook declined)");
    let why = git.push_fast_forward_seen(cache, &remote, c1, "wip/ruled", None, PushOptions::default()).unwrap_err();
    assert!(why.starts_with("origin refused the push to `wip/ruled`: ") && !why.contains("may still have landed"), "{why}");
}

/// A push to a branch origin had, cut off on its first try and refused on
/// the next: told it may still have landed whenever the branch is no longer
/// where it was, and only then.
#[cfg(unix)]
#[test]
fn a_push_to_an_existing_branch_cut_off_then_refused_as_it_moved_is_told_it_may_have_landed() {
    let tmp = Dir::new("landed-moved-existing");
    let flaky = FlakyGit::new();
    let git = flaky.git();
    let at = MovedOn::new(&tmp, &git);
    let remote = local(&at.bare);
    let hint = " (it may still have landed: check origin with git_remote_refs before pushing again)";
    let landed = "error: RPC failed; HTTP 504 curl 22 The requested URL returned error: 504\nfatal: the remote end hung up unexpectedly";
    // Pushes C1 to `branch`, read at B0 a moment ago: why it was refused.
    let refused = |branch: &str, tries: usize| {
        let why = git.push_fast_forward_seen(&at.cache, &remote, &at.c1, branch, Some(at.b0.clone()), PushOptions::default()).unwrap_err();
        assert_eq!(flaky.tries("push"), tries, "{why}");
        why
    };
    let moved = |branch: &str| format!("origin refused the push as not a fast-forward (its `{branch}` moved): ");
    let unsure = |why: &str, starts: &str| {
        assert!(why.starts_with(starts) && why.ends_with(hint), "{why}");
        assert_eq!(why.matches(hint).count(), 1, "{why}");
    };

    // It landed, was cut off before origin could say so, and was moved on.
    at.put("wip/moved", &at.b0);
    flaky.fail("push", 1, landed, true);
    unsure(&refused("wip/moved", 2), &moved("wip/moved"));
    assert_eq!(at.landed(), format!("{} refs/heads/wip/moved\n", at.c1), "the first try had landed, and it alone");
    assert_eq!(sh(&at.bare, &["rev-parse", "refs/heads/wip/moved"]), at.c2, "the other's move stands");

    // It did not land, and another moved the branch: the same from here.
    flaky.fail("push", 1, BUSY, false);
    unsure(&refused("another", 2), &moved("another"));

    // Refused by a rule of origin's after a try that was cut off: unsure
    // where the branch moved, and not where it is still at B0.
    let ruled = |branch: &str| {
        flaky.fail("push", 2, BUSY, false);
        flaky.last_says("push", &format!("!\tc1:refs/heads/{branch}\t[remote rejected] (pre-receive hook declined)"));
        refused(branch, 2)
    };
    unsure(&ruled("another"), "origin refused the push to `another`: ");
    at.put("wip/ruled", &at.b0);
    let why = ruled("wip/ruled");
    assert!(why.starts_with("origin refused the push to `wip/ruled`: ") && !why.contains("may still have landed"), "{why}");

    // Refused on its one try, the branch moved: no try was cut off.
    flaky.fail("push", 0, "", false);
    let why = refused("another", 1);
    assert!(why.starts_with(&moved("another")) && !why.contains("may still have landed"), "{why}");
    assert_eq!(at.landed().lines().count(), 1, "nothing more went up");
}

/// A deletion cut off before origin could say what came of it may have
/// landed: said so, and never of one origin refused.
#[test]
fn a_deletion_cut_off_is_told_it_may_have_landed() {
    let tmp = Dir::new("cut-delete");
    let (bare, dev, b0) = origin(&tmp);
    let cache = tmp.at("cache.git");
    let flaky = FlakyGit::new();
    let (git, remote) = (flaky.git(), local(&bare));
    for name in ["heads/wip/a", "heads/wip/b", "heads/wip/c", "tags/nightly-a"] {
        sh(&dev, &["push", "-q", "origin", &format!("HEAD:refs/{name}")]);
    }
    git.sync_cache(&cache, &remote).unwrap();
    let hint = " (it may still have landed: check origin with git_remote_refs before deleting again)";
    let looks = |why: &str| assert!(why.starts_with("the deletion failed: ") && why.ends_with(hint) && why.matches(hint).count() == 1, "{why}");
    let batch = |names: &[&str]| names.iter().map(|name| ((*name).to_owned(), Some(b0.clone()))).collect::<Vec<_>>();

    flaky.fail("push", 3, BUSY, false);
    looks(&git.delete_branch(&cache, &remote, "wip/a", Some(&b0), false).unwrap_err());
    looks(&git.delete_tag(&cache, &remote, "nightly-a", None).unwrap_err());
    let done = git.delete_branches(&cache, &remote, &batch(&["wip/a", "wip/b"]), false).unwrap();
    assert!(done.deleted.is_empty() && done.failed.len() == 2, "{:?}", done.failed);
    done.failed.iter().for_each(|(_, why)| looks(why));
    assert_eq!(flaky.tries("push"), 3, "never tried again");

    // Cut off once sent: git says so of each ref. Another refused is not.
    let unsaid = "!\t:refs/heads/wip/a\t[remote failure] (remote failed to report status)";
    flaky.fail("push", 1, unsaid, true);
    looks(&git.delete_branch(&cache, &remote, "wip/a", Some(&b0), false).unwrap_err());
    assert!(git.remote_head(&cache, &remote, "wip/a").unwrap().is_none(), "and it had landed");
    flaky.fail("push", 1, "!\t:refs/heads/wip/b\t[remote failure] (remote failed to report status)\n!\t:refs/heads/wip/c\t[remote rejected] (hook declined)", false);
    let done = git.delete_branches(&cache, &remote, &batch(&["wip/b", "wip/c"]), false).unwrap();
    let why = |name: &str| done.failed.iter().find(|(branch, _)| branch == name).map(|(_, why)| why.clone()).unwrap();
    looks(&why("wip/b"));
    assert!(why("wip/c").starts_with("origin refused the deletion of `wip/c`") && !why("wip/c").contains("landed"), "{}", why("wip/c"));

    flaky.fail("push", 1, FORBIDDEN, false);
    let why = git.delete_branch(&cache, &remote, "wip/b", Some(&b0), false).unwrap_err();
    assert!(why.contains("403") && !why.contains("landed"), "{why}");
}

/// Curl is told to give a stalled listing of refs up, and never a fetch or
/// a push: origin may be quiet for minutes as it packs or runs its hooks.
#[test]
fn a_stalled_listing_is_given_up_and_a_quiet_transfer_never() {
    let tmp = Dir::new("stall-args");
    let (bare, _dev, b0) = origin(&tmp);
    let cache = tmp.at("cache.git");
    let flaky = FlakyGit::new();
    let (git, remote) = (flaky.git(), local(&bare));
    git.sync_cache(&cache, &remote).unwrap();
    git.fetch_origin_ref(&cache, &remote, Some("main"), None).unwrap();
    git.ls_remote(&cache, &remote, true, true).unwrap();
    git.remote_head(&cache, &remote, "main").unwrap();
    git.push_fast_forward_seen(&cache, &remote, &b0, "wip/feat-a", None, PushOptions::default()).unwrap();
    git.delete_branch(&cache, &remote, "wip/feat-a", Some(&b0), false).unwrap();
    for (cmd, least) in [("ls-remote", 2), ("fetch", 2), ("push", 2)] {
        let ran = flaky.args(cmd);
        assert!(ran.lines().count() >= least, "{cmd}: {ran}");
        for line in ran.lines() {
            if cmd == "ls-remote" {
                assert!(line.contains("-c http.lowSpeedLimit=1000 -c http.lowSpeedTime=15 "), "{line}");
            } else {
                assert!(!line.to_ascii_lowercase().contains("lowspeed"), "{line}");
            }
        }
    }
}

/// A listing that never answers is ended at its own wait, its helpers too,
/// and asked again; with every try hung, all of them end by the whole wait,
/// the last one cut to what was left of it.
#[test]
fn a_read_of_origin_that_hangs_is_tried_again_within_its_whole_wait() {
    let ms = std::time::Duration::from_millis;
    let tmp = Dir::new("hang-read");
    let (bare, _dev, _b0) = origin(&tmp);
    let cache = tmp.at("cache.git");
    let flaky = FlakyGit::new();
    let (git, remote) = (flaky.git(), local(&bare));
    git.ensure_cache(&cache).unwrap();

    flaky.hang("ls-remote", 1);
    let refs = git.clone().with_wait(ms(3_000)).with_total_wait(ms(40_000)).ls_remote(&cache, &remote, true, false).unwrap();
    assert_eq!(refs.default_branch.as_deref(), Some("main"));
    assert_eq!(flaky.tries("ls-remote"), 2, "hung once, answered once");

    flaky.hang("ls-remote", 9);
    let started = std::time::Instant::now();
    // 3 s left after the first try: two to spare for a second to be begun.
    let why = git.clone().with_wait(ms(4_000)).with_total_wait(ms(7_000)).ls_remote(&cache, &remote, true, false).unwrap_err();
    assert!(started.elapsed() >= ms(6_900), "{:?}", started.elapsed());
    assert_eq!(flaky.tries("ls-remote"), 2, "no third with nothing left");
    let given: f64 = why.strip_prefix("git ls-remote took longer than ").and_then(|rest| rest.split(' ').next()).and_then(|secs| secs.parse().ok()).unwrap_or_else(|| panic!("{why}"));
    assert!(given <= 3.0 && why.contains("(tried 2 times in "), "the second try cut to what was left: {why}");

    // Too little left for another: none begun. One wait past the whole: cut.
    for (wait, total) in [(1_000, 1_900), (60_000, 1_000)] {
        flaky.hang("ls-remote", 9);
        let started = std::time::Instant::now();
        let why = git.clone().with_wait(ms(wait)).with_total_wait(ms(total)).ls_remote(&cache, &remote, true, false).unwrap_err();
        assert_eq!(why, "git ls-remote took longer than 1 s");
        assert_eq!(flaky.tries("ls-remote"), 1);
        assert!(started.elapsed() < ms(total + 1_500), "{:?}", started.elapsed());
    }

    // The retry budget holds with no whole wait: none past it.
    flaky.hang("ls-remote", 9);
    assert!(git.clone().with_wait(ms(1_000)).with_retry_budget(ms(500)).ls_remote(&cache, &remote, true, false).is_err());
    assert_eq!(flaky.tries("ls-remote"), 1);
    assert!(flaky.all_ended("ls-remote"), "no helper of a run ended for its time is left");
}

/// A push or a deletion that ran out of its time may have landed: said so,
/// never sent again.
#[test]
fn a_push_or_deletion_that_hangs_is_never_tried_again() {
    let ms = std::time::Duration::from_millis;
    let tmp = Dir::new("hang-push");
    let (bare, dev, b0) = origin(&tmp);
    let cache = tmp.at("cache.git");
    let flaky = FlakyGit::new();
    let (git, remote) = (flaky.git(), local(&bare));
    sh(&dev, &["push", "-q", "origin", "HEAD:refs/heads/wip/old", "HEAD:refs/tags/nightly-a"]);
    let c1 = commit_file(&dev, "a.txt", "a\n", "C1");
    sh(&dev, &["push", "-q", "origin", "HEAD:refs/heads/wip/c1"]);
    git.sync_cache(&cache, &remote).unwrap();
    let git = git.with_wait(ms(3_000)).with_total_wait(ms(30_000));

    let pushing = "git push took longer than 3 s (it may still have landed: check origin with git_remote_refs before pushing again)";
    let deleting = "git push took longer than 3 s (it may still have landed: check origin with git_remote_refs before deleting again)";

    flaky.hang("push", 1);
    let why = git.push_fast_forward_seen(&cache, &remote, &c1, "main", Some(b0.clone()), PushOptions::default()).unwrap_err();
    assert_eq!(why, pushing);
    assert_eq!(flaky.tries("push"), 1);
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), b0);

    flaky.hang("push", 1);
    let why = git.delete_branch(&cache, &remote, "wip/old", Some(&b0), false).unwrap_err();
    assert_eq!(why, deleting);
    assert_eq!(flaky.tries("push"), 1);
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/wip/old"]), b0);

    // The others that send one push, each once.
    flaky.hang("push", 4);
    assert_eq!(git.push_with_lease(&cache, &remote, &c1, "wip/old", &b0, PushOptions::default()).unwrap_err(), pushing);
    assert_eq!(git.push_tag(&cache, &remote, "nightly-b", &c1, None, PushOptions::default()).unwrap_err(), pushing);
    assert_eq!(git.delete_tag(&cache, &remote, "nightly-a", None).unwrap_err(), deleting);
    assert_eq!(git.delete_branches(&cache, &remote, &[("wip/old".to_owned(), Some(b0.clone()))], false).unwrap_err(), deleting);
    assert_eq!(flaky.tries("push"), 4);
}

/// A cancel ends the git it runs with its helpers, or the wait before a
/// try again, and starts nothing more; the cache is made all the same.
#[test]
fn a_cancel_ends_what_git_runs_and_starts_nothing_more() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let ms = std::time::Duration::from_millis;
    let tmp = Dir::new("cancel");
    let (bare, _dev, _b0) = origin(&tmp);
    let cache = tmp.at("cache.git");
    let flaky = FlakyGit::new();
    let remote = local(&bare);

    // Cancelled before it began.
    let git = flaky.git().with_cancel(Arc::new(AtomicBool::new(true)));
    assert_eq!(git.ls_remote(&cache, &remote, true, false).unwrap_err(), "git ls-remote was cancelled");
    assert_eq!(flaky.tries("ls-remote"), 0);
    assert!(cache.join("HEAD").is_file() && cache.join("objects").is_dir(), "the cache is never left half made");

    // Cancelled once it runs, or as it waits to try again.
    let cancelled_after_one_try = |git: Git| {
        let cancel = Arc::new(AtomicBool::new(false));
        let git = git.with_cancel(cancel.clone());
        std::thread::scope(|threads| {
            let reading = threads.spawn(|| git.ls_remote(&cache, &remote, true, false).map(|_| ()));
            while flaky.tries("ls-remote") == 0 {
                std::thread::sleep(ms(5));
            }
            std::thread::sleep(ms(300));
            let at = std::time::Instant::now();
            cancel.store(true, Ordering::Release);
            assert_eq!(reading.join().unwrap().unwrap_err(), "git ls-remote was cancelled");
            assert!(at.elapsed() < ms(2_000), "at once: {:?}", at.elapsed());
        });
        assert_eq!(flaky.tries("ls-remote"), 1, "never tried again");
    };
    flaky.fail("ls-remote", 9, BUSY, false);
    cancelled_after_one_try(flaky.git().with_retry_delays([ms(30_000)]));
    flaky.hang("ls-remote", 9);
    cancelled_after_one_try(flaky.git());
    assert!(flaky.all_ended("ls-remote"), "its helper is ended with it");

    // Never cancelled: as without.
    flaky.hang("ls-remote", 0);
    assert!(flaky.git().with_cancel(Arc::default()).ls_remote(&cache, &remote, true, false).is_ok());
}

// ----------------------- what a deepened shallow checkout holds already

/// An origin whose `main` went on past a sandbox cut one deep.
struct Deepened {
    bare: PathBuf,
    /// The sandbox's checkout.
    repo: PathBuf,
    /// Its one boundary commit.
    boundary: String,
    /// `origin/main` as it fetched it last, ten commits above.
    fetched: String,
    /// origin's `main` now, two commits above that.
    tip: String,
}

/// A sandbox cloned one deep at B0 that fetched `main` ten commits on: its
/// boundary stayed at B0, and origin's `main` went on by two more.
fn deepened(tmp: &Dir) -> Deepened {
    let (bare, _, boundary) = origin(tmp);
    let repo = sandbox(tmp, "deepened", &bare);
    let fetched = grow_main(&bare, 10);
    sh(&repo, &["fetch", "-q", "origin"]);
    assert_eq!(shallow_of(&repo), std::slice::from_ref(&boundary), "a fetch never moves the boundary");
    let tip = grow_main(&bare, 2);
    Deepened { bare, repo, boundary, fetched, tip }
}

/// A handoff of one commit on origin's `main`, whose `main` is its base.
fn handoff_on_main(git: &Git, tmp: &Dir, bare: &Path, branch: &str) -> (pill_proto::wire::GitExportInfo, PathBuf) {
    let publisher = full_clone(tmp, &format!("pub-{branch}"), bare);
    sh(&publisher, &["checkout", "-q", "-b", branch]);
    commit_file(&publisher, &format!("{branch}.txt"), "theirs\n", "H1");
    let bundle = tmp.at(&format!("{branch}.bundle"));
    (export(git, &publisher, Some(branch), &bundle), bundle)
}

/// Cuts a bridge to `targets` for `receiver` in one pack: its plan, and
/// where the pack is.
fn cut(git: &Git, tmp: &Dir, cache: &Path, targets: &[String], base: Option<&str>, receiver: &BaseCheck, most: usize) -> Result<(BridgePlan, PathBuf), String> {
    let pack = tmp.at(&unique_name("cut-"));
    git.build_bridge_for(cache, targets, base, receiver, most, GIT_HANDOFF_BRIDGE_MOST, &pack).map(|plan| (plan, pack))
}

/// Installs a handoff over the bridge `plan` cut.
fn apply_over(git: &Git, repo: &Path, info: &pill_proto::wire::GitExportInfo, bundle: &Path, plan: &BridgePlan, pack: &Path) -> Result<pill_git_handoff::Applied, String> {
    let bridge = BridgeFiles { pack, sha256: &plan.sha256, extra_packs: &[], new_shallow_roots: &plan.new_shallow_roots, drop_shallow_roots: &plan.drop_shallow_roots };
    git.apply(&ApplyRequest { folder: repo, branch: &info.branch, bundle, bundle_sha256: &info.bundle_sha256, bridge: Some(bridge), target_ref: &format!("refs/pill/handoffs/{}", info.branch), expected_commit: &info.commit, checkout: false, reads_only: true })
}

/// A shallow checkout is bridged from what it holds above its boundary, not
/// from the boundary: with its HEAD a commit of its own the hub never saw,
/// from the `origin/main` it fetched.
#[test]
fn a_deepened_shallow_checkout_is_bridged_from_the_origin_main_it_holds() {
    let tmp = Dir::new("deepened-known");
    let git = Git::default();
    let d = deepened(&tmp);
    sh(&d.repo, &["checkout", "-q", "-b", "work", "origin/main"]);
    let own = commit_file(&d.repo, "mine.txt", "mine\n", "never pushed");
    let (info, bundle) = handoff_on_main(&git, &tmp, &d.bare, "theirs");
    assert_eq!(info.base_commit, d.tip);

    let checked = check(&git, &d.repo, &d.tip);
    assert!(checked.is_shallow && !checked.has_base, "{checked:?}");
    assert_eq!((checked.head_commit.as_deref(), &checked.known_commits[0]), (Some(own.as_str()), &d.fetched), "where HEAD meets origin, first: {checked:?}");

    // Twelve commits above its boundary, two past what it holds.
    let cache = tmp.at("cache.git");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &d.bare, &d.repo, &info, &bundle, 5).unwrap();
    let plan = plan.expect("bridged");
    assert!(got.bridged && !plan.ancestor, "{plan:?}");
    assert_eq!(plan.commits, 2, "{plan:?}");
    assert!(plan.new_shallow_roots.is_empty() && plan.drop_shallow_roots.is_empty(), "{plan:?}");
    assert_eq!(shallow_of(&d.repo), std::slice::from_ref(&d.boundary), "its boundary is as it was");
    assert!(whole(&d.repo) && fsck_full(&d.repo));
    assert_eq!(sh(&d.repo, &["merge-base", &own, &info.commit]), d.fetched, "joined to its own work");

    // The pack carries the two and nothing the checkout holds: neither a
    // commit nor a file of `origin/main`.
    let (_, pack) = cut(&git, &tmp, &cache, std::slice::from_ref(&d.tip), Some(&d.tip), &checked, 5).unwrap();
    assert!(pack_holds(&tmp, &pack, &d.tip));
    let readme = sh(&d.repo, &["rev-parse", &format!("{}:README.md", d.fetched)]);
    let grown = sh(&d.repo, &["rev-parse", &format!("{}:grown.txt", d.fetched)]);
    for held in [&d.fetched, &readme, &grown] {
        assert!(!pack_holds(&tmp, &pack, held), "{held}");
    }

    // A node from before, that says no such commit: nothing it holds is
    // known but its boundary, twelve commits back.
    let before = BaseCheck { known_commits: Vec::new(), ..checked };
    assert_eq!(cut(&git, &tmp, &cache, std::slice::from_ref(&d.tip), Some(&d.tip), &before, BRIDGE_COMMITS_MOST).unwrap().0.commits, 12);
}

/// A linked worktree shares its main checkout's boundary: one at a newer
/// commit is bridged from its own HEAD, told by a node from before that
/// says no known commits too.
#[test]
fn a_linked_worktree_past_an_old_boundary_is_bridged_from_its_head() {
    for legacy in [true, false] {
        let tmp = Dir::new("deepened-worktree");
        let git = Git::default();
        let d = deepened(&tmp);
        let tree = tmp.at("tree");
        sh(&d.repo, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap(), &d.fetched]);
        let (info, bundle) = handoff_on_main(&git, &tmp, &d.bare, "theirs");
        let mut checked = check(&git, &tree, &d.tip);
        assert_eq!((checked.head_commit.as_deref(), checked.shallow_roots.as_slice()), (Some(d.fetched.as_str()), std::slice::from_ref(&d.boundary)));
        if legacy {
            checked.known_commits.clear();
        }
        let cache = tmp.at("cache.git");
        git.sync_cache(&cache, &local(&d.bare)).unwrap();
        let (plan, pack) = cut(&git, &tmp, &cache, std::slice::from_ref(&d.tip), Some(&d.tip), &checked, 5).unwrap();
        assert_eq!((plan.commits, plan.new_shallow_roots.len(), plan.drop_shallow_roots.len()), (2, 0, 0), "legacy {legacy}: {plan:?}");
        assert!(apply_over(&git, &tree, &info, &bundle, &plan, &pack).unwrap().bridged);
        assert_eq!(shallow_of(&d.repo), std::slice::from_ref(&d.boundary));
        assert!(whole(&d.repo));
        assert_eq!(sh(&tree, &["merge-base", "HEAD", &info.commit]), d.fetched);
        // The main checkout, still at the boundary, reaches as far by its
        // own `origin/main`.
        let main = check(&git, &d.repo, &d.tip);
        assert_eq!(main.head_commit.as_deref(), Some(d.boundary.as_str()));
        assert!(main.known_commits.contains(&d.fetched), "{main:?}");
    }
}

/// What lies below the boundary is never taken as held, though what the
/// checkout holds reaches it in the hub's cache: a merge of an old commit
/// there has that commit brought alone and stays joined to the checkout's
/// history, or, with no room for it, is cut off itself. Either lands.
#[test]
fn a_merge_parent_below_the_boundary_is_brought_and_never_read_as_held() {
    let tmp = Dir::new("deepened-below");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    // `old`, three commits beside main: a sandbox holds its tip alone.
    sh(&dev, &["checkout", "-q", "-b", "old"]);
    commit_file(&dev, "old.txt", "o0\n", "O0");
    let below = commit_file(&dev, "old.txt", "o1\n", "O1");
    let old_tip = commit_file(&dev, "old.txt", "o1\no2\n", "O2");
    sh(&dev, &["push", "-q", "origin", "old"]);
    sh(&dev, &["checkout", "-q", "main"]);
    let sandboxes: Vec<PathBuf> = ["roomy", "tight"].iter().map(|name| sandbox(&tmp, name, &bare)).collect();
    let m1 = commit_file(&dev, "main.txt", "m1\n", "M1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    for repo in &sandboxes {
        sh(repo, &["fetch", "-q", "origin", "main:refs/remotes/origin/main"]);
        sh(repo, &["fetch", "-q", "--depth=1", "origin", "old:refs/remotes/origin/old"]);
        sh(repo, &["checkout", "-q", "-b", "work", "origin/main"]);
        assert_eq!(shallow_of(repo), sorted(vec![b0.clone(), old_tip.clone()]));
        assert!(!sh_ok(repo, &["cat-file", "-e", &below]), "it lacks what lies below its boundary");
    }
    // main merges O1, below the boundary at O2, and goes on.
    sh(&dev, &["merge", "-q", "--no-ff", "-m", "M", &below]);
    let merge = sh(&dev, &["rev-parse", "HEAD"]);
    let tip = commit_file(&dev, "main.txt", "m1\nm2\n", "M2");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let (info, bundle) = handoff_on_main(&git, &tmp, &bare, "theirs");
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    for (repo, most) in sandboxes.iter().zip([3, 2]) {
        let checked = check(&git, repo, &tip);
        assert!(checked.known_commits.contains(&old_tip) && checked.known_commits.contains(&m1), "{checked:?}");
        assert!(git.is_ancestor(&cache, &below, &old_tip), "what it holds reaches O1 in the cache");
        let (_, plan) = fetch_within(&git, &tmp, &cache, &bare, repo, &info, &bundle, most).unwrap();
        let plan = plan.unwrap();
        let (cut_at, joined) = if most == 3 { (&below, true) } else { (&merge, false) };
        assert_eq!((plan.commits, plan.new_shallow_roots.as_slice()), (most, std::slice::from_ref(cut_at)), "{plan:?}");
        assert!(plan.drop_shallow_roots.is_empty(), "{plan:?}");
        assert!(whole(repo) && fsck_full(repo));
        assert_eq!(sh(repo, &["show", &format!("{tip}:old.txt")]), "o1");
        assert_eq!(sh_ok(repo, &["merge-base", "HEAD", &info.commit]), joined);
    }
}

/// A branch forked below the boundary and merged past it is carried down to
/// its fork alone, never all the history under that.
#[test]
fn a_merged_branch_forked_below_the_boundary_is_carried_to_its_fork_alone() {
    let tmp = Dir::new("deepened-fork");
    let git = Git::default();
    let (bare, dev, fork) = origin(&tmp);
    sh(&dev, &["checkout", "-q", "-b", "feat"]);
    let f1 = commit_file(&dev, "feat.txt", "f1\n", "F1");
    commit_file(&dev, "feat.txt", "f1\nf2\n", "F2");
    let boundary = grow_main(&bare, 10);
    let repo = sandbox(&tmp, "repo", &bare);
    let fetched = grow_main(&bare, 10);
    sh(&repo, &["fetch", "-q", "origin"]);
    sh(&repo, &["checkout", "-q", "-b", "work", "origin/main"]);
    sh(&dev, &["checkout", "-q", "main"]);
    sh(&dev, &["pull", "-q", "--ff-only", "origin", "main"]);
    sh(&dev, &["merge", "-q", "--no-ff", "-m", "M", "feat"]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    let (info, bundle) = handoff_on_main(&git, &tmp, &bare, "theirs");
    // The merge, F1 and F2: the twelve below the fork and boundary are not
    // counted.
    let (_, plan) = fetch_within(&git, &tmp, &tmp.at("cache.git"), &bare, &repo, &info, &bundle, 3).unwrap();
    let plan = plan.unwrap();
    assert_eq!((plan.commits, plan.new_shallow_roots.as_slice()), (3, std::slice::from_ref(&f1)), "{plan:?}");
    assert_eq!(shallow_of(&repo), sorted(vec![boundary, f1]));
    assert!(!sh_ok(&repo, &["cat-file", "-e", &fork]));
    assert!(whole(&repo) && fsck_full(&repo));
    assert_eq!(sh(&repo, &["merge-base", "HEAD", &info.commit]), fetched);
}

/// What a checkout says it holds is counted on only while its account holds
/// together: with as many boundary commits as it may name (more may be left
/// unsaid), or a known commit that reaches the very one it lacks, it is
/// bridged from its boundary as before.
#[test]
fn known_commits_are_not_counted_on_with_a_capped_boundary_or_against_what_is_lacked() {
    let tmp = Dir::new("deepened-doubt");
    let git = Git::default();
    let d = deepened(&tmp);
    let (info, bundle) = handoff_on_main(&git, &tmp, &d.bare, "theirs");
    let checked = check(&git, &d.repo, &d.tip);
    let past = grow_main(&d.bare, 1);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&d.bare)).unwrap();
    let most = pill_proto::wire::GIT_HANDOFF_SHALLOW_ROOTS_MOST;
    let with_roots = |n: usize| BaseCheck { shallow_roots: checked.shallow_roots.iter().cloned().chain((0..).map(|i| format!("{i:040x}"))).take(n).collect(), ..checked.clone() };
    let knows = |known: &[&String]| BaseCheck { known_commits: known.iter().map(|sha| (*sha).clone()).collect(), ..checked.clone() };
    let targets = std::slice::from_ref(&d.tip);
    for (receiver, commits, why) in [
        (with_roots(most - 1), 2, "roots the hub never saw bound nothing it knows"),
        (with_roots(most), 12, "more may be unsaid"),
        (knows(&[&d.fetched, &d.tip]), 2, "the commit it lacks is no anchor, the other still is"),
        (knows(&[&d.fetched, &past]), 12, "one above the commit it lacks says its history is damaged"),
    ] {
        let (plan, _) = cut(&git, &tmp, &cache, targets, Some(&d.tip), &receiver, BRIDGE_COMMITS_MOST).unwrap();
        assert_eq!((plan.commits, plan.new_shallow_roots.len(), plan.drop_shallow_roots.len()), (commits, 0, 0), "{why}: {plan:?}");
    }
    // Cut from the boundary, it lands over what the checkout holds.
    let (plan, pack) = cut(&git, &tmp, &cache, targets, Some(&d.tip), &with_roots(most), BRIDGE_COMMITS_MOST).unwrap();
    assert!(apply_over(&git, &d.repo, &info, &bundle, &plan, &pack).unwrap().bridged);
    assert_eq!(shallow_of(&d.repo), std::slice::from_ref(&d.boundary));
    assert!(whole(&d.repo));
}

/// `main` in `bare` gone on by a merge of each of `others` in turn, whose
/// tree is the one `main` had: its tip.
#[cfg(unix)]
fn merge_each(tmp: &Dir, bare: &Path, others: &[String]) -> String {
    let mut tip = sh(bare, &["rev-parse", "refs/heads/main"]);
    let tree = sh(bare, &["rev-parse", "refs/heads/main^{tree}"]);
    let mut at: u64 = sh(bare, &["log", "-1", "--format=%ct", "refs/heads/main"]).parse().unwrap();
    let body = tmp.at("merge");
    for other in others {
        at += 1;
        std::fs::write(&body, format!("tree {tree}\nparent {tip}\nparent {other}\nauthor T <t@pill.invalid> {at} +0000\ncommitter T <t@pill.invalid> {at} +0000\n\nmerge\n")).unwrap();
        tip = sh(bare, &["hash-object", "-t", "commit", "-w", body.to_str().unwrap()]);
    }
    sh(bare, &["update-ref", "refs/heads/main", &tip]);
    tip
}

/// However many merges reach below the boundary, and however far apart, the
/// walks a bridge takes through the receiver's view of its history (each as
/// long as that history, with no commit-graph) do not grow with them, nor
/// for a base past the most, which comes alone.
#[cfg(unix)]
#[test]
fn a_bridge_over_many_merges_below_the_boundary_takes_a_few_walks_alone() {
    let tmp = Dir::new("deepened-walks");
    let git = Git::default();
    let (bare, _, _) = origin(&tmp);
    let boundary = grow_main(&bare, 60);
    let repo = sandbox(&tmp, "repo", &bare);
    // Six commits below the boundary, ten apart: further than any bridge
    // below carries.
    let old: Vec<String> = (0..6).map(|i| sh(&bare, &["rev-parse", &format!("{boundary}~{}", 5 + 10 * i)])).collect();
    let tip = merge_each(&tmp, &bare, &old);
    let (info, bundle) = handoff_on_main(&git, &tmp, &bare, "theirs");
    assert_eq!(info.base_commit, tip);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let checked = check(&git, &repo, &tip);
    let (counted, log) = logging_git(&tmp);
    let walks = |most: usize| {
        let _ = std::fs::remove_file(&log);
        let made = cut(&counted, &tmp, &cache, std::slice::from_ref(&tip), Some(&tip), &checked, most);
        let walks = std::fs::read_to_string(&log).unwrap().lines().filter(|line| line.contains("--shallow-file ") && line.contains(" rev-list ")).count();
        (made, walks)
    };
    // What it lacks, the merges' other parents, and those parents' own.
    let (made, took) = walks(12);
    let (plan, pack) = made.unwrap();
    assert_eq!((plan.commits, sorted(plan.new_shallow_roots.clone())), (12, sorted(old.clone())), "{plan:?}");
    assert!(took <= 3, "{took} walks");
    // Room for some of those parents, and for none: each merge is cut off.
    for most in [8, 6] {
        let (made, took) = walks(most);
        let plan = made.unwrap().0;
        assert_eq!((plan.commits, plan.new_shallow_roots.len()), (6, 6), "{plan:?}");
        assert!(took <= 2, "{took} walks within {most}");
    }
    // Nor room for the merges themselves: the last alone, joined to nothing.
    let (made, took) = walks(5);
    let far = made.unwrap().0;
    assert_eq!((far.commits, far.new_shallow_roots.as_slice(), far.unjoined), (1, std::slice::from_ref(&tip), Some(UnjoinedBridge::Behind)), "{far:?}");
    assert!(took <= 2, "{took} walks for a base alone");

    assert!(apply_over(&git, &repo, &info, &bundle, &plan, &pack).unwrap().bridged);
    assert!(whole(&repo) && fsck_full(&repo));
    assert_eq!(sh(&repo, &["merge-base", "HEAD", &info.commit]), boundary);
}

/// A shallow checkout that fetched nothing since is joined to origin's tip
/// while what it truly lacks is within the most; one past it, the tip comes
/// alone, and is said to be ahead.
#[test]
fn a_stale_shallow_checkout_past_the_most_gets_the_tip_alone() {
    let tmp = Dir::new("deepened-stale");
    let git = Git::default();
    let (bare, _, _) = origin(&tmp);
    let stale = sandbox(&tmp, "stale", &bare);
    let tip = grow_main(&bare, 12);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let checked = check(&git, &stale, &tip);
    let within = |most: usize| cut(&git, &tmp, &cache, std::slice::from_ref(&tip), Some(&tip), &checked, most).unwrap().0;
    let plan = within(12);
    assert_eq!((plan.commits, plan.new_shallow_roots.len(), plan.unjoined), (12, 0, None), "{plan:?}");
    for most in [11, 5] {
        let plan = within(most);
        assert_eq!((plan.commits, plan.new_shallow_roots.as_slice(), plan.unjoined), (1, std::slice::from_ref(&tip), Some(UnjoinedBridge::Behind)), "{plan:?}");
    }
}

/// A shallow checkout says no commit it cannot walk: a remote-tracking ref
/// left on one whose tree is gone is passed over, the others said.
#[test]
fn a_shallow_checkout_never_says_a_damaged_ref_is_known() {
    let tmp = Dir::new("deepened-damaged");
    let git = Git::default();
    let d = deepened(&tmp);
    let body = tmp.at("commit");
    std::fs::write(&body, format!("tree {}\nparent {}\nauthor T <t@pill.invalid> 1 +0000\ncommitter T <t@pill.invalid> 1 +0000\n\nno tree\n", "f".repeat(40), d.fetched)).unwrap();
    let damaged = sh(&d.repo, &["hash-object", "-t", "commit", "-w", body.to_str().unwrap()]);
    std::fs::write(d.repo.join(".git/refs/remotes/origin/damaged"), format!("{damaged}\n")).unwrap();
    assert!(sh(&d.repo, &["for-each-ref", "refs/remotes/origin/"]).contains(&damaged));
    let known = check(&git, &d.repo, &d.tip).known_commits;
    assert!(known.contains(&d.fetched) && !known.contains(&damaged), "{known:?}");
}

/// What a node from before did not say is judged missing by the hub: a
/// commit a known one reaches above the boundary is held, one below it
/// never, and nothing by a known commit when the boundary may be unsaid.
/// And the hub's cache knows all of a shallow receiver only with its known
/// commits.
#[test]
fn a_shallow_receivers_known_commits_are_judged_above_its_boundary_alone() {
    let tmp = Dir::new("deepened-infer");
    let git = Git::default();
    let d = deepened(&tmp);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&d.bare)).unwrap();
    let above = sh(&cache, &["rev-parse", &format!("{}~3", d.fetched)]);
    let below = sh(&cache, &["rev-parse", &format!("{}~1", d.boundary)]);
    let needs = vec![d.tip.clone(), above.clone(), below.clone()];
    let mut receiver = shallow_check(None, &[&d.boundary]);
    let missing = |receiver: &BaseCheck| git.infer_missing_prerequisites(&cache, &needs, &d.tip, false, receiver).unwrap();
    assert_eq!(missing(&receiver), needs, "nothing anchors it");
    receiver.known_commits = vec![d.fetched.clone()];
    assert_eq!(missing(&receiver), vec![d.tip.clone(), below.clone()]);
    assert!(git.cache_knows_all_of(&cache, &receiver));
    receiver.shallow_roots.extend((1..pill_proto::wire::GIT_HANDOFF_SHALLOW_ROOTS_MOST).map(|i| format!("{i:040x}")));
    assert_eq!(missing(&receiver), needs, "more of its boundary may be unsaid");
    let ahead = BaseCheck { known_commits: vec![d.fetched.clone(), "a".repeat(40)], ..shallow_check(None, &[&d.boundary]) };
    assert!(git.cache_knows_receiver(&cache, &ahead) && !git.cache_knows_all_of(&cache, &ahead), "a sync may bring what it holds");
}

/// Unshallowing past the most, what a known commit reaches is left out only
/// while the account holds together: the base it says it lacks, asked for
/// or not, is no commit a known one may reach above the boundary.
#[test]
fn an_unshallow_window_counts_on_no_commit_that_reaches_the_base_it_lacks() {
    let tmp = Dir::new("deepened-unshallow");
    let git = Git::default();
    let d = deepened(&tmp);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&d.bare)).unwrap();
    let under = sh(&cache, &["rev-parse", &format!("{}~3", d.fetched)]);
    let receiver = BaseCheck { known_commits: vec![d.fetched.clone()], ..shallow_check(None, &[&d.boundary]) };
    let unseen = "a".repeat(40);
    for (base, commits, why) in [
        (None, 3, "the two past what it fetched, and the one below its boundary"),
        (Some(unseen.as_str()), 3, "a base the hub never saw says nothing of what it knows"),
        (Some(under.as_str()), 5, "a base it lacks, under what it says it holds: the most, from the tip down"),
    ] {
        let plan = git.build_unshallow_bridge_from(&cache, std::slice::from_ref(&d.tip), &receiver, base, 5, GIT_HANDOFF_BRIDGE_MOST, &tmp.at("window.pack")).unwrap();
        assert_eq!(plan.commits, commits, "{why}: {plan:?}");
    }
}

/// Nor is anything judged held by its HEAD, by the base it holds or by a
/// known commit while its boundary may be unsaid: with none of it said, or
/// with as much as may be, a commit any of them reaches in the hub's whole
/// history may lie below a boundary commit left out.
#[test]
fn nothing_is_judged_held_past_a_boundary_that_may_be_unsaid() {
    let tmp = Dir::new("deepened-unsaid");
    let git = Git::default();
    let d = deepened(&tmp);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&d.bare)).unwrap();
    let at = |back: usize| sh(&cache, &["rev-parse", &format!("{}~{back}", d.fetched)]);
    let most = pill_proto::wire::GIT_HANDOFF_SHALLOW_ROOTS_MOST;
    // `said` boundary commits in all, the first its own, the others none
    // the hub knows.
    let said = |said: usize| -> Vec<String> { std::iter::once(d.boundary.clone()).chain((1..).map(|i| format!("{i:040x}"))).take(said).collect() };
    let base = at(1);
    let anchored = [
        ("its HEAD", false, BaseCheck { head_commit: Some(d.fetched.clone()), ..shallow_check(None, &[]) }),
        ("its base", true, BaseCheck { has_base: true, ..shallow_check(None, &[]) }),
        ("a known commit", false, BaseCheck { known_commits: vec![d.fetched.clone()], ..shallow_check(None, &[]) }),
    ];
    for (by, has_base, receiver) in anchored {
        // The base is the tip it lacks, or the one it holds.
        let base = if has_base { &base } else { &d.tip };
        // Above the boundary commit it did say, and below it.
        let (above, below) = (at(7), at(11));
        let needs = vec![above.clone(), below.clone()];
        let missing = |shallow_roots: Vec<String>| git.infer_missing_prerequisites(&cache, &needs, base, has_base, &BaseCheck { shallow_roots, ..receiver.clone() }).unwrap();
        assert_eq!(missing(said(1)), std::slice::from_ref(&below), "held by {by}, its boundary said");
        assert_eq!(missing(said(most - 1)), std::slice::from_ref(&below), "held by {by}, fewer said than may be");
        assert_eq!(missing(said(most)), needs, "by {by}: more may be unsaid, one between the two");
        assert_eq!(missing(Vec::new()), needs, "by {by}: none said");
        assert_eq!(missing(vec!["1".repeat(40)]), needs, "by {by}: none the hub knows");
    }
}

// ------------------------------------------- what the hub's cache holds

fn shallow_check(head: Option<&str>, roots: &[&str]) -> BaseCheck {
    BaseCheck { is_shallow: true, head_commit: head.map(str::to_owned), shallow_roots: roots.iter().map(|r| (*r).to_owned()).collect(), ..BaseCheck::default() }
}

fn full_check(head: Option<&str>, known: &[&str]) -> BaseCheck {
    BaseCheck { is_shallow: false, has_base: false, head_commit: head.map(str::to_owned), known_commits: known.iter().map(|r| (*r).to_owned()).collect(), ..BaseCheck::default() }
}

#[test]
fn the_cache_stands_in_for_origin_only_when_it_holds_what_a_bridge_is_cut_from() {
    let tmp = Dir::new("warm");
    let (bare, dev, b0) = origin(&tmp);
    let git = Git::default();
    let cache = tmp.at("cache.git");
    let targets = vec![b0.clone()];
    // No cache at all.
    assert!(!git.cache_holds_bridge_inputs_for(&cache, &targets, Some(&b0), &shallow_check(None, &[])));
    assert!(!git.cache_can_build_bridge_for(&cache, &targets, Some(&b0), &shallow_check(None, &[])));
    git.sync_cache(&cache, &local(&bare)).unwrap();
    // origin moves on past what the cache holds; a sandbox cloned now.
    let b1 = commit_file(&dev, "other.txt", "b1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let late = sandbox(&tmp, "late", &bare);
    let checked = check(&git, &late, &b0);
    assert_eq!(checked.shallow_roots, vec![b1.clone()]);

    // A shallow receiver whose boundary the cache holds, or a new one with
    // none: warm.
    for receiver in [shallow_check(Some(&b0), &[&b0]), shallow_check(None, &[])] {
        assert!(git.cache_holds_bridge_inputs_for(&cache, &targets, Some(&b0), &receiver), "{receiver:?}");
        assert!(git.cache_can_build_bridge_for(&cache, &targets, Some(&b0), &receiver), "{receiver:?}");
    }
    // A boundary the cache never held: not warm, but a bridge can still be
    // cut from it when origin is away.
    assert!(!git.cache_holds_bridge_inputs_for(&cache, &targets, Some(&b0), &checked));
    assert!(git.cache_can_build_bridge_for(&cache, &targets, Some(&b0), &checked));
    // A target or base the cache lacks: neither.
    for (targets, base) in [(vec![b1.clone()], Some(b0.as_str())), (targets.clone(), Some(b1.as_str())), (Vec::new(), Some(b0.as_str())), (vec!["zz".into()], None)] {
        assert!(!git.cache_holds_bridge_inputs_for(&cache, &targets, base, &shallow_check(None, &[])), "{targets:?} {base:?}");
        assert!(!git.cache_can_build_bridge_for(&cache, &targets, base, &shallow_check(None, &[])), "{targets:?} {base:?}");
    }
    // A full receiver: only one that shares a commit with the cache, by its
    // HEAD or a known commit; never one blind (FULL_UNKNOWN stands).
    for receiver in [full_check(Some(&b0), &[]), full_check(Some(&"a".repeat(40)), &[&b1, &b0])] {
        assert!(git.cache_holds_bridge_inputs_for(&cache, &targets, Some(&b0), &receiver), "{receiver:?}");
        assert!(git.cache_can_build_bridge_for(&cache, &targets, Some(&b0), &receiver), "{receiver:?}");
    }
    for receiver in [full_check(None, &[]), full_check(Some(&b1), &[&b1]), full_check(Some("not-a-sha"), &["nope"])] {
        assert!(!git.cache_holds_bridge_inputs_for(&cache, &targets, Some(&b0), &receiver), "{receiver:?}");
        assert!(!git.cache_can_build_bridge_for(&cache, &targets, Some(&b0), &receiver), "{receiver:?}");
    }
    // All origin could tell of a receiver: its boundary, each commit it
    // shares with origin and its HEAD, one the cache lacks telling nothing
    // of whether origin has it.
    let shares = |receiver: BaseCheck, known: &[&String]| BaseCheck { known_commits: known.iter().map(|sha| (*sha).clone()).collect(), ..receiver };
    for (receiver, all) in [
        (full_check(Some(&b0), &[&b0]), true),
        (full_check(None, &[&b0]), true),
        (full_check(Some(&b0), &[&b0, &b1]), false),
        (full_check(Some(&b1), &[&b0]), false),
        (shallow_check(Some(&b0), &[&b0]), true),
        (shallow_check(None, &[]), true),
        (shallow_check(Some(&b0), &[&b1]), false),
        (shallow_check(Some(&b1), &[&b0]), false),
        (shares(shallow_check(Some(&b0), &[&b0]), &[&b0]), true),
        (shares(shallow_check(Some(&b0), &[&b0]), &[&b1]), false),
    ] {
        assert_eq!(git.cache_knows_all_of(&cache, &receiver), all, "{receiver:?}");
    }
    // What can be cut from it is a bridge indeed: the drifted sandbox gets
    // the base as a root of its own.
    let pack = tmp.at("warm-pack");
    let plan = git.build_bridge_for(&cache, &targets, Some(&b0), &checked, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap();
    assert_eq!(plan.new_shallow_roots, vec![b0]);
}

/// Commits `name` in `repo` at `when` (seconds), author and committer.
fn commit_at(repo: &Path, name: &str, body: &str, message: &str, when: i64) -> String {
    std::fs::write(repo.join(name), body).unwrap();
    sh(repo, &["add", "--", name]);
    let date = format!("@{when} +0000");
    let out = Command::new("git")
        .args(["-c", "user.name=Pill Test", "-c", "user.email=test@pill.invalid", "-c", "commit.gpgsign=false"])
        .args(NO_UPKEEP)
        .args(["commit", "-q", "-m", message])
        .current_dir(repo)
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    sh(repo, &["rev-parse", "HEAD"])
}

#[test]
fn the_cache_says_origins_default_branch_and_the_newest_commit_it_held_of_a_branch() {
    let tmp = Dir::new("cached");
    let (bare, dev, b0) = origin(&tmp);
    let git = Git::default();
    let remote = local(&bare);
    let cache = tmp.at("cache.git");
    assert_eq!(git.cached_default_branch(&cache), None, "no cache");
    assert_eq!(git.cached_branch_commit(&cache, "main").unwrap(), None, "no cache");
    assert!(git.cached_branch_commit(&cache, "-bad").is_err());

    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(git.cached_default_branch(&cache), None, "never heard from origin");
    assert_eq!(git.cached_branch_commit(&cache, "main").unwrap(), Some(("refs/heads/main".to_owned(), b0.clone())));
    assert_eq!(git.cached_branch_commit(&cache, "gone").unwrap(), None);
    git.ls_remote(&cache, &remote, false, false).unwrap();
    assert_eq!(git.cached_default_branch(&cache).as_deref(), Some("main"));
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(git.cached_default_branch(&cache).as_deref(), Some("main"), "a sync's prune keeps it");
    // Origin's default moves: so does the cache's, when next read.
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/trunk"]);
    sh(&dev, &["push", "-q", "origin", "main:trunk"]);
    git.remote_branch_state(&cache, &remote, "trunk").unwrap();
    assert_eq!(git.cached_default_branch(&cache).as_deref(), Some("trunk"));
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);

    // A git_fetch copy built on the synced one: it wins; then a sync past
    // it: that one does.
    let b1 = commit_at(&dev, "x.txt", "1\n", "B1", 1_800_000_000);
    sh(&dev, &["push", "-q", "origin", "main"]);
    git.fetch_origin_ref(&cache, &remote, Some("main"), None).unwrap();
    assert_eq!(git.cached_branch_commit(&cache, "main").unwrap().unwrap().1, b1);
    let b2 = commit_at(&dev, "x.txt", "2\n", "B2", 1_800_000_100);
    sh(&dev, &["push", "-q", "origin", "main"]);
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(git.cached_branch_commit(&cache, "main").unwrap().unwrap().1, b2);

    // Origin rewritten since the sync: neither built on the other; the later
    // committed wins, the git_fetch copy on a tie. The next sync lets go of
    // the copy, and its own wins.
    for (fetched_at, synced_at, wins_fetched) in [(1_800_000_500, 1_800_000_400, true), (1_800_000_600, 1_800_000_700, false), (1_800_000_800, 1_800_000_800, true)] {
        sh(&dev, &["reset", "-q", "--hard", &b2]);
        let synced = commit_at(&dev, "z.txt", &format!("{synced_at}\n"), "S", synced_at);
        sh(&dev, &["push", "-q", "-f", "origin", "main"]);
        git.sync_cache(&cache, &remote).unwrap();
        assert_eq!(git.cached_branch_commit(&cache, "main").unwrap().unwrap().1, synced);
        sh(&dev, &["reset", "-q", "--hard", &b2]);
        let fetched = commit_at(&dev, "y.txt", &format!("{fetched_at}\n"), "F", fetched_at);
        sh(&dev, &["push", "-q", "-f", "origin", "main"]);
        git.fetch_origin_ref(&cache, &remote, Some("main"), None).unwrap();
        assert_eq!(sh(&cache, &["rev-parse", "refs/pill/origin/heads/main"]), fetched);
        assert_eq!(sh(&cache, &["rev-parse", "refs/remotes/origin/main"]), synced);
        let want = if wins_fetched { &fetched } else { &synced };
        assert_eq!(&git.cached_branch_commit(&cache, "main").unwrap().unwrap().1, want, "{fetched_at} vs {synced_at}");
    }
}

// ------------------------------------- bundles from a repository with a bitmap

/// What a branch's tip takes from below its parent: a file it brings back
/// changed a little (stored as a delta against the old copy), or one it
/// reverts to exactly what it was.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Below {
    Delta,
    Revert,
}

/// The reachability bitmap a repository is repacked with.
#[derive(Clone, Copy, Debug)]
enum Bitmap {
    Pack,
    Midx,
}

/// Origin's `main` at P3, P2, P1, and `feat/bitmap` one commit, TIP, past
/// P1, taking from P3 what P1 lacks ([`Below`]). The object TIP takes from
/// below P1 is `from_p3`; its own copy (at `path`) `tip_object`.
struct BelowHistory {
    bare: PathBuf,
    path: &'static str,
    p1: String,
    tip: String,
    from_p3: String,
    tip_object: String,
}

/// A text of `lines` numbered lines, each its own.
fn many_lines(lines: usize) -> String {
    (0..lines).map(|i| format!("line {i}: {:016x}\n", (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))).collect()
}

fn below_history(tmp: &Dir, below: Below) -> BelowHistory {
    let (bare, dev, _b0) = origin(tmp);
    let path = match below {
        Below::Delta => "big.txt",
        Below::Revert => "keep.txt",
    };
    let (from_p3, tip_object, p1, tip) = match below {
        Below::Delta => {
            let p3 = commit_file(&dev, "big.txt", &many_lines(3000), "P3");
            sh(&dev, &["rm", "-q", "big.txt"]);
            sh(&dev, &["commit", "-q", "-m", "P2"]);
            let p1 = commit_file(&dev, "lib.txt", "one\nTWO\nthree\n", "P1");
            sh(&dev, &["push", "-q", "origin", "main"]);
            sh(&dev, &["checkout", "-q", "-b", "feat/bitmap"]);
            // Smaller than P3's copy, so a repack stores it as a delta on it.
            let text: String = many_lines(3000).lines().take(2900).map(|l| if l.starts_with("line 100:") { "changed\n".to_owned() } else { format!("{l}\n") }).collect();
            let tip = commit_file(&dev, "big.txt", &text, "TIP");
            (sh(&dev, &["rev-parse", &format!("{p3}:big.txt")]), sh(&dev, &["rev-parse", &format!("{tip}:big.txt")]), p1, tip)
        }
        Below::Revert => {
            let p3 = commit_file(&dev, "keep.txt", &"A content\n".repeat(50), "P3");
            commit_file(&dev, "other.txt", "p2\n", "P2");
            let p1 = commit_file(&dev, "keep.txt", "B content\n", "P1");
            sh(&dev, &["push", "-q", "origin", "main"]);
            sh(&dev, &["checkout", "-q", "-b", "feat/bitmap"]);
            let tip = commit_file(&dev, "keep.txt", &"A content\n".repeat(50), "TIP");
            (sh(&dev, &["rev-parse", &format!("{p3}:keep.txt")]), sh(&dev, &["rev-parse", &format!("{tip}:keep.txt")]), p1, tip)
        }
    };
    sh(&dev, &["push", "-q", "origin", "feat/bitmap"]);
    let in_p1 = sh(&dev, &["ls-tree", "-r", "-t", "--full-tree", &p1]);
    assert!(!in_p1.contains(&from_p3), "P1 never holds what TIP takes from P3: {in_p1}");
    match below {
        Below::Delta => assert_ne!(tip_object, from_p3),
        Below::Revert => assert_eq!(tip_object, from_p3, "TIP reverts to P3's very blob"),
    }
    BelowHistory { bare, path, p1, tip, from_p3, tip_object }
}

/// Repacks `repo` (a bare cache or a checkout) into one pack, every delta
/// found afresh, with a reachability bitmap of `kind`. False when this git
/// writes no multi-pack-index bitmap.
fn repack_with_bitmap(repo: &Path, kind: Bitmap) -> bool {
    match kind {
        Bitmap::Pack => {
            sh(repo, &["repack", "-q", "-a", "-d", "-f", "-b"]);
        }
        Bitmap::Midx => {
            sh(repo, &["-c", "repack.writeBitmaps=false", "repack", "-q", "-a", "-d", "-f"]);
            if !sh_ok(repo, &["multi-pack-index", "write", "--bitmap"]) {
                return false;
            }
        }
    }
    let packs = PathBuf::from(sh(repo, &["rev-parse", "--absolute-git-dir"])).join("objects/pack");
    let bitmaps: Vec<String> = std::fs::read_dir(&packs).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".bitmap")).collect();
    let midx = bitmaps.iter().any(|n| n.starts_with("multi-pack-index"));
    assert!(bitmaps.len() == 1 && midx == matches!(kind, Bitmap::Midx), "{kind:?}: {bitmaps:?}");
    true
}

/// The object `object` is stored as a delta on in `repo`'s packs, if any.
fn delta_base_of(repo: &Path, object: &str) -> Option<String> {
    let packs = PathBuf::from(sh(repo, &["rev-parse", "--absolute-git-dir"])).join("objects/pack");
    for entry in std::fs::read_dir(&packs).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "idx") {
            let listed = sh(repo, &["verify-pack", "-v", path.to_str().unwrap()]);
            // `<oid> <type> <size> <packed> <offset> [<depth> <base>]`
            for line in listed.lines() {
                let fields: Vec<&str> = line.split_whitespace().collect();
                if fields.first() == Some(&object) && fields.len() == 7 {
                    return Some(fields[6].to_owned());
                }
            }
        }
    }
    None
}

/// What the bitmap repack must hold for the case to test anything: TIP's
/// copy stored as a delta on P3's, which P1 lacks.
fn assert_stored_below(repo: &Path, h: &BelowHistory, below: Below) {
    if below == Below::Delta {
        assert_eq!(delta_base_of(repo, &h.tip_object).as_deref(), Some(h.from_p3.as_str()), "TIP's big.txt is a delta on P3's");
    }
}

/// Delivers `bundle` (`branch` at `commit`, measured from `base`) into the
/// receiver `repo` as `branch_fetch`/`git_fetch` do: what it lacks bridged
/// from the hub's `cache`, landed on `refs/pill/handoffs/<branch>`.
#[allow(clippy::too_many_arguments)]
fn deliver_bundle(git: &Git, tmp: &Dir, cache: &Path, repo: &Path, bundle: &Path, base: &str, branch: &str, commit: &str) -> Result<(), String> {
    let (needs, _) = bundle_header(bundle)?;
    let checked = git.check_prerequisites(repo, base, &needs)?;
    let pack = tmp.at(&unique_name("bridge-"));
    let plan = if checked.missing_prerequisites.is_empty() { None } else { Some(git.build_bridge_for(cache, &checked.missing_prerequisites, Some(base), &checked, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &pack)?) };
    let sha = sha256_file(bundle)?;
    let bridge = plan.as_ref().map(|p| BridgeFiles { pack: &pack, sha256: &p.sha256, extra_packs: &[], new_shallow_roots: &p.new_shallow_roots, drop_shallow_roots: &p.drop_shallow_roots });
    let target = format!("refs/pill/handoffs/{branch}");
    git.apply(&ApplyRequest { folder: repo, branch, bundle, bundle_sha256: &sha, bridge, target_ref: &target, expected_commit: commit, checkout: false, reads_only: true }).map(drop)
}

/// A new `git init` receiver took TIP on P1 alone (a shallow root): its
/// every object walks, and TIP checks out with what it took from P3.
fn assert_landed(repo: &Path, h: &BelowHistory, branch: &str) {
    assert_eq!(sh(repo, &["rev-parse", &format!("refs/pill/handoffs/{branch}")]), h.tip);
    assert_eq!(shallow_of(repo), std::slice::from_ref(&h.p1));
    sh(repo, &["rev-list", "--objects", &h.tip]);
    assert!(whole(repo));
    sh(repo, &["checkout", "-q", "--detach", &h.tip]);
    assert_eq!(sh(repo, &["hash-object", h.path]), h.tip_object, "{} checked out as TIP has it", h.path);
}

/// The receiver `name` refuses the same bundle cut with the bitmap used:
/// the failure `pack.useBitmaps=false` keeps away.
#[allow(clippy::too_many_arguments)]
fn assert_bitmap_bundle_breaks(git: &Git, tmp: &Dir, cache: &Path, src: &Path, name: &str, h: &BelowHistory, branch: &str) {
    let control = tmp.at(&unique_name("bitmap-"));
    sh(src, &["bundle", "create", "-q", control.to_str().unwrap(), &format!("refs/heads/{branch}"), &format!("^{}", h.p1)]);
    let recv = empty_repo(tmp, name);
    let why = deliver_bundle(git, tmp, cache, &recv, &control, &h.p1, branch, &h.tip).expect_err("a bundle cut with the bitmap breaks the receiver");
    eprintln!("the bitmap's own bundle, refused as expected: {why}");
}

fn bundled_from_a_bitmap_cache(below: Below, kind: Bitmap) {
    let tmp = Dir::new("bitmap-cache");
    let git = Git::default();
    let h = below_history(&tmp, below);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&h.bare)).unwrap();
    if !repack_with_bitmap(&cache, kind) {
        eprintln!("skipped: this git writes no multi-pack-index bitmap");
        return;
    }
    assert_stored_below(&cache, &h, below);
    let out = tmp.at("one.bundle");
    let base = git.bundle_commit(&cache, &h.tip, "pill-fetch/bitmap", GIT_HANDOFF_BRIDGE_SINGLE_MOST, &out).unwrap();
    assert_eq!(base, h.p1);
    let recv = empty_repo(&tmp, "recv");
    deliver_bundle(&git, &tmp, &cache, &recv, &out, &base, "pill-fetch/bitmap", &h.tip).unwrap();
    assert_landed(&recv, &h, "pill-fetch/bitmap");

    // The same cut with the bitmap: what the fix keeps away.
    sh(&cache, &["update-ref", "refs/heads/pill-fetch/bitmap", &h.tip]);
    assert_bitmap_bundle_breaks(&git, &tmp, &cache, &cache, "control", &h, "pill-fetch/bitmap");
}

fn exported_from_a_bitmap_checkout(below: Below, kind: Bitmap) {
    let tmp = Dir::new("bitmap-export");
    let git = Git::default();
    let h = below_history(&tmp, below);
    let publisher = full_clone(&tmp, "publisher", &h.bare);
    sh(&publisher, &["checkout", "-q", "-b", "feat/bitmap", "origin/feat/bitmap"]);
    if !repack_with_bitmap(&publisher, kind) {
        eprintln!("skipped: this git writes no multi-pack-index bitmap");
        return;
    }
    assert_stored_below(&publisher, &h, below);
    let bundle = tmp.at("feat.bundle");
    let info = git.export(&ExportRequest { folder: &publisher, branch: Some("feat/bitmap"), commit: None, base: Some("origin/main"), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &bundle }).unwrap();
    assert_eq!((info.base_commit.as_str(), info.commit.as_str()), (h.p1.as_str(), h.tip.as_str()));
    let cache = tmp.at("cache.git");
    let recv = empty_repo(&tmp, "recv");
    let (got, plan) = fetch_within(&git, &tmp, &cache, &h.bare, &recv, &info, &bundle, BRIDGE_COMMITS_MOST).unwrap();
    assert!(got.bridged && plan.unwrap().new_shallow_roots == [h.p1.clone()]);
    assert_landed(&recv, &h, "feat/bitmap");

    assert_bitmap_bundle_breaks(&git, &tmp, &cache, &publisher, "control", &h, "feat/bitmap");
}

#[test]
fn a_bitmap_caches_bundle_carries_no_delta_on_an_object_below_its_prerequisite() {
    bundled_from_a_bitmap_cache(Below::Delta, Bitmap::Pack);
}

#[test]
fn a_bitmap_caches_bundle_carries_what_its_commit_reverts_to_from_below_its_prerequisite() {
    bundled_from_a_bitmap_cache(Below::Revert, Bitmap::Pack);
}

#[test]
fn a_midx_bitmap_caches_bundle_needs_nothing_below_its_prerequisite() {
    bundled_from_a_bitmap_cache(Below::Delta, Bitmap::Midx);
    bundled_from_a_bitmap_cache(Below::Revert, Bitmap::Midx);
}

#[test]
fn a_bitmap_checkouts_export_carries_no_delta_on_an_object_below_its_base() {
    exported_from_a_bitmap_checkout(Below::Delta, Bitmap::Pack);
}

#[test]
fn a_bitmap_checkouts_export_carries_what_it_reverts_to_from_below_its_base() {
    exported_from_a_bitmap_checkout(Below::Revert, Bitmap::Pack);
}

#[test]
fn a_midx_bitmap_checkouts_export_needs_nothing_below_its_base() {
    exported_from_a_bitmap_checkout(Below::Delta, Bitmap::Midx);
    exported_from_a_bitmap_checkout(Below::Revert, Bitmap::Midx);
}

// ---------------------------------------------------------- unshallow

/// A bare `origin` whose `main` has a merge in its history: B-root, A1, a
/// side branch S1 -> S2 off A1, A2 on main, the merge M of both, and B3 on
/// top (7 commits). Also `lone`, an orphan branch of one root commit.
/// Returns origin, its working clone, M and B3.
fn merged_origin(tmp: &Dir) -> (PathBuf, PathBuf, String, String) {
    let bare = tmp.at("origin.git");
    init_bare(&bare);
    let dev = tmp.at("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit_file(&dev, "README.md", "hello\n", "B-root");
    commit_file(&dev, "lib.txt", "one\n", "A1");
    sh(&dev, &["checkout", "-q", "-b", "side"]);
    commit_file(&dev, "side.txt", "s1\n", "S1");
    commit_file(&dev, "side.txt", "s1\ns2\n", "S2");
    sh(&dev, &["checkout", "-q", "main"]);
    commit_file(&dev, "lib.txt", "one\ntwo\n", "A2");
    sh(&dev, &["merge", "-q", "--no-ff", "-m", "M", "side"]);
    let m = sh(&dev, &["rev-parse", "HEAD"]);
    let b3 = commit_file(&dev, "other.txt", "b3\n", "B3");
    sh(&dev, &["checkout", "-q", "--orphan", "lone"]);
    sh(&dev, &["rm", "-rq", "--cached", "."]);
    commit_file(&dev, "lone.txt", "lone\n", "L-root");
    sh(&dev, &["checkout", "-q", "-f", "main"]);
    sh(&dev, &["push", "-q", "origin", "main", "side", "lone"]);
    (bare, dev, m, b3)
}

/// Delivers origin's `commit` into `repo` as `git_fetch` with `unshallow`
/// does on the hub: bundled alone, every prerequisite checked, and an
/// unshallowing bridge cut for the receiver (none for a fresh `git init`
/// given a root commit), onto `refs/remotes/origin/<branch>`.
fn unshallow_into(git: &Git, tmp: &Dir, cache: &Path, bare: &Path, repo: &Path, commit: &str, branch: &str) -> Result<(pill_git_handoff::Applied, Option<BridgePlan>), String> {
    unshallow_within(git, tmp, cache, bare, repo, commit, branch, UNSHALLOW_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST)
}

/// [`unshallow_into`], its bridge carrying at most `max_commits` commits
/// and `max_bytes` bytes.
#[allow(clippy::too_many_arguments)]
fn unshallow_within(git: &Git, tmp: &Dir, cache: &Path, bare: &Path, repo: &Path, commit: &str, branch: &str, max_commits: usize, max_bytes: u64) -> Result<(pill_git_handoff::Applied, Option<BridgePlan>), String> {
    git.sync_cache(cache, &local(bare))?;
    let out = tmp.at(&unique_name("fetch-"));
    let carried = unique_name("pill-fetch/");
    let base = git.bundle_commit(cache, commit, &carried, GIT_HANDOFF_BRIDGE_SINGLE_MOST, &out)?;
    let (needs, _) = bundle_header(&out)?;
    let checked = git.check_prerequisites(repo, &base, &needs)?;
    let nothing = checked.missing_prerequisites.is_empty() && checked.shallow_roots.is_empty() && checked.head_commit.is_none() && !checked.has_base;
    let pack = tmp.at(&unique_name("bridge-"));
    let plan = if nothing { None } else { Some(git.build_unshallow_bridge_from(cache, &checked.missing_prerequisites, &checked, Some(base.as_str()), max_commits, max_bytes, &pack)?) };
    let sha = sha256_file(&out)?;
    let bridge = plan.as_ref().map(|p| BridgeFiles { pack: &pack, sha256: &p.sha256, extra_packs: &[], new_shallow_roots: &p.new_shallow_roots, drop_shallow_roots: &p.drop_shallow_roots });
    let target = format!("refs/remotes/origin/{branch}");
    let applied = git.apply(&ApplyRequest { folder: repo, branch: &carried, bundle: &out, bundle_sha256: &sha, bridge, target_ref: &target, expected_commit: commit, checkout: false, reads_only: true })?;
    Ok((applied, plan))
}

fn is_shallow(repo: &Path) -> bool {
    sh(repo, &["rev-parse", "--is-shallow-repository"]) == "true"
}

fn count(repo: &Path, rev: &str) -> usize {
    sh(repo, &["rev-list", "--count", rev]).parse().unwrap()
}

/// A shallow checkout at origin's tip (it lacks nothing the fetched commit
/// needs) is given the whole history under its boundary, merges and all,
/// and is left with no `.git/shallow`.
#[test]
fn a_shallow_checkout_at_origins_tip_is_unshallowed_through_a_merge() {
    let tmp = Dir::new("unshallow-tip");
    let git = Git::default();
    let (bare, _dev, m, b3) = merged_origin(&tmp);
    let repo = tmp.at("recv");
    sh(&tmp.0, &["clone", "-q", "--depth=2", &file_url(&bare), repo.to_str().unwrap()]);
    assert_eq!(shallow_of(&repo), vec![m.clone()]);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let needs = vec![m.clone()];
    let checked = git.check_prerequisites(&repo, &m, &needs).unwrap();
    assert!(checked.missing_prerequisites.is_empty() && checked.is_shallow, "{checked:?}");
    assert!(git.cache_holds_unshallow_inputs(&cache, &[], &checked));

    let (got, plan) = unshallow_into(&git, &tmp, &cache, &bare, &repo, &b3, "main").unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged);
    assert_eq!((plan.new_shallow_roots.clone(), plan.drop_shallow_roots.clone(), plan.commits), (Vec::new(), vec![m.clone()], 5), "{plan:?}");
    assert!(!is_shallow(&repo) && !repo.join(".git/shallow").exists());
    assert_eq!(got.shallow, Some(false), "it says no boundary is left");
    assert_eq!(count(&repo, "HEAD"), 7);
    assert_eq!(count(&repo, "refs/remotes/origin/main"), 7);
    assert!(fsck_full(&repo));
}

/// A shallow checkout behind origin with a commit of its own on its
/// boundary: both its own line and origin's newer tip end whole, down to
/// the root.
#[test]
fn a_shallow_checkout_behind_origin_with_its_own_commit_is_unshallowed_whole() {
    let tmp = Dir::new("unshallow-behind");
    let git = Git::default();
    let (bare, dev, _m, b3) = merged_origin(&tmp);
    let repo = sandbox(&tmp, "recv", &bare);
    assert_eq!(shallow_of(&repo), vec![b3.clone()]);
    let own = commit_file(&repo, "mine.txt", "mine\n", "L");
    commit_file(&dev, "b4.txt", "b4\n", "B4");
    let b5 = commit_file(&dev, "b5.txt", "b5\n", "B5");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let cache = tmp.at("cache.git");

    let (got, plan) = unshallow_into(&git, &tmp, &cache, &bare, &repo, &b5, "main").unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.new_shallow_roots.is_empty(), "{plan:?}");
    assert_eq!(plan.drop_shallow_roots, vec![b3.clone()]);
    assert!(!is_shallow(&repo) && !repo.join(".git/shallow").exists());
    assert_eq!(count(&repo, &own), 8, "its own commit, on the whole history");
    assert_eq!(count(&repo, "refs/remotes/origin/main"), 9);
    assert_eq!(sh(&repo, &["merge-base", &own, &b5]), b3);
    assert!(fsck_full(&repo));
}

/// A checkout with several boundary commits (a merge cut at both its
/// parents) has every one dropped.
#[test]
fn every_shallow_root_of_a_checkout_is_dropped() {
    let tmp = Dir::new("unshallow-roots");
    let git = Git::default();
    let (bare, _dev, m, b3) = merged_origin(&tmp);
    let repo = tmp.at("recv");
    sh(&tmp.0, &["clone", "-q", "--depth=3", &file_url(&bare), repo.to_str().unwrap()]);
    // B3, M, then both of M's parents: A2 and S2.
    let parents: Vec<String> = sh(&repo, &["rev-list", "--parents", "-n", "1", &m]).split_whitespace().skip(1).map(str::to_owned).collect();
    assert_eq!(parents.len(), 2);
    for p in &parents {
        assert!(shallow_of(&repo).contains(p), "{:?}", shallow_of(&repo));
    }
    let roots = shallow_of(&repo);
    assert_eq!(roots, sorted(parents.clone()));
    let cache = tmp.at("cache.git");

    let (_, plan) = unshallow_into(&git, &tmp, &cache, &bare, &repo, &b3, "main").unwrap();
    assert_eq!(sorted(plan.unwrap().drop_shallow_roots), roots);
    assert!(!is_shallow(&repo) && !repo.join(".git/shallow").exists());
    assert_eq!(count(&repo, "HEAD"), 7);
    assert_eq!(count(&repo, &parents[1]), 4, "its side line whole too: S2, S1, A1, B-root");
    assert!(fsck_full(&repo));
}

/// A fresh `git init` asked to unshallow takes the whole history: a
/// branch of many commits, and a branch of one root commit (no bridge at
/// all), each leaving a full repository.
#[test]
fn an_empty_git_init_repo_is_given_the_whole_history() {
    let tmp = Dir::new("unshallow-empty");
    let git = Git::default();
    let (bare, dev, _m, b3) = merged_origin(&tmp);
    let cache = tmp.at("cache.git");
    let empty = empty_repo(&tmp, "recv");
    let (got, plan) = unshallow_into(&git, &tmp, &cache, &bare, &empty, &b3, "main").unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.new_shallow_roots.is_empty() && plan.drop_shallow_roots.is_empty(), "{plan:?}");
    assert_eq!(plan.commits, 6, "all but B3, which the bundle carries");
    assert!(!is_shallow(&empty) && !empty.join(".git/shallow").exists());
    assert_eq!(count(&empty, "refs/remotes/origin/main"), 7);
    assert!(fsck_full(&empty));

    let lone = sh(&dev, &["rev-parse", "lone"]);
    let other = empty_repo(&tmp, "recv-lone");
    let (got, plan) = unshallow_into(&git, &tmp, &cache, &bare, &other, &lone, "lone").unwrap();
    assert!(plan.is_none() && !got.bridged, "a root commit needs nothing under it");
    assert!(!is_shallow(&other));
    assert_eq!(count(&other, "refs/remotes/origin/lone"), 1);
    assert!(fsck_full(&other));
}

/// A root commit named in `.git/shallow` (it has no parents): nothing to
/// carry, an empty pack, and its line still dropped.
#[test]
fn a_root_commit_in_the_shallow_file_is_dropped_with_an_empty_pack() {
    let tmp = Dir::new("unshallow-root");
    let git = Git::default();
    let (bare, dev, _m, _b3) = merged_origin(&tmp);
    let lone = sh(&dev, &["rev-parse", "lone"]);
    let repo = tmp.at("recv");
    sh(&tmp.0, &["clone", "-q", "--branch", "lone", &file_url(&bare), repo.to_str().unwrap()]);
    std::fs::write(repo.join(".git/shallow"), format!("{lone}\n")).unwrap();
    assert!(is_shallow(&repo));
    let cache = tmp.at("cache.git");
    let (got, plan) = unshallow_into(&git, &tmp, &cache, &bare, &repo, &lone, "lone").unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged);
    assert_eq!((plan.commits, plan.bytes, plan.drop_shallow_roots.clone()), (0, EMPTY_PACK, vec![lone.clone()]), "{plan:?}");
    assert!(!is_shallow(&repo) && !repo.join(".git/shallow").exists());
    assert!(fsck_full(&repo));
}

/// What an unshallowing bridge refuses, each before the receiver is
/// touched: a boundary commit origin never had, a shallow checkout with
/// commits that names no boundary, a full checkout, and limits too small
/// for even one boundary commit's parents (in commits, or in bytes).
#[test]
fn an_unshallow_bridge_refuses_unknown_roots_a_missing_boundary_and_its_limits() {
    let tmp = Dir::new("unshallow-refused");
    let git = Git::default();
    let (bare, _dev, m, _b3) = merged_origin(&tmp);
    let repo = tmp.at("recv");
    sh(&tmp.0, &["clone", "-q", "--depth=2", &file_url(&bare), repo.to_str().unwrap()]);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let checked = git.check_prerequisites(&repo, &m, &[]).unwrap();
    let before = shallow_of(&repo);
    let pack = tmp.at("p.pack");

    // A boundary commit of its own, never on origin.
    let own = commit_file(&repo, "mine.txt", "mine\n", "L");
    let unknown = BaseCheck { shallow_roots: vec![own.clone()], ..checked.clone() };
    assert!(!git.cache_holds_unshallow_inputs(&cache, &[], &unknown));
    let why = git.build_unshallow_bridge(&cache, &[], &unknown, UNSHALLOW_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap_err();
    assert!(why.contains("not on origin") && why.contains(&own[..12]), "{why}");
    let why = git.build_unshallow_bridge(&cache, std::slice::from_ref(&own), &checked, UNSHALLOW_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap_err();
    assert!(why.contains("not on origin"), "{why}");
    // Commits, yet no boundary named: never trusted.
    let lost = BaseCheck { shallow_roots: Vec::new(), ..checked.clone() };
    let why = git.build_unshallow_bridge(&cache, &[], &lost, UNSHALLOW_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap_err();
    assert!(why.contains("no connected boundary commits") && why.contains("re-clone"), "{why}");
    // A full checkout has nothing to unshallow.
    let full = BaseCheck { is_shallow: false, ..checked.clone() };
    assert!(git.build_unshallow_bridge(&cache, &[], &full, UNSHALLOW_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap_err().contains("not shallow"));
    // Fewer commits than the boundary merge M has parents: no window at all.
    let why = git.build_unshallow_bridge(&cache, &[], &checked, 1, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap_err();
    assert!(why.contains("more than 1 commits (the hub's bridge limit)") && why.contains("fetch-depth: 0"), "{why}");
    // Far past the bytes on disk: refused before any pack is cut.
    let why = git.build_unshallow_bridge(&cache, &[], &checked, UNSHALLOW_COMMITS_MOST, 1, &pack).unwrap_err();
    assert!(why.contains("would exceed the 0 MiB the hub carries") && why.contains("MiB on disk") && why.contains("fetch-depth: 0"), "{why}");
    assert!(!pack.exists(), "no pack is left behind");
    assert_eq!(shallow_of(&repo), before, "the receiver is never touched");
    assert!(is_shallow(&repo));
}

/// Pseudo-random bytes, never compressed smaller: the same for a seed.
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

fn commit_bytes(repo: &Path, name: &str, body: &[u8], message: &str) -> String {
    std::fs::write(repo.join(name), body).unwrap();
    sh(repo, &["add", "--", name]);
    sh(repo, &["commit", "-q", "-m", message]);
    sh(repo, &["rev-parse", "HEAD"])
}

/// A bare `origin` and its working clone on `main`, with no commit yet.
fn bare_origin(tmp: &Dir) -> (PathBuf, PathBuf) {
    let bare = tmp.at("origin.git");
    init_bare(&bare);
    let dev = tmp.at("dev");
    sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    (bare, dev)
}

/// A history within twice the bytes the hub carries on disk passes the
/// sizing, yet its pack would pass them: a 7 MiB blob that will not
/// compress, in the parent of the boundary commit (which dropped it, so
/// nothing the receiver holds stands in for it), against a 4 MiB cap. Git is
/// ended the moment the pack would pass it, long before git's own wait, and
/// no pack, short or whole, is left behind; the receiver is never touched.
#[test]
fn an_unshallow_pack_past_the_bytes_the_hub_carries_is_cut_off_as_it_is_written() {
    let tmp = Dir::new("unshallow-capped");
    let git = Git::default();
    let (bare, dev) = bare_origin(&tmp);
    commit_file(&dev, "README.md", "hello\n", "B-root");
    let blob = noise(7 << 20, 7);
    commit_bytes(&dev, "big.bin", &blob, "A1");
    sh(&dev, &["rm", "-q", "big.bin"]);
    sh(&dev, &["commit", "-q", "-m", "A2"]);
    let a2 = sh(&dev, &["rev-parse", "HEAD"]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    let repo = sandbox(&tmp, "recv", &bare);
    assert_eq!(shallow_of(&repo), vec![a2.clone()]);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    // Packed, so what it holds on disk is near what a pack of it carries.
    sh(&cache, &["repack", "-adq"]);
    let checked = git.check_prerequisites(&repo, &a2, &[]).unwrap();
    let before = shallow_of(&repo);
    let pack = tmp.at("p.pack");
    let most: u64 = 4 << 20;
    let disk: u64 = sh(&cache, &["rev-list", "--objects", "--disk-usage", &format!("{a2}^@")]).parse().unwrap();
    assert!(disk > most && disk <= most * 2, "the sizing lets it by: {disk} bytes on disk");

    let began = std::time::Instant::now();
    let why = git.build_unshallow_bridge(&cache, &[], &checked, UNSHALLOW_COMMITS_MOST, most, &pack).unwrap_err();
    let took = began.elapsed();
    assert!(why.contains("would exceed the 4 MiB the hub carries:") && why.contains("fetch-depth: 0") && !why.contains("on disk"), "{why}");
    assert!(took < std::time::Duration::from_secs(30), "ended as it was written, not waited out: {took:?}");
    assert!(!pack.exists(), "no pack is left behind");
    assert_eq!(shallow_of(&repo), before, "the receiver is never touched");
    assert!(is_shallow(&repo));
}

/// A history past the bytes one bridge carries is unshallowed a window at
/// a time: ten commits each rewriting a 400 KiB file that will not
/// compress, beside a 3 MiB one never changed (in the receiver's boundary
/// commit, so never carried, though no window could hold it), against a 1
/// MiB cap. The first bridge drops the boundary commit and puts in a
/// deeper one; each deepens on, the checkout sound after every one, until
/// none is left and the history is whole.
#[test]
fn a_history_past_the_bytes_one_bridge_carries_is_unshallowed_a_window_at_a_time() {
    let tmp = Dir::new("unshallow-bytes");
    let git = Git::default();
    let (bare, dev) = bare_origin(&tmp);
    commit_bytes(&dev, "big.bin", &noise(3 << 20, 1), "B-root");
    let mut tip = String::new();
    for n in 0..9u64 {
        tip = commit_bytes(&dev, "data.bin", &noise(400 << 10, 100 + n), &format!("C{n}"));
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let repo = sandbox(&tmp, "recv", &bare);
    assert_eq!(shallow_of(&repo), vec![tip.clone()]);
    let cache = tmp.at("cache.git");
    let most: u64 = 1 << 20;

    let mut depth = count(&repo, "HEAD");
    let mut calls = 0;
    while is_shallow(&repo) {
        calls += 1;
        assert!(calls <= 10, "never done");
        let held = shallow_of(&repo);
        let (got, plan) = unshallow_within(&git, &tmp, &cache, &bare, &repo, &tip, "main", UNSHALLOW_COMMITS_MOST, most).unwrap();
        let plan = plan.unwrap();
        assert!(got.bridged && plan.bytes <= most, "{plan:?}");
        if calls == 1 {
            assert!(!plan.new_shallow_roots.is_empty(), "a deeper boundary: {plan:?}");
            assert_eq!(plan.drop_shallow_roots, held, "{plan:?}");
        }
        let deeper = count(&repo, "HEAD");
        assert!(deeper > depth, "each bridge deepens it: {depth} then {deeper}");
        depth = deeper;
        assert!(fsck_full(&repo), "sound after bridge {calls}");
        assert_eq!(got.shallow, Some(is_shallow(&repo)), "it says what is left, after bridge {calls}");
    }
    assert!(calls > 2, "past one bridge: {calls}");
    assert!(!repo.join(".git/shallow").exists());
    assert_eq!(count(&repo, "HEAD"), 10);
    assert_eq!(count(&repo, "refs/remotes/origin/main"), 10);
    assert!(fsck_full(&repo));
}

/// A window's new root (C3) over a branch of the receiver's own that
/// holds its parent whole (`old` at C2, fetched in full) is left out: one
/// bridge the hub planned as a window ends with no boundary, and the apply
/// says so, whatever the plan said.
#[test]
fn a_window_root_a_branch_holds_whole_under_is_left_out_and_said_so() {
    let tmp = Dir::new("unshallow-held");
    let git = Git::default();
    let (bare, dev) = bare_origin(&tmp);
    let line: Vec<String> = (0..6).map(|n| commit_file(&dev, "lib.txt", &format!("{n}\n"), &format!("C{n}"))).collect();
    sh(&dev, &["push", "-q", "origin", "main", &format!("{}:refs/heads/old", line[2])]);
    let repo = sandbox(&tmp, "recv", &bare);
    sh(&repo, &["fetch", "-q", "origin", "old:refs/heads/old"]);
    assert_eq!((shallow_of(&repo), count(&repo, "old")), (vec![line[5].clone()], 3));
    let cache = tmp.at("cache.git");
    let (got, plan) = unshallow_within(&git, &tmp, &cache, &bare, &repo, &line[5], "main", 2, GIT_HANDOFF_BRIDGE_MOST).unwrap();
    let plan = plan.unwrap();
    assert_eq!((plan.new_shallow_roots.clone(), plan.drop_shallow_roots.clone(), plan.commits), (vec![line[3].clone()], vec![line[5].clone()], 2), "a window, C4 and C3: {plan:?}");
    assert!(got.bridged);
    assert!(!is_shallow(&repo) && !repo.join(".git/shallow").exists(), "C3 left out: no boundary");
    assert_eq!(got.shallow, Some(false), "it says no boundary is left");
    assert_eq!(count(&repo, "HEAD"), 6);
    assert!(fsck_full(&repo));
}

/// A history past the most commits one bridge carries is unshallowed a
/// window at a time, through a merge: two commits a bridge, the boundary
/// merge M's two parents first, then theirs, then the root.
#[test]
fn a_history_past_the_commits_one_bridge_carries_is_unshallowed_through_a_merge() {
    let tmp = Dir::new("unshallow-commits");
    let git = Git::default();
    let (bare, dev, m, b3) = merged_origin(&tmp);
    let repo = tmp.at("recv");
    sh(&tmp.0, &["clone", "-q", "--depth=2", &file_url(&bare), repo.to_str().unwrap()]);
    assert_eq!(shallow_of(&repo), vec![m.clone()]);
    let cache = tmp.at("cache.git");
    // Read where M is whole: the receiver's boundary shows it none.
    let parents: Vec<String> = sh(&dev, &["rev-list", "--parents", "-n", "1", &m]).split_whitespace().skip(1).map(str::to_owned).collect();

    let (_, plan) = unshallow_within(&git, &tmp, &cache, &bare, &repo, &b3, "main", 2, GIT_HANDOFF_BRIDGE_MOST).unwrap();
    let plan = plan.unwrap();
    assert_eq!((sorted(plan.new_shallow_roots.clone()), plan.drop_shallow_roots.clone(), plan.commits), (sorted(parents.clone()), vec![m.clone()], 2), "M's parents, A2 and S2: {plan:?}");
    assert_eq!(sorted(shallow_of(&repo)), sorted(parents));
    assert!(fsck_full(&repo));
    let mut calls = 1;
    while is_shallow(&repo) {
        calls += 1;
        assert!(calls <= 5, "never done");
        let (_, plan) = unshallow_within(&git, &tmp, &cache, &bare, &repo, &b3, "main", 2, GIT_HANDOFF_BRIDGE_MOST).unwrap();
        assert!(plan.unwrap().commits <= 2);
        assert!(fsck_full(&repo), "sound after bridge {calls}");
    }
    assert_eq!(calls, 3, "A1 and S1, then B-root");
    assert!(!repo.join(".git/shallow").exists());
    assert_eq!(count(&repo, "HEAD"), 7);
}

/// A 3 MiB blob never changed since the root, held in the receiver's
/// boundary commit: left out of the bridge, the whole history below fits
/// under a 1 MiB cap it would pass whole, and one bridge unshallows it.
#[test]
fn what_the_boundary_commit_holds_is_never_carried_so_one_bridge_unshallows() {
    let tmp = Dir::new("unshallow-owned");
    let git = Git::default();
    let (bare, dev) = bare_origin(&tmp);
    commit_bytes(&dev, "big.bin", &noise(3 << 20, 3), "B-root");
    let mut tip = String::new();
    for n in 0..4 {
        tip = commit_file(&dev, "lib.txt", &format!("{n}\n"), &format!("C{n}"));
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let repo = sandbox(&tmp, "recv", &bare);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let disk: u64 = sh(&cache, &["rev-list", "--objects", "--disk-usage", &format!("{tip}^@")]).parse().unwrap();
    let most: u64 = 1 << 20;
    assert!(disk > most * 2, "whole, it is past the cap: {disk}");

    let (got, plan) = unshallow_within(&git, &tmp, &cache, &bare, &repo, &tip, "main", UNSHALLOW_COMMITS_MOST, most).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged && plan.new_shallow_roots.is_empty() && plan.drop_shallow_roots == vec![tip.clone()], "{plan:?}");
    assert!(plan.bytes < 64 << 10, "the blob stayed out: {plan:?}");
    assert!(!is_shallow(&repo) && !repo.join(".git/shallow").exists());
    assert_eq!(count(&repo, "HEAD"), 5);
    assert!(fsck_full(&repo));
}

/// A receiver behind origin (it lacks the fetched commit's parent) asked
/// to unshallow past the commits one bridge carries: the first bridge
/// carries what it lacks, so the bundle lands, while its boundary deepens;
/// the next ones finish it, the checkout sound after every one.
#[test]
fn a_receiver_behind_origin_lands_the_fetch_first_and_is_unshallowed_after() {
    let tmp = Dir::new("unshallow-behind-windows");
    let git = Git::default();
    let (bare, dev, _m, b3) = merged_origin(&tmp);
    let repo = sandbox(&tmp, "recv", &bare);
    assert_eq!(shallow_of(&repo), vec![b3.clone()]);
    let b4 = commit_file(&dev, "b4.txt", "b4\n", "B4");
    let b5 = commit_file(&dev, "b5.txt", "b5\n", "B5");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let needs = vec![b4.clone()];
    let checked = git.check_prerequisites(&repo, &b4, &needs).unwrap();
    assert_eq!(checked.missing_prerequisites, needs, "it lacks B4");

    let (got, plan) = unshallow_within(&git, &tmp, &cache, &bare, &repo, &b5, "main", 3, GIT_HANDOFF_BRIDGE_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(!plan.new_shallow_roots.is_empty() && plan.drop_shallow_roots == vec![b3.clone()] && plan.commits <= 3, "{plan:?}");
    assert_eq!(got.commit, b5);
    assert_eq!(sh(&repo, &["rev-parse", "refs/remotes/origin/main"]), b5);
    assert!(is_shallow(&repo) && fsck_full(&repo));
    let mut calls = 1;
    while is_shallow(&repo) {
        calls += 1;
        assert!(calls <= 6, "never done");
        unshallow_within(&git, &tmp, &cache, &bare, &repo, &b5, "main", 3, GIT_HANDOFF_BRIDGE_MOST).unwrap();
        assert!(fsck_full(&repo), "sound after bridge {calls}");
    }
    assert!(!repo.join(".git/shallow").exists());
    assert_eq!(count(&repo, "refs/remotes/origin/main"), 9);
    assert_eq!(count(&repo, "HEAD"), 7);
}

/// Origin's `main` of twelve commits (R0..R11), cloned whole; then
/// `feature` (`forked` commits, F1 up) made on R9 and fetched one deep, so
/// the clone's one boundary commit is feature's tip while its `main` stays
/// whole. Returns origin, the clone, R0..R11 and F1 up.
fn whole_main_with_a_shallow_feature(tmp: &Dir, forked: usize) -> (PathBuf, PathBuf, Vec<String>, Vec<String>) {
    let (bare, dev) = bare_origin(tmp);
    let r: Vec<String> = (0..12).map(|n| commit_file(&dev, "lib.txt", &format!("{n}\n"), &format!("R{n}"))).collect();
    sh(&dev, &["push", "-q", "origin", "main"]);
    let repo = full_clone(tmp, "recv", &bare);
    sh(&dev, &["checkout", "-q", "-b", "feature", &r[9]]);
    let f: Vec<String> = (1..=forked).map(|n| commit_file(&dev, "feature.txt", &format!("{n}\n"), &format!("F{n}"))).collect();
    sh(&dev, &["push", "-q", "origin", "feature"]);
    sh(&repo, &["fetch", "-q", "--depth=1", "origin", "feature"]);
    assert_eq!(shallow_of(&repo), vec![f.last().unwrap().clone()]);
    assert_eq!(count(&repo, "refs/remotes/origin/main"), 12);
    (bare, repo, r, f)
}

/// A whole `main` beside a feature fetched one deep (forked at R9): each
/// window below the feature's boundary is cut past what `main` holds, never
/// at R9 nor below it, so `main` stays whole after every call. Room for the
/// feature's two lower commits: one call, nothing cut. Room for one: each
/// call cuts at the feature commit it carried, and the second ends it.
#[test]
fn unshallowing_a_feature_fetched_one_deep_never_cuts_the_whole_main_beside_it() {
    for (most, calls) in [(3, 1), (1, 2)] {
        let tmp = Dir::new("unshallow-beside-main");
        let git = Git::default();
        let (bare, repo, r, f) = whole_main_with_a_shallow_feature(&tmp, 3);
        let cache = tmp.at("cache.git");
        let mut made = 0;
        while is_shallow(&repo) {
            made += 1;
            assert!(made <= 4, "never done with {most} a bridge");
            let (_, plan) = unshallow_within(&git, &tmp, &cache, &bare, &repo, &r[11], "main", most, GIT_HANDOFF_BRIDGE_MOST).unwrap();
            let plan = plan.unwrap();
            if made == 1 {
                assert_eq!(plan.drop_shallow_roots, vec![f[2].clone()], "{plan:?}");
                let cut = if most == 1 { vec![f[1].clone()] } else { Vec::new() };
                assert_eq!((plan.new_shallow_roots.clone(), plan.commits), (cut, most.min(2)), "F2 and F1 alone, never R9: {plan:?}");
            }
            assert_eq!(count(&repo, "refs/remotes/origin/main"), 12, "main stays whole with {most} a bridge");
            assert!(!shallow_of(&repo).iter().any(|sha| r.contains(sha)), "never a commit of main in .git/shallow: {:?}", shallow_of(&repo));
            assert!(fsck_full(&repo), "sound after bridge {made}");
        }
        assert_eq!(made, calls, "with {most} a bridge");
        assert!(!repo.join(".git/shallow").exists());
        assert_eq!(count(&repo, &f[2]), 13);
    }
}

/// The same, its HEAD on the feature itself: what its HEAD reaches stops at
/// the boundary, yet the base the fetch is cut at (R10, held connected)
/// holds `main` as HEAD did, so the window is cut past R9 all the same.
#[test]
fn a_held_base_keeps_main_whole_when_head_is_on_the_shallow_feature() {
    let tmp = Dir::new("unshallow-head-on-feature");
    let git = Git::default();
    let (bare, repo, r, f) = whole_main_with_a_shallow_feature(&tmp, 3);
    sh(&repo, &["checkout", "-q", "--detach", "refs/remotes/origin/feature"]);
    assert_eq!(sh(&repo, &["rev-parse", "HEAD"]), f[2]);
    let cache = tmp.at("cache.git");
    let (_, plan) = unshallow_within(&git, &tmp, &cache, &bare, &repo, &r[11], "main", 3, GIT_HANDOFF_BRIDGE_MOST).unwrap();
    let plan = plan.unwrap();
    assert_eq!((plan.new_shallow_roots.clone(), plan.drop_shallow_roots.clone(), plan.commits), (Vec::new(), vec![f[2].clone()], 2), "{plan:?}");
    assert!(!is_shallow(&repo) && !repo.join(".git/shallow").exists());
    assert_eq!(count(&repo, "refs/remotes/origin/main"), 12);
    assert_eq!(count(&repo, "HEAD"), 13);
    assert!(fsck_full(&repo));
}

/// A feature of one commit on R9, fetched one deep beside a whole `main`:
/// its parent is held already, so the bridge carries nothing (an empty
/// pack) and drops its boundary in one call, `main` whole.
#[test]
fn a_one_commit_feature_beside_a_whole_main_is_unshallowed_with_an_empty_pack() {
    let tmp = Dir::new("unshallow-one-commit-fork");
    let git = Git::default();
    let (bare, repo, r, f) = whole_main_with_a_shallow_feature(&tmp, 1);
    let cache = tmp.at("cache.git");
    let (got, plan) = unshallow_within(&git, &tmp, &cache, &bare, &repo, &r[11], "main", 3, GIT_HANDOFF_BRIDGE_MOST).unwrap();
    let plan = plan.unwrap();
    assert!(got.bridged);
    assert_eq!((plan.new_shallow_roots.clone(), plan.drop_shallow_roots.clone(), plan.commits, plan.bytes), (Vec::new(), vec![f[0].clone()], 0, EMPTY_PACK), "{plan:?}");
    assert!(!is_shallow(&repo) && !repo.join(".git/shallow").exists());
    assert_eq!(count(&repo, "refs/remotes/origin/main"), 12);
    assert_eq!(count(&repo, &f[0]), 11);
    assert!(fsck_full(&repo));
}

/// A pack of `revs` (one a line, `^` to leave out) from `repo`, as a
/// bridge carries it.
fn pack_of(repo: &Path, revs: &str, out: &Path) {
    use std::io::Write;
    let mut child = Command::new("git").args(["pack-objects", "--revs", "--stdout", "-q"]).current_dir(repo).stdin(std::process::Stdio::piped()).stdout(std::fs::File::create(out).unwrap()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(revs.as_bytes()).unwrap();
    assert!(child.wait().unwrap().success());
}

/// A bridge's new shallow root whose parents the receiver already holds
/// connected (above its boundary, under a commit of its own on HEAD the
/// hub never saw) is never put in: its history stays whole beneath it.
/// One whose parent it lacks still is.
#[test]
fn a_new_shallow_root_over_parents_the_receiver_holds_is_never_cut() {
    let tmp = Dir::new("root-held-below");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let b1 = commit_file(&dev, "lib.txt", "one\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    // A side line off the root the receiver never holds: W1 -> W2.
    sh(&dev, &["checkout", "-q", "-b", "old", "HEAD~2"]);
    let w1 = commit_file(&dev, "w.txt", "w1\n", "W1");
    let w2 = commit_file(&dev, "w.txt", "w2\n", "W2");
    sh(&dev, &["checkout", "-q", "main"]);
    // Two deep: B0 its boundary, B1 held above it; then its own commit.
    let repo = tmp.at("recv");
    sh(&tmp.0, &["clone", "-q", "--depth=2", &file_url(&bare), repo.to_str().unwrap()]);
    assert_eq!(shallow_of(&repo), vec![b0.clone()]);
    commit_file(&repo, "mine.txt", "mine\n", "L");
    // Origin moves on: X on B1, Y on X.
    let x = commit_file(&dev, "lib.txt", "one\nx\n", "X");
    let y = commit_file(&dev, "lib.txt", "one\nx\ny\n", "Y");
    sh(&dev, &["push", "-q", "origin", "main", "old"]);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    // A bridge carrying X and W2, naming both new shallow roots.
    let pack = tmp.at("bridge.pack");
    pack_of(&cache, &format!("{x}\n{w2}\n^{b1}\n^{w1}\n"), &pack);
    let roots = vec![x.clone(), w2.clone()];
    let pack_sha = sha256_file(&pack).unwrap();
    let bridge = BridgeFiles { pack: &pack, sha256: &pack_sha, extra_packs: &[], new_shallow_roots: &roots, drop_shallow_roots: &[] };
    let carried = unique_name("pill-fetch/");
    let out = tmp.at("y.bundle");
    git.bundle_commit(&cache, &y, &carried, GIT_HANDOFF_BRIDGE_SINGLE_MOST, &out).unwrap();
    let sha = sha256_file(&out).unwrap();
    let applied = git.apply(&ApplyRequest { folder: &repo, branch: &carried, bundle: &out, bundle_sha256: &sha, bridge: Some(bridge), target_ref: "refs/remotes/origin/main", expected_commit: &y, checkout: false, reads_only: true }).unwrap();
    assert!(applied.bridged && applied.commit == y);
    assert_eq!(shallow_of(&repo), sorted(vec![b0, w2]), "X is never cut: B1 under it is held; W2 is, W1 being lacked");
    assert_eq!(count(&repo, &y), 4, "Y, X, B1 and B0 at the boundary");
    assert!(fsck_full(&repo));
}

/// Installs a bridge's pack alone, as one cut short before its boundary
/// moved leaves it: its commits dangle over what it never carried.
fn index_pack(repo: &Path, pack: &Path) {
    let ran = Command::new("git").args(["index-pack", "--stdin"]).current_dir(repo).stdin(std::fs::File::open(pack).unwrap()).stdout(std::process::Stdio::null()).status().unwrap();
    assert!(ran.success());
}

/// A commit an earlier bridge left dangling (its pack in, its boundary
/// never moved) stands on a history missing two commits down or more, so
/// a new root above it is put in all the same: the boundary the bridge
/// drops never leaves the checkout reading whole over a missing commit.
/// Another new root of the same bridge, over the receiver's HEAD, is still
/// left out, though the walk over the dangling commit failed.
#[test]
fn a_new_root_over_a_dangling_commit_is_put_in_however_deep_its_history_is_missing() {
    let tmp = Dir::new("root-over-dangling");
    let git = Git::default();
    let (bare, dev) = bare_origin(&tmp);
    let a: Vec<String> = (0..9).map(|n| commit_file(&dev, "lib.txt", &format!("a{n}\n"), &format!("A{n}"))).collect();
    sh(&dev, &["push", "-q", "origin", "main"]);
    let repo = sandbox(&tmp, "recv", &bare);
    assert_eq!(shallow_of(&repo), vec![a[8].clone()]);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    // Bridge 1 (A7..A2) in, its boundary never moved: A2 dangles over a
    // missing A1.
    let first = tmp.at("first.pack");
    pack_of(&cache, &format!("{}\n^{}\n", a[7], a[1]), &first);
    index_pack(&repo, &first);
    // Origin moves on: A9 on A8.
    let a9 = commit_file(&dev, "lib.txt", "a9\n", "A9");
    sh(&dev, &["push", "-q", "origin", "main"]);
    git.sync_cache(&cache, &local(&bare)).unwrap();
    // Bridge 2, shorter: A7 a new root over A6 (held only dangling), A9
    // one over A8 (HEAD), and A8 dropped.
    let pack = tmp.at("second.pack");
    pack_of(&cache, &format!("{}\n{a9}\n^{}\n^{}\n", a[7], a[6], a[8]), &pack);
    let roots = vec![a[7].clone(), a9.clone()];
    let drop = vec![a[8].clone()];
    let pack_sha = sha256_file(&pack).unwrap();
    let bridge = BridgeFiles { pack: &pack, sha256: &pack_sha, extra_packs: &[], new_shallow_roots: &roots, drop_shallow_roots: &drop };
    let carried = unique_name("pill-fetch/");
    let out = tmp.at("a9.bundle");
    git.bundle_commit(&cache, &a9, &carried, GIT_HANDOFF_BRIDGE_SINGLE_MOST, &out).unwrap();
    let sha = sha256_file(&out).unwrap();
    let applied = git.apply(&ApplyRequest { folder: &repo, branch: &carried, bundle: &out, bundle_sha256: &sha, bridge: Some(bridge), target_ref: "refs/remotes/origin/main", expected_commit: &a9, checkout: false, reads_only: true }).unwrap();
    assert!(applied.bridged && applied.commit == a9);
    assert_eq!(shallow_of(&repo), vec![a[7].clone()], "A7 is cut over the dangling A6; A9 is not, A8 being HEAD's");
    assert!(is_shallow(&repo));
    assert!(fsck_full(&repo));
    assert!(sh_ok(&repo, &["log", "--oneline", "HEAD"]));
    assert_eq!(count(&repo, &a9), 3, "A9, A8 and A7 at the boundary");
}

// ------------------------------------------------- what a checkpoint keeps

/// The branches a checkpoint lists, by name.
fn listed(git: &Git, folder: &Path, own: &Path) -> Vec<String> {
    git.list_checkpoint_candidates(folder, own).unwrap().branches.into_iter().map(|b| b.branch).collect()
}

/// Every ref and what each worktree's HEAD is at: what a checkpoint never
/// changes.
fn refs_of(repo: &Path) -> String {
    format!("{}\n{}", sh(repo, &["for-each-ref"]), sh(repo, &["worktree", "list", "--porcelain"]))
}

/// Exports `b` as the hub asks for it, and restores it into a checkout made
/// fresh from origin: there, at its commit.
fn kept_and_restored(git: &Git, tmp: &Dir, bare: &Path, repo: &Path, b: &pill_proto::wire::GitCheckpointBranch) -> PathBuf {
    let bundle = tmp.at(&unique_name("cp-"));
    let info = git.export(&ExportRequest { folder: repo, branch: Some(&b.branch), commit: b.detached.then_some(b.commit.as_str()), base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &bundle }).unwrap();
    assert_eq!((&info.branch, &info.commit, &info.base_commit), (&b.branch, &b.commit, &b.base_commit), "as it was listed");
    let (needs, refs) = bundle_header(&bundle).unwrap();
    assert!(needs.contains(&b.base_commit), "{needs:?}");
    assert!(refs.iter().any(|(sha, name)| *sha == b.commit && *name == format!("refs/heads/{}", b.branch)), "a plain branch in it: {refs:?}");
    let fresh = sandbox(tmp, &unique_name("fresh-"), bare);
    let applied = git
        .apply(&ApplyRequest { folder: &fresh, bundle: &bundle, bundle_sha256: &info.bundle_sha256, bridge: None, branch: &b.branch, target_ref: &format!("refs/pill/handoffs/{}", b.branch), expected_commit: &b.commit, checkout: false, reads_only: false })
        .unwrap();
    assert_eq!(applied.commit, b.commit);
    fresh
}

/// A linked worktree's branch, and one checked out nowhere, are kept beside
/// the main checkout's; what origin has is not. Whether each has changes
/// not committed is its own worktree's.
#[test]
fn a_checkpoint_lists_every_unpushed_branch_wherever_it_is_checked_out() {
    let tmp = Dir::new("cp-branches");
    let git = Git::default();
    let (bare, _dev, b0) = origin(&tmp);
    let repo = sandbox(&tmp, "repo", &bare);
    // A `--depth=1` clone tracks `main` alone: a push of another branch
    // then leaves no trace there, and it stays listed.
    sh(&repo, &["config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"]);
    let empty = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
    assert!(empty.branches.is_empty() && empty.omitted.is_empty() && !empty.partial, "{empty:?}");
    assert_eq!(empty.origin_url.as_deref(), Some(file_url(&bare).as_str()));

    let wt = tmp.at("wt");
    sh(&repo, &["worktree", "add", "-q", "-b", "wip/feature", wt.to_str().unwrap()]);
    assert!(listed(&git, &repo, &tmp.0).is_empty(), "a branch with no commit of its own is not kept");
    for n in 1..=3 {
        commit_file(&wt, "feature.txt", &format!("{n}\n"), &format!("F{n}"));
    }
    let feature = sh(&wt, &["rev-parse", "HEAD"]);
    sh(&repo, &["checkout", "-q", "-b", "pushed"]);
    commit_file(&repo, "pushed.txt", "p\n", "P");
    sh(&repo, &["push", "-q", "origin", "pushed"]);
    sh(&repo, &["checkout", "-q", "-b", "aside", "main"]);
    let aside = commit_file(&repo, "aside.txt", "a\n", "A");
    sh(&repo, &["checkout", "-q", "main"]);
    std::fs::write(repo.join("README.md"), "changed\n").unwrap();

    let before = refs_of(&repo);
    let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
    let said: Vec<_> = found.branches.iter().map(|b| (b.branch.as_str(), b.commit.as_str(), b.base_commit.as_str(), b.detached, b.dirty)).collect();
    assert_eq!(said, vec![("wip/feature", feature.as_str(), b0.as_str(), false, false), ("aside", aside.as_str(), b0.as_str(), false, false)], "checked out first; `main` and `pushed` are origin's; the main checkout's edit is not theirs");
    assert!(found.omitted.is_empty() && !found.partial);
    // Asked from the linked worktree: the same.
    assert_eq!(git.list_checkpoint_candidates(&wt, &tmp.0).unwrap(), found);
    std::fs::write(wt.join("feature.txt"), "not committed\n").unwrap();
    assert!(git.list_checkpoint_candidates(&repo, &tmp.0).unwrap().branches[0].dirty, "its own worktree's changes");

    let fresh = kept_and_restored(&git, &tmp, &bare, &repo, &found.branches[0]);
    assert_eq!(sh(&fresh, &["show", "refs/pill/handoffs/wip/feature:feature.txt"]), "3");
    assert_eq!(sh(&fresh, &["rev-list", "--count", &format!("{b0}..refs/pill/handoffs/wip/feature")]), "3");
    kept_and_restored(&git, &tmp, &bare, &repo, &found.branches[1]);
    assert_eq!(refs_of(&repo), before, "nothing in the repository was written");
    // Pushed since: nothing of it left to keep.
    sh(&wt, &["push", "-q", "origin", "wip/feature"]);
    assert_eq!(listed(&git, &repo, &tmp.0), vec!["aside"]);
}

/// A detached HEAD's commits no branch reaches are kept under a name made
/// of its commit, with nothing written in the repository; the same commit
/// in two worktrees once, and one a branch reaches as that branch's alone.
#[test]
fn a_detached_worktrees_commits_are_kept_without_a_ref_written() {
    let tmp = Dir::new("cp-detached");
    let git = Git::default();
    let (bare, _dev, b0) = origin(&tmp);
    for shallow in [true, false] {
        let repo = if shallow {
            sandbox(&tmp, "shallow", &bare)
        } else {
            sh(&tmp.0, &["clone", "-q", &file_url(&bare), tmp.at("full").to_str().unwrap()]);
            tmp.at("full")
        };
        let at = |name: &str| tmp.at(&format!("{shallow}-{name}"));
        sh(&repo, &["worktree", "add", "-q", "--detach", at("a").to_str().unwrap()]);
        assert!(listed(&git, &repo, &tmp.0).is_empty(), "detached at origin's own commit");
        let loose = commit_file(&at("a"), "loose.txt", "loose\n", "Loose");
        sh(&repo, &["worktree", "add", "-q", "--detach", at("b").to_str().unwrap(), &loose]);
        // The main checkout detached too, on commits of its own.
        sh(&repo, &["checkout", "-q", "--detach"]);
        let main = commit_file(&repo, "main.txt", "main\n", "Main, detached");
        // On a branch already: that branch's.
        sh(&repo, &["worktree", "add", "-q", "-b", "named", at("c").to_str().unwrap(), &b0]);
        let named = commit_file(&at("c"), "named.txt", "named\n", "Named");
        sh(&repo, &["worktree", "add", "-q", "--detach", at("d").to_str().unwrap(), &named]);

        let before = refs_of(&repo);
        let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
        let mut names: Vec<_> = found.branches.iter().map(|b| (b.branch.clone(), b.commit.clone(), b.detached)).collect();
        names.sort();
        let mut wanted = vec![(format!("detached-{}", &loose[..12]), loose.clone(), true), (format!("detached-{}", &main[..12]), main.clone(), true), ("named".to_owned(), named.clone(), false)];
        wanted.sort();
        assert_eq!(names, wanted);
        for b in &found.branches {
            kept_and_restored(&git, &tmp, &bare, &repo, b);
        }
        assert_eq!(refs_of(&repo), before, "no ref was written for it");
        assert!(!sh_ok(&repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/detached-{}", &loose[..12])]));
        // The scratch repository it was bundled from is gone.
        let left: Vec<_> = std::fs::read_dir(&tmp.0).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(pill_git_handoff::DETACHED_SCRATCH_PREFIX)).collect();
        assert!(left.is_empty(), "{left:?}");
        // A branch that has the made name: never taken for it.
        sh(&repo, &["branch", &format!("detached-{}", &loose[..12]), &b0]);
        assert!(listed(&git, &repo, &tmp.0).contains(&format!("detached-{loose}")));
        // A worktree whose folder is gone holds no HEAD of its own.
        for name in ["a", "b"] {
            std::fs::remove_dir_all(at(name)).unwrap();
        }
        assert!(!listed(&git, &repo, &tmp.0).iter().any(|name| name.contains(&loose[..12])));
    }
    // What an export of a commit refuses.
    let repo = tmp.at("full");
    let refused = |branch: Option<&str>, commit: &str| git.export(&ExportRequest { folder: &repo, branch, commit: Some(commit), base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &tmp.at("no.bundle") }).unwrap_err();
    assert!(refused(Some("x"), &"1".repeat(40)).contains("is not held here"));
    assert!(refused(Some("x"), "--all").contains("not a full commit id"));
    assert!(refused(None, &b0).contains("name it"));
    assert!(refused(Some("--output=/tmp/x"), &b0).contains("not a branch name"));
    assert!(!tmp.at("no.bundle").exists());
}

/// Nothing outside the thread's own folder is looked in: a worktree there
/// is listed by the repository's own refs, said clean; a repository whose
/// Git folder is outside has the asked folder's HEAD listed alone.
#[test]
fn a_checkpoint_never_looks_outside_the_threads_own_folder() {
    let tmp = Dir::new("cp-contained");
    let git = Git::default();
    let (bare, _dev, _) = origin(&tmp);
    let own = tmp.at("own");
    std::fs::create_dir_all(&own).unwrap();
    let repo = sandbox(&tmp, "own/repo", &bare);
    let outside = tmp.at("outside");
    sh(&repo, &["worktree", "add", "-q", "-b", "wip/outside", outside.to_str().unwrap()]);
    commit_file(&outside, "o.txt", "o\n", "O");
    std::fs::write(outside.join("o.txt"), "changed\n").unwrap();
    // And one inside whose folder is a link leading out.
    let inside = own.join("inside");
    sh(&repo, &["worktree", "add", "-q", "-b", "wip/linked", inside.to_str().unwrap()]);
    commit_file(&inside, "i.txt", "i\n", "I");
    std::fs::write(inside.join("i.txt"), "changed\n").unwrap();
    std::fs::rename(&inside, tmp.at("moved")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(tmp.at("moved"), &inside).unwrap();
    let found = git.list_checkpoint_candidates(&repo, &own).unwrap();
    let mut said: Vec<_> = found.branches.iter().map(|b| (b.branch.as_str(), b.dirty)).collect();
    said.sort();
    assert_eq!(said, vec![("wip/linked", false), ("wip/outside", false)], "kept, never looked in");
    assert!(git.list_checkpoint_candidates(&repo, &tmp.0).unwrap().branches.iter().any(|b| b.branch == "wip/outside" && b.dirty), "within a wider folder it is");
    // The thread's own folder a linked worktree of a repository elsewhere:
    // its own branch alone.
    assert_eq!(listed(&git, &outside, &outside), vec!["wip/outside"]);
    sh(&outside, &["checkout", "-q", "-f", "--detach"]);
    let loose = commit_file(&outside, "l.txt", "l\n", "L");
    assert_eq!(listed(&git, &outside, &outside), vec![format!("detached-{}", &loose[..12])]);
}

/// At most sixteen are listed, those checked out first and then the
/// newest; the rest are named, so an earlier checkpoint of one stands.
#[test]
fn a_checkpoint_lists_at_most_sixteen_and_names_the_rest() {
    let tmp = Dir::new("cp-many");
    let git = Git::default();
    let (bare, _dev, b0) = origin(&tmp);
    let repo = sandbox(&tmp, "repo", &bare);
    let tree = sh(&repo, &["rev-parse", "HEAD^{tree}"]);
    let made = |name: &str, at: u32| {
        let commit = sh(&repo, &["-c", &format!("user.name=T{at}"), "commit-tree", &tree, "-p", &b0, "-m", name]);
        sh(&repo, &["update-ref", &format!("refs/heads/{name}"), &commit]);
    };
    for n in 0..18 {
        made(&format!("b{n:02}"), n);
    }
    let old = {
        let out = Command::new("git").args(["-c", "user.name=T", "-c", "user.email=t@pill.invalid", "commit-tree", &tree, "-p", &b0, "-m", "old"]).env("GIT_COMMITTER_DATE", "2001-01-01T00:00:00Z").current_dir(&repo).output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    sh(&repo, &["update-ref", "refs/heads/a-oldest", &old]);
    let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
    assert_eq!((found.branches.len(), found.omitted.len(), found.partial), (16, 3, false));
    assert!(found.omitted.contains(&"a-oldest".to_owned()), "the oldest is left out: {:?}", found.omitted);
    // Checked out: first, old as it is.
    sh(&repo, &["checkout", "-q", "a-oldest"]);
    let again = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
    assert_eq!(again.branches[0].branch, "a-oldest");
    assert_eq!(git.list_checkpoint_candidates(&repo, &tmp.0).unwrap(), again, "the same every time");
}

/// With no origin at all a branch is measured from `main`, as a publish
/// is; a shallow checkout origin has moved on from keeps no commit it was
/// only given.
#[test]
fn a_checkpoint_measures_from_main_with_no_origin_and_from_a_shallow_cut() {
    let tmp = Dir::new("cp-local");
    let git = Git::default();
    let local = tmp.at("local");
    sh(&tmp.0, &["init", "-q", "-b", "main", local.to_str().unwrap()]);
    assert!(listed(&git, &local, &tmp.0).is_empty(), "no commit yet");
    let root = commit_file(&local, "a.txt", "a\n", "A");
    sh(&local, &["branch", "level"]);
    sh(&local, &["checkout", "-q", "-b", "feat/x"]);
    commit_file(&local, "b.txt", "b\n", "B");
    let found = git.list_checkpoint_candidates(&local, &tmp.0).unwrap();
    assert_eq!(found.branches.iter().map(|b| (b.branch.as_str(), b.base_commit.as_str())).collect::<Vec<_>>(), vec![("feat/x", root.as_str())]);

    let (bare, dev, b0) = origin(&tmp);
    let repo = sandbox(&tmp, "repo", &bare);
    sh(&repo, &["checkout", "-q", "-b", "wip/old-base"]);
    commit_file(&repo, "w.txt", "w\n", "W");
    commit_file(&dev, "lib.txt", "moved on\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    sh(&repo, &["fetch", "-q", "--depth=1", "origin", "+main:refs/remotes/origin/main"]);
    let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
    assert_eq!(found.branches.iter().map(|b| (b.branch.as_str(), b.base_commit.as_str())).collect::<Vec<_>>(), vec![("wip/old-base", b0.as_str())], "local `main`, at the commit first fetched, is not unpushed work");
    assert!(found.omitted.is_empty(), "{:?}", found.omitted);
}

/// Where a repository keeps a commit it holds loose.
fn loose_object(repo: &Path, sha: &str) -> PathBuf {
    repo.join(".git/objects").join(&sha[..2]).join(&sha[2..])
}

/// A branch whose tip or history is missing or corrupt, and a detached HEAD
/// so, is named as left out and hides none of the others; a ref that cannot
/// be read at all, or a name Pill hands to no Git, leaves the list partial.
/// What every branch is measured from damaged, there is no list at all.
#[test]
fn a_damaged_branch_is_left_out_by_name_and_hides_no_other() {
    let tmp = Dir::new("cp-damaged");
    let git = Git::default();
    let (bare, _dev, _) = origin(&tmp);
    for has_origin in [true, false] {
        let repo = tmp.at(&format!("repo-{has_origin}"));
        sh(&tmp.0, &["clone", "-q", &file_url(&bare), repo.to_str().unwrap()]);
        let refs = repo.join(".git/refs/heads");
        let branch = |name: &str| {
            sh(&repo, &["checkout", "-q", "-b", name, "main"]);
            let first = commit_file(&repo, "f.txt", &format!("{name} 1\n"), "one");
            (first, commit_file(&repo, "f.txt", &format!("{name} 2\n"), "two"))
        };
        let (cut, _) = branch("cut");
        let (_, corrupt) = branch("corrupt");
        for name in ["w1", "w2", "w3"] {
            branch(name);
        }
        let (_, well) = branch("well");
        let at = tmp.at(&format!("loose-{has_origin}"));
        sh(&repo, &["worktree", "add", "-q", "--detach", at.to_str().unwrap(), "main"]);
        let loose = commit_file(&at, "l.txt", "l\n", "Loose");
        if !has_origin {
            sh(&repo, &["remote", "remove", "origin"]);
        }
        let whole = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
        // With no origin `main` itself is measured from nothing.
        let unmeasured: Vec<String> = if has_origin { vec![] } else { vec!["main".into()] };
        assert_eq!((whole.branches.len(), &whole.omitted, whole.partial), (7, &unmeasured, false), "{whole:?}");

        std::fs::remove_file(loose_object(&repo, &cut)).unwrap();
        std::fs::remove_file(loose_object(&repo, &corrupt)).unwrap();
        std::fs::write(loose_object(&repo, &corrupt), "junk").unwrap();
        std::fs::write(refs.join("missing"), format!("{}\n", "1".repeat(40))).unwrap();
        let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
        let mut names: Vec<_> = found.branches.iter().map(|b| b.branch.clone()).collect();
        assert_eq!(names[..2].iter().filter(|name| *name == "well" || name.starts_with("detached-")).count(), 2, "checked out first: {names:?}");
        names.sort();
        assert_eq!(names, [format!("detached-{}", &loose[..12]), "w1".into(), "w2".into(), "w3".into(), "well".into()], "origin {has_origin}");
        let mut omitted = found.omitted.clone();
        omitted.sort();
        let mut wanted = [vec!["corrupt".to_owned(), "cut".into(), "missing".into()], unmeasured].concat();
        wanted.sort();
        assert_eq!((omitted, found.partial), (wanted, false), "origin {has_origin}");
        let kept = found.branches.iter().find(|b| b.branch == "well").unwrap();
        assert_eq!(kept.commit, well);
        kept_and_restored(&git, &tmp, &bare, &repo, kept);

        // A detached HEAD damaged too.
        std::fs::remove_file(loose_object(&repo, &loose)).unwrap();
        let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
        assert!(found.omitted.contains(&format!("detached-{}", &loose[..12])) && found.branches.len() == 4, "{found:?}");
        sh(&repo, &["worktree", "remove", "--force", at.to_str().unwrap()]);

        // A ref cut short by a crash is named by nothing.
        std::fs::write(refs.join("w1"), "").unwrap();
        let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
        assert!(found.partial && !found.omitted.contains(&"w1".to_owned()) && found.branches.iter().any(|b| b.branch == "well"), "{found:?}");
        std::fs::remove_file(refs.join("w1")).unwrap();
        assert!(!git.list_checkpoint_candidates(&repo, &tmp.0).unwrap().partial);
        // A name no export takes.
        sh(&repo, &["update-ref", "refs/heads/-odd", &well]);
        let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
        assert!(found.partial && found.branches.iter().any(|b| b.branch == "well") && !found.branches.iter().any(|b| b.branch == "-odd"), "{found:?}");
        sh(&repo, &["update-ref", "-d", "refs/heads/-odd"]);

        if has_origin {
            std::fs::write(repo.join(".git/refs/remotes/origin/bad"), format!("{corrupt}\n")).unwrap();
            let why = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap_err();
            assert!(why.contains("rev-list"), "{why}");
            // The branch checked out is still one an export takes.
            export(&git, &repo, None, &tmp.at("alone.bundle"));
        }
    }
}

/// A commit's object made one no git reads, though its file is there: a walk
/// that meets it dies, where it would pass over one missing.
fn garble(repo: &Path, sha: &str) {
    std::fs::remove_file(loose_object(repo, sha)).unwrap();
    std::fs::write(loose_object(repo, sha), "junk").unwrap();
}

/// A commit garbled below an `origin/*` tip hides no branch or detached
/// HEAD whose own history reads: each is listed, measured from every origin
/// ref that reads (one origin has is still not), and the list is said
/// partial. So whether every walk from origin dies of it (just below the
/// tip) or only those that go down as far (well below).
#[test]
fn a_commit_garbled_below_an_origin_tip_hides_no_branch_that_reads() {
    for deep in [false, true] {
        let tmp = Dir::new(&format!("cp-garbled-origin-{deep}"));
        let git = Git::default();
        let (bare, _dev, b0) = origin(&tmp);
        let repo = tmp.at("repo");
        sh(&tmp.0, &["clone", "-q", &file_url(&bare), repo.to_str().unwrap()]);
        let start: i64 = sh(&repo, &["log", "-1", "--format=%ct"]).parse().unwrap();
        sh(&repo, &["checkout", "-q", "-b", "landed"]);
        let landed = commit_at(&repo, "landed.txt", "landed\n", "landed", start + 10);
        sh(&repo, &["checkout", "-q", "-b", "well", "main"]);
        let well = commit_at(&repo, "well.txt", "well\n", "well", start + 20);
        let (loose_at, landed_at) = (tmp.at("loose"), tmp.at("landed-at"));
        sh(&repo, &["worktree", "add", "-q", "--detach", loose_at.to_str().unwrap(), "main"]);
        let loose = commit_at(&loose_at, "loose.txt", "loose\n", "loose", start + 30);
        sh(&repo, &["checkout", "-q", "-b", "pushed", "main"]);
        let below = commit_at(&repo, "pushed.txt", "p0\n", "p0", start + 40);
        for n in 1..=if deep { 12 } else { 1 } {
            commit_at(&repo, "pushed.txt", &format!("p{n}\n"), &format!("p{n}"), start + 40 + n);
        }
        sh(&repo, &["push", "-q", "origin", "pushed", "landed"]);
        sh(&repo, &["checkout", "-q", "main"]);
        // Its commits on origin, no branch here reaching them.
        sh(&repo, &["branch", "-q", "-D", "landed"]);
        sh(&repo, &["worktree", "add", "-q", "--detach", landed_at.to_str().unwrap(), &landed]);
        let whole = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
        assert_eq!((whole.branches.len(), whole.omitted.len(), whole.partial), (2, 0, false), "{whole:?}");

        garble(&repo, &below);
        assert_eq!(sh_ok(&repo, &["rev-list", "--ignore-missing", "--not", "--remotes=origin"]), deep, "only a walk down to it dies when it is far below");
        assert!(!sh_ok(&repo, &["rev-list", "--ignore-missing", "well", "--not", "--remotes=origin"]));
        let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
        let mut said: Vec<_> = found.branches.iter().map(|b| (b.branch.clone(), b.commit.clone(), b.base_commit.clone(), b.detached)).collect();
        said.sort();
        assert_eq!(said, vec![(format!("detached-{}", &loose[..12]), loose, b0.clone(), true), ("well".to_owned(), well, b0.clone(), false)], "deep {deep}: neither `main` nor what `origin/landed` has");
        assert_eq!((found.omitted.clone(), found.partial), (Vec::<String>::new(), true), "deep {deep}: `pushed` is at origin's own tip, so not left out");
        for b in &found.branches {
            kept_and_restored(&git, &tmp, &bare, &repo, b);
        }
        // Past origin's tip, on the damaged history: left out by name.
        sh(&repo, &["update-ref", "refs/remotes/origin/pushed", "main"]);
        let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
        assert_eq!((found.branches.len(), found.omitted.clone(), found.partial), (2, vec!["pushed".to_owned()], false), "deep {deep}: {found:?}");
    }
}

/// A branch merged into an origin branch, or a detached HEAD behind one, is
/// on origin however damaged the history below them both: neither listed
/// nor said left out, with nothing unsure of it. So on `main` and on
/// another branch, close above the damage and further up.
#[test]
fn a_branch_behind_a_damaged_origin_tip_is_on_origin_and_not_left_out() {
    for line in ["main", "feature"] {
        let tmp = Dir::new(&format!("cp-behind-damaged-{line}"));
        let git = Git::default();
        let (bare, _dev, _) = origin(&tmp);
        let repo = tmp.at("repo");
        sh(&tmp.0, &["clone", "-q", &file_url(&bare), repo.to_str().unwrap()]);
        let start: i64 = sh(&repo, &["log", "-1", "--format=%ct"]).parse().unwrap();
        if line != "main" {
            sh(&repo, &["checkout", "-q", "-b", line]);
        }
        let made: Vec<String> = (0..5).map(|n| commit_at(&repo, "line.txt", &format!("{n}\n"), &format!("L{n}"), start + 10 * (n + 1))).collect();
        sh(&repo, &["push", "-q", "origin", line]);
        // Each merged long since: behind the tip by one, two and three.
        for (name, at) in [("near", 3), ("older", 2), ("oldest", 1)] {
            sh(&repo, &["branch", name, &made[at]]);
        }
        let behind = tmp.at("behind");
        sh(&repo, &["worktree", "add", "-q", "--detach", behind.to_str().unwrap(), &made[2]]);
        garble(&repo, &made[0]);
        for name in ["near", "older", "oldest"] {
            assert!(!sh_ok(&repo, &["rev-list", "--ignore-missing", name, "--not", "--remotes=origin"]), "{line}: measuring {name} meets the damage");
        }
        let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
        assert!(found.branches.is_empty() && found.omitted.is_empty() && !found.partial, "{line}: {found:?}");
        // A commit of its own on that history is not on origin: said left out.
        sh(&repo, &["update-ref", "refs/heads/near", &sh(&repo, &["commit-tree", &format!("{}^{{tree}}", made[3]), "-p", &made[1], "-m", "Mine"])]);
        let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
        assert_eq!((found.branches.len(), found.omitted), (0, vec!["near".to_owned()]), "{line}");
    }
}

/// With no origin, a branch whose tip reads but whose history does not
/// hides neither the other branches nor a detached HEAD; one a branch that
/// reads reaches is still that branch's.
#[test]
fn a_branch_garbled_below_its_tip_with_no_origin_hides_no_detached_head() {
    let tmp = Dir::new("cp-garbled-local");
    let git = Git::default();
    let repo = tmp.at("repo");
    sh(&tmp.0, &["init", "-q", "-b", "main", repo.to_str().unwrap()]);
    let root = commit_file(&repo, "a.txt", "a\n", "A");
    let mut hurt = Vec::new();
    for name in ["hurt-a", "hurt-b"] {
        sh(&repo, &["checkout", "-q", "-b", name, "main"]);
        hurt.push(commit_file(&repo, name, "1\n", "one"));
        commit_file(&repo, name, "2\n", "two");
    }
    sh(&repo, &["checkout", "-q", "-b", "well", "main"]);
    let first = commit_file(&repo, "well.txt", "1\n", "one");
    let well = commit_file(&repo, "well.txt", "2\n", "two");
    let (loose_at, within) = (tmp.at("loose"), tmp.at("within"));
    sh(&repo, &["worktree", "add", "-q", "--detach", loose_at.to_str().unwrap(), "main"]);
    let loose = commit_file(&loose_at, "loose.txt", "l\n", "Loose");
    sh(&repo, &["worktree", "add", "-q", "--detach", within.to_str().unwrap(), &first]);
    for sha in &hurt {
        garble(&repo, sha);
    }
    let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
    let mut said: Vec<_> = found.branches.iter().map(|b| (b.branch.clone(), b.commit.clone(), b.base_commit.clone())).collect();
    said.sort();
    assert_eq!(said, vec![(format!("detached-{}", &loose[..12]), loose, root.clone()), ("well".to_owned(), well, root)], "{found:?}");
    let mut omitted = found.omitted.clone();
    omitted.sort();
    assert_eq!((omitted, found.partial), (vec!["hurt-a".to_owned(), "hurt-b".into(), "main".into()], true));
}

/// A detached HEAD's made name is never one a branch has, however many of
/// them were made of its commit.
#[test]
fn a_detached_heads_made_name_is_never_a_branchs() {
    let tmp = Dir::new("cp-made-names");
    let git = Git::default();
    let (bare, _dev, b0) = origin(&tmp);
    let repo = sandbox(&tmp, "repo", &bare);
    sh(&repo, &["checkout", "-q", "--detach"]);
    let loose = commit_file(&repo, "x.txt", "x\n", "X");
    let full = format!("detached-{loose}");
    for (taken, made) in [(format!("detached-{}", &loose[..12]), full.clone()), (full.clone(), format!("{full}-2")), (format!("{full}-2"), format!("{full}-3"))] {
        sh(&repo, &["branch", &taken, &b0]);
        let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
        assert_eq!(found.branches.iter().map(|b| b.branch.as_str()).collect::<Vec<_>>(), vec![made.as_str()], "{taken} is a branch's");
        kept_and_restored(&git, &tmp, &bare, &repo, &found.branches[0]);
    }
}

/// An export told the working tree is known already never looks at it, and
/// says it clean; any other looks, as ever.
#[cfg(unix)]
#[test]
fn an_export_that_skips_the_working_tree_never_asks_its_status() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = Dir::new("cp-skip-dirty");
    let (bare, _dev, _) = origin(&tmp);
    let repo = sandbox(&tmp, "repo", &bare);
    sh(&repo, &["checkout", "-q", "-b", "feat/x"]);
    commit_file(&repo, "x.txt", "x\n", "X");
    std::fs::write(repo.join("README.md"), "changed\n").unwrap();
    let (bin, ran) = (tmp.at("git"), tmp.at("ran"));
    std::fs::write(&bin, format!("#!/bin/sh\necho \"$*\" >> '{}'\nexec git \"$@\"\n", ran.display())).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    settle(&bin);
    let git = Git::new(&bin);
    for skip_dirty in [true, false] {
        let _ = std::fs::remove_file(&ran);
        let info = git.export(&ExportRequest { folder: &repo, branch: None, commit: None, base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty, out: &tmp.at("x.bundle") }).unwrap();
        let asked = std::fs::read_to_string(&ran).unwrap();
        let status = asked.lines().any(|line| line.split(' ').any(|word| word == "status"));
        assert_eq!((info.dirty, status), (!skip_dirty, !skip_dirty), "{asked}");
    }
}

/// None of the user's own hooks runs for a detached commit's bundle.
#[cfg(unix)]
#[test]
fn a_detached_commits_bundle_runs_none_of_the_users_hooks() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = Dir::new("cp-hooks");
    let (bare, _dev, _) = origin(&tmp);
    let repo = sandbox(&tmp, "repo", &bare);
    sh(&repo, &["checkout", "-q", "--detach"]);
    commit_file(&repo, "x.txt", "x\n", "X");
    let hooks = tmp.at("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let ran = tmp.at("ran");
    let hook = hooks.join("reference-transaction");
    // `settle`'s `--version` is not a run of the hook: it leaves no mark.
    std::fs::write(&hook, format!("#!/bin/sh\n[ \"$1\" = --version ] && exit 0\necho ran >> '{}'\nexit 1\n", ran.display())).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    settle(&hook);
    assert!(!ran.exists(), "settling the hook is no run of it");
    // A git whose user's own config names those hooks.
    std::fs::write(tmp.at("gitconfig"), format!("[core]\n\thooksPath = {}\n", hooks.display())).unwrap();
    let bin = tmp.at("git");
    std::fs::write(&bin, format!("#!/bin/sh\nGIT_CONFIG_GLOBAL='{}' exec git \"$@\"\n", tmp.at("gitconfig").display())).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    settle(&bin);
    assert!(!sh_ok(&repo, &["-c", &format!("core.hooksPath={}", hooks.display()), "update-ref", "refs/heads/refused", "HEAD"]) && ran.exists(), "the hook refuses a ref");
    std::fs::remove_file(&ran).unwrap();
    let git = Git::new(&bin);
    let found = git.list_checkpoint_candidates(&repo, &tmp.0).unwrap();
    kept_and_restored(&git, &tmp, &bare, &repo, &found.branches[0]);
}

// ------------------------------------------- an origin whose history is replaced

/// Origin's `main` replaced by one new root commit of the same files, as a
/// repository begun afresh is: that commit.
fn cut_over(dev: &Path) -> String {
    sh(dev, &["checkout", "-q", "--orphan", "fresh", "main"]);
    sh(dev, &["commit", "-q", "-m", "v1.0.0"]);
    sh(dev, &["push", "-q", "--force", "origin", "fresh:main"]);
    sh(dev, &["rev-parse", "HEAD"])
}

/// A cache warm from before origin's history was replaced still holds the
/// old commits: none counts as on origin, no handoff built on one is taken
/// in, and none (nor any other unrelated history) replaces a branch, even
/// once a stray branch puts the old history back on origin. The same work
/// replayed onto the new root goes up; so does an empty origin's first push.
#[test]
fn a_history_origin_replaced_never_goes_up_again_from_a_warm_cache() {
    let tmp = Dir::new("cutover");
    let git = Git::default();
    let (bare, dev, old0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    git.sync_cache(&cache, &remote).unwrap();
    // As `git_fetch` leaves it: a ref of the cache's own at the old main, so
    // `git bundle verify` finds the old history connected.
    git.fetch_origin_ref(&cache, &remote, Some("main"), None).unwrap();
    assert!(git.is_on_origin(&cache, &old0).unwrap());

    sh(&dev, &["checkout", "-q", "-b", "feat/old"]);
    let old1 = commit_file(&dev, "work.txt", "work\n", "work");
    let old_bundle = tmp.at("old.bundle");
    assert_eq!(export(&git, &dev, None, &old_bundle).base_commit, old0);

    sh(&dev, &["checkout", "-q", "main"]);
    let new0 = cut_over(&dev);
    git.sync_cache(&cache, &remote).unwrap();
    assert!(git.has_commit(&cache, &old0), "a sync leaves the old objects");
    assert!(!git.is_on_origin(&cache, &old0).unwrap(), "held, but on no branch of origin's");
    assert!(git.is_on_origin(&cache, &new0).unwrap());
    assert!(!git.is_on_origin(&cache, &"e".repeat(40)).unwrap(), "one never held is no error");
    assert!(git.is_on_origin(&cache, "main").is_err() && git.is_on_origin(&cache, &old0[..12]).is_err());

    // The old handoff: git itself would take it.
    assert!(sh_ok(&cache, &["bundle", "verify", "--quiet", old_bundle.to_str().unwrap()]));
    let why = git.import_bundle(&cache, &old_bundle, "feat/old", "refs/pill/handoffs/old", &old1).unwrap_err();
    assert!(why.contains("not on origin") && why.contains("is not on any branch on origin (stale in the hub's cache or on a tag alone)") && why.contains(&old0[..12]) && why.contains("git_fetch"), "{why}");
    assert!(!git.has_commit(&cache, &old1), "nothing of it taken in");

    // A whole history of its own needs nothing of origin, so it is taken in;
    // sharing nothing with origin's main, it is refused.
    sh(&dev, &["checkout", "-q", "--orphan", "alone"]);
    sh(&dev, &["commit", "-q", "-m", "another root"]);
    let alone = sh(&dev, &["rev-parse", "HEAD"]);
    let alone_bundle = tmp.at("alone.bundle");
    sh(&dev, &["bundle", "create", "-q", alone_bundle.to_str().unwrap(), "refs/heads/alone"]);
    git.import_bundle(&cache, &alone_bundle, "alone", "refs/pill/handoffs/alone", &alone).unwrap();
    for unrelated in [&alone, &old0] {
        let why = git.check_shares_history_with_default(&cache, Some("main"), unrelated).unwrap_err();
        assert!(why.contains("shares no history with origin's default branch `main`") && why.contains(&unrelated[..12]) && why.contains(&new0[..12]) && why.contains("nothing was pushed"), "{why}");
    }
    assert!(git.check_shares_history_with_default(&cache, Some("main"), "main").is_err(), "a full commit id alone");
    git.check_shares_history_with_default(&cache, Some("main"), &new0).unwrap();

    // Replayed onto the new root: taken in, and pushed.
    sh(&dev, &["checkout", "-q", "-b", "feat/new", "fresh"]);
    sh(&dev, &["cherry-pick", "feat/old"]);
    let new1 = sh(&dev, &["rev-parse", "HEAD"]);
    let new_bundle = tmp.at("new.bundle");
    assert_eq!(export(&git, &dev, None, &new_bundle).base_commit, new0);
    git.import_bundle(&cache, &new_bundle, "feat/new", "refs/pill/handoffs/new", &new1).unwrap();
    git.check_shares_history_with_default(&cache, Some("main"), &new1).unwrap();
    assert!(git.push_fast_forward(&cache, &remote, &new1, "wip/x").unwrap().pushed);

    // A replace of that branch, its lease right.
    let why = git.push_with_lease(&cache, &remote, &alone, "wip/x", &new1, PushOptions::default()).unwrap_err();
    assert!(why.contains("shares no history"), "{why}");
    // The old history on origin again under a stray branch: the old handoff
    // is built on origin now, and still shares nothing with its main.
    sh(&dev, &["push", "-q", "origin", &format!("{old0}:refs/heads/wip/stray")]);
    git.sync_cache(&cache, &remote).unwrap();
    assert!(git.is_on_origin(&cache, &old0).unwrap());
    git.import_bundle(&cache, &old_bundle, "feat/old", "refs/pill/handoffs/old", &old1).unwrap();
    assert!(git.check_shares_history_with_default(&cache, Some("main"), &old1).unwrap_err().contains("shares no history"));
    let why = git.push_with_lease(&cache, &remote, &old1, "wip/x", &new1, PushOptions::default()).unwrap_err();
    assert!(why.contains("shares no history"), "{why}");
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/wip/x"]), new1, "left as it was");
    assert!(!git.has_commit(&bare, &old1) && !git.has_commit(&bare, &alone), "origin was sent neither");

    // An empty origin has no default branch: its first push is any root.
    let empty = tmp.at("empty.git");
    init_bare(&empty);
    let (remote, cache) = (local(&empty), tmp.at("hub/empty.git"));
    let (default, there) = git.remote_branch_state(&cache, &remote, "main").unwrap();
    assert_eq!((&default, &there), (&None, &None));
    git.sync_cache(&cache, &remote).unwrap();
    git.import_bundle(&cache, &alone_bundle, "alone", "refs/pill/handoffs/alone", &alone).unwrap();
    git.check_shares_history_with_default(&cache, default.as_deref(), &alone).unwrap();
    git.check_shares_history_with_default(&cache, Some("main"), &alone).unwrap();
    assert!(git.push_fast_forward_seen(&cache, &remote, &alone, "main", there, PushOptions::default()).unwrap().pushed);
    assert_eq!(sh(&empty, &["rev-parse", "refs/heads/main"]), alone);
}

/// Drops every object no ref of `bare` reaches, as if it had never held it.
fn forget_unreached(bare: &Path) {
    sh(bare, &["gc", "-q", "--prune=now"]);
}

/// Origin's `main` with a secret put in and taken out again: the commit
/// that holds it, and the tip.
fn with_a_secret(bare: &Path, dev: &Path) -> (String, String) {
    let secret = commit_file(dev, "secret.txt", "hunter2\n", "secret in");
    sh(dev, &["rm", "-q", "secret.txt"]);
    sh(dev, &["commit", "-q", "-m", "secret out"]);
    sh(dev, &["push", "-q", "origin", "main"]);
    assert!(sh_ok(bare, &["cat-file", "-e", &secret]));
    (secret, sh(dev, &["rev-parse", "HEAD"]))
}

/// In `repo`: `branch` with work of its own on the checkout's `main`, then
/// origin's `main` as it is now merged into it. Its bundle, what its header
/// says it needs beside that `main`, and the merge.
fn merged_onto_new_main(git: &Git, tmp: &Dir, repo: &Path, branch: &str) -> (PathBuf, Vec<String>, String) {
    sh(repo, &["checkout", "-q", "-b", branch]);
    commit_file(repo, "work.txt", "work\n", "work");
    sh(repo, &["fetch", "-q", "origin"]);
    sh(repo, &["merge", "-q", "--allow-unrelated-histories", "-m", "merge main", "refs/remotes/origin/main"]);
    let bundle = tmp.at(&unique_name("merged-"));
    let info = export(git, repo, None, &bundle);
    assert_eq!(info.base_commit, sh(repo, &["rev-parse", "refs/remotes/origin/main"]), "measured from the new main");
    let beside = bundle_header(&bundle).unwrap().0.into_iter().filter(|need| *need != info.base_commit).collect();
    (bundle, beside, info.commit)
}

/// Work on a replaced history with the new `main` merged into it needs only
/// the new `main`, and shares it: neither is enough. From a shallow
/// checkout the old history is the cache's own, and the handoff is never
/// taken in; from a full one the bundle carries it, and its root refuses it.
#[test]
fn a_merge_joining_a_replaced_history_to_the_new_one_is_refused() {
    let tmp = Dir::new("cutover-merge");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let (secret, old) = with_a_secret(&bare, &dev);
    let old_root = sh(&dev, &["rev-list", "--max-parents=0", "HEAD"]);
    let (shallow, full) = (sandbox(&tmp, "shallow", &bare), full_clone(&tmp, "full", &bare));
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    git.sync_cache(&cache, &remote).unwrap();
    let new0 = cut_over(&dev);
    sh(&dev, &["push", "-q", "origin", "fresh:wip/x"]);
    forget_unreached(&bare);
    git.sync_cache(&cache, &remote).unwrap();
    assert!(git.has_commit(&cache, &secret) && !git.is_on_origin(&cache, &secret).unwrap() && !git.has_commit(&bare, &secret));

    let taken = "refs/pill/handoffs/m";
    let (bundle, beside, merge) = merged_onto_new_main(&git, &tmp, &shallow, "feat/m");
    assert!(beside.is_empty() && !git.has_commit(&shallow, &secret), "its publisher never held the old history, and its header names none");
    let why = git.import_bundle(&cache, &bundle, "feat/m", taken, &merge).unwrap_err();
    assert!(why.contains("not on origin") && why.contains("does not carry"), "{why}");
    assert_eq!(git.resolve(&cache, taken), None, "nothing left taken in");
    // Were it taken in all the same: its root would refuse it.
    assert!(git.has_commit(&cache, &merge));
    assert!(git.check_shares_history_with_default(&cache, Some("main"), &merge).unwrap_err().contains("joins an unrelated history"));

    let (bundle, beside, merge) = merged_onto_new_main(&git, &tmp, &full, "feat/m");
    assert!(beside.is_empty(), "{beside:?}");
    git.import_bundle(&cache, &bundle, "feat/m", taken, &merge).unwrap();
    assert_eq!(git.merge_base(&cache, &merge, &new0).as_deref(), Some(new0.as_str()), "a commit is shared");
    let why = git.check_shares_history_with_default(&cache, Some("main"), &merge).unwrap_err();
    assert!(why.contains("joins an unrelated history") && why.contains(&old_root[..12]) && why.contains("git_fetch") && why.contains("origin/main"), "{why}");
    let why = git.push_with_lease(&cache, &remote, &merge, "wip/x", &new0, PushOptions::default()).unwrap_err();
    assert!(why.contains("joins an unrelated history"), "{why}");
    // Once origin's own main holds that root, it is no news to it.
    sh(&dev, &["merge", "-q", "--allow-unrelated-histories", "-m", "join", &old]);
    sh(&dev, &["push", "-q", "origin", "fresh:wip/joined"]);
    git.sync_cache(&cache, &remote).unwrap();
    git.check_shares_history_with_default(&cache, Some("wip/joined"), &merge).unwrap();
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/wip/x"]), new0);
}

/// Origin's `main` rewritten above the root it keeps, a commit of it dropped:
/// old work merged with the new `main` brings in no new root, and what the
/// cache alone still holds is refused all the same. An ordinary merge of a
/// `main` that only moved on, from a checkout as shallow, is taken.
#[test]
fn a_merge_reviving_a_commit_a_rewrite_dropped_is_refused_and_an_ordinary_one_is_taken() {
    let tmp = Dir::new("rewrite-merge");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    let taken = "refs/pill/handoffs/m";

    let ordinary = sandbox(&tmp, "ordinary", &bare);
    let (secret, _) = with_a_secret(&bare, &dev);
    git.sync_cache(&cache, &remote).unwrap();
    let (bundle, _, merge) = merged_onto_new_main(&git, &tmp, &ordinary, "feat/ok");
    git.import_bundle(&cache, &bundle, "feat/ok", taken, &merge).unwrap();
    git.check_shares_history_with_default(&cache, Some("main"), &merge).unwrap();

    let shallow = sandbox(&tmp, "shallow", &bare);
    sh(&dev, &["checkout", "-q", "-b", "rewritten", &b0]);
    commit_file(&dev, "new.txt", "new\n", "N");
    sh(&dev, &["push", "-q", "--force", "origin", "rewritten:main"]);
    forget_unreached(&bare);
    git.sync_cache(&cache, &remote).unwrap();
    let (bundle, beside, merge) = merged_onto_new_main(&git, &tmp, &shallow, "feat/m");
    assert!(beside.is_empty(), "{beside:?}");
    let why = git.import_bundle(&cache, &bundle, "feat/m", taken, &merge).unwrap_err();
    assert!(why.contains("not on origin") && why.contains(&secret[..12]), "{why}");
    assert_eq!(git.resolve(&cache, taken), None);
    git.check_shares_history_with_default(&cache, Some("main"), &merge).expect("its history's root is main's: only the bundle tells");
    assert!(!git.has_commit(&bare, &secret));
}

/// SHA-1, for the checksum a pack made by hand ends with.
fn sha1(bytes: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let mut all = bytes.to_vec();
    all.push(0x80);
    while all.len() % 64 != 56 {
        all.push(0);
    }
    all.extend((bytes.len() as u64 * 8).to_be_bytes());
    for block in all.chunks(64) {
        let mut w = [0u32; 80];
        for (n, word) in block.chunks(4).enumerate() {
            w[n] = u32::from_be_bytes(word.try_into().unwrap());
        }
        for n in 16..80 {
            w[n] = (w[n - 3] ^ w[n - 8] ^ w[n - 14] ^ w[n - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (n, word) in w.iter().enumerate() {
            let (f, k) = match n {
                0..=19 => ((b & c) | (!b & d), 0x5a827999),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6u32),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (sum, word) in h.iter_mut().zip([a, b, c, d, e]) {
            *sum = sum.wrapping_add(word);
        }
    }
    let mut out = [0u8; 20];
    for (n, word) in h.iter().enumerate() {
        out[n * 4..n * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// `bytes` as a zlib stream, stored.
fn stored(bytes: &[u8]) -> Vec<u8> {
    let len = u16::try_from(bytes.len()).unwrap();
    let mut out = vec![0x78, 0x01, 0x01];
    out.extend(len.to_le_bytes());
    out.extend((!len).to_le_bytes());
    out.extend(bytes);
    let (a, b) = bytes.iter().fold((1u32, 0u32), |(a, b), byte| ((a + u32::from(*byte)) % 65521, (b + a + u32::from(*byte)) % 65521));
    out.extend(((b << 16) | a).to_be_bytes());
    out
}

/// A number as a delta says a size: 7 bits a byte, low ones first.
fn delta_size(mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    while n > 0x7f {
        out.push((n & 0x7f) as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
    out
}

/// A bundle of `tip` as `branch` whose header says it needs nothing, and
/// whose pack holds that one commit, as a delta on its parent `base`: the
/// parent itself is nowhere in it.
fn bundle_on_an_unsaid_base(repo: &Path, branch: &str, base: &str, tip: &str, out: &Path) {
    let raw = |sha: &str| Command::new("git").args(["cat-file", "commit", sha]).current_dir(repo).output().unwrap().stdout;
    let (from, to) = (raw(base), raw(tip));
    let mut delta = [delta_size(from.len()), delta_size(to.len())].concat();
    for part in to.chunks(127) {
        delta.push(part.len() as u8);
        delta.extend(part);
    }
    // The pack: one object, a delta on a named one (type 7).
    let mut pack = b"PACK\0\0\0\x02\0\0\0\x01".to_vec();
    let rest = delta_size(delta.len() >> 4);
    pack.push((delta.len() & 0x0f) as u8 | (7 << 4) | 0x80);
    pack.extend(rest);
    pack.extend((0..20).map(|n| u8::from_str_radix(&base[n * 2..n * 2 + 2], 16).unwrap()));
    pack.extend(stored(&delta));
    let sum = sha1(&pack);
    pack.extend(sum);
    std::fs::write(out, [format!("# v2 git bundle\n{tip} refs/heads/{branch}\n\n").into_bytes(), pack].concat()).unwrap();
}

/// A bundle whose header leaves out what it needs: git takes that from the
/// cache unsaid, even putting it in the pack it keeps when a delta is on
/// it. Counted as neither on origin nor the bundle's own.
#[test]
fn a_bundle_that_leaves_out_what_it_needs_is_refused() {
    let tmp = Dir::new("unsaid");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    let stale = commit_file(&dev, "stale.txt", "stale\n", "stale");
    sh(&dev, &["push", "-q", "origin", "main"]);
    git.sync_cache(&cache, &remote).unwrap();
    // Origin's main taken back to B0: the cache alone holds `stale`.
    sh(&dev, &["push", "-q", "--force", "origin", &format!("{b0}:refs/heads/main")]);
    git.sync_cache(&cache, &remote).unwrap();
    assert!(git.has_commit(&cache, &stale) && !git.is_on_origin(&cache, &stale).unwrap());
    let taken = "refs/pill/handoffs/u";

    // As published, its prerequisite's line then taken out.
    sh(&dev, &["checkout", "-q", "-b", "feat/u"]);
    let tip = commit_file(&dev, "work.txt", "work\n", "work");
    let said = tmp.at("said.bundle");
    sh(&dev, &["bundle", "create", "-q", said.to_str().unwrap(), "refs/heads/feat/u", &format!("^{stale}")]);
    assert!(git.import_bundle(&cache, &said, "feat/u", taken, &tip).unwrap_err().contains("not on origin"));
    let bytes = std::fs::read(&said).unwrap();
    let line = bytes.windows(41).position(|at| at == format!("-{stale}").as_bytes()).unwrap();
    let end = line + bytes[line..].iter().position(|b| *b == b'\n').unwrap() + 1;
    let unsaid = tmp.at("unsaid.bundle");
    std::fs::write(&unsaid, [&bytes[..line], &bytes[end..]].concat()).unwrap();
    assert_eq!(bundle_header(&unsaid).unwrap().0, Vec::<String>::new());
    // A commit of the same files as the one left out, and a delta on it.
    sh(&dev, &["checkout", "-q", "--detach", &stale]);
    sh(&dev, &["commit", "-q", "--allow-empty", "-m", "the same files"]);
    let same = sh(&dev, &["rev-parse", "HEAD"]);
    let delta = tmp.at("delta.bundle");
    bundle_on_an_unsaid_base(&dev, "feat/u", &stale, &same, &delta);

    for (bundle, tip) in [(&unsaid, &tip), (&delta, &same)] {
        assert!(sh_ok(&cache, &["bundle", "verify", "--quiet", bundle.to_str().unwrap()]), "git itself takes it");
        let why = git.import_bundle(&cache, bundle, "feat/u", taken, tip).unwrap_err();
        assert!(why.contains(&stale[..12]) && why.contains("does not carry") && why.contains("not on origin"), "{why}");
        assert!(git.has_commit(&cache, tip), "refused only once git had fetched it");
        assert_eq!(git.resolve(&cache, taken), None);
    }

    // Again with bytes after the pack: git, holding the commit now, fetches
    // it unread, and the base put after the pack's own object would fall
    // within the file's length.
    let padded = tmp.at("padded.bundle");
    for more in [1, 64, 4096] {
        std::fs::write(&padded, [std::fs::read(&delta).unwrap(), vec![0; more]].concat()).unwrap();
        sh(&cache, &["fetch", "-q", padded.to_str().unwrap(), "+refs/heads/feat/u:refs/pill/handoffs/plain"]);
        git.import_bundle(&cache, &padded, "feat/u", taken, &same).expect_err("bytes after a pack make nothing its own");
        assert_eq!(git.resolve(&cache, taken), None);
    }
}

/// Whether history is shared is never guessed: with a git that fails, a
/// broken ref, no default branch named or one the cache lacks, a commit is
/// refused, a fine one too. Only an origin with no branch at all is let by.
#[test]
fn a_default_branch_that_cannot_be_read_refuses_rather_than_skips_the_history_check() {
    let tmp = Dir::new("fail-closed");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    git.sync_cache(&cache, &remote).unwrap();
    git.check_shares_history_with_default(&cache, Some("main"), &b0).unwrap();

    #[cfg(unix)]
    for command in ["for-each-ref", "merge-base", "rev-list"] {
        use std::os::unix::fs::PermissionsExt;
        let bin = tmp.at(&format!("no-{command}"));
        std::fs::write(&bin, format!("#!/bin/sh\nfor arg in \"$@\"; do\n  if [ \"$arg\" = {command} ]; then echo 'fatal: out of luck' >&2; exit 128; fi\ndone\nexec git \"$@\"\n")).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        settle(&bin);
        let why = Git::new(&bin).check_shares_history_with_default(&cache, Some("main"), &b0).unwrap_err();
        assert!(why.contains(command) && why.contains("out of luck"), "{why}");
    }

    // A default branch gone since it was named; a name only others begin with.
    sh(&dev, &["push", "-q", "origin", "main:refs/heads/release/1", "main:refs/heads/wip/x"]);
    git.sync_cache(&cache, &remote).unwrap();
    for gone in ["trunk", "release"] {
        let why = git.check_shares_history_with_default(&cache, Some(gone), &b0).unwrap_err();
        assert!(why.contains(&format!("`{gone}` is not among its branches")) && why.contains("nothing was pushed"), "{why}");
    }
    // Origin's `HEAD` at a branch it does not have: it names no default, as
    // an empty one names none, and is not empty.
    sh(&bare, &["symbolic-ref", "HEAD", "refs/heads/unborn"]);
    let (default, _) = git.remote_branch_state(&cache, &remote, "wip/x").unwrap();
    assert_eq!(default, None);
    let why = git.check_shares_history_with_default(&cache, None, &b0).unwrap_err();
    assert!(why.contains("names no default branch"), "{why}");
    let why = git.push_with_lease(&cache, &remote, &b0, "wip/x", &b0, PushOptions::default()).unwrap_err();
    assert!(why.contains("names no default branch"), "{why}");

    // The one ref there is broken: git warns, and lists none.
    let broken = tmp.at("hub/broken.git");
    git.ensure_cache(&broken).unwrap();
    for default in [None, Some("main")] {
        git.check_shares_history_with_default(&broken, default, &b0).expect("no branch at all");
    }
    std::fs::create_dir_all(broken.join("refs/remotes/origin")).unwrap();
    std::fs::write(broken.join("refs/remotes/origin/main"), "not a commit\n").unwrap();
    for default in [None, Some("main")] {
        let why = git.check_shares_history_with_default(&broken, default, &b0).unwrap_err();
        assert!(why.contains("for-each-ref"), "{why}");
    }
}

// --------------------------------------- handoffs stacked on unpushed ones

/// `branch`, checked out in `repo`, bundled past `base`.
fn bundled(git: &Git, tmp: &Dir, repo: &Path, base: &str) -> (pill_proto::wire::GitExportInfo, PathBuf) {
    let out = tmp.at(&unique_name("stacked-"));
    let info = git.export(&ExportRequest { folder: repo, branch: None, commit: None, base: Some(base), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &out }).unwrap();
    assert_eq!(info.base_commit, base);
    (info, out)
}

fn part<'a>(info: &'a pill_proto::wire::GitExportInfo, bundle: &'a Path) -> BundleImport<'a> {
    BundleImport { bundle, branch: &info.branch, commit: &info.commit }
}

/// What the cache's folder holds, and its refs: neither changes in a join.
fn beside(cache: &Path) -> (Vec<String>, String) {
    let mut names: Vec<String> = std::fs::read_dir(cache.parent().unwrap()).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    (names, sh(cache, &["for-each-ref"]))
}

/// A bridge to a handoff built on one never pushed is cut from the cache
/// with that one joined to it, for a shallow checkout and a full one; the
/// cache is given nothing, the joined repository is private and gone after,
/// and no git but its own runs in it.
#[test]
fn a_handoff_on_an_unpushed_one_is_bridged_from_a_joined_cache_left_as_it_was() {
    let tmp = Dir::new("joined");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let a = sandbox(&tmp, "a", &bare);
    sh(&a, &["checkout", "-q", "-b", "feat/x"]);
    let mid = commit_file(&a, "lib.txt", "ONE\ntwo\nthree\n", "C1");
    let c2 = commit_file(&a, "new.txt", "new\n", "C2");
    let (first, first_bundle) = bundled(&git, &tmp, &a, &b0);
    let c3 = commit_file(&a, "new.txt", "new\nmore\n", "C3");
    let (second, second_bundle) = bundled(&git, &tmp, &a, &c2);
    let b1 = commit_file(&dev, "other.txt", "b1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let cache = tmp.at("hub/cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let before = beside(&cache);

    for (name, repo) in [("shallow", sandbox(&tmp, "shallow", &bare)), ("full", full_clone(&tmp, "full", &bare))] {
        let checked = git.check_prerequisites(&repo, &c2, std::slice::from_ref(&c2)).unwrap();
        let pack = tmp.at(&unique_name("bridge-"));
        assert!(git.build_bridge(&cache, &c2, &checked, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap_err().contains("not on origin"));
        let plan = {
            let joined = git.join_bundles(&cache, &[part(&first, &first_bundle)]).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(joined.path()).unwrap().permissions().mode() & 0o777, 0o700);
            }
            assert!(joined.git().has_commit(joined.path(), &c2) && joined.git().is_on_origin(joined.path(), &b1).unwrap() && !joined.git().is_on_origin(joined.path(), &c2).unwrap());
            assert!(!git.has_commit(joined.path(), &c2), "still refused by a git it is not the own repository of");
            joined.git().build_bridge(joined.path(), &c2, &checked, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &pack).unwrap()
        };
        assert_eq!(beside(&cache), before, "{name}: nothing left beside the cache, nor a ref in it");
        let bridge = BridgeFiles { pack: &pack, sha256: &plan.sha256, extra_packs: &[], new_shallow_roots: &plan.new_shallow_roots, drop_shallow_roots: &plan.drop_shallow_roots };
        git.apply(&ApplyRequest { folder: &repo, branch: "feat/x", bundle: &second_bundle, bundle_sha256: &second.bundle_sha256, bridge: Some(bridge), target_ref: "refs/pill/handoffs/feat/x", expected_commit: &c3, checkout: false, reads_only: true }).unwrap();
        assert_eq!(sh(&repo, &["merge-base", "HEAD", "refs/pill/handoffs/feat/x"]), b0, "{name}");
        assert_eq!(sh(&repo, &["diff", "--name-only", &format!("{c2}..{c3}")]), "new.txt", "{name}");
        assert!(whole(&repo), "{name}");
    }
    // What each carries, over what it is built on.
    assert_eq!(git.bundle_commits(&cache, &[], &part(&first, &first_bundle)).unwrap(), [mid, c2.clone()].into());
    assert_eq!(git.bundle_commits(&cache, &[part(&first, &first_bundle)], &part(&second, &second_bundle)).unwrap(), [c3.clone()].into());
    // Out of order, or without the one under it: refused.
    assert!(git.join_bundles(&cache, &[part(&second, &second_bundle)]).is_err());
    assert!(!git.has_commit(&cache, &c2) && !git.has_commit(&cache, &c3), "the cache never held either");
    assert_eq!(beside(&cache), before);
}

/// A stack is taken in to push only while all of it stands on origin, or on
/// itself: one whose lowest base origin dropped, or that says nothing of a
/// commit the cache alone holds, is refused, the cache given none of it.
#[test]
fn a_stack_is_taken_in_whole_only_while_it_stands_on_origin() {
    let tmp = Dir::new("stack-import");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    let taken = "refs/pill/handoffs/s";
    let stale = commit_file(&dev, "stale.txt", "stale\n", "stale");
    sh(&dev, &["push", "-q", "origin", "main"]);
    git.sync_cache(&cache, &remote).unwrap();

    sh(&dev, &["checkout", "-q", "-b", "feat/s"]);
    let c1 = commit_file(&dev, "one.txt", "1\n", "C1");
    let (first, first_bundle) = bundled(&git, &tmp, &dev, &stale);
    let c2 = commit_file(&dev, "two.txt", "2\n", "C2");
    let (second, second_bundle) = bundled(&git, &tmp, &dev, &c1);
    let before = beside(&cache);
    let chain = [part(&first, &first_bundle), part(&second, &second_bundle)];
    assert!(git.import_bundle(&cache, &second_bundle, "feat/s", taken, &c2).unwrap_err().contains("not on origin"));
    assert!(git.import_bundle_chain(&cache, &[], taken).is_err());

    // Origin's main taken back: the lowest base is the cache's alone.
    sh(&dev, &["push", "-q", "--force", "origin", &format!("{b0}:refs/heads/main")]);
    git.sync_cache(&cache, &remote).unwrap();
    let why = git.import_bundle_chain(&cache, &chain, taken).unwrap_err();
    assert!(why.contains("not on origin") && why.contains(&stale[..12]), "{why}");
    // The same, its header saying nothing of that base.
    let bytes = std::fs::read(&first_bundle).unwrap();
    let line = bytes.windows(41).position(|at| at == format!("-{stale}").as_bytes()).unwrap();
    let end = line + bytes[line..].iter().position(|b| *b == b'\n').unwrap() + 1;
    let unsaid = tmp.at("unsaid.bundle");
    std::fs::write(&unsaid, [&bytes[..line], &bytes[end..]].concat()).unwrap();
    let why = git.import_bundle_chain(&cache, &[part(&first, &unsaid), chain[1]], taken).unwrap_err();
    assert!(why.contains(&stale[..12]) && why.contains("does not carry") && why.contains("not on origin"), "{why}");
    assert!(!git.has_commit(&cache, &c1) && !git.has_commit(&cache, &c2), "the cache was given none of it");
    assert_eq!(git.resolve(&cache, taken), None);

    // On origin again: taken in whole, the last on its ref, and pushed.
    sh(&dev, &["push", "-q", "origin", &format!("{stale}:refs/heads/main")]);
    git.sync_cache(&cache, &remote).unwrap();
    // Asked first whether it fits, of a repository that holds it all: told
    // no, the cache is given none of it.
    let mut asked = 0;
    let why = git.import_bundle_chain_if(&cache, &chain, taken, |git, dir| {
        asked += 1;
        assert!(dir != cache && git.has_commit(dir, &c1) && git.has_commit(dir, &c2) && git.is_on_origin(dir, &stale).unwrap());
        Err("no".into())
    });
    assert_eq!((why.unwrap_err().as_str(), asked), ("no", 1));
    assert!(!git.has_commit(&cache, &c1) && !git.has_commit(&cache, &c2));
    assert_eq!(beside(&cache), before);
    git.import_bundle_chain(&cache, &chain, taken).unwrap();
    assert_eq!(git.resolve(&cache, taken).as_deref(), Some(c2.as_str()));
    git.delete_ref(&cache, taken).unwrap();
    assert_eq!(beside(&cache), before);
    assert!(git.push_fast_forward(&cache, &remote, &c2, "wip/s").unwrap().pushed);
    assert_eq!(sh(&bare, &["rev-list", &format!("{stale}..wip/s")]), format!("{c2}\n{c1}"));

    // Dropped from origin since, the lowest base still there: the lower
    // handoff is not put back for the one on it, only when it is itself
    // taken in. One that carries it all itself is no stack.
    sh(&dev, &["push", "-q", "origin", "--delete", "wip/s"]);
    git.sync_cache(&cache, &remote).unwrap();
    assert!(git.is_on_origin(&cache, &stale).unwrap() && git.has_commit(&cache, &c1));
    let why = git.import_bundle_chain(&cache, &chain, taken).unwrap_err();
    assert!(why.contains("not on origin") && why.contains("dropped or rewritten there") && why.contains("fetched by its commit id") && why.contains(&c1[..12]), "{why}");
    assert_eq!(git.resolve(&cache, taken), None);
    git.import_bundle(&cache, &first_bundle, "feat/s", taken, &c1).unwrap();
    let (whole, whole_bundle) = bundled(&git, &tmp, &dev, &stale);
    git.import_bundle_chain(&cache, &[chain[0], part(&whole, &whole_bundle)], taken).unwrap();
}

/// The commits a cache keeps for dropped by origin, each `refs/pill/dropped/`
/// ref checked to be named for its own.
fn pinned(cache: &Path) -> Vec<String> {
    let refs = sh(cache, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/pill/dropped/"]);
    let mut out: Vec<String> = refs
        .lines()
        .map(|line| {
            let (name, sha) = line.split_once(' ').unwrap();
            assert!(name.ends_with(&format!("-{sha}")), "{line}");
            sha.to_owned()
        })
        .collect();
    out.sort();
    out
}

fn pack_files(cache: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(cache.join("objects/pack")).unwrap().map(|entry| entry.unwrap().path()).collect()
}

/// Has `cache` find a clean-up due, with every pack it holds written long
/// ago: whatever no ref reaches goes at once.
fn clean_up_due(cache: &Path) {
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(60 * 24 * 60 * 60);
    for path in pack_files(cache) {
        let mut open = std::fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        open.set_readonly(false);
        std::fs::set_permissions(&path, open).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(long_ago).unwrap();
    }
    sh(cache, &["config", "gc.autoPackLimit", "1"]);
}

/// A commit origin dropped is kept in the hub's cache, however long ago the
/// pack it is in was written and whatever git cleans up, for longer than a
/// handoff is, and a stack that carries it refused; then it is let go of,
/// and gone at git's next clean-up.
#[test]
fn what_origin_dropped_is_kept_in_the_cache_for_a_while_then_let_go() {
    let tmp = Dir::new("kept");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    git.ensure_cache(&cache).unwrap();
    // Each fetch a pack of its own.
    sh(&cache, &["config", "fetch.unpackLimit", "1"]);
    sh(&dev, &["checkout", "-q", "-b", "leak"]);
    let secret = commit_file(&dev, "secret.txt", "hunter2\n", "secret in");
    let (first, first_bundle) = bundled(&git, &tmp, &dev, &b0);
    sh(&dev, &["push", "-q", "origin", "leak"]);
    commit_file(&dev, "work.txt", "work\n", "W");
    let (second, second_bundle) = bundled(&git, &tmp, &dev, &secret);
    let chain = [part(&first, &first_bundle), part(&second, &second_bundle)];
    git.sync_cache(&cache, &remote).unwrap();
    sh(&dev, &["checkout", "-q", "main"]);
    for name in ["B1", "B2"] {
        commit_file(&dev, "other.txt", name, name);
        sh(&dev, &["push", "-q", "origin", "main"]);
        git.sync_cache(&cache, &remote).unwrap();
    }
    assert_eq!(sh(&cache, &["for-each-ref", "refs/pill/"]), "", "nothing kept for branches that only moved on");

    let count = || pack_files(&cache).iter().filter(|path| path.extension().is_some_and(|ext| ext == "pack")).count();
    assert_eq!(count(), 3);
    clean_up_due(&cache);
    sh(&dev, &["push", "-q", "origin", "--delete", "leak"]);
    commit_file(&dev, "other.txt", "B3", "B3");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let dropped = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let ttl = DROPPED_PIN_TTL.as_secs();
    let kept = |when: &str| {
        sh(&cache, &["gc", "-q", "--prune=now"]);
        assert_eq!(pinned(&cache), std::slice::from_ref(&secret), "{when}");
        assert!(git.has_commit(&cache, &secret) && !git.is_on_origin(&cache, &secret).unwrap(), "{when}");
        let why = git.import_bundle_chain(&cache, &chain, "refs/pill/handoffs/w").unwrap_err();
        assert!(why.contains("dropped or rewritten there") && why.contains(&secret[..12]), "{when}: {why}");
    };
    git.sync_cache_at(&cache, &remote, dropped).unwrap();
    git.clean_up(&cache);
    assert_eq!(count(), 1, "cleaned up after that sync");
    kept("just dropped");
    git.sync_cache_at(&cache, &remote, dropped + ttl).unwrap();
    kept("at the end of its time");
    // Back on origin, it is origin's again; dropped again, kept from then.
    sh(&dev, &["push", "-q", "origin", &format!("{secret}:refs/heads/leak")]);
    git.sync_cache_at(&cache, &remote, dropped + ttl).unwrap();
    assert!(pinned(&cache).is_empty() && git.is_on_origin(&cache, &secret).unwrap());
    sh(&dev, &["push", "-q", "origin", "--delete", "leak"]);
    git.sync_cache_at(&cache, &remote, dropped + ttl).unwrap();
    git.sync_cache_at(&cache, &remote, dropped + 2 * ttl).unwrap();
    kept("dropped again");

    git.sync_cache_at(&cache, &remote, dropped + 2 * ttl + 1).unwrap();
    assert!(pinned(&cache).is_empty(), "past its time");
    sh(&cache, &["gc", "-q", "--prune=now"]);
    assert!(!git.has_commit(&cache, &secret), "what was purged is not kept for good");
}

/// Taking a handoff into the hub's cache starts no clean-up of git's own,
/// which would go on removing what the checks after it read; nor does a sync,
/// and one asked for is still done.
#[test]
fn taking_a_handoff_in_starts_no_clean_up_of_the_cache() {
    let tmp = Dir::new("no-upkeep");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    git.ensure_cache(&cache).unwrap();
    // Each fetch a pack of its own, two of them one too many, and any
    // clean-up an import would start waited for, so it would be seen. (The
    // second no smaller than the first, or git's newer upkeep, which joins
    // packs by size, leaves them be.)
    for (name, value) in [("fetch.unpackLimit", "1"), ("gc.autoPackLimit", "1"), ("gc.autoDetach", "false"), ("maintenance.autoDetach", "false")] {
        sh(&cache, &["config", name, value]);
    }
    let packs = || std::fs::read_dir(cache.join("objects/pack")).unwrap().filter(|entry| entry.as_ref().unwrap().path().extension().is_some_and(|ext| ext == "pack")).count();
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(packs(), 1);
    sh(&dev, &["checkout", "-q", "-b", "feat/x"]);
    let work = ["1", "2", "3"].map(|n| commit_file(&dev, "work.txt", &format!("{n}\n"), n));
    let tip = &work[2];
    let (info, bundle) = bundled(&git, &tmp, &dev, &b0);
    git.import_bundle(&cache, &bundle, &info.branch, "refs/pill/handoffs/x", tip).unwrap();
    assert_eq!(packs(), 2, "left as it was taken in");
    upkeep_behind(&cache);
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(packs(), 2, "nor by a sync");
    git.clean_up(&cache);
    assert_eq!(packs(), 1, "cleaned up once asked to");
    assert!(git.has_commit(&cache, tip));
}

/// Has `cache` say its upkeep is left running behind, as git does unasked.
fn upkeep_behind(cache: &Path) {
    for name in ["gc.autoDetach", "maintenance.autoDetach"] {
        sh(cache, &["config", name, "true"]);
    }
}

/// The folders of `cache`'s loose objects (`objects/xx`).
fn loose_folders(cache: &Path) -> usize {
    std::fs::read_dir(cache.join("objects")).unwrap().filter(|entry| entry.as_ref().unwrap().file_name().len() == 2).count()
}

/// Whether git's clean-up of `cache`, begun, is over: nothing loose is left
/// to pack, nor does it run.
fn cleaned_up(cache: &Path) -> bool {
    loose_folders(cache) == 0 && !cache.join("gc.pid").exists()
}

/// Commits `files` new files on `dev`'s branch, their names and words `of`'s
/// own: with 600, objects in nearly every one of the 256 folders.
fn commit_many(dev: &Path, of: &str, files: usize) -> String {
    let folder = dev.join(of);
    std::fs::create_dir_all(&folder).unwrap();
    for n in 0..files {
        std::fs::write(folder.join(format!("{n}.txt")), format!("{of} {n}\n")).unwrap();
    }
    sh(dev, &["add", "--", of]);
    sh(dev, &["commit", "-q", "-m", of]);
    sh(dev, &["rev-parse", "HEAD"])
}

/// A cache of `bare`'s with upkeep it says is left running behind, due
/// whenever it has two packs.
fn loose_cache(git: &Git, tmp: &Dir, bare: &Path) -> PathBuf {
    let cache = tmp.at("hub/cache.git");
    git.ensure_cache(&cache).unwrap();
    sh(&cache, &["config", "gc.autoPackLimit", "1"]);
    upkeep_behind(&cache);
    git.sync_cache(&cache, &local(bare)).unwrap();
    sh(&cache, &["repack", "-q", "-a", "-d"]);
    cache
}

/// Has `cache` hold origin's `main` loose, as a cache from before each fetch
/// was kept a pack does.
fn hold_loose(cache: &Path, bare: &Path) {
    sh(cache, &[&NO_UPKEEP[..], &["-c", "fetch.unpackLimit=1000000", "fetch", "-q", "--no-tags", &file_url(bare), "+refs/heads/main:refs/loose/main"]].concat());
}

/// A clean-up of the cache, after a sync or a fetch, is over when it returns,
/// whatever the cache's own config says of leaving it behind: who holds the
/// cache then lets go of it, and the next to read there would have folders
/// removed from under it.
#[test]
fn a_clean_up_of_the_cache_is_over_when_it_returns() {
    let tmp = Dir::new("waited-for");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let remote = local(&bare);
    let cache = loose_cache(&git, &tmp, &bare);
    for what in ["sync", "fetch"] {
        let tip = commit_many(&dev, what, 600);
        sh(&dev, &["push", "-q", "origin", "main"]);
        // A second pack, of what is loose: a clean-up is due.
        let marker = sh(&cache, &["hash-object", "-w", dev.join(what).join("0.txt").to_str().unwrap()]);
        sh(&cache, &["update-ref", &format!("refs/tags/{what}"), &marker]);
        sh(&cache, &["repack", "-q"]);
        hold_loose(&cache, &bare);
        assert!(loose_folders(&cache) > 200);
        if what == "sync" {
            git.sync_cache(&cache, &remote).unwrap();
        } else {
            git.fetch_origin_ref(&cache, &remote, Some("main"), None).unwrap();
        }
        assert!(loose_folders(&cache) > 200, "{what}: none done as part of it");
        git.clean_up(&cache);
        assert!(cleaned_up(&cache), "{what}: {} folders of loose objects, gc.pid there: {}", loose_folders(&cache), cache.join("gc.pid").exists());
        assert!(git.has_commit(&cache, &tip), "{what}");
    }
}

/// A handoff taken into the cache right after a clean-up that followed a sync
/// reads it whole, time after time: nothing goes on removing the folders of
/// loose objects that git, kept to the cache, goes through.
#[test]
fn a_handoff_is_taken_in_right_after_a_clean_up_of_the_cache() {
    let tmp = Dir::new("after-clean-up");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let remote = local(&bare);
    let cache = loose_cache(&git, &tmp, &bare);
    for round in 0..6 {
        // The handoff's own branch, on main as it is now.
        let base = sh(&dev, &["rev-parse", "main"]);
        let branch = format!("feat/{round}");
        sh(&dev, &["checkout", "-q", "-b", &branch, "main"]);
        let tip = commit_many(&dev, &format!("work{round}"), 20);
        let (info, bundle) = bundled(&git, &tmp, &dev, &base);
        sh(&dev, &["checkout", "-q", "main"]);
        commit_many(&dev, &format!("main{round}"), 600);
        sh(&dev, &["push", "-q", "origin", "main"]);
        // What is loose since the last clean-up in a second pack, its loose
        // copies left: git finds a clean-up due, and has them to remove.
        hold_loose(&cache, &bare);
        let marker = sh(&cache, &["hash-object", "-w", dev.join(format!("main{round}/0.txt")).to_str().unwrap()]);
        sh(&cache, &["update-ref", "refs/tags/marker", &marker]);
        sh(&cache, &["repack", "-q"]);
        assert!(loose_folders(&cache) > 200);
        git.sync_cache(&cache, &remote).unwrap();
        git.clean_up(&cache);
        let into = format!("refs/pill/handoffs/{round}");
        let taken = git.import_bundle(&cache, &bundle, &info.branch, &into, &tip);
        assert!(taken.is_ok(), "round {round}: {taken:?}");
        assert!(git.has_commit(&cache, &tip) && git.has_commit(&cache, &base), "round {round}");
        assert_eq!(git.resolve(&cache, &into).as_deref(), Some(tip.as_str()), "round {round}");
    }
}

/// The cache keeps what origin dropped by whichever of its refs is the last
/// to leave it: a branch deleted through the hub, or `git_fetch`'s own copy
/// of a branch rewritten; and the next sync lets go of one still on origin.
#[test]
fn what_leaves_the_cache_outside_a_sync_is_kept_too() {
    let tmp = Dir::new("kept-outside");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("hub/cache.git");
    let branch = |name: &str| {
        sh(&dev, &["checkout", "-q", "-B", name, "main"]);
        let at = commit_file(&dev, &format!("{}.txt", name.replace('/', "-")), "1\n", name);
        sh(&dev, &["push", "-q", "--force", "origin", name]);
        at
    };
    let (one, two, merged) = (branch("wip/one"), branch("wip/two"), branch("wip/merged"));
    sh(&dev, &["push", "-q", "origin", &format!("{merged}:refs/heads/main")]);
    git.sync_cache(&cache, &remote).unwrap();
    // On no branch the cache has synced: seen by `git_fetch` alone.
    let seen = branch("wip/seen");
    git.fetch_origin_ref(&cache, &remote, Some("wip/seen"), None).unwrap();
    assert!(pinned(&cache).is_empty());

    assert!(git.delete_branch(&cache, &remote, "wip/one", None, true).unwrap().deleted);
    let gone = ["wip/two", "wip/merged"].map(|name| (name.to_owned(), None));
    assert_eq!(git.delete_branches(&cache, &remote, &gone, true).unwrap().deleted.len(), 2);
    sh(&dev, &["checkout", "-q", "wip/seen"]);
    sh(&dev, &["commit", "-q", "--amend", "-m", "again"]);
    sh(&dev, &["push", "-q", "--force", "origin", "wip/seen"]);
    git.fetch_origin_ref(&cache, &remote, Some("wip/seen"), None).unwrap();
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(pinned(&cache), sorted(vec![one.clone(), two.clone(), seen.clone()]), "and not `wip/merged`, which main has");
    sh(&cache, &["gc", "-q", "--prune=now"]);
    assert!([&one, &two, &seen].iter().all(|sha| git.has_commit(&cache, sha) && !git.is_on_origin(&cache, sha).unwrap()));
}

/// A cache whose every fetch is a pack of its own.
fn packed_cache(git: &Git, tmp: &Dir) -> PathBuf {
    let cache = tmp.at("hub/cache.git");
    git.ensure_cache(&cache).unwrap();
    sh(&cache, &["config", "fetch.unpackLimit", "1"]);
    cache
}

/// A new commit on `main`'s, on no branch of origin's: its id.
fn aside(dev: &Path, name: &str) -> String {
    sh(dev, &["checkout", "-q", "--detach", "main"]);
    commit_file(dev, &format!("{name}.txt"), "1\n", name)
}

/// The `git_fetch` copies a cache holds, each by its name alone.
fn copies(cache: &Path) -> Vec<String> {
    sh(cache, &["for-each-ref", "--format=%(refname:lstrip=3)", "refs/pill/origin/"]).lines().map(str::to_owned).collect()
}

/// What `git_fetch` fetched of a branch or tag by name goes at the sync that
/// finds it deleted or rewritten on origin by someone else, what only it had
/// kept as long as anything origin dropped and no longer; a copy origin still
/// stands behind stays.
#[test]
fn a_sync_lets_go_of_the_fetched_copies_origin_no_longer_stands_behind() {
    let tmp = Dir::new("stale-copies");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let remote = local(&bare);
    let cache = packed_cache(&git, &tmp);
    let push = |spec: &str| sh(&dev, &["push", "-q", "--force", "origin", spec]);
    let commits: Vec<(&str, String)> = ["gone", "rewritten", "merged", "on", "same", "t-gone", "t-moved", "t-noted", "t-same"].map(|name| (name, aside(&dev, name))).into();
    let at = |name: &str| commits.iter().find(|(known, _)| *known == name).unwrap().1.clone();
    for (name, sha) in &commits {
        if *name == "t-noted" {
            sh(&dev, &["tag", "-a", "-m", "noted", name, sha]);
            push(&format!("refs/tags/{name}"));
        } else {
            push(&format!("{sha}:refs/{}/{name}", if name.starts_with("t-") { "tags" } else { "heads" }));
        }
    }
    let blob = sh(&dev, &["rev-parse", "main:lib.txt"]);
    push(&format!("{blob}:refs/tags/t-file"));
    for (name, _) in &commits {
        let (branch, tag) = if name.starts_with("t-") { (None, Some(*name)) } else { (Some(*name), None) };
        git.fetch_origin_ref(&cache, &remote, branch, tag).unwrap();
    }
    assert!(git.fetch_origin_ref(&cache, &remote, None, Some("t-file")).unwrap_err().contains("names no commit"));
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(copies(&cache).len(), 10, "all origin's still");
    assert!(pinned(&cache).is_empty());

    for name in ["heads/gone", "heads/merged", "tags/t-gone", "tags/t-noted", "tags/t-file"] {
        push(&format!(":refs/{name}"));
    }
    push(&format!("{}:refs/heads/main", at("merged")));
    for name in ["heads/rewritten", "tags/t-moved"] {
        push(&format!("main:refs/{name}"));
    }
    sh(&dev, &["checkout", "-q", "--detach", &at("on")]);
    commit_file(&dev, "on.txt", "2\n", "further on");
    push("HEAD:refs/heads/on");
    let dropped = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let ttl = DROPPED_PIN_TTL.as_secs();
    clean_up_due(&cache);
    git.sync_cache_at(&cache, &remote, dropped).unwrap();
    git.clean_up(&cache);
    assert_eq!(copies(&cache), ["heads/on", "heads/same", "tags/t-same"]);
    let secrets = sorted(["gone", "rewritten", "t-gone", "t-moved", "t-noted"].map(at).into());
    assert_eq!(pinned(&cache), secrets, "and not `merged`, which main has");
    git.sync_cache_at(&cache, &remote, dropped + ttl).unwrap();
    sh(&cache, &["gc", "-q", "--prune=now"]);
    assert_eq!(pinned(&cache), secrets, "at the end of their time");
    assert!(secrets.iter().all(|sha| git.has_commit(&cache, sha) && !git.is_on_origin(&cache, sha).unwrap()));

    git.sync_cache_at(&cache, &remote, dropped + ttl + 1).unwrap();
    sh(&cache, &["gc", "-q", "--prune=now"]);
    assert!(secrets.iter().all(|sha| !git.has_commit(&cache, sha)), "what was purged is not kept for good");
    assert!(git.has_commit(&cache, &at("t-same")), "a tag's alone, and origin has it");
}

/// A copy is judged only by what origin just said: one newer than what the
/// cache last synced stays when origin cannot be fetched, and a tag's when
/// its tags cannot be listed; and they are listed only for a copy of one.
#[test]
fn a_fetched_copy_stays_while_origin_cannot_say_it_is_stale() {
    let tmp = Dir::new("stale-copies-away");
    let (bare, dev, _) = origin(&tmp);
    let remote = local(&bare);
    let flaky = FlakyGit::new();
    let git = flaky.git();
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &remote).unwrap();
    let (newer, tagged) = (aside(&dev, "newer"), aside(&dev, "tagged"));
    sh(&dev, &["push", "-q", "origin", &format!("{newer}:refs/heads/feat"), &format!("{tagged}:refs/tags/t")]);
    git.fetch_origin_ref(&cache, &remote, Some("feat"), None).unwrap();
    flaky.fail("fetch", 1, FORBIDDEN, false);
    assert!(git.sync_cache(&cache, &remote).unwrap_err().contains("403"));
    assert_eq!(copies(&cache), ["heads/feat"]);
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(flaky.tries("ls-remote"), 0, "no tag to ask of");

    git.fetch_origin_ref(&cache, &remote, None, Some("t")).unwrap();
    sh(&dev, &["push", "-q", "origin", ":refs/heads/feat", ":refs/tags/t"]);
    flaky.fail("ls-remote", 1, BUSY, false);
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!((copies(&cache), flaky.tries("ls-remote")), (vec!["tags/t".to_owned()], 1), "asked once, and the sync stands");
    assert_eq!(pinned(&cache), std::slice::from_ref(&newer));
    git.sync_cache(&cache, &remote).unwrap();
    assert!(copies(&cache).is_empty());
    assert_eq!(pinned(&cache), sorted(vec![newer, tagged]));
}

/// A tag deleted through the hub: what only it had is kept as a branch's is,
/// though its pack is old and a clean-up due.
#[test]
fn a_deleted_tags_commit_is_kept_too() {
    let tmp = Dir::new("kept-tag");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let remote = local(&bare);
    let cache = packed_cache(&git, &tmp);
    let (plain, noted, moved, after) = (aside(&dev, "plain"), aside(&dev, "noted"), aside(&dev, "moved"), aside(&dev, "after"));
    sh(&dev, &["tag", "plain", &plain]);
    sh(&dev, &["tag", "-a", "-m", "noted", "noted", &noted]);
    sh(&dev, &["tag", "moved", &moved]);
    sh(&dev, &["push", "-q", "origin", "--tags"]);
    for tag in ["plain", "noted", "moved"] {
        git.fetch_origin_ref(&cache, &remote, None, Some(tag)).unwrap();
    }
    // Moved outside: the copy is at what it was.
    sh(&dev, &["push", "-q", "--force", "origin", &format!("{after}:refs/tags/moved")]);
    for tag in ["plain", "noted", "moved"] {
        assert!(git.delete_tag(&cache, &remote, tag, None).unwrap().deleted, "{tag}");
    }
    assert!(copies(&cache).is_empty());
    clean_up_due(&cache);
    git.sync_cache(&cache, &remote).unwrap();
    git.clean_up(&cache);
    assert_eq!(pinned(&cache), sorted(vec![plain.clone(), noted.clone(), moved.clone()]));
    sh(&cache, &["gc", "-q", "--prune=now"]);
    assert!([&plain, &noted, &moved].iter().all(|sha| git.has_commit(&cache, sha)));

    // One whose commit cannot be pinned stays, for the next sync to.
    sh(&dev, &["push", "-q", "origin", "refs/tags/plain"]);
    git.fetch_origin_ref(&cache, &remote, None, Some("plain")).unwrap();
    let pins_none = update_ref_git(&tmp, "pins-none", "refs/pill/dropped/*", "echo 'fatal: out of luck' >&2; exit 128");
    assert!(pins_none.delete_tag(&cache, &remote, "plain", None).unwrap().deleted);
    assert_eq!(copies(&cache), ["tags/plain"]);
    git.sync_cache(&cache, &remote).unwrap();
    assert!(copies(&cache).is_empty() && pinned(&cache).contains(&plain));
}

/// A commit whose pin could not be made, the ref that held it moved by then,
/// is not lost: no clean-up is done until the next sync, which pins it. So it
/// is after a sync, a fetch by name, and one whose fetch itself failed.
#[test]
fn a_pin_that_could_not_be_made_is_made_by_the_next_sync() {
    let tmp = Dir::new("pin-again");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let remote = local(&bare);
    let cache = packed_cache(&git, &tmp);
    let unpinned = cache.join("pill-unpinned");
    let push = |spec: &str| sh(&dev, &["push", "-q", "--force", "origin", spec]);
    let (one, two, three) = (aside(&dev, "one"), aside(&dev, "two"), aside(&dev, "three"));
    push(&format!("{one}:refs/heads/one"));
    push(&format!("{three}:refs/heads/three"));
    git.sync_cache(&cache, &remote).unwrap();
    push(&format!("{two}:refs/heads/two"));
    git.fetch_origin_ref(&cache, &remote, Some("two"), None).unwrap();
    assert!(!unpinned.exists() && pinned(&cache).is_empty());
    clean_up_due(&cache);

    push(":refs/heads/one");
    let edits_none = update_ref_git(&tmp, "edits-none", "--stdin", "echo 'fatal: out of luck' >&2; exit 128");
    assert!(edits_none.sync_cache(&cache, &remote).unwrap_err().contains("out of luck"));
    assert!(!sh_ok(&cache, &["rev-parse", "--verify", "--quiet", "refs/remotes/origin/one"]) && pinned(&cache).is_empty());
    push("main:refs/heads/two");
    let pins_none = update_ref_git(&tmp, "pins-none", "refs/pill/dropped/*", "echo 'fatal: out of luck' >&2; exit 128");
    assert!(pins_none.fetch_origin_ref(&cache, &remote, Some("two"), None).unwrap_err().contains("out of luck"));
    // Fetched well, and a clean-up asked for.
    git.fetch_origin_ref(&cache, &remote, Some("main"), None).unwrap();
    git.clean_up(&cache);
    assert!(unpinned.exists() && git.has_commit(&cache, &one) && git.has_commit(&cache, &two));
    git.sync_cache(&cache, &remote).unwrap();
    assert!(!unpinned.exists());
    assert_eq!(pinned(&cache), sorted(vec![one.clone(), two.clone()]));

    // The fetch moves the branch, and then fails: pinned all the same.
    push(":refs/heads/three");
    let flaky = FlakyGit::new();
    flaky.fail("fetch", 1, FORBIDDEN, true);
    assert!(flaky.git().sync_cache(&cache, &remote).unwrap_err().contains("403"));
    assert!(!unpinned.exists());
    assert_eq!(pinned(&cache), sorted(vec![one.clone(), two, three]));

    // One listed that the cache has not, or that is no id, fails no sync.
    std::fs::write(&unpinned, format!("{}\nnot one\n{one}\n", "1".repeat(40))).unwrap();
    git.sync_cache(&cache, &remote).unwrap();
    assert!(!unpinned.exists() && pinned(&cache).len() == 3);
}

/// Git says `missing` of a commit it cannot read for a moment as of one that
/// is gone: what was just on a ref is never taken for gone. The call fails,
/// the commit stays listed or its copy stays, nothing is cleaned up, and the
/// next sync pins it.
#[test]
fn a_commit_git_cannot_read_for_a_moment_is_not_taken_for_gone() {
    let tmp = Dir::new("missing-once");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let remote = local(&bare);
    let cache = packed_cache(&git, &tmp);
    let listed = || std::fs::read_to_string(cache.join("pill-unpinned")).unwrap_or_default();
    let push = |spec: &str| sh(&dev, &["push", "-q", "--force", "origin", spec]);
    let commits = ["branch", "copy", "named", "tag"].map(|name| aside(&dev, name));
    let [branch, copy, named, tag] = &commits;
    push(&format!("{branch}:refs/heads/branch"));
    git.sync_cache(&cache, &remote).unwrap();
    for (name, sha) in [("copy", copy), ("named", named)] {
        push(&format!("{sha}:refs/heads/{name}"));
        git.fetch_origin_ref(&cache, &remote, Some(name), None).unwrap();
    }
    push(&format!("{tag}:refs/tags/tag"));
    git.fetch_origin_ref(&cache, &remote, None, Some("tag")).unwrap();
    clean_up_due(&cache);

    // Just on a tracking ref; then listed by that sync alone, git saying why.
    push(":refs/heads/branch");
    let why = misses_once(&tmp, 1, "").sync_cache(&cache, &remote).unwrap_err();
    assert!(why.contains(branch.as_str()), "{why}");
    assert!(!sh_ok(&cache, &["rev-parse", "--verify", "--quiet", "refs/remotes/origin/branch"]));
    git.clean_up(&cache);
    assert!(listed().contains(branch.as_str()) && pinned(&cache).is_empty() && git.has_commit(&cache, branch));
    let why = misses_once(&tmp, 1, "error: too many open files").sync_cache(&cache, &remote).unwrap_err();
    assert!(why.contains("too many open files"), "{why}");
    git.clean_up(&cache);
    assert!(listed().contains(branch.as_str()) && pinned(&cache).is_empty() && git.has_commit(&cache, branch));
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!((listed(), pinned(&cache)), (String::new(), vec![branch.clone()]));

    // On a stale copy: as it is read, and as what it was at is pinned.
    push(":refs/heads/copy");
    for nth in [1, 2] {
        assert!(misses_once(&tmp, nth, "").sync_cache(&cache, &remote).is_err(), "{nth}");
        git.clean_up(&cache);
        assert!(copies(&cache).contains(&"heads/copy".to_owned()) && git.has_commit(&cache, copy), "{nth}");
    }
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(copies(&cache), ["heads/named", "tags/tag"]);
    assert_eq!(pinned(&cache), sorted(vec![branch.clone(), copy.clone()]));

    // On a copy fetched over: not moved unread, and listed once it is.
    push("main:refs/heads/named");
    let named_at = || sh(&cache, &["rev-parse", "refs/pill/origin/heads/named"]);
    assert!(misses_once(&tmp, 1, "").fetch_origin_ref(&cache, &remote, Some("named"), None).is_err());
    assert_eq!(named_at(), *named);
    assert!(misses_once(&tmp, 2, "").fetch_origin_ref(&cache, &remote, Some("named"), None).is_err());
    assert_ne!(named_at(), *named);
    git.clean_up(&cache);
    assert!(listed().contains(named.as_str()) && git.has_commit(&cache, named));
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!((listed(), pinned(&cache)), (String::new(), sorted(vec![branch.clone(), copy.clone(), named.clone()])));

    // On a deleted tag's copy (origin's own commit is asked of first).
    for nth in [2, 3] {
        assert!(misses_once(&tmp, nth, "").delete_tag(&cache, &remote, "tag", None).unwrap().deleted);
        assert!(copies(&cache).contains(&"tags/tag".to_owned()), "{nth}");
        push(&format!("{tag}:refs/tags/tag"));
    }
    push(":refs/tags/tag");
    git.sync_cache(&cache, &remote).unwrap();
    assert_eq!(copies(&cache), ["heads/named"]);
    sh(&cache, &["gc", "-q", "--prune=now"]);
    assert_eq!(pinned(&cache), sorted(commits.to_vec()));
    assert!(commits.iter().all(|sha| git.has_commit(&cache, sha)));
}

// ------------------------------------------------- a bridge of several packs

/// Split at 1 MiB (the least git splits at).
fn split() -> BridgeLimits {
    BridgeLimits { max_pack_bytes: 1 << 20, ..BridgeLimits::multipack(BRIDGE_COMMITS_MOST) }
}

/// Origin's `main` `n` commits on, each with a new 700 KiB file that will
/// not compress: its tip.
fn grow(dev: &Path, n: u64) -> String {
    for i in 0..n {
        commit_bytes(dev, &format!("clip{i}.bin"), &noise(700 << 10, 40 + i), &format!("M{i}"));
    }
    sh(dev, &["push", "-q", "origin", "main"]);
    sh(dev, &["rev-parse", "HEAD"])
}

/// What a receiver is sent for origin's `commit`, as the hub makes it.
struct Sent {
    commit: String,
    carried: String,
    bundle: PathBuf,
    plan: BridgePlan,
}

/// Cuts it for `repo`, in one pack at `<tmp>/one` or several in
/// `<tmp>/packs`.
fn cut_for(git: &Git, tmp: &Dir, bare: &Path, repo: &Path, commit: &str, limits: BridgeLimits, unshallow: bool) -> Result<Sent, String> {
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(bare))?;
    let bundle = tmp.at(&unique_name("fetch-"));
    let carried = unique_name("pill-fetch/");
    let base = git.bundle_commit(&cache, commit, &carried, GIT_HANDOFF_BRIDGE_SINGLE_MOST, &bundle)?;
    let (needs, _) = bundle_header(&bundle)?;
    let checked = git.check_prerequisites(repo, &base, &needs)?;
    let (one, packs) = (tmp.at("one"), tmp.at("packs"));
    let plan = if unshallow {
        git.build_unshallow_bridge_from_with_limits(&cache, &checked.missing_prerequisites, &checked, Some(&base), limits, &one, &packs)?
    } else {
        git.build_bridge_for_with_limits(&cache, &checked.missing_prerequisites, Some(&base), &checked, limits, &one, &packs)?
    };
    Ok(Sent { commit: commit.to_owned(), carried, bundle, plan })
}

/// Lands it in `repo`, its packs those of `packs`.
fn land(git: &Git, repo: &Path, sent: &Sent, packs: &[(PathBuf, String)]) -> Result<pill_git_handoff::Applied, String> {
    let extra_packs: Vec<BridgePackFile<'_>> = packs[1..].iter().map(|(pack, sha256)| BridgePackFile { pack, sha256 }).collect();
    let bridge = BridgeFiles { pack: &packs[0].0, sha256: &packs[0].1, extra_packs: &extra_packs, new_shallow_roots: &sent.plan.new_shallow_roots, drop_shallow_roots: &sent.plan.drop_shallow_roots };
    let sha = sha256_file(&sent.bundle)?;
    git.apply(&ApplyRequest { folder: repo, branch: &sent.carried, bundle: &sent.bundle, bundle_sha256: &sha, bridge: Some(bridge), target_ref: "refs/remotes/origin/main", expected_commit: &sent.commit, checkout: false, reads_only: true })
}

fn bridge_packs(plan: &BridgePlan) -> Vec<(PathBuf, String)> {
    plan.packs.iter().map(|pack| (pack.path.clone(), pack.sha256.clone())).collect()
}

/// Whether nothing of a refused bridge is left: no pack, and nothing git was
/// writing in the hub's cache.
fn nothing_left(tmp: &Dir) -> bool {
    let empty = |at: PathBuf| std::fs::read_dir(at).map_or(true, |mut entries| entries.next().is_none());
    let writing = std::fs::read_dir(tmp.at("cache.git/objects/pack")).unwrap().flatten().any(|entry| entry.file_name().to_string_lossy().starts_with("tmp_"));
    !tmp.at("one").exists() && empty(tmp.at("packs")) && !writing
}

/// A bridge past one pack comes in several, to a shallow checkout and a full
/// one: each stands alone, and once they are in the history is whole.
#[test]
fn a_bridge_past_one_pack_lands_from_several_in_a_shallow_and_a_full_checkout() {
    let tmp = Dir::new("several");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let shallow = sandbox(&tmp, "shallow", &bare);
    let full = full_clone(&tmp, "full", &bare);
    let tip = grow(&dev, 4);
    for (repo, was_shallow) in [(&shallow, true), (&full, false)] {
        let sent = cut_for(&git, &tmp, &bare, repo, &tip, split(), false).unwrap();
        let plan = &sent.plan;
        assert_eq!((plan.packs.len(), plan.commits), (3, 3), "a file a pack: {plan:?}");
        assert_eq!((plan.bytes, plan.sha256.as_str()), (plan.packs.iter().map(|p| p.bytes).sum(), plan.packs[0].sha256.as_str()));
        for pack in &plan.packs {
            assert!(pack.bytes <= 1 << 20 && std::fs::metadata(&pack.path).unwrap().len() == pack.bytes);
            assert_eq!(sha256_file(&pack.path).unwrap(), pack.sha256);
            // Alone in an empty repository: no delta on another pack's.
            let alone = tmp.at(&unique_name("alone-"));
            sh(&tmp.0, &["init", "-q", "--bare", alone.to_str().unwrap()]);
            sh(&alone, &["index-pack", "-o", alone.join("x.idx").to_str().unwrap(), pack.path.to_str().unwrap()]);
        }
        assert!(!tmp.at("one").exists(), "the pack given up on is gone");
        // Cut again over what is there, as a hub that tries again does.
        let sent = cut_for(&git, &tmp, &bare, repo, &tip, split(), false).unwrap();
        let applied = land(&git, repo, &sent, &bridge_packs(&sent.plan)).unwrap();
        assert!(applied.bridged && applied.commit == tip);
        sh(repo, &["fsck", "--full", "--no-progress"]);
        assert_eq!(is_shallow(repo), was_shallow);
        assert_eq!(sh(repo, &["merge-base", "HEAD", "refs/remotes/origin/main"]), b0);
        assert_eq!(sh(repo, &["diff", "--name-only", "HEAD..refs/remotes/origin/main"]).lines().count(), 4);
        assert_eq!(sh(repo, &["log", "--format=%s", "HEAD..refs/remotes/origin/main"]), "M3\nM2\nM1\nM0");
    }
}

/// A shallow checkout says what it holds above its boundary, and is not sent
/// it again: here `main` as last fetched, HEAD left at the boundary. What is
/// built on it, a merge of a branch begun below it too, joins it with no new
/// shallow root. A node from before says nothing of it and is sent it all;
/// so is a receiver whose word does not hold together.
#[test]
fn what_a_shallow_checkout_holds_above_its_boundary_is_not_sent_again() {
    let tmp = Dir::new("above-boundary");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let shallow = sandbox(&tmp, "shallow", &bare);
    let first = grow(&dev, 3);
    let sent = cut_for(&git, &tmp, &bare, &shallow, &first, split(), false).unwrap();
    land(&git, &shallow, &sent, &bridge_packs(&sent.plan)).unwrap();
    pill_git_handoff::remove_packs_dir(&tmp.at("packs"));
    let boundary = shallow_of(&shallow);

    sh(&dev, &["checkout", "-q", "-b", "side", "HEAD~1"]);
    commit_file(&dev, "side.txt", "side\n", "S");
    sh(&dev, &["checkout", "-q", "main"]);
    sh(&dev, &["merge", "-q", "--no-ff", "-m", "merge", "side"]);
    let merge = sh(&dev, &["rev-parse", "HEAD"]);
    let tip = commit_file(&dev, "next.txt", "next\n", "N");
    sh(&dev, &["push", "-q", "origin", "main"]);

    // The side commit and the merge, in one small pack.
    let sent = cut_for(&git, &tmp, &bare, &shallow, &tip, BridgeLimits::single(BRIDGE_COMMITS_MOST, 64 << 10), false).unwrap();
    assert_eq!((sent.plan.commits, sent.plan.packs.len()), (2, 1), "{:?}", sent.plan);
    assert!(sent.plan.new_shallow_roots.is_empty() && sent.plan.drop_shallow_roots.is_empty(), "{:?}", sent.plan);

    let checked = git.check_prerequisites(&shallow, &merge, std::slice::from_ref(&merge)).unwrap();
    assert_eq!((checked.head_commit.as_ref(), &checked.shallow_roots), (Some(&b0), &boundary));
    assert!(checked.known_commits.contains(&first) && !checked.has_base, "{checked:?}");
    let cut = |receiver: &BaseCheck| git.build_bridge_for(&tmp.at("cache.git"), std::slice::from_ref(&merge), Some(&merge), receiver, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &tmp.at(&unique_name("cut-"))).unwrap();
    assert_eq!(cut(&checked).commits, 2);
    // Its HEAD says as much, of a node that says no more.
    assert_eq!(cut(&BaseCheck { known_commits: vec![], head_commit: Some(first.clone()), ..checked.clone() }).commits, 2);
    let mut many = boundary.clone();
    many.extend((many.len()..pill_proto::wire::GIT_HANDOFF_SHALLOW_ROOTS_MOST).map(|n| format!("{n:040x}")));
    for (what, receiver) in [
        ("a node from before", BaseCheck { known_commits: vec![], ..checked.clone() }),
        ("the very commit it lacks", BaseCheck { known_commits: vec![merge.clone()], ..checked.clone() }),
        ("boundary commits left unsaid", BaseCheck { shallow_roots: many, ..checked.clone() }),
    ] {
        let plan = cut(&receiver);
        assert_eq!(plan.commits, 5, "{what}: {plan:?}");
        assert!(plan.bytes > 2 << 20, "{what}: {plan:?}");
    }

    land(&git, &shallow, &sent, &bridge_packs(&sent.plan)).unwrap();
    sh(&shallow, &["fsck", "--full", "--no-progress"]);
    assert_eq!(shallow_of(&shallow), boundary);
    assert_eq!(sh(&shallow, &["merge-base", "HEAD", "refs/remotes/origin/main"]), b0);
    assert_eq!(count(&shallow, "HEAD..refs/remotes/origin/main"), 6);

    // A boundary commit it cannot say (its objects gone): nothing it holds
    // above the others is said either, as the hub would count on them all.
    let file = shallow.join(".git/shallow");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{text}{}\n", "e".repeat(40))).unwrap();
    let unsaid = git.check_prerequisites(&shallow, &merge, &[]).unwrap();
    assert!(unsaid.shallow_roots == boundary && unsaid.known_commits.is_empty(), "{unsaid:?}");
    std::fs::write(&file, text).unwrap();
    assert!(!git.check_prerequisites(&shallow, &merge, &[]).unwrap().known_commits.is_empty());

    // A tracking ref on a commit it cannot walk is passed over, the others
    // said; on one whose history breaks further down, none is: what the
    // others reach may be broken there too.
    let orphan = commit_file(&dev, "late.txt", "late\n", "L");
    let child = commit_file(&dev, "late.txt", "later\n", "L2");
    commit_file(&dev, "late.txt", "later still\n", "L3");
    let deep = commit_file(&dev, "late.txt", "last\n", "L4");
    let pack = tmp.at("deep.pack");
    pack_of(&dev, &format!("{deep}\n^{orphan}\n"), &pack);
    index_pack(&shallow, &pack);
    let torn = shallow.join(".git/refs/remotes/origin/torn");
    let whole = git.check_prerequisites(&shallow, &merge, &[]).unwrap().known_commits;
    std::fs::write(&torn, format!("{child}\n")).unwrap();
    let checked = git.check_prerequisites(&shallow, &merge, &[]).unwrap();
    assert!(checked.is_shallow && checked.known_commits == whole, "{checked:?}");
    std::fs::write(&torn, format!("{deep}\n")).unwrap();
    assert!(git.has_connected_commit(&shallow, &deep));
    let checked = git.check_prerequisites(&shallow, &merge, &[]).unwrap();
    assert!(checked.is_shallow && checked.known_commits.is_empty(), "{checked:?}");
}

/// What a shallow receiver says it holds is counted on for every commit asked
/// for or for none: one it says it lacks, reached by what it says it holds,
/// comes whole, with all between it and the others. So does it where a
/// boundary commit it names is itself asked for, however often it names the
/// rest.
#[test]
fn a_receiver_whose_word_reaches_one_commit_it_lacks_is_sent_every_one_whole() {
    let tmp = Dir::new("word-for-all");
    let git = Git::default();
    let (bare, dev, b0) = origin(&tmp);
    let shallow = sandbox(&tmp, "shallow", &bare);
    let lower = commit_file(&dev, "lower.txt", "lower\n", "T2");
    let between = commit_file(&dev, "between.txt", "between\n", "X");
    let upper = commit_file(&dev, "upper.txt", "upper\n", "T1");
    sh(&dev, &["checkout", "-q", "-b", "side", &b0]);
    let side = commit_file(&dev, "side.txt", "side\n", "S");
    sh(&dev, &["checkout", "-q", "main"]);
    sh(&dev, &["merge", "-q", "--no-ff", "-m", "merge", "side"]);
    let merge = sh(&dev, &["rev-parse", "HEAD"]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    let cut = |targets: &[&String], base: &String, receiver: &BaseCheck, out: &Path| {
        let targets: Vec<String> = targets.iter().map(|sha| (*sha).clone()).collect();
        git.build_bridge_for(&cache, &targets, Some(base), receiver, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, out).unwrap()
    };
    let says = |head: &String, known: &[&String]| BaseCheck { known_commits: known.iter().map(|sha| (*sha).clone()).collect(), ..shallow_check(Some(head), &[&b0]) };

    for (n, (targets, base, receiver)) in [
        (vec![&upper, &lower], &upper, says(&b0, &[&lower])),
        (vec![&lower, &upper], &lower, says(&b0, &[&lower])),
        (vec![&upper, &lower], &upper, says(&lower, &[])),
        (vec![&upper, &lower], &upper, says(&b0, &[&between])),
        // The base it says it lacks, though it is not asked for.
        (vec![&upper], &lower, says(&b0, &[&lower])),
    ]
    .into_iter()
    .enumerate()
    {
        let pack = tmp.at(&format!("word-{n}.pack"));
        let plan = cut(&targets, base, &receiver, &pack);
        assert_eq!((plan.commits, plan.new_shallow_roots.len()), (3, 0), "{n}: {plan:?}");
        let repo = tmp.at(&format!("lands-{n}"));
        sh(&tmp.0, &["clone", "-q", "--depth=1", "--branch", "main", &file_url(&shallow), repo.to_str().unwrap()]);
        index_pack(&repo, &pack);
        sh(&repo, &["update-ref", "refs/remotes/origin/main", &upper]);
        sh(&repo, &["fsck", "--full", "--strict", "--no-progress"]);
        assert_eq!(sh(&repo, &["show", &format!("{upper}:lower.txt")]), "lower");
    }

    // `side` named as a boundary commit and asked for too: its word on what
    // is above the boundary is not counted on, `b0` said once or twice.
    for roots in [vec![&b0, &side], vec![&b0, &b0, &side]] {
        let receiver = BaseCheck { shallow_roots: roots.into_iter().cloned().collect(), ..says(&b0, &[&upper]) };
        let plan = cut(&[&merge, &side], &merge, &receiver, &tmp.at(&unique_name("roots-")));
        assert_eq!(plan.commits, 5, "{receiver:?}: {plan:?}");
    }
    // Its word holding together, it is not sent what it holds.
    assert_eq!(cut(&[&merge, &side], &merge, &says(&b0, &[&upper]), &tmp.at("holds.pack")).commits, 2);
}

/// The hub's room is asked for only when a bridge is split, for no less than
/// it may take; refused, nothing is written.
#[test]
fn a_bridge_is_split_only_when_there_is_room_for_it() {
    let tmp = Dir::new("split-room");
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (bare, dev, _) = origin(&tmp);
    let shallow = sandbox(&tmp, "shallow", &bare);
    let tip = grow(&dev, 4);
    let git = |room: bool| {
        let asked = asked.clone();
        Git::default().with_split_room(std::sync::Arc::new(move |bytes| {
            asked.lock().unwrap().push(bytes);
            if room { Ok(Box::new(())) } else { Err("no room".to_owned()) }
        }))
    };
    let one = cut_for(&git(false), &tmp, &bare, &shallow, &tip, BridgeLimits::multipack(BRIDGE_COMMITS_MOST), false).unwrap();
    assert!(one.plan.packs.len() == 1 && asked.lock().unwrap().is_empty());
    std::fs::remove_file(tmp.at("one")).unwrap();
    assert_eq!(cut_for(&git(false), &tmp, &bare, &shallow, &tip, split(), false).err().unwrap(), "no room");
    assert!(nothing_left(&tmp) && !tmp.at("packs").exists());
    let several = cut_for(&git(true), &tmp, &bare, &shallow, &tip, split(), false).unwrap();
    let asked = asked.lock().unwrap();
    assert!(asked.len() == 2 && asked.iter().all(|bytes| *bytes >= several.plan.bytes / 2 && *bytes <= 2 * several.plan.bytes), "{asked:?} for {}", several.plan.bytes);
}

/// What an earlier cut for the same fetch left is gone before room is asked
/// for the next: it never counts against it.
#[test]
fn a_bridge_cut_again_asks_for_room_with_its_last_packs_gone() {
    let tmp = Dir::new("split-again");
    let (bare, dev, _) = origin(&tmp);
    let shallow = sandbox(&tmp, "shallow", &bare);
    let tip = grow(&dev, 4);
    let split_at = tmp.at("packs").join("split");
    let (looked, seen) = (split_at.clone(), std::sync::Arc::new(std::sync::Mutex::new(Vec::new())));
    let asked = seen.clone();
    let git = Git::default().with_split_room(std::sync::Arc::new(move |_| {
        asked.lock().unwrap().push(looked.exists());
        Ok(Box::new(()))
    }));
    for _ in 0..2 {
        let sent = cut_for(&git, &tmp, &bare, &shallow, &tip, split(), false).unwrap();
        assert!(sent.plan.packs.len() > 1 && sent.plan.packs.iter().all(|pack| pack.path.starts_with(&split_at) && pack.path.exists()), "{:?}", sent.plan);
    }
    assert_eq!(*seen.lock().unwrap(), [false, false]);
}

/// Within one pack it is one, as ever; and a receiver that takes one alone
/// is refused past it, with nothing written for several.
#[test]
fn a_bridge_within_one_pack_is_one_and_past_it_is_refused_to_a_receiver_of_one() {
    let tmp = Dir::new("one-pack");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let shallow = sandbox(&tmp, "shallow", &bare);
    let full = full_clone(&tmp, "full", &bare);
    // The tip comes in the bundle: a bridge of two files, then of three.
    let two = grow(&dev, 3);
    let tip = commit_bytes(&dev, "clip3.bin", &noise(700 << 10, 43), "M3");
    sh(&dev, &["push", "-q", "origin", "main"]);
    for repo in [&shallow, &full] {
        // Past twice what it takes, how much there is is said too.
        for (tip, said) in [(&two, None), (&tip, Some(3 << 20))] {
            let why = cut_for(&git, &tmp, &bare, repo, tip, BridgeLimits::single(BRIDGE_COMMITS_MOST, 1 << 20), false).err().unwrap();
            assert!(why.contains("past the 1 MiB the hub sends") && pill_git_handoff::is_past_bridge_bytes(&why), "{why}");
            assert_eq!(pill_git_handoff::bridge_disk_said(&why), said, "{why}");
            assert!(nothing_left(&tmp) && !tmp.at("packs").exists());
        }
        let sent = cut_for(&git, &tmp, &bare, repo, &tip, BridgeLimits::multipack(BRIDGE_COMMITS_MOST), false).unwrap();
        assert_eq!((sent.plan.packs.len(), &sent.plan.packs[0].path), (1, &tmp.at("one")));
        assert!(!tmp.at("packs").exists());
        land(&git, repo, &sent, &bridge_packs(&sent.plan)).unwrap();
        std::fs::remove_file(tmp.at("one")).unwrap();
    }
}

/// One file larger than a pack is split at comes in a pack of its own, up to
/// the most one pack may be; past that, or past what they may take together
/// or number, the bridge is refused and nothing is left.
#[test]
fn a_file_past_the_split_has_a_pack_of_its_own_and_every_limit_refuses_cleanly() {
    let tmp = Dir::new("limits");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let repos = [sandbox(&tmp, "shallow", &bare), full_clone(&tmp, "full", &bare)];
    commit_bytes(&dev, "film.bin", &noise(3 << 20, 9), "film");
    let tip = grow(&dev, 3);
    // The bridge: 3 MiB, and two of 700 KiB.
    for repo in &repos {
        for (limits, said) in [
            (BridgeLimits { max_single_pack_bytes: 2 << 20, ..split() }, "one file in the bridge packs to 4 MiB, past the 2 MiB the hub sends in one pack"),
            // Known from the cache's disk, before a pack is written.
            (BridgeLimits { max_total_bytes: 2 << 20, ..split() }, "the bridge would be \u{2248}5 MiB, past the 2 MiB the hub sends"),
            (BridgeLimits { max_total_bytes: 3 << 20, ..split() }, "the bridge's packs are 5 MiB, past the 3 MiB the hub sends"),
            (BridgeLimits { max_packs: 2, ..split() }, "past the 2 the hub sends"),
        ] {
            let why = cut_for(&git, &tmp, &bare, repo, &tip, limits, false).err().unwrap();
            assert!(why.contains(said), "{why}");
            assert!(nothing_left(&tmp), "{said}");
        }
        let sent = cut_for(&git, &tmp, &bare, repo, &tip, split(), false).unwrap();
        assert_eq!(sent.plan.packs.iter().filter(|pack| pack.bytes > 3 << 20).count(), 1, "{:?}", sent.plan);
        land(&git, repo, &sent, &bridge_packs(&sent.plan)).unwrap();
        sh(repo, &["fsck", "--full", "--no-progress"]);
        pill_git_handoff::remove_packs_dir(&tmp.at("packs"));
        assert!(!tmp.at("packs").exists());
    }
}

/// What a sync or a fetch of a branch brings the hub's cache stays the pack
/// it came in, however few its objects: a bridge is copied out of it, where
/// loose files would each be compressed anew.
#[test]
fn what_the_cache_fetches_stays_the_pack_it_came_in() {
    let tmp = Dir::new("kept-packs");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let cache = tmp.at("cache.git");
    let packs = || pack_files(&cache).iter().filter(|path| path.extension().is_some_and(|ext| ext == "pack")).count();
    git.sync_cache(&cache, &local(&bare)).unwrap();
    assert_eq!((packs(), loose_folders(&cache)), (1, 0));
    let more = |name: &str| {
        commit_bytes(&dev, name, &noise(1 << 20, 9), name);
        sh(&dev, &["push", "-q", "origin", "main"]);
    };
    more("one.bin");
    git.fetch_origin_ref(&cache, &local(&bare), Some("main"), None).unwrap();
    assert_eq!((packs(), loose_folders(&cache)), (2, 0));
    more("two.bin");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    assert_eq!((packs(), loose_folders(&cache)), (3, 0));
}

/// However many packs the fetches before it left, past the fifty git itself
/// lets be, a fetch by branch or commit or a sync never has git join them,
/// which writes all the cache anew while its caller waits: every pack stays
/// as it came. A clean-up, asked for apart from them, does.
#[cfg(unix)]
#[test]
fn no_fetch_past_the_fiftieth_has_the_cache_packed_anew() {
    let tmp = Dir::new("many-fetches");
    let (git, log) = logging_git(&tmp);
    let (bare, dev, _) = origin(&tmp);
    let remote = local(&bare);
    let cache = tmp.at("cache.git");
    let packs = || pack_files(&cache).into_iter().filter(|path| path.extension().is_some_and(|ext| ext == "pack")).collect::<std::collections::BTreeSet<_>>();
    git.sync_cache(&cache, &remote).unwrap();
    let mut held = packs();
    let mut tip = String::new();
    for n in 1..=60 {
        tip = commit_file(&dev, "more.txt", &format!("{n}\n"), &format!("M{n}"));
        sh(&dev, &["push", "-q", "origin", "main"]);
        match n % 3 {
            0 => git.sync_cache(&cache, &remote).unwrap(),
            1 => drop(git.fetch_origin_ref(&cache, &remote, Some("main"), None).unwrap()),
            _ => drop(git.fetch_origin_commit(&cache, &remote, &tip).unwrap()),
        }
        let now = packs();
        assert!(now.len() == held.len() + 1 && now.is_superset(&held), "fetch {n}: {} packs, then {}", held.len(), now.len());
        held = now;
    }
    let upkeep = || std::fs::read_to_string(&log).unwrap().lines().filter(|line| ["gc --", "repack", "maintenance run"].iter().any(|did| line.contains(did))).count();
    assert_eq!((held.len(), upkeep()), (61, 0));

    git.clean_up(&cache);
    assert_eq!((packs().len(), upkeep()), (1, 1), "due all along, and done once asked for");
    assert!(git.has_commit(&cache, &tip));
}

/// A full checkout is sent edits of large files as what changed, in one pack
/// against what it holds, whatever they take in the cache (which holds the
/// newest version of each whole): more than one pack carries, or than all a
/// fetch's packs may.
#[test]
fn a_full_checkout_is_sent_edits_of_large_files_as_one_thin_pack() {
    let tmp = Dir::new("thin-edits");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    for i in 0..10 {
        commit_bytes(&dev, &format!("eval{i}.bin"), &noise(700 << 10, 200 + i), &format!("E{i}"));
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let full = full_clone(&tmp, "full", &bare);
    for i in 0..10u64 {
        let mut body = noise(700 << 10, 200 + i);
        body.extend_from_slice(b"edited");
        std::fs::write(dev.join(format!("eval{i}.bin")), body).unwrap();
    }
    sh(&dev, &["commit", "-q", "-a", "-m", "edit all"]);
    let tip = commit_file(&dev, "tip.txt", "tip\n", "tip");
    sh(&dev, &["push", "-q", "origin", "main"]);
    for total in [16u64 << 20, 4 << 20, 3 << 20] {
        let limits = BridgeLimits { max_pack_bytes: 1 << 20, max_total_bytes: total, ..split() };
        let sent = cut_for(&git, &tmp, &bare, &full, &tip, limits, false).unwrap();
        assert_eq!(sent.plan.packs.len(), 1);
        assert!(sent.plan.packs[0].bytes < 100 << 10);
        pill_git_handoff::remove_packs_dir(&tmp.at("packs"));
    }
}

/// The same from a cache git has cleaned up, which leaves a reachability
/// bitmap there: it has git send what it holds as it lies, and the cache holds
/// the newest version of each whole, both having come in its first fetch.
#[test]
fn a_full_checkout_is_sent_edits_as_one_thin_pack_from_a_cache_cleaned_up() {
    let tmp = Dir::new("thin-edits-bitmap");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    for i in 0..4 {
        commit_bytes(&dev, &format!("eval{i}.bin"), &noise(700 << 10, 400 + i), &format!("E{i}"));
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let full = full_clone(&tmp, "full", &bare);
    for i in 0..4u64 {
        commit_bytes(&dev, &format!("eval{i}.bin"), &[noise(700 << 10, 400 + i).as_slice(), b"edited"].concat(), &format!("edit {i}"));
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let cache = tmp.at("cache.git");
    git.sync_cache(&cache, &local(&bare)).unwrap();
    // A second pack: a clean-up is due.
    let tip = commit_file(&dev, "tip.txt", "tip\n", "tip");
    sh(&dev, &["push", "-q", "origin", "main"]);
    git.sync_cache(&cache, &local(&bare)).unwrap();
    clean_up_due(&cache);
    git.clean_up(&cache);
    let with = |ext: &str| pack_files(&cache).iter().filter(|path| path.extension().is_some_and(|e| e == ext)).count();
    assert_eq!((with("pack"), with("bitmap")), (1, 1), "cleaned up, and a bitmap left");
    for i in 0..4 {
        let newest = sh(&dev, &["rev-parse", &format!("{tip}:eval{i}.bin")]);
        assert_eq!(delta_base_of(&cache, &newest), None, "eval{i}.bin is held whole");
    }

    let sent = cut_for(&git, &tmp, &bare, &full, &tip, split(), false).unwrap();
    assert!(sent.plan.packs.len() == 1 && sent.plan.bytes < 100 << 10, "{:?}", sent.plan);
    land(&git, &full, &sent, &bridge_packs(&sent.plan)).unwrap();
    assert_eq!(sh(&full, &["rev-parse", "refs/remotes/origin/main"]), tip);
    sh(&full, &["fsck", "--full", "--no-progress"]);
}

/// The same once they are a lot, past all a fetch's packs may take: each
/// compared with one other alone, which finds its older self still, and the
/// checkout is whole with it.
#[cfg(unix)]
#[test]
fn a_full_checkout_is_sent_edits_of_a_lot_as_one_thin_pack_without_a_long_search() {
    let tmp = Dir::new("thin-edits-lot");
    let (git, log) = logging_git(&tmp);
    let (bare, dev, _) = origin(&tmp);
    let body = |n: u64| noise(12 << 20, 300 + n);
    for n in 0..4 {
        commit_bytes(&dev, &format!("eval{n}.bin"), &body(n), &format!("E{n}"));
    }
    sh(&dev, &["push", "-q", "origin", "main"]);
    let full = full_clone(&tmp, "full", &bare);
    for n in 0..4 {
        commit_bytes(&dev, &format!("eval{n}.bin"), &[body(n).as_slice(), b"edited"].concat(), &format!("edit {n}"));
    }
    let tip = commit_file(&dev, "tip.txt", "tip\n", "tip");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let limits = BridgeLimits { max_pack_bytes: 2 << 20, max_total_bytes: 4 << 20, ..split() };
    let sent = cut_for(&git, &tmp, &bare, &full, &tip, limits, false).unwrap();
    let ran = std::fs::read_to_string(&log).unwrap();
    let cuts: Vec<&str> = ran.lines().filter(|line| line.contains("pack-objects ")).collect();
    assert!(cuts.len() == 1 && cuts[0].contains("--thin") && cuts[0].contains("--window=1"), "{cuts:?}");
    assert!(sent.plan.packs.len() == 1 && sent.plan.bytes < 1 << 20, "{:?}", sent.plan);
    land(&git, &full, &sent, &bridge_packs(&sent.plan)).unwrap();
    assert_eq!(sh(&full, &["rev-parse", "refs/remotes/origin/main"]), tip);
    sh(&full, &["fsck", "--full", "--no-progress"]);
}

/// What takes twice one pack's bytes in the cache is cut into several at
/// once for a shallow checkout, never first into one that is thrown away;
/// what may still fit one is tried in one, as all is for a full checkout,
/// which may need but what changed.
#[cfg(unix)]
#[test]
fn a_bridge_far_past_one_pack_is_tried_in_one_only_for_a_full_checkout() {
    let tmp = Dir::new("far-past-one");
    let (git, log) = logging_git(&tmp);
    let (bare, dev, _) = origin(&tmp);
    let repos = [sandbox(&tmp, "shallow", &bare), full_clone(&tmp, "full", &bare)];
    // Three files of 700 KiB in the bridge.
    let tip = grow(&dev, 4);
    for (repo, far) in repos.iter().zip([0, 1]) {
        for (most, tried, packs) in [(1 << 20, far, 3), (3 << 19, 1, 2), (4 << 20, 1, 1)] {
            let _ = std::fs::remove_file(&log);
            let sent = cut_for(&git, &tmp, &bare, repo, &tip, BridgeLimits { max_pack_bytes: most, ..split() }, false).unwrap();
            let ran = std::fs::read_to_string(&log).unwrap();
            let cuts = |with: &str| ran.lines().filter(|line| line.contains("pack-objects") && line.contains(with)).count();
            assert_eq!((cuts("--stdout"), cuts("--max-pack-size"), sent.plan.packs.len()), (tried, usize::from(packs > 1), packs), "split at {most}: {ran}");
            pill_git_handoff::remove_packs_dir(&tmp.at("packs"));
        }
    }
}

/// Origin's `main` several commits of large files on from a shallow checkout,
/// never asked to be unshallowed: git compares each with one other alone in
/// the bridge and in the bundle, where it is a lot and fits as it lies in the
/// cache; the checkout is joined to it, and is as it was but for the ref. A
/// little, or what a receiver of one pack takes, is packed as ever.
#[cfg(unix)]
#[test]
fn a_large_update_of_several_commits_is_packed_without_a_long_search_and_lands_shallow() {
    let tmp = Dir::new("large-update");
    let (git, log) = logging_git(&tmp);
    let (bare, dev, b0) = origin(&tmp);
    let (shallow, full) = (sandbox(&tmp, "shallow", &bare), full_clone(&tmp, "full", &bare));
    // Git as it stores such files, only sooner.
    for repo in [&bare, &dev] {
        sh(repo, &["config", "core.bigFileThreshold", "1m"]);
    }
    // Whether each bundle, then each bridge, was asked for with one neighbour.
    let asked = || {
        let ran = std::fs::read_to_string(&log).unwrap();
        std::fs::remove_file(&log).unwrap();
        let of = |command: &str, near: &str| ran.lines().filter(|line| line.contains(command)).map(|line| line.contains(near)).collect::<Vec<_>>();
        (of(" bundle create ", "pack.window=1"), of("pack-objects ", "--window=1"))
    };
    let multipack = BridgeLimits::multipack(BRIDGE_COMMITS_MOST);
    let tip = grow(&dev, 3);
    cut_for(&git, &tmp, &bare, &shallow, &tip, multipack, false).unwrap();
    assert_eq!(asked(), (vec![false], vec![false]), "a little");

    for n in 1..=2 {
        commit_bytes(&dev, &format!("part-0{n}.bin"), &noise(17 << 20, 90 + n), &format!("L{n}"));
    }
    std::fs::write(dev.join("part-03.bin"), noise(17 << 20, 93)).unwrap();
    sh(&dev, &["add", "--", "part-03.bin"]);
    let tip = commit_bytes(&dev, "part-04.bin", &noise(17 << 20, 94), "L3");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let was = || (sh(&shallow, &["rev-parse", "HEAD"]), sh(&shallow, &["status", "--porcelain"]), sh(&shallow, &["for-each-ref", "refs/heads"]));
    let before = was();
    let one = BridgeLimits::single(BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST);
    let cut = BridgeLimits { max_pack_bytes: 16 << 20, ..multipack };
    // Cut: what is small, either large file alone, and what is left.
    for (repo, limits, near, packs) in [(&shallow, one, false, 1), (&full, multipack, true, 1), (&shallow, cut, true, 4)] {
        let sent = cut_for(&git, &tmp, &bare, repo, &tip, limits, false).unwrap();
        assert_eq!((sent.plan.commits, sent.plan.packs.len()), (5, packs), "{:?}", sent.plan);
        assert_eq!(asked(), (vec![true], vec![near]), "{packs} packs");
        if near {
            land(&git, repo, &sent, &bridge_packs(&sent.plan)).unwrap();
            assert_eq!(sh(repo, &["rev-parse", "refs/remotes/origin/main"]), tip);
            assert_eq!(sh(repo, &["merge-base", "HEAD", "refs/remotes/origin/main"]), b0);
            sh(repo, &["fsck", "--full", "--no-progress"]);
        }
    }
    assert!(is_shallow(&shallow) && before == was(), "{:?}", was());
}

/// Every pack is checked before the repository is touched: one changed, one
/// too large, all too large together, or too many. One git cannot read, its
/// digest right, leaves the shallow boundary where it was.
#[test]
fn a_bridge_with_one_bad_pack_leaves_the_checkout_as_it_was() {
    let tmp = Dir::new("bad-pack");
    let git = Git::default();
    let (bare, dev, _) = origin(&tmp);
    let repo = sandbox(&tmp, "shallow", &bare);
    let tip = grow(&dev, 4);
    let sent = cut_for(&git, &tmp, &bare, &repo, &tip, split(), false).unwrap();
    let good = bridge_packs(&sent.plan);
    let held = || (sh(&repo, &["count-objects", "-v"]), shallow_of(&repo));
    let before = held();

    for i in 0..good.len() {
        let mut packs = good.clone();
        packs[i].1 = "0".repeat(64);
        assert!(land(&git, &repo, &sent, &packs).unwrap_err().contains("digest does not match"), "pack {i}");
        assert_eq!(held(), before);
    }
    let named = |sha: &str| vec![good[0].clone(), (good[1].0.clone(), sha.to_owned())];
    assert!(land(&git, &repo, &sent, &named("not a digest")).is_err());
    // (Sparse: nothing that large is written.)
    let sparse = |name: &str, bytes: u64| {
        let at = tmp.at(name);
        std::fs::File::create(&at).unwrap().set_len(bytes).unwrap();
        (at, "0".repeat(64))
    };
    let large = sparse("large", GIT_HANDOFF_BRIDGE_SINGLE_MOST + 1);
    assert!(land(&git, &repo, &sent, &[good[0].clone(), large]).unwrap_err().contains("is 513 MiB, past the 512 MiB"));
    let half = sparse("half", GIT_HANDOFF_BRIDGE_SINGLE_MOST);
    assert!(land(&git, &repo, &sent, &[good[0].clone(), half.clone(), half]).unwrap_err().contains("past the 1024 MiB"));
    let many = vec![good[0].clone(); GIT_HANDOFF_BRIDGE_PACKS_MOST + 1];
    assert!(land(&git, &repo, &sent, &many).unwrap_err().contains("at most 32 packs, not 33"));
    assert_eq!(held(), before);

    // The one with the commits, installed last: every other is in by then.
    let junk = tmp.at("junk");
    std::fs::write(&junk, "not a pack").unwrap();
    let mut packs = good.clone();
    packs[0] = (junk.clone(), sha256_file(&junk).unwrap());
    assert!(land(&git, &repo, &sent, &packs).unwrap_err().contains("could not be installed"));
    assert_eq!(shallow_of(&repo), before.1);
    sh(&repo, &["rev-list", "--objects", "--quiet", "HEAD"]);
    // And the right ones land over what that left.
    land(&git, &repo, &sent, &good).unwrap();
    sh(&repo, &["fsck", "--full", "--no-progress"]);
}

/// Every point an install of several packs may end at, short of the last,
/// leaves what it was for still missing: asked again it is bridged again, and
/// is whole. `receiver` makes a checkout of the name it is given.
fn ends_midway_and_is_bridged_again(tmp: &Dir, bare: &Path, tip: &str, unshallow: bool, receiver: &dyn Fn(&str) -> PathBuf) {
    let git = Git::default();
    let cache = tmp.at("cache.git");
    let junk = tmp.at("junk");
    std::fs::write(&junk, "not a pack").unwrap();
    let many = cut_for(&git, tmp, bare, &receiver("counted"), tip, split(), unshallow).unwrap().plan.packs.len();
    assert!(many > 2, "enough to end between: {many}");
    for bad in 0..many {
        let repo = receiver(&format!("ends-at-{bad}"));
        let sent = cut_for(&git, tmp, bare, &repo, tip, split(), unshallow).unwrap();
        let holds_commit = |pack: &Path| sh(&cache, &["verify-pack", "-v", pack.to_str().unwrap()]).lines().any(|line| line.split_whitespace().nth(1) == Some("commit"));
        let with_commits: Vec<bool> = sent.plan.packs.iter().map(|pack| holds_commit(&pack.path)).collect();
        assert!(with_commits[0] && !with_commits[1..].contains(&true), "every commit in the first pack: {with_commits:?}");
        let (needs, _) = bundle_header(&sent.bundle).unwrap();
        let base = sh(&cache, &["rev-parse", &format!("{tip}^1")]);
        let asked = || {
            let checked = git.check_prerequisites(&repo, &base, &needs).unwrap();
            (checked.has_base, checked.missing_prerequisites, checked.shallow_roots)
        };
        let held = || std::fs::read_dir(repo.join(".git/objects/pack")).unwrap().flatten().filter(|entry| entry.path().extension().is_some_and(|ext| ext == "pack")).count();
        let (before, packs_before) = (asked(), held());
        assert!(!before.1.is_empty());

        // One git cannot read in this pack's place: those after it are in.
        let mut packs = bridge_packs(&sent.plan);
        packs[bad] = (junk.clone(), sha256_file(&junk).unwrap());
        assert!(land(&git, &repo, &sent, &packs).unwrap_err().contains("could not be installed"));
        assert_eq!(held() - packs_before, many - 1 - bad, "installed from the last to the first");
        assert_eq!(asked(), before, "ended at {bad}: still missing");

        // Asked and cut again, as the hub does, never the old plan.
        for again in 0.. {
            assert!(again < 5, "it deepens each time");
            let sent = cut_for(&git, tmp, bare, &repo, tip, split(), unshallow).unwrap();
            land(&git, &repo, &sent, &bridge_packs(&sent.plan)).unwrap();
            if !unshallow || !is_shallow(&repo) {
                break;
            }
        }
        sh(&repo, &["fsck", "--full", "--no-progress"]);
        sh(&repo, &["rev-list", "--objects", "--quiet", "refs/remotes/origin/main"]);
        assert_eq!(sh(&repo, &["rev-parse", "refs/remotes/origin/main"]), tip);
    }
}

#[test]
fn an_install_ended_midway_is_bridged_again_in_a_shallow_and_a_full_checkout() {
    let tmp = Dir::new("midway");
    let (bare, dev, _) = origin(&tmp);
    // Origin as it was, for checkouts from before.
    let early = tmp.at("early.git");
    sh(&tmp.0, &["clone", "-q", "--bare", &file_url(&bare), early.to_str().unwrap()]);
    let tip = grow(&dev, 4);
    // (git packs a tagged commit before others that are not.)
    sh(&dev, &["tag", "v1", "HEAD~2"]);
    sh(&dev, &["push", "-q", "origin", "v1"]);
    ends_midway_and_is_bridged_again(&tmp, &bare, &tip, false, &|name| sandbox(&tmp, &format!("shallow-{name}"), &early));
    ends_midway_and_is_bridged_again(&tmp, &bare, &tip, false, &|name| full_clone(&tmp, &format!("full-{name}"), &early));
}

/// So for an unshallowing over a merge of two commits each with files of its
/// own, which are listed commit by commit.
#[test]
fn an_unshallow_ended_midway_is_bridged_again() {
    let tmp = Dir::new("midway-deep");
    let (bare, dev, b0) = origin(&tmp);
    let clips = |name: &str, seed: u64| {
        for n in 0..2 {
            std::fs::write(dev.join(format!("{name}{n}.bin")), noise(700 << 10, seed + n)).unwrap();
        }
        sh(&dev, &["add", "."]);
        sh(&dev, &["commit", "-q", "-m", name]);
    };
    clips("clip-main", 80);
    sh(&dev, &["checkout", "-q", "-b", "side", &b0]);
    clips("clip-side", 90);
    sh(&dev, &["checkout", "-q", "main"]);
    sh(&dev, &["merge", "-q", "--no-ff", "--no-commit", "side"]);
    sh(&dev, &["rm", "-q", "-f", "clip*.bin"]);
    sh(&dev, &["commit", "-q", "-m", "merged"]);
    sh(&dev, &["push", "-q", "origin", "main"]);
    let tip = sh(&dev, &["rev-parse", "HEAD"]);
    ends_midway_and_is_bridged_again(&tmp, &bare, &tip, true, &|name| sandbox(&tmp, name, &bare));
}

/// A checkout over one commit past what a pack carries is unshallowed all
/// the same, that commit's window alone in several packs; to a receiver of
/// one pack it is refused as ever.
#[test]
fn an_unshallow_over_a_commit_past_one_pack_carries_it_in_several() {
    // A little past one pack, and past twice it (told from the disk alone).
    for files in [2u64, 4] {
        let tmp = Dir::new("giant");
        let git = Git::default();
        let (bare, dev, _) = origin(&tmp);
        for n in 0..files {
            std::fs::write(dev.join(format!("clip{n}.bin")), noise(700 << 10, 60 + n)).unwrap();
        }
        sh(&dev, &["add", "."]);
        sh(&dev, &["commit", "-q", "-m", "giant"]);
        sh(&dev, &["rm", "-q", "clip*.bin"]);
        let tip = commit_file(&dev, "after.txt", "x\n", "after");
        sh(&dev, &["push", "-q", "origin", "main"]);
        let repo = sandbox(&tmp, "recv", &bare);
        let why = cut_for(&git, &tmp, &bare, &repo, &tip, BridgeLimits::single(UNSHALLOW_COMMITS_MOST, 1 << 20), true).err().unwrap();
        assert!(why.contains("would exceed the 1 MiB the hub carries") && pill_git_handoff::is_past_bridge_bytes(&why), "{why}");
        assert_eq!(pill_git_handoff::bridge_disk_said(&why), (files == 4).then_some(3 << 20), "{why}");
        let small = BridgeLimits { max_total_bytes: 1 << 20, ..split() };
        let why = cut_for(&git, &tmp, &bare, &repo, &tip, small, true).err().unwrap();
        assert!(why.contains("past the 1 MiB the hub sends") && why.contains("fetch-depth: 0"), "{why}");
        assert!(nothing_left(&tmp));

        let mut cuts = Vec::new();
        while is_shallow(&repo) {
            assert!(cuts.len() < 5, "it deepens each time: {cuts:?}");
            let sent = cut_for(&git, &tmp, &bare, &repo, &tip, split(), true).unwrap();
            land(&git, &repo, &sent, &bridge_packs(&sent.plan)).unwrap();
            sh(&repo, &["fsck", "--full", "--no-progress"]);
            cuts.push(sent.plan.packs.len());
        }
        assert!(cuts[0] > 1 && cuts[1..].iter().all(|packs| *packs == 1), "the giant commit's window alone is split: {cuts:?}");
        assert_eq!(count(&repo, "HEAD"), 4);
    }
}

/// A base check of the all-zero commit asks only which repository a folder
/// is: its root, `origin` and shallowness are said as ever, its history not
/// walked (no HEAD, boundary or shared commit named). With a prerequisite
/// it is a base check like any other, and a folder in no repository is
/// still refused.
#[test]
fn a_check_of_the_all_zero_commit_says_only_which_repository_it_is() {
    let tmp = Dir::new("origin-only");
    let git = Git::default();
    let (bare, dev) = bare_origin(&tmp);
    commit_file(&dev, "README.md", "hello\n", "one");
    commit_file(&dev, "README.md", "hello again\n", "two");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let head = sh(&dev, &["rev-parse", "HEAD"]);
    let shallow = sandbox(&tmp, "recv", &bare);
    for (repo, is_shallow) in [(&dev, false), (&shallow, true)] {
        let full = git.check_prerequisites(repo, &head, &[]).unwrap();
        let only = git.check_prerequisites(repo, ZERO_OID, &[]).unwrap();
        assert!(only.origin_url.is_some());
        assert_eq!((&only.origin_url, &only.root_dir, only.is_shallow), (&full.origin_url, &full.root_dir, is_shallow));
        assert!(!only.has_base && only.head_commit.is_none() && only.shallow_roots.is_empty() && only.known_commits.is_empty(), "{only:?}");
        assert!(full.has_base && full.shallow_roots.is_empty() != is_shallow && full.known_commits == [head.clone()], "{full:?}");
        let asked = git.check_prerequisites(repo, ZERO_OID, std::slice::from_ref(&head)).unwrap();
        assert!(!asked.has_base && asked.missing_prerequisites.is_empty() && asked.head_commit.as_deref() == Some(head.as_str()), "{asked:?}");
    }
    let none = tmp.at("no-repository");
    std::fs::create_dir_all(&none).unwrap();
    assert!(git.check_prerequisites(&none, ZERO_OID, &[]).unwrap_err().contains("is in no Git working tree"));
}
