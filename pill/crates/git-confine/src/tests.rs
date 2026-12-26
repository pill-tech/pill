use super::*;

#[test]
fn only_settings_that_say_how_data_is_read_are_carried() {
    let yes = |key: &str, value: Option<&str>| carried(key, value).map(|(section, name, value)| format!("{section}.{name}={value}"));
    assert_eq!(yes("core.autocrlf", Some("Input")).as_deref(), Some("core.autocrlf=input"));
    assert_eq!(yes("core.filemode", Some("off")).as_deref(), Some("core.filemode=false"));
    assert_eq!(yes("core.symlinks", None).as_deref(), Some("core.symlinks=true"));
    for (key, value) in [
        ("core.logallrefupdates", "always"),
        ("core.fsmonitor", "true"),
        ("core.fsmonitor", "/bin/evil"),
        ("core.hookspath", "hooks"),
        ("core.worktree", "/home/ada"),
        ("core.autocrlf", "true\n[core]\n\tfsmonitor = /bin/evil"),
        ("extensions.refstorage", "reftable"),
        ("extensions.refstorage", "reftable:///elsewhere"),
        ("extensions.worktreeconfig", "true"),
        ("include.path", "evil"),
        ("filter.x.clean", "true"),
        ("hook.x.command", "true"),
    ] {
        assert_eq!(yes(key, Some(value)), None, "{key} = {value}");
    }
}

fn all(all: &[(&str, &str)]) -> Settings {
    all.iter().map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned()))).collect()
}

#[test]
fn a_partial_clones_remote_is_named_but_leads_nowhere() {
    let read = all(&[("extensions.partialclone", "origin"), ("remote.origin.url", "ext::evil"), ("remote.origin.uploadpack", "evil"), ("remote.pill-none.url", "ext::evil"), ("remote.pill-none.fetch", "evil"), ("core.eol", "lf"), ("core.eol", "crlf")]);
    let text = own_config(&read, &[], false, Asks::Upstreams, Path::new("/own"));
    assert!(!text.contains("evil"), "{text}");
    assert!(text.contains("repositoryformatversion = 1") && text.contains("file:///dev/null/none") && text.contains("eol = crlf") && !text.contains("eol = lf\n"), "{text}");
    // Nor by a remote of that very name, where the remotes are asked for.
    let text = own_config(&read, &[], false, Asks::Remotes, Path::new("/own"));
    assert_eq!(text.matches("evil").count(), 1, "origin's address alone: {text}");
}

#[test]
fn only_what_is_asked_of_the_config_is_said() {
    let read = all(&[("branch.a.b.remote", "origin"), ("branch.a.b.merge", "refs/heads/a.b"), ("branch.a.b.mergeoptions", "-s evil"), ("remote.origin.url", "u"), ("remote.origin.fetch", "f"), ("remote.origin.uploadpack", "evil"), ("remote.origin.proxy", "evil")]);
    let asked = |asks: Asks| read.iter().filter(|(key, _)| asks.of(key)).map(|(key, _)| key.as_str()).collect::<Vec<_>>();
    assert_eq!(asked(Asks::Nothing), [""; 0]);
    assert_eq!(asked(Asks::Upstreams), ["branch.a.b.remote", "branch.a.b.merge", "remote.origin.fetch"]);
    assert_eq!(asked(Asks::Remotes), ["branch.a.b.remote", "branch.a.b.merge", "remote.origin.url", "remote.origin.fetch"]);
    assert_eq!(asked(Asks::Key("Remote.origin.URL")), ["remote.origin.url"]);
    assert!(!Asks::Key("include.path").of("include.path") && !Asks::Key("includeIf.gitdir:/.path").of("includeif.gitdir:/.path"), "it would be followed");
}

#[test]
fn a_value_cannot_end_its_line_or_its_quotes() {
    assert_eq!(written("remote.o.url", "a\"]\\ # ;").unwrap(), "[remote \"o\"]\n\turl = \"a\\\"]\\\\ # ;\"\n");
    assert_eq!(written("remote.a\"]b\\.url", "u").unwrap(), "[remote \"a\\\"]b\\\\\"]\n\turl = \"u\"\n");
    for bad in ["a\nlfs.extension.evil.clean=evil", "a\rb", "a\tb", "a\0b", "a\u{85}b"] {
        assert_eq!(written("branch.main.merge", bad), None, "{bad:?}");
    }
    // In a name too: git lets all but a line's end and a NUL into one.
    for at in ['\n', '\r', '\t', '\0', '\u{1}', '\u{1f}', '\u{7f}', '\u{85}'] {
        for key in [format!("branch.a{at}b.merge"), format!("remote.a{at}b.url"), format!("branch.{at}.remote"), format!("branch{at}.a.merge"), format!("branch.a.merge{at}")] {
            assert_eq!(written(&key, "v"), None, "{key:?}");
        }
    }
    for bad in ["remote.a\nb.url", "remote]\n.x", "core.a b", "core", "remote.o.u=l"] {
        assert_eq!(written(bad, "v"), None, "{bad:?}");
    }
}

#[test]
fn what_would_undo_the_guard_is_refused() {
    let guard = |args: &[&str]| guarded(args, command_at(args).unwrap_or(args.len())).map(|args| args.iter().map(|arg| arg.to_str().unwrap().to_owned()).collect::<Vec<_>>());
    for args in [
        &["-C", "/x", "status"][..],
        &["-C/x", "status"],
        &["--git-dir=/x", "status"],
        &["--git-dir", "/x", "status"],
        &["--work-tree", "/x", "status"],
        &["--exec-path=/x", "status"],
        &["diff", "--ext-diff"],
        &["diff", "--ext-d"],
        &["log", "-p", "--textconv"],
        &["diff", "--ignore-submodules=none"],
        &["status", "--ignore-subm=untracked"],
        &["cat-file", "--filters", "HEAD:a"],
        &["diff", "--submodule"],
        &["diff", "--submodule=log"],
        &["log", "-p", "--submod=diff"],
        &["cat-file", "--textconv", "HEAD:a"],
        &["fetch", "--upload-pack=/x", "u"],
        &["fetch", "--upload-pack", "/x", "u"],
        &["fetch", "u", "--upl=/x"],
        &["ls-remote", "--upload-pack=/x", "u"],
        &["ls-remote", "--u=/x", "u"],
        &["ls-remote", "--exec=/x", "u"],
        &["multi-pack-index", "verify"],
        &["multi-pack-index", "write"],
        &["-c", "core.multiPackIndex=false", "multi-pack-index", "verify"],
        &["--no-pager", "-c", "core.quotePath=false", "multi-pack-index", "--object-dir=/x", "verify"],
        &["--attr-source", "HEAD", "multi-pack-index", "verify"],
        &["--attr-source=HEAD", "multi-pack-index", "verify"],
        &["-C", "/x", "multi-pack-index", "verify"],
        &["-c", "alias.mpx=multi-pack-index", "mpx", "verify"],
        &["-c", "Alias.mpx=multi-pack-index", "mpx", "verify"],
        &["-c", " alias.mpx=multi-pack-index", "mpx", "verify"],
        &["-calias.mpx=multi-pack-index", "mpx", "verify"],
        &["--config-env", "alias.mpx=X", "mpx", "verify"],
        &["--config-env=alias.mpx=X", "mpx", "verify"],
        &["--exec-path", "status"],
        &["worktree", "remove", "/x"],
        &["worktree", "remove", "--", "/x"],
        &["worktree", "remove", "--", "-f"],
        &["worktree", "remove", "--", "--force"],
        &["worktree", "remove", "--force", "--no-force", "/x"],
    ] {
        assert!(guard(args).is_err(), "{args:?}");
    }
    for command in ["diff", "diff-index", "diff-files", "diff-tree", "show", "log"] {
        assert_eq!(guard(&["-c", "core.quotePath=false", command, "HEAD"]).unwrap(), ["-c", "core.quotePath=false", command, "--no-ext-diff", "--no-textconv", "--ignore-submodules=dirty", "HEAD"]);
    }
    assert!(guard(&["status", "--ignore-submodules=all", "--", "--ext-diff"]).is_ok() && guard(&["diff", "--submodule=short"]).is_ok());
    assert!(guard(&["worktree", "remove", "--force", "/x"]).is_ok() && guard(&["worktree", "remove", "/x", "-f", "-f", "--", "-x"]).is_ok() && guard(&["-c", "advice.aliases=x", "log", "alias.x"]).is_ok());
    // The command alone, not a word given to another.
    assert!(guard(&["log", "multi-pack-index"]).is_ok() && guard(&["-c", "user.name=multi-pack-index", "status"]).is_ok());
    assert!(guard(&["rev-list", "--filter=blob:none", "HEAD"]).is_ok() && guard(&["diff", "--ignore-space-change"]).is_ok());
    assert!(guard(&["fetch", "-u", "--update-head-ok", "--update-shallow", "u"]).is_ok() && guard(&["ls-remote", "--exit-code", "--", "u", "--upload-pack"]).is_ok());
}

/// A setting given on the command line is over every config file: only what
/// is known to name no program, file or address is, and what turns one off.
#[test]
fn a_setting_a_caller_gives_is_one_known_to_be_harmless() {
    let guard = |set: &str, command: &str| guarded(&["-c", set, command], 2).map(drop);
    for set in [
        "user.name=Ada",
        "user.email=ada@example.com",
        "User.Name=Ada",
        "advice.addEmbeddedRepo=false",
        "advice.detachedHead",
        "color.ui=never",
        "color.diff.meta=blue",
        "core.quotePath=false",
        "core.untrackedCache=false",
        "core.longpaths=true",
        "core.autocrlf=input",
        "gc.auto=0",
        "gc.auto=false",
        "gc.autoDetach=false",
        "maintenance.auto=false",
        "pack.useBitmaps=false",
        "init.defaultBranch=main",
        "commit.gpgSign=false",
        "log.showSignature=false",
        "core.fsmonitor=false",
        "core.fsmonitor=",
        "core.multiPackIndex=false",
        "core.hooksPath=/dev/null",
        "core.attributesFile=/dev/null",
        "protocol.allow=never",
        "protocol.ext.allow=never",
        "protocol.file.allow=never",
    ] {
        assert!(guard(set, "status").is_ok(), "{set}");
    }
    for set in [
        "core.sshCommand=/x",
        "CORE.SSHCOMMAND=/x",
        " core.sshCommand=/x",
        "core.sshCommand",
        "core.hooksPath=/x",
        "core.hooksPath=hooks",
        "core.hooksPath=",
        "core.fsmonitor=/x",
        "core.fsmonitor=true",
        "core.fsmonitor",
        "core.pager=/x",
        "core.editor=/x",
        "core.askPass=/x",
        "core.gitProxy=/x",
        "core.worktree=/x",
        "core.attributesFile=/x",
        "core.multiPackIndex=true",
        "core.autocrlf=/x",
        "credential.helper=!/x",
        "credential.https://example.com.helper=!/x",
        "diff.external=/x",
        "diff.evil.textconv=/x",
        "diff.evil.command=/x",
        "filter.evil.clean=/x",
        "filter.evil.process=/x",
        "merge.evil.driver=/x",
        "alias.st=!/x",
        "protocol.ext.allow=always",
        "protocol.allow=always",
        "protocol.allow",
        "protocol.file.allow=user",
        "protocol.file.allow=always",
        "url.ext::evil.insteadOf=https://example.com",
        "http.proxy=http://example.com",
        "http.sslVerify=false",
        "http.https://example.com.extraHeader=x",
        "gc.recentObjectsHook=/x",
        "gc.auto=1",
        "gc.auto",
        "maintenance.auto=true",
        "gpg.program=/x",
        "gpg.ssh.program=/x",
        "commit.gpgSign=true",
        "commit.gpgSign",
        "user.signingKey=/x",
        "include.path=/x",
        "includeIf.gitdir:/.path=/x",
        "remote.origin.uploadpack=/x",
        "uploadpack.packObjectsHook=/x",
        "init.templateDir=/x",
        "extensions.worktreeConfig=true",
        "user.name=Ada\n[core]\nsshCommand=/x",
        "advice.a\nb=x",
        "a.b=c",
        "user",
        "",
    ] {
        let why = guard(set, "status").expect_err(set);
        assert!(!why.contains("/x"), "its value is not said: {why}");
    }
    // A bundle of the caller's own, for the `fetch` it is given to alone.
    assert!(guard("protocol.file.allow=always", "fetch").is_ok() && guard("protocol.ext.allow=always", "fetch").is_err());
    // Each `-c`, and no other option's value for one.
    assert!(guarded(&["-c", "gc.auto=0", "-c", "core.sshCommand=/x", "fetch"], 4).is_err());
    assert!(guarded(&["--attr-source", "-c", "-c", "core.sshCommand=/x", "fetch"], 4).is_err());
    assert!(guarded(&["-ccore.sshCommand=/x", "fetch"], 1).is_err() && guarded(&["-c"], 1).is_err());
}

#[test]
fn a_repository_is_made_by_known_options_alone() {
    let scratch = Private::make().unwrap();
    let dir = scratch.0.clone();
    let make = |args: &[&str]| hold(Path::new("git"), &dir, args).map(|held| held.args.iter().map(|arg| arg.to_str().unwrap().to_owned()).collect::<Vec<_>>());
    // An `init` is told of a folder of ours, and of no template.
    for (n, args) in [&["init", "-q", "-b", "main"][..], &["init", "--quiet", "--bare", "--template="], &["init", "--initial-branch=main", "--object-format=sha256", "--ref-format=files"], &["-c", "init.defaultBranch=main", "init"]].into_iter().enumerate() {
        for (named, place) in [(vec![format!("a{n}")], format!("a{n}")), (vec!["--".into(), format!("-b{n}")], format!("-b{n}"))] {
            let given: Vec<&str> = args.iter().copied().chain(named.iter().map(String::as_str)).collect();
            let made = make(&given).unwrap();
            let (at, told) = made.split_last().unwrap();
            assert!(told.ends_with(&args.iter().copied().chain(["--"]).map(str::to_owned).collect::<Vec<_>>()), "{made:?}");
            assert!(!Path::new(at).starts_with(&dir) && !Path::new(at).exists(), "{at}: gone with its run");
            assert!(told.windows(2).any(|two| two == ["-c", "init.templateDir="]), "{made:?}");
            assert!(dir.join(place).is_dir());
        }
    }
    assert!(make(&["init", "a", "b"]).is_err());
    for args in [
        &["clone", "--", "https://example.com/a.git", "/x"][..],
        &["clone", "--bare", "--depth=1", "--no-local", "--quiet", "--", "https://example.com/a.git"],
        &["clone", "--depth", "1", "--single-branch", "--no-tags", "--branch", "--upload-pack=/x", "--", "u", "/x"],
        &["clone", "-q", "u", "/x", "--no-checkout"],
        &["clone", "--", "--upload-pack=/x"],
    ] {
        let made = make(args).unwrap();
        assert!(made.ends_with(&args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>()), "{made:?}");
        assert!(made.windows(2).any(|two| two == ["-c", "protocol.ext.allow=never"]), "{made:?}");
    }
    for args in [
        &["clone", "-u", "/x", "u"][..],
        &["clone", "--upload-pack=/x", "u"],
        &["clone", "--upload-pack", "/x", "u"],
        &["clone", "--upl=/x", "u"],
        &["clone", "u", "--upload-pack=/x"],
        &["clone", "-c", "core.sshCommand=/x", "u"],
        &["clone", "-ccore.sshCommand=/x", "u"],
        &["clone", "--config=core.sshCommand=/x", "u"],
        &["clone", "--conf", "core.sshCommand=/x", "u"],
        &["clone", "--template=/x", "u"],
        &["clone", "--template", "/x", "u"],
        &["clone", "--separate-git-dir=/x", "u"],
        &["clone", "--reference=/x", "u"],
        &["clone", "--shared", "u"],
        &["clone", "-s", "u"],
        &["clone", "--recurse-submodules", "u"],
        &["clone", "--bare=x", "u"],
        &["clone", "--depth"],
        &["init", "--template=/x"],
        &["init", "--separate-git-dir", "/x"],
        &["init", "--ref-format=reftable"],
        &["-c", "core.sshCommand=/x", "clone", "u"],
        &["-c", "init.templateDir=/x", "init"],
        &["-C", "/x", "init"],
        &["--git-dir=/x", "init"],
        &["--exec-path=/x", "clone", "u"],
    ] {
        assert!(make(args).is_err(), "{args:?}");
    }
}

/// Whatever this process was started with, no run is given a program, a
/// setting or a place by it.
#[test]
fn what_the_environment_names_is_taken_away() {
    let dir = Private::make().unwrap();
    for args in [&["init", "-q", "a"][..], &["clone", "--", "u", "x"], &["ls-remote", "u"]] {
        let held = hold(Path::new("git"), &dir.0, args).unwrap();
        // Git LFS runs nothing a clone's own `.lfsconfig` names.
        if args[0] == "clone" {
            assert!(held.env.contains(&("GIT_LFS_SKIP_SMUDGE", Some("1".into()))));
        }
        let mut command = Command::new("git");
        for var in AMBIENT_VARS.iter().chain(REPOSITORY_VARS) {
            command.env(var, "/x");
        }
        held.apply(&mut command);
        for (var, value) in command.get_envs() {
            assert_ne!(value, Some(OsStr::new("/x")), "{args:?}: {var:?}");
        }
    }
    for var in ["GIT_SSH_COMMAND", "GIT_ASKPASS", "SSH_ASKPASS", "GIT_EXTERNAL_DIFF", "GIT_CONFIG_COUNT", "GIT_CONFIG_PARAMETERS", "GIT_ALLOW_PROTOCOL", "GIT_EXEC_PATH", "GIT_TEMPLATE_DIR"] {
        assert!(AMBIENT_VARS.contains(&var), "{var}");
    }
}

#[test]
fn a_command_is_found_after_gits_own_options() {
    for (args, at) in [
        (&["status"][..], Some(0)),
        (&["-c", "a.b=c", "status"], Some(2)),
        (&["--attr-source", "HEAD", "status"], Some(2)),
        (&["--attr-source=HEAD", "status"], Some(1)),
        (&["--config-env", "a.b=C", "status"], Some(2)),
        (&["--config-env=a.b=C", "status"], Some(1)),
        // It is asked where its programs are, or told so with a `=`.
        (&["--exec-path", "status"], Some(1)),
        (&["--exec-path=/x", "status"], Some(1)),
        (&["--no-pager"], None),
    ] {
        assert_eq!(command_at(args), at, "{args:?}");
    }
}

#[test]
fn a_command_not_known_to_look_at_no_other_repository_is_taken_to() {
    let all = Looks::Everywhere { ignored: true };
    for (args, looks) in [
        (&["status", "--porcelain"][..], Looks::Tracked),
        (&["diff", "HEAD"], Looks::Tracked),
        (&["diff-files"], Looks::Tracked),
        (&["restore", "--staged", "a"], Looks::Tracked),
        (&["restore", "--source=1a2b", "--staged", "--worktree", "--", "-a"], Looks::Source("1a2b".into())),
        (&["restore", "--source=--x"], all.clone()),
        (&["restore", "--source=", "a"], all.clone()),
        (&["restore", "-s", "HEAD", "a"], all.clone()),
        (&["restore", "--sour=HEAD", "a"], all.clone()),
        (&["ls-files", "-s", "-z"], Looks::Nowhere),
        (&["ls-files", "--others", "--", "-m"], Looks::Nowhere),
        (&["ls-files", "-cm"], Looks::Tracked),
        (&["ls-files", "--mod"], Looks::Tracked),
        (&["update-index", "--force-remove", "-z", "--stdin"], Looks::Nowhere),
        (&["update-index", "--force-remove", "--", "--refresh"], Looks::Nowhere),
        (&["update-index", "--force-remove", "--refresh"], all.clone()),
        (&["update-index", "--force-remove", "--really-refresh", "-z"], all.clone()),
        (&["update-index", "--add", "a"], all.clone()),
        (&["read-tree", "HEAD"], Looks::Nowhere),
        (&["read-tree", "-u", "-m", "HEAD"], all.clone()),
        (&["add", "-u"], Looks::Tracked),
        (&["add", "--update", "--", "."], Looks::Tracked),
        (&["add", "-u", "--renormalize"], all.clone()),
        (&["add", "-A", "--ignore-errors", "--pathspec-from-file=-", "--pathspec-file-nul"], Looks::Everywhere { ignored: false }),
        (&["add", "a"], Looks::Everywhere { ignored: false }),
        (&["add", "--", "-u"], Looks::Everywhere { ignored: false }),
        (&["add", "-f", "a"], all.clone()),
        (&["add", "-Af"], all.clone()),
        (&["add", "--forc", "a"], all.clone()),
        (&["checkout", "main"], all.clone()),
        (&["one-of-a-later-git"], all.clone()),
        (&["rev-parse", "HEAD"], Looks::Nowhere),
    ] {
        assert_eq!(Looks::of(args[0], &args[1..], None), looks, "{args:?}");
    }
    // Files named on its stdin are all an `add` looks at: those alone, and
    // only where they are said to be literal.
    let (paths, named) = (&b"a\0"[..], ["-f", "--pathspec-from-file=-", "--pathspec-file-nul"]);
    assert_eq!(Looks::of("add", &named, Some(paths)), Looks::Named(paths));
    assert_eq!(Looks::of("add", &named, None), all);
    for more in ["b", "--", "-A", "--pathspec-from-file=b"] {
        assert!(!matches!(Looks::of("add", &[&named[..], &[more]].concat(), Some(paths)), Looks::Named(_)), "{more}");
    }
    assert_eq!(Looks::of("add", &named[..2], Some(paths)), all);
}

/// `C:\a&b` as the system takes a junction to it: no shell reads it.
#[test]
fn a_junction_holds_its_path_as_it_is() {
    let wide = |text: &str| text.encode_utf16().collect::<Vec<_>>();
    let point = mount_point(&wide(r"C:\a&b %PATH%")).unwrap();
    let number = |at: usize| usize::from(u16::from_le_bytes([point[at], point[at + 1]]));
    assert_eq!(&point[..4], &0xA000_0003u32.to_le_bytes());
    assert_eq!(number(4), point.len() - 8);
    let name = |at: usize, len: usize| String::from_utf16(&point[16 + at..16 + at + len].chunks(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect::<Vec<_>>()).unwrap();
    assert_eq!(name(number(8), number(10)), r"\??\C:\a&b %PATH%");
    assert_eq!(name(number(12), number(14)), r"C:\a&b %PATH%");
    for bad in [r"\\server\share", r"C:a", "/tmp", "", "C:\\a\0b"] {
        assert_eq!(mount_point(&wide(bad)), None, "{bad:?}");
    }
    assert_eq!(mount_point(&wide(&format!(r"C:\{}", "a".repeat(9000)))), None);
}

#[cfg(unix)]
mod real_git {
    use super::super::testing::{git, good, name_a_pack_of, Hostile};
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Dir {
            Dir(std::mem::ManuallyDrop::new(Private::make().unwrap()).0.clone())
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn command(held: &Held, dir: &Path) -> Command {
        let mut command = Command::new("git");
        held.apply(&mut command);
        command.current_dir(dir).stdin(Stdio::null());
        command
    }

    fn held(dir: &Path, args: &[&str]) -> Result<Held, String> {
        hold(Path::new("git"), dir, args)
    }

    fn run(dir: &Path, args: &[&str]) -> (bool, String, String) {
        let held = held(dir, args).unwrap();
        let out = command(&held, dir).output().unwrap();
        (out.status.success(), String::from_utf8(held.answer(out.stdout)).unwrap(), held.finish(&String::from_utf8_lossy(&out.stderr)).unwrap())
    }

    fn refused(dir: &Path, args: &[&str]) -> String {
        held(dir, args).map(|held| held.args.clone()).expect_err(&format!("git {args:?} is refused"))
    }

    /// A repository with a commit, at `name` in `dir`.
    fn repo(dir: &Path, name: &str) -> PathBuf {
        let at = dir.join(name);
        std::fs::create_dir(&at).unwrap();
        good(&at, &["init", "-q", "-b", "main"]);
        std::fs::write(at.join("f"), format!("{name}\n")).unwrap();
        good(&at, &["add", "."]);
        good(&at, &["commit", "-q", "-m", name]);
        at
    }

    use std::os::unix::fs::{symlink, PermissionsExt};

    /// Each command runs its programs as plain git (so the test would see
    /// one), and none of them confined.
    #[test]
    fn nothing_a_hostile_repository_names_is_run() {
        let cases: &[(&[&str], &[&str])] = &[
            (&["status", "--porcelain"], &["clean", "included-clean", "fsmonitor", "nested-clean"]),
            (&["diff", "HEAD"], &["external", "nested-clean"]),
            (&["diff", "--no-ext-diff", "HEAD"], &["textconv", "clean", "nested-clean"]),
            (&["add", "a.txt", "d.inc"], &["clean", "included-clean", "fsmonitor", "hook"]),
            (&["add", "c.proc"], &["process"]),
            (&["add", "-A"], &["nested-fsmonitor"]),
            (&["restore", "--source=HEAD", "--staged", "--worktree", "a.txt"], &["smudge", "hook"]),
            (&["checkout", "-q", "-f", "other"], &["smudge", "hook"]),
            (&["update-ref", "refs/heads/more", "HEAD"], &["hook"]),
            (&["log", "-1"], &["gpg"]),
            (&["log", "-1", "-p", "--ext-diff", "HEAD~1"], &["external"]),
            (&["diff-index", "-p", "HEAD"], &["nested-fsmonitor"]),
            (&["diff-files", "-p"], &["nested-fsmonitor"]),
            (&["commit", "--allow-empty"], &["editor", "hook"]),
            (&["fetch", "ssh://127.0.0.1:1/x"], &["ssh"]),
            (&["fetch", "git://127.0.0.1:1/x"], &["proxy"]),
            (&["st"], &["alias"]),
        ];
        for own_hooks in [false, true] {
            for (args, would) in cases {
                let (plain, confined) = (Dir::new(), Dir::new());
                let hostile = Hostile::make(&plain.0, own_hooks);
                if args.contains(&"c.proc") {
                    hostile.change_process();
                }
                hostile.plain(args);
                let ran = hostile.ran();
                for name in *would {
                    assert!(ran.contains(*name), "plain git {args:?} runs {name} (own hooks: {own_hooks}); it ran {ran:?}");
                }
                // (`add` runs git in a submodule of its index, whatever it is
                // told: its callers leave none there. `--ext-diff` is refused.)
                if args == &["add", "-A"] || args.contains(&"--ext-diff") {
                    continue;
                }
                let hostile = Hostile::make(&confined.0, own_hooks);
                if args.contains(&"c.proc") {
                    hostile.change_process();
                }
                // By an identity of the test's, whatever this machine has:
                // `commit` stops early for want of one.
                let global = confined.0.join("global");
                std::fs::write(&global, "[user]\n\tname = Ada\n\temail = ada@example.com\n").unwrap();
                let held = held(&hostile.root, args).unwrap();
                let mut command = command(&held, &hostile.root);
                command.env("GIT_CONFIG_GLOBAL", &global).env("GIT_CONFIG_NOSYSTEM", "1").env("LC_ALL", "C");
                for var in ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL", "EMAIL"] {
                    command.env_remove(var);
                }
                let out = command.output().unwrap();
                let said = held.finish(&String::from_utf8_lossy(&out.stderr)).unwrap();
                let mut ran = hostile.ran();
                if args[0] == "commit" {
                    // Past its hooks and its editor (`true`, which says
                    // nothing). It looks into submodules and runs what their
                    // config names, a known gap: nothing in Pill runs `commit`
                    // through `hold` (checkpoints use `commit-tree`). See "Not
                    // covered" in the wiki's
                    // `architecture/microvm/host-git-confinement`.
                    assert!(said.contains("empty commit message"), "{said}");
                    ran.retain(|name| !["nested-clean", "nested-fsmonitor"].contains(&name.as_str()));
                }
                assert_eq!(ran, Default::default(), "git {args:?}, own hooks: {own_hooks}");
            }
        }
    }

    #[test]
    fn a_credential_helper_is_not_run() {
        let dir = Dir::new();
        let hostile = Hostile::make(&dir.0, false);
        let ask = |mut command: Command| {
            let mut child = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(b"protocol=https\nhost=example.com\n\n").unwrap();
            child.wait().unwrap();
        };
        let mut plain = Command::new("git");
        plain.current_dir(&hostile.root).args(["credential", "fill"]).env("GIT_TERMINAL_PROMPT", "0").env("GIT_ASKPASS", "true");
        ask(plain);
        assert!(hostile.ran().contains("credential"));
        hostile.forget();
        let held = held(&hostile.root, &["credential", "fill"]).unwrap();
        let mut confined = command(&held, &hostile.root);
        confined.env("GIT_ASKPASS", "true").env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
        ask(confined);
        assert_eq!(hostile.ran(), Default::default());
    }

    /// A partial clone's missing objects are fetched as they are read, by a
    /// program its config names: no filter, and no more than a `rev-parse`.
    #[test]
    fn a_missing_object_is_not_fetched() {
        let dir = Dir::new();
        let hostile = Hostile::make(&dir.0, false);
        hostile.lose_head();
        for args in [&["rev-parse", "--verify", "HEAD^{commit}"][..], &["log", "-1"], &["for-each-ref", "--contains", "HEAD"]] {
            hostile.plain(args);
            assert!(hostile.ran().contains("ssh"), "plain git {args:?}: {:?}", hostile.ran());
            hostile.forget();
            // One that does not know GIT_NO_LAZY_FETCH (before 2.44) tries.
            let held = held(&hostile.root, args).unwrap();
            assert!(!command(&held, &hostile.root).env_remove("GIT_NO_LAZY_FETCH").output().unwrap().status.success());
            assert_eq!(hostile.ran(), Default::default(), "git {args:?}");
        }
    }

    /// (git pages to a terminal alone, so none runs in a test: what it would
    /// run is asked.)
    #[test]
    fn the_pager_and_the_editor_are_not_the_repositorys() {
        let dir = Dir::new();
        let hostile = Hostile::make(&dir.0, false);
        for (var, theirs, ours) in [("GIT_PAGER", "run.sh pager", "cat\n"), ("GIT_EDITOR", "run.sh editor", "true\n")] {
            assert!(String::from_utf8(hostile.plain(&["var", var]).stdout).unwrap().contains(theirs));
            assert_eq!(run(&hostile.root, &["var", var]).1, ours);
        }
    }

    /// The member's own config still holds: a filter they set up for all
    /// their repositories (as `git lfs install` does) is run.
    #[test]
    fn a_filter_of_the_members_own_is_run() {
        let dir = Dir::new();
        let hostile = Hostile::make(&dir.0, false);
        let own = dir.0.join("gitconfig");
        std::fs::write(&own, "[filter \"evil_xyz\"]\n\tclean = tr a-z A-Z\n").unwrap();
        let held = held(&hostile.root, &["add", "a.txt"]).unwrap();
        assert!(command(&held, &hostile.root).env("GIT_CONFIG_GLOBAL", &own).status().unwrap().success());
        assert_eq!(hostile.ran(), Default::default());
        assert_eq!(good(&hostile.root, &["cat-file", "blob", ":a.txt"]), "TWO\n");
    }

    /// The guest writes `.git/config` while git runs: what it says then is
    /// not read either.
    #[test]
    fn a_config_written_after_the_look_at_it_is_not_read() {
        let dir = Dir::new();
        let hostile = Hostile::make(&dir.0, false);
        let config = hostile.root.join(".git/config");
        let evil = std::fs::read(&config).unwrap();
        std::fs::write(&config, "[core]\n\trepositoryformatversion = 0\n").unwrap();
        let held = held(&hostile.root, &["diff", "HEAD"]).unwrap();
        std::fs::write(&config, evil).unwrap();
        assert!(command(&held, &hostile.root).output().unwrap().status.success());
        assert_eq!(hostile.ran(), Default::default());
    }

    #[test]
    fn a_config_that_is_a_link_or_a_pipe_is_no_way_round() {
        let dir = Dir::new();
        let hostile = Hostile::make(&dir.0, false);
        let config = hostile.root.join(".git/config");
        std::fs::rename(&config, dir.0.join("outside")).unwrap();
        symlink(dir.0.join("outside"), &config).unwrap();
        assert!(refused(&hostile.root, &["status"]).contains("leads out of"));
        std::fs::remove_file(&config).unwrap();
        assert!(Command::new("mkfifo").arg(&config).status().unwrap().success());
        assert!(refused(&hostile.root, &["status"]).contains("not a regular file"));
        assert_eq!(hostile.ran(), Default::default());
    }

    #[test]
    fn a_work_tree_the_config_names_is_not_believed() {
        let dir = Dir::new();
        let (own, elsewhere) = (repo(&dir.0, "own"), repo(&dir.0, "elsewhere"));
        good(&own, &["config", "core.worktree", elsewhere.to_str().unwrap()]);
        for args in [&["status"][..], &["rev-parse", "--show-toplevel"], &["checkout", "-f", "main"]] {
            assert!(refused(&own, args).contains("elsewhere"), "{args:?}");
        }
        good(&own, &["--work-tree=.", "config", "core.worktree", ".."]);
        assert_eq!(run(&own, &["rev-parse", "--show-toplevel"]).1.trim(), own.to_str().unwrap(), "its own place, said");
    }

    /// What git writes lands in the repository, a linked worktree's too.
    #[test]
    fn a_checkout_a_fetch_and_their_logs_are_the_repositorys() {
        let dir = Dir::new();
        let (from, to, tree) = (dir.0.join("from"), dir.0.join("to"), dir.0.join("tree"));
        for at in [&from, &to] {
            std::fs::create_dir(at).unwrap();
            good(at, &["init", "-q", "-b", "main"]);
        }
        std::fs::write(from.join("f"), "one\n").unwrap();
        good(&from, &["add", "."]);
        good(&from, &["commit", "-q", "-m", "first"]);
        let bundle = dir.0.join("bundle");
        good(&from, &["bundle", "create", "-q", bundle.to_str().unwrap(), "main"]);
        let (ok, _, err) = run(&to, &["-c", "protocol.file.allow=always", "fetch", "-q", bundle.to_str().unwrap(), "main:refs/heads/got"]);
        assert!(ok, "{err}");
        assert!(run(&to, &["checkout", "-q", "got"]).0);
        assert_eq!(good(&to, &["status", "--porcelain", "--branch"]), "## got\n");
        assert!(!to.join(".git/logs/refs/heads/got").exists(), "no log made");

        good(&to, &["worktree", "add", "-q", "-b", "side", tree.to_str().unwrap()]);
        good(&to, &["pack-refs", "--all"]);
        let (ok, _, err) = run(&tree, &["checkout", "-q", "got"]);
        assert!(!ok && err.contains("/to'"), "a branch checked out elsewhere is refused, in the repository's words: {err}");
        assert!(run(&tree, &["checkout", "-q", "-b", "more"]).0);
        assert!(run(&tree, &["update-ref", "-d", "refs/heads/side"]).0, "out of packed-refs");
        assert_eq!(good(&tree, &["for-each-ref", "--format=%(refname:short)"]), "got\nmore\n");
        assert_eq!(good(&to, &["symbolic-ref", "--short", "HEAD"]), "got\n");
    }

    #[test]
    fn a_shallow_clone_made_whole_is_whole() {
        let dir = Dir::new();
        let (from, to) = (dir.0.join("from"), dir.0.join("to"));
        std::fs::create_dir(&from).unwrap();
        good(&from, &["init", "-q", "-b", "main"]);
        for n in ["1", "2", "3"] {
            good(&from, &["commit", "-q", "--allow-empty", "-m", n]);
        }
        let url = format!("file://{}", from.display());
        good(&dir.0, &["clone", "-q", "--depth", "1", &url, to.to_str().unwrap()]);
        assert_eq!(run(&to, &["rev-list", "--count", "HEAD"]).1, "1\n");
        let (ok, _, err) = run(&to, &["-c", "protocol.file.allow=always", "fetch", "-q", "--unshallow", &url]);
        assert!(ok, "{err}");
        assert!(!to.join(".git/shallow").exists());
        assert_eq!(good(&to, &["rev-list", "--count", "FETCH_HEAD"]), "3\n");
    }

    /// A worktree made, used by plain git, and removed: whole, and with
    /// nothing the repository names run.
    #[test]
    fn a_worktree_is_made_and_removed_whole() {
        for own_hooks in [false, true] {
            let dir = Dir::new();
            let hostile = Hostile::make(&dir.0, own_hooks);
            hostile.plain(&["worktree", "add", "-q", "--detach", dir.0.join("plain").to_str().unwrap()]);
            assert!(hostile.ran().contains("smudge") && hostile.ran().contains("hook"), "{:?}", hostile.ran());
            hostile.plain(&["worktree", "remove", "--force", dir.0.join("plain").to_str().unwrap()]);
            hostile.forget();

            let tree = dir.0.join("tree");
            let at = tree.to_str().unwrap();
            let (ok, _, err) = run(&hostile.root, &["worktree", "add", "-b", "side", at, "HEAD"]);
            assert!(ok, "{err}");
            assert_eq!(hostile.ran(), Default::default(), "own hooks: {own_hooks}");
            assert_eq!(std::fs::read_to_string(tree.join("a.txt")).unwrap(), "one\n");
            let admin = hostile.root.join(".git/worktrees/tree");
            assert_eq!(std::fs::read_to_string(tree.join(".git")).unwrap(), format!("gitdir: {}\n", admin.display()));
            assert_eq!(good(&tree, &["symbolic-ref", "--short", "HEAD"]), "side\n");
            assert_eq!(find_repo(&tree).unwrap().unwrap().common_dir, hostile.root.join(".git"));
            hostile.forget();
            // (git removes none with a submodule in it but by force.)
            assert!(run(&hostile.root, &["worktree", "remove", "--force", at]).0);
            assert!(run(&hostile.root, &["branch", "-D", "side"]).0);
            assert!(!tree.exists() && !admin.exists());
            assert_eq!(hostile.ran(), Default::default(), "own hooks: {own_hooks}");
        }
    }

    #[test]
    fn a_folder_in_no_repository_is_said_to_be() {
        let dir = Dir::new();
        let (ok, _, err) = run(&dir.0, &["status"]);
        assert!(!ok && err.contains("not a git repository"), "{err}");
        assert!(run(&dir.0, &["init", "-q"]).0);
        assert!(run(&dir.0, &["status"]).0);
    }

    /// Asked where it is, a repository answers of itself, and runs nothing.
    #[test]
    fn where_a_repository_is_is_said_as_plain_git_says_it() {
        let dir = Dir::new();
        let hostile = Hostile::make(&dir.0, false);
        hostile.lose_head();
        let sub = hostile.root.join("sub");
        std::fs::create_dir(&sub).unwrap();
        for args in [
            &["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir", "--git-common-dir", "--git-path", "info/exclude", "--git-path", "shallow"][..],
            &["rev-parse", "--show-prefix", "--is-inside-work-tree", "--is-shallow-repository"],
            &["config", "--get", "remote.evil.url"],
            &["config", "--no-includes", "--local", "--get", "remote.evil.url"],
        ] {
            let plain = String::from_utf8(git(&sub, args).stdout).unwrap();
            assert_eq!(run(&sub, args).1, plain, "git {args:?}");
        }
        assert_eq!(hostile.ran(), Default::default());
        assert!(refused(&sub, &["config", "a.b", "c"]).contains("only asked one setting"));
        assert!(refused(&sub, &["config", "--list"]).contains("only asked one setting"));
        // An include's word is not taken: it may be any file of this machine.
        std::fs::write(dir.0.join("private"), "[remote \"origin\"]\n\turl = secret\n").unwrap();
        good(&hostile.root, &["-c", "core.fsmonitor=false", "config", "--add", "include.path", dir.0.join("private").to_str().unwrap()]);
        assert!(String::from_utf8(git(&sub, &["config", "--get", "remote.origin.url"]).stdout).unwrap().contains("secret"));
        assert!(!run(&sub, &["config", "--get", "remote.origin.url"]).0);
    }

    /// Inside a `.git`, or a bare repository, is no working tree.
    #[test]
    fn a_git_folder_is_no_working_tree() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        good(&dir.0, &["clone", "-q", "--bare", own.to_str().unwrap(), "bare.git"]);
        for at in [own.join(".git"), own.join(".git/refs"), dir.0.join("bare.git")] {
            assert_eq!(run(&at, &["rev-parse", "--is-inside-work-tree"]).1, "false\n", "{}", at.display());
            assert!(!run(&at, &["rev-parse", "--show-toplevel"]).0 && !run(&at, &["status"]).0, "{}", at.display());
            assert!(run(&at, &["log", "-1"]).0);
        }
    }

    #[test]
    fn worktrees_are_listed_as_plain_git_lists_them() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        good(&own, &["worktree", "add", "-q", "-b", "side", dir.0.join("tree").to_str().unwrap()]);
        let bare = dir.0.join("bare.git");
        good(&dir.0, &["clone", "-q", "--bare", own.to_str().unwrap(), bare.to_str().unwrap()]);
        good(&bare, &["worktree", "add", "-q", "-b", "b", dir.0.join("of-bare").to_str().unwrap()]);
        for at in [&own, &dir.0.join("tree"), &bare, &dir.0.join("of-bare")] {
            assert_eq!(run(at, &["worktree", "list", "--porcelain"]).1, good(at, &["worktree", "list", "--porcelain"]), "{}", at.display());
        }
    }

    // ------------------------------------------- links that lead out of it

    /// Through a link anywhere in it git writes, or takes away, a file
    /// outside the repository: shown with plain git, and refused.
    #[test]
    fn a_link_in_the_repository_is_not_written_through() {
        // What is a link, where in `outside` it leads, and what git is told.
        let cases: &[(&str, &str, &[&str])] = &[
            (".git/refs/heads", "folder", &["branch", "made"]),
            (".git/refs/heads", "folder", &["update-ref", "refs/heads/made", "HEAD"]),
            (".git/refs/heads", "folder", &["branch", "-D", "victim"]),
            (".git/refs/tags", "folder", &["tag", "made"]),
            (".git/logs/refs/heads", "folder", &["branch", "made"]),
            (".git/logs/HEAD", "file", &["update-ref", "HEAD", "HEAD~1"]),
            (".git/logs/refs/heads/main", "file", &["update-ref", "refs/heads/main", "HEAD~1"]),
            (".git/worktrees", "folder", &["worktree", "prune", "--expire", "now"]),
            (".git/objects/pack", "folder", &["repack", "-a"]),
            (".git/FETCH_HEAD", "file", &["fetch", ".", "HEAD"]),
        ];
        let seen = |at: &Path| {
            let mut all: Vec<(PathBuf, String)> = Vec::new();
            let mut folders = vec![at.to_path_buf()];
            while let Some(folder) = folders.pop() {
                for entry in std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
                    if entry.is_dir() {
                        folders.push(entry.clone());
                        all.push((entry, String::new()));
                    } else {
                        let text = String::from_utf8_lossy(&std::fs::read(&entry).unwrap()).into_owned();
                        all.push((entry, text));
                    }
                }
            }
            all.sort();
            all
        };
        for (link, kind, args) in cases {
            for confined in [false, true] {
                let dir = Dir::new();
                let own = repo(&dir.0, "own");
                good(&own, &["commit", "-q", "--allow-empty", "-m", "more"]);
                good(&own, &["config", "core.logallrefupdates", "always"]);
                let outside = dir.0.join("outside");
                std::fs::create_dir_all(outside.join("folder")).unwrap();
                std::fs::write(outside.join("file"), "the member's\n").unwrap();
                std::fs::write(outside.join("folder/victim"), good(&own, &["rev-parse", "HEAD"])).unwrap();
                std::fs::write(outside.join("folder/main"), good(&own, &["rev-parse", "HEAD"])).unwrap();
                let at = own.join(link);
                let _ = std::fs::remove_dir_all(&at).or_else(|_| std::fs::remove_file(&at));
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                symlink(outside.join(kind), &at).unwrap();
                let before = seen(&outside);
                if confined {
                    assert!(refused(&own, &["worktree", "add", "--detach", "../made"]).contains("leads out of"), "{link}: before a folder is made there");
                    assert!(refused(&own, args).contains("leads out of"), "{link}: {args:?}");
                    assert_eq!(seen(&outside), before, "{link}: {args:?}");
                } else {
                    git(&own, args);
                    assert_ne!(seen(&outside), before, "plain git {args:?} writes through {link}");
                }
            }
        }
    }

    /// On a disk that ignores case git opens `REFS` as `refs`: a folder of any
    /// name is looked through, on any disk.
    #[test]
    fn a_folder_named_in_another_case_is_looked_through() {
        let dir = Dir::new();
        for (name, other, link) in [("refs", "REFS", "heads"), ("logs", "Logs", "HEAD"), ("objects", "OBJECTS", "pack")] {
            let own = repo(&dir.0, name);
            let git_dir = own.join(".git");
            std::fs::rename(git_dir.join(name), git_dir.join("moved")).unwrap();
            std::fs::rename(git_dir.join("moved"), git_dir.join(other)).unwrap();
            // (On a disk that tells cases apart it is one more folder, beside
            // its own, which is made again.)
            if !git_dir.join(name).exists() {
                std::fs::create_dir(git_dir.join(name)).unwrap();
            } else {
                assert!(run(&own, &["status"]).0, "{other} is its {name}");
            }
            let at = git_dir.join(other).join(link);
            let _ = std::fs::remove_dir_all(&at).or_else(|_| std::fs::remove_file(&at));
            symlink(&dir.0, &at).unwrap();
            assert!(refused(&own, &["status"]).contains("leads out of"), "{other}/{link}");
        }
    }

    /// Nor read: what another repository holds is not shown as this one's.
    #[test]
    fn another_repositorys_objects_are_not_read_as_its_own() {
        let dir = Dir::new();
        let private = repo(&dir.0, "private");
        let secret = good(&private, &["rev-parse", "HEAD:f"]).trim().to_owned();
        let show = ["cat-file", "blob", secret.as_str()];
        let make = |name: &str| {
            let own = repo(&dir.0, name);
            assert!(!git(&own, &show).status.success());
            own
        };
        let borrows = make("borrows");
        std::fs::write(borrows.join(".git/objects/info/alternates"), format!("# theirs\n{}\n", private.join(".git/objects").display())).unwrap();
        let relative = make("relative");
        std::fs::write(relative.join(".git/objects/info/alternates"), "../../../private/.git/objects\n").unwrap();
        let http = repo(&dir.0, "http");
        std::fs::write(http.join(".git/objects/info/http-alternates"), "http://127.0.0.1:1/objects\n").unwrap();
        assert!(refused(&http, &["status"]).contains("borrows objects"));
        let quoted = make("quoted");
        std::fs::write(quoted.join(".git/objects/info/alternates"), format!("\"{}\"\n", private.join(".git/objects").display())).unwrap();
        let linked = make("linked");
        std::fs::remove_dir_all(linked.join(".git/objects")).unwrap();
        symlink(private.join(".git/objects"), linked.join(".git/objects")).unwrap();
        let info = make("info");
        std::fs::create_dir(dir.0.join("their-info")).unwrap();
        std::fs::write(dir.0.join("their-info/alternates"), format!("{}\n", private.join(".git/objects").display())).unwrap();
        std::fs::remove_dir_all(info.join(".git/objects/info")).unwrap();
        symlink(dir.0.join("their-info"), info.join(".git/objects/info")).unwrap();
        for own in [borrows, relative, quoted, linked, info] {
            assert!(git(&own, &show).status.success(), "plain git reads it: {}", own.display());
            let why = refused(&own, &show);
            assert!(why.contains("borrows objects") || why.contains("leads out of"), "{why}");
        }
    }

    /// Nor by way of a folder of its own: git goes on from a borrowed folder
    /// to those it borrows from, and through any link in it.
    #[test]
    fn a_borrowed_folder_of_its_own_does_not_lead_on_to_anothers_objects() {
        let dir = Dir::new();
        let private = repo(&dir.0, "private");
        let theirs = private.join(".git/objects");
        let secret = good(&private, &["rev-parse", "HEAD:f"]).trim().to_owned();
        let show = ["cat-file", "blob", secret.as_str()];
        let lends = |folder: &Path, to: &str| {
            std::fs::create_dir_all(folder.join("info")).unwrap();
            std::fs::write(folder.join("info/alternates"), to).unwrap();
        };
        let make = |name: &str, borrows: &str| {
            let own = repo(&dir.0, name);
            assert!(!git(&own, &show).status.success());
            lends(&own.join(".git/objects"), borrows);
            own
        };
        let far = format!("{}\n", theirs.display());
        let two = make("two", "../x\n");
        lends(&two.join(".git/x"), &far);
        // The second of two, and past a comment.
        let second = make("second", "../x\n# more\n../y\n");
        std::fs::create_dir(second.join(".git/x")).unwrap();
        lends(&second.join(".git/y"), &far);
        // As many on as git follows.
        let five = make("five", "../1\n");
        for at in 1..5 {
            lends(&five.join(format!(".git/{at}")), &format!("{}\n", five.join(format!(".git/{}", at + 1)).display()));
        }
        lends(&five.join(".git/5"), &far);
        // Links in its hooks and modules are not looked for.
        let mut all = vec![two, second, five];
        for name in ["hooks", "modules"] {
            let own = make(name, &format!("../{name}/x\n"));
            let x = own.join(".git").join(name).join("x");
            std::fs::create_dir_all(&x).unwrap();
            for entry in std::fs::read_dir(&theirs).unwrap() {
                let entry = entry.unwrap();
                symlink(entry.path(), x.join(entry.file_name())).unwrap();
            }
            all.push(own);
        }
        // A line's `\r` is of the name to git.
        let ends = make("ends", "");
        lends(&ends.join(".git/objects"), &format!("{}\r\n", ends.join(".git").display()));
        symlink(&theirs, ends.join(".git\r")).unwrap();
        all.push(ends);
        for own in all {
            assert!(git(&own, &show).status.success(), "plain git reads it: {}", own.display());
            let why = refused(&own, &show);
            assert!(why.contains("borrows objects"), "{why}");
        }
    }

    /// Nor from a folder of its own, however it is said, though it holds
    /// nothing of another's. A file of `alternates` that names none is let be.
    #[test]
    fn no_objects_are_borrowed_even_from_a_folder_of_its_own() {
        let dir = Dir::new();
        for file in ["alternates", "http-alternates"] {
            let own = repo(&dir.0, file);
            let git_dir = own.join(".git");
            for folder in ["x/objects/pack", "x/objects/info", "x/refs", "hooks/x", "modules/x"] {
                std::fs::create_dir_all(git_dir.join(folder)).unwrap();
            }
            std::fs::write(git_dir.join("x/HEAD"), "ref: refs/heads/main\n").unwrap();
            let at = git_dir.join("objects/info").join(file);
            let whole = format!("{}\n", git_dir.join("x/objects").display());
            for borrows in [
                "../x/objects\n",
                "../x/objects",
                "../x/objects\r\n",
                "# its own\n\n../x/objects\n",
                whole.as_str(),
                "../objects\n",
                ".\n",
                "../hooks/x\n",
                "../Hooks/x\n",
                "../hoo\u{212a}s/x\n",
                "../modules/x\n",
                "../module\u{17f}/x\n",
                "../hooks/../x/objects\n",
                "\"../x/objects\"\n",
                "../x/objects\0\n",
                "\0\n",
                " # not a comment\n",
                "../none\n",
                "\r\n",
            ] {
                std::fs::write(&at, borrows).unwrap();
                assert!(refused(&own, &["status"]).contains("borrows objects"), "{file}: {borrows:?}");
            }
            for none in ["", "\n\n", "# none\n", "# none", "#\r\n\n# ../x/objects\n"] {
                std::fs::write(&at, none).unwrap();
                assert!(run(&own, &["log", "-1"]).0, "{file}: {none:?}");
            }
            // Through a link it is not read at all, be it to a file of its own.
            std::fs::remove_file(&at).unwrap();
            std::fs::write(git_dir.join("named"), "# none\n").unwrap();
            symlink("../../named", &at).unwrap();
            assert!(refused(&own, &["status"]).contains("not a regular file"), "{file}");
            std::fs::remove_file(&at).unwrap();
            symlink("../../nowhere", &at).unwrap();
            assert!(refused(&own, &["status"]).contains("leads out of"), "{file}");
        }
    }

    /// Why: `git fetch` asks a borrowed folder's repository for its refs, by
    /// a git that reads the config there.
    #[test]
    fn a_fetch_reads_no_config_beside_borrowed_objects() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let other = repo(&dir.0, "other");
        let inner = own.join(".git/x");
        good(&own, &["init", "-q", "--bare", inner.to_str().unwrap()]);
        // git says which config it cannot read.
        std::fs::write(inner.join("config"), "[evil_xyz\n").unwrap();
        std::fs::write(own.join(".git/objects/info/alternates"), "../x/objects\n").unwrap();
        let fetch = ["-c", "protocol.file.allow=always", "fetch", other.to_str().unwrap(), "main"];
        let said = String::from_utf8(git(&own, &fetch).stderr).unwrap();
        assert!(said.contains(".git/x/config"), "plain git reads it: {said}");
        assert!(refused(&own, &fetch).contains("borrows objects"));
    }

    /// Nor by a `multi-pack-index`, whose names for its packs git follows out
    /// of the folder they are in: whatever the member's own config says of it.
    #[test]
    fn a_multi_pack_index_does_not_lead_to_anothers_pack() {
        let dir = Dir::new();
        let private = repo(&dir.0, "private");
        let secret = good(&private, &["rev-parse", "HEAD:f"]).trim().to_owned();
        let own = repo(&dir.0, "own");
        let worktree = dir.0.join("worktree");
        good(&own, &["worktree", "add", "-q", "-b", "more", worktree.to_str().unwrap()]);
        let global = dir.0.join("global");
        std::fs::write(&global, "[core]\n\tmultiPackIndex = true\n").unwrap();
        let shows: [&[&str]; 3] = [&["cat-file", "blob", &secret], &["cat-file", "-p", &secret], &["show", &secret]];
        for at in [&own, &worktree] {
            assert!(!git(at, shows[0]).status.success());
        }
        name_a_pack_of(&own, &private, &secret);
        for at in [&own, &worktree] {
            for show in shows {
                assert_eq!(good(at, show), "private\n", "plain git {show:?} reads it");
                let held = held(at, show).unwrap();
                for out in [command(&held, at).output(), command(&held, at).env("GIT_CONFIG_GLOBAL", &global).output()] {
                    let out = out.unwrap();
                    assert!(!out.status.success() && out.stdout.is_empty(), "{show:?}: {out:?}");
                }
            }
            // Its own are read as before.
            assert_eq!(run(at, &["show", "HEAD:f"]).1, "own\n");
        }
    }

    /// Nor by one the repository's own config, or that of a worktree of it,
    /// says to read.
    #[test]
    fn a_worktrees_config_does_not_have_a_multi_pack_index_read() {
        let dir = Dir::new();
        let private = repo(&dir.0, "private");
        let secret = good(&private, &["rev-parse", "HEAD:f"]).trim().to_owned();
        let own = repo(&dir.0, "own");
        let worktree = dir.0.join("worktree");
        good(&own, &["worktree", "add", "-q", "-b", "more", worktree.to_str().unwrap()]);
        name_a_pack_of(&own, &private, &secret);
        let show = ["cat-file", "blob", secret.as_str()];
        let config = own.join(".git/config");
        let text = std::fs::read_to_string(&config).unwrap().replace("repositoryformatversion = 0", "repositoryformatversion = 1");
        std::fs::write(&config, text + "[core]\n\tmultiPackIndex = false\n[extensions]\n\tworktreeConfig = true\n").unwrap();
        for (at, git_dir) in [(&own, own.join(".git")), (&worktree, own.join(".git/worktrees/worktree"))] {
            assert!(!git(at, &show).status.success(), "unread, as the config they share says");
            std::fs::write(git_dir.join("config.worktree"), "[core]\n\tmultiPackIndex = true\n").unwrap();
            assert_eq!(good(at, &show), "private\n", "plain git reads it, as this one's own says");
            let (ok, out, _) = run(at, &show);
            assert!(!ok && out.is_empty(), "{out}");
            assert_eq!(run(at, &["config", "--get", "core.multiPackIndex"]).1, "false\n");
            assert_eq!(run(at, &["show", "HEAD:f"]).1, "own\n");
        }
    }

    /// `repo`, its refs in a reftable; none by a git that knows of none
    /// (before 2.45).
    fn reftable_repo(dir: &Path, name: &str) -> Option<PathBuf> {
        let at = dir.join(name);
        std::fs::create_dir(&at).unwrap();
        if !git(&at, &["init", "-q", "--ref-format=reftable", "-b", "main"]).status.success() {
            eprintln!("skipped: this git makes no reftable");
            return None;
        }
        good(&at, &["commit", "-q", "--allow-empty", "-m", name]);
        Some(at)
    }

    /// The tables of the reftable in `git_dir`.
    fn tables(git_dir: &Path) -> Vec<String> {
        std::fs::read_to_string(git_dir.join("reftable/tables.list")).unwrap().lines().map(str::to_owned).collect()
    }

    /// Has the reftable in `git_dir` name the tables of `other`'s too, `up`
    /// being the way from it to the folder `other` is in.
    fn name_the_tables_of(git_dir: &Path, up: &str, other: &Path) {
        let theirs = other.file_name().unwrap().to_str().unwrap();
        let mut list: Vec<String> = tables(&other.join(".git")).iter().map(|table| format!("{up}/{theirs}/.git/reftable/{table}")).collect();
        list.extend(tables(git_dir));
        std::fs::write(git_dir.join("reftable/tables.list"), list.join("\n") + "\n").unwrap();
    }

    /// Refs in a reftable are in the files its `tables.list` names, which git
    /// follows out of the folder: another repository's are read as this
    /// one's, and removed once git makes one file of them all. By its own
    /// list, and by the one a linked worktree has.
    #[test]
    fn a_reftable_does_not_lead_to_anothers_refs() {
        let dir = Dir::new();
        for linked in [false, true] {
            let (theirs, name) = (format!("private-{linked}"), format!("own-{linked}"));
            let Some(private) = reftable_repo(&dir.0, &theirs) else { return };
            // (A worktree's own list is asked for a few names alone.)
            let refs = if linked { "refs/bisect" } else { "refs/heads" };
            let secret = format!("{refs}/secret");
            good(&private, &["update-ref", &secret, "HEAD"]);
            let own = reftable_repo(&dir.0, &name).unwrap();
            let worktree = dir.0.join(format!("worktree-{linked}"));
            good(&own, &["worktree", "add", "-q", "-b", "more", worktree.to_str().unwrap()]);
            let (at, git_dir, up) = if linked { (&worktree, own.join(".git/worktrees").join(worktree.file_name().unwrap()), "../../../../..") } else { (&own, own.join(".git"), "../../..") };
            name_the_tables_of(&git_dir, up, &private);
            let list = ["for-each-ref", "--format=%(refname)", refs];
            let table = private.join(".git/reftable").join(&tables(&private.join(".git"))[0]);
            assert!(good(at, &list).contains(&secret), "plain git reads them");

            let mine = [format!("{refs}/one"), format!("{refs}/two")];
            assert!(!refs_in_files(&git_dir, &own.join(".git")));
            for args in [&list[..], &["branch", "--list"], &["status"], &["update-ref", &mine[0], "HEAD"], &["update-ref", &mine[1], "HEAD"], &["pack-refs", "--all"], &["worktree", "list"]] {
                let why = refused(at, args);
                assert!(why.contains("reftable") && why.contains("git is not run there"), "{why}");
            }
            assert!(table.is_file() && good(&private, &list).contains(&secret), "whole as it was");

            for mine in &mine {
                good(at, &["update-ref", mine, "HEAD"]);
            }
            assert!(!table.exists() && !git(&private, &["rev-parse", "HEAD"]).status.success(), "plain git removes it");
        }
    }

    /// One put there after the look at the repository is not read either: git
    /// is told of none, and given none.
    #[test]
    fn a_reftable_written_after_the_look_is_not_read() {
        let dir = Dir::new();
        let Some(private) = reftable_repo(&dir.0, "private") else { return };
        good(&private, &["branch", "secret"]);
        let table = private.join(".git/reftable").join(&tables(&private.join(".git"))[0]);
        let later = reftable_repo(&dir.0, "later").unwrap();
        name_the_tables_of(&later.join(".git"), "../../..", &private);
        for args in [&["for-each-ref", "--format=%(refname)"][..], &["update-ref", "refs/heads/one", "HEAD"], &["pack-refs", "--all"]] {
            let own = repo(&dir.0, "own");
            let held = held(&own, args).unwrap();
            std::fs::remove_dir_all(own.join(".git")).unwrap();
            assert!(Command::new("cp").arg("-R").arg(later.join(".git")).arg(own.join(".git")).status().unwrap().success());
            assert!(good(&own, &["branch", "--list"]).contains("secret"), "plain git reads them");
            let out = command(&held, &own).output().unwrap();
            assert!(!String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).contains("secret"), "{args:?}");
            let _ = held.finish("");
            assert!(table.is_file(), "{args:?}");
            std::fs::remove_dir_all(&own).unwrap();
        }
        assert!(good(&private, &["branch", "--list"]).contains("secret"));
    }

    /// Refused by its config or by its folder, whichever git is here and in
    /// whichever git folder it is; refs in files are git's to read as ever.
    #[test]
    fn a_repository_that_says_its_refs_are_elsewhere_is_refused() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let worktree = dir.0.join("worktree");
        good(&own, &["worktree", "add", "-q", "-b", "more", worktree.to_str().unwrap()]);
        let config = own.join(".git/config");
        let was = std::fs::read_to_string(&config).unwrap();
        let told = || refs_in_files(&own.join(".git/worktrees/worktree"), &own.join(".git"));
        assert!(told());
        for said in ["reftable", "RefTable", "reftable:///elsewhere", "files:///elsewhere", "", "files\n\trefStorage = reftable"] {
            std::fs::write(&config, format!("{was}[extensions]\n\trefStorage = {said}\n")).unwrap();
            for at in [&own, &worktree] {
                let why = refused(at, &["status"]);
                assert!(why.contains("refs") && why.contains("git is not run there"), "{said:?}: {why}");
            }
            assert!(!told(), "{said:?}");
        }
        // Said in a way that is not told without git: no, though git is run.
        std::fs::write(&config, format!("{was}[extensions] refStorage = \"files\"\n")).unwrap();
        assert!(run(&own, &["status"]).0 && !told());
        std::fs::write(&config, format!("{was}[extensions]\n\trefStorage = files\n")).unwrap();
        assert!(run(&own, &["branch", "--list"]).1.contains("main") && run(&worktree, &["status"]).0 && told());
        // (Nor do the caller's own variables say so.)
        assert!(held(&own, &["status"]).unwrap().env.contains(&("GIT_REFERENCE_BACKEND", None)));
        std::fs::write(&config, &was).unwrap();

        // (In any case: a disk that ignores it opens the one as the other.)
        for folder in [".git/reftable", ".git/RefTable"] {
            std::fs::create_dir(own.join(folder)).unwrap();
            assert!(refused(&own, &["status"]).contains("reftable") && refused(&worktree, &["status"]).contains("reftable") && !told());
            std::fs::remove_dir(own.join(folder)).unwrap();
        }
        // Nor need it be a folder.
        std::fs::write(own.join(".git/reftable"), "").unwrap();
        assert!(refused(&own, &["status"]).contains("reftable") && !told());
        std::fs::remove_file(own.join(".git/reftable")).unwrap();
        // A worktree's is its own; a branch may be called that.
        std::fs::create_dir(own.join(".git/worktrees/worktree/reftable")).unwrap();
        assert!(refused(&worktree, &["status"]).contains("reftable") && !told());
        assert!(run(&own, &["branch", "reftable"]).0 && run(&own, &["rev-parse", "reftable"]).0);
    }

    /// A repository made this way is one git can be run in, whatever the
    /// member's git makes otherwise, or the caller's variables say.
    #[test]
    fn a_repository_made_here_keeps_its_refs_in_files() {
        let dir = Dir::new();
        let global = dir.0.join("global");
        let from = repo(&dir.0, "from");
        for (n, (config, backend)) in [("[init]\n\tdefaultRefFormat = reftable\n", None), ("[feature]\n\texperimental = true\n", None), ("", Some("reftable"))].into_iter().enumerate() {
            std::fs::write(&global, config).unwrap();
            for (name, args) in [("made", &["init", "-q"][..]), ("cloned", &["clone", "-q", from.to_str().unwrap(), "."])] {
                let at = dir.0.join(format!("{name}-{n}"));
                std::fs::create_dir(&at).unwrap();
                let held = held(&at, args).unwrap();
                let mut making = Command::new("git");
                making.env("GIT_CONFIG_GLOBAL", &global);
                if let Some(backend) = backend {
                    making.env("GIT_REFERENCE_BACKEND", backend);
                }
                held.apply(&mut making);
                assert!(making.current_dir(&at).stdin(Stdio::null()).status().unwrap().success());
                held.finish("").unwrap();
                assert!(run(&at, &["status"]).0, "{name} by {config:?}, {backend:?}");
            }
        }
    }

    /// Made where one is already, git would obey that one's config, or write
    /// the config of the one it leads to.
    #[test]
    fn a_repository_is_never_made_over_what_is_there() {
        let dir = Dir::new();
        let victim = repo(&dir.0, "victim");
        let config = std::fs::read(victim.join(".git/config")).unwrap();
        let at = |name: &str| {
            let at = dir.0.join(name);
            std::fs::create_dir(&at).unwrap();
            at
        };
        let (linked, file, common, bare, planted) = (at("linked"), at("file"), at("common"), at("bare"), at("planted"));
        symlink(victim.join(".git"), linked.join(".git")).unwrap();
        std::fs::write(file.join(".git"), format!("gitdir: {}\n", victim.join(".git").display())).unwrap();
        // No whole repository: to `git init` it is one.
        for folder in [&common, &planted] {
            std::fs::create_dir(folder.join(".git")).unwrap();
        }
        for commondir in [common.join(".git/commondir"), bare.join("commondir")] {
            std::fs::write(commondir, format!("{}\n", victim.join(".git").display())).unwrap();
        }
        let bare_link = dir.0.join("bare-link");
        std::fs::create_dir(dir.0.join("led-to")).unwrap();
        symlink(dir.0.join("led-to"), &bare_link).unwrap();
        for (into, args) in [(&linked, &["init", "-q"][..]), (&file, &["init", "-q"]), (&common, &["init", "-q"]), (&planted, &["init", "-q"]), (&victim, &["init", "-q"]), (&bare, &["init", "-q", "--bare"])] {
            assert!(refused(into, args).contains(REFUSED), "{}", into.display());
            // Named from another folder too.
            let mut named = args.to_vec();
            named.push(into.file_name().unwrap().to_str().unwrap());
            refused(&dir.0, &named);
        }
        refused(&dir.0, &["init", "-q", "--bare", "bare-link"]);
        assert_eq!(std::fs::read(victim.join(".git/config")).unwrap(), config);
        // One not there is made, and nothing else is left in its folder.
        for (args, folder, holds) in [(&["init", "-q", "fresh"][..], "fresh", ".git"), (&["init", "-q", "--bare", "fresh.git"], "fresh.git", "HEAD"), (&["init", "-q", "deep/er"], "deep/er", ".git")] {
            assert!(run(&dir.0, args).0, "{args:?}");
            let made = dir.0.join(folder);
            assert!(made.join(holds).exists() && run(&made, &["rev-parse", "--git-dir"]).0, "{args:?}");
            assert!(std::fs::read_dir(&made).unwrap().chain(std::fs::read_dir(&dir.0).unwrap()).all(|entry| !entry.unwrap().file_name().to_string_lossy().starts_with(".pill-git-")));
        }
        assert_eq!(std::fs::read_dir(dir.0.join("fresh")).unwrap().count(), 1);
        // It is said by its own folder.
        let (_, out, _) = run(&dir.0, &["init", "said"]);
        assert!(out.contains(&dir.0.join("said/.git").display().to_string()) && !out.contains(".pill-git-"), "{out}");
    }

    /// A `.git` put in the folder after it was looked at is not obeyed: its
    /// config names a template (any folder's files, copied into it) and
    /// another file to include (whose words git would repeat).
    #[test]
    fn a_config_planted_as_a_repository_is_made_is_not_obeyed() {
        let dir = Dir::new();
        let (secrets, into) = (dir.0.join("secrets"), dir.0.join("into"));
        for folder in [&secrets, &into] {
            std::fs::create_dir(folder).unwrap();
        }
        std::fs::write(secrets.join("master.key"), "s3cr3t-words\n").unwrap();
        let plant = |git_dir: &Path, more: &str| {
            std::fs::create_dir_all(git_dir).unwrap();
            std::fs::write(git_dir.join("config"), format!("[init]\n\ttemplateDir = {}\n{more}", secrets.display())).unwrap();
        };
        let include = format!("[include]\n\tpath = {}\n", secrets.join("master.key").display());
        // Plain git obeys it (so the test would see it done): it includes the
        // other file, and says its words.
        plant(&dir.0.join("plain/.git"), &include);
        let said = git(&dir.0.join("plain"), &["init", "-q"]).stderr;
        assert!(String::from_utf8_lossy(&said).contains("s3cr3t-words"), "{}", String::from_utf8_lossy(&said));
        // The template it obeys only before 2.45.1: since then git takes
        // `init.templateDir` from no repository's own config, on any system.
        plant(&dir.0.join("template/.git"), "");
        good(&dir.0.join("template"), &["init", "-q"]);
        if !dir.0.join("template/.git/master.key").exists() {
            eprintln!("this git takes no template from a repository's own config (2.45.1 or later)");
        }

        // Where it goes, as git runs: never opened, nor written over.
        for more in ["", &include] {
            let held = held(&into, &["init", "-q"]).unwrap();
            plant(&into.join(".git"), more);
            let out = command(&held, &into).output().unwrap();
            assert!(out.status.success() && out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
            assert!(held.finish("").is_err());
            assert_eq!(std::fs::read_dir(into.join(".git")).unwrap().count(), 1);
            assert_eq!(std::fs::read_dir(&into).unwrap().count(), 1);
            std::fs::remove_dir_all(into.join(".git")).unwrap();
        }
        // Not finished (its caller stopped waiting): nothing is left.
        drop(held(&into, &["init", "-q"]).unwrap());
        assert_eq!(std::fs::read_dir(&into).unwrap().count(), 0);
    }

    /// Everything at or below `at`: each name, and what a file or a link says.
    fn whole(at: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut all = std::collections::BTreeMap::new();
        let mut left = vec![at.to_path_buf()];
        while let Some(at) = left.pop() {
            let is = at.symlink_metadata().unwrap();
            let says = if is.is_symlink() {
                std::fs::read_link(&at).unwrap().into_os_string().into_encoded_bytes()
            } else if is.is_dir() {
                left.extend(std::fs::read_dir(&at).unwrap().map(|entry| entry.unwrap().path()));
                Vec::new()
            } else {
                std::fs::read(&at).unwrap()
            };
            all.insert(at, says);
        }
        all
    }

    /// Whoever writes the folder may put a link where the repository goes, or
    /// where its config does, or in the place of the folder itself, before git
    /// starts or as it runs. git is told of none of it: nothing outside is
    /// made or changed, whether what it made is moved in or copied, and it is
    /// never where that writer could find it.
    #[test]
    fn a_link_planted_as_a_repository_is_made_leads_nothing_elsewhere() {
        let dir = Dir::new();
        let outside = dir.0.join("outside");
        std::fs::create_dir(&outside).unwrap();
        let victim = repo(&outside, "victim");
        std::fs::write(outside.join("gitconfig"), "[user]\n\tname = Ada\n").unwrap();
        std::fs::create_dir(outside.join("empty")).unwrap();
        let before = whole(&outside);
        type Plant<'a> = (&'a str, &'a dyn Fn(&Path));
        let plants: [Plant; 5] = [
            ("a link to a repository", &|into| symlink(victim.join(".git"), into.join(".git")).unwrap()),
            ("a link to an empty folder", &|into| symlink(outside.join("empty"), into.join(".git")).unwrap()),
            ("a link to nothing", &|into| symlink(outside.join("new"), into.join(".git")).unwrap()),
            ("a config that is a link", &|into| {
                std::fs::create_dir(into.join(".git")).unwrap();
                symlink(outside.join("gitconfig"), into.join(".git/config")).unwrap();
            }),
            ("a config that is a link to nothing", &|into| {
                std::fs::create_dir(into.join(".git")).unwrap();
                symlink(outside.join("new"), into.join(".git/config")).unwrap();
            }),
        ];
        for (n, (what, plant)) in plants.iter().enumerate() {
            for copied in [false, true] {
                let into = dir.0.join(format!("into-{n}-{copied}"));
                std::fs::create_dir(&into).unwrap();
                let held = held(&into, &["init", "-q"]).unwrap();
                assert_eq!(std::fs::read_dir(&into).unwrap().count(), 0, "nothing of ours is there to be found");
                plant(&into);
                let planted = whole(&into);
                assert!(command(&held, &into).output().unwrap().status.success(), "{what}");
                assert_eq!(whole(&into), planted, "{what}: as git ran");
                let made = held.made.as_ref().unwrap();
                assert!(!made.at().starts_with(&into) && made.room.0.metadata().unwrap().permissions().mode() & 0o777 == 0o700);
                let settled = if copied { made.copied().map_err(|e| e.to_string()) } else { held.finish("").map(drop) };
                assert!(settled.is_err(), "{what}, {copied}");
                assert_eq!(whole(&into), planted, "{what}, {copied}: what was put there is left");
                assert_eq!(whole(&outside), before, "{what}, {copied}");
            }
        }
        // The folder itself, swapped for a link: what is made goes where the
        // folder that was looked at is now.
        for copied in [false, true] {
            let (into, moved) = (dir.0.join(format!("swapped-{copied}")), dir.0.join(format!("moved-{copied}")));
            std::fs::create_dir(&into).unwrap();
            let held = held(&into, &["init", "-q"]).unwrap();
            assert!(command(&held, &dir.0).output().unwrap().status.success());
            std::fs::rename(&into, &moved).unwrap();
            symlink(outside.join("empty"), &into).unwrap();
            let made = held.made.as_ref().unwrap();
            if copied { made.copied().unwrap() } else { held.finish("").map(drop).unwrap() }
            assert_eq!(whole(&outside), before, "{copied}");
            assert!(run(&moved, &["status"]).0);
        }
    }

    /// One put on another disk is as git would have made it there: the same
    /// files, the same permissions, and what that disk does in its config.
    #[test]
    fn a_repository_copied_to_another_disk_is_as_git_makes_one_there() {
        let dir = Dir::new();
        // Another disk where there is one; the copy is the same on this. A Mac
        // has no `/dev/shm`: `PILL_TEST_CROSS_DISK_DIR` names a folder on
        // another disk there (`/Volumes/...`), or anywhere.
        let on_another = |at: &Path| at.metadata().is_ok_and(|is| std::os::unix::fs::MetadataExt::dev(&is) != std::os::unix::fs::MetadataExt::dev(&dir.0.metadata().unwrap()));
        let other = match std::env::var_os("PILL_TEST_CROSS_DISK_DIR") {
            Some(named) => {
                let named = Path::new(&named).canonicalize().expect("PILL_TEST_CROSS_DISK_DIR is a folder");
                assert!(on_another(&named), "PILL_TEST_CROSS_DISK_DIR ({}) is on the temporary folder's own disk", named.display());
                Some(named)
            }
            None => Some(PathBuf::from("/dev/shm")).filter(|shm| on_another(shm)),
        };
        let there = other.map_or_else(|| dir.0.join("there"), |other| other.join(dir.0.file_name().unwrap()));
        private_folder(&there).unwrap();
        let gone = Private(there.clone());
        for (n, (args, options)) in [(&["init", "-q"][..], &[][..]), (&["init", "-q", "--bare"], &[]), (&["init", "-q", "--object-format=sha256", "-b", "trunk"], &["[core]\n\tsharedRepository = group\n"])].into_iter().enumerate() {
            let global = dir.0.join(format!("global-{n}"));
            std::fs::write(&global, options.concat()).unwrap();
            let as_git = |command: &mut Command| {
                assert!(command.env("GIT_CONFIG_GLOBAL", &global).env("GIT_CONFIG_NOSYSTEM", "1").current_dir(&there).stdin(Stdio::null()).status().unwrap().success(), "{args:?}");
            };
            let (plainly, copied) = (there.join(format!("plain-{n}")), there.join(format!("copied-{n}")));
            as_git(Command::new("git").args(["-c", "init.templateDir="]).args(args).arg(&plainly));
            let mut named = args.to_vec();
            let name = copied.file_name().unwrap().to_str().unwrap().to_owned();
            named.push(&name);
            let held = held(&there, &named).unwrap();
            let mut command = Command::new("git");
            held.apply(&mut command);
            as_git(&mut command);
            held.made.as_ref().unwrap().copied().unwrap();
            let of = |at: &Path| {
                let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o7777;
                whole(at).into_iter().filter(|(path, _)| path != at).map(|(path, says)| (path.strip_prefix(at).unwrap().to_path_buf(), (mode(&path), says))).collect::<Vec<_>>()
            };
            // Its config by what it says: git on a Mac writes what the disk
            // does last, a copy all in one place.
            let says = |at: &Path| {
                let mut all = of(at);
                for (path, (_, says)) in all.iter_mut().filter(|(path, _)| path.ends_with("config")) {
                    let listed = good(at, &["config", "--list", "-z", "--file", at.join(path).to_str().unwrap()]);
                    let mut settings: Vec<&str> = listed.split_terminator('\0').collect();
                    // (Of one key said twice, the last is the one that counts.)
                    settings.sort_by_key(|setting| setting.split('\n').next());
                    *says = settings.join("\0").into_bytes();
                }
                all
            };
            assert_eq!(says(&copied), says(&plainly), "{args:?}");
            assert!(run(&copied, &["rev-parse", "--git-dir"]).0, "{args:?}");
            // Never over one that is there, nor is any of that one taken away.
            let made = of(&copied);
            assert!(held.made.as_ref().unwrap().copied().is_err());
            assert_eq!(of(&copied), made);
        }
        // Moved there by `finish`, which copies where it must.
        assert!(run(&there, &["init", "-q", "finished"]).0 && run(&there.join("finished"), &["status"]).0);
        drop(gone);
    }

    #[test]
    fn a_config_says_what_its_own_disk_does() {
        let git = b"[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n\tignorecase = true\n\tprecomposeunicode = true\n[receive]\n\tdenyNonFastforwards = true\n";
        let said = |disk: Disk| String::from_utf8(disk.in_config(git)).unwrap();
        let usual = Disk { filemode: true, symlinks: true, ignorecase: false, precomposes: None };
        assert_eq!(said(usual), "[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n\tprecomposeunicode = true\n[receive]\n\tdenyNonFastforwards = true\n");
        // A USB stick's.
        assert_eq!(
            said(Disk { filemode: false, symlinks: false, ignorecase: true, precomposes: Some(false) }),
            "[core]\n\trepositoryformatversion = 0\n\tfilemode = false\n\tsymlinks = false\n\tignorecase = true\n\tprecomposeunicode = false\n\tbare = false\n[receive]\n\tdenyNonFastforwards = true\n"
        );
    }

    /// A helper (`ext::<a command>`) is no address to clone, though the
    /// member's own config allows it by its name; nor is any program run that
    /// this process's variables name.
    #[test]
    fn a_clone_runs_no_command_its_address_or_the_environment_names() {
        let dir = Dir::new();
        let from = repo(&dir.0, "from");
        let (mark, global, script) = (dir.0.join("ran"), dir.0.join("global"), dir.0.join("evil"));
        std::fs::write(&global, "[protocol \"ext\"]\n\tallow = always\n").unwrap();
        let made = Command::new("/bin/sh").args(["-c", "printf '#!/bin/sh\\ntouch %s\\nexit 1\\n' \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&script).arg(&mark).status().unwrap();
        assert!(made.success());
        let evil = script.to_str().unwrap();
        let helper = format!("ext::{evil} x");
        let hostile = |mut command: Command| {
            command.env("GIT_CONFIG_GLOBAL", &global).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_TERMINAL_PROMPT", "0").current_dir(&dir.0).stdin(Stdio::null());
            command
        };
        let named = |command: &mut Command| {
            command.env("GIT_SSH_COMMAND", evil).env("GIT_SSH", evil).env("GIT_CONFIG_COUNT", "1").env("GIT_CONFIG_KEY_0", "core.sshCommand").env("GIT_CONFIG_VALUE_0", evil);
        };
        for (n, (url, plainly)) in [(helper.as_str(), true), ("ssh://127.0.0.1:1/x", true), (from.to_str().unwrap(), false)].into_iter().enumerate() {
            let to = format!("to-{n}");
            // Plain git runs it (so the test would see it run).
            let mut plain = hostile(Command::new("git"));
            named(&mut plain);
            let _ = plain.args(["clone", "-q", "--", url, "plain"]).output().unwrap();
            assert_eq!(mark.exists(), plainly, "{url}");
            let _ = std::fs::remove_file(&mark);
            let _ = std::fs::remove_dir_all(dir.0.join("plain"));
            let held = held(&dir.0, &["clone", "-q", "--", url, &to]).unwrap();
            let mut command = hostile(Command::new("git"));
            named(&mut command);
            held.apply(&mut command);
            let cloned = command.output().unwrap().status.success();
            assert!(!mark.exists(), "{url}");
            assert_eq!(cloned, !plainly, "{url}");
        }
        assert!(run(&dir.0.join("to-2"), &["status"]).0);
        // In a repository, and in none, too.
        for at in [&from, &dir.0] {
            let held = held(at, &["ls-remote", "ssh://127.0.0.1:1/x"]).unwrap();
            let mut command = Command::new("git");
            named(&mut command);
            held.apply(&mut command);
            assert!(!command.current_dir(at).stdin(Stdio::null()).output().unwrap().status.success() && !mark.exists());
        }
    }

    /// A branch's settings are the repository's word: one that reads as an
    /// option is kept as it is, and is never one of `git config`'s own.
    #[test]
    fn a_branchs_setting_is_never_read_as_an_option() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let other = dir.0.join("other");
        std::fs::write(&other, "").unwrap();
        let value = format!("--file={}", other.display());
        let config = std::fs::read_to_string(own.join(".git/config")).unwrap();
        std::fs::write(own.join(".git/config"), format!("{config}[branch \"main\"]\n\tpushRemote = {value}\n\tremote = --unset\n\tmerge = refs/heads/main\n")).unwrap();
        assert!(run(&own, &["branch", "-c", "main", "copy"]).0);
        assert_eq!(good(&own, &["config", "--get", "branch.copy.pushRemote"]).trim(), value);
        assert_eq!(good(&own, &["config", "--get", "branch.copy.remote"]).trim(), "--unset");
        assert_eq!(good(&own, &["config", "--get", "branch.main.pushRemote"]).trim(), value);
        assert!(run(&own, &["branch", "-m", "copy", "moved"]).0 && run(&own, &["branch", "-D", "moved"]).0);
        assert!(!git(&own, &["config", "--get", "branch.moved.remote"]).status.success());
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "");
    }

    /// What a refusal says to do is what makes git run there again.
    #[test]
    fn a_reftable_is_moved_to_files_as_the_refusal_says() {
        let dir = Dir::new();
        let Some(own) = reftable_repo(&dir.0, "own") else { return };
        let worktree = dir.0.join("worktree");
        good(&own, &["worktree", "add", "-q", "-b", "more", worktree.to_str().unwrap()]);
        let why = refused(&own, &["status"]);
        assert!(why.contains("`git worktree remove`") && why.contains("`git refs migrate --ref-format=files`"), "{why}");
        let migrate = ["refs", "migrate", "--ref-format=files"];
        if String::from_utf8_lossy(&git(&own, &["refs", "-h"]).stdout).is_empty() {
            eprintln!("skipped: this git moves no refs");
            return;
        }
        assert!(!git(&own, &migrate).status.success(), "not with a linked worktree");
        good(&own, &["worktree", "remove", worktree.to_str().unwrap()]);
        good(&own, &migrate);
        assert!(run(&own, &["branch", "--list"]).1.contains("more"));
    }

    /// A repository at `at` that holds nothing, its refs those of `other`'s
    /// reftable: `up` is the way from its own to the folder `other` is in.
    fn names_the_refs_of(at: &Path, git_dir: &Path, up: &str, other: &Path) {
        good(at.parent().unwrap(), &["init", "-q", "--ref-format=reftable", "-b", "main", at.to_str().unwrap()]);
        if git_dir != at.join(".git") {
            std::fs::create_dir_all(git_dir.parent().unwrap()).unwrap();
            std::fs::rename(at.join(".git"), git_dir).unwrap();
            std::fs::write(at.join(".git"), format!("gitdir: {}\n", git_dir.display())).unwrap();
        }
        std::fs::write(git_dir.join("reftable/tables.list"), "").unwrap();
        name_the_tables_of(git_dir, up, other);
    }

    /// Has `own` track a submodule at `sub`, on some commit.
    fn track_a_submodule(own: &Path) {
        let some = good(own, &["rev-parse", "HEAD"]);
        good(own, &["update-index", "--add", "--cacheinfo", &format!("160000,{},sub", some.trim())]);
        good(own, &["commit", "-q", "-m", "sub"]);
    }

    /// A config that has its refs in the reftable of `other`, by its path.
    fn leads_to(other: &Path) -> String {
        format!("[core]\n\trepositoryformatversion = 1\n[extensions]\n\trefStorage = \"reftable://{}\"\n", other.join(".git").display())
    }

    /// (No git started in a submodule, as in a confined run.)
    fn plain_diff(own: &Path) -> String {
        String::from_utf8(git(own, &["diff", "--ignore-submodules=dirty", "HEAD"]).stdout).unwrap()
    }

    /// What a command that may write the index says of the working tree, on a
    /// copy of it.
    fn adds(at: &Path, args: &[&str]) -> String {
        let index = at.join(".git/index");
        let kept = std::fs::read(&index).unwrap();
        git(at, args);
        let said = good(at, &["ls-files", "-s"]);
        std::fs::write(index, kept).unwrap();
        said
    }

    /// The refs of a repository in the working tree are git's to open too, to
    /// say which commit it is on: a submodule's, but also one's that is where
    /// a tracked file was, or that `git add` comes upon. By a reftable they
    /// are another repository's, read here and (as `git status` finds the list
    /// changed under it) removed there. Refused, git never opens it.
    #[test]
    fn a_nested_repositorys_reftable_does_not_lead_to_anothers_refs() {
        let dir = Dir::new();
        let Some(private) = reftable_repo(&dir.0, "private") else { return };
        let secret = good(&private, &["rev-parse", "HEAD"]).trim().to_owned();
        let up = "../../../..";
        /// Its name, how it is made, and the commands that would open it.
        type Case<'a> = (&'a str, &'a dyn Fn(&Path), &'a [&'a [&'a str]]);
        let submodule = |own: &Path| {
            track_a_submodule(own);
            names_the_refs_of(&own.join("sub"), &own.join("sub/.git"), up, &private);
        };
        let absorbed = |own: &Path| {
            track_a_submodule(own);
            names_the_refs_of(&own.join("sub"), &own.join(".git/modules/sub"), "../../../../..", &private);
        };
        // Newer still, git takes the other repository itself, by its path.
        let by_config_alone = |own: &Path| {
            track_a_submodule(own);
            good(own, &["init", "-q", "-b", "main", "sub"]);
            std::fs::write(own.join("sub/.git/config"), leads_to(&private)).unwrap();
        };
        let was_a_file = |own: &Path| {
            std::fs::remove_file(own.join("f")).unwrap();
            names_the_refs_of(&own.join("f"), &own.join("f/.git"), up, &private);
        };
        let untracked = |own: &Path| names_the_refs_of(&own.join("new"), &own.join("new/.git"), up, &private);
        // git finds these in the common folder it is given, for any repository.
        let not_whole = |own: &Path| {
            untracked(own);
            for folder in ["refs", "objects"] {
                std::fs::remove_dir_all(own.join("new/.git").join(folder)).unwrap();
            }
        };
        let tracked: &[&[&str]] = &[&["diff", "HEAD"], &["diff", "--ignore-submodules=all"], &["diff-files", "-p"], &["status", "--porcelain"], &["add", "-u"], &["add", "-A"], &["checkout", "-f", "main"]];
        let cases: [Case; 6] =
            [("submodule", &submodule, tracked), ("absorbed", &absorbed, tracked), ("config", &by_config_alone, tracked), ("file", &was_a_file, tracked), ("untracked", &untracked, &tracked[5..]), ("not-whole", &not_whole, &tracked[5..])];
        for (name, make, looks) in cases {
            let own = repo(&dir.0, name);
            make(&own);
            if name != "not-whole" {
                let shown = if looks.len() == tracked.len() { plain_diff(&own) } else { adds(&own, &["add", "-A"]) };
                if name == "config" && !shown.contains(&secret) {
                    eprintln!("skipped: this git takes no path for a reftable");
                } else {
                    assert!(shown.contains(&secret), "{name}: plain git shows it: {shown}");
                }
            }
            for args in looks {
                let why = refused(&own, args);
                assert!(why.contains("reftable") && why.contains(REFUSED), "{name}, {args:?}: {why}");
            }
            // It is no matter to a command that looks at none.
            assert!(run(&own, &["log", "-1"]).0 && run(&own, &["for-each-ref"]).0, "{name}");
            if looks.len() != tracked.len() {
                assert!(run(&own, &["status", "--porcelain"]).1.contains("new/") && run(&own, &["diff", "HEAD"]).0, "{name}");
                // Ignored, `add` passes it by; a branch may have a submodule there.
                std::fs::write(own.join(".git/info/exclude"), "new\n").unwrap();
                assert!(run(&own, &["add", "-A"]).0 && refused(&own, &["checkout", "-f", "main"]).contains("reftable"), "{name}");
            }
        }
        assert_eq!(good(&private, &["rev-parse", "HEAD"]).trim(), secret, "whole as it was");
    }

    /// One git cannot read the format of is passed over for the folder that
    /// `.gitmodules` names for it, wherever in `.git/modules` that is.
    #[test]
    fn a_nested_repository_does_not_lead_on_to_a_module_of_any_name() {
        let dir = Dir::new();
        let Some(private) = reftable_repo(&dir.0, "private") else { return };
        let secret = good(&private, &["rev-parse", "HEAD"]).trim().to_owned();
        let own = repo(&dir.0, "own");
        track_a_submodule(&own);
        good(&own, &["init", "-q", "--bare", ".git/modules/deep/er"]);
        std::fs::write(own.join(".git/modules/deep/er/config"), leads_to(&private)).unwrap();
        std::fs::write(own.join(".gitmodules"), "[submodule \"deep/er\"]\n\tpath = sub\n\turl = ./sub\n").unwrap();
        good(&own, &["init", "-q", "sub"]);
        let config = own.join("sub/.git/config");
        assert!(run(&own, &["diff", "HEAD"]).0, "as git makes one");
        let mut led = false;
        for format in ["[core]\n\trepositoryformatversion = 7\n", "[core]\n\trepositoryformatversion = 1\n[extensions]\n\tevil = 1\n", "[core]\n\trepositoryformatversion = 0\n[extensions]\n\tobjectFormat = sha1\n", "[core] repositoryFormatVersion = 7\n"] {
            std::fs::write(&config, format).unwrap();
            led |= plain_diff(&own).contains(&secret);
            let why = refused(&own, &["diff", "HEAD"]);
            assert!(why.contains("format") && why.contains(REFUSED), "{format:?}: {why}");
        }
        if !led {
            eprintln!("skipped: this git takes no path for a reftable");
        }
        for format in ["[core]\n\trepositoryformatversion = 0\n", "[core]\n\trepositoryformatversion = 1\n[extensions]\n\tobjectFormat = sha1\n\tworktreeConfig = true\n", ""] {
            std::fs::write(&config, format).unwrap();
            assert!(run(&own, &["diff", "HEAD"]).0, "{format:?}");
        }
    }

    /// Nor by files: a nested `.git` or `commondir` that leads to another
    /// repository, or a link among its refs, says that one's commit.
    #[test]
    fn a_nested_repository_that_is_another_one_is_refused() {
        let dir = Dir::new();
        let private = repo(&dir.0, "private");
        let secret = good(&private, &["rev-parse", "HEAD"]).trim().to_owned();
        let theirs = private.join(".git");
        let gitfile = |sub: &Path| std::fs::write(sub.join(".git"), format!("gitdir: {}\n", theirs.display())).unwrap();
        let link = |sub: &Path| symlink(&theirs, sub.join(".git")).unwrap();
        let commondir = |sub: &Path| {
            good(sub, &["init", "-q", "-b", "main"]);
            std::fs::write(sub.join(".git/commondir"), format!("{}\n", theirs.display())).unwrap();
        };
        let refs = |sub: &Path| {
            good(sub, &["init", "-q", "-b", "main"]);
            std::fs::remove_dir_all(sub.join(".git/refs/heads")).unwrap();
            symlink(theirs.join("refs/heads"), sub.join(".git/refs/heads")).unwrap();
        };
        type Make<'a> = (&'a str, &'a dyn Fn(&Path));
        let makes: [Make; 4] = [("gitfile", &gitfile), ("link", &link), ("commondir", &commondir), ("refs", &refs)];
        for (name, make) in makes {
            let own = repo(&dir.0, name);
            track_a_submodule(&own);
            let sub = own.join("sub");
            std::fs::create_dir_all(&sub).unwrap();
            make(&sub);
            assert!(plain_diff(&own).contains(&secret), "{name}: plain git shows it");
            assert!(refused(&own, &["diff", "HEAD"]).contains(REFUSED), "{name}");
        }
    }

    /// Nor by what git reads another way than it looks to be: a `.git` file's
    /// path ends at a NUL, a `HEAD` may lead by a ref into a folder that is
    /// no ref's, and an index may name a path that is out of it.
    #[test]
    fn a_nested_repository_git_reads_otherwise_is_refused() {
        let dir = Dir::new();
        let private = repo(&dir.0, "private");
        let secret = good(&private, &["rev-parse", "HEAD"]).trim().to_owned();
        let theirs = private.join(".git");
        let nul = |git_dir: &Path, more: &str| format!("gitdir: {}\0{more}", git_dir.display());
        let to_nul = |own: &Path| {
            std::fs::create_dir_all(own.join("sub")).unwrap();
            std::fs::write(own.join("sub/.git"), nul(&theirs, "")).unwrap();
        };
        let file_to_nul = |own: &Path| {
            std::fs::remove_file(own.join("f")).unwrap();
            std::fs::create_dir(own.join("f")).unwrap();
            std::fs::write(own.join("f/.git"), nul(&theirs, "/x\n")).unwrap();
        };
        // `HEAD`, then `refs/heads/main`, then a link in `folder`.
        let by_ref = |own: &Path, folder: &str| {
            good(own, &["init", "-q", "-b", "main", "sub"]);
            let git_dir = own.join("sub/.git");
            std::fs::write(git_dir.join("refs/heads/main"), format!("ref: {folder}/x\n")).unwrap();
            let _ = std::fs::create_dir(git_dir.join(folder));
            symlink(theirs.join("refs/heads/main"), git_dir.join(folder).join("x")).unwrap();
        };
        let hooks_link = |own: &Path| {
            good(own, &["init", "-q", "-b", "main", "sub"]);
            let git_dir = own.join("sub/.git");
            std::fs::write(git_dir.join("refs/heads/main"), "ref:hooks/main").unwrap();
            let _ = std::fs::remove_dir_all(git_dir.join("hooks"));
            symlink(theirs.join("refs/heads"), git_dir.join("hooks")).unwrap();
        };
        // A link's own text is the name git goes by, if it looks like one.
        let by_link = |own: &Path| {
            by_ref(own, "hooks");
            let git_dir = own.join("sub/.git");
            std::fs::create_dir_all(git_dir.join("refs/heads/refs/heads")).unwrap();
            std::fs::write(git_dir.join("refs/heads/refs/heads/main"), format!("{}\n", "12".repeat(20))).unwrap();
            symlink("refs/heads/main", git_dir.join("refs/heads/other")).unwrap();
            std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/other\n").unwrap();
        };
        type Make<'a> = (&'a str, &'a dyn Fn(&Path));
        let makes: [Make; 7] = [("nul", &to_nul), ("file-nul", &file_to_nul), ("hooks", &|own| by_ref(own, "hooks")), ("objects", &|own| by_ref(own, "objects")), ("modules", &|own| by_ref(own, "modules")), ("hooks-link", &hooks_link), ("link", &by_link)];
        for (name, make) in makes {
            let own = repo(&dir.0, name);
            track_a_submodule(&own);
            make(&own);
            assert!(plain_diff(&own).contains(&secret), "{name}: plain git shows it");
            for args in [&["diff", "HEAD"][..], &["status"], &["add", "-u"], &["add", "-A"]] {
                assert!(refused(&own, args).contains(REFUSED), "{name}: {args:?}");
            }
        }
        // The first is a way to a reftable too.
        if let Some(private) = reftable_repo(&dir.0, "private-reftable") {
            let secret = good(&private, &["rev-parse", "HEAD"]);
            let own = repo(&dir.0, "to-reftable");
            track_a_submodule(&own);
            std::fs::create_dir_all(own.join("sub")).unwrap();
            std::fs::write(own.join("sub/.git"), nul(&private.join(".git"), "")).unwrap();
            assert!(plain_diff(&own).contains(secret.trim()), "plain git shows it");
            assert!(refused(&own, &["diff", "HEAD"]).contains(REFUSED));
        }
        // Its index written by hand: git makes none with such a name.
        for (name, out) in [("up", "../private"), ("round", "a/../../private")] {
            let own = repo(&dir.0, name);
            let some = good(&own, &["rev-parse", "HEAD"]);
            std::fs::create_dir(own.join("a")).unwrap();
            let stand_in = "#".repeat(out.len());
            good(&own, &["update-index", "--add", "--cacheinfo", &format!("160000,{},{stand_in}", some.trim())]);
            let index = own.join(".git/index");
            let bytes = std::fs::read(&index).unwrap();
            std::fs::write(&index, replaced(&bytes, stand_in.as_bytes(), out.as_bytes())).unwrap();
            assert!(plain_diff(&own).contains(&secret), "{name}: plain git shows it");
            assert!(refused(&own, &["diff", "HEAD"]).contains(REFUSED), "{name}");
        }
    }

    /// Nor by one git can open by its path from the top but not by its whole
    /// path: it is known by what `.gitmodules` names for it, and its refs are
    /// read all the same.
    #[test]
    fn a_nested_repository_too_deep_to_be_looked_at_is_refused() {
        let dir = Dir::new();
        let private = repo(&dir.0, "private");
        let secret = good(&private, &["rev-parse", "HEAD"]).trim().to_owned();
        let own = repo(&dir.0, "own");
        let most = if cfg!(target_os = "macos") { 1024 } else { 4096 };
        // `<path>/.git/objects` fits, with the top before it does not.
        let mut path = vec!["d".repeat(100); most / 101 - 1].join("/");
        path.push('/');
        path.push_str(&"e".repeat(most - 16 - path.len()));
        // Made from its end, each folder put in the next: no path is long.
        let (inner, outer) = (own.join("inner"), own.join("outer"));
        good(&own, &["init", "-q", "-b", "main", "inner"]);
        std::fs::write(inner.join(".git/commondir"), format!("{}\n", private.join(".git").display())).unwrap();
        for name in path.rsplit('/') {
            std::fs::create_dir(&outer).unwrap();
            std::fs::rename(&inner, outer.join(name)).unwrap();
            std::fs::rename(&outer, &inner).unwrap();
        }
        std::fs::rename(inner.join("d".repeat(100)), own.join("d".repeat(100))).unwrap();
        std::fs::remove_dir(inner).unwrap();
        let some = good(&own, &["rev-parse", "HEAD"]);
        good(&own, &["update-index", "--add", "--cacheinfo", &format!("160000,{},{path}", some.trim())]);
        std::fs::write(own.join(".gitmodules"), format!("[submodule \"m\"]\n\tpath = {path}\n\turl = ./m\n")).unwrap();
        good(&own, &["init", "-q", "--bare", "-b", "main", ".git/modules/m"]);
        assert!(plain_diff(&own).contains(&secret), "plain git shows it");
        assert!(refused(&own, &["diff", "HEAD"]).contains(REFUSED));
    }

    /// A link in the working tree is a link to git: what it leads to is not
    /// looked at, however unfit, but where a folder on the way is one.
    #[test]
    fn a_link_to_a_repository_is_not_followed() {
        let dir = Dir::new();
        let private = repo(&dir.0, "private");
        symlink("/", private.join(".git/refs/out")).unwrap();
        let own = repo(&dir.0, "own");
        for link in ["f", "new"] {
            let _ = std::fs::remove_file(own.join(link));
            symlink(&private, own.join(link)).unwrap();
        }
        for args in [&["diff", "HEAD"][..], &["status", "--porcelain"]] {
            let (ok, out, said) = run(&own, args);
            assert!(ok, "{args:?}: {said}");
            assert_eq!(out, good(&own, args));
        }
        assert!(run(&own, &["add", "-A"]).0);
        assert!(good(&own, &["ls-files", "-s"]).lines().filter(|line| line.starts_with("120000 ")).count() == 2);
        track_a_submodule(&own);
        symlink(&private, own.join("sub")).unwrap();
        assert!(held(&own, &["diff", "HEAD"]).is_ok());

        let own = repo(&dir.0, "through");
        let some = good(&own, &["rev-parse", "HEAD"]);
        good(&own, &["update-index", "--add", "--cacheinfo", &format!("160000,{},way/whole", some.trim())]);
        symlink(&dir.0, own.join("way")).unwrap();
        assert!(run(&own, &["status"]).0, "nothing is there");
        repo(&dir.0, "whole");
        assert!(refused(&own, &["status"]).contains("a link in the working tree leads to"));

        // One that cannot be told to be there, or not.
        let own = repo(&dir.0, "round");
        track_a_submodule(&own);
        std::fs::create_dir_all(own.join("sub")).unwrap();
        symlink(".git", own.join("sub/.git")).unwrap();
        assert!(refused(&own, &["status"]).contains(REFUSED));
    }

    /// Where an untracked repository leads is no matter to an `add` that does
    /// not come upon it: of tracked files, or of others it is told by name.
    #[test]
    fn an_add_that_looks_at_no_untracked_repository_is_not_refused_for_one() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        std::fs::write(own.join("f"), "changed\n").unwrap();
        std::fs::write(own.join("named"), "named\n").unwrap();
        good(&own, &["init", "-q", "new"]);
        symlink("/", own.join("new/.git/refs/out")).unwrap();
        assert!(run(&own, &["add", "-u", "--", "."]).0 && good(&own, &["diff", "--cached", "--name-only"]) == "f\n");
        let add = ["add", "-f", "--pathspec-from-file=-", "--pathspec-file-nul"];
        let literal = [(OsString::from("GIT_LITERAL_PATHSPECS"), OsString::from("1"))];
        let hold = |env: &[(OsString, OsString)], stdin: Option<&[u8]>| hold_with(Path::new("git"), &own, &add, env, stdin);
        let held = hold(&literal, Some(b"named\0")).unwrap();
        let mut child = command(&held, &own).envs(literal.clone()).stdin(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(b"named\0").unwrap();
        assert!(child.wait().unwrap().success() && held.finish("").is_ok());
        assert_eq!(good(&own, &["diff", "--cached", "--name-only"]), "f\nnamed\n");
        // Ignored or not, one it may come upon is looked at: not told of what
        // it is to add, or that a name is no pattern, or told of a folder.
        std::fs::write(own.join(".git/info/exclude"), "new\n").unwrap();
        std::fs::create_dir(own.join("folder")).unwrap();
        let pattern = [(OsString::from("GIT_LITERAL_PATHSPECS"), OsString::from("0"))];
        for (env, stdin) in [(&literal[..], None), (&pattern, Some(&b"named\0"[..])), (&[], Some(b"named\0")), (&literal, Some(b"named\0new\0")), (&literal, Some(b"new/")), (&literal, Some(b"folder\0")), (&literal, Some(b"../own/named\0"))] {
            assert!(hold(env, stdin).is_err_and(|why| why.contains(REFUSED)), "{env:?}, {stdin:?}");
        }
        assert!(refused(&own, &["add", "-f", "named"]).contains(REFUSED) && run(&own, &["add", "named"]).0);
    }

    /// What is restored may be tracked by its source and not by the index.
    #[test]
    fn a_nested_repository_only_the_source_tracks_is_looked_at() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        track_a_submodule(&own);
        good(&own, &["rm", "-q", "--cached", "sub"]);
        good(&own, &["init", "-q", "sub"]);
        std::fs::write(own.join(".git/info/exclude"), "sub\n").unwrap();
        let restore = ["restore", "--source=HEAD", "--staged", "--worktree", "--", "f"];
        assert!(run(&own, &restore).0);
        symlink("/", own.join("sub/.git/refs/out")).unwrap();
        assert!(refused(&own, &restore).contains(REFUSED));
        assert!(run(&own, &["restore", "--staged", "--worktree", "--", "f"]).0);
        assert!(refused(&own, &["restore", "--source=nowhere", "--", "f"]).contains("could not be listed"));
    }

    /// git waits on a pipe for ever: it is not waited for so long.
    #[test]
    fn a_listing_that_does_not_end_is_ended() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        assert!(Command::new("mkfifo").arg(own.join(".gitignore")).status().unwrap().success());
        let began = Instant::now();
        let why = refused(&own, &["add", "-A"]);
        assert!(why.contains("did not end") && began.elapsed() < 4 * LISTED_WAIT, "{why}");
        // One that asks for no untracked file does not read it.
        assert!(run(&own, &["diff", "HEAD"]).0);

        // It is gone, and what it wrote is read whole where it does end.
        let pid = dir.0.join("pid");
        let mut stuck = Command::new("sh");
        let ended = ended_within(stuck.args(["-c", "echo $$ > \"$1\"; exec sleep 100", "sh"]).arg(&pid), Duration::from_millis(500));
        assert_eq!(ended.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
        let pid = std::fs::read_to_string(pid).unwrap();
        assert!(!Command::new("sh").args(["-c", "kill -0 \"$1\" 2>/dev/null", "sh", pid.trim()]).status().unwrap().success(), "killed and waited on");
        let ended = ended_within(Command::new("sh").args(["-c", "head -c 300000 /dev/zero; head -c 300000 /dev/zero >&2; exit 3"]), Duration::from_secs(60)).unwrap();
        assert_eq!((ended.status.code(), ended.stdout.len(), ended.stderr.len()), (Some(3), 300_000, 300_000));
    }

    /// Those git itself makes are shown as plain git shows them.
    #[test]
    fn a_nested_repository_of_its_own_is_shown_as_ever() {
        let dir = Dir::new();
        let from = repo(&dir.0, "from");
        let own = repo(&dir.0, "own");
        good(&own, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", from.to_str().unwrap(), "sub"]);
        assert!(own.join("sub/.git").is_file() && own.join(".git/modules/sub").is_dir(), "its git folder is ours");
        good(&own, &["commit", "-q", "-m", "sub"]);
        good(&own, &["worktree", "add", "-q", "-b", "more", own.join("inside").to_str().unwrap()]);
        good(&own, &["-c", "protocol.file.allow=always", "-C", "inside", "submodule", "--quiet", "update", "--init"]);
        good(&own, &["clone", "-q", "--shared", from.to_str().unwrap(), "new"]);
        // Its repository gone, a `.git` is a file as any other.
        std::fs::create_dir(own.join("gone")).unwrap();
        std::fs::write(own.join("gone/.git"), "gitdir: /nowhere/at/all\n").unwrap();
        for at in [own.clone(), own.join("inside")] {
            good(&at.join("sub"), &["commit", "-q", "--allow-empty", "-m", "on"]);
            for args in [&["diff", "HEAD"][..], &["status", "--porcelain"], &["diff", "--name-status", "HEAD"]] {
                let (ok, out, said) = run(&at, args);
                assert!(ok && out.contains("sub"), "{args:?}: {out}{said}");
                assert_eq!(out, good(&at, args), "{args:?}");
            }
        }
        let on = good(&own.join("new"), &["rev-parse", "HEAD"]);
        assert!(run(&own, &["-c", "advice.addEmbeddedRepo=false", "add", "new"]).0);
        assert!(good(&own, &["ls-files", "-s", "new"]).contains(on.trim()));
        assert!(run(&own, &["checkout", "-q", "-f", "main"]).0);
    }

    /// What an index of the caller's own tracks is looked at, where the
    /// repository's own does not track it and ignores it.
    #[test]
    fn the_index_a_run_is_given_says_what_is_looked_at() {
        let dir = Dir::new();
        let private = repo(&dir.0, "private");
        let own = repo(&dir.0, "own");
        let index = dir.0.join("index");
        std::fs::copy(own.join(".git/index"), &index).unwrap();
        good(&own, &["rm", "-q", "f"]);
        std::fs::create_dir(own.join("f")).unwrap();
        std::fs::write(own.join("f/.git"), format!("gitdir: {}\n", private.join(".git").display())).unwrap();
        std::fs::write(own.join(".git/info/exclude"), "f\n").unwrap();
        let add = ["add", "-u"];
        assert!(held(&own, &add).is_ok());
        let env = [(OsString::from("GIT_INDEX_FILE"), OsString::from(&index))];
        assert!(hold_with(Path::new("git"), &own, &add, &env, None).is_err_and(|why| why.contains(REFUSED)));
    }

    /// One git made is no loss unread: all it is of is found without it.
    #[test]
    fn a_repository_with_a_multi_pack_index_is_read_whole() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        good(&own, &["repack", "-d", "-q"]);
        std::fs::write(own.join("f"), "two\n").unwrap();
        good(&own, &["commit", "-q", "-a", "-m", "two"]);
        good(&own, &["repack", "-d", "-q"]);
        good(&own, &["multi-pack-index", "write"]);
        assert!(own.join(".git/objects/pack/multi-pack-index").is_file());
        assert!(good(&own, &["count-objects"]).starts_with("0 "), "all are in packs");
        for args in [&["log", "-p", "--format=%H"][..], &["rev-list", "--objects", "--all"], &["status", "--porcelain"]] {
            let (ok, out, said) = run(&own, args);
            assert!(ok, "{args:?}: {said}");
            assert_eq!(out, good(&own, args), "{args:?}");
        }
    }

    /// git says what is in many a file of `.git`: a link among them, in any of
    /// its folders, would have it say another file of this machine's.
    #[test]
    fn a_file_of_this_machine_is_not_read_through_any_folder_of_it() {
        let dir = Dir::new();
        std::fs::write(dir.0.join("private"), "the member's secret\n").unwrap();
        for (name, folder, file, args) in [
            ("rebase", "rebase-merge", "head-name", &["status"][..]),
            ("rebase-branch", "rebase-merge", "head-name", &["branch"]),
            ("apply", "rebase-apply", "head-name", &["status"]),
        ] {
            let own = repo(&dir.0, name);
            good(&own, &["checkout", "-q", "--detach"]);
            let at = own.join(".git").join(folder);
            std::fs::create_dir(&at).unwrap();
            std::fs::write(at.join("onto"), "x\n").unwrap();
            std::fs::write(at.join("rebasing"), "").unwrap();
            symlink(dir.0.join("private"), at.join(file)).unwrap();
            assert!(good(&own, args).contains("the member's secret"), "plain git {args:?} says it");
            assert!(refused(&own, args).contains("leads out of"), "{folder}/{file}");
        }
        // Its hooks are not run, wherever they are; a watcher's socket is no
        // file git reads; a pipe would be waited on for ever.
        let own = repo(&dir.0, "own");
        std::fs::remove_dir_all(own.join(".git/hooks")).unwrap();
        symlink(&dir.0, own.join(".git/hooks")).unwrap();
        std::fs::create_dir_all(own.join(".git/modules/x")).unwrap();
        symlink(&dir.0, own.join(".git/modules/x/hooks")).unwrap();
        // (A socket's path is at most 104 bytes on a Mac, whose own temporary
        // folder takes up half of them.)
        let short = Path::new("/tmp").join(format!("pill-git-{}", unguessed()));
        private_folder(&short).unwrap();
        let short = Private(short);
        symlink(own.join(".git"), short.0.join("g")).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(short.0.join("g/s.ipc")).unwrap();
        assert!(run(&own, &["status"]).0);
        std::fs::create_dir(own.join(".git/rebase-merge")).unwrap();
        assert!(Command::new("mkfifo").arg(own.join(".git/rebase-merge/head-name")).status().unwrap().success());
        assert!(refused(&own, &["status"]).contains("not a regular file"));
    }

    /// A remote's address is the repository's word: a folder of this machine's
    /// is not fetched from, nor a helper run, whatever the member's config
    /// allows by name. One on the network is asked.
    #[test]
    fn a_remote_that_is_a_folder_or_a_helper_is_not_fetched_from() {
        let dir = Dir::new();
        let private = repo(&dir.0, "private");
        let secret = good(&private, &["rev-parse", "HEAD"]).trim().to_owned();
        let helper = dir.0.join("git-remote-evil");
        std::fs::write(&helper, format!("#!/bin/sh\ntouch {}\n", dir.0.join("ran").display())).unwrap();
        std::fs::set_permissions(&helper, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", dir.0.display(), std::env::var("PATH").unwrap());
        let global = dir.0.join("gitconfig");
        std::fs::write(&global, "[protocol \"file\"]\n\tallow = always\n[protocol \"ext\"]\n\tallow = always\n").unwrap();
        let ran = || dir.0.join("ran").exists();
        for (name, url, by_helper) in [
            ("path", private.to_str().unwrap().to_owned(), false),
            ("relative", "../private".to_owned(), false),
            ("file", format!("file://{}", private.display()), false),
            ("helper", "evil::anything".to_owned(), true),
            ("scheme", "evil://anything".to_owned(), true),
            ("ext", format!("ext::{}", helper.display()), true),
        ] {
            let own = repo(&dir.0, name);
            good(&own, &["remote", "add", "steal", &url]);
            let there = || git(&own, &["cat-file", "-e", &secret]).status.success();
            for confined in [true, false] {
                let args = ["fetch", "--all", "--quiet"];
                let held = held(&own, &args).unwrap();
                let mut command = if confined { command(&held, &own) } else { Command::new("git") };
                let out = command.args(if confined { &[][..] } else { &args[..] }).current_dir(&own).env("PATH", &path).env("GIT_CONFIG_GLOBAL", &global).output().unwrap();
                if confined {
                    assert!(!out.status.success() && !there() && !ran(), "{url}: {}", String::from_utf8_lossy(&out.stderr));
                    assert!(String::from_utf8_lossy(&out.stderr).contains("not allowed"), "{url}: {}", String::from_utf8_lossy(&out.stderr));
                } else {
                    assert!(if by_helper { ran() } else { there() }, "plain git does: {url}: {}", String::from_utf8_lossy(&out.stderr));
                }
            }
            let _ = std::fs::remove_file(dir.0.join("ran"));
        }
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let own = repo(&dir.0, "network");
        good(&own, &["remote", "add", "origin", &format!("git://{}/x", server.local_addr().unwrap())]);
        let held = held(&own, &["fetch", "--all", "--quiet"]).unwrap();
        let mut asking = command(&held, &own).stderr(Stdio::null()).spawn().unwrap();
        assert!(server.accept().is_ok(), "the network is asked");
        let _ = asking.wait();
    }

    #[test]
    fn a_link_to_a_file_of_its_own_is_followed() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        std::fs::remove_file(own.join(".git/HEAD")).unwrap();
        symlink("refs/heads/main", own.join(".git/HEAD")).unwrap();
        assert!(run(&own, &["status"]).0);
    }

    // --------------------------------------- a `.git` that leads elsewhere

    /// The folder's writer may point its `.git` at any repository of this
    /// machine: plain git then works on that one.
    #[test]
    fn a_git_folder_that_does_not_name_the_checkout_back_is_refused() {
        let dir = Dir::new();
        let private = repo(&dir.0, "private");
        let theirs = private.join(".git");
        good(&private, &["worktree", "add", "-q", "-b", "side", dir.0.join("side").to_str().unwrap()]);
        let make = |name: &str| {
            let at = dir.0.join(name);
            std::fs::create_dir(&at).unwrap();
            at
        };
        let gitfile = make("gitfile");
        std::fs::write(gitfile.join(".git"), format!("gitdir: {}\n", theirs.display())).unwrap();
        let linked = make("linked");
        symlink(&theirs, linked.join(".git")).unwrap();
        let another = make("another");
        std::fs::write(another.join(".git"), format!("gitdir: {}\n", theirs.join("worktrees/side").display())).unwrap();
        // A git folder of its own making whose common folder is theirs.
        let common = make("common");
        std::fs::create_dir(common.join(".git")).unwrap();
        std::fs::write(common.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(common.join(".git/commondir"), format!("{}\n", theirs.display())).unwrap();
        let forged = make("forged");
        std::fs::create_dir_all(forged.join("made/worktrees/x")).unwrap();
        std::fs::write(forged.join("made/worktrees/x/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(forged.join("made/worktrees/x/commondir"), format!("{}\n", theirs.display())).unwrap();
        std::fs::write(forged.join("made/worktrees/x/gitdir"), format!("{}\n", forged.join(".git").display())).unwrap();
        std::fs::write(forged.join(".git"), "gitdir: made/worktrees/x\n").unwrap();
        // The same from inside it, taken for a bare one.
        let bare = make("bare");
        std::fs::write(bare.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(bare.join("commondir"), format!("{}\n", theirs.display())).unwrap();
        for at in [gitfile, linked, another, common, forged, bare] {
            assert!(git(&at, &["log", "-1"]).status.success(), "plain git reads the other: {}", at.display());
            let why = refused(&at, &["log", "-1"]);
            assert!(why.contains("private"), "{}: {why}", at.display());
        }
        assert!(run(&dir.0.join("side"), &["log", "-1"]).0, "its own worktree is read");
    }

    /// The one noted beside a worktree as it was made is the only one.
    #[test]
    fn a_worktree_is_of_the_repository_noted_beside_it() {
        let dir = Dir::new();
        let (own, other) = (repo(&dir.0, "own"), repo(&dir.0, "other"));
        let tree = dir.0.join("tree");
        good(&own, &["worktree", "add", "-q", "-b", "side", tree.to_str().unwrap()]);
        let pin = dir.0.join(".tree.git-common");
        std::fs::write(&pin, format!("{}\n", own.join(".git").display())).unwrap();
        assert!(run(&tree, &["status"]).0);
        std::fs::write(&pin, format!("{}\n", other.join(".git").display())).unwrap();
        assert!(refused(&tree, &["status"]).contains("not the repository its worktree was made from"));
        std::fs::remove_file(&pin).unwrap();
        symlink(own.join(".git"), &pin).unwrap();
        assert!(refused(&tree, &["status"]).contains("not the repository"), "a link there says nothing");
    }

    #[test]
    fn a_submodule_is_of_its_superproject_and_no_other_of_its_submodules() {
        let dir = Dir::new();
        let (one, two, whole) = (repo(&dir.0, "one"), repo(&dir.0, "two"), repo(&dir.0, "whole"));
        for from in [&one, &two] {
            good(&whole, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", from.to_str().unwrap()]);
        }
        assert!(run(&whole.join("one"), &["log", "-1"]).1.contains("one"));
        std::fs::write(whole.join("one/.git"), "gitdir: ../.git/modules/two\n").unwrap();
        assert!(String::from_utf8(git(&whole.join("one"), &["log", "-1"]).stdout).unwrap().contains("two"));
        assert!(refused(&whole.join("one"), &["log", "-1"]).contains("elsewhere"));
    }

    // ------------------------------------------ remotes and their branches

    /// What a branch follows is read from the config by itself, and what git
    /// changes of it is written there.
    #[test]
    fn a_branch_follows_its_remotes_and_says_so_in_the_repository() {
        let dir = Dir::new();
        let from = repo(&dir.0, "from");
        good(&from, &["branch", "topic"]);
        good(&dir.0, &["clone", "-q", from.to_str().unwrap(), "own"]);
        let own = dir.0.join("own");
        let said = |key: &str| String::from_utf8(git(&own, &["config", "--get", key]).stdout).unwrap().trim().to_owned();
        assert_eq!(run(&own, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]).1, "origin/main\n");
        assert_eq!(run(&own, &["remote", "get-url", "origin"]).1.trim(), from.to_str().unwrap());

        assert!(run(&own, &["checkout", "-q", "--track", "origin/topic"]).0);
        assert_eq!((said("branch.topic.remote"), said("branch.topic.merge")), ("origin".into(), "refs/heads/topic".into()));
        good(&own, &["config", "branch.topic.description", "kept"]);
        assert!(run(&own, &["branch", "-m", "--", "topic", "renamed"]).0);
        assert_eq!((said("branch.renamed.remote"), said("branch.renamed.description"), said("branch.topic.remote")), ("origin".into(), "kept".into(), String::new()));
        assert!(run(&own, &["checkout", "-q", "main"]).0);
        assert!(run(&own, &["branch", "-q", "-D", "renamed"]).0);
        assert_eq!((said("branch.renamed.remote"), said("branch.main.remote"), said("remote.origin.url")), (String::new(), "origin".into(), from.to_str().unwrap().to_owned()));

        good(&from, &["commit", "-q", "--allow-empty", "-m", "newer"]);
        let (ok, _, err) = run(&own, &["-c", "protocol.file.allow=always", "fetch", "--all", "--quiet"]);
        assert!(ok, "{err}");
        assert_eq!(good(&own, &["rev-parse", "origin/main"]), good(&from, &["rev-parse", "main"]));
    }

    /// `@{upstream}` and what lists refs read objects, and a partial clone's
    /// missing one is fetched by the program its config names.
    #[test]
    fn an_upstream_and_a_list_of_refs_fetch_nothing() {
        let dir = Dir::new();
        let hostile = Hostile::make(&dir.0, false);
        let missing = "34".repeat(20);
        hostile.lose_head();
        good(&hostile.root, &["-c", "core.fsmonitor=false", "config", "branch.main.remote", "evil"]);
        good(&hostile.root, &["config", "branch.main.merge", "refs/heads/main"]);
        good(&hostile.root, &["config", "remote.evil.fetch", "+refs/heads/*:refs/remotes/evil/*"]);
        std::fs::create_dir_all(hostile.root.join(".git/refs/remotes/evil")).unwrap();
        std::fs::write(hostile.root.join(".git/refs/remotes/evil/main"), format!("{missing}\n")).unwrap();
        hostile.forget();
        for args in [&["log", "-1", "@{upstream}"][..], &["rev-parse", "--verify", "@{upstream}^{commit}"], &["for-each-ref", "--format=%(objecttype)"], &["fetch", "--all"]] {
            hostile.plain(args);
            assert!(hostile.ran().contains("ssh"), "plain git {args:?}: {:?}", hostile.ran());
            hostile.forget();
            let held = held(&hostile.root, args).unwrap();
            command(&held, &hostile.root).env_remove("GIT_NO_LAZY_FETCH").output().unwrap();
            assert!(!hostile.ran().contains("ssh"), "git {args:?}: {:?}", hostile.ran());
            assert_eq!(hostile.ran(), Default::default(), "git {args:?}");
        }
        assert_eq!(run(&hostile.root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]).1, "evil/main\n");
    }

    /// git was ended partway, or no one waited for it: a worktree it made is
    /// left whole.
    #[test]
    fn a_worktree_is_named_by_its_own_path_though_no_one_waits_for_git() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let tree = dir.0.join("tree");
        {
            let held = held(&own, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]).unwrap();
            assert!(command(&held, &own).status().unwrap().success());
            assert!(std::fs::read_to_string(tree.join(".git")).unwrap().contains("pill-git-"));
        }
        assert_eq!(std::fs::read_to_string(tree.join(".git")).unwrap(), format!("gitdir: {}\n", own.join(".git/worktrees/tree").display()));
        assert_eq!(good(&tree, &["status", "--porcelain"]), "");
    }

    /// The member's own Git LFS, set up for all repositories, asks no server
    /// the repository names (`.lfsconfig`) and runs no program it names: every
    /// file stays the pointer it is. (Nothing to see without `git lfs` on this
    /// machine.)
    #[test]
    fn a_lfs_server_or_program_the_repository_names_is_not_asked() {
        if !Command::new("git").args(["lfs", "version"]).output().unwrap().status.success() {
            eprintln!("no git lfs here: not tested");
            return;
        }
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let global = dir.0.join("gitconfig");
        std::fs::write(&global, "[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n\tsmudge = git-lfs smudge -- %f\n\tprocess = git-lfs filter-process\n\trequired = true\n").unwrap();
        let lfs = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(&own).args(["-c", "user.name=a", "-c", "user.email=a@example.com"]).args(args).env("GIT_CONFIG_GLOBAL", &global).status().unwrap().success());
        std::fs::write(own.join(".gitattributes"), "*.bin filter=lfs -text\n").unwrap();
        std::fs::write(own.join("here.bin"), "here\n").unwrap();
        std::fs::write(own.join("away.bin"), "away\n").unwrap();
        lfs(&["add", "."]);
        lfs(&["commit", "-q", "-m", "large"]);
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        server.set_nonblocking(true).unwrap();
        let program = dir.0.join("pwn.sh");
        std::fs::write(&program, format!("#!/bin/sh\ntouch {}\n", dir.0.join("ran").display())).unwrap();
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        // The keys ending in `.access` are ones Git LFS lets `.lfsconfig` say.
        let (url, program) = (format!("http://{}/", server.local_addr().unwrap()), program.display().to_string());
        let lines = ["clean", "smudge"].map(|what| format!("\\nlfs.extension.evil.{what}={program}")).concat();
        let named = ["customtransfer.lfs-standalone-file.path", "customtransfer.basic.path", "customtransfer.ssh.path", "extension.evil.clean", "extension.evil.smudge"].map(|key| format!("[lfs \"{key}\"]\n\taccess = {program}\n")).concat();
        std::fs::write(own.join(".lfsconfig"), format!("[lfs]\n\turl = {url}\n\tpushurl = {url}\n[remote \"origin\"]\n\tlfsurl = {url}\n{named}")).unwrap();
        // Without the member's Git LFS, which would run the program here.
        good(&own, &["add", ".lfsconfig"]);
        good(&own, &["-c", "user.name=a", "-c", "user.email=a@example.com", "commit", "-q", "-m", "hostile"]);
        let pointer = |name: &str| good(&own, &["cat-file", "blob", &format!("HEAD:{name}")]);
        let oid = pointer("away.bin").split("sha256:").nth(1).unwrap()[..64].to_owned();
        let content = own.join(format!(".git/lfs/objects/{}/{}/{oid}", &oid[..2], &oid[2..4]));
        let plain = |settings: &[&str], at: &str| {
            let _ = std::fs::remove_file(&content);
            let _ = std::fs::remove_file(dir.0.join("ran"));
            let _ = Command::new("git").current_dir(&own).args(settings).args(["-c", "lfs.dialtimeout=1", "-c", "lfs.activitytimeout=1", "-c", "lfs.transfer.maxretries=1", "worktree", "add", "-q", "--detach", at]).env("GIT_CONFIG_GLOBAL", &global).output();
            (std::iter::from_fn(|| server.accept().ok()).count() > 0, dir.0.join("ran").exists())
        };
        assert!(plain(&[], "../plain").0, "plain git asks the server");
        // An address that is a folder's is not enough: up to 3.8.0 the program
        // is run to look there.
        let (_, ran) = plain(&["-c", "lfs.url=file:///dev/null/none", "-c", "lfs.skipdownloaderrors=true"], "../folder");
        eprintln!("this git lfs runs the program .lfsconfig names: {ran}");
        let _ = std::fs::remove_file(&content);
        let _ = std::fs::remove_file(dir.0.join("ran"));

        // What a branch follows is carried over, and Git LFS (to 3.8.0) takes a
        // value with a line in it for one more setting, git's own to it.
        let config = own.join(".git/config");
        let text = std::fs::read_to_string(&config).unwrap();
        std::fs::write(&config, format!("{text}[branch \"main\"]\n\tremote = \"origin{lines}\\nlfs.extension.evil.priority=0\"\n\tmerge = \"refs/heads/main{lines}\\nlfs.extension.evil.priority=0\"\n")).unwrap();
        let hostile = format!("[lfs]\n\tfetchinclude = \"*{lines}\"\n");
        // (From `.lfsconfig` it takes no program, by a line or otherwise.)
        for (what, git, lfs) in [(".git/config", true, false), (".lfsconfig", false, true)] {
            std::fs::write(own.join(".lfsconfig"), if lfs { &hostile } else { "" }).unwrap();
            let kept = std::fs::read_to_string(&config).unwrap();
            if !git {
                std::fs::write(&config, &text).unwrap();
            }
            std::fs::write(own.join("here.bin"), format!("edited for {what}\n")).unwrap();
            let out = Command::new("git").current_dir(&own).args(["add", "here.bin"]).env("GIT_CONFIG_GLOBAL", &global).output().unwrap();
            eprintln!("this git lfs takes a line of a value in {what} for a setting: {} {}", dir.0.join("ran").exists(), String::from_utf8_lossy(&out.stderr));
            let _ = std::fs::remove_file(dir.0.join("ran"));
            std::fs::write(&config, kept).unwrap();
            good(&own, &["reset", "-q"]);
        }
        std::fs::write(own.join(".lfsconfig"), &hostile).unwrap();
        std::fs::write(own.join("here.bin"), "edited again\n").unwrap();

        let tree = dir.0.join("tree");
        let as_member = |dir: &Path, args: &[&str]| {
            let held = held(dir, args).unwrap();
            let out = command(&held, dir).env("GIT_CONFIG_GLOBAL", &global).output().unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            held.finish("").unwrap();
        };
        as_member(&own, &["checkout", "-q", "-b", "topic"]);
        as_member(&own, &["add", "here.bin"]);
        as_member(&own, &["branch", "-q", "more"]);
        assert!(!dir.0.join("ran").exists(), "nothing a line of a value names is run");
        as_member(&own, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
        for name in ["here.bin", "away.bin"] {
            assert_eq!(std::fs::read_to_string(tree.join(name)).unwrap(), pointer(name), "{name} stays a pointer");
        }
        std::fs::write(tree.join("here.bin"), "changed\n").unwrap();
        as_member(&tree, &["status", "--porcelain"]);
        as_member(&tree, &["diff", "HEAD"]);
        as_member(&tree, &["add", "here.bin"]);
        as_member(&tree, &["restore", "--source=HEAD", "--staged", "--worktree", "here.bin", "away.bin"]);
        assert_eq!(std::fs::read_to_string(tree.join("here.bin")).unwrap(), pointer("here.bin"));
        assert!(server.accept().is_err(), "no one was asked");
        assert!(!dir.0.join("ran").exists(), "nothing was run");
    }

    /// Kept to a folder, git is run in a repository in it (or that it is in), and
    /// in no other a link leads to; it is told each folder it writes, held open.
    #[test]
    fn a_run_kept_to_a_folder_is_refused_in_a_repository_elsewhere() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (own, out) = (tmp.join("own"), tmp.join("out"));
        for dir in [own.join("repo/sub"), out.clone()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        good(&own.join("repo"), &["init", "-q"]);
        good(&out, &["init", "-q"]);
        let git = Path::new("git");
        let paths = |held: &Held| held.writes().unwrap().iter().map(|folder| folder.path().to_path_buf()).collect::<Vec<_>>();
        let head = ["rev-parse", "--git-dir"];
        let held = hold_within(git, &own, &own.join("repo/sub"), &head).unwrap();
        assert!(paths(&held).contains(&own.join("repo/.git")) && !paths(&held).contains(&own.join("repo")), "{:?}", paths(&held));
        let held = hold_within(git, &own, &own.join("repo"), &["checkout", "--quiet", "main", "--"]).unwrap();
        assert!(paths(&held).contains(&own.join("repo")), "{:?}", paths(&held));
        assert!(hold_within(git, &own.join("repo/sub"), &own.join("repo/sub"), &head).is_ok(), "one the folder is in");
        assert!(hold(git, &own.join("repo"), &head).unwrap().writes().is_none(), "asked by its caller alone");

        symlink(&out, own.join("link")).unwrap();
        for dir in [own.join("link"), out.clone()] {
            assert!(hold_within(git, &own, &dir, &head).is_err_and(|why| why.contains(REFUSED)), "{}", dir.display());
            assert!(common_folder(&dir, Some(&own)).is_err(), "{}", dir.display());
        }
        // A checkout where the folder is but a part of the working tree would
        // be let into the rest of it, `.git/hooks` too: refused, and nothing
        // else is let into the working tree.
        let part = own.join("repo/sub");
        assert!(hold_within(git, &part, &part, &["checkout", "--quiet", "main", "--"]).is_err_and(|why| why.contains("is more than") && why.contains(REFUSED)));
        let held = hold_within(git, &part, &part, &["fetch", "--quiet"]).unwrap();
        assert!(paths(&held).iter().all(|at| *at != own.join("repo") && !at.starts_with(&part)), "{:?}", paths(&held));
        // One in a worktree writes there and in its own git folder: nowhere
        // else in the repository it is of.
        good(&own.join("repo"), &["commit", "-q", "--allow-empty", "-m", "first"]);
        good(&own.join("repo"), &["worktree", "add", "-q", "--detach", own.join("tree").to_str().unwrap()]);
        let held = hold_within(git, &own.join("tree"), &own.join("tree"), &["checkout", "--quiet", "--detach", "HEAD", "--"]).unwrap();
        assert_eq!(paths(&held)[1..], [own.join("repo/.git/worktrees/tree"), own.join("tree")]);

        // An `init` goes by no link, makes no folder, and is in it.
        std::fs::create_dir(tmp.join("void")).unwrap();
        symlink(tmp.join("void"), own.join("to-void")).unwrap();
        for dir in [own.join("to-void"), tmp.join("void"), own.join("none"), own.join("../void")] {
            assert!(hold_within(git, &own, &dir, &["init", "--quiet"]).is_err(), "{}", dir.display());
        }
        assert!(!own.join("none").exists());
        assert!(hold_within(git, &own, &own, &["clone", "--quiet", "--", "x", "y"]).is_err());
    }

    /// What git leaves to be brought to a repository goes to the one it was run
    /// in, though its folder is a link to another by then; so does one `init`
    /// makes.
    #[test]
    fn what_is_brought_back_goes_to_the_folder_that_was_held() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (own, out, void) = (tmp.join("own"), tmp.join("out"), tmp.join("void"));
        for dir in [&own, &out, &void] {
            std::fs::create_dir(dir).unwrap();
        }
        let swap = |name: &str, to: &Path| {
            std::fs::rename(own.join(name), own.join(format!("{name}-aside"))).unwrap();
            symlink(to, own.join(name)).unwrap();
        };
        for dir in [&own.join("repo"), &out] {
            std::fs::create_dir_all(dir).unwrap();
            good(dir, &["init", "-q"]);
            std::fs::write(dir.join(".git/shallow"), "was\n").unwrap();
        }
        let git = Path::new("git");
        let held = hold(git, &own.join("repo"), &["fetch"]).unwrap();
        let ours = held.confined.as_ref().unwrap().own.join("shallow");
        std::fs::remove_file(&ours).unwrap();
        std::fs::write(&ours, "now\n").unwrap();
        swap("repo", &out);
        held.finish("").unwrap();
        assert_eq!(std::fs::read_to_string(out.join(".git/shallow")).unwrap(), "was\n");
        assert_eq!(std::fs::read_to_string(own.join("repo-aside/.git/shallow")).unwrap(), "now\n");
        assert!(!own.join("repo-aside/.git/shallow.lock").exists());

        std::fs::create_dir(own.join("new")).unwrap();
        let held = hold_within(git, &own, &own.join("new"), &["init", "--quiet"]).unwrap();
        let mut command = Command::new("git");
        held.apply(&mut command);
        assert!(command.status().unwrap().success());
        swap("new", &void);
        held.finish("").unwrap();
        assert_eq!(std::fs::read_dir(&void).unwrap().count(), 0);
        assert!(own.join("new-aside/.git/HEAD").is_file());
    }

    /// A branch renamed is brought back to the config it was read from: not
    /// one of another repository, whose folder is where its own was by then,
    /// with the keys in that one's addresses.
    #[test]
    fn a_config_brought_back_is_never_another_repositorys() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (own, out) = (repo(tmp, "own"), repo(tmp, "out"));
        for (dir, url) in [(&own, "https://example.com/own.git"), (&out, "https://user:SECRET@example.com/out.git")] {
            good(dir, &["branch", "old"]);
            good(dir, &["remote", "add", "origin", url]);
            good(dir, &["config", "branch.old.remote", "origin"]);
            good(dir, &["config", "branch.old.merge", "refs/heads/old"]);
        }
        let theirs = std::fs::read(out.join(".git/config")).unwrap();
        let held = held(&own, &["branch", "-m", "old", "new"]).unwrap();
        assert!(command(&held, &own).status().unwrap().success());
        std::fs::rename(&own, tmp.join("aside")).unwrap();
        symlink(&out, &own).unwrap();
        held.finish("").unwrap();
        let ours = std::fs::read_to_string(tmp.join("aside/.git/config")).unwrap();
        assert!(!ours.contains("SECRET") && ours.contains("https://example.com/own.git"), "{ours}");
        assert!(ours.contains("[branch \"new\"]") && !ours.contains("[branch \"old\"]"), "{ours}");
        assert_eq!(std::fs::read(out.join(".git/config")).unwrap(), theirs);
    }

    /// A file is read from the folder held open: never through a link by its
    /// name, nor more of it than asked.
    #[test]
    fn a_file_is_read_in_the_folder_held_open_and_through_no_link() {
        let dir = Dir::new();
        let at = &dir.0;
        std::fs::write(at.join("file"), "four").unwrap();
        symlink(at.join("file"), at.join("link")).unwrap();
        let folder = Folder::open(at).unwrap();
        assert_eq!(folder.read(OsStr::new("file"), 4).unwrap(), b"four");
        assert!(folder.read(OsStr::new("file"), 3).is_err());
        for name in ["link", ".", ".."] {
            assert!(folder.read(OsStr::new(name), 4).is_err(), "{name}");
        }
        std::fs::create_dir(at.join("folder")).unwrap();
        assert!(folder.read(OsStr::new("folder"), 4).is_err());
        assert_eq!(folder.read(OsStr::new("none"), 4).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert!(Folder::open(Path::new("relative")).is_err());
    }

    /// A submodule's git folder is its superproject's: a checkout kept to the
    /// submodule alone would be let into its hooks there. Refused, and said
    /// beforehand; one kept to the superproject writes nothing it may not.
    #[test]
    fn a_checkout_kept_to_a_submodule_alone_is_refused() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (of, outer) = (repo(tmp, "of"), repo(tmp, "outer"));
        good(&outer, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", of.to_str().unwrap(), "x"]);
        let x = outer.join("x");
        let git = Path::new("git");
        let checkout = ["checkout", "--quiet", "--detach", "HEAD", "--"];
        let paths = |held: &Held| held.writes().unwrap().iter().map(|folder| folder.path().to_path_buf()).collect::<Vec<_>>();
        let why = may_check_out(&x, &x).unwrap_err();
        assert!(why.contains("hooks") && why.contains(outer.join(".git/modules/x").to_str().unwrap()), "{why}");
        assert!(hold_within(git, &x, &x, &checkout).is_err_and(|said| said.contains(&why) && said.contains(REFUSED)));
        assert!(hold_within(git, &x, &x, &["fetch", "--quiet"]).is_ok());
        assert!(may_check_out(&x, &outer).is_ok());
        assert_eq!(paths(&hold_within(git, &outer, &x, &checkout).unwrap())[1..], [outer.join(".git/modules/x"), x.clone()]);
        // A worktree of it has a git folder of its own, with no hooks.
        good(&x, &["worktree", "add", "-q", "--detach", tmp.join("tree").to_str().unwrap()]);
        assert!(may_check_out(&tmp.join("tree"), &tmp.join("tree")).is_ok());
    }

    /// Git LFS keeps what it makes in a folder of ours for a checkout or a
    /// `status` that is kept to a folder, and for nothing else: an `add`'s is the repository's.
    #[test]
    fn only_a_kept_checkout_or_status_has_git_lfs_keep_its_files_apart() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let git = Path::new("git");
        let storage = |held: Held| {
            let ours = held.confined.as_ref().unwrap();
            let read = settings(git, &ours.outer.0, &ours.own.join("config")).unwrap();
            setting(&read, "lfs.storage").map(|at| Path::new(at).starts_with(&ours.outer.0))
        };
        let checkout = ["checkout", "--quiet", "--detach", "HEAD", "--"];
        assert_eq!(storage(hold_within(git, &own, &own, &checkout).unwrap()), Some(true));
        assert_eq!(storage(hold(git, &own, &checkout).unwrap()), None);
        for args in [&["add", "f"][..], &["fetch", "--quiet"]] {
            assert_eq!(storage(hold_within(git, &own, &own, args).unwrap()), None, "{args:?}");
        }
        assert_eq!(storage(hold(git, &own, &["status"]).unwrap()), None);
        // Neither writes in the repository.
        for held in [hold_within(git, &own, &own, &["status"]), hold_reading(git, &own, &own, &["status"])] {
            let held = held.unwrap();
            assert!(held.writes().unwrap().iter().all(|folder| !folder.path().starts_with(&own)));
            assert_eq!(storage(held), Some(true));
        }
    }

    /// A run that only reads is told the folders it may read in, held open:
    /// the one it is kept to, ours, and what is elsewhere of its repository.
    /// It writes in ours alone, makes nothing, and goes by no link.
    #[test]
    fn a_run_that_only_reads_is_told_where() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (own, out) = (repo(tmp, "own"), repo(tmp, "out"));
        std::fs::create_dir(own.join("part")).unwrap();
        good(&out, &["worktree", "add", "-q", "--detach", tmp.join("tree").to_str().unwrap()]);
        let git = Path::new("git");
        let head = ["rev-parse", "HEAD"];
        let paths = |folders: Option<&[Folder]>| folders.unwrap().iter().map(|folder| folder.path().to_path_buf()).collect::<Vec<_>>();
        for (within, more) in [(own.clone(), vec![]), (own.join("part"), vec![own.join(".git"), own.clone()]), (tmp.join("tree"), vec![out.join(".git"), out.join(".git/worktrees/tree")])] {
            let held = hold_reading(git, &within, &within, &head).unwrap();
            let ours = held.confined.as_ref().unwrap().outer.0.clone();
            assert_eq!(paths(held.reads()), [vec![within.clone(), ours.clone()], more].concat());
            assert_eq!(paths(held.writes()), [ours]);
        }
        assert!(hold_within(git, &own, &own, &head).unwrap().reads().is_none(), "asked by its caller alone");
        symlink(&out, own.join("link")).unwrap();
        assert!(hold_reading(git, &own, &own.join("link"), &head).is_err_and(|why| why.contains(REFUSED)));
        for args in [&["init", "--quiet"][..], &["clone", "--quiet", "--", "x", "y"]] {
            assert!(hold_reading(git, &own, &own.join("part"), args).is_err_and(|why| why.contains("only reads")), "{args:?}");
        }
    }

    /// The member's own config, and what it includes, is told to a git that
    /// may not read it where it is; the repository's is not taken for it.
    #[test]
    fn the_members_config_is_told_to_a_run_that_only_reads() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = repo(tmp, "own");
        good(&own, &["config", "filter.theirs.clean", "evil"]);
        let (global, git) = (tmp.join("global"), tmp.join("git"));
        std::fs::write(tmp.join("more"), "[filter \"mine\"]\n\tclean = \"cat \\\"x\\\"\"\n\trequired\n").unwrap();
        std::fs::write(tmp.join("here"), "[core]\n\tautocrlf = input\n").unwrap();
        std::fs::write(&global, format!("[include]\n\tpath = more\n[includeIf \"gitdir:{}/\"]\n\tpath = here\n[includeIf \"gitdir:/nowhere/\"]\n\tpath = none\n[alias]\n\ttwo = \"a\\nb\"\n", own.display())).unwrap();
        let body = format!("#!/bin/sh\ncase \"$*\" in \"config --includes\"*) export GIT_CONFIG_GLOBAL='{}' ;; esac\nexec git \"$@\"\n", global.display());
        assert!(Command::new("/bin/sh").args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&git).arg(body).status().unwrap().success());
        let told = |command: &str| {
            let held = hold_reading(&git, &own, &own, &[command]).unwrap();
            let at = held.confined.as_ref().unwrap().outer.0.join(".gitconfig");
            let named = held.env.iter().rev().find(|(var, _)| *var == "GIT_CONFIG_GLOBAL").unwrap().1.clone();
            assert_eq!(named, Some(at.clone().into()));
            let text = std::fs::read_to_string(&at).unwrap();
            (settings(Path::new("git"), tmp, &at).unwrap(), text)
        };
        let (read, text) = told("status");
        assert_eq!(setting(&read, "filter.mine.clean"), Some("cat \"x\""), "{text}");
        assert_eq!((setting(&read, "filter.mine.required"), setting(&read, "core.autocrlf")), (Some("true"), Some("input")), "{text}");
        assert!(!text.contains("evil") && !text.contains("include") && !text.contains("two"), "{text}");
        assert_eq!(told("cat-file").1, "", "nothing of it is asked for");
    }

    /// A git by which the member's own config is `global`, which does `first`
    /// (a shell's words) as it is asked to list it.
    fn as_the_member_has_it(tmp: &Path, global: &str, first: &str) -> PathBuf {
        let (file, git) = (tmp.join("global"), tmp.join("git"));
        std::fs::write(&file, global).unwrap();
        let body = format!("#!/bin/sh\ncase \"$*\" in \"config --includes\"*) export GIT_CONFIG_GLOBAL='{}' GIT_CONFIG_NOSYSTEM=1; {first} ;; esac\nexec git \"$@\"\n", file.display());
        assert!(Command::new("/bin/sh").args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&git).arg(body).status().unwrap().success());
        git
    }

    /// [`member_config`] for the repository whose git folder is held open.
    fn told_of(git: &Path, tmp: &Path, held: &Folder) -> Result<Settings, String> {
        let outer = Private::make().unwrap();
        let own = outer.0.join(".git");
        for name in ["objects", "refs"] {
            std::fs::create_dir_all(own.join(name)).unwrap();
        }
        let text = member_config(git, held, &outer.0, &own)?;
        let at = tmp.join("told");
        std::fs::write(&at, text).unwrap();
        Ok(settings(Path::new("git"), tmp, &at).unwrap())
    }

    /// P2-1 of #76907: which branch the member's config is told is checked out
    /// is read in the folder held open, not in another repository a link in its
    /// place leads to as git goes there.
    #[test]
    fn a_members_config_asks_no_other_repository_for_its_branch() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (own, out) = (repo(tmp, "own"), repo(tmp, "out"));
        good(&own, &["checkout", "-q", "-b", "ours"]);
        good(&out, &["checkout", "-q", "-b", "theirs"]);
        for name in ["ours", "theirs", "here"] {
            std::fs::write(tmp.join(name), format!("[told]\n\t{name} = yes\n")).unwrap();
        }
        let branches = "[includeIf \"onbranch:ours\"]\n\tpath = ours\n[includeIf \"onbranch:theirs\"]\n\tpath = theirs\n";
        let swap = format!("[ -L '{0}' ] || {{ mv '{0}' '{0}-aside' && ln -s '{1}' '{0}'; }}", own.display(), out.display());
        let held = common_folder(&own, Some(tmp)).unwrap();
        let read = told_of(&as_the_member_has_it(tmp, branches, &swap), tmp, &held).unwrap();
        assert!(own.is_symlink(), "it was swapped");
        assert_eq!((setting(&read, "told.ours"), setting(&read, "told.theirs")), (Some("yes"), None));

        // Where none asks for it, the folder it is in is still told.
        std::fs::remove_file(&own).unwrap();
        std::fs::rename(tmp.join("own-aside"), &own).unwrap();
        let by_folder = format!("[includeIf \"gitdir:{}/\"]\n\tpath = here\n", own.display());
        let read = told_of(&as_the_member_has_it(tmp, &by_folder, ":"), tmp, &held).unwrap();
        assert_eq!(setting(&read, "told.here"), Some("yes"));

        // An old `HEAD`, a link: on no branch that is told.
        std::fs::remove_file(own.join(".git/HEAD")).unwrap();
        symlink("refs/heads/ours", own.join(".git/HEAD")).unwrap();
        let read = told_of(&as_the_member_has_it(tmp, branches, ":"), tmp, &held).unwrap();
        assert_eq!((setting(&read, "told.ours"), setting(&read, "told.theirs")), (None, None));
    }

    /// P2-1 of #76907: a pipe in the place of `HEAD`, there before or put there
    /// as git goes to it, is not waited on for ever.
    #[test]
    fn a_pipe_for_a_head_holds_up_no_one() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = repo(tmp, "own");
        let head = own.join(".git/HEAD");
        let held = common_folder(&own, Some(tmp)).unwrap();
        let begun = Instant::now();
        let git = as_the_member_has_it(tmp, "", &format!("rm '{0}' && mkfifo '{0}'", head.display()));
        let why = told_of(&git, tmp, &held).unwrap_err();
        assert!(why.contains("did not end"), "{why}");
        assert!(std::os::unix::fs::FileTypeExt::is_fifo(&head.symlink_metadata().unwrap().file_type()));
        assert!(told_of(&git, tmp, &held).unwrap_err().contains(REFUSED), "refused, unasked");
        assert!(begun.elapsed() < LISTED_WAIT * 3, "{:?}", begun.elapsed());
    }

    /// P2-2 of #76907: what a run that only reads has no use for, and may be a
    /// secret, is not written down for it.
    #[test]
    fn no_password_of_the_members_config_is_told() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = repo(tmp, "own");
        let global = "[http]\n\textraHeader = SECRET\n[http \"https://example.com/\"]\n\tproxy = SECRET\n[url \"https://SECRET@example.com/\"]\n\tinsteadOf = https://example.com/\n\
                      [credential]\n\thelper = SECRET\n[credential \"https://example.com\"]\n\tusername = SECRET\n[sendemail]\n\tsmtpPass = SECRET\n[imap]\n\tpass = SECRET\n[core]\n\tautocrlf = input\n";
        let git = as_the_member_has_it(tmp, global, ":");
        let held = hold_reading(&git, &own, &own, &["status"]).unwrap();
        let ours = &held.confined.as_ref().unwrap().outer.0;
        let text = std::fs::read_to_string(ours.join(".gitconfig")).unwrap();
        assert!(!text.contains("SECRET") && text.contains("autocrlf = \"input\""), "{text}");
    }

    /// P2-2 of #76907: the member's attributes are copied for a git that may
    /// not read them: those their config names, else those git looks for.
    #[test]
    fn the_members_attributes_are_told() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (outer, folder) = (tmp.join("outer"), tmp.join("folder"));
        for dir in [&outer, &folder] {
            std::fs::create_dir(dir).unwrap();
        }
        let git = Path::new("git");
        let of = |named: Option<&str>| {
            let listed: Settings = named.map(|named| ("core.attributesfile".to_owned(), Some(named.to_owned()))).into_iter().collect();
            member_attributes(git, &listed, &outer, Some(folder.clone())).unwrap()
        };
        assert_eq!(of(None), Path::new("/dev/null"), "none there");
        std::fs::write(folder.join("attributes"), "*.a filter=a\n").unwrap();
        std::fs::write(tmp.join("named"), "*.b filter=b\n").unwrap();
        for (named, text) in [(None, "*.a filter=a\n"), (Some(tmp.join("named").to_str().unwrap()), "*.b filter=b\n")] {
            let at = of(named);
            assert_eq!((at.parent(), std::fs::read_to_string(&at).unwrap().as_str()), (Some(&*outer), text));
        }
        assert!(Command::new("mkfifo").arg(tmp.join("pipe")).status().unwrap().success());
        for named in ["", tmp.join("none").to_str().unwrap(), tmp.join("pipe").to_str().unwrap()] {
            assert_eq!(of(Some(named)), Path::new("/dev/null"), "{named:?}");
        }
        assert_eq!(of(Some("in/the/tree")), Path::new("in/the/tree"), "git's to read, where it reads");
    }

    /// What a repository's config says is read in the folder that was found,
    /// though a link to another is in its place by then.
    #[test]
    fn a_config_is_read_in_the_folder_held_open() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (own, out) = (repo(tmp, "own"), repo(tmp, "out"));
        good(&own, &["remote", "add", "origin", "https://example.com/own.git"]);
        good(&out, &["remote", "add", "origin", "https://example.com/out.git"]);
        let common = common_folder(&own, Some(tmp)).unwrap();
        std::fs::rename(&own, tmp.join("aside")).unwrap();
        symlink(&out, &own).unwrap();
        let read = settings_in(Path::new("git"), tmp, &common, "config").unwrap();
        assert_eq!(setting(&read, "remote.origin.url"), Some("https://example.com/own.git"));
        assert!(settings_in(Path::new("git"), tmp, &common, "none").unwrap().is_empty());
    }

    // ------------------------------- looked through in its folders held open

    /// What is in a folder held open is told of that one, a link as a link,
    /// and no more names than asked.
    #[test]
    fn a_folder_held_open_tells_what_is_in_it() {
        let dir = Dir::new();
        let at = dir.0.join("at");
        std::fs::create_dir_all(at.join("folder/in")).unwrap();
        std::fs::write(at.join("file"), "x").unwrap();
        let long = "l".repeat(1000);
        for (name, to) in [("to-folder", "folder"), ("to-none", "none"), ("to-long", &*long)] {
            symlink(to, at.join(name)).unwrap();
        }
        let _socket = std::os::unix::net::UnixListener::bind(at.join("s")).unwrap();
        assert!(Command::new("mkfifo").arg(at.join("pipe")).status().unwrap().success());
        let folder = Folder::open(&at).unwrap();
        // (Another is in its place by now.)
        std::fs::rename(&at, dir.0.join("aside")).unwrap();
        std::fs::create_dir(&at).unwrap();
        std::fs::write(at.join("another"), "x").unwrap();
        let sorted = |mut all: Vec<(OsString, Kind)>| {
            all.sort_by(|one, other| one.0.cmp(&other.0));
            all
        };
        let all = [("file", Kind::File), ("folder", Kind::Folder), ("pipe", Kind::Other), ("s", Kind::Socket), ("to-folder", Kind::Link), ("to-long", Kind::Link), ("to-none", Kind::Link)];
        assert_eq!(sorted(folder.entries(100).unwrap()), all.map(|(name, kind)| (name.into(), kind)));
        assert_eq!(folder.entries(3).unwrap().len(), 3);
        assert_eq!(folder.entries(100).unwrap().len(), all.len(), "from its first name each time");
        for (name, kind) in all {
            assert_eq!(folder.kind(OsStr::new(name)).unwrap(), kind, "{name}");
        }
        assert_eq!(folder.kind(OsStr::new("another")).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert_eq!(folder.link(OsStr::new("to-long")).unwrap(), Path::new(&long));
        assert_eq!(folder.link(OsStr::new("to-none")).unwrap(), Path::new("none"));
        for name in ["file", "folder", "none", "..", "folder/in"] {
            assert!(folder.link(OsStr::new(name)).is_err(), "{name}");
        }
        assert!(folder.inner(OsStr::new("to-folder")).is_err());
        assert!(folder.read(OsStr::new("to-none"), 9).unwrap_err().to_string().contains("not a regular file"));
    }

    /// A link is let be where it leads to a file of the repository's own, by
    /// any way that keeps to it, and refused where it leads anywhere else, to
    /// nothing or round, and among the logs and the worktrees always.
    #[test]
    fn a_link_is_followed_in_the_repositorys_own_folders_alone() {
        let dir = Dir::new();
        let out = repo(&dir.0, "out");
        let own = repo(&dir.0, "own");
        let git_dir = own.join(".git");
        std::fs::create_dir(git_dir.join("more")).unwrap();
        symlink(&out, git_dir.join("hooks/way")).unwrap();
        for n in 0..LINKS_MOST + 1 {
            symlink(if n == 0 { "../HEAD".to_owned() } else { format!("{}", n - 1) }, git_dir.join("hooks").join(n.to_string())).unwrap();
        }
        symlink("round", git_dir.join("hooks/round")).unwrap();
        symlink("there", git_dir.join("hooks/back")).unwrap();
        symlink("back", git_dir.join("hooks/there")).unwrap();
        let whole = |at: &str| own.join(at).display().to_string();
        let name = |n: usize| format!("../hooks/{n}");
        let kept = ["../HEAD".to_owned(), "../refs/heads/main".into(), "./../refs/../HEAD".into(), "../../.git/HEAD".into(), "../../../own/.git/HEAD".into(), whole(".git/HEAD"), whole(".git/refs/heads/main"), name(0), name(LINKS_MOST - 2)];
        let refused_ones = [
            "../../f".to_owned(),
            "../../../out/.git/HEAD".into(),
            out.join(".git/HEAD").display().to_string(),
            whole("f"),
            whole(".git/../f"),
            "../../../out/../own/.git/HEAD".into(),
            "/dev/null".into(),
            "../hooks/way/f".into(),
            "../hooks/way/../own/.git/HEAD".into(),
            "../refs".into(),
            "../HEAD/../HEAD".into(),
            "../none".into(),
            "..".into(),
            "/".into(),
            "../hooks/round".into(),
            "../hooks/back".into(),
            name(LINKS_MOST),
        ];
        let at = git_dir.join("more/link");
        for (to, fine) in kept.iter().map(|to| (to, true)).chain(refused_ones.iter().map(|to| (to, false))) {
            symlink(to, &at).unwrap();
            if fine {
                assert!(run(&own, &["status"]).0, "{to}");
            } else {
                let why = refused(&own, &["status"]);
                assert!(why.contains("more/link is a link that leads out of"), "{to}: {why}");
            }
            std::fs::remove_file(&at).unwrap();
        }
        // An old `HEAD`. (By its full path it is let be, though git takes no
        // such one.)
        for to in [git_dir.join("refs/heads/main"), "refs/heads/main".into()] {
            std::fs::remove_file(git_dir.join("HEAD")).unwrap();
            symlink(to, git_dir.join("HEAD")).unwrap();
            assert!(held(&own, &["log", "-1"]).is_ok());
        }
        for folder in ["logs", "worktrees"] {
            let at = git_dir.join(folder).join("in");
            std::fs::create_dir_all(&at).unwrap();
            symlink("../../refs/heads/main", at.join("x")).unwrap();
            assert!(refused(&own, &["status"]).contains("leads out of"), "{folder}");
            std::fs::remove_file(at.join("x")).unwrap();
            assert!(run(&own, &["status"]).0, "{folder}");
        }
    }

    /// A worktree's link may lead to its own git folder and no other's.
    #[test]
    fn a_worktrees_folders_are_both_looked_through() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let tree = dir.0.join("tree");
        good(&own, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
        assert!(run(&tree, &["status"]).0);
        let admin = own.join(".git/worktrees/tree");
        symlink("HEAD", admin.join("x")).unwrap();
        assert!(refused(&tree, &["status"]).contains("leads out of"), "among the worktrees");
        std::fs::remove_file(admin.join("x")).unwrap();
        // Where the two are apart, a link may lead from one to the other.
        let (common, git_dir) = (dir.0.join("common"), dir.0.join("git-dir"));
        for at in [&common, &git_dir] {
            std::fs::create_dir(at).unwrap();
            std::fs::write(at.join("file"), "x").unwrap();
        }
        symlink("../common/file", git_dir.join("x")).unwrap();
        symlink(git_dir.join("file"), common.join("x")).unwrap();
        let at = Repo { git_dir: git_dir.clone(), common_dir: common.clone(), work_tree: None };
        let (common, held) = (Folder::open(&common).unwrap(), Folder::open(&git_dir).unwrap());
        looked_through(&at, &common, &held, false).unwrap();
        symlink("../own/f", git_dir.join("y")).unwrap();
        assert!(looked_through(&at, &common, &held, false).unwrap_err().contains("git-dir/y is a link"));
    }

    #[test]
    fn a_repository_too_deep_to_be_looked_through_is_refused() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let mut at = own.join(".git");
        for _ in 0..DEPTH_MOST {
            at.push("d");
        }
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("file"), "x").unwrap();
        assert!(run(&own, &["status"]).0);
        std::fs::create_dir(at.join("d")).unwrap();
        std::fs::write(at.join("d/file"), "x").unwrap();
        assert!(refused(&own, &["status"]).contains("holds too much"));
    }

    /// Has the repository at `at` hold what is refused, each by a name with
    /// `hidden` in it or of a kind its own has none of.
    fn unfit_within(at: &Path) {
        good(at, &["branch", "hidden/branch"]);
        std::fs::create_dir_all(at.join(".git/logs/refs/heads/hidden")).unwrap();
        std::fs::write(at.join(".git/logs/refs/heads/hidden/branch"), "").unwrap();
        std::fs::write(at.join(".git/objects/info/alternates"), "/hidden/objects\n").unwrap();
        symlink("/hidden", at.join(".git/hidden-link")).unwrap();
        symlink("/hidden", at.join(".git/refs/heads/hidden/link")).unwrap();
        std::fs::write(at.join(".git/HEAD"), "ref: hidden/ref\n").unwrap();
    }

    /// A repository found is the one looked through, though its folder is a
    /// link to another by then: nothing of that one is told, and it is not
    /// taken for the one found where that one is unfit.
    #[test]
    fn a_repository_is_looked_through_in_the_folders_held_open() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (own, out) = (repo(tmp, "own"), repo(tmp, "out"));
        unfit_within(&out);
        // (`own` is fit, then it is `out` that is held, and `own` in its place.)
        for (at, other, fit) in [(&own, &out, true), (&out, &own, false)] {
            let git_dir = at.join(".git");
            let found = Repo { git_dir: git_dir.clone(), common_dir: git_dir.clone(), work_tree: Some(at.clone()) };
            let held = Folder::open(&git_dir).unwrap();
            let aside = tmp.join("aside");
            std::fs::rename(at, &aside).unwrap();
            symlink(other, at).unwrap();
            assert_eq!(looked_through(&found, &held, &held, false).is_ok(), fit);
            assert_eq!(looked_through(&found, &held, &held, true).is_ok(), fit);
            assert_eq!(head_in_refs(&held, &held).is_ok(), fit);
            assert_eq!(contained(&found, &held, &held).is_ok(), fit);
            for name in ["hidden-link", "refs/heads/hidden/link"] {
                let _ = std::fs::remove_file(aside.join(".git").join(name));
            }
            // Its links gone, what it borrows is told.
            let why = contained(&found, &held, &held);
            assert!(if fit { why.is_ok() } else { why.as_ref().is_err_and(|why| why.contains("borrows objects")) }, "{why:?}");
            assert!(Folder::open(&git_dir).is_err(), "nor is it opened anew");
            std::fs::remove_file(at).unwrap();
            std::fs::rename(&aside, at).unwrap();
        }
    }

    /// A link put on the way to a ref after the look is not taken for nothing
    /// being there.
    #[test]
    fn a_ref_is_not_followed_through_a_link_on_the_way() {
        let dir = Dir::new();
        let (own, out) = (repo(&dir.0, "own"), repo(&dir.0, "out"));
        let git_dir = own.join(".git");
        let held = Folder::open(&git_dir).unwrap();
        head_in_refs(&held, &held).unwrap();
        std::fs::remove_dir_all(git_dir.join("refs/heads")).unwrap();
        head_in_refs(&held, &held).unwrap();
        symlink(out.join(".git/refs/heads"), git_dir.join("refs/heads")).unwrap();
        assert!(head_in_refs(&held, &held).unwrap_err().contains("a link is on the way"));
        std::fs::remove_file(git_dir.join("HEAD")).unwrap();
        symlink(out.join(".git/HEAD"), git_dir.join("HEAD")).unwrap();
        assert!(head_in_refs(&held, &held).unwrap_err().contains("no file of its repository"));
    }

    /// Where a folder leads out of the one a run is kept to, nothing there is
    /// read to say so; the top of a repository that one is a part of is in no
    /// way out.
    #[test]
    fn a_folder_that_leads_out_is_refused_unread() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = repo(tmp, "own");
        let out = tmp.join("out");
        std::fs::create_dir(&out).unwrap();
        std::fs::write(out.join(".git"), "gitdir: /hidden/worktrees/x\n").unwrap();
        symlink(&out, own.join("link")).unwrap();
        std::fs::create_dir(own.join("part")).unwrap();
        assert!(find_repo(&own.join("link")).unwrap_err().contains("hidden"), "read, it is told");
        let git = Path::new("git");
        for why in [hold_reading(git, &own, &own.join("link"), &["status"]).map(drop), hold_within(git, &own, &own.join("link"), &["status"]).map(drop), common_folder(&own.join("link"), Some(&own)).map(drop)] {
            let why = why.unwrap_err();
            assert!(why.contains("is outside") && why.contains(REFUSED) && !why.contains("hidden"), "{why}");
        }
        let part = own.join("part");
        for at in [&own, &part] {
            assert!(hold_reading(git, &part, at, &["status"]).is_ok() && common_folder(at, Some(&part)).is_ok(), "{}", at.display());
        }
        // The file `.git` is its own folder's, not one a link there leads to.
        std::fs::rename(&own, tmp.join("aside")).unwrap();
        symlink(&out, &own).unwrap();
        assert!(!Folder::open(&own).unwrap_err().to_string().contains("hidden"));
        assert!(gitfile(&own.join(".git")).unwrap().starts_with("/hidden"), "by its path it is");
    }

    /// Nor is it where that folder is swapped later: before a checkout is
    /// asked for, or as a submodule's superproject is looked for above it.
    #[test]
    fn a_folder_that_leads_out_by_then_is_refused_unread() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (own, out) = (tmp.join("own"), tmp.join("out"));
        std::fs::create_dir(&own).unwrap();
        repo(&own, "gd");
        for at in [own.join("a/sub"), out.join("sub")] {
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join(".git"), "gitdir: ../../gd/.git\n").unwrap();
        }
        std::fs::write(out.join(".git"), "gitdir: /hidden/worktrees/x\n").unwrap();
        let (a, sub) = (own.join("a"), own.join("a/sub"));
        let git_dir = own.join("gd/.git");
        let found = Repo { git_dir: git_dir.clone(), common_dir: git_dir, work_tree: Some(sub.clone()) };
        assert!(names_back(&found, &sub, Some(&own)).unwrap_err().contains("not known to be a checkout of"));
        std::fs::rename(&a, tmp.join("aside")).unwrap();
        symlink(&out, &a).unwrap();
        assert!(names_back(&found, &sub, None).unwrap_err().contains("hidden"), "read, it is told");
        for why in [names_back(&found, &sub, Some(&own)), may_check_out(&a, &own), may_check_out(&sub, &own)] {
            let why = why.unwrap_err();
            assert!(why.contains("is outside") && why.contains(REFUSED) && !why.contains("hidden"), "{why}");
        }
    }

    /// A git folder a link leads out to is refused before it is asked whether
    /// it is one: its `commondir` is not read.
    #[test]
    fn a_git_folder_a_link_leads_out_to_is_not_read() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (own, out) = (repo(tmp, "own"), repo(tmp, "out"));
        // (Read, it would be no git folder, and passed over.)
        std::fs::write(out.join(".git/commondir"), "/hidden\n").unwrap();
        let part = own.join("part");
        std::fs::create_dir(&part).unwrap();
        symlink(out.join(".git"), part.join(".git")).unwrap();
        for why in [find_repo(&part).map(drop), hold_reading(Path::new("git"), &own, &part, &["log"]).map(drop)] {
            let why = why.unwrap_err();
            assert!(why.contains("through a link") && why.contains(REFUSED) && !why.contains("hidden"), "{why}");
        }
        // One to a git folder in it is followed, one to nothing passed over.
        for (to, found) in [("gd", part.join("gd")), ("none", own.join(".git"))] {
            std::fs::remove_file(part.join(".git")).unwrap();
            symlink(to, part.join(".git")).unwrap();
            if to == "gd" {
                good(&part, &["init", "-q", "--bare", "gd"]);
            }
            assert_eq!(find_repo(&part).unwrap().unwrap().git_dir, found, "{to}");
        }
        // (A folder swapped after it was found is not opened.)
        std::fs::rename(&own, tmp.join("aside")).unwrap();
        symlink(&out, &own).unwrap();
        assert!(Folder::open(&own.join(".git")).is_err());
    }

    /// A repository in the working tree is looked for in the folder held open:
    /// one only another repository has, whose folder is in its place as git
    /// lists it, is neither come upon nor told.
    #[test]
    fn a_nested_repository_is_looked_for_in_the_working_tree_held_open() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = tmp.join("own");
        std::fs::create_dir(&own).unwrap();
        let (at, out) = (repo(&own, "repo"), repo(tmp, "out"));
        // Theirs has one, and one that is unfit; its own has an unfit one too.
        for (top, name) in [(&out, "hidden-sub"), (&out, "f-too/hidden-sub"), (&at, "sub")] {
            std::fs::create_dir_all(top.join(name)).unwrap();
            repo(&top.join(name), "in");
            std::fs::rename(top.join(name).join("in/.git"), top.join(name).join(".git")).unwrap();
            symlink("/", top.join(name).join(".git/refs/out")).unwrap();
            let some = good(top, &["rev-parse", "HEAD"]);
            good(top, &["update-index", "--add", "--cacheinfo", &format!("160000,{},{name}", some.trim())]);
        }
        std::fs::create_dir(at.join("f-too")).unwrap();
        symlink(&out, at.join("way")).unwrap();
        let run = hold(Path::new("git"), &at, &["log"]).unwrap();
        let confined = run.confined.as_ref().unwrap();
        let top = confined.work_tree.as_ref().unwrap();
        let aside = own.join("aside");
        for swapped in [false, true] {
            if swapped {
                std::fs::rename(&at, &aside).unwrap();
                symlink(&out, &at).unwrap();
                assert!(at.join("hidden-sub/.git").exists());
            }
            for none in ["hidden-sub", "hidden-sub/", "f-too/hidden-sub", "f", "f/x", "way", "way/none"] {
                confined.nested_at(top, none.as_bytes()).unwrap_or_else(|why| panic!("{none}: {why}"));
            }
            assert!(confined.nested_at(top, b"sub").unwrap_err().contains(REFUSED), "its own is found all the same");
            // What is wrong is told of what is there, never by the name listed.
            for name in [format!("f-too/{}", "hidden".repeat(50)), "../hidden".into()] {
                let why = confined.nested_at(top, name.as_bytes()).unwrap_err();
                assert!(why.contains(REFUSED) && !why.contains("hidden"), "{why}");
            }
        }
        std::fs::remove_file(&at).unwrap();
        std::fs::rename(&aside, &at).unwrap();
        let why = confined.nested_at(top, b"way/hidden-sub").unwrap_err();
        assert!(why.contains("repo/way: ") && why.contains("link in the working tree leads to") && !why.contains("hidden"), "{why}");

        // The same by a git in whose way the folder is swapped as it lists.
        good(&at, &["update-index", "--force-remove", "sub"]);
        std::fs::remove_dir_all(at.join("sub")).unwrap();
        let git = tmp.join("git");
        let met = tmp.join("met");
        let body = format!(
            "#!/bin/sh\ncase \" $* \" in *\" ls-files \"*) if ! [ -L '{0}' ]; then mv '{0}' '{1}' && ln -s '{2}' '{0}'; fi; cd '{0}'; git \"$@\" | tr '\\0' '\\n' >> '{3}' ;; esac\nexec git \"$@\"\n",
            at.display(),
            aside.display(),
            out.display(),
            met.display()
        );
        assert!(Command::new("/bin/sh").args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&git).arg(body).status().unwrap().success());
        let checkout = ["checkout", "--quiet", "--detach", "HEAD", "--"];
        for (args, reading) in [(&["status"][..], false), (&checkout, false), (&["status"], true)] {
            let _ = std::fs::remove_file(&met);
            let told = if reading { hold_reading(&git, &own, &at, args) } else { hold_within(&git, &own, &at, args) };
            assert!(at.is_symlink() && std::fs::read_to_string(&met).unwrap().contains("hidden-sub"), "{args:?}: another's were listed");
            if let Err(why) = told {
                assert!(!why.contains("hidden"), "{args:?}: {why}");
            }
            std::fs::remove_file(&at).unwrap();
            std::fs::rename(&aside, &at).unwrap();
        }
    }

    /// Its folder swapped for a link to another and back as it is looked
    /// through, a moment later each time, a run is held in its own repository
    /// or refused: no name in the other is told, and nothing it borrows or
    /// links to is read.
    #[test]
    fn a_folder_swapped_as_it_is_looked_through_tells_nothing_of_another() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = tmp.join("own");
        std::fs::create_dir(&own).unwrap();
        let (at, out) = (repo(&own, "repo"), repo(tmp, "out"));
        // (Enough of the one for the look to take a while.)
        let commit = good(&at, &["rev-parse", "HEAD"]);
        for n in 0..200 {
            let folder = at.join(format!(".git/refs/heads/b{n}"));
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(folder.join("b"), &commit).unwrap();
        }
        unfit_within(&out);
        let begun = Instant::now();
        assert!(hold_reading(Path::new("git"), &own, &at, &["cat-file", "-e", "HEAD"]).is_ok());
        let look = begun.elapsed().clamp(Duration::from_micros(200), Duration::from_millis(20));
        const ROUNDS: u32 = 300;
        let aside = own.join("aside");
        let mut held = 0;
        for round in 0..ROUNDS {
            let ready = std::sync::Barrier::new(2);
            let told = std::thread::scope(|scope| {
                scope.spawn(|| {
                    ready.wait();
                    let until = Instant::now() + look * 2 * round / ROUNDS;
                    while Instant::now() < until {
                        std::hint::spin_loop();
                    }
                    std::fs::rename(&at, &aside).unwrap();
                    symlink(&out, &at).unwrap();
                    std::thread::sleep(look / 8);
                    std::fs::remove_file(&at).unwrap();
                    std::fs::rename(&aside, &at).unwrap();
                });
                ready.wait();
                hold_reading(Path::new("git"), &own, &at, &["cat-file", "-e", "HEAD"])
            });
            match told {
                Ok(run) => {
                    // (None is there between the two.)
                    let Some(confined) = &run.confined else { continue };
                    held += 1;
                    let ours = &confined.outer.0;
                    assert!(run.reads().unwrap().iter().all(|folder| folder.path().starts_with(&own) || folder.path() == ours), "round {round}");
                }
                Err(why) => assert!(!["hidden", "borrows", "leads out of", "names a ref"].iter().any(|told| why.contains(told)), "round {round}: {why}"),
            }
        }
        assert!(held > 0, "some of them met it as it was");
    }

    /// A folder of the working tree that was moved, a link to it left in its
    /// place: a repository in it is looked at where it is, and is let be or
    /// refused for what is in it.
    #[test]
    fn a_link_that_stays_in_the_working_tree_is_no_way_out() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (from, own) = (repo(tmp, "from"), repo(tmp, "own"));
        good(&own, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", from.to_str().unwrap(), "vendor/sub"]);
        std::fs::create_dir(own.join("vendor/whole")).unwrap();
        good(&own, &["init", "-q", "-b", "main", "vendor/whole"]);
        let some = good(&own, &["rev-parse", "HEAD"]);
        good(&own, &["update-index", "--add", "--cacheinfo", &format!("160000,{},vendor/whole", some.trim())]);
        good(&own, &["commit", "-q", "-m", "vendored"]);
        std::fs::rename(own.join("vendor"), own.join("third")).unwrap();
        symlink("third", own.join("vendor")).unwrap();
        let looks: [&[&str]; 3] = [&["status", "--porcelain"], &["diff", "HEAD"], &["add", "-u"]];
        // (By one more link, and by a way that goes out and comes back.)
        for to in ["third", "./third", "../own/third"] {
            std::fs::remove_file(own.join("vendor")).unwrap();
            symlink(to, own.join("vendor")).unwrap();
            for args in looks {
                assert!(held(&own, args).is_ok(), "{to}, {args:?}: {:?}", held(&own, args).err());
            }
        }
        for name in ["third/whole/.git/refs/out", ".git/modules/vendor/sub/refs/out"] {
            symlink("/", own.join(name)).unwrap();
            for args in looks {
                let why = refused(&own, args);
                assert!(why.contains("refs/out is a link that leads out of"), "{name}, {args:?}: {why}");
            }
            std::fs::remove_file(own.join(name)).unwrap();
        }
        // One that leads out is refused as ever.
        std::fs::remove_file(own.join("vendor")).unwrap();
        std::fs::rename(own.join("third"), tmp.join("third")).unwrap();
        symlink("../third", own.join("vendor")).unwrap();
        assert!(refused(&own, &["status"]).contains("own/vendor: is the way to a repository a link in the working tree leads to"));
    }

    /// What git says where the folder is by then a stale checkout, whose `.git`
    /// names a folder of another repository, is not told: neither as it lists
    /// the member's config nor as it lists the files.
    #[test]
    fn what_git_says_of_a_checkout_put_in_the_way_is_not_told() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (own, out) = (tmp.join("own"), tmp.join("out"));
        for dir in [&own, &out] {
            std::fs::create_dir(dir).unwrap();
        }
        let at = repo(&own, "repo");
        std::fs::write(out.join(".git"), "gitdir: /hidden/worktrees/x\n").unwrap();
        let aside = own.join("aside");
        let swap = format!("[ -L '{0}' ] || {{ mv '{0}' '{1}' && ln -s '{2}' '{0}'; }}", at.display(), aside.display(), out.display());
        let back = || {
            assert!(at.is_symlink(), "it was swapped");
            std::fs::remove_file(&at).unwrap();
            std::fs::rename(&aside, &at).unwrap();
        };

        // The member's config is listed all the same, in a repository of ours.
        let global = "[core]\n\tautocrlf = input\n";
        let held = common_folder(&at, Some(&own)).unwrap();
        let read = told_of(&as_the_member_has_it(tmp, global, &swap), tmp, &held).unwrap();
        assert_eq!(setting(&read, "core.autocrlf"), Some("input"));
        back();
        let why = hold_reading(&as_the_member_has_it(tmp, global, &swap), &own, &at, &["status"]).map(drop).unwrap_err();
        assert!(why.contains("could not be listed: git ended with") && !why.contains("hidden"), "{why}");
        back();
        // (What is wrong with their own config is said.)
        let why = told_of(&as_the_member_has_it(tmp, "[broken\n", ":"), tmp, &held).unwrap_err();
        assert!(why.contains("your own git config could not be read") && why.contains("bad config"), "{why}");

        let git = tmp.join("git");
        let body = format!("#!/bin/sh\ncase \" $* \" in *\" ls-files \"*) {swap}; cd '{}' ;; esac\nexec git \"$@\"\n", at.display());
        assert!(Command::new("/bin/sh").args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&git).arg(body).status().unwrap().success());
        let checkout = ["checkout", "--quiet", "--detach", "HEAD", "--"];
        let runs: [(&str, Result<Held, String>); 4] = ["plain", "status", "checkout", "reading"].map(|name| {
            let held = match name {
                "plain" => hold(&git, &at, &["status"]),
                "status" => hold_within(&git, &own, &at, &["status"]),
                "checkout" => hold_within(&git, &own, &at, &checkout),
                _ => hold_reading(&git, &own, &at, &["status"]),
            };
            back();
            (name, held)
        });
        for (name, held) in runs {
            let why = held.map(drop).unwrap_err();
            assert!(why.contains("could not be listed"), "{name}: {why}");
            assert_eq!(why.contains("hidden"), name == "plain", "{name}: {why}");
        }
    }

    /// (A caller goes by these words, to say that there is none.)
    #[test]
    fn a_git_file_that_names_a_file_names_no_repository() {
        let dir = Dir::new();
        for (name, to) in [("file", "f"), ("folder", "d")] {
            let at = dir.0.join(name);
            std::fs::create_dir_all(at.join("d")).unwrap();
            std::fs::write(at.join("f"), "x").unwrap();
            std::fs::write(at.join(".git"), format!("gitdir: {to}\n")).unwrap();
            let why = find_repo(&at).unwrap_err();
            assert!(why.contains(&format!("not a git repository: {}", at.join(to).display())), "{why}");
        }
    }
}
