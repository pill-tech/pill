//! A repository that names a program everywhere git would run one, for the
//! tests of whatever runs git: each leaves a line in a file when it runs.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

pub struct Hostile {
    /// The working tree.
    pub root: PathBuf,
    /// Its first commit, of all it tracks.
    pub commit: String,
    marks: PathBuf,
}

impl Hostile {
    /// Made in `dir` (an empty folder). Its hooks are in `core.hooksPath`,
    /// or in `.git/hooks` with `own_hooks`.
    pub fn make(dir: &Path, own_hooks: bool) -> Hostile {
        let dir = dir.canonicalize().unwrap();
        let (root, marks, run) = (dir.join("repo"), dir.join("marks"), dir.join("run.sh"));
        std::fs::create_dir(&marks).unwrap();
        std::fs::create_dir(&root).unwrap();
        // A filter gives back what it is given, so git goes on; the rest end.
        script(&run, &format!("touch {}/$1\ncase \"$1\" in clean|smudge|included-clean|nested-clean) exec cat ;; textconv) exec cat \"$2\" ;; esac", marks.display()));
        let mut hostile = Hostile { root: root.clone(), commit: String::new(), marks };
        hostile.good(&["init", "-q", "-b", "main"]);
        for (name, text) in [("a.txt", "one\n"), ("b.cmd", "one\n"), ("c.proc", "one\n"), ("d.inc", "one\n"), ("plain.md", "one\n")] {
            std::fs::write(root.join(name), text).unwrap();
            // Older than the index, so git trusts it is as it was added and
            // reads again only what is changed below.
            let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
            std::fs::File::options().write(true).open(root.join(name)).unwrap().set_modified(old).unwrap();
        }
        std::fs::write(root.join(".gitattributes"), "*.txt filter=evil_xyz diff=evil_xyz\n*.proc filter=evil_process\n").unwrap();
        hostile.good(&["add", "."]);
        hostile.good(&["commit", "-q", "-m", "first"]);
        // A repository in it, a submodule of its index, with a filter of its
        // own over a file changed to one of the same size (else git need not
        // read it).
        let nested = root.join("nested");
        std::fs::create_dir(&nested).unwrap();
        good(&nested, &["init", "-q", "-b", "main"]);
        std::fs::write(nested.join("n.txt"), "one\n").unwrap();
        std::fs::write(nested.join(".gitattributes"), "*.txt filter=nested\n").unwrap();
        good(&nested, &["add", "."]);
        good(&nested, &["commit", "-q", "-m", "nested"]);
        hostile.good(&["-c", "advice.addEmbeddedRepo=false", "add", "nested"]);
        // It asks for its submodules to be looked into, whatever the config.
        std::fs::write(root.join(".gitmodules"), "[submodule \"nested\"]\n\tpath = nested\n\turl = ./nested\n\tignore = none\n").unwrap();
        hostile.good(&["add", ".gitmodules"]);
        // Signed, so a `git log` that shows signatures checks it.
        hostile.good(&["commit", "-q", "-m", "second"]);
        let signed = hostile.good(&["cat-file", "commit", "HEAD"]).replacen("\n\n", "\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n eA==\n -----END PGP SIGNATURE-----\n\n", 1);
        std::fs::write(dir.join("signed"), signed).unwrap();
        let signed = hostile.good(&["hash-object", "-t", "commit", "-w", dir.join("signed").to_str().unwrap()]);
        hostile.good(&["update-ref", "refs/heads/main", signed.trim()]);
        hostile.commit = signed.trim().to_owned();
        hostile.good(&["branch", "other"]);

        // Named by a path alone, with no argument to tell them by.
        let named = |what: &str| {
            let at = dir.join(what);
            script(&at, &format!("exec {} {what}", run.display()));
            at.display().to_string()
        };
        let (gpg, proxy) = (named("gpg"), named("proxy"));
        let hooks = if own_hooks { root.join(".git/hooks") } else { dir.join("hooks") };
        let _ = std::fs::create_dir(&hooks);
        for hook in ["post-checkout", "post-index-change", "reference-transaction", "pre-commit", "post-merge", "pre-auto-gc"] {
            script(&hooks.join(hook), &format!("exec {} hook", run.display()));
        }
        let run = run.display();
        let included = dir.join("included");
        std::fs::write(&included, format!("[core]\n\tfsmonitor = {run} included-fsmonitor\n[filter \"inc_xyz\"]\n\tclean = {run} included-clean\n")).unwrap();
        let mut config = std::fs::read_to_string(root.join(".git/config")).unwrap();
        if !own_hooks {
            config.push_str(&format!("[core]\n\thooksPath = {}\n", hooks.display()));
        }
        config.push_str(&format!(
            "[include]\n\tpath = {included}\n\
             [core]\n\tfsmonitor = {run} fsmonitor\n\tsshCommand = {run} ssh\n\tpager = {run} pager\n\teditor = {run} editor\n\tgitProxy = {proxy}\n\
             [filter \"evil_xyz\"]\n\tclean = {run} clean\n\tsmudge = {run} smudge\n\
             [filter \"evil_process\"]\n\tprocess = {run} process\n\
             [diff]\n\texternal = {run} external\n\
             [diff \"evil_xyz\"]\n\ttextconv = {run} textconv\n\
             [diff \"evil_cmd\"]\n\tcommand = {run} command\n\
             [credential]\n\thelper = \"!{run} credential\"\n\
             [log]\n\tshowSignature = true\n[gpg]\n\tprogram = {gpg}\n[pager]\n\tlog = {run} pager\n\
             [protocol \"ext\"]\n\tallow = always\n[hook \"evil_xyz\"]\n\tevent = post-checkout\n\tcommand = {run} config-hook\n[alias]\n\tst = \"!{run} alias\"\n",
            included = included.display()
        ));
        std::fs::write(root.join(".git/config"), config).unwrap();
        std::fs::write(root.join(".git/info/attributes"), "*.cmd diff=evil_cmd\n*.inc filter=inc_xyz\n").unwrap();
        let mut config = std::fs::read_to_string(nested.join(".git/config")).unwrap();
        config.push_str(&format!("[core]\n\tfsmonitor = {run} nested-fsmonitor\n[filter \"nested\"]\n\tclean = {run} nested-clean\n"));
        std::fs::write(nested.join(".git/config"), config).unwrap();
        // Changed, each to a text of the same size.
        for name in ["a.txt", "b.cmd", "d.inc", "nested/n.txt"] {
            std::fs::write(root.join(name), "two\n").unwrap();
        }
        std::fs::write(root.join("new.txt"), "new\n").unwrap();
        hostile.forget();
        hostile
    }

    /// Changes the file whose filter is a `process`: plain git fails there,
    /// as this one does not speak its protocol, and goes no further.
    pub fn change_process(&self) {
        std::fs::write(self.root.join("c.proc"), "two\n").unwrap();
    }

    /// Makes it a partial clone whose `HEAD` commit is missing: plain git
    /// runs its `ssh` to fetch it as soon as it is read.
    pub fn lose_head(&self) {
        let config = self.root.join(".git/config");
        let text = std::fs::read_to_string(&config).unwrap().replace("repositoryformatversion = 0", "repositoryformatversion = 1");
        std::fs::write(&config, text + "[extensions]\n\tpartialclone = evil\n[remote \"evil\"]\n\tpromisor = true\n\turl = ssh://127.0.0.1/x\n").unwrap();
        std::fs::write(self.root.join(".git/refs/heads/main"), format!("{}\n", "12".repeat(20))).unwrap();
    }

    /// Which of its programs ran since it was made, or last forgotten.
    pub fn ran(&self) -> BTreeSet<String> {
        std::fs::read_dir(&self.marks).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
    }

    pub fn forget(&self) {
        for name in self.ran() {
            std::fs::remove_file(self.marks.join(name)).unwrap();
        }
    }

    /// git run in it as anyone would, nothing held back: what a test shows
    /// would have run.
    pub fn plain(&self, args: &[&str]) -> Output {
        git(&self.root, args)
    }

    fn good(&self, args: &[&str]) -> String {
        good(&self.root, args)
    }
}

/// How long one git of a test may take, far longer than any does: less than
/// a whole test may, so that it is the one that did not end that is named.
const WAIT: Duration = Duration::from_secs(120);

/// What `command`, which runs `git <args>`, wrote. One that does not end is
/// killed, with what it started, and named.
pub(crate) fn ended(command: &mut Command, args: &[&str]) -> Output {
    crate::ended_within(command, WAIT, crate::LISTED_MOST).unwrap_or_else(|e| panic!("git {args:?}: {e}"))
}

/// `git` in `dir`, by no one's config but the repository's.
pub fn git(dir: &Path, args: &[&str]) -> Output {
    let mut command = Command::new("git");
    for var in ["GIT_PAGER", "PAGER", "GIT_EDITOR", "VISUAL", "EDITOR", "GIT_SSH_COMMAND", "GIT_SSH", "GIT_ASKPASS"] {
        command.env_remove(var);
    }
    for who in ["AUTHOR", "COMMITTER"] {
        command.env(format!("GIT_{who}_NAME"), "Ada").env(format!("GIT_{who}_EMAIL"), "ada@example.com");
    }
    command.env("TERM", "xterm").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_TERMINAL_PROMPT", "0");
    ended(command.arg("-C").arg(dir).args(args), args)
}

/// No upkeep left running behind a command: it would pack a repository's
/// loose objects and remove their folders while a test reads them.
const NO_UPKEEP: [&str; 4] = ["-c", "gc.auto=0", "-c", "maintenance.auto=false"];

/// [`git`] that must end well, with no upkeep after it: what it said.
pub fn good(dir: &Path, args: &[&str]) -> String {
    let out = git(dir, &[&NO_UPKEEP[..], args].concat());
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

/// Writes a program (`/bin/sh` running `body`) at `at`, and the folder it is in.
pub fn write_program(at: &Path, body: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    script(at, body);
}

/// Written by a process of its own: one this process writes may be held open
/// by another test's child as git runs it ("text file busy").
fn script(at: &Path, body: &str) {
    let made = Command::new("/bin/sh").args(["-c", "printf '#!/bin/sh\\n%s\\n' \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(at).arg(body).status().unwrap();
    assert!(made.success(), "{}", at.display());
}

/// Has the repository at `own` say that the object `id` is in a pack of the
/// one at `other`, a folder beside it: by a `multi-pack-index` whose name for
/// that pack leads there. `other` is packed for it.
pub fn name_a_pack_of(own: &Path, other: &Path, id: &str) {
    assert_eq!(own.parent(), other.parent());
    good(other, &["repack", "-a", "-d", "-q"]);
    let packs = other.join(".git/objects/pack");
    let index = std::fs::read_dir(&packs).unwrap().map(|entry| entry.unwrap().path()).find(|path| path.extension().is_some_and(|is| is == "idx")).unwrap();
    // `<id> <type> <size> <size in the pack> <offset>`
    let listed = good(other, &["verify-pack", "-v", index.to_str().unwrap()]);
    let offset: u32 = listed.lines().find(|line| line.starts_with(id)).and_then(|line| line.split_whitespace().nth(4)).unwrap().parse().unwrap();
    let id: Vec<u8> = (0..id.len()).step_by(2).map(|at| u8::from_str_radix(&id[at..at + 2], 16).unwrap()).collect();

    let mut names = format!("../../../../{}/.git/objects/pack/{}\0", other.file_name().unwrap().to_str().unwrap(), index.file_name().unwrap().to_str().unwrap()).into_bytes();
    names.resize(names.len().next_multiple_of(4), 0);
    // How many ids start with each byte or one before it.
    let fanout = (0..=255u8).flat_map(|first| u32::from(first >= id[0]).to_be_bytes()).collect();
    let place = [0, offset].iter().flat_map(|number| number.to_be_bytes()).collect();
    let chunks: [(&[u8; 4], Vec<u8>); 4] = [(b"PNAM", names), (b"OIDF", fanout), (b"OIDL", id), (b"OOFF", place)];

    // Version 1, of SHA-1 ids, four chunks, on no other such file, one pack.
    let mut file = b"MIDX\x01\x01\x04\x00\x00\x00\x00\x01".to_vec();
    let mut at = (file.len() + (chunks.len() + 1) * 12) as u64;
    for (name, chunk) in &chunks {
        file.extend(*name);
        file.extend(at.to_be_bytes());
        at += chunk.len() as u64;
    }
    file.extend([0; 4]);
    file.extend(at.to_be_bytes());
    file.extend(chunks.into_iter().flat_map(|(_, chunk)| chunk));
    // Its digest, which git checks only when asked to verify it.
    file.extend([0; 20]);
    std::fs::write(own.join(".git/objects/pack/multi-pack-index"), file).unwrap();
}

/// Says a process of a test's own was started by [`with_a_planted_git`], by
/// [`with_planted_helpers`] in the folder it names, or by
/// `with_a_planted_library` with what it says is left.
const AGAIN: &str = "PILL_TEST_PLANTED_GIT";

/// A repository with a program named `git` in it, that leaves a mark where it
/// runs.
pub struct Planted {
    /// A folder of the test's own, its path as it really is.
    pub dir: PathBuf,
    /// The working tree, in `dir`: `a.txt` committed on `main`, `git` untracked.
    pub root: PathBuf,
    pub commit: String,
}

impl Planted {
    fn make() -> Planted {
        let dir = std::env::temp_dir().join(format!("pill-planted-git-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let root = dir.join("repo");
        std::fs::create_dir(&root).unwrap();
        good(&root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("a.txt"), "one\n").unwrap();
        good(&root, &["add", "a.txt"]);
        good(&root, &["commit", "-q", "-m", "one"]);
        let commit = good(&root, &["rev-parse", "HEAD"]).trim().to_owned();
        let planted = Planted { dir, root, commit };
        script(&planted.root.join("git"), &format!("echo \"$@\" >> '{}'", planted.mark().display()));
        planted
    }

    fn mark(&self) -> PathBuf {
        self.dir.join("planted-git-ran")
    }

    /// What it was run with, if it was.
    pub fn ran(&self) -> Option<String> {
        std::fs::read_to_string(self.mark()).ok()
    }
}

impl Drop for Planted {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Runs `body` with a `PATH` whose first entry is the folder a program is
/// started in, said each way it may be, and a [`Planted`] repository, whose
/// `git` a bare name started there runs: `body` must not. The test calling
/// this, `test` in `module` (`module_path!()`), is run again for each in a
/// process of its own: no other test meets that `PATH`.
pub fn with_a_planted_git(module: &str, test: &str, body: impl FnOnce(&Planted)) {
    if std::env::var_os(AGAIN).is_some() {
        let planted = Planted::make();
        assert!(Command::new("git").arg("status").current_dir(&planted.root).status().unwrap().success());
        assert_eq!(planted.ran().as_deref(), Some("status\n"), "a bare name runs the planted one");
        std::fs::remove_file(planted.mark()).unwrap();
        body(&planted);
        assert_eq!(planted.ran(), None, "the git planted in the repository was run");
        return;
    }
    for ahead in ["", ".", "./"] {
        again(module, test, &format!("{ahead}:{}", std::env::var("PATH").unwrap()), |command| command.env(AGAIN, "1"));
    }
}

/// Runs `body` with an `LD_LIBRARY_PATH` that has the folder a program is
/// started in, said each way it may be, and a [`Planted`] repository with a
/// `libz.so.1` in it that is none: a git that looks there does not start, as is
/// first shown. `body` is told what a git should be given instead (`none`: no
/// such variable). (The test is run again for each, as by
/// [`with_a_planted_git`].)
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn with_a_planted_library(module: &str, test: &str, body: impl FnOnce(&Planted, &str)) {
    if let Some(left) = std::env::var_os(AGAIN) {
        let planted = Planted::make();
        std::fs::write(planted.root.join("libz.so.1"), "junk").unwrap();
        let plain = Command::new(crate::program()).arg("status").current_dir(&planted.root).output().unwrap();
        assert!(!plain.status.success() && String::from_utf8_lossy(&plain.stderr).contains("libz.so.1"), "the planted library is not looked at as it is: {plain:?}");
        body(&planted, left.to_str().unwrap());
        return;
    }
    for (value, left) in [("/none:", "/none"), (":/none", "/none"), ("/none;", "/none"), (".", "none"), (":", "none")] {
        again(module, test, &std::env::var("PATH").unwrap(), |command| command.env(AGAIN, left).env("LD_LIBRARY_PATH", value));
    }
}

/// Runs the test `test` of `module` once more, in a process of its own with
/// this `PATH`, and what `with` gives it.
fn again(module: &str, test: &str, path: &str, with: impl FnOnce(&mut Command) -> &mut Command) {
    // (As the test binary names it: without the crate.)
    let name = module.split_once("::").map_or_else(|| test.to_owned(), |(_, module)| format!("{module}::{test}"));
    let mut command = Command::new(std::env::current_exe().unwrap());
    let out = with(command.args([&name, "--exact", "--nocapture"]).env("PATH", path)).output().unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("1 passed"), "{name}, PATH {path:?}: {said}");
}

/// The programs git, or a tool that runs git, starts by their bare names.
const HELPERS: [&str; 3] = ["git-lfs", "ssh", "gh"];

/// A repository that tracks programs named as git's helpers are, each of which
/// leaves a mark where it runs: a clone of it has them too.
pub struct Helpers {
    /// A folder of the test's own, its path as it really is.
    pub dir: PathBuf,
    /// The working tree, in `dir`, on `main`: `z.bin`, which the member's Git
    /// LFS filters, is changed since its one commit.
    pub root: PathBuf,
    pub commit: String,
    /// It is this one's to remove.
    made: bool,
}

impl Helpers {
    pub fn make() -> Helpers {
        static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("pill-planted-helpers-{}-{}", std::process::id(), MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir(&dir).unwrap();
        let mut planted = Helpers::at(&dir.canonicalize().unwrap());
        planted.made = true;
        let root = &planted.root;
        std::fs::create_dir(root).unwrap();
        good(root, &["init", "-q", "-b", "main"]);
        for name in HELPERS {
            script(&root.join(name), &format!("echo \"$PWD {name}\" >> '{}'\nexit 1", planted.mark().display()));
        }
        // (Checked out after `git-lfs`: a clone has that by then.)
        std::fs::write(root.join("z.bin"), "one\n").unwrap();
        std::fs::write(root.join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
        good(root, &["add", "."]);
        good(root, &["commit", "-q", "-m", "one"]);
        planted.commit = good(root, &["rev-parse", "HEAD"]).trim().to_owned();
        planted.change();
        // As `git lfs install` leaves it, but that git goes on without it (it
        // ends where a `process` cannot be started).
        std::fs::write(planted.dir.join("global"), "[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n\tsmudge = git-lfs smudge -- %f\n\trequired = false\n").unwrap();
        // git alone, whatever else this machine has: no real helper is found.
        std::fs::create_dir(planted.dir.join("bin")).unwrap();
        std::os::unix::fs::symlink(crate::program().canonicalize().unwrap(), planted.dir.join("bin/git")).unwrap();
        planted
    }

    fn at(dir: &Path) -> Helpers {
        Helpers { dir: dir.to_path_buf(), root: dir.join("repo"), commit: String::new(), made: false }
    }

    /// Changes `z.bin`, so git reads it through its filter again: to a text of
    /// the same size, else it need not.
    pub fn change(&self) {
        let at = self.root.join("z.bin");
        let now = if std::fs::read_to_string(&at).unwrap() == "two\n" { "six\n" } else { "two\n" };
        std::fs::write(at, now).unwrap();
    }

    fn mark(&self) -> PathBuf {
        self.dir.join("planted-helper-ran")
    }

    /// Which ran, and in which folder each: a line for each time.
    pub fn ran(&self) -> Option<String> {
        std::fs::read_to_string(self.mark()).ok()
    }

    pub fn forget(&self) {
        let _ = std::fs::remove_file(self.mark());
    }
}

impl Drop for Helpers {
    fn drop(&mut self) {
        if self.made {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// Runs `body` in a repository of planted [`Helpers`], with a `PATH` that has
/// the folder a program is started in, first or last, said each way it may be,
/// and no real helper: `body` must run none of them. (The test is run again for
/// each, as by [`with_a_planted_git`], and started in that repository.) First
/// each is shown to run where that `PATH` is given to git as it is.
pub fn with_planted_helpers(module: &str, test: &str, body: impl FnOnce(&Helpers)) {
    if let Some(dir) = std::env::var_os(AGAIN) {
        let mut planted = Helpers::at(Path::new(&dir));
        let plain = |program: &Path, args: &[&str]| Command::new(program).args(args).env("GIT_LFS_SKIP_SMUDGE", "1").stdin(std::process::Stdio::null()).output().unwrap();
        let git = crate::program();
        planted.commit = String::from_utf8(plain(&git, &["rev-parse", "HEAD"]).stdout).unwrap().trim().to_owned();
        let clone = planted.dir.join("plain-clone");
        for (program, args, ran) in [
            (&*git, &["status", "--porcelain"][..], format!("{} git-lfs", planted.root.display())),
            (&git, &["ls-remote", "ssh://127.0.0.1/x"], format!("{} ssh", planted.root.display())),
            (Path::new("gh"), &["--version"], format!("{} gh", planted.root.display())),
            (&git, &["clone", "-q", "--", planted.root.to_str().unwrap(), clone.to_str().unwrap()], format!("{} git-lfs", clone.display())),
        ] {
            plain(program, args);
            let marks = planted.ran().unwrap_or_default();
            assert!(marks.lines().any(|line| line == ran), "{args:?}: {ran:?} is not run as it is: {marks:?}");
            planted.forget();
        }
        body(&planted);
        assert_eq!(planted.ran(), None, "a helper planted in the repository was run");
        return;
    }
    for path in [".:@", ":@", "@:", "@:."] {
        let planted = Helpers::make();
        let path = path.replace('@', planted.dir.join("bin").to_str().unwrap());
        again(module, test, &path, |command| command.env(AGAIN, &planted.dir).env("GIT_CONFIG_GLOBAL", planted.dir.join("global")).env("GIT_CONFIG_NOSYSTEM", "1").env_remove("GIT_SSH_COMMAND").env_remove("GIT_SSH").current_dir(&planted.root));
    }
}
