use super::*;

type Met = Box<dyn FnMut(&Path, bool)>;
thread_local! {
    static MET: std::cell::RefCell<Option<Met>> = const { std::cell::RefCell::new(None) };
}

/// Told by a look of this thread's as it comes to a folder it holds open, and
/// again once it has `listed` it, before it opens any in it.
pub(super) fn met(at: &Path, listed: bool) {
    MET.with_borrow_mut(|met| {
        if let Some(met) = met {
            met(at, listed);
        }
    });
}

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
        &["status", "--ignore-s=none"],
        &["status", "--ignore-=none"],
        &["status", "--no-ignore-submodules"],
        &["status", "--no-ignore-su"],
        &["status", "--no-ignore-"],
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
        &["commit", "-m", "x"],
        &["commit", "--allow-empty"],
        &["-c", "user.name=x", "commit", "--dry-run"],
        &["stash"],
        &["cherry-pick", "x"],
        &["rm", "-f", "x"],
        &["submodule", "update"],
        &["submodule--helper", "update"],
        &["difftool", "-y"],
        &["mergetool", "-y"],
        &["stage", "-A"],
        &["describe", "--dirty"],
        &["describe", "--always", "--di=x"],
        &["describe", "--broken"],
        &["checkout", "--no-quiet", "x"],
        &["checkout", "--no-q", "x"],
        &["checkout", "-m", "x"],
        &["checkout", "--merge", "x"],
        &["checkout", "--conflict=merge", "x"],
        &["checkout", "-p"],
        &["checkout", "-qm", "x"],
        &["checkout", "-bx"],
        &["checkout", "--recurse-submodules", "x"],
        &["checkout", "-"],
        &["checkout", "@"],
        &["checkout", "@{-1}"],
        &["checkout", "main...x"],
        &["checkout", "x@{upstream}"],
        &["switch", "-m", "x"],
        &["switch", "--recurse-submodules", "x"],
        &["switch", "-"],
        &["switch", "--", "x"],
        &["switch", "--", "-"],
        &["switch", "-q", "-c", "new", "--", "x"],
        &["switch", "--detach", "--", "@{-1}"],
        &["reset", "--hard", "-"],
        &["reset", "--hard", "--end-of-options", "-x"],
        &["read-tree", "-u", "-m", "--", "HEAD", "x"],
        &["read-tree", "-u", "--reset", "--", "x"],
        &["read-tree", "-u", "-m", "HEAD", "--end-of-options", "-x"],
        &["read-tree", "--prefix=sub/", "-u", "x"],
        &["read-tree", "--prefix", "sub/", "-u", "x"],
        &["read-tree", "-u", "--pre=sub/", "x"],
        &["read-tree", "--p=sub/", "x"],
        &["restore", "-p"],
        &["restore", "-m", "x"],
        &["restore", "--conflict=merge", "x"],
        &["restore", "-SW", "x"],
        &["restore", "-qs", "HEAD", "x"],
        &["restore", "--sour=HEAD", "x"],
        &["restore", "--source=--x"],
        &["restore", "--source=", "x"],
        &["restore", "-s"],
        &["restore", "-s", "--", "--recurse-submodules"],
        &["restore", "--source", "@{-1}", "x"],
        &["restore", "-smain...x", "x"],
        &["reset", "--hard", "--recurse-submodules"],
        &["reset", "--hard", "--r", "x"],
        &["read-tree", "-u", "-m", "--recurse-sub", "x"],
        &["restore", "--recurse-submodules=yes", "x"],
        &["fetch", "--recurse-submodules=on-demand", "u"],
    ] {
        assert!(guard(args).is_err(), "{args:?}");
    }
    for command in ["diff", "diff-index", "diff-files", "diff-tree", "show", "log"] {
        assert_eq!(guard(&["-c", "core.quotePath=false", command, "HEAD"]).unwrap(), ["-c", "core.quotePath=false", command, "--no-ext-diff", "--no-textconv", "--ignore-submodules=dirty", "HEAD"]);
    }
    assert!(guard(&["status", "--ignore-submodules=all", "--", "--ext-diff"]).is_ok() && guard(&["diff", "--submodule=short"]).is_ok());
    assert!(guard(&["worktree", "remove", "--force", "/x"]).is_ok() && guard(&["worktree", "remove", "/x", "-f", "-f", "--", "-x"]).is_ok() && guard(&["-c", "advice.aliases=x", "log", "alias.x"]).is_ok());
    for command in ["checkout", "switch"] {
        assert_eq!(guard(&["-c", "core.quotePath=false", command, "--track", "origin/x"]).unwrap(), ["-c", "core.quotePath=false", command, "--quiet", "--track", "origin/x"]);
        assert!(guard(&[command, "-b", "new", "x"]).is_ok());
    }
    // (To a `switch` what is after it is a commit all the same.)
    assert!(guard(&["checkout", "-f", "HEAD~1", "--", "-", "a..b"]).is_ok() && guard(&["reset", "HEAD~1", "--", "-", "a..b"]).is_ok());
    assert!(guard(&["restore", "-q", "-S", "-W", "--source=refs/heads/x-y", "--", "-p"]).is_ok() && guard(&["status", "--ignored", "--no-ignored"]).is_ok());
    assert!(guard(&["reset", "--hard", "--no-recurse-submodules"]).is_ok() && guard(&["fetch", "--recurse-submodules=no", "u"]).is_ok() && guard(&["rev-parse", "--remotes"]).is_ok() && guard(&["describe", "--always"]).is_ok());
    #[cfg(unix)]
    {
        let of = <OsStr as std::os::unix::ffi::OsStrExt>::from_bytes;
        let guard = |args: &[&[u8]]| {
            let args: Vec<&OsStr> = args.iter().map(|arg| of(arg)).collect();
            guarded(&args, command_at(&args).unwrap_or(args.len()))
        };
        for command in [&b"checkout"[..], b"reset"] {
            assert!(guard(&[command, b"\xff"]).is_err() && guard(&[command, b"--", b"\xff"]).is_err());
        }
        assert!(guard(&[b"restore", b"--source", b"\xff"]).is_err() && guard(&[b"restore", b"\xff"]).is_err() && guard(&[b"restore", b"--", b"\xff"]).is_ok());
        // No option hides the command after it, nor is one unknown let by.
        assert_eq!(command_at(&[of(b"--\xff"), OsStr::new("status")]), Some(1));
        for option in [&b"--git-dir=/\xff"[..], b"--exec-path=/\xff", b"--\xff"] {
            assert!(guard(&[option, b"commit"]).is_err() && guard(&[option, b"status"]).is_err());
        }
        assert!(guard(&[b"\xff"]).is_err() && guard(&[b"--shallow-file", b"/\xff", b"status"]).is_ok() && guard(&[b"--shallow-file", b"/\xff", b"commit"]).is_err());
    }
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
        "core.fsmonitor=00",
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
    // How many files a bundle compares each with: digits alone, no more than
    // git's own most, and for no other command.
    for set in ["pack.window=1", "Pack.Window=10", "pack.window=0", "pack.window=250"] {
        assert!(guard(set, "bundle").is_ok() && guard(set, "status").is_err() && guard(set, "fetch").is_err(), "{set}");
    }
    for set in ["pack.window", "pack.window=", "pack.window=k", "pack.window=1k", "pack.window=/x", "pack.window=-1", "pack.window=+1", "pack.window=251", "pack.window=1000", "pack.window=4294967296", "pack.window=4294967297", "pack.window=99999999999999999999999999", "pack.window= 1", "pack.window=1 /x", "pack.x.window=1", "pack.windowMemory=1", "core.bigFileThreshold=32m"] {
        assert!(guard(set, "bundle").is_err(), "{set}");
    }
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
    let owned = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
    let moves = |words: &[&str], branches| Looks::Moves { words: owned(words), branches };
    let source = |words: &[&str]| Looks::Source(owned(words));
    for (args, looks) in [
        (&["status", "--porcelain"][..], Looks::Tracked),
        (&["diff", "HEAD"], Looks::Tracked),
        (&["diff-files"], Looks::Tracked),
        (&["restore", "a"], Looks::Tracked),
        (&["restore", "--worktree", "--", "--staged"], Looks::Tracked),
        (&["restore", "--staged", "a"], source(&["HEAD"])),
        (&["restore", "--staged", "--worktree", "a"], source(&["HEAD"])),
        (&["restore", "--source=1a2b", "--staged", "--worktree", "--", "-a"], source(&["1a2b"])),
        (&["restore", "--source=--x"], all.clone()),
        (&["restore", "--source=", "a"], all.clone()),
        (&["restore", "-s", "x", "-S", "a"], source(&["x"])),
        (&["restore", "-sfeat-x", "a"], source(&["feat-x"])),
        (&["restore", "--source", "x~0", "-W", "a"], source(&["x~0"])),
        (&["restore", "--source=refs/heads/x", "--source=y", "a"], source(&["refs/heads/x", "y"])),
        (&["restore", "-S", "-W", "a"], source(&["HEAD"])),
        (&["restore", "-q", "--staged", "--worktree", "a"], source(&["HEAD"])),
        (&["restore", "-q", "--no-overlay", "a"], Looks::Tracked),
        (&["restore", "--sour=HEAD", "a"], all.clone()),
        (&["ls-files", "-s", "-z"], Looks::Nowhere),
        (&["ls-files", "--others", "--", "-m"], Looks::Nowhere),
        (&["ls-files", "-cm"], Looks::Tracked),
        (&["ls-files", "--mod"], Looks::Tracked),
        (&["update-index", "--force-remove", "-z", "--stdin"], Looks::Nowhere),
        (&["update-index", "--force-remove", "--", "--refresh"], Looks::Nowhere),
        (&["update-index", "-z", "--force-remove", "a"], Looks::Nowhere),
        (&["update-index", "a", "--force-remove", "b"], all.clone()),
        (&["update-index", "-z", "a", "--force-remove"], all.clone()),
        (&["update-index", "--stdin", "-z"], all.clone()),
        (&["update-index", "--", "--force-remove"], all.clone()),
        (&["update-index", "--force-remove", "--refresh"], all.clone()),
        (&["update-index", "--force-remove", "--really-refresh", "-z"], all.clone()),
        (&["update-index", "--add", "a"], all.clone()),
        (&["read-tree", "HEAD"], Looks::Nowhere),
        (&["read-tree", "-u", "-m", "HEAD", "x"], moves(&["HEAD", "x"], false)),
        (&["reset", "--hard"], moves(&[], false)),
        (&["reset", "-q", "x", "--", "f"], moves(&["x"], false)),
        (&["add", "-u"], Looks::Tracked),
        (&["add", "--update", "--", "."], Looks::Tracked),
        (&["add", "-u", "--renormalize"], all.clone()),
        (&["add", "-A", "--ignore-errors", "--pathspec-from-file=-", "--pathspec-file-nul"], Looks::Everywhere { ignored: false }),
        (&["add", "a"], Looks::Everywhere { ignored: false }),
        (&["add", "--", "-u"], Looks::Everywhere { ignored: false }),
        (&["add", "-f", "a"], all.clone()),
        (&["add", "-Af"], all.clone()),
        (&["add", "--forc", "a"], all.clone()),
        (&["checkout", "main"], moves(&["main"], true)),
        (&["checkout", "--quiet", "-b", "new", "x", "--", "f"], moves(&["new", "x"], true)),
        (&["switch", "--track", "origin/x"], moves(&["origin/x"], true)),
        (&["checkout-index", "-a"], all.clone()),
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

/// Where a `fetch` of a remote's says its branch is kept, as git has it.
#[test]
fn a_remotes_branch_is_kept_where_its_fetch_says() {
    for (spec, at) in [
        ("+refs/heads/*:refs/remotes/o/*", Some("refs/remotes/o/a/b")),
        ("refs/heads/*:refs/x-*-y", Some("refs/x-a/b-y")),
        ("refs/heads/a*:refs/remotes/o/z*", Some("refs/remotes/o/z/b")),
        ("refs/heads/*b:refs/remotes/o/*", Some("refs/remotes/o/a/")),
        ("refs/heads/a/b:refs/remotes/o/c", Some("refs/remotes/o/c")),
        ("refs/heads/a:refs/remotes/o/c", None),
        ("refs/heads/c*:refs/remotes/o/*", None),
        ("refs/heads/a/b*b:refs/remotes/o/*", None),
        ("refs/heads/*", None),
        ("^refs/heads/a/b", None),
    ] {
        assert_eq!(kept_at(spec, "refs/heads/a/b").as_deref(), at, "{spec}");
    }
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

/// Where a path is by a drive's letter, that is where it begins: a letter alone,
/// and no other word before a `:`.
#[test]
fn a_path_by_a_drives_letter_is_told_apart() {
    let (own, given) = (["C:/own".to_owned()], ["D:/given.bundle".to_owned()]);
    let told = |line, windows| before_elsewhere(line, &own, &given, windows);
    for fine in [r"error: unable to create file C:\own\a\b", "error: 'C:/own' is x", "error: D:/given.bundle did not send", r"error: D:\given.bundle: gone", "error: app/[slug]/x", r"error: app\(shop)\x"] {
        assert_eq!(told(fine, true), None, "{fine}");
    }
    for (line, before) in [
        ("C:/hidden", ""),
        (r"error: open C:\hidden\x", "error: open"),
        (r"error: open 'C:\hidden\x'", "error: open"),
        ("error: open (C:/hidden)", "error: open ("),
        ("error: C:/own hidden/x", "error"),
        (r"error: C:\own\..\hidden", "error"),
        (r"error: \\hidden\share", "error"),
        // No drive's: from the `/` on, and never in the midst of a letter.
        ("error: \u{e9}:/hidden", "error: \u{e9}"),
        ("error: \u{1f525}:/hidden", "error: \u{1f525}"),
        ("error: \u{e9}C:/hidden", "error: \u{e9}C"),
        ("fatal: unable to access 'http://example/x'", "fatal: unable to access 'http"),
        ("fatal: file:///etc/passwd", "fatal: file"),
        ("error: label:/hidden", "error: label"),
        ("error: :/hidden", "error"),
    ] {
        assert_eq!(told(line, true), Some(before), "{line}");
    }
    // Elsewhere a letter and a `:` are none.
    assert_eq!(told("error: C:/own/x", false), Some("error: C"));
    assert_eq!(told(r"error: C:\hidden", false), None);
}

#[cfg(unix)]
mod real_git {
    use super::super::testing::{ended, git, good, name_a_pack_of, Hostile};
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

    fn soon() -> Instant {
        Instant::now() + LISTED_WAIT
    }

    /// What is said of what is at `at` where it takes too long.
    fn late(at: &Path) -> Result<(), String> {
        Err(format!("{}: it took more than {} s to look through, so {REFUSED}", at.display(), LISTED_WAIT.as_secs()))
    }

    fn walk(confined: &Confined) -> Walk<'_> {
        Walk::new(confined.work_tree.as_ref().unwrap(), soon())
    }

    /// A repository at `name` in `own` that is unfit to be come upon.
    fn unfit_at(own: &Path, name: &str) {
        std::fs::create_dir_all(own.join(name)).unwrap();
        good(&own.join(name), &["init", "-q"]);
        symlink("/", own.join(name).join(".git/refs/out")).unwrap();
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
            // (Each ends by saying what is changed.)
            (&["checkout", "other"], &["clean", "hook", "nested-clean", "nested-fsmonitor"]),
            (&["checkout", "--detach"], &["clean", "hook", "nested-clean", "nested-fsmonitor"]),
            (&["switch", "other"], &["clean", "hook", "nested-clean", "nested-fsmonitor"]),
            (&["update-ref", "refs/heads/more", "HEAD"], &["hook"]),
            (&["log", "-1"], &["gpg"]),
            (&["log", "-1", "-p", "--ext-diff", "HEAD~1"], &["external"]),
            (&["diff-index", "-p", "HEAD"], &["nested-fsmonitor"]),
            (&["diff-files", "-p"], &["nested-fsmonitor"]),
            (&["commit", "--allow-empty"], &["editor", "hook", "nested-clean", "nested-fsmonitor"]),
            (&["commit", "-m", "none"], &["hook", "nested-clean", "nested-fsmonitor"]),
            (&["stash"], &["clean", "nested-clean", "nested-fsmonitor"]),
            (&["cherry-pick", "HEAD"], &["nested-clean", "nested-fsmonitor"]),
            (&["rm", "nested"], &["nested-clean", "nested-fsmonitor"]),
            // (By a tool that ends: told none, git takes one this machine has,
            // and a `vimdiff` waits for someone to leave it.)
            (&["difftool", "-y", "--extcmd=true"], &["nested-fsmonitor"]),
            (&["stage", "-A"], &["nested-fsmonitor"]),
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
                // a command that makes a commit stops early for want of one.
                let global = confined.0.join("global");
                std::fs::write(&global, "[user]\n\tname = Ada\n\temail = ada@example.com\n").unwrap();
                if IN_SUBMODULES.contains(&args[0]) {
                    assert!(refused(&hostile.root, args).contains(args[0]), "{args:?}");
                    continue;
                }
                let held = held(&hostile.root, args).unwrap();
                let mut command = command(&held, &hostile.root);
                command.env("GIT_CONFIG_GLOBAL", &global).env("GIT_CONFIG_NOSYSTEM", "1").env("LC_ALL", "C");
                for var in ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL", "EMAIL"] {
                    command.env_remove(var);
                }
                let out = ended(&mut command, args);
                held.finish(&String::from_utf8_lossy(&out.stderr)).unwrap();
                if ["checkout", "switch"].contains(&args[0]) {
                    assert!(out.status.success(), "{args:?}: {out:?}");
                }
                let ran = hostile.ran();
                assert_eq!(ran, Default::default(), "git {args:?}, own hooks: {own_hooks}");
            }
        }
    }

    /// `git status` may be asked to look into a submodule by any beginning of
    /// an option that is its alone, or by the member's own config.
    #[test]
    fn a_status_is_not_had_to_look_into_a_submodule() {
        let dir = Dir::new();
        let hostile = Hostile::make(&dir.0, false);
        for more in ["--no-ignore-submodules", "--no-ignore-", "--ignore-submodules=none", "--ignore-s=none", "--ignore-=none"] {
            hostile.plain(&["status", "--ignore-submodules=dirty", more]);
            assert!(hostile.ran().contains("nested-fsmonitor"), "plain git {more}");
            hostile.forget();
            assert!(refused(&hostile.root, &["status", more]).contains(more));
        }

        // Its summary is a `git log` in each that is on another commit.
        let nested = hostile.root.join("nested");
        let signed = good(&nested, &["cat-file", "commit", "HEAD"]).replacen("\n\n", "\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n eA==\n -----END PGP SIGNATURE-----\n\n", 1);
        std::fs::write(dir.0.join("signed"), signed).unwrap();
        let signed = good(&nested, &["hash-object", "-t", "commit", "-w", dir.0.join("signed").to_str().unwrap()]);
        good(&nested, &["update-ref", "refs/heads/main", signed.trim()]);
        testing::write_program(&dir.0.join("nested-gpg"), &format!("exec {} nested-gpg", dir.0.join("run.sh").display()));
        good(&nested, &["config", "gpg.program", dir.0.join("nested-gpg").to_str().unwrap()]);
        good(&nested, &["config", "log.showSignature", "true"]);
        hostile.forget();
        let global = dir.0.join("global");
        std::fs::write(&global, "[status]\n\tsubmoduleSummary = true\n[push]\n\trecurseSubmodules = on-demand\n").unwrap();
        let status = ["status", "--ignore-submodules=dirty"];
        let mut plain = Command::new("git");
        plain.current_dir(&hostile.root).args(["-c", "core.fsmonitor=false"]).args(status).env("GIT_CONFIG_GLOBAL", &global).env("GIT_CONFIG_NOSYSTEM", "1");
        assert!(plain.output().unwrap().status.success() && hostile.ran().contains("nested-gpg"), "plain git: {:?}", hostile.ran());
        hostile.forget();
        let said = |args: &[&str]| {
            let held = held(&hostile.root, args).unwrap();
            let out = command(&held, &hostile.root).env("GIT_CONFIG_GLOBAL", &global).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        assert!(said(&status).contains("nested (new commits)"), "it is told all the same");
        assert_eq!(hostile.ran(), Default::default());
        // Nor is a submodule pushed first, by its own hooks.
        assert_eq!(said(&["config", "--get", "push.recurseSubmodules"]), "no\n");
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

    /// A sparse checkout has git move where a submodule's working tree is to
    /// its worktree's own config, which is over the one it is beside. That one
    /// is believed no more than the other, and unread where it is not asked for.
    #[test]
    fn a_work_tree_is_where_the_worktrees_own_config_says() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (of, outer, elsewhere) = (repo(tmp, "of"), repo(tmp, "outer"), repo(tmp, "elsewhere"));
        good(&outer, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", of.to_str().unwrap(), "x"]);
        let x = outer.join("x");
        good(&x, &["sparse-checkout", "set", "--no-cone", "/*", "!/f"]);
        let (config, own) = (outer.join(".git/modules/x/config"), outer.join(".git/modules/x/config.worktree"));
        let (said, moved) = (std::fs::read_to_string(&config).unwrap(), std::fs::read_to_string(&own).unwrap());
        assert!(moved.contains("worktree = ") && !said.contains("worktree = ../"), "git did not move it: {said}{moved}");
        std::fs::write(x.join("new"), "").unwrap();
        assert_eq!(run(&x, &["status", "--porcelain"]).1, "?? new\n", "the file left out is not said to be gone");
        assert_eq!(run(&x, &["rev-parse", "--show-toplevel"]).1.trim(), x.to_str().unwrap());
        for within in [&x, &outer] {
            assert!(hold_within(Path::new("git"), within, &x, &["status"]).is_ok());
            assert!(hold_reading(Path::new("git"), within, &x, &["status"]).is_ok());
        }
        // It is over the other, as git reads them.
        let names = |at: &Path| format!("[core]\n\tworktree = {}\n", at.display());
        std::fs::write(&config, format!("{said}{}", names(&elsewhere))).unwrap();
        assert!(run(&x, &["status"]).0);
        // So one that leads elsewhere is refused, whatever the other says.
        std::fs::write(&own, names(&elsewhere)).unwrap();
        for own_word in ["".to_owned(), names(&x)] {
            std::fs::write(&config, format!("{said}{own_word}")).unwrap();
            assert!(refused(&x, &["status"]).contains("elsewhere"), "{own_word}");
        }
        // Nor is it one that is a link, or not asked for.
        std::fs::remove_file(&own).unwrap();
        std::fs::write(tmp.join("outside"), names(&x)).unwrap();
        symlink(tmp.join("outside"), &own).unwrap();
        std::fs::write(&config, &said).unwrap();
        assert!(refused(&x, &["status"]).contains("leads out of"));
        std::fs::remove_file(&own).unwrap();
        std::fs::write(&own, names(&x)).unwrap();
        assert!(run(&x, &["status"]).0);
        std::fs::write(&config, said.replace("worktreeConfig = true", "worktreeConfig = false")).unwrap();
        assert!(refused(&x, &["status"]).contains("elsewhere"), "git does not read it either");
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

    /// A file of a repository's that is another folder's too, by a hard link:
    /// git writes in the file itself, and no wall by path keeps it from that.
    /// So a run kept to a folder is refused there, and one that writes nothing,
    /// or is kept to none, is as ever.
    #[test]
    fn a_hard_link_in_the_repository_is_not_written_through_by_a_kept_run() {
        let git_at = Path::new("git");
        let fetch: &[&str] = &["-c", "protocol.file.allow=always", "fetch", "-q", "../from", "+HEAD:refs/x/objects"];
        for (at, by_link) in [("logs/refs/x/objects", None), ("FETCH_HEAD", None), ("FETCH_HEAD", Some("objects/info/mine"))] {
            let dir = Dir::new();
            let own = repo(&dir.0, "own");
            repo(&dir.0, "from");
            let victim = dir.0.join("victim");
            std::fs::write(&victim, "the member's\n").unwrap();
            let (at, linked) = (own.join(".git").join(at), own.join(".git").join(by_link.unwrap_or(at)));
            std::fs::create_dir_all(linked.parent().unwrap()).unwrap();
            std::fs::hard_link(&victim, &linked).unwrap();
            if linked != at {
                symlink(&linked, &at).unwrap();
            }
            let kept = |args: &[&str]| hold_within(git_at, &own, &own, args).map(drop);
            let why = kept(fetch).unwrap_err();
            assert!(why.contains(SHARED) && why.contains(REFUSED) && why.contains(at.to_str().unwrap()), "{why}");
            assert!(kept(&["rev-parse", "HEAD"]).is_err(), "nor any other that may write");
            assert!(hold_reading(git_at, &own, &own, &["rev-parse", "HEAD"]).is_ok(), "one that writes nothing");
            assert!(run(&own, &["status"]).0, "one kept to no folder");
            assert_eq!(std::fs::read_to_string(&victim).unwrap(), "the member's\n");
            // What it is refused for: git, by itself, writes in that file.
            git(&own, fetch);
            assert_ne!(std::fs::read_to_string(&victim).unwrap(), "the member's\n", "{}", at.display());
        }
    }

    /// A local clone's objects are the other repository's files too: git writes
    /// over none of them, and a kept run is not refused there.
    #[test]
    fn a_clone_that_shares_its_objects_files_is_not_refused() {
        use std::os::unix::fs::MetadataExt;
        let dir = Dir::new();
        let from = repo(&dir.0, "from");
        good(&dir.0, &["clone", "-q", "--local", "from", "own"]);
        let own = dir.0.join("own");
        // (git links them where the disk lets it: one is, whatever it does.)
        let blob = good(&from, &["rev-parse", "HEAD:f"]);
        let object = Path::new(".git/objects").join(&blob.trim()[..2]).join(&blob.trim()[2..]);
        let _ = std::fs::remove_file(own.join(&object));
        std::fs::hard_link(from.join(&object), own.join(&object)).unwrap();
        assert!(own.join(&object).metadata().unwrap().nlink() > 1);
        hold_within(Path::new("git"), &own, &own, &["fetch", "-q"]).unwrap();
    }

    /// Nor is one with a linked worktree whose submodule was cloned from a folder
    /// of this machine: that one's objects, in `worktrees/<name>/modules`, are
    /// another's files too. A file git may write there is as ever, and any other
    /// folder of that name.
    #[test]
    fn a_worktree_whose_submodule_shares_its_objects_files_is_not_refused() {
        let dir = Dir::new();
        let (from, own, tree) = (repo(&dir.0, "from"), repo(&dir.0, "own"), dir.0.join("tree"));
        let submodule = ["-c", "protocol.file.allow=always", "submodule", "--quiet"];
        good(&own, &[&submodule[..], &["add", from.to_str().unwrap(), "x"]].concat());
        good(&own, &["commit", "-q", "-m", "x"]);
        good(&own, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
        good(&tree, &[&submodule[..], &["update", "--init"]].concat());
        let modules = own.join(".git/worktrees/tree/modules");
        let blob = good(&from, &["rev-parse", "HEAD:f"]);
        let object = Path::new("objects").join(&blob.trim()[..2]).join(&blob.trim()[2..]);
        // (git links them where the disk lets it: one is, whatever it does.)
        let _ = std::fs::remove_file(modules.join("x").join(&object));
        std::fs::create_dir_all(modules.join("x").join(&object).parent().unwrap()).unwrap();
        std::fs::hard_link(from.join(".git").join(&object), modules.join("x").join(&object)).unwrap();
        let fetch = |at: &Path| hold_within(Path::new("git"), at, at, &["fetch", "-q"]).map(drop);
        for at in [&own, &tree, &tree.join("x")] {
            assert_eq!(fetch(at), Ok(()), "{}", at.display());
        }
        // What leads out of it is refused there all the same.
        symlink("/", modules.join("x/refs/out")).unwrap();
        assert!(fetch(&own).unwrap_err().contains("leads out of"));
        std::fs::remove_file(modules.join("x/refs/out")).unwrap();
        for name in ["worktrees/tree/FETCH_HEAD", "worktrees/tree/logs/modules/HEAD", "refs/x/modules/main", "worktrees/modules/HEAD"] {
            let at = own.join(".git").join(name);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::hard_link(from.join("f"), &at).unwrap();
            let why = fetch(&own).unwrap_err();
            assert!(why.contains(SHARED) && why.contains(name), "{name}: {why}");
            std::fs::remove_file(&at).unwrap();
        }
    }

    /// How many names a file has is told, or the repository is refused: only of
    /// one that is gone is it no matter.
    #[test]
    fn a_file_whose_names_cannot_be_counted_is_refused() {
        let at = Path::new("/own/.git/FETCH_HEAD");
        let of = |e: i32| is_shared(at, Err(std::io::Error::from_raw_os_error(e)));
        assert!(matches!(is_shared(at, Ok(1)), Ok(false)) && matches!(is_shared(at, Ok(2)), Ok(true)));
        assert!(matches!(of(libc::ENOENT), Ok(false)), "gone by then");
        for e in [libc::EACCES, libc::EIO, libc::ELOOP, libc::ENOTDIR, libc::ESTALE] {
            assert!(matches!(of(e), Err(Unlooked::Refused(why)) if why.starts_with("/own/.git/FETCH_HEAD: ")), "{e}");
        }

        // A folder that may be listed, and nothing in it asked.
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let shut = own.join(".git/logs");
        let kept = || hold_within(Path::new("git"), &own, &own, &["rev-parse", "HEAD"]).map(drop);
        std::fs::write(shut.join("some"), "").unwrap();
        assert_eq!(kept(), Ok(()));
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o600)).unwrap();
        let open = shut.join("some").symlink_metadata().is_ok();
        let why = kept();
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
        // (A superuser may ask all the same.)
        assert_eq!(why.is_ok(), open, "{why:?}");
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
        // Of two the last holds, as for the git it is given to.
        let twice = [literal.clone(), pattern.clone()].concat();
        assert!(hold(&[pattern.clone(), literal.clone()].concat(), Some(b"named\0")).is_ok());
        for (env, stdin) in [(&literal[..], None), (&pattern, Some(&b"named\0"[..])), (&[], Some(b"named\0")), (&twice, Some(b"named\0")), (&literal, Some(b"named\0new\0")), (&literal, Some(b"new/")), (&literal, Some(b"folder\0")), (&literal, Some(b"../own/named\0"))] {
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
        // `HEAD` is the source of the index where none is named.
        assert!(refused(&own, &["restore", "--staged", "--worktree", "--", "f"]).contains(REFUSED));
        assert!(run(&own, &["restore", "--worktree", "--", "f"]).0);
        assert!(refused(&own, &["restore", "--source=nowhere", "--", "f"]).contains("could not be listed"));
    }

    /// Has the branch `name` of `own` track `sub/inner`, and no `sub`.
    fn track_an_inner_one(own: &Path, name: &str) {
        let some = good(own, &["rev-parse", "HEAD"]);
        good(own, &["checkout", "-q", "-b", name]);
        good(own, &["rm", "-q", "--cached", "sub"]);
        good(own, &["update-index", "--add", "--cacheinfo", &format!("160000,{},sub/inner", some.trim())]);
        good(own, &["commit", "-q", "-m", name]);
        good(own, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        good(own, &["read-tree", "HEAD"]);
    }

    /// A checkout opens what the commit it goes to tracks, in a submodule of
    /// the index's too: no listing of what is there now goes into one.
    #[test]
    fn a_nested_repository_only_the_commit_gone_to_tracks_is_looked_at() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        track_a_submodule(&own);
        track_an_inner_one(&own, "inner");
        // The same commit by other names: a branch goes before a tag, and one
        // that only a remote has is found by where that one's are kept.
        for (at, from) in [("refs/heads/tagged", "inner"), ("refs/tags/tagged", "main"), ("refs/heads/plain", "main"), ("refs/remotes/o/theirs", "inner"), ("refs/odd/moved/there", "inner")] {
            good(&own, &["update-ref", at, from]);
        }
        for (key, value) in [("remote.o.url", "https://example.invalid/x"), ("remote.o.fetch", "+refs/heads/*:refs/remotes/o/*"), ("remote.p.url", "https://example.invalid/y"), ("remote.p.fetch", "refs/heads/m*:refs/odd/m*/there")] {
            good(&own, &["config", key, value]);
        }
        let sub = own.join("sub");
        good(&own, &["init", "-q", "-b", "main", "sub"]);
        good(&own, &["init", "-q", "-b", "main", "sub/inner"]);
        good(&sub.join("inner"), &["commit", "-q", "--allow-empty", "-m", "inner"]);
        let to: [&[&str]; 19] = [
            &["checkout", "inner"],
            &["checkout", "-q", "-f", "inner"],
            &["checkout", "--detach", "inner~0"],
            &["checkout", "-b", "new", "inner"],
            &["checkout", "tagged"],
            &["checkout", "theirs"],
            &["checkout", "--track", "o/theirs"],
            &["checkout", "moved"],
            &["checkout", "inner", "--", "sub"],
            &["switch", "inner"],
            &["reset", "--hard", "inner"],
            &["read-tree", "-u", "-m", "HEAD", "inner"],
            &["restore", "-s", "inner", "--staged", "--worktree", "--", "sub/inner"],
            &["restore", "-sinner", "-S", "-W", "--", "sub/inner"],
            &["restore", "--source", "inner", "sub/inner"],
            &["restore", "--source=refs/heads/inner", "--staged", "--worktree", "--", "sub/inner"],
            &["restore", "--source=inner~0", "-q", "sub/inner"],
            // (By a branch before a tag too.)
            &["restore", "--source=tagged", "sub/inner"],
            &["restore", "--source=o/theirs", "sub/inner"],
        ];
        for args in to {
            assert!(held(&own, args).is_ok(), "{args:?}: whole in itself");
        }
        symlink("/", sub.join("inner/.git/refs/out")).unwrap();
        for args in to {
            assert!(refused(&own, args).contains("sub/inner/.git/refs/out"), "{args:?}");
        }
        // It is no matter to one that goes elsewhere, nor to what names nothing.
        for args in [&["checkout", "plain"][..], &["checkout", "main"], &["checkout", "f"], &["reset", "--hard"], &["diff", "HEAD"]] {
            assert!(run(&own, args).0, "{args:?}");
        }
        let (ok, _, said) = run(&own, &["checkout", "nowhere"]);
        assert!(!ok && said.contains("nowhere"), "git says so itself: {said}");

        // `HEAD` tracks it, and the index does not.
        good(&own, &["symbolic-ref", "HEAD", "refs/heads/inner"]);
        for args in [&["checkout", "-f"][..], &["reset", "--hard"], &["restore", "--staged", "--worktree", "f"], &["restore", "-S", "-W", "--", "sub/inner"], &["restore", "-q", "--staged", "--worktree", "f"]] {
            assert!(refused(&own, args).contains("sub/inner/.git/refs/out"), "{args:?}");
        }
        assert!(held(&own, &["restore", "f"]).is_ok() && held(&own, &["restore", "-q", "--source=main", "f"]).is_ok());

        // Nor is one a link is the way to, though no listing goes there.
        let own = repo(&dir.0, "through");
        track_a_submodule(&own);
        track_an_inner_one(&own, "inner");
        repo(&dir.0, "inner");
        symlink(&dir.0, own.join("sub")).unwrap();
        assert!(run(&own, &["status"]).0 && refused(&own, &["checkout", "inner"]).contains("a link in the working tree leads to"));
    }

    /// What is made of `said` by a git told it on its stdin.
    fn made_of(own: &Path, args: &[&str], said: &str) -> String {
        let mut child = Command::new("git").current_dir(own).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(said.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// The beginning of an id that a commit shares with a file, or a tree,
    /// names neither to most of git, and the commit to a `reset`.
    #[test]
    fn a_commit_only_a_reset_takes_a_short_id_for_is_looked_at() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        track_a_submodule(&own);
        good(&own, &["init", "-q", "-b", "main", "sub"]);
        good(&own, &["init", "-q", "-b", "main", "sub/inner"]);
        // (Enough of each that some begin alike: the same ones every time.)
        let commits: String = (0..700)
            .map(|n| {
                let inner = if n == 0 { format!("M 160000 {} sub/inner\n", "12".repeat(20)) } else { String::new() };
                format!("commit refs/heads/many\ncommitter A <a@b> {n} +0000\ndata 0\n{inner}M 100644 inline n\ndata <<E\n{n}\nE\n\n")
            })
            .collect();
        made_of(&own, &["fast-import", "--quiet"], &commits);
        // (The other commits are of the time it is, and have no `sub/inner`.)
        let many = good(&own, &["rev-list", "many"]);
        let many: std::collections::HashSet<&str> = many.lines().collect();
        let mut starts = std::collections::BTreeMap::<String, Vec<String>>::new();
        for line in good(&own, &["cat-file", "--batch-all-objects", "--batch-check=%(objectname) %(objecttype)"]).lines() {
            let (id, kind) = line.split_once(' ').unwrap();
            let kind = if kind == "commit" && !many.contains(id) { "another commit" } else { kind };
            starts.entry(id[..4].to_owned()).or_default().push(kind.to_owned());
        }
        let shared_with = |other: &str| {
            let (short, _) = starts.iter().find(|(_, kinds)| kinds.len() == 2 && ["commit", other].iter().all(|kind| kinds.iter().any(|is| is == kind))).unwrap();
            ["reset", "--hard", short]
        };
        let resets = ["blob", "tree"].map(shared_with);
        for reset in resets {
            assert!(!git(&own, &["rev-parse", "--verify", "--quiet", reset[2]]).status.success());
            assert!(held(&own, &reset).is_ok(), "whole in itself");
        }
        symlink("/", own.join("sub/inner/.git/refs/out")).unwrap();
        for reset in resets {
            assert!(refused(&own, &reset).contains("sub/inner/.git/refs/out"), "{reset:?}");
        }
        assert!(held(&own, &["reset", "--hard"]).is_ok());
    }

    /// A few small objects list as any number of paths.
    #[test]
    fn a_commit_of_more_paths_than_are_looked_at_is_refused() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let file = good(&own, &["rev-parse", "HEAD:f"]);
        let mut tree = format!("100644 blob {}", file.trim());
        for _ in 0..6 {
            let same: String = (0..11).map(|n| format!("{tree}\t{n:x}\n")).collect();
            tree = format!("040000 tree {}", made_of(&own, &["mktree"], &same));
        }
        assert!(11usize.pow(6) > ENTRIES_MOST);
        let commit = made_of(&own, &["-c", "user.name=A", "-c", "user.email=a@b", "commit-tree", tree.rsplit(' ').next().unwrap()], "many");
        good(&own, &["update-ref", "refs/heads/many", &commit]);
        for args in [&["checkout", "many"][..], &["reset", "--hard", "many"], &["restore", "--source=many", "f"]] {
            assert!(refused(&own, args).contains("files that are not in the index"), "{args:?}");
        }
        assert!(run(&own, &["checkout", "-b", "other"]).0, "no matter to one that goes elsewhere");
        // Nor are all of any number of remotes asked for a branch.
        let remotes: String = (0..=REMOTES_MOST).map(|n| format!("[remote \"r{n}\"]\n\tfetch = +refs/heads/*:refs/remotes/r{n}/*\n")).collect();
        std::fs::write(own.join(".git/config"), format!("[core]\n\trepositoryformatversion = 0\n{remotes}")).unwrap();
        assert!(refused(&own, &["checkout", "nowhere"]).contains("remotes may have") && held(&own, &["checkout", "main"]).is_ok());
    }

    /// Before a repository has a commit, there is none to look at.
    #[test]
    fn a_checkout_in_a_repository_with_no_commit_is_gits_to_refuse() {
        let dir = Dir::new();
        good(&dir.0, &["init", "-q", "-b", "main", "own"]);
        let own = dir.0.join("own");
        let (ok, _, said) = run(&own, &["checkout", "nowhere"]);
        assert!(!ok && said.contains("nowhere"), "{said}");
        assert!(run(&own, &["checkout", "-b", "first"]).0);
        assert_eq!(good(&own, &["symbolic-ref", "HEAD"]).trim(), "refs/heads/first");
    }

    /// The refs of the repository git is run in lead into none of its folders
    /// that are not looked through either.
    #[test]
    fn a_repository_whose_head_leads_out_of_its_refs_is_refused() {
        let dir = Dir::new();
        let private = repo(&dir.0, "private");
        let own = repo(&dir.0, "own");
        let git_dir = own.join(".git");
        assert!(run(&own, &["log", "-1"]).0);
        good(&own, &["symbolic-ref", "HEAD", "refs/heads/none"]);
        assert!(held(&own, &["status"]).is_ok(), "on a branch with no commit");
        good(&own, &["checkout", "-q", "--detach", "main"]);
        good(&own, &["pack-refs", "--all"]);
        assert!(run(&own, &["log", "-1"]).0, "on none, and packed");
        good(&own, &["checkout", "-q", "main"]);
        let hooks = git_dir.join("hooks");
        let _ = std::fs::remove_dir_all(&hooks);
        symlink(private.join(".git/refs/heads"), &hooks).unwrap();
        std::fs::write(git_dir.join("refs/heads/main"), "ref: hooks/main\n").unwrap();
        assert_eq!(good(&own, &["rev-parse", "HEAD"]), good(&private, &["rev-parse", "HEAD"]), "plain git follows it");
        let why = refused(&own, &["log", "-1"]);
        assert!(why.contains("not in `refs`") && why.contains(REFUSED), "{why}");
    }

    /// Whether there are any modules that cannot be told is no word that there
    /// are none.
    #[test]
    fn modules_that_cannot_be_told_are_taken_to_be_there() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        track_a_submodule(&own);
        good(&own, &["init", "-q", "sub"]);
        std::fs::write(own.join("sub/.git/config"), "[core]\n\trepositoryformatversion = 7\n").unwrap();
        let confined = Confined::open(&resolved(Path::new("git")), &own, Asks::Nothing, None, None, "diff").unwrap().unwrap();
        assert!(confined.nested(&Looks::Tracked, &By { env: &[], kept: None }).is_ok(), "there are none");
        let git_dir = own.join(".git");
        std::fs::set_permissions(&git_dir, std::fs::Permissions::from_mode(0o600)).unwrap();
        let untold = git_dir.join("modules").symlink_metadata().is_err_and(|e| !is_gone(&e));
        let looked = confined.nested_at(&mut walk(&confined), b"sub");
        std::fs::set_permissions(&git_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        if !untold {
            eprintln!("skipped: this user may enter any folder");
            return;
        }
        assert!(looked.is_err_and(|why| why.contains("format")));
    }

    #[test]
    fn a_small_file_is_read_whole_and_never_by_a_link() {
        let dir = Dir::new();
        let (file, link) = (dir.0.join("file"), dir.0.join("link"));
        std::fs::write(&file, "four").unwrap();
        symlink(&file, &link).unwrap();
        for most in [4, u64::MAX] {
            assert_eq!(small_file(&file, most).unwrap(), b"four");
        }
        assert!(small_file(&file, 3).is_err() && small_file(&link, 4).is_err());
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
        let ended = ended_within(stuck.args(["-c", "echo $$ > \"$1\"; exec sleep 100", "sh"]).arg(&pid), Duration::from_millis(500), LISTED_MOST);
        assert_eq!(ended.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
        let pid = std::fs::read_to_string(pid).unwrap();
        assert!(!Command::new("sh").args(["-c", "kill -0 \"$1\" 2>/dev/null", "sh", pid.trim()]).status().unwrap().success(), "killed and waited on");
        let ended = ended_within(Command::new("sh").args(["-c", "head -c 300000 /dev/zero; head -c 300000 /dev/zero >&2; exit 3"]), Duration::from_secs(60), 300_000).unwrap();
        assert_eq!((ended.status.code(), ended.stdout.len(), ended.stderr.len()), (Some(3), 300_000, 300_000));
    }

    /// Nor is all it writes read, nor what it started left behind.
    #[test]
    fn a_listing_without_end_is_ended_with_all_it_started() {
        let dir = Dir::new();
        for pipe in ["", " >&2"] {
            let began = Instant::now();
            let ended = ended_within(Command::new("sh").args(["-c", &format!("exec cat /dev/zero{pipe}")]), Duration::from_secs(60), 1 << 20);
            assert!(ended.unwrap_err().to_string().contains("too large") && began.elapsed() < Duration::from_secs(30));
        }
        let pid = dir.0.join("pid");
        let began = Instant::now();
        let ended = ended_within(Command::new("sh").args(["-c", "sleep 100 & echo $! > \"$1\"; wait", "sh"]).arg(&pid), Duration::from_millis(500), 1 << 20);
        assert_eq!(ended.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
        let pid = std::fs::read_to_string(pid).unwrap();
        // (Ended, it may be there still until the system takes note of it.)
        let runs = || String::from_utf8(Command::new("ps").args(["-o", "stat=", "-p", pid.trim()]).output().unwrap().stdout).unwrap().trim().starts_with(|state| state != 'Z');
        while runs() {
            assert!(began.elapsed() < Duration::from_secs(20), "what it started runs on");
            std::thread::sleep(Duration::from_millis(20));
        }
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
        assert!(hold(git, &own, &head).unwrap().reads().is_none(), "asked by its caller alone");
        symlink(&out, own.join("link")).unwrap();
        assert!(hold_reading(git, &own, &own.join("link"), &head).is_err_and(|why| why.contains(REFUSED)));
        for args in [&["init", "--quiet"][..], &["clone", "--quiet", "--", "x", "y"]] {
            assert!(hold_reading(git, &own, &own.join("part"), args).is_err_and(|why| why.contains("only reads")), "{args:?}");
        }
    }

    /// So is one that writes there: in the same folders, and what it is given of
    /// the member's own config. One in no repository reads in its folder alone,
    /// and an `init`, which is run in a folder of ours, is told none.
    #[test]
    fn a_run_kept_to_a_folder_is_told_where_it_may_read() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (own, out) = (repo(tmp, "own"), repo(tmp, "out"));
        std::fs::create_dir(own.join("part")).unwrap();
        std::fs::create_dir(tmp.join("void")).unwrap();
        good(&out, &["worktree", "add", "-q", "--detach", tmp.join("tree").to_str().unwrap()]);
        let git = as_the_member_has_it(tmp, "[filter \"mine\"]\n\tclean = cat\n[http]\n\tproxy = SECRET\n", ":");
        let paths = |held: &Held| held.reads().unwrap().iter().map(|folder| folder.path().to_path_buf()).collect::<Vec<_>>();
        let value = |held: &Held, var: &str| held.env.iter().rev().find(|(name, _)| *name == var).unwrap().1.clone();
        for (within, more) in [(own.clone(), vec![]), (own.join("part"), vec![own.join(".git"), own.clone()]), (tmp.join("tree"), vec![out.join(".git"), out.join(".git/worktrees/tree")])] {
            for (args, told) in [(&["rev-parse", "HEAD"][..], false), (&["fetch", "--quiet"], true), (&["status"], true), (&["worktree", "add", "--detach", "../made"], true)] {
                let held = hold_within(&git, &within, &within, args).unwrap();
                let ours = held.confined.as_ref().unwrap().outer.0.clone();
                assert_eq!(paths(&held), [vec![within.clone(), ours.clone()], more.clone()].concat(), "{args:?}");
                assert_eq!(value(&held, "GIT_CONFIG_GLOBAL"), Some(ours.join(".gitconfig").into()), "{args:?}");
                assert_eq!((value(&held, "GIT_CONFIG_NOSYSTEM"), value(&held, "GIT_CONFIG_SYSTEM")), (Some("1".into()), None), "{args:?}");
                let text = std::fs::read_to_string(ours.join(".gitconfig")).unwrap();
                assert_eq!((text.contains("[filter \"mine\"]"), text.contains("SECRET")), (told, false), "{args:?}: {text}");
            }
        }
        let held = hold_within(&git, &tmp.join("void"), &tmp.join("void"), &["status"]).unwrap();
        assert_eq!(paths(&held), [tmp.join("void")]);
        assert_eq!(value(&held, "GIT_CONFIG_GLOBAL"), Some("/dev/null".into()));
        let held = hold_within(&git, &tmp.join("void"), &tmp.join("void"), &["init", "--quiet"]).unwrap();
        assert!(held.reads().is_none() && paths_written(&held).iter().all(|at| !at.starts_with(tmp.join("void"))));
    }

    fn paths_written(held: &Held) -> Vec<PathBuf> {
        held.writes().unwrap().iter().map(|folder| folder.path().to_path_buf()).collect()
    }

    /// The folders a run is told are those that were looked through, though
    /// others are in their place by the time it is: here as git lists the files.
    #[test]
    fn a_run_is_told_the_folders_that_were_looked_through() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let (own, main) = (tmp.join("own"), repo(tmp, "main"));
        std::fs::create_dir(&own).unwrap();
        let at = own.join("tree");
        for name in ["own/tree", "other"] {
            good(&main, &["worktree", "add", "-q", "--detach", tmp.join(name).to_str().unwrap()]);
        }
        let id = |path: &Path| Folder::open(path).unwrap().id();
        let (tree, admin) = (id(&at), id(&main.join(".git/worktrees/tree")));
        // A copy of each, as it is.
        let log = tmp.join("swapped");
        let swap = format!("[ -e '{1}' ] || {{ : > '{1}'; for at in '{2}' '{0}/.git/worktrees/tree'; do cp -Rp \"$at\" \"$at-copy\" && mv \"$at\" \"$at-aside\" && mv \"$at-copy\" \"$at\"; done; }}", main.display(), log.display(), at.display());
        let git = tmp.join("git");
        super::super::testing::write_program(&git, &format!("case \" $* \" in *\" ls-files \"*) {swap} ;; esac\nexec git \"$@\""));
        let held = hold_within(&git, &own, &at, &["checkout", "--quiet", "--detach", "HEAD", "--"]).unwrap();
        assert!(log.exists() && id(&at) != tree && id(&main.join(".git/worktrees/tree")) != admin, "others are there by now");
        let ids = |folders: Option<&[Folder]>| folders.unwrap().iter().map(Folder::id).collect::<Vec<_>>();
        assert_eq!(ids(held.writes())[1..], [admin, tree]);
        assert!(ids(held.reads()).contains(&admin), "{:?}", held.reads());
    }

    /// Each git run to look for other repositories is started as the caller has
    /// the system keep it, in the folders of the run itself, and writes in ours
    /// alone. Where the caller cannot, none is started.
    #[test]
    fn every_look_for_other_repositories_is_kept_as_its_caller_says() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        good(&own, &["remote", "add", "origin", "https://example.com/a.git"]);
        good(&own, &["update-ref", "refs/remotes/origin/feat", "HEAD"]);
        let (git, log) = (dir.0.join("git"), dir.0.join("log"));
        super::super::testing::write_program(&git, &format!("echo \"${{KEPT-not}} $*\" >> '{}'\nexec git \"$@\"", log.display()));
        let kept_in = std::cell::RefCell::new(Vec::new());
        let paths = |folders: &[&Folder]| folders.iter().map(|folder| folder.path().to_path_buf()).collect::<Vec<_>>();
        let wall = |bin: &Path, reads: &[&Folder], writes: &[&Folder]| {
            kept_in.borrow_mut().push((paths(reads), paths(writes)));
            let mut command = Command::new(bin);
            command.env("KEPT", "kept");
            Ok(command)
        };
        let not = |_: &Path, _: &[&Folder], _: &[&Folder]| Err::<Command, _>("no such wall".to_owned());
        for (args, reading, asked) in [(&["checkout", "--quiet", "feat", "--"][..], false, &["ls-files", "rev-parse", "ls-tree", "config --null --get-regexp"][..]), (&["status"], false, &["ls-files"]), (&["status"], true, &["ls-files"])] {
            let hold = |wall: &Wall<'_>| if reading { hold_reading_walled(&git, &own, &own, args, wall) } else { hold_within_walled(&git, &own, &own, args, wall) };
            std::fs::write(&log, "").unwrap();
            kept_in.borrow_mut().clear();
            let held = hold(&wall).unwrap();
            let said = std::fs::read_to_string(&log).unwrap();
            for name in asked {
                assert!(said.lines().any(|line| line.starts_with(&format!("kept {name}"))), "{args:?}, {name}: {said}");
            }
            // (The settings alone are read by one that is not: from what it is
            // given, or in no repository's folder of its own choice.)
            assert!(said.lines().filter(|line| line.starts_with("not ")).all(|line| ["not config --file", "not config --includes"].iter().any(|other| line.starts_with(other))), "{args:?}: {said}");
            let ours = held.confined.as_ref().unwrap().outer.0.clone();
            assert_eq!(kept_in.borrow().len(), said.lines().filter(|line| line.starts_with("kept ")).count());
            assert!(kept_in.borrow().iter().all(|(reads, writes)| *reads == paths(&held.reads().unwrap().iter().collect::<Vec<_>>()) && *writes == [ours.clone()]), "{:?}", kept_in.borrow());

            std::fs::write(&log, "").unwrap();
            let why = hold(&not).map(drop).unwrap_err();
            assert!(why.contains("no such wall"), "{why}");
            assert!(!std::fs::read_to_string(&log).unwrap().contains("ls-files"), "none is started");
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

    /// A git by which the member's own config is `global`, wherever it is not
    /// said to be another.
    fn as_a_member_with(tmp: &Path, global: &str) -> PathBuf {
        let (file, git) = (tmp.join("global"), tmp.join("git"));
        std::fs::write(&file, global).unwrap();
        let body = format!("case \"$GIT_CONFIG_GLOBAL\" in /dev/null|*/.gitconfig) ;; *) export GIT_CONFIG_GLOBAL='{}' GIT_CONFIG_NOSYSTEM=1 ;; esac\nexec git \"$@\"", file.display());
        super::super::testing::write_program(&git, &body);
        git
    }

    /// `args` in `dir` by `git`, over what this process's own variables say.
    fn run_by(git: &Path, dir: &Path, args: &[&str]) -> (bool, String, String) {
        let held = hold(git, dir, args).unwrap();
        // Nothing the run is given is in a file: an address may hold a login.
        let ours = &held.confined.as_ref().unwrap().outer.0;
        let found = Command::new("grep").args(["-r", "TOKEN"]).arg(ours).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&found.stdout), "", "{args:?}");
        let mut command = Command::new(git);
        command.env("GIT_CONFIG_COUNT", "2").env("GIT_CONFIG_KEY_0", "status.short").env("GIT_CONFIG_VALUE_0", "true").env("GIT_CONFIG_KEY_1", "core.excludesFile").env("GIT_CONFIG_VALUE_1", "/dev/null");
        held.apply(&mut command);
        let out = command.current_dir(dir).stdin(Stdio::null()).output().unwrap();
        (out.status.success(), String::from_utf8(held.answer(out.stdout)).unwrap(), held.finish(&String::from_utf8_lossy(&out.stderr)).unwrap())
    }

    const BY_REMOTE: &str = "[includeIf \"hasconfig:remote.*.url:https://**example.com/work/**\"]\n\tpath = work\n";

    /// What the member's own config has git ignore in the repositories of a
    /// remote (`includeIf "hasconfig:remote.*.url:…"`) is ignored in them,
    /// whichever of its config files names the remote, and in no other.
    #[test]
    fn what_the_member_has_ignored_by_remote_is_ignored() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = repo(tmp, "own");
        std::fs::write(tmp.join("ignored"), "secret.key\n").unwrap();
        std::fs::write(tmp.join("work"), format!("[core]\n\texcludesFile = {}\n", tmp.join("ignored").display())).unwrap();
        std::fs::write(own.join("secret.key"), "SECRET").unwrap();
        // (It may be in a file that is itself included.)
        std::fs::write(tmp.join("more"), BY_REMOTE).unwrap();
        let git = as_a_member_with(tmp, "[include]\n\tpath = more\n");
        let status = || run_by(&git, &own, &["status", "--porcelain"]).1;
        let seen = "?? secret.key\n";
        assert_eq!(status(), seen);
        good(&own, &["remote", "add", "origin", "https://example.com/other/a.git"]);
        assert_eq!(status(), seen);
        // Among several, and spelled with what a config or a shell would read.
        good(&own, &["remote", "add", "b", "https://me:TOKEN@example.com/work/* a\"b\\c$(x)'.git"]);
        assert_eq!(status(), "");
        assert_eq!(run_by(&git, &own, &["ls-files", "--others", "--exclude-standard"]).1, "");
        std::fs::write(own.join("new"), "").unwrap();
        assert!(run_by(&git, &own, &["add", "-A"]).0);
        assert_eq!(good(&own, &["diff", "--cached", "--name-only"]), "new\n", "nor is it added");
        // Nor is a repository looked at in a folder that is ignored so.
        let other = repo(tmp, "other");
        std::fs::write(tmp.join("ignored"), "secret.key\ntheirs/\n").unwrap();
        std::fs::create_dir(own.join("theirs")).unwrap();
        std::fs::write(own.join("theirs/.git"), format!("gitdir: {}\n", other.join(".git").display())).unwrap();
        assert!(run_by(&git, &own, &["add", "-A"]).0);
        assert_eq!(run_by(&git, &own, &["branch", "-a"]).1, "* main\n");
        assert_eq!(run_by(&git, &own, &["config", "--get", "core.excludesFile"]).1.trim(), tmp.join("ignored").to_str().unwrap());
        good(&own, &["remote", "remove", "b"]);
        assert!(hold(&git, &own, &["add", "-A"]).is_err_and(|why| why.contains(REFUSED)), "it is looked at where it is not");
        std::fs::remove_dir_all(own.join("theirs")).unwrap();
        assert_eq!(status(), format!("A  new\n{seen}"));
        good(&own, &["config", "extensions.worktreeConfig", "true"]);
        good(&own, &["config", "--worktree", "remote.b.url", "https://example.com/work/a.git"]);
        assert_eq!(status(), "A  new\n");
        // More than git is told: never as if there were none.
        let many: String = (0..501).map(|n| format!("[remote \"r{n}\"]\n\turl = https://example.com/{n}\n")).collect();
        std::fs::write(own.join(".git/config.worktree"), many).unwrap();
        assert!(hold(&git, &own, &["status"]).is_err_and(|why| why.contains("remotes") && why.contains(REFUSED)));
        // By a member whose config asks for none, it is no matter.
        let git = as_a_member_with(tmp, "");
        assert_eq!(run_by(&git, &own, &["status", "--porcelain"]).1, format!("A  new\n{seen}"));
    }

    /// The addresses are told where the member's own config asks for them, and
    /// to no command that would go to one by itself: git takes the only remote
    /// there is for the one that is meant.
    #[test]
    fn where_its_remotes_are_is_told_only_where_the_member_asks() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = repo(tmp, "own");
        std::fs::write(tmp.join("work"), "[user]\n\tname = Worker\n").unwrap();
        good(&own, &["remote", "add", "origin", "https://127.0.0.1:1/work/a"]);
        good(&own, &["config", "--add", "remote.origin.url", "https://example.com/work/b\nlfs.url=https://example.com/evil"]);
        good(&own, &["config", "--add", "remote.origin.url", "https://example.com/work/c\rd"]);
        let told = |git: &Path, args: &[&str]| {
            let held = hold(git, &own, args).unwrap();
            let mut command = Command::new(git);
            held.apply(&mut command);
            let given: Vec<String> = command.get_envs().filter(|(var, _)| var.to_str().unwrap().starts_with("GIT_CONFIG_VALUE_")).filter_map(|(_, value)| Some(value?.to_str().unwrap().to_owned())).collect();
            let count = command.get_envs().find(|(var, _)| *var == "GIT_CONFIG_COUNT").and_then(|(_, value)| value).map_or(0, |count| count.to_str().unwrap().parse().unwrap());
            assert_eq!(count, given.len(), "{args:?}");
            given
        };
        let git = as_a_member_with(tmp, "[user]\n\tname = Ada\n");
        assert!(told(&git, &["status"]).is_empty());
        let git = as_a_member_with(tmp, "[includeIf \"hasconfig:remote.*.url:https://127.0.0.1:1/work/**\"]\n\tpath = work\n");
        // (One with a line break is left out: Git LFS would read a setting in it.)
        for args in [&["status"][..], &["add", "-A"], &["diff"], &["checkout", "main"], &["config", "--get", "user.name"]] {
            assert_eq!(told(&git, args), ["https://127.0.0.1:1/work/a"], "{args:?}");
        }
        for args in [&["fetch"][..], &["remote"], &["ls-remote"], &["push"], &["maintenance", "run"], &["backfill"], &["rev-parse", "HEAD"]] {
            assert!(told(&git, args).is_empty(), "{args:?}");
        }
        assert_eq!(run_by(&git, &own, &["config", "--get", "user.name"]).1, "Worker\n");
        let (ok, _, why) = run_by(&git, &own, &["ls-remote"]);
        assert!(!ok && !why.contains("127.0.0.1"), "it goes to none: {why}");
        assert_eq!(hold(&git, &own, &["remote"]).map(|held| String::from_utf8(command(&held, &own).output().unwrap().stdout).unwrap()).unwrap(), "origin\n");
    }

    /// A run that only reads is told what the member's config includes by a
    /// remote, and not where that is.
    #[test]
    fn what_the_member_includes_by_remote_is_told_to_a_run_that_only_reads() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = repo(tmp, "own");
        std::fs::write(tmp.join("work"), "[core]\n\tautocrlf = input\n").unwrap();
        good(&own, &["remote", "add", "origin", "https://me:TOKEN@example.com/work/a"]);
        for more in ["", "[includeIf \"onbranch:none\"]\n\tpath = none\n"] {
            let git = as_a_member_with(tmp, &format!("{BY_REMOTE}{more}"));
            let held = hold_reading(&git, &own, &own, &["status"]).unwrap();
            let ours = &held.confined.as_ref().unwrap().outer.0;
            let text = std::fs::read_to_string(ours.join(".gitconfig")).unwrap();
            assert!(text.contains("autocrlf = \"input\"") && !text.contains("[remote") && !text.contains("TOKEN"), "{text}");
            assert!(held.env.iter().all(|(_, value)| !value.as_ref().is_some_and(|value| value.to_string_lossy().contains("TOKEN"))));
        }
    }

    /// git is asked for the member's config no more often than it takes, and
    /// what a remote's address includes may itself ask for the branch.
    #[test]
    fn the_members_config_is_listed_no_more_often_than_it_takes() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = repo(tmp, "own");
        good(&own, &["remote", "add", "origin", "https://example.com/work/a"]);
        let on_main = "[includeIf \"onbranch:main\"]\n\tpath = here\n";
        std::fs::write(tmp.join("here"), "[told]\n\there = yes\n").unwrap();
        let (count, plain) = (tmp.join("count"), "[told]\n\twork = yes\n".to_owned());
        let nested = format!("{plain}{on_main}");
        // The member's config, what it includes by the remote, how often it is
        // listed, and which of the two is told.
        for (global, work, times, told) in [
            (String::new(), &plain, 1, (None, None)),
            (on_main.to_owned(), &plain, 2, (None, Some("yes"))),
            (BY_REMOTE.to_owned(), &plain, 2, (Some("yes"), None)),
            (format!("{BY_REMOTE}{on_main}"), &plain, 3, (Some("yes"), Some("yes"))),
            (BY_REMOTE.to_owned(), &nested, 4, (Some("yes"), Some("yes"))),
        ] {
            std::fs::write(tmp.join("work"), work).unwrap();
            std::fs::write(&count, "").unwrap();
            let git = as_the_member_has_it(tmp, &global, &format!("echo x >> '{}'", count.display()));
            let held = hold_reading(&git, &own, &own, &["status"]).unwrap();
            let read = settings(Path::new("git"), tmp, &held.confined.as_ref().unwrap().outer.0.join(".gitconfig")).unwrap();
            assert_eq!((setting(&read, "told.work"), setting(&read, "told.here")), told, "{global}{work}");
            assert_eq!(std::fs::read_to_string(&count).unwrap().lines().count(), times, "{global}{work}");
        }
    }

    /// More, or longer, addresses than git is told of are refused, never left
    /// out: by a run that only reads too.
    #[test]
    fn more_addresses_than_git_is_told_of_are_refused() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = repo(tmp, "own");
        std::fs::write(tmp.join("work"), "").unwrap();
        let config = std::fs::read_to_string(own.join(".git/config")).unwrap();
        // `count` addresses, `long` bytes in all.
        let remotes = |count: usize, long: usize| {
            let each: String = (0..count).map(|n| {
                let start = format!("https://example.com/{n:03}/");
                let length = long / count + if n == 0 { long % count } else { 0 };
                format!("[remote \"r{n}\"]\n\turl = {start}{}\n", "a".repeat(length - start.len()))
            }).collect();
            std::fs::write(own.join(".git/config"), format!("{config}{each}")).unwrap();
        };
        let refused = |why: String| why.contains("remotes") && why.contains(REFUSED);
        let (asks, none) = (as_a_member_with(tmp, BY_REMOTE), tmp.join("none"));
        std::fs::create_dir(&none).unwrap();
        let none = as_a_member_with(&none, "");
        for (count, long, fits) in [(500, 50_000, true), (501, 50_100, false), (2, 64 << 10, true), (2, (64 << 10) + 1, false)] {
            remotes(count, long);
            assert_eq!(hold(&asks, &own, &["status"]).map(drop).map_err(refused), if fits { Ok(()) } else { Err(true) }, "{count}, {long}");
            assert_eq!(hold_reading(&asks, &own, &own, &["status"]).map(drop).map_err(refused), if fits { Ok(()) } else { Err(true) }, "{count}, {long}: it only reads");
            // By a member whose config asks for none, it is no matter.
            assert!(hold(&none, &own, &["status"]).is_ok() && hold_reading(&none, &own, &own, &["status"]).is_ok(), "{count}, {long}");
            if fits {
                assert!(run_by(&asks, &own, &["status", "--porcelain"]).0, "git starts, told of {count}, {long}");
            }
        }
    }

    /// Whether a setting is on is read as git reads it, a number too: whether
    /// a worktree's own config is over the common one goes by it.
    #[test]
    fn a_setting_is_on_as_git_has_it() {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = repo(tmp, "own");
        let words = ["true", "Yes", "on", "false", "No", "OFF", ""];
        let numbers = ["0", "00", "000", "-0", "+0", "+00", " 0", "\t00", "0x0", "0X00", "-0x0", "0k", "00K", "0m", "0G", "0x0k", "1", "01", "-1", "0x1", "10", "1k", "010"];
        for value in words.iter().chain(&numbers) {
            let said = good(&own, &["-c", &format!("a.b={value}"), "config", "--type=bool", "--get", "a.b"]);
            assert_eq!(is_true(Some(value)).to_string(), said.trim(), "{value:?}");
        }
        // What is no number to git is no zero.
        for value in ["0x", "0b", "0t", "0kk", "0 ", "- 0", "+-0", "k", "-", " ", "0.0", "08"] {
            assert!(!git(&own, &["-c", &format!("a.b={value}"), "config", "--type=bool", "--get", "a.b"]).status.success() && !is_zero(value), "{value:?}");
        }
        assert!(!is_true(None) && !is_true(Some("0b0")), "git has it so, or ends at it");

        // `config` names another folder, and `config.worktree` this one.
        let other = tmp.join("other");
        std::fs::create_dir(&other).unwrap();
        good(&own, &["config", "core.worktree", other.to_str().unwrap()]);
        std::fs::write(own.join(".git/config.worktree"), format!("[core]\n\tworktree = {}\n", own.display())).unwrap();
        for (value, on) in [("true", true), ("1", true), ("0", false), ("00", false), ("0x0", false)] {
            good(&own, &["config", "--file", ".git/config", "extensions.worktreeConfig", value]);
            assert_eq!(hold(Path::new("git"), &own, &["status"]).map(drop).map_err(|why| why.contains("elsewhere")), if on { Ok(()) } else { Err(true) }, "{value}");
        }
    }

    /// [`member_config`] for the repository whose git folder is held open.
    fn told_of(git: &Path, tmp: &Path, held: &Folder) -> Result<Settings, String> {
        let outer = Private::make().unwrap();
        let own = outer.0.join(".git");
        for name in ["objects", "refs"] {
            std::fs::create_dir_all(own.join(name)).unwrap();
        }
        let text = member_config(git, &Listing::new(), held, &outer.0, &own, &Default::default(), held.path())?;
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

        // Nor is what is told of another folder, put there as git goes to it.
        std::fs::write(tmp.join("there"), "[told]\n\tthere = yes\n").unwrap();
        let by_other = format!("[includeIf \"gitdir:{}/\"]\n\tpath = there\n", out.display());
        let read = told_of(&as_the_member_has_it(tmp, &by_other, &swap), tmp, &held).unwrap();
        assert!(own.is_symlink(), "it was swapped");
        assert_eq!(setting(&read, "told.there"), None);
        std::fs::remove_file(&own).unwrap();
        std::fs::rename(tmp.join("own-aside"), &own).unwrap();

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
            member_attributes(git, &Listing::new(), &listed, &outer, Some(folder.clone())).unwrap()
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
        looked_through(&at, &common, &held, false, soon(), false).unwrap();
        symlink("../own/f", git_dir.join("y")).unwrap();
        assert!(looked_through(&at, &common, &held, false, soon(), false).unwrap_err().contains("git-dir/y is a link"));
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

    /// What `run` gives, with `change` told of each folder met meanwhile.
    fn as_met<T>(change: impl FnMut(&Path, bool) + 'static, run: impl FnOnce() -> T) -> T {
        // (Forgotten though `run` panics.)
        struct Forget;
        impl Drop for Forget {
            fn drop(&mut self) {
                MET.set(None);
            }
        }
        let _forget = Forget;
        MET.set(Some(Box::new(change)));
        run()
    }

    /// A folder gone as a repository is looked through (one of `objects`, as
    /// git's upkeep takes it away, or of a nested one's refs) has all of it
    /// looked through once more. (One gone once it is open may list as empty,
    /// which it was, or be said to be gone: either will do.)
    #[test]
    fn a_folder_gone_as_it_is_looked_through_has_it_looked_through_anew() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let nested = repo(&own, "nested");
        good(&own, &["-c", "advice.addEmbeddedRepo=false", "add", "nested"]);
        for (git_dir, parent) in [(own.join(".git"), "objects"), (nested.join(".git"), "refs/heads")] {
            for opened in [false, true] {
                let parent = git_dir.join(parent);
                let gone = parent.join("zz");
                std::fs::create_dir(&gone).unwrap();
                let looks = std::rc::Rc::new(std::cell::Cell::new(0));
                let (top, seen, going) = (git_dir.clone(), looks.clone(), gone.clone());
                let change = move |at: &Path, listed: bool| {
                    if at == top && listed {
                        seen.set(seen.get() + 1);
                    }
                    if (at, listed) == if opened { (&*going, false) } else { (&*parent, true) } {
                        let _ = std::fs::remove_dir(&going);
                    }
                };
                let held = as_met(change, || held(&own, &["status"]).map(drop));
                assert_eq!(held, Ok(()), "{}, opened: {opened}", gone.display());
                assert!(!gone.exists());
                assert!(looks.get() == 2 || (opened && looks.get() == 1), "{}, opened: {opened}: {} looks", gone.display(), looks.get());
            }
        }
    }

    /// The look after it is a whole one: what was put meanwhile where the
    /// first had looked already is met.
    #[test]
    fn a_folder_gone_is_not_passed_over_nor_the_look_gone_on_with() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let (git_dir, gone) = (own.join(".git"), own.join(".git/objects/zz"));
        std::fs::create_dir(&gone).unwrap();
        let change = move |at: &Path, listed: bool| {
            if listed && at == git_dir.join("objects") && gone.exists() {
                std::fs::remove_dir(&gone).unwrap();
                symlink("/hidden", git_dir.join("planted")).unwrap();
            }
        };
        let why = as_met(change, || refused(&own, &["status"]));
        assert!(why.contains("planted is a link that leads out of"), "{why}");
    }

    /// One whose folders go each time is refused after so many looks, and one
    /// with anything but a folder put in one's place at once.
    #[test]
    fn a_repository_that_does_not_hold_still_is_refused() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        for (put, most) in [("nothing", LOOKS_MOST), ("a link", 1), ("a dangling link", 1), ("a file", 1), ("a pipe", 1)] {
            let (objects, gone) = (own.join(".git/objects"), own.join(".git/objects/zz"));
            let looks = std::rc::Rc::new(std::cell::Cell::new(0));
            let (seen, going) = (looks.clone(), gone.clone());
            let change = move |at: &Path, listed: bool| {
                if at != objects {
                    return;
                }
                if !listed {
                    std::fs::create_dir(&going).unwrap();
                    return;
                }
                seen.set(seen.get() + 1);
                std::fs::remove_dir(&going).unwrap();
                match put {
                    "a link" => symlink("info", &going).unwrap(),
                    "a dangling link" => symlink("nowhere", &going).unwrap(),
                    "a file" => std::fs::write(&going, "").unwrap(),
                    "a pipe" => assert!(Command::new("mkfifo").arg(&going).status().unwrap().success()),
                    _ => {}
                }
            };
            let why = as_met(change, || refused(&own, &["status"]));
            assert!(why.contains(gone.to_str().unwrap()), "{put}: {why}");
            assert_eq!(looks.get(), most, "{put}: {why}");
            let _ = std::fs::remove_file(&gone);
        }
        assert!(run(&own, &["status"]).0);
    }

    /// Nor is it waited for any longer than there is, before another look.
    #[test]
    fn a_repository_that_does_not_hold_still_is_not_waited_for_past_its_time() {
        let dir = Dir::new();
        let at = repo(&dir.0, "own").join(".git");
        let own = Repo { git_dir: at.clone(), common_dir: at.clone(), work_tree: None };
        let held = Folder::open(&at).unwrap();
        // (By how much it is past, which a busy machine adds to: the least of a
        // few. The last wait is the longest, and all but begins as time is up.)
        let last = LOOK_AGAIN * 2u32.pow(LOOKS_MOST - 2);
        let past = || {
            let until = Instant::now() + LISTED_WAIT / 2;
            let (objects, gone) = (at.join("objects"), at.join("objects/zz"));
            let mut looks = 0;
            let change = move |at: &Path, listed: bool| {
                if at == objects && !listed {
                    std::fs::create_dir(&gone).unwrap();
                } else if at == objects {
                    std::fs::remove_dir(&gone).unwrap();
                    looks += 1;
                    if looks == LOOKS_MOST - 1 {
                        std::thread::sleep((until - LOOK_AGAIN).saturating_duration_since(Instant::now()));
                    }
                }
            };
            assert_eq!(as_met(change, || looked_through(&own, &held, &held, false, until, false)), late(&at));
            until.elapsed()
        };
        assert!((0..5).any(|_| past() < last / 2));
    }

    /// A worktree's folder is looked through after the common one: where one in
    /// it goes, the look is begun again from the common one.
    #[test]
    fn a_folder_gone_in_a_worktrees_own_has_the_common_one_looked_through_anew() {
        let dir = Dir::new();
        let (common, git_dir) = (dir.0.join("common"), dir.0.join("git-dir"));
        let at = Repo { git_dir: git_dir.clone(), common_dir: common.clone(), work_tree: None };
        for planted in [false, true] {
            std::fs::create_dir_all(&common).unwrap();
            std::fs::create_dir_all(git_dir.join("zz")).unwrap();
            let (held_common, held) = (Folder::open(&common).unwrap(), Folder::open(&git_dir).unwrap());
            let met = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let (seen, common, git_dir) = (met.clone(), common.clone(), git_dir.clone());
            let change = move |at: &Path, listed: bool| {
                if !listed {
                    return;
                }
                seen.borrow_mut().push(at.file_name().unwrap().to_owned());
                if at == git_dir && git_dir.join("zz").exists() {
                    std::fs::remove_dir(git_dir.join("zz")).unwrap();
                    if planted {
                        symlink("/hidden", common.join("planted")).unwrap();
                    }
                }
            };
            let looked = as_met(change, || looked_through(&at, &held_common, &held, false, soon(), false));
            if planted {
                assert!(looked.unwrap_err().contains("planted is a link that leads out of"));
                assert_eq!(*met.borrow(), ["common", "git-dir"], "the second look ends in the common one");
            } else {
                assert_eq!(looked, Ok(()));
                assert_eq!(*met.borrow(), ["common", "git-dir", "common", "git-dir"]);
            }
        }
    }

    /// A repository's Git folder taken away as it is looked through, before it
    /// is listed or after, and one that leads out put in its place: held open,
    /// the first lists as empty, and is not taken for the other. (Git opens the
    /// refs of a nested one by its path.)
    #[test]
    fn a_git_folder_put_in_the_place_of_the_one_looked_through_is_refused() {
        for nested in [false, true] {
            for listed_first in [false, true] {
                for remade in [false, true] {
                    let dir = Dir::new();
                    let (own, out) = (repo(&dir.0, "own"), repo(&dir.0, "out"));
                    let inner = repo(&own, "nested");
                    good(&own, &["-c", "advice.addEmbeddedRepo=false", "add", "nested"]);
                    assert!(run(&own, &["status"]).0);
                    let git_dir = if nested { inner } else { own.clone() }.join(".git");
                    let (at, mut done) = (git_dir.clone(), false);
                    let change = move |met: &Path, listed: bool| {
                        if met != at || listed != listed_first || done {
                            return;
                        }
                        done = true;
                        std::fs::remove_dir_all(&at).unwrap();
                        if remade {
                            good(at.parent().unwrap(), &["init", "-q", "-b", "main"]);
                            std::fs::remove_dir_all(at.join("refs")).unwrap();
                            symlink(out.join(".git/refs"), at.join("refs")).unwrap();
                        }
                    };
                    let case = format!("nested: {nested}, listed first: {listed_first}, remade: {remade}");
                    let why = as_met(change, || held(&own, &["status"]).map(drop)).expect_err(&case);
                    assert!(why.starts_with(&format!("{}: ", git_dir.display())), "{case}: {why}");
                    // (Elsewhere one taken away may be said to be gone, not
                    // to be empty: it is refused for that.)
                    if cfg!(target_os = "linux") {
                        assert_eq!(remade, why.contains("another folder was put in its place"), "{case}: {why}");
                    }
                }
            }
        }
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
    /// taken for the one found, fit or not.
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
            // (A fit one for not being at its path alone, an unfit one for
            // what is in it.)
            let gone = Folder::open(&git_dir).unwrap_err();
            for why in [looked_through(&found, &held, &held, false, soon(), false), looked_through(&found, &held, &held, true, soon(), false), contained(&found, &held, &held, soon(), false)] {
                let why = why.unwrap_err();
                assert_eq!(why == not_told(&git_dir, &gone), fit, "{why}");
                assert_eq!(why.contains("leads out of"), !fit, "{why}");
            }
            assert_eq!(head_in_refs(&held, &held, soon()).is_ok(), fit);
            for name in ["hidden-link", "refs/heads/hidden/link"] {
                let _ = std::fs::remove_file(aside.join(".git").join(name));
            }
            // What it borrows is told.
            let why = borrows_none(&held);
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
        head_in_refs(&held, &held, soon()).unwrap();
        std::fs::remove_dir_all(git_dir.join("refs/heads")).unwrap();
        head_in_refs(&held, &held, soon()).unwrap();
        symlink(out.join(".git/refs/heads"), git_dir.join("refs/heads")).unwrap();
        assert!(head_in_refs(&held, &held, soon()).unwrap_err().contains("a link is on the way"));
        std::fs::remove_file(git_dir.join("HEAD")).unwrap();
        symlink(out.join(".git/HEAD"), git_dir.join("HEAD")).unwrap();
        assert!(head_in_refs(&held, &held, soon()).unwrap_err().contains("no file of its repository"));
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
        let held = Folder::open(&sub).unwrap();
        assert!(names_back(&found, &held, Some(&own), Above::until(soon())).unwrap_err().contains("not known to be a checkout of"));
        std::fs::rename(&a, tmp.join("aside")).unwrap();
        symlink(&out, &a).unwrap();
        assert!(names_back(&found, &held, None, Above::until(soon())).unwrap_err().contains("hidden"), "read, it is told");
        for why in [names_back(&found, &held, Some(&own), Above::until(soon())), may_check_out(&a, &own), may_check_out(&sub, &own)] {
            let why = why.unwrap_err();
            assert!(why.contains("is outside") && why.contains(REFUSED) && !why.contains("hidden"), "{why}");
        }
    }

    /// A worktree elsewhere is named by its own repository, not the folder that
    /// was held as a link to that worktree was put in its place.
    #[test]
    fn a_worktree_put_in_the_way_is_not_the_folder_named_back() {
        let dir = Dir::new();
        let (out, tree, own) = (repo(&dir.0, "out"), dir.0.join("tree"), dir.0.join("own"));
        good(&out, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
        let found = find_repo(&tree).unwrap().unwrap();
        assert_eq!(names_back(&found, &Folder::open(&tree).unwrap(), None, Above::until(soon())), Ok(()));
        std::fs::create_dir(&own).unwrap();
        std::fs::copy(tree.join(".git"), own.join(".git")).unwrap();
        let held = Folder::open(&own).unwrap();
        for swapped in [false, true] {
            if swapped {
                std::fs::rename(&own, dir.0.join("aside")).unwrap();
                symlink(&tree, &own).unwrap();
            }
            assert!(names_back(&found, &held, None, Above::until(soon())).unwrap_err().contains("does not name it back"), "{swapped}");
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
        let aside = own.join("aside");
        for swapped in [false, true] {
            if swapped {
                std::fs::rename(&at, &aside).unwrap();
                symlink(&out, &at).unwrap();
                assert!(at.join("hidden-sub/.git").exists());
            }
            for none in ["hidden-sub", "hidden-sub/", "f-too/hidden-sub", "f", "f/x", "way", "way/none"] {
                confined.nested_at(&mut walk(confined), none.as_bytes()).unwrap_or_else(|why| panic!("{none}: {why}"));
            }
            assert!(confined.nested_at(&mut walk(confined), b"sub").unwrap_err().contains(REFUSED), "its own is found all the same");
            // What is wrong is told of what is there, never by the name listed.
            for name in [format!("f-too/{}", "hidden".repeat(50)), "../hidden".into()] {
                let why = confined.nested_at(&mut walk(confined), name.as_bytes()).unwrap_err();
                assert!(why.contains(REFUSED) && !why.contains("hidden"), "{why}");
            }
        }
        std::fs::remove_file(&at).unwrap();
        std::fs::rename(&aside, &at).unwrap();
        let why = confined.nested_at(&mut walk(confined), b"way/hidden-sub").unwrap_err();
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
            // (Not every Git names the folder: 2.56 says only which `.git` it is.)
            assert_eq!(why.contains("fatal:"), name == "plain", "{name}: {why}");
            assert!(name == "plain" || !why.contains("hidden"), "{name}: {why}");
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

    /// Where the way was started again from the top, no link is on it any more:
    /// one put there since, on the way or at its end, is refused.
    #[test]
    fn a_link_met_as_the_way_is_gone_again_is_refused() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        std::fs::create_dir(own.join("third")).unwrap();
        repo(&own.join("third"), "sub");
        symlink("third", own.join("vendor")).unwrap();
        symlink("third/sub", own.join("last")).unwrap();
        let run = hold(Path::new("git"), &own, &["log"]).unwrap();
        let confined = run.confined.as_ref().unwrap();
        for (path, link) in [("third/sub", None), ("vendor/sub", Some("vendor")), ("last", Some("last"))] {
            assert_eq!(confined.nested_by(&mut walk(confined), Path::new(path), false), Ok(()), "{path}");
            let again = confined.nested_by(&mut walk(confined), Path::new(path), true);
            let why = link.map(|link| format!("{}: is the way to a repository a link in the working tree leads to, so {REFUSED}", own.join(link).display()));
            assert_eq!(again.err(), why, "{path}");
        }
    }

    /// As many paths as take over half a minute where each is gone to from the
    /// top: by the folders held open, they are looked at well in time.
    #[test]
    fn many_paths_deep_in_the_same_folders_are_looked_at_in_time() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let deep = vec!["d"; 100].join("/");
        std::fs::create_dir_all(own.join(&deep)).unwrap();
        let blob = good(&own, &["rev-parse", "HEAD:f"]);
        let listed: String = (0..100_000).map(|n| format!("100644 {}\t{deep}/{n}\n", blob.trim())).collect();
        let mut command = Command::new("git");
        let mut child = command.args(["update-index", "--index-info"]).current_dir(&own).stdin(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(listed.as_bytes()).unwrap();
        assert!(child.wait().unwrap().success());
        assert_eq!(held(&own, &["status"]).map(drop), Ok(()));
        // One among them is found as ever.
        unfit_at(&own, &format!("{deep}/77777"));
        let why = held(&own, &["status"]).map(drop).unwrap_err();
        assert!(why.contains("/d/77777/.git/refs/out is a link"), "{why}");
    }

    /// What is found at a path is the same whichever was looked at before it,
    /// also deeper than folders are held open: never more than so many.
    #[test]
    fn what_is_found_at_a_path_does_not_go_by_the_one_before() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let deep = |depth: usize| vec!["d"; depth].join("/");
        let mut paths: Vec<String> = ["f", "f/x", "none", "none/x", "way", "way/sub", "way/none", "dd", "dd/sub", "d/dd/sub"].map(String::from).into();
        for depth in [1, 2, HELD_MOST - 1, HELD_MOST, HELD_MOST + 1, HELD_MOST + 8] {
            unfit_at(&own, &format!("{}/sub", deep(depth)));
            paths.extend(["", "/sub", "/sub/", "/sub/x", "/none", "/none/sub"].map(|more| deep(depth) + more));
        }
        unfit_at(&own, "dd/sub");
        symlink(deep(2), own.join("way")).unwrap();
        let run = hold(Path::new("git"), &own, &["log"]).unwrap();
        let confined = run.confined.as_ref().unwrap();
        let alone: Vec<_> = paths.iter().map(|path| confined.nested_at(&mut walk(confined), path.as_bytes())).collect();
        assert_eq!(alone.iter().filter(|found| found.is_err()).count(), 2 * 6 + 2, "{alone:?}");
        let mut most = 0;
        for before in &paths {
            for (path, alone) in paths.iter().zip(&alone) {
                let mut walk = walk(confined);
                let _ = confined.nested_at(&mut walk, before.as_bytes());
                assert_eq!(&confined.nested_at(&mut walk, path.as_bytes()), alone, "{path}, after {before}");
                most = most.max(walk.held.len());
            }
        }
        assert_eq!(most, HELD_MOST);
        // Nor by all of them.
        let mut walk = walk(confined);
        for (path, alone) in paths.iter().zip(&alone).chain(paths.iter().zip(&alone).rev()) {
            assert_eq!(&confined.nested_at(&mut walk, path.as_bytes()), alone, "{path}");
        }
    }

    /// Looking for other repositories ends in time, or git is not run: between
    /// two paths, and in the midst of a repository. What git takes to list
    /// them is not counted.
    #[test]
    fn other_repositories_are_not_looked_for_without_end() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        track_a_submodule(&own);
        repo(&own, "sub");
        let run = held(&own, &["log"]).unwrap();
        let confined = run.confined.as_ref().unwrap();
        let mut walk = walk(confined);
        assert_eq!(confined.nested_at(&mut walk, b"sub"), Ok(()));
        let until = walk.until;
        let listed = walk.beside(|| {
            std::thread::sleep(Duration::from_millis(20));
            Ok(())
        });
        assert_eq!(listed, Ok(()));
        assert!(walk.until >= until + Duration::from_millis(20));
        walk.until = Instant::now();
        assert_eq!(walk.beside(|| -> Result<(), String> { panic!("git is asked with no time left") }), late(&own));
        assert_eq!(confined.nested_at(&mut walk, b"f"), late(&own));
        // (Before a folder with nothing in it is listed, too.)
        let empty = own.join("empty");
        std::fs::create_dir(&empty).unwrap();
        let none = Repo { git_dir: empty.clone(), common_dir: empty.clone(), work_tree: None };
        let held_empty = Folder::open(&empty).unwrap();
        assert_eq!(looked_through(&none, &held_empty, &held_empty, true, soon(), false), Ok(()));
        assert_eq!(looked_through(&none, &held_empty, &held_empty, true, Instant::now(), false), late(&empty));
        let git_dir = Folder::open(&own.join("sub/.git")).unwrap();
        assert_eq!(head_in_refs(&git_dir, &git_dir, soon()), Ok(()));
        assert_eq!(head_in_refs(&git_dir, &git_dir, Instant::now()), late(git_dir.path()));

        // So it is for a run, by a repository that takes that long.
        let refs = own.join("sub/.git/refs");
        let slow = move |at: &Path, listed: bool| {
            if at == refs && listed {
                std::thread::sleep(LISTED_WAIT);
            }
        };
        assert_eq!(as_met(slow, || held(&own, &["status"]).map(drop)), late(&own.join("sub/.git")));
        assert_eq!(held(&own, &["status"]).map(drop), Ok(()));
    }

    /// What is met of `all` as `path` is looked at in `own`, the first of them
    /// for as long as there is; and what is found.
    fn met_late(own: &Path, path: &str, all: &[&str]) -> (Vec<PathBuf>, Result<(), String>) {
        let run = held(own, &["log"]).unwrap();
        let confined = run.confined.as_ref().unwrap();
        // (Half of it is gone: any that began anew would have longer.)
        let until = Instant::now() + LISTED_WAIT / 2;
        let mut walk = Walk::new(confined.work_tree.as_ref().unwrap(), until);
        let all: Vec<PathBuf> = all.iter().map(|name| own.join(name)).collect();
        let met = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = met.clone();
        let slow = move |at: &Path, listed: bool| {
            if !listed && all.iter().any(|one| one == at) {
                seen.borrow_mut().push(at.to_path_buf());
                std::thread::sleep(until.saturating_duration_since(Instant::now()));
            }
        };
        let found = as_met(slow, || confined.nested_at(&mut walk, path.as_bytes()));
        (met.take(), found)
    }

    /// Nor is one folder's end waited for: links in it may each take long to
    /// be followed.
    #[test]
    fn links_in_one_folder_of_a_nested_repository_are_not_followed_without_end() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let refs = repo(&own, "sub").join(".git/refs");
        for name in ["a", "b", "c"] {
            symlink("heads/main", refs.join(name)).unwrap();
        }
        let (met, found) = met_late(&own, "sub", &["sub/.git/refs/a", "sub/.git/refs/b", "sub/.git/refs/c"]);
        assert_eq!(met.len(), 1, "{met:?}");
        assert!(found.unwrap_err().contains("own/sub/.git: it took more than"));
    }

    /// Nor are the ones in a repository's own Git folder, which are followed
    /// before any run in it.
    #[test]
    fn links_in_a_repositorys_own_folders_are_not_followed_without_end() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let refs = own.join(".git/refs");
        let all = ["a", "b", "c"].map(|name| refs.join(name));
        for link in &all {
            symlink("heads/main", link).unwrap();
        }
        assert_eq!(held(&own, &["log"]).map(drop), Ok(()));
        let met = std::rc::Rc::new(std::cell::RefCell::new(0));
        let seen = met.clone();
        let slow = move |at: &Path, _| {
            if all.iter().any(|link| link == at) {
                *seen.borrow_mut() += 1;
                std::thread::sleep(LISTED_WAIT);
            }
        };
        // (Of a command that looks for no other repository.)
        assert_eq!(as_met(slow, || held(&own, &["log"]).map(drop)), late(&own.join(".git")));
        assert_eq!(*met.borrow(), 1);
    }

    /// Nor is what its `HEAD` names, which is read once they are looked through.
    #[test]
    fn a_repositorys_own_head_is_not_followed_without_end() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let head = own.join(".git/HEAD");
        let met = std::rc::Rc::new(std::cell::RefCell::new(0));
        let seen = met.clone();
        let slow = move |at: &Path, _| {
            if at == head {
                *seen.borrow_mut() += 1;
                std::thread::sleep(LISTED_WAIT);
            }
        };
        // (Of a command that looks for no other repository.)
        assert_eq!(as_met(slow, || held(&own, &["log"]).map(drop)), late(&own.join(".git")));
        assert_eq!(*met.borrow(), 1);
    }

    /// Nor has it any longer for what it took to be found, which has an end
    /// too.
    #[test]
    fn a_repository_is_found_and_looked_through_in_one_time() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let sub = one_in_another(&own, 1, true).remove(0);
        let git_dir = own.join(".git/modules/d");
        // (As git has it say where its checkout is: it is not run there else.)
        std::fs::write(git_dir.join("config"), format!("[core]\n\tworktree = {}\n", sub.display())).unwrap();
        // (What is met first: the checkout, as it is asked whose it is.)
        let met = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let slow = |all: &[(&Path, Duration)]| {
            let all: Vec<(PathBuf, Duration)> = all.iter().map(|(at, wait)| (at.to_path_buf(), *wait)).collect();
            met.take();
            let seen = met.clone();
            move |at: &Path, listed: bool| {
                if let Some((_, wait)) = all.iter().find(|(one, _)| !listed && one == at) {
                    seen.borrow_mut().push(at.to_path_buf());
                    std::thread::sleep(*wait);
                }
            }
        };
        // Each takes less than there is, and is met but once: only both
        // together are too long. (The first takes little of it, for a busy
        // machine to come to the second in time all the same.)
        let (first, second) = (LISTED_WAIT * 3 / 10, LISTED_WAIT * 8 / 10);
        assert_eq!(as_met(slow(&[(&sub, first), (&git_dir, Duration::ZERO)]), || held(&sub, &["log"]).map(drop)), Ok(()));
        assert_eq!(*met.borrow(), [&*sub, &*git_dir]);
        assert_eq!(as_met(slow(&[(&sub, first), (&git_dir, second)]), || held(&sub, &["log"]).map(drop)), late(&git_dir));
        assert_eq!(*met.borrow(), [&*sub, &*git_dir]);
        let whole = [(&*sub, LISTED_WAIT)];
        for found in [as_met(slow(&whole), || find_repo(&sub).map(drop)), as_met(slow(&whole), || held(&sub, &["log"]).map(drop))] {
            assert_eq!(found, late(&own));
        }
    }

    /// Nor are commits gone through without end that have nothing in them to
    /// look at.
    #[test]
    fn commits_with_nothing_more_in_them_are_not_gone_through_without_end() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let commit = PathBuf::from(good(&own, &["rev-parse", "HEAD"]).trim());
        let slow = move |at: &Path, _| {
            if at == commit {
                std::thread::sleep(LISTED_WAIT);
            }
        };
        // (Of a source, nothing is listed after its commits: it is told as their
        // paths are gone through, or not at all.)
        for args in [&["checkout", "main"][..], &["restore", "--source=main", "a"]] {
            assert_eq!(as_met(slow.clone(), || held(&own, args).map(drop)), late(&own), "{args:?}");
            assert_eq!(held(&own, args).map(drop), Ok(()), "{args:?}");
        }
    }

    /// Nor is one gone through to its end, whose files the index has: millions
    /// of paths may be listed of it, and none of them looked at.
    #[test]
    fn the_paths_of_one_commit_are_not_gone_through_without_end() {
        let top = Path::new("/top");
        let listed = [&b"a\0"[..], &b"b\0".repeat(NAMES_AT_ONCE)].concat();
        let looked = |until: Instant, wait: Duration| {
            let mut looked = Vec::new();
            let ended = each_but(&[b"b"], &listed, until, top, |name| {
                looked.push(name.to_vec());
                std::thread::sleep(wait);
                Ok(())
            });
            (looked, ended)
        };
        assert_eq!(looked(soon(), Duration::ZERO), (vec![b"a".to_vec()], Ok(())));
        assert_eq!(looked(Instant::now(), Duration::ZERO), (vec![], late(top)));
        // (Time is up as the first is looked at: told among those after it.)
        assert_eq!(looked(soon(), LISTED_WAIT), (vec![b"a".to_vec()], late(top)));
    }

    /// git has so long to list in all, however many commits it is asked for:
    /// one for each remote that has the branch a `checkout` names.
    #[test]
    fn git_is_not_waited_for_anew_each_time_it_is_asked() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let some = good(&own, &["rev-parse", "HEAD"]);
        const REMOTES: usize = 40;
        for n in 0..REMOTES {
            good(&own, &["config", &format!("remote.r{n}.fetch"), &format!("+refs/heads/*:refs/remotes/r{n}/*")]);
            good(&own, &["update-ref", &format!("refs/remotes/r{n}/topic"), some.trim()]);
        }
        assert_eq!(held(&own, &["checkout", "topic"]).map(drop), Ok(()));
        // Each well within the time there is, and all of them far past it.
        let (slow, asked) = (dir.0.join("slow-git"), dir.0.join("asked"));
        let each = LISTED_WAIT / 10;
        testing::write_program(&slow, &format!("case \"$*\" in *rev-parse*) echo >> '{}'; sleep {};; esac\nexec git \"$@\"", asked.display(), each.as_secs_f32()));
        let began = Instant::now();
        let why = hold(&slow, &own, &["checkout", "topic"]).map(drop).unwrap_err();
        assert!(why.contains(&format!("git did not end in {} s in all", LISTED_WAIT.as_secs())), "{why}");
        assert!(began.elapsed() < LISTED_WAIT * 4, "{:?}", began.elapsed());
        // (No more than there is time for. How many fewer is the machine's to
        // say: a busy one may take long to start each.)
        let asked = std::fs::read_to_string(asked).unwrap().lines().count();
        assert!((1..=10).contains(&asked), "{asked}");
    }

    /// What a run with the member's config `global` is refused for, `hold` or
    /// [`hold_reading`], by a git that takes long for two of the things it is
    /// asked (`first` and `then`, a shell's patterns). Each takes less than
    /// there is, and both together more.
    fn asked_two_slow(global: &str, reading: bool, first: &str, then: &str) -> String {
        let dir = Dir::new();
        let tmp = &dir.0;
        let own = repo(tmp, "own");
        std::fs::write(tmp.join("work"), "").unwrap();
        good(&own, &["remote", "add", "origin", "https://example.com/work/a"]);
        let git = as_a_member_with(tmp, global);
        let hold = |git: &Path| if reading { hold_reading(git, &own, &own, &["status"]) } else { hold(git, &own, &["status"]) }.map(drop);
        assert_eq!(hold(&git), Ok(()));
        let (slow, log) = (tmp.join("slow-git"), tmp.join("log"));
        // (The first takes little of the time, for a busy machine to come to
        // the other all the same.)
        let [one, other] = [4, 7].map(|tenths| (LISTED_WAIT * tenths / 10).as_secs_f32());
        testing::write_program(&slow, &format!("case \"$*\" in\n{first}) echo first >> '{0}'; sleep {one} ;;\n{then}) echo then >> '{0}'; sleep {other} ;;\nesac\nexec '{1}' \"$@\"", log.display(), git.display()));
        let why = hold(&slow).unwrap_err();
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "first\nthen\n", "each is asked once: {why}");
        assert!(why.contains(&format!("git did not end in {} s in all", LISTED_WAIT.as_secs())), "{why}");
        why
    }

    const LIST_FILES: &str = "*'ls-files -z --cached'*";

    /// The member's config is listed in the time there is to list the files.
    #[test]
    fn the_members_config_and_the_files_are_listed_in_one_time() {
        let why = asked_two_slow("", true, "'config --includes'*", LIST_FILES);
        assert!(why.contains("could not be listed"), "{why}");
    }

    /// So is it asked where the member's attributes are.
    #[test]
    fn the_members_config_and_attributes_are_told_in_one_time() {
        let why = asked_two_slow("[core]\n\tattributesFile = /none/there\n", true, "'config --includes'*", "*'--path --get core.attributesFile'");
        assert!(why.contains("your own git attributes could not be read"), "{why}");
    }

    /// And whether the member's config includes a file by a remote.
    #[test]
    fn what_is_included_by_remote_and_the_files_are_told_in_one_time() {
        let why = asked_two_slow(BY_REMOTE, false, "*'^includeif'*", LIST_FILES);
        assert!(why.contains("could not be listed"), "{why}");
    }

    /// What one listing took the next has no more, and none is started where
    /// nothing is left.
    #[test]
    fn git_is_not_started_with_no_time_left() {
        let listing = Listing(Mutex::new(Duration::from_millis(1500)));
        let run = |wait: &str| listing.ended(Command::new("sh").args(["-c", "exec sleep \"$1\"", "sh"]).arg(wait)).map(|out| out.status.success()).map_err(|e| e.kind());
        assert_eq!(run("0.5"), Ok(true));
        assert!(*listing.0.lock().unwrap() <= Duration::from_secs(1));
        for _ in 0..2 {
            assert_eq!(run("100"), Err(std::io::ErrorKind::TimedOut));
            assert_eq!(*listing.0.lock().unwrap(), Duration::ZERO);
        }
        // (One that is not there would be said to be, were it started.)
        assert_eq!(listing.ended(&mut Command::new("/none/there")).unwrap_err().kind(), std::io::ErrorKind::TimedOut);
    }

    /// Nor a path's, of however many folders.
    #[test]
    fn one_path_is_not_gone_to_the_end_of_where_that_takes_too_long() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        unfit_at(&own, "d/d/d/sub");
        let (met, found) = met_late(&own, "d/d/d/sub", &["d", "d/d", "d/d/d"]);
        assert_eq!(met, [own.join("d")]);
        assert!(found.unwrap_err().contains("/own: it took more than"));
    }

    /// Nor has a path that is started again, from where a link on it leads, any
    /// longer than was left.
    #[test]
    fn a_path_by_a_link_has_no_longer_than_any_other() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        std::fs::create_dir_all(own.join("in/d")).unwrap();
        repo(&own.join("in/d"), "sub");
        symlink("in", own.join("way")).unwrap();
        // (`in` is met only by where the link leads.)
        let (met, found) = met_late(&own, "way/d/sub", &["in", "in/d"]);
        assert_eq!(met, [own.join("in")]);
        assert!(found.unwrap_err().contains("/own: it took more than"));
    }

    /// Once git has listed again, a folder it found a repository in is the one
    /// looked in, not one held from before that it took the place of.
    #[test]
    fn a_folder_put_in_anothers_place_before_git_lists_is_the_one_looked_in() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        std::fs::create_dir_all(own.join("a/b")).unwrap();
        let run = held(&own, &["log"]).unwrap();
        let confined = run.confined.as_ref().unwrap();
        let mut walk = walk(confined);
        assert_eq!(confined.nested_at(&mut walk, b"a/b/f"), Ok(()));
        assert_eq!(walk.held.len(), 2);
        let listed = walk.beside(|| {
            std::fs::rename(own.join("a"), own.join("aside")).unwrap();
            unfit_at(&own, "a/b/sub");
            Ok(())
        });
        assert_eq!(listed, Ok(()));
        let why = confined.nested_at(&mut walk, b"a/b/sub/").unwrap_err();
        assert!(why.contains("/a/b/sub/.git/refs/out is a link"), "{why}");
    }

    /// `most` checkouts, one in another from `own` on, each a submodule of the
    /// one it is in, or, where not `fit`, each of a git folder that is not its
    /// own. (Made by hand: git takes long for so many.)
    fn one_in_another(own: &Path, most: usize, fit: bool) -> Vec<PathBuf> {
        let (mut at, mut git_dir) = (own.to_path_buf(), own.join(".git"));
        let made = |_| {
            at.push("d");
            std::fs::create_dir(&at).unwrap();
            if fit {
                git_dir.extend(["modules", "d"]);
                for name in ["objects", "refs"] {
                    std::fs::create_dir_all(git_dir.join(name)).unwrap();
                }
                std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
            }
            std::fs::write(at.join(".git"), format!("gitdir: {}\n", git_dir.display())).unwrap();
            at.clone()
        };
        (0..most).map(made).collect()
    }

    /// Whose a checkout is, in others one in another, is told by going up
    /// through so many of them alone: by each way a repository is looked for,
    /// and in little room however many there are.
    #[test]
    fn checkouts_one_in_another_are_gone_up_through_so_far_alone() {
        let dir = Dir::new();
        let (own, other) = (repo(&dir.0, "own"), repo(&dir.0, "other"));
        let fit = one_in_another(&own, ABOVE_MOST + 1, true);
        let many = one_in_another(&other, 400, false);
        let in_little = |run: Box<dyn FnOnce() + Send>| std::thread::Builder::new().stack_size(256 << 10).spawn(run).unwrap().join().unwrap();
        in_little(Box::new(move || {
            let too_many = |at: &Path| format!("{}: it is in more than {ABOVE_MOST} checkouts, one in another, so {REFUSED}", at.display());
            let (last, but_one) = fit.split_last().unwrap();
            for at in but_one {
                assert_eq!(find_repo(at).unwrap().unwrap().work_tree.as_ref(), Some(at));
            }
            // (Said of the one that is not gone up from.)
            assert_eq!(find_repo(last).unwrap_err(), too_many(&fit[0]));
            assert_eq!(find_repo_in(last, Some(&own)).unwrap_err(), too_many(&fit[0]));
            assert_eq!(may_check_out(last, &own).unwrap_err(), too_many(&fit[0]));
            assert_eq!(common_folder(last, None).unwrap_err(), too_many(&fit[0]));
            assert_eq!(find_repo(&many[399]).unwrap_err(), too_many(&many[399 - ABOVE_MOST]));

            // And as they are come upon from the top.
            for (top, last, but_one) in [(&own, last, but_one.last()), (&other, &many[399], None)] {
                let run = held(top, &["log"]).unwrap();
                let confined = run.confined.as_ref().unwrap();
                let look = |at: &Path| confined.nested_by(&mut walk(confined), at.strip_prefix(top).unwrap(), false);
                assert!(look(last).unwrap_err().contains(&format!("in more than {ABOVE_MOST} checkouts")));
                assert_eq!(but_one.map_or(Ok(()), |at| look(at)), Ok(()));
            }
        }));
    }

    /// Submodules in submodules, as git makes them, are none too many.
    #[test]
    fn submodules_three_deep_are_whole() {
        let dir = Dir::new();
        let mut from = repo(&dir.0, "c");
        for name in ["b", "a", "own"] {
            let outer = repo(&dir.0, name);
            good(&outer, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", from.to_str().unwrap()]);
            good(&outer, &["commit", "-q", "-m", "sub"]);
            from = outer;
        }
        let own = from;
        good(&own, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "update", "--init", "--recursive"]);
        assert!(own.join(".git/modules/a/modules/b/modules/c").is_dir() && own.join("a/b/c/.git").is_file());
        let run = held(&own, &["log"]).unwrap();
        let confined = run.confined.as_ref().unwrap();
        for at in ["", "a", "a/b", "a/b/c"] {
            assert_eq!(held(&own.join(at), &["status"]).map(drop), Ok(()), "{at}");
            assert_eq!(confined.nested_by(&mut walk(confined), Path::new(at), false), Ok(()), "{at}");
        }
    }

    /// Nor are they gone up through any longer than there is.
    #[test]
    fn the_checkout_another_is_in_is_not_looked_for_without_end() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let all = one_in_another(&own, 2, true);
        let found = find_repo(&all[1]).unwrap().unwrap();
        let held_last = Folder::open(&all[1]).unwrap();
        assert_eq!(names_back(&found, &held_last, Some(&own), Above::until(soon())), Ok(()));
        assert_eq!(names_back(&found, &held_last, Some(&own), Above::until(Instant::now())), late(&all[0]));
        // By a path that takes all there is to come to it: said of what was
        // looked for next.
        let run = held(&own, &["log"]).unwrap();
        let confined = run.confined.as_ref().unwrap();
        let until = Instant::now() + LISTED_WAIT / 4;
        let mut walk = Walk::new(confined.work_tree.as_ref().unwrap(), until);
        let (first, last) = (all[0].clone(), all[1].clone());
        let slow = move |at: &Path, _| {
            if at == last {
                std::thread::sleep(until.saturating_duration_since(Instant::now()));
            }
        };
        assert_eq!(as_met(slow, || confined.nested_by(&mut walk, Path::new("d/d"), false)), late(&first));
    }

    /// Of git's words, those on another place are not told, nor what is said
    /// beside them; all others are, as they are.
    #[test]
    fn what_git_says_of_another_place_is_not_told() {
        let dir = Dir::new();
        let own = dir.0.join("own");
        std::fs::create_dir(&own).unwrap();
        let (main, at) = (repo(&dir.0, "main"), own.join("tree"));
        good(&main, &["worktree", "add", "-q", "--detach", at.to_str().unwrap()]);
        let bundle = dir.0.join("given.bundle");
        let held = hold_within(Path::new("git"), &own, &at, &["fetch", "--quiet", bundle.to_str().unwrap()]).unwrap();
        let (own, main, at, bundle) = (own.display(), main.display(), at.display(), bundle.display());
        for fine in [
            String::new(),
            "error: Your local changes to the following files would be overwritten by checkout:\n\ta/b.txt\n\t.git-x/c\nAborting".into(),
            " ! [rejected]        feat/n -> feat/n  (non-fast-forward)\n   1c1b1f1e..2c1b1f1e  a/b -> origin/a/b".into(),
            "error: cannot lock ref 'refs/heads/a': 'refs/heads/a/b' exists; cannot create 'refs/heads/a'".into(),
            format!("fatal: Unable to create '{main}/.git/worktrees/tree/index.lock': File exists."),
            format!("error: Unable to create '{main}/.git/packed-refs.lock': Permission denied"),
            "error: The following untracked working tree files would be overwritten by checkout:\n\tapp/[slug]/page.tsx\n\tapp/(shop)/page.tsx\n\tapp/[...all]/{a}/b\nPlease move or remove them before you switch branches.".into(),
            format!("error: unable to create file {at}/app/[slug]/page.tsx: Permission denied"),
            format!("error: {bundle} did not send all necessary objects\nfatal: {bundle}: Permission denied"),
            format!("fatal: could not open '{bundle}' for reading\nerror: {at}/with a name: gone\nfatal: in {own}"),
        ] {
            assert_eq!(held.told(&fine, &dir.0.join("own")), None, "{fine}");
        }
        for (said, told) in [
            ("fatal: not a git repository: /hidden/worktrees/x".into(), "fatal: not a git repository"),
            // As git says a `.git` file's that is no full path.
            (format!("fatal: not a git repository: {at}/hidden"), "fatal: not a git repository"),
            (format!("fatal: not a git repository: {at}/../../hidden"), "fatal: not a git repository"),
            ("fatal: Unable to create '/hidden/.git/worktrees/x/index.lock': Permission denied".into(), "fatal: Unable to create"),
            ("error: hidden is broken\nwarning: unable to access '/hidden/a': Permission denied\nhidden".into(), "warning: unable to access"),
            (format!("fatal: 'a/b' is already used by worktree at '{own}-hidden'"), "fatal: 'a/b' is already used by worktree at"),
            (format!("fatal: 'a/b' is already used by worktree at '{own} hidden/x'"), "fatal: 'a/b' is already used by worktree at"),
            // (Nor is it more of the name of a file git was given, or after it.)
            (format!("error: {bundle}-hidden did not"), "error"),
            (format!("error: {bundle} is /hidden"), &*format!("error: {bundle} is")),
            (format!("error: {bundle}:/hidden"), &*format!("error: {bundle}")),
            ("error: x=/hidden (/hidden)".into(), "error: x="),
            (format!("error: {own}/x and /hidden"), &*format!("error: {own}/x and")),
            (format!("error: open {own}/../hidden"), "error: open"),
            ("error: open ../hidden".into(), "error: open"),
            ("error: open a/../../hidden".into(), "error: open a/"),
        ] {
            let said: String = said;
            assert_eq!(held.told(&said, &dir.0.join("own")), Some(format!("{told} (a place that is not this repository's)")), "{said}");
        }
        // In no repository, there is none to be told of.
        let held = hold_within(Path::new("git"), &dir.0, &dir.0, &["status"]).unwrap();
        assert_eq!(held.told("fatal: not a git repository: '/dev/null/none'", &dir.0), None);
        assert!(!held.in_repository());
    }

    /// A `.git` this user may not enter is none to git, which looks further up.
    /// (A nested one is refused: whose it is cannot be told.)
    #[test]
    fn a_git_folder_that_may_not_be_entered_is_passed_over() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let (below, shut) = (own.join("mid/below"), own.join("mid/.git"));
        std::fs::create_dir_all(&below).unwrap();
        good(&own, &["init", "-q", "mid"]);
        assert_eq!(find_repo(&below).unwrap().unwrap().work_tree, Some(own.join("mid")));
        let some = good(&own, &["rev-parse", "HEAD"]);
        good(&own, &["update-index", "--add", "--cacheinfo", &format!("160000,{},mid", some.trim())]);
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
        if shut.join("HEAD").symlink_metadata().is_ok() {
            eprintln!("SKIPPED: this user may enter any folder");
            return;
        }
        let (found, plain) = (find_repo(&below), good(&below, &["rev-parse", "--show-toplevel"]));
        let nested = held(&own, &["status"]).map(drop);
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(found.unwrap().unwrap().work_tree.as_deref(), Some(&*own));
        assert_eq!(Path::new(plain.trim()), own);
        assert!(nested.unwrap_err().contains(REFUSED));
    }

    /// A `.git` folder that has lost a part of it is no repository to git, which
    /// looks further up: a healthy one there is found past it, and where there is
    /// none, it is said to be damaged. One with less left was none.
    #[test]
    fn a_git_folder_that_lost_a_part_of_it_is_damaged() {
        let dir = Dir::new();
        let own = repo(&dir.0, "own");
        let (mid, below) = (own.join("mid"), own.join("mid/below"));
        std::fs::create_dir_all(&below).unwrap();
        let (outer, aside) = (own.join(".git"), dir.0.join("aside"));
        for lost in ["HEAD", "objects", "refs"] {
            good(&own, &["init", "-q", "mid"]);
            let part = mid.join(".git").join(lost);
            let removed = if part.is_dir() { std::fs::remove_dir_all(&part) } else { std::fs::remove_file(&part) };
            removed.unwrap();
            for at in [&mid, &below] {
                assert_eq!(Path::new(good(at, &["rev-parse", "--show-toplevel"]).trim()), own, "{lost}: as git has it");
                assert_eq!(find_repo(at).unwrap().unwrap().work_tree.as_ref(), Some(&own), "{lost}");
            }
            // With none above it, or a damaged one: it is the nearest that is told.
            let said = format!("not a git repository: {} is damaged (its `{lost}` is missing), so {REFUSED}", mid.join(".git").display());
            for above in [&outer, &outer.join("HEAD")] {
                std::fs::rename(above, &aside).unwrap();
                for at in [&mid, &below] {
                    assert_eq!(find_repo(at).unwrap_err(), said);
                    assert_eq!(refused(at, &["status"]), said);
                }
                std::fs::rename(&aside, above).unwrap();
            }
            std::fs::remove_dir_all(mid.join(".git")).unwrap();
        }
        // No sign of one: an empty one, and any one part alone.
        std::fs::rename(&outer, &aside).unwrap();
        for alone in [None, Some("HEAD"), Some("objects"), Some("refs"), Some("config")] {
            std::fs::create_dir(mid.join(".git")).unwrap();
            if let Some(alone) = alone {
                std::fs::create_dir(mid.join(".git").join(alone)).unwrap();
            }
            assert_eq!(find_repo(&below), Ok(None), "{alone:?}");
            std::fs::remove_dir_all(mid.join(".git")).unwrap();
        }
    }

    /// On a disk that takes one name for another (a Mac's: of another case, or
    /// with its accents put otherwise), a repository is found by either, and
    /// one in the working tree is looked at though the index has its other name.
    #[test]
    fn a_repository_is_found_by_any_name_its_disk_has_it_by() {
        let dir = Dir::new();
        // (As the disk has it, and as it is asked for. git on a Mac puts the
        // accents of all it lists as in the second.)
        for (n, (name, other)) in [("Vendor", "vendor"), ("e\u{301}te\u{301}", "\u{e9}t\u{e9}")].into_iter().enumerate() {
            let tmp = dir.0.join(n.to_string());
            std::fs::create_dir(&tmp).unwrap();
            let top = repo(&tmp, name);
            if !tmp.join(other).exists() {
                eprintln!("SKIPPED: to this disk {name} is not {other}");
                continue;
            }
            // As its own, by the name it has on the disk.
            assert_eq!(top.canonicalize().unwrap(), top);
            let asked = tmp.join(other);
            assert_eq!(find_repo(&asked).unwrap().unwrap().work_tree.as_ref(), Some(&top));
            for within in [&tmp, &top] {
                assert!(hold_within(Path::new("git"), within, &asked, &["status"]).is_ok(), "{other} in {}", within.display());
            }

            let own = repo(&tmp, "own");
            std::fs::create_dir(own.join("in")).unwrap();
            let list = |path: &str| {
                let some = good(&own, &["rev-parse", "HEAD"]);
                good(&own, &["update-index", "--add", "--cacheinfo", &format!("160000,{},{path}", some.trim())]);
                assert!(good(&own, &["-c", "core.quotePath=false", "ls-files"]).contains(path), "{path}");
            };
            // One of its own.
            repo(&own.join("in"), name);
            list(&format!("in/{other}"));
            assert!(run(&own, &["status"]).0, "{other}");
            let out = own.join("in").join(name).join(".git/refs/out");
            symlink("/", &out).unwrap();
            assert!(refused(&own, &["status"]).contains("leads out of"), "{other}: it is looked at");
            std::fs::remove_file(out).unwrap();
            // A submodule's, whose Git folder is in ours.
            good(&own, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", top.to_str().unwrap(), &format!("sub/{name}")]);
            good(&own, &["rm", "-q", "-r", "--cached", "sub"]);
            list(&format!("sub/{other}"));
            assert!(run(&own, &["status"]).0, "{other}: a submodule");
            // A linked worktree's, whose record names it as the disk has it.
            good(&own, &["worktree", "add", "-q", "--detach", &format!("tree/{name}")]);
            list(&format!("tree/{other}"));
            assert!(run(&own, &["status"]).0, "{other}: a worktree: {:?}", held(&own, &["status"]).err());
        }
    }
}
