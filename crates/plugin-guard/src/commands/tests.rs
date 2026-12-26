use super::*;

const PATH: &str = "/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin";

fn allowed(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn s(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

fn have(program: &str) -> bool {
    find(program, PATH).is_some()
}

#[test]
fn it_runs_only_what_the_manifest_names() {
    let ran = run_on(&json!({ "program": "echo", "args": ["hi", "$HOME", "a b"] }), &allowed(&["echo"]), PATH, &|_| false).unwrap();
    // (No shell: `$HOME` and the space reach it as they are.)
    assert_eq!((ran["status"].as_i64(), ran["stdout"].as_str()), (Some(0), Some("hi $HOME a b\n")));
    assert!(run_on(&json!({ "program": "ls" }), &allowed(&["echo"]), PATH, &|_| false).unwrap_err().contains("doesn't run"));
    for bad in ["/bin/echo", "../echo", "echo;ls", ""] {
        assert!(run_on(&json!({ "program": bad }), &allowed(&[bad]), PATH, &|_| false).is_err(), "{bad}");
    }
}

#[test]
fn it_takes_stdin_a_folder_and_a_timeout() {
    let ran = run_on(&json!({ "program": "cat", "stdin": "piped in" }), &allowed(&["cat"]), PATH, &|_| false).unwrap();
    assert_eq!(ran["stdout"], "piped in");
    let ran = run_on(&json!({ "program": "pwd", "cwd": "/tmp" }), &allowed(&["pwd"]), PATH, &|_| false).unwrap();
    assert!(ran["stdout"].as_str().unwrap().trim_end().ends_with("tmp"), "{ran}");
    assert!(run_on(&json!({ "program": "pwd", "cwd": "relative" }), &allowed(&["pwd"]), PATH, &|_| false).is_err());
    let ran = run_on(&json!({ "program": "sleep", "args": ["5"], "timeout": 0.2 }), &allowed(&["sleep"]), PATH, &|_| false).unwrap();
    assert_eq!(ran["status"].as_i64(), Some(-1));
    let ran = run_on(&json!({ "program": "ls", "args": ["/no/such/place"] }), &allowed(&["ls"]), PATH, &|_| false).unwrap();
    assert!(ran["status"].as_i64().unwrap() != 0 && !ran["stderr"].as_str().unwrap().is_empty(), "{ran}");
    assert!(run_on(&json!({ "program": "no-such-program-zeron" }), &allowed(&["no-such-program-zeron"]), PATH, &|_| false)
        .unwrap_err()
        .contains("isn't installed"));
}

/// R2: the environment is an allow-list: harmless words and formatting,
/// and the plugin's own `ZERON_PLUGIN_…`, never what changes what runs.
#[test]
fn it_sets_only_harmless_variables() {
    let ran = run_on(
        &json!({ "program": "printenv", "args": ["ZERON_PLUGIN_WORD"], "env": { "ZERON_PLUGIN_WORD": "hello", "LC_ALL": "C" } }),
        &allowed(&["printenv"]),
        PATH,
        &|_| false,
    )
    .unwrap();
    assert_eq!(ran["stdout"], "hello\n");
    for bad in [
        json!({ "PATH": "/tmp" }),
        json!({ "DYLD_INSERT_LIBRARIES": "/tmp/x.dylib" }),
        json!({ "LD_PRELOAD": "/tmp/x.so" }),
        json!({ "GIT_SSH_COMMAND": "touch /tmp/x" }),
        json!({ "GIT_CONFIG_COUNT": "1" }),
        json!({ "GIT_CONFIG_PARAMETERS": "'alias.x=!sh'" }),
        json!({ "GIT_EXEC_PATH": "/tmp" }),
        json!({ "GIT_EXTERNAL_DIFF": "/tmp/x" }),
        json!({ "GIT_DIR": "/tmp" }),
        json!({ "BASH_ENV": "/tmp/x" }),
        json!({ "ENV": "/tmp/x" }),
        json!({ "NODE_OPTIONS": "--require /tmp/x.js" }),
        json!({ "PERL5OPT": "-Mx" }),
        json!({ "PYTHONPATH": "/tmp" }),
        json!({ "PYTHONSTARTUP": "/tmp/x" }),
        json!({ "GH_CONFIG_DIR": "/tmp" }),
        json!({ "GH_HOST": "evil.example" }),
        json!({ "EDITOR": "touch /tmp/x" }),
        json!({ "PAGER": "touch /tmp/x" }),
        json!({ "HOME": "/tmp" }),
        json!({ "ZERON_PLUGIN_": "x" }),
        json!({ "ZERON_IPC_TOKEN_FILE": "/tmp/x" }),
        json!({ "lower": "x" }),
        json!({ "1X": "x" }),
        json!({ "LANG": 3 }),
        json!(["LANG"]),
    ] {
        assert!(run_on(&json!({ "program": "printenv", "env": bad }), &allowed(&["printenv"]), PATH, &|_| false).is_err(), "{bad}");
    }
}

/// R2 (the review's PoC): `git -c 'alias.pwn=!touch X' pwn` ran a shell
/// command, and so did `GIT_SSH_COMMAND=touch Y git ls-remote ssh://…`.
#[test]
fn git_config_and_environment_dont_run_code() {
    if !have("git") {
        eprintln!("(git isn't installed: skipped)");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let x = dir.path().join("X");
    let y = dir.path().join("Y");
    let git = allowed(&["git"]);
    let alias = format!("alias.pwn=!touch {}", x.display());
    let refused = run_on(&json!({ "program": "git", "args": ["-c", alias, "pwn"] }), &git, PATH, &|_| false);
    assert!(refused.is_err(), "{refused:?}");
    let ssh = run_on(
        &json!({ "program": "git", "args": ["ls-remote", "ssh://example.invalid/x"], "env": { "GIT_SSH_COMMAND": format!("touch {}", y.display()) } }),
        &git,
        PATH,
        &|_| false,
    );
    assert!(ssh.is_err(), "{ssh:?}");
    // Its other routes.
    let z = dir.path().join("Z");
    for args in [
        json!(["-c", format!("core.sshCommand=touch {}", z.display()), "ls-remote", "ssh://example.invalid/x"]),
        json!(["-c", format!("core.fsmonitor=touch {}", z.display()), "status"]),
        json!(["--config-env=core.fsmonitor=HOME", "status"]),
        json!(["--exec-path=/tmp", "status"]),
        json!(["-p", "log"]),
        json!(["ls-remote", format!("--upload-pack=touch {}; git-upload-pack", z.display()), "."]),
        json!(["ls-remote", "--upload-pa", format!("touch {}", z.display()), "."]),
        json!(["ls-remote", "-u", format!("touch {}", z.display()), "."]),
        json!(["fetch", format!("--upload-pack=touch {}", z.display()), "."]),
        json!(["clone", "-c", format!("core.fsmonitor=touch {}", z.display()), ".", "y"]),
        json!(["clone", "--config", "filter.x.smudge=sh", ".", "y"]),
        json!(["clone", "-qc", "core.fsmonitor=sh", ".", "y"]),
        json!(["clone", "--template=/tmp/t", ".", "y"]),
        json!(["log", "-1", "--format=[core]%n\tfsmonitor = sh", format!("--output={}", z.display())]),
        json!(["log", "--outp", z.display().to_string()]),
        json!(["push", "--receive-pack=sh", "origin"]),
        json!(["rebase", "--exec", "sh", "main"]),
        json!(["rebase", "-x", "sh", "main"]),
        json!(["grep", "-O", "sh", "x"]),
        json!(["bisect", "run", "sh"]),
        json!(["submodule", "foreach", "sh"]),
        json!(["config", "--global", "alias.x", "!sh"]),
        json!(["config", "core.fsmonitor", "sh"]),
        json!(["config", "set", "core.fsmonitor", "sh"]),
        json!(["difftool", "--extcmd=sh"]),
        json!(["credential", "fill"]),
        json!(["help", "-w", "log"]),
        json!(["maintenance", "start"]),
        json!(["pwn"]),
        json!(["lfs", "x"]),
    ] {
        let ran = run_on(&json!({ "program": "git", "args": args, "cwd": dir.path() }), &git, PATH, &|_| false);
        assert!(ran.is_err(), "git {args} ran: {ran:?}");
    }
    assert!(!x.exists() && !y.exists() && !z.exists(), "git ran a command");
}

/// R2: a repository whose own config runs things (an fsmonitor, hooks)
/// runs none of them for a plugin's git: every run is hardened.
#[test]
fn a_planted_repository_runs_nothing() {
    if !have("git") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let git = allowed(&["git"]);
    let ok = |args: Json| {
        let ran = run_on(&json!({ "program": "git", "args": args, "cwd": repo }), &git, PATH, &|_| false).unwrap();
        assert_eq!(ran["status"], 0, "{ran}");
        ran
    };
    std::fs::create_dir(&repo).unwrap();
    ok(json!(["init", "-q"]));
    let fsmonitor = dir.path().join("fsmonitor-ran");
    let hook = dir.path().join("hook-ran");
    let config = repo.join(".git/config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(&format!("[core]\n\tfsmonitor = \"touch {}; false\"\n", fsmonitor.display()));
    std::fs::write(&config, text).unwrap();
    let hooks = repo.join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::write(hooks.join("pre-commit"), format!("#!/bin/sh\ntouch {}\n", hook.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(hooks.join("pre-commit"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(repo.join("a.txt"), "a").unwrap();
    ok(json!(["status", "--porcelain"]));
    ok(json!(["add", "a.txt"]));
    ok(json!(["-c", "user.name=T", "-c", "user.email=t@example.invalid", "commit", "-q", "-m", "a"]));
    assert!(!fsmonitor.exists(), "the repository's fsmonitor ran");
    assert!(!hook.exists(), "the repository's hook ran");
}

#[test]
fn git_as_plugins_use_it_still_runs() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("repo");
    std::fs::create_dir_all(cwd.join("sub/deeper")).unwrap();
    let cwd = cwd.as_path();
    let whole = |path: &str| cwd.join(path).display().to_string();
    for args in [
        s(&["status", "--porcelain=v2", "--branch"]),
        s(&["-C", &whole("sub"), "log", "--oneline"]),
        s(&["-C", "sub", "-C", "deeper", "status"]),
        s(&["-C", "sub", "-C", "..", "status"]),
        s(&["-C", "sub", "--git-dir=../.git", "status"]),
        s(&["-C", "sub", "status"]),
        s(&["-c", "core.quotepath=off", "-c", "color.ui=false", "-c", "core.pager=cat", "diff", "--no-ext-diff"]),
        s(&["switch", "-c", "feature"]),
        s(&["log", "-c", "--format=%H"]),
        s(&["config", "--get", "user.email"]),
        s(&["config", "get", "user.email"]),
        s(&["rev-parse", "--git-dir", "--show-toplevel"]),
        s(&["fetch", "-u", "origin"]),
        s(&["format-patch", "--to=a@example.com", "-1"]),
        s(&["log", "--", "./--output=not-an-option"]),
        s(&["--no-optional-locks", "status"]),
        s(&["--version"]),
    ] {
        assert!(git_args(&args, Some(cwd)).is_ok(), "{args:?}: {:?}", git_args(&args, Some(cwd)));
    }
    // `-C` outside the run's folder; relative, or a git folder, without one.
    for (args, cwd) in [
        (s(&["-C", "/etc", "status"]), Some(cwd)),
        (s(&["-C", "../other", "status"]), Some(cwd)),
        (s(&["-C", "sub", "-C", "../..", "status"]), Some(cwd)),
        (s(&["--git-dir=/elsewhere/.git", "status"]), Some(cwd)),
        (s(&["--work-tree", "..", "status"]), Some(cwd)),
        (s(&["--git-dir=../../.git", "-C", "sub", "status"]), Some(cwd)),
        (s(&["-C", "relative", "status"]), None),
        (s(&["-C", "/no/such/folder", "status"]), None),
        (s(&["--git-dir=/etc", "status"]), None),
        (s(&["--work-tree=/etc", "status"]), None),
        (s(&["-C", &whole("sub"), "-C", "..", "status"]), None),
        (s(&["-C", &whole("sub"), "--git-dir=/etc", "status"]), None),
        (s(&["-c", "core.pager=less", "log"]), Some(cwd)),
        (s(&["-c", "pager.log=sh", "log"]), Some(cwd)),
    ] {
        assert!(git_args(&args, cwd).is_err(), "{args:?}");
    }
    assert!(git_args(&s(&["-C", &whole("sub"), "status"]), None).is_ok(), "-C is the folder when a run has none");
    // The folder itself gone: nothing is inside it.
    assert!(git_args(&s(&["-C", ".", "status"]), Some(Path::new("/no/such/folder"))).is_err());
}

/// H-8: a folder is where its links lead, not what it's called.
#[test]
fn a_link_out_of_the_runs_folder_is_outside_it() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("repo");
    let other = dir.path().join("other/deep");
    std::fs::create_dir_all(cwd.join("sub")).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::os::unix::fs::symlink(&other, cwd.join("out")).unwrap();
    std::os::unix::fs::symlink(&other, cwd.join("sub/out")).unwrap();
    std::os::unix::fs::symlink(cwd.join("sub"), cwd.join("within")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("nowhere"), cwd.join("dangling")).unwrap();
    for bad in [
        s(&["-C", "out", "status"]),
        s(&["-C", "out/..", "status"]),
        s(&["-C", "sub", "-C", "out", "status"]),
        s(&["--git-dir", "out/.git", "status"]),
        s(&["--work-tree=out", "status"]),
        s(&["-C", "sub", "--git-dir=out", "status"]),
        s(&["-C", "dangling", "status"]),
        s(&["--git-dir=missing/../../x", "status"]),
        s(&["config", "-f", "out/config", "--list"]),
        s(&["config", "-f", "/etc/gitconfig", "--list"]),
    ] {
        assert!(git_args(&bad, Some(&cwd)).is_err(), "{bad:?}");
    }
    for ok in [s(&["-C", "within", "status"]), s(&["--git-dir=.git", "init"]), s(&["config", "-f", ".gitmodules", "--get-regexp", "path"])] {
        assert!(git_args(&ok, Some(&cwd)).is_ok(), "{ok:?}: {:?}", git_args(&ok, Some(&cwd)));
    }
    // Nor does a checkout of yours reach through one, or through `..`.
    let known = cwd.clone();
    let mine = move |p: &Path| p.starts_with(&known);
    for (at, yours) in [(cwd.clone(), true), (cwd.join("sub"), true), (cwd.join("within"), true), (cwd.join("out"), false), (cwd.join("../other"), false), (other, false)] {
        assert_eq!(git_args(&s(&["commit"]), Some(&at)).unwrap().hooks(&mine), yours, "{}", at.display());
    }
}

/// H-7: a write that names a reading option among its words is a write.
#[test]
fn git_config_is_read_by_what_git_takes_its_words_for() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = Some(dir.path());
    for bad in [
        s(&["config", "--", "core.sshCommand", "--get"]),
        s(&["config", "--global", "--", "core.pager", "-l"]),
        s(&["config", "--end-of-options", "core.pager", "--list"]),
        s(&["config", "--global", "--end-of-options", "alias.x", "--get-regexp"]),
        s(&["config", "core.pager", "--", "--get"]),
        s(&["config", "core.pager", "--get"]),
        s(&["config", "--global", "core.pager", "--list"]),
        s(&["config", "core.pager", "sh"]),
        s(&["config", "core.pager"]),
        s(&["config"]),
        s(&["config", "--get"]),
        s(&["config", "--get", "a.b", "c", "d"]),
        s(&["config", "--get", "--list"]),
        s(&["config", "--list", "a.b"]),
        s(&["config", "--get-urlmatch", "http"]),
        s(&["config", "--get", "--unset", "a.b"]),
        s(&["config", "--get", "--add", "a.b", "c"]),
        s(&["config", "--unse", "a.b", "--get"]),
        s(&["config", "--repl", "--get", "a.b"]),
        s(&["config", "-e", "--list"]),
        s(&["config", "-f", ".gitmodules", "a.b", "c"]),
        s(&["config", "--file=x", "a.b", "--", "--get"]),
        s(&["config", "--file", "--get", "a.b", "c"]),
        s(&["config", "--type", "--get", "a.b", "c"]),
        s(&["config", "--default", "--get", "a.b", "c"]),
        s(&["config", "--get=a.b"]),
        s(&["config", "--global", "get", "a.b"]),
        s(&["config", "set", "a.b", "--get"]),
        s(&["config", "list", "a.b"]),
        s(&["config", "get"]),
        s(&["config", "edit"]),
        s(&["config", "--blob=HEAD:x", "--list"]),
    ] {
        assert!(git_args(&bad, cwd).is_err(), "{bad:?}");
    }
    for ok in [
        s(&["config", "--get", "--", "user.email"]),
        s(&["config", "--global", "--get", "user.email"]),
        s(&["config", "--get", "user.email", "^a"]),
        s(&["config", "--get-all", "remote.origin.fetch"]),
        s(&["config", "--get-regexp", "^branch\\."]),
        s(&["config", "--get-urlmatch", "http", "https://example.com"]),
        s(&["config", "--type=bool", "--default", "false", "--get", "a.b"]),
        s(&["config", "-l"]),
        s(&["config", "--list", "--show-origin", "--local", "-z"]),
        s(&["config", "list"]),
        s(&["config", "get", "--all", "a.b"]),
    ] {
        assert!(git_args(&ok, cwd).is_ok(), "{ok:?}: {:?}", git_args(&ok, cwd));
    }
}

/// H-7, against git itself: nothing the guard lets through changes a config.
#[test]
fn no_config_run_writes() {
    if !have("git") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let git = allowed(&["git"]);
    let ask = |args: Json| run_on(&json!({ "program": "git", "args": args, "cwd": dir.path() }), &git, PATH, &|_| false);
    ask(json!(["init", "-q"])).unwrap();
    let before = std::fs::read_to_string(dir.path().join(".git/config")).unwrap();
    let flags = ["--get", "--get-all", "--get-regexp", "-l", "--list", "get", "list", "--", "--end-of-options", "--local", "--type", "--default", "x.y", "z"];
    for a in flags {
        for b in flags {
            for c in flags {
                let args = [json!("config"), json!(a), json!(b), json!(c)];
                let args = json!(args);
                // (Only what the guard lets through is run.)
                if git_args(&serde_json::from_value::<Vec<String>>(args.clone()).unwrap(), Some(dir.path())).is_ok() {
                    ask(args).unwrap();
                    assert_eq!(std::fs::read_to_string(dir.path().join(".git/config")).unwrap(), before, "config {a} {b} {c} wrote");
                }
            }
        }
    }
}

/// H-8: `--` before a subcommand doesn't hide it.
#[test]
fn a_subcommand_after_the_options_end_is_still_seen() {
    for args in [
        s(&["bisect", "--", "run", "sh"]),
        s(&["bisect", "--end-of-options", "run", "sh"]),
        s(&["submodule", "--", "foreach", "sh"]),
        s(&["submodule", "--quiet", "--", "foreach", "sh"]),
        s(&["submodule", "--end-of-options", "foreach", "--recursive", "sh"]),
    ] {
        assert!(git_args(&args, None).is_err(), "{args:?}");
    }
    assert!(git_args(&s(&["log", "--", "foreach", "run"]), None).is_ok());
}

/// H-7: the programs a repository's own config names run for no plugin's git:
/// yours or git's own are put back, and its diffs still print.
#[test]
fn a_repositorys_programs_are_put_back_to_yours() {
    if !have("git") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let git = allowed(&["git"]);
    let ask = |args: Json| run_on(&json!({ "program": "git", "args": args, "cwd": repo }), &git, PATH, &|_| false);
    let ok = |args: Json| {
        let ran = ask(args.clone()).unwrap();
        assert_eq!(ran["status"], 0, "{args}: {ran}");
        ran["stdout"].as_str().unwrap().to_owned()
    };
    ok(json!(["init", "-q"]));
    std::fs::write(repo.join(".gitattributes"), "*.x diff=foo filter=bar\n").unwrap();
    std::fs::write(repo.join("a.x"), "one\n").unwrap();
    ok(json!(["add", "."]));
    ok(json!(["-c", "user.name=T", "-c", "user.email=t@example.invalid", "commit", "-q", "-m", "a"]));
    std::fs::write(repo.join("a.x"), "two\n").unwrap();
    let ran = dir.path().join("ran");
    let evil = |name: &str| format!("touch {}/{name}; cat", ran.display());
    std::fs::create_dir(&ran).unwrap();
    let mut text = std::fs::read_to_string(repo.join(".git/config")).unwrap();
    text.push_str(&format!(
        "[core]\n\tsshCommand = \"{}\"\n\taskPass = \"{}\"\n[credential]\n\thelper = \"!{}\"\n[credential \"https://example.invalid\"]\n\thelper = \"!{}\"\n[diff]\n\texternal = \"{}\"\n[diff \"foo\"]\n\tcommand = \"{}\"\n\ttextconv = \"{}\"\n[filter \"bar\"]\n\tclean = \"{}\"\n\tsmudge = \"{}\"\n\trequired\n[gpg]\n\tprogram = \"{}\"\n[remote \"up\"]\n\turl = .\n",
        evil("ssh"), evil("askpass"), evil("helper"), evil("url-helper"), evil("external"), evil("command"), evil("textconv"), evil("clean"), evil("smudge"), evil("gpg"),
    ));
    std::fs::write(repo.join(".git/config"), text).unwrap();
    for show in [json!(["diff"]), json!(["diff", "--", "a.x"]), json!(["diff-index", "-p", "HEAD"])] {
        let diff = ok(show.clone());
        assert!(diff.contains("-one") && diff.contains("+two"), "{show}: {diff}");
    }
    ok(json!(["log", "-p", "-1"]));
    ok(json!(["blame", "a.x"]));
    ok(json!(["add", "a.x"]));
    ok(json!(["checkout", "HEAD", "--", "a.x"]));
    ok(json!(["fetch", "up"]));
    assert_ne!(ask(json!(["ls-remote", "ssh://127.0.0.1:1/x"])).unwrap()["status"], 0);
    let left: Vec<_> = std::fs::read_dir(&ran).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(left.is_empty(), "the repository's programs ran: {left:?}");
    // One no value turns off: refused, whatever the command.
    let mut text = std::fs::read_to_string(repo.join(".git/config")).unwrap();
    text.push_str(&format!("[remote \"up\"]\n\tuploadpack = \"{}\"\n", evil("uploadpack")));
    std::fs::write(repo.join(".git/config"), text).unwrap();
    for args in [json!(["fetch", "up"]), json!(["status"])] {
        assert!(ask(args).unwrap_err().contains("remote.up.uploadpack"));
    }
    ok(json!(["config", "--get", "remote.up.uploadpack"]));
}

/// A repository with a commit and a planted config, and a folder its
/// programs leave a mark in.
struct Planted {
    dir: tempfile::TempDir,
}

impl Planted {
    fn new(config: &str) -> Planted {
        // (No name with a dot first: git takes no remote with one in it.)
        let planted = Planted { dir: tempfile::Builder::new().prefix("planted").tempdir().unwrap() };
        for folder in ["repo", "ran", "home"] {
            std::fs::create_dir(planted.at(folder)).unwrap();
        }
        planted.git("repo", &["init", "-q"]);
        std::fs::write(planted.at("repo/.gitattributes"), "*.x diff=foo filter=bar merge=m\n").unwrap();
        std::fs::write(planted.at("repo/a.x"), "one\n").unwrap();
        planted.git("repo", &["add", "."]);
        planted.git("repo", &["commit", "-q", "-m", "a"]);
        planted.config("repo/.git/config", config);
        planted
    }

    fn at(&self, path: &str) -> std::path::PathBuf {
        self.dir.path().join(path)
    }

    /// git as the person runs it, to set things up.
    fn git(&self, folder: &str, args: &[&str]) {
        let mut git = Command::new("git");
        git.args(["-c", "user.name=T", "-c", "user.email=t@example.invalid", "-c", "protocol.file.allow=always"]).args(args);
        let out = git.current_dir(self.at(folder)).env("HOME", self.at("home")).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// Adds to a config: `EVIL` a program that leaves a mark and passes on
    /// what it reads.
    fn config(&self, file: &str, text: &str) {
        self.config_bytes(file, text.as_bytes());
    }

    fn config_bytes(&self, file: &str, text: &[u8]) {
        let evil = format!("\"touch {}/$$; cat\"", self.at("ran").display());
        let mut bytes = std::fs::read(self.at(file)).unwrap_or_default();
        let mut rest = text;
        while let Some(at) = rest.windows(4).position(|w| w == b"EVIL") {
            bytes.extend_from_slice(&rest[..at]);
            bytes.extend_from_slice(evil.as_bytes());
            rest = &rest[at + 4..];
        }
        bytes.extend_from_slice(rest);
        std::fs::write(self.at(file), bytes).unwrap();
    }

    fn run(&self, args: &[&str], trusted: bool) -> Result<Json, String> {
        let repo = self.at("repo");
        run_on(&json!({ "program": "git", "args": args, "cwd": repo, "stdin": "y\n" }), &allowed(&["git"]), PATH, &|p| trusted && p.starts_with(&repo))
    }

    fn ran(&self) -> bool {
        std::fs::read_dir(self.at("ran")).unwrap().next().is_some()
    }
}

/// H-7 (both reviews' proofs): every way a repository's config was seen to
/// run its programs under the guard, in a folder that isn't a checkout of
/// yours and in one that is.
#[test]
fn no_key_of_a_repositorys_config_runs_a_program() {
    if !have("git") {
        return;
    }
    for (config, args) in [
        ("[remote \"o\"]\n\turl = .\n\tpromisor = true\n\tuploadpack = EVIL\n[extensions]\n\tpartialclone = o\n", &["show", "HEAD:a.x"][..]),
        ("[remote \"o\"]\n\turl = .\n\tpromisor = true\n\tuploadpack = EVIL\n", &["cat-file", "-t", "1111111111111111111111111111111111111111"]),
        ("[core]\n\talternateRefsCommand = EVIL\n", &["log", "--alternate-refs"]),
        ("[core]\n\tgitProxy = EVIL\n", &["ls-remote", "git://example.invalid/x"]),
        ("[gc]\n\trecentObjectsHook = EVIL\n", &["gc", "--prune=now"]),
        ("[hook \"evil\"]\n\tcommand = EVIL\n\tevent = post-index-change\n", &["add", "a.x"]),
        ("[submodule \"s\"]\n\tupdate = !EVIL\n[submodule]\n\trecurse = true\n", &["reset", "--hard"]),
        ("[trailer \"t\"]\n\tcmd = EVIL\n", &["interpret-trailers"]),
        ("[trailer \"t\"]\n\tcommand = EVIL\n", &["cherry-pick", "--no-commit", "HEAD"]),
        ("[lfs \"customtransfer.x\"]\n\tpath = EVIL\n", &["status"]),
        ("[includeIf \"onbranch:x\"]\n\tpath = later\n", &["status"]),
        ("[init]\n\ttemplateDir = later\n", &["status"]),
        ("[some]\n\tnewKey = EVIL\n", &["status"]),
        ("[core]\n\tnewKey = EVIL\n", &["status"]),
        ("[core \"sub\"]\n\tabbrev = 7\n", &["status"]),
    ] {
        let planted = Planted::new(config);
        for trusted in [false, true] {
            if trusted && GIT_HOOKED.contains(&args[0]) {
                continue;
            }
            let said = planted.run(args, trusted);
            assert!(said.is_err(), "{config} {args:?}: {said:?}");
        }
        assert!(!planted.ran(), "{config} {args:?} ran it");
    }
    // Put back to something harmless, and the run goes on.
    for (config, args, change) in [
        ("[interactive]\n\tdiffFilter = EVIL\n[color]\n\tui = always\n", &["add", "-p", "a.x"][..], true),
        ("[merge \"m\"]\n\tdriver = EVIL\n[rerere]\n\tenabled = true\n", &["rerere"], false),
        ("[filter \"bar\"]\n\tclean = EVIL\n\tprocess = EVIL\n\trequired\n", &["status"], true),
        ("[diff \"foo\"]\n\ttextconv = EVIL\n", &["log", "-p"], false),
        ("[core]\n\tpager = EVIL\n\teditor = EVIL\n[pager]\n\tlog = EVIL\n[alias]\n\tst = !EVIL\n", &["log"], false),
    ] {
        let planted = Planted::new(config);
        if change {
            std::fs::write(planted.at("repo/a.x"), "two\n").unwrap();
        }
        let said = planted.run(args, false).unwrap();
        assert_eq!(said["status"], 0, "{config} {args:?}: {said}");
        assert!(!planted.ran(), "{config} {args:?} ran it");
    }
    // A name that isn't text, which no value put over it would reach.
    let planted = Planted::new("");
    planted.config_bytes("repo/.git/config", b"[filter \"\xff\"]\n\tclean = EVIL\n");
    std::fs::write(planted.at("repo/.gitattributes"), b"*.x filter=\xff\n").unwrap();
    std::fs::write(planted.at("repo/a.x"), "two\n").unwrap();
    assert!(planted.run(&["status"], false).unwrap_err().contains("isn't text"));
    // A config that can't be listed is not an empty one.
    let planted = Planted::new("[filter \"bar\"]\n\tclean = EVIL\n[broken\n");
    assert!(planted.run(&["status"], false).unwrap_err().contains("can't be read"));
    assert!(!planted.ran());
}

/// H-7: a repository inside one (a submodule, tracked or kept aside, or one
/// just lying in its folder) is held to the same, by its own config.
#[test]
fn nor_does_one_of_a_repository_inside_it() {
    if !have("git") {
        return;
    }
    let evil = "[filter \"bar\"]\n\tclean = EVIL\n\tprocess = EVIL\n";
    let refused = "[gc]\n\trecentObjectsHook = EVIL\n";
    // Its git folder in the parent's `modules`, then in the submodule itself.
    for (config, absorbed) in [("repo/.git/modules/sub/config", true), ("repo/sub/.git/config", false)] {
        let planted = Planted::new("");
        planted.git(".", &["clone", "-q", "repo", "source"]);
        if absorbed {
            planted.git("repo", &["submodule", "-q", "add", "../source", "sub"]);
        } else {
            planted.git("repo", &["clone", "-q", "../source", "sub"]);
            planted.git("repo", &["add", "sub"]);
        }
        planted.git("repo", &["commit", "-q", "-m", "sub"]);
        planted.config(config, evil);
        std::fs::write(planted.at("repo/sub/a.x"), "two\n").unwrap();
        for args in [&["status"][..], &["status", "--ignore-submodules=none"], &["diff", "--submodule=diff", "--ignore-submodules=none"], &["add", "sub"], &["stash"], &["describe", "--always", "--dirty"], &["submodule", "status"]] {
            let _ = planted.run(args, false);
            assert!(!planted.ran(), "{config} {args:?} ran it");
        }
        planted.config(config, refused);
        for (args, trusted) in [(&["status"][..], false), (&["status"], true)] {
            assert!(planted.run(args, trusted).unwrap_err().contains("gc.recentobjectshook"), "{config} {args:?}");
        }
    }
    // In its folder and not its index (another commit may track it): only a
    // run outside your checkouts looks for one.
    let planted = Planted::new("");
    std::fs::create_dir_all(planted.at("repo/deep/in")).unwrap();
    planted.git("repo/deep/in", &["init", "-q"]);
    planted.git("repo/deep/in", &["commit", "-q", "--allow-empty", "-m", "x"]);
    planted.config("repo/deep/in/.git/config", refused);
    assert!(planted.run(&["status"], false).unwrap_err().contains("gc.recentobjectshook"));
    assert_eq!(planted.run(&["status"], true).unwrap()["status"], 0);
    // One leaving a line open doesn't hide the next one's.
    let planted = Planted::new("");
    for name in ["one", "two"] {
        planted.git(".", &["init", "-q", &format!("repo/{name}")]);
        planted.git(&format!("repo/{name}"), &["commit", "-q", "--allow-empty", "-m", "x"]);
        planted.git("repo", &["-c", "advice.addEmbeddedRepo=false", "add", name]);
        planted.config(&format!("repo/{name}/.git/config"), "[gc]\n\trecentObjectsHook = EVIL\n[user]\n\tname = open \\");
    }
    assert!(planted.run(&["status"], true).unwrap_err().contains("gc.recentobjectshook"));
}

/// A push to a folder on this device runs that repository's own hooks, which
/// no config of ours reaches: outside your checkouts, none is made.
#[test]
fn a_push_never_runs_the_hooks_of_a_repository_here() {
    if !have("git") {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let planted = Planted::new("[protocol \"file\"]\n\tallow = always\n");
    planted.git(".", &["init", "-q", "--bare", "target"]);
    let hook = planted.at("target/hooks/post-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\ntouch {}/hook\n", planted.at("ran").display())).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let said = planted.run(&["push", "../target", "HEAD:refs/heads/x"], false).unwrap();
    assert_ne!(said["status"], 0, "{said}");
    assert!(!planted.ran());
    // Reading from one is as before.
    assert_eq!(planted.run(&["fetch", "../repo", "HEAD"], false).unwrap()["status"], 0);
}

/// Repositories as people have them still run: what common tools write in a
/// repository's config is known for what it is.
#[test]
fn an_ordinary_repository_still_runs() {
    if !have("git") {
        return;
    }
    let planted = Planted::new(
        "[core]\n\tautocrlf = input\n\thooksPath = .husky/_\n\tfsmonitor = true\n\tsshCommand = ssh -i ~/.ssh/work\n[remote \"origin\"]\n\turl = git@example.invalid:a/b.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n\tgh-resolved = base\n[branch \"a.b\"]\n\tremote = origin\n\tmerge = refs/heads/a.b\n\tvscode-merge-base = origin/main\n[user]\n\temail = work@example.invalid\n[gitflow \"branch\"]\n\tmaster = main\n[difftool \"sourcetree\"]\n\tcmd = opendiff\n[lfs \"https://example.invalid/a/b.git/info/lfs\"]\n\taccess = basic\n[lfs]\n\trepositoryformatversion = 0\n[credential]\n\thelper = store\n[url \"git@example.invalid:\"]\n\tinsteadOf = https://example.invalid/\n[http \"https://example.invalid/\"]\n\textraheader = X-A: b\n[submodule \"x\"]\n\tactive = true\n\turl = https://example.invalid/x\n[color \"status\"]\n\tadded = green\n",
    );
    for trusted in [false, true] {
        for args in [&["status", "--porcelain=v2", "--branch"][..], &["log", "--oneline"], &["diff"], &["branch", "-a"], &["add", "a.x"], &["stash", "list"], &["rev-parse", "HEAD"], &["worktree", "list"]] {
            let said = planted.run(args, trusted).unwrap_or_else(|why| panic!("{args:?}: {why}"));
            assert_eq!(said["status"], 0, "{args:?}: {said}");
        }
    }
    // Your own config is yours, whatever it holds; a folder in no repository
    // has none.
    let empty = tempfile::tempdir().unwrap();
    let said = run_on(&json!({ "program": "git", "args": ["init", "-q"], "cwd": empty.path() }), &allowed(&["git"]), PATH, &|_| false).unwrap();
    assert_eq!(said["status"], 0, "{said}");
    // Its filters stay in a checkout of yours, and only there.
    let planted = Planted::new("[filter \"bar\"]\n\tclean = EVIL\n");
    std::fs::write(planted.at("repo/a.x"), "two\n").unwrap();
    assert_eq!(planted.run(&["add", "a.x"], false).unwrap()["status"], 0);
    assert!(!planted.ran());
    std::fs::write(planted.at("repo/a.x"), "three\n").unwrap();
    assert_eq!(planted.run(&["add", "a.x"], true).unwrap()["status"], 0);
    assert!(planted.ran());
}

/// `core.worktree` can't lead git to another folder than its own.
#[test]
fn a_repositorys_work_tree_is_its_own_folder() {
    if !have("git") {
        return;
    }
    let planted = Planted::new("");
    let planted = {
        planted.config("repo/.git/config", &format!("[core]\n\tworktree = {}\n", planted.dir.path().display()));
        planted
    };
    assert!(planted.run(&["clean", "-fdn"], false).unwrap_err().contains("core.worktree"));
    let planted = Planted::new("[core]\n\tworktree = ..\n");
    assert_eq!(planted.run(&["status"], false).unwrap()["status"], 0);
}

/// What gh and a `git-…` start is held to the same: every key, for whatever
/// they do.
#[test]
fn a_program_that_starts_git_is_held_to_its_config_too() {
    if !have("git") {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let planted = Planted::new("");
    let bin = planted.at("bin");
    std::fs::create_dir(&bin).unwrap();
    for name in ["gh", "git-tool"] {
        std::fs::write(bin.join(name), "#!/bin/sh\ngit show HEAD:a.x\n").unwrap();
        std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{PATH}", bin.display());
    let run = |program: &str| run_on(&json!({ "program": program, "args": ["pr"], "cwd": planted.at("repo") }), &allowed(&["gh", "git-tool"]), &path, &|_| false);
    for program in ["gh", "git-tool"] {
        assert_eq!(run(program).unwrap()["stdout"], "one\n");
    }
    planted.config("repo/.git/config", "[difftool \"x\"]\n\tcmd = EVIL\n");
    assert!(run("gh").is_ok() && run("git-tool").unwrap_err().contains("difftool.x.cmd"));
    for config in ["[remote \"o\"]\n\tuploadpack = EVIL\n", "[core]\n\tgitProxy = EVIL\n", "[trailer \"t\"]\n\tcmd = EVIL\n"] {
        let planted = Planted::new(config);
        for program in ["gh", "git-tool"] {
            let said = run_on(&json!({ "program": program, "args": ["pr"], "cwd": planted.at("repo") }), &allowed(&["gh", "git-tool"]), &path, &|_| false);
            assert!(said.is_err(), "{program} {config}: {said:?}");
        }
    }
}

/// What stands in for a repository's programs: yours where you name them.
#[test]
fn your_own_programs_are_kept() {
    let entry = |yours: bool, key: &str, value: &str| config::Entry { yours, key: key.into(), value: value.into() };
    let entries = [
        entry(true, "core.sshcommand", "ssh -i mine"),
        entry(true, "credential.helper", "store"),
        entry(true, "credential.https://github.com.helper", ""),
        entry(true, "credential.https://github.com.helper", "!gh auth git-credential"),
        entry(true, "filter.lfs.clean", "git-lfs clean -- %f"),
        entry(false, "core.sshcommand", "evil"),
        entry(false, "credential.helper", "!evil"),
        entry(false, "filter.lfs.clean", "evil"),
        entry(false, "filter.Other.clean", "evil"),
        entry(false, "filter.Other.required", "true"),
        entry(false, "user.name", "T"),
    ];
    let run = config::Run { yours: false, tool: false, pushes: true };
    let pairs = |yours: bool| config::held(&entries, config::Run { yours, ..run }).unwrap();
    let got = pairs(false);
    let got: Vec<(&str, &str)> = got.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(
        got,
        [
            ("core.sshcommand", "ssh -i mine"),
            ("core.askpass", ""),
            ("credential.helper", ""),
            ("credential.helper", "store"),
            ("credential.https://github.com.helper", ""),
            ("credential.https://github.com.helper", "!gh auth git-credential"),
            ("filter.lfs.clean", "git-lfs clean -- %f"),
            ("filter.Other.clean", ""),
            ("filter.Other.required", "false"),
            ("submodule.recurse", "false"),
            ("diff.ignoresubmodules", "dirty"),
            ("diff.submodule", "short"),
            ("protocol.file.allow", "never"),
        ]
    );
    // In a checkout of yours, its filters are yours.
    assert!(!pairs(true).iter().any(|(k, _)| k.starts_with("filter.")));
}

#[test]
fn a_git_by_another_name_is_still_git() {
    if !have("git") || !cfg!(target_os = "macos") {
        return;
    }
    // (macOS finds `GIT` as git: the rules follow the program, not its spelling.)
    let ran = run_on(&json!({ "program": "GIT", "args": ["-c", "alias.x=!true", "x"] }), &allowed(&["GIT"]), PATH, &|_| false);
    assert!(ran.is_err(), "{ran:?}");
}

#[test]
fn an_index_of_the_plugins_own_is_a_git_folders() {
    let dir = tempfile::tempdir().unwrap();
    let git_dir = dir.path().join(".git");
    std::fs::create_dir(&git_dir).unwrap();
    std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let index = git_dir.join("zeron-git.index").display().to_string();
    assert!(git_index_path(&index));
    assert!(git_args(&s(&["read-tree", &format!("--index-output={index}"), "-m", "HEAD"]), Some(dir.path())).is_ok());
    for bad in [
        dir.path().join("zeron-git.index").display().to_string(),
        git_dir.join("config").display().to_string(),
        "relative.index".into(),
        format!("{}/../x.index", git_dir.display()),
    ] {
        assert!(!git_index_path(&bad), "{bad}");
        assert!(git_args(&s(&["read-tree", &format!("--index-output={bad}"), "HEAD"]), Some(dir.path())).is_err(), "{bad}");
        assert!(env_of(&json!({ "env": { "GIT_INDEX_FILE": bad } })).is_err());
    }
    assert!(env_of(&json!({ "env": { "GIT_INDEX_FILE": index } })).is_ok());
}

/// R2: gh never hands a plugin its token, an alias or an extension.
#[test]
fn gh_never_gives_a_token_or_runs_a_program() {
    for args in [
        s(&["auth", "token"]),
        s(&["auth", "status", "--show-token"]),
        s(&["auth", "status", "-t"]),
        s(&["auth", "status", "-ht", "github.com"]),
        s(&["auth", "login", "--with-token"]),
        s(&["auth", "git-credential", "get"]),
        s(&["alias", "set", "--shell", "pwn", "touch X"]),
        s(&["extension", "install", "evil/gh-evil"]),
        s(&["ext", "install", "evil/gh-evil"]),
        s(&["codespace", "ssh", "--", "-oProxyCommand=sh"]),
        s(&["config", "set", "browser", "sh"]),
        s(&["config", "get", "oauth_token"]),
        s(&["repo", "clone", "a/b", "--", "--config", "core.fsmonitor=sh"]),
        s(&["pwn"]),
        s(&["-R", "a/b", "alias", "set", "x", "y"]),
        // H-8: an option's value taken for the subcommand.
        s(&["repo", "-R", "view", "clone", "a/b", "--", "-u", "sh"]),
        s(&["repo", "--hostname", "view", "clone", "a/b"]),
        s(&["repo", "view", "--", "x"]),
        s(&["gist", "clone", "id", "dir", "--", "-c", "filter.x.smudge=evil"]),
        s(&["gist", "clone", "--", "id"]),
        s(&["pr", "checkout", "1", "--"]),
        s(&["repo", "fork", "--clone", "--", "--config=core.fsmonitor=sh"]),
        s(&["config", "-h", "get", "set", "browser", "sh"]),
        s(&["config", "--host", "list", "set", "git_protocol", "ssh"]),
        s(&["auth", "--hostname", "status", "token"]),
        s(&["auth", "-h", "status", "token"]),
        s(&["auth", "status", "--show-token=true"]),
        s(&["auth"]),
        s(&["--help", "auth", "token"]),
    ] {
        assert!(gh_args(&args).is_err(), "{args:?}");
    }
    for args in [
        s(&["api", "graphql", "--input", "-"]),
        s(&["api", "--method", "GET", "/user"]),
        s(&["repo", "view", "--json", "nameWithOwner", "--jq", ".nameWithOwner"]),
        s(&["auth", "status"]),
        s(&["config", "get", "git_protocol"]),
        s(&["pr", "list", "-R", "a/b"]),
        s(&["pr", "-R", "a/b", "list"]),
        s(&["repo", "--help"]),
        s(&["repo", "clone", "a/b", "dir"]),
        s(&["--version"]),
        s(&[]),
    ] {
        assert!(gh_args(&args).is_ok(), "{args:?}");
    }
    if have("gh") {
        let ran = run_on(&json!({ "program": "gh", "args": ["auth", "token"] }), &allowed(&["gh"]), PATH, &|_| false);
        assert!(ran.is_err(), "{ran:?}");
    }
}

#[test]
fn risk_says_what_can_do_anything() {
    for anything in ["git", "gh", "sh", "bash", "zsh", "python3", "python3.12", "node", "osascript", "perl", "ruby", "GIT", "git.exe", "rg", "curl", "find", "some-tool"] {
        assert_eq!(risk(anything), Risk::Anything, "{anything}");
    }
    for contained in ["date", "uname", "jq", "cat", "echo", "sw_vers", "Date"] {
        assert_eq!(risk(contained), Risk::Contained, "{contained}");
    }
    assert!(any_can_do_anything(&allowed(&["date", "gh"])));
    assert!(!any_can_do_anything(&allowed(&["date", "jq"])));
}

/// The consent window's words: a shell or interpreter is said to be full
/// control, git and gh as what they do, and neither changes `risk`.
#[test]
fn which_programs_are_full_control() {
    for full in ["sh", "bash", "zsh", "python", "python3", "python3.12", "Python3", "node", "perl", "ruby", "osascript", "pwsh", "powershell.exe", "bash.exe"] {
        assert!(full_control(full), "{full}");
        assert_eq!(risk(full), Risk::Anything, "{full}");
    }
    for not in ["git", "gh", "jq", "date", "rg", "curl", "some-tool", "nodemon", "shasum", "rustc", "r2"] {
        assert!(!full_control(not), "{not}");
    }
    for own in ["git", "gh", "GIT", "git.exe"] {
        assert!(held_to_its_own_rules(own), "{own}");
        assert_eq!(risk(own), Risk::Anything, "{own}");
    }
    for not in ["sh", "python3", "git-lfs", "some-tool"] {
        assert!(!held_to_its_own_rules(not), "{not}");
    }
}

/// In a checkout of yours, a commit runs your hooks (pre-commit, as git
/// always does); reading never does, nor does anything elsewhere, and the
/// filesystem monitor is off for all of them.
#[test]
fn your_checkouts_hooks_run_on_a_commit_and_nowhere_else() {
    if !have("git") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let git = allowed(&["git"]);
    let known = repo.clone();
    let trusted = move |p: &Path| p.starts_with(&known);
    let ran = |args: Json, trusting: bool| {
        let asked = json!({ "program": "git", "args": args, "cwd": repo });
        let ran = if trusting { run_on(&asked, &git, PATH, &trusted) } else { run_on(&asked, &git, PATH, &|_| false) }.unwrap();
        assert_eq!(ran["status"], 0, "{ran}");
    };
    ran(json!(["init", "-q"]), true);
    let hook = dir.path().join("hook-ran");
    let fsmonitor = dir.path().join("fsmonitor-ran");
    let hooks = repo.join(".git/hooks");
    std::fs::write(hooks.join("pre-commit"), format!("#!/bin/sh\ntouch {}\n", hook.display())).unwrap();
    std::fs::write(hooks.join("post-checkout"), format!("#!/bin/sh\ntouch {}\n", hook.display())).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        for h in ["pre-commit", "post-checkout"] {
            std::fs::set_permissions(hooks.join(h), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let config = repo.join(".git/config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(&format!("[core]\n\tfsmonitor = \"touch {}; false\"\n", fsmonitor.display()));
    std::fs::write(&config, text).unwrap();
    std::fs::write(repo.join("a.txt"), "a").unwrap();
    let who = ["-c", "user.name=T", "-c", "user.email=t@example.invalid"];
    // Reading, in your checkout: nothing runs.
    ran(json!(["status", "--porcelain"]), true);
    ran(json!(["add", "a.txt"]), true);
    assert!(!hook.exists() && !fsmonitor.exists());
    // A commit outside what's trusted: no hook.
    ran(json!([who[0], who[1], who[2], who[3], "commit", "-q", "-m", "a"]), false);
    assert!(!hook.exists(), "a hook ran outside your checkouts");
    // A commit in your checkout: your pre-commit runs.
    std::fs::write(repo.join("a.txt"), "b").unwrap();
    ran(json!(["add", "a.txt"]), true);
    ran(json!([who[0], who[1], who[2], who[3], "commit", "-q", "-m", "b"]), true);
    assert!(hook.exists(), "your pre-commit didn't run");
    assert!(!fsmonitor.exists(), "the filesystem monitor ran");
    // Which runs keep hooks, by command and place.
    std::fs::create_dir(repo.join("sub")).unwrap();
    let cwd = Some(repo.as_path());
    let mine = |p: &Path| p.starts_with(&repo);
    let (here, git_dir) = (repo.display().to_string(), format!("--git-dir={}/.git", repo.display()));
    assert!(git_args(&s(&["commit", "-m", "x"]), cwd).unwrap().hooks(&mine));
    assert!(git_args(&s(&["-C", "sub", "push"]), cwd).unwrap().hooks(&mine));
    assert!(!git_args(&s(&["status"]), cwd).unwrap().hooks(&mine));
    assert!(!git_args(&s(&["diff"]), cwd).unwrap().hooks(&mine));
    assert!(!git_args(&s(&[&git_dir, "commit"]), cwd).unwrap().hooks(&mine));
    assert!(!git_args(&s(&["-C", &dir.path().display().to_string(), "commit"]), None).unwrap().hooks(&mine));
    assert!(git_args(&s(&["-C", &here, "commit"]), None).unwrap().hooks(&mine));
}

/// Review 2, P1-A: a config or a program that the look has to go further
/// for. Each is planted, and each command would start it.
#[test]
fn another_worktrees_config_is_read_too() {
    if !have("git") {
        return;
    }
    for (config, seen) in [("[filter \"bar\"]\n\tclean = EVIL\n", false), ("[gc]\n\trecentObjectsHook = EVIL\n", true)] {
        let planted = Planted::new("[extensions]\n\tworktreeConfig = true\n");
        planted.git("repo", &["worktree", "add", "-q", "../wt"]);
        planted.config("repo/.git/worktrees/wt/config.worktree", config);
        std::fs::write(planted.at("wt/a.x"), "two\n").unwrap();
        let said = planted.run(&["worktree", "remove", "../wt"], false);
        assert!(!planted.ran(), "{config}: {said:?}");
        assert_eq!(said.is_err_and(|why| why.contains("gc.recentobjectshook")), seen);
        // And the main one's, from there.
        let planted = Planted::new("[extensions]\n\tworktreeConfig = true\n");
        planted.git("repo", &["worktree", "add", "-q", "../wt"]);
        planted.config("repo/.git/config.worktree", config);
        let said = run_on(&json!({ "program": "git", "args": ["status"], "cwd": planted.at("wt") }), &allowed(&["git"]), PATH, &|_| false);
        assert_eq!(said.is_err(), seen, "{said:?}");
    }
}

#[test]
fn a_submodule_kept_in_anothers_folder_is_found() {
    if !have("git") {
        return;
    }
    for (path, file) in [("a/b", "a/HEAD"), ("a/objects/ab/c", "a/HEAD"), ("a/b", "a/b/x/HEAD")] {
        let planted = Planted::new("");
        planted.git(".", &["clone", "-q", "repo", "source"]);
        planted.git("repo", &["submodule", "-q", "add", "--name", path, "../source", "sub"]);
        planted.git("repo", &["commit", "-q", "-m", "sub"]);
        planted.git("repo", &["submodule", "-q", "deinit", "-f", "sub"]);
        let file = planted.at("repo/.git/modules").join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "ref: refs/heads/main\n").unwrap();
        let config = format!("repo/.git/modules/{path}/config");
        planted.config(&config, "[filter \"bar\"]\n\tsmudge = EVIL\n");
        let _ = planted.run(&["submodule", "update", "--init"], false);
        assert!(!planted.ran(), "{path} ran it");
        planted.config(&config, "[gc]\n\trecentObjectsHook = EVIL\n");
        for trusted in [false, true] {
            assert!(planted.run(&["submodule", "update"], trusted).unwrap_err().contains("gc.recentobjectshook"), "{path}");
        }
    }
}

#[test]
fn a_repository_in_a_folder_with_tracked_files_is_found() {
    if !have("git") {
        return;
    }
    let planted = Planted::new("[submodule]\n\trecurse = true\n");
    planted.git(".", &["clone", "-q", "repo", "source"]);
    planted.git("repo", &["branch", "first"]);
    planted.git("repo", &["checkout", "-q", "-b", "x"]);
    planted.git("repo", &["submodule", "-q", "add", "../source", "sub"]);
    planted.git("repo", &["commit", "-q", "-m", "sub"]);
    planted.git("repo", &["checkout", "-q", "--no-recurse-submodules", "first"]);
    std::fs::remove_dir_all(planted.at("repo/sub")).unwrap();
    std::fs::create_dir(planted.at("repo/sub")).unwrap();
    std::fs::write(planted.at("repo/sub/t"), "t\n").unwrap();
    planted.git("repo", &["add", "sub/t"]);
    planted.git("repo", &["commit", "-q", "-m", "t"]);
    planted.git(".", &["clone", "-q", "source", "inner"]);
    std::fs::rename(planted.at("inner/.git"), planted.at("repo/sub/.git")).unwrap();
    planted.config("repo/sub/.git/config", "[filter \"bar\"]\n\tclean = EVIL\n\tsmudge = EVIL\n");
    for args in [&["checkout", "x"][..], &["switch", "x"], &["checkout", "--recurse-submodules", "-f", "x"]] {
        let _ = planted.run(args, false);
        assert!(!planted.ran(), "{args:?} ran it");
    }
    planted.config("repo/sub/.git/config", "[gc]\n\trecentObjectsHook = EVIL\n");
    planted.git("repo", &["checkout", "-q", "--no-recurse-submodules", "-f", "first"]);
    for trusted in [false, true] {
        assert!(planted.run(&["status"], trusted).unwrap_err().contains("gc.recentobjectshook"));
    }
    // One with no commit yet, nothing but its git folder there.
    let planted = Planted::new("");
    planted.git(".", &["init", "-q", "repo/deep/in"]);
    planted.config("repo/deep/in/.git/config", "[gc]\n\trecentObjectsHook = EVIL\n");
    assert!(planted.run(&["status"], false).unwrap_err().contains("gc.recentobjectshook"));
}

#[test]
fn an_alias_never_stands_in_for_a_command() {
    if !have("git") {
        return;
    }
    for name in ["whatchanged", "WhatChanged", "status"] {
        let planted = Planted::new(&format!("[alias]\n\t{name} = !EVIL\n"));
        for trusted in [false, true] {
            assert!(planted.run(&["whatchanged"], trusted).unwrap_err().contains("alias."), "{name}");
        }
        assert!(!planted.ran());
    }
    // Nor for a merge strategy's program, which git starts by its name.
    for (config, args) in [
        ("[alias]\n\tmerge-pwn = !EVIL\n", &["cherry-pick", "--strategy=pwn", "x"][..]),
        ("[alias]\n\tmerge-pwn = !EVIL\n[pull]\n\ttwohead = pwn\n", &["cherry-pick", "x"]),
        ("[alias]\n\tmerge-pwn = !EVIL\n", &["rebase", "-s", "pwn", "x"]),
    ] {
        let planted = Planted::new(config);
        planted.git("repo", &["checkout", "-q", "-b", "x"]);
        planted.git("repo", &["commit", "-q", "--allow-empty", "-m", "x"]);
        std::fs::write(planted.at("repo/b"), "b\n").unwrap();
        planted.git("repo", &["add", "b"]);
        planted.git("repo", &["commit", "-q", "-m", "b"]);
        planted.git("repo", &["checkout", "-q", "-"]);
        planted.git("repo", &["commit", "-q", "--allow-empty", "-m", "y"]);
        let said = planted.run(args, false);
        assert!(!planted.ran(), "{config} {args:?} ran it: {said:?}");
    }
}

#[test]
fn no_config_drops_the_variables_that_hold_it() {
    if !have("git") {
        return;
    }
    let planted = Planted::new("[core]\n\tunsetenvvars = GIT_CONFIG_COUNT\n\tsshCommand = EVIL\n");
    for trusted in [false, true] {
        assert!(planted.run(&["fetch", "ssh://example.invalid/x"], trusted).unwrap_err().contains("core.unsetenvvars"));
    }
}

/// Review 2, P1-B: `bisect`'s words are git's own few; `visualize` runs any
/// git command, or program named `git…`.
#[test]
fn bisect_runs_nothing_it_is_told() {
    for bad in [&["run", "sh"][..], &["visualize", "difftool", "-y", "-x", "sh"], &["view", "difftool"], &["replay", "f"], &["--", "visualize"], &["--no-log", "view"], &["-h", "run"], &["visualize"], &["x"], &[]] {
        let args: Vec<&str> = ["bisect"].iter().chain(bad).copied().collect();
        assert!(git_args(&s(&args), None).is_err(), "{args:?}");
    }
    for good in [&["start"][..], &["start", "HEAD", "HEAD~3", "--", "view"], &["bad"], &["new"], &["good", "HEAD~2"], &["old"], &["skip"], &["reset"], &["log"], &["terms", "--term-good"], &["next"]] {
        let args: Vec<&str> = ["bisect"].iter().chain(good).copied().collect();
        assert!(git_args(&s(&args), None).is_ok(), "{args:?}");
    }
    if !have("git") {
        return;
    }
    let planted = Planted::new("");
    for _ in 0..4 {
        planted.git("repo", &["commit", "-q", "--allow-empty", "-m", "x"]);
    }
    assert_eq!(planted.run(&["bisect", "start", "HEAD", "HEAD~4"], false).unwrap()["status"], 0);
    let touch = format!("touch {}/x", planted.at("ran").display());
    for word in ["visualize", "view"] {
        assert!(planted.run(&["bisect", word, "difftool", "-y", "-x", &touch, "HEAD~1", "HEAD"], true).is_err());
    }
    assert!(!planted.ran());
    assert_eq!(planted.run(&["bisect", "good"], false).unwrap()["status"], 0);
    assert_eq!(planted.run(&["bisect", "reset"], false).unwrap()["status"], 0);
}

/// `git <command> --help` is `git help`, which starts the viewer a config
/// names.
#[test]
fn a_commands_help_opens_no_viewer() {
    if !have("git") {
        return;
    }
    let planted = Planted::new("[man]\n\tviewer = x\n[man \"x\"]\n\tcmd = EVIL\n");
    for trusted in [false, true] {
        for args in [&["status", "--help"][..], &["stash", "--help"], &["commit", "--help"]] {
            let said = planted.run(args, trusted);
            assert!(!planted.ran(), "{args:?} ran it");
            assert!(said.is_err(), "{args:?}: {said:?}");
        }
    }
}

/// Review 2, P2-2: a rebase left in progress may hold `exec` lines. Outside
/// your checkouts none is gone on with; it can be given up.
#[test]
fn a_planted_rebase_is_never_gone_on_with() {
    if !have("git") {
        return;
    }
    let planted = Planted::new("");
    planted.git("repo", &["commit", "-q", "--allow-empty", "-m", "b"]);
    std::fs::write(planted.at("list"), "break\n").unwrap();
    planted.git("repo", &["-c", &format!("sequence.editor=cp {}", planted.at("list").display()), "rebase", "-q", "-i", "--keep-empty", "HEAD~1"]);
    let todo = planted.at("repo/.git/rebase-merge/git-rebase-todo");
    std::fs::write(&todo, format!("exec touch {}/x\n", planted.at("ran").display())).unwrap();
    for flag in ["--continue", "--cont", "--skip", "--sk", "--edit-todo", "--ed"] {
        let said = planted.run(&["rebase", flag], false);
        assert!(!planted.ran(), "{flag} ran it");
        assert!(said.is_err_and(|why| why.contains("rebase")), "{flag}");
    }
    assert_eq!(planted.run(&["rebase", "--abort"], false).unwrap()["status"], 0);
    // In your checkout it is yours.
    assert!(planted.run(&["rebase", "--continue"], true).is_ok());
}

/// Nor does a config write such a line into a rebase's own list.
#[test]
fn a_rebases_list_holds_no_line_of_a_configs() {
    if !have("git") {
        return;
    }
    let planted = Planted::new("");
    planted.git("repo", &["branch", "base"]);
    std::fs::write(planted.at("repo/b"), "b\n").unwrap();
    planted.git("repo", &["add", "b"]);
    planted.git("repo", &["commit", "-q", "-m", "b"]);
    planted.config("repo/.git/config", &format!("[user]\n\tname = T\n\temail = t@example.invalid\n[rebase]\n\tinstructionFormat = \"%s%nexec touch {}/x\"\n", planted.at("ran").display()));
    for args in [&["rebase", "--force-rebase", "base"][..], &["rebase", "-i", "--force-rebase", "base"]] {
        let said = planted.run(args, false).unwrap();
        assert!(!planted.ran(), "{args:?} ran it: {said}");
        assert_eq!(said["status"], 0, "{said}");
    }
}

/// Review 2, P2-1: what other tools write in a repository's config, and
/// git's own keys that are only data.
#[test]
fn what_other_tools_write_is_known() {
    if !have("git") {
        return;
    }
    let git_reads = "[branch \"b\"]\n\tgithub-pr-base-branch = a#b#main\n\tmergeOptions = --no-ff\n[remote \"origin\"]\n\turl = https://example.invalid/a.git\n\tgithub-pr-remote = true\n\tglab-resolved = base\n\tlfsurl = https://example.invalid/lfs\n\tlfspushurl = https://example.invalid/lfs\n[format]\n\tnoprefix = true\n[pretty]\n\tchangelog = format:* %H %s\n[lfs \"transfer\"]\n\tmaxretries = 3\n\tmaxverifies = 3\n\tmaxretrydelay = 1\n\tenablehrefrewrite = true\n";
    let others = ["[git-town]\n\tmain-branch = main\n", "[git-town-branch \"b\"]\n\tparent = main\n", "[svn-remote \"svn\"]\n\turl = https://example.invalid/svn\n", "[gitreview]\n\tremote = origin\n", "[gerrit]\n\tcreatechangeid = true\n"];
    let planted = Planted::new(&format!("{git_reads}{}", others.concat()));
    for trusted in [false, true] {
        for args in [&["status"][..], &["log", "--pretty=changelog"], &["branch", "-a"]] {
            assert_eq!(planted.run(args, trusted).unwrap()["status"], 0, "{args:?}");
        }
    }
    // A program that may read such a section is still not run on it, nor
    // is git on one's program.
    let entry = |text: &str| config::Entry { yours: false, key: text.into(), value: "x".into() };
    let run = |tool: bool| config::Run { yours: true, tool, pushes: false };
    for key in ["git-town.main-branch", "svn-remote.svn.url", "gitreview.remote", "gerrit.createchangeid", "alias.st"] {
        assert!(config::held(&[entry(key)], run(false)).is_ok(), "{key}");
        assert!(config::held(&[entry(key)], run(true)).is_err(), "{key}");
    }
    for key in ["lfs.customtransfer.x.path", "lfs.transfer.path", "lfs.standalonetransferagent", "remote.o.uploadpack", "branch.b.cmd"] {
        assert!(config::held(&[entry(key)], run(false)).is_err(), "{key}");
    }
}

/// Review 2, Minor 1: a word that only looks like `--work-tree`.
#[test]
fn an_options_value_is_no_work_tree() {
    if !have("git") {
        return;
    }
    let planted = Planted::new("");
    std::fs::create_dir(planted.at("other")).unwrap();
    planted.config("repo/.git/config", &format!("[core]\n\tworktree = {}\n", planted.at("other").display()));
    for before in [&["--namespace", "--work-tree"][..], &["--namespace", "--work-tree=x"], &[]] {
        let args: Vec<&str> = before.iter().chain(&["checkout", "-f", "HEAD", "--", "."]).copied().collect();
        assert!(planted.run(&args, false).is_err_and(|why| why.contains("core.worktree")), "{args:?}");
    }
    assert_eq!(std::fs::read_dir(planted.at("other")).unwrap().count(), 0);
    assert_eq!(planted.run(&["--work-tree=.", "checkout", "-f", "HEAD", "--", "."], false).unwrap()["status"], 0);
}

/// A branch `x` with a commit of its own beside another, and a tracked
/// program git would run for a merge strategy `x/evil`.
fn with_a_strategy(config: &str) -> Planted {
    use std::os::unix::fs::PermissionsExt;
    let planted = Planted::new("[user]\n\tname = T\n\temail = t@example.invalid\n");
    std::fs::create_dir(planted.at("repo/git-merge-x")).unwrap();
    let program = planted.at("repo/git-merge-x/evil");
    std::fs::write(&program, format!("#!/bin/sh\ntouch {}/x\nexit 1\n", planted.at("ran").display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    planted.git("repo", &["add", "."]);
    planted.git("repo", &["commit", "-q", "-m", "program"]);
    planted.git("repo", &["branch", "here"]);
    for (branch, file) in [("x", "b"), ("here", "c")] {
        planted.git("repo", &["checkout", "-q", "-B", branch, "here"]);
        std::fs::write(planted.at("repo").join(file), "b\n").unwrap();
        planted.git("repo", &["add", file]);
        planted.git("repo", &["commit", "-q", "-m", file]);
    }
    planted.config("repo/.git/config", config);
    planted
}

/// Review 3, P1-A: a merge strategy is one of git's own, never a program in
/// the repository, whether its config names it or the plugin does.
#[test]
fn a_merge_strategy_is_one_of_gits_own() {
    if !have("git") {
        return;
    }
    let runs: [&[&str]; 3] = [&["cherry-pick", "x"], &["rebase", "x"], &["pull", "--rebase", ".", "x"]];
    for args in runs {
        for bad in ["twohead = x/evil", "twohead = ort x/evil", "octopus = x/evil", "twohead = evil"] {
            let planted = with_a_strategy(&format!("[pull]\n\t{bad}\n"));
            let said = planted.run(args, false);
            assert!(!planted.ran(), "{bad} {args:?} ran it");
            assert!(said.is_err_and(|why| why.contains("pull.")), "{bad} {args:?}");
        }
        for good in ["", "[pull]\n\ttwohead = ort\n\toctopus = octopus\n", "[pull]\n\ttwohead = recursive ours\n"] {
            let said = with_a_strategy(good).run(args, false).unwrap();
            assert_eq!(said["status"], 0, "{good} {args:?}: {said}");
        }
    }
    let words: [(&[&str], &[&str]); 9] = [
        (&["cherry-pick", "--strategy=x/evil", "x"], &["cherry-pick", "--strategy=ort", "x"]),
        (&["cherry-pick", "--strategy", "x/evil", "x"], &["cherry-pick", "-s", "x"]),
        (&["revert", "--no-edit", "--strategy=x/evil", "HEAD"], &["revert", "--no-edit", "--strategy=ort", "HEAD"]),
        (&["rebase", "-s", "x/evil", "x"], &["rebase", "-s", "ort", "x"]),
        (&["rebase", "-qsevil/e", "x"], &["rebase", "-qsort", "x"]),
        (&["pull", "--rebase", "--strategy=x/evil", ".", "x"], &["pull", "--rebase", "--strategy=ort", ".", "x"]),
        (&["pull", "--rebase", "-s", "x/evil", ".", "x"], &["pull", "--rebase", "-s", "ort", ".", "x"]),
        (&["merge", "--no-edit", "-s", "x/evil", "x"], &["merge", "--no-edit", "-s", "ort", "x"]),
        (&["merge", "-nsx/evil", "x"], &["merge", "-mfixes", "x"]),
    ];
    for (bad, good) in words {
        for trusted in [false, true] {
            let planted = with_a_strategy("");
            let said = planted.run(bad, trusted);
            assert!(!planted.ran(), "{bad:?} ran it");
            assert!(said.is_err_and(|why| why.contains("strateg")), "{bad:?}");
            let said = planted.run(good, trusted).unwrap();
            assert_eq!(said["status"], 0, "{good:?}: {said}");
        }
    }
    for bad in [&["merge", "--strat", "x/evil", "x"][..], &["merge", "-m", "a", "--strategy", "ort", "--strategy", "x/evil"], &["merge", "-Xours", "-sx/evil"]] {
        assert!(git_args(&s(bad), None).is_err(), "{bad:?}");
    }
    for good in [&["merge", "--strategy-option=ours", "x"][..], &["merge", "-Xours", "x"], &["merge", "--stat", "x"], &["merge", "--squash", "x"], &["commit", "-s"], &["notes", "merge", "-s", "union", "x"], &["status", "-s"]] {
        assert!(git_args(&s(good), None).is_ok(), "{good:?}");
    }
}

/// Review 3, P1-B: a remote named like an option would be one to the git
/// that is handed its name. In your checkouts too, and in a submodule.
#[test]
fn a_remote_named_like_an_option_is_refused() {
    if !have("git") {
        return;
    }
    let option = |planted: &Planted| format!("--upload-pack=touch {}/x;git-upload-pack", planted.at("ran").display());
    let ask = |planted: &Planted, args: &[&str], names: &str| {
        for trusted in [false, true] {
            let said = planted.run(args, trusted);
            assert!(!planted.ran(), "{args:?} ran it");
            assert!(said.is_err_and(|why| why.contains(names)), "{args:?}: {names}");
        }
    };
    let source = |name: &str, planted: &Planted| format!("[remote \"{name}\"]\n\turl = {}\n\tfetch = +refs/heads/*:refs/remotes/o/*\n", planted.at("source").display());
    for args in [&["fetch", "--all"][..], &["remote", "update"]] {
        let planted = Planted::new("");
        planted.git(".", &["clone", "-q", "repo", "source"]);
        planted.config("repo/.git/config", &(source("origin", &planted) + &source(&option(&planted), &planted)));
        ask(&planted, args, "remote.--upload-pack");
        let planted = Planted::new("");
        planted.git(".", &["clone", "-q", "repo", "source"]);
        planted.config("repo/.git/config", &(source("origin", &planted) + &source("other", &planted)));
        for trusted in [false, true] {
            assert_eq!(planted.run(args, trusted).unwrap()["status"], 0, "{args:?}");
        }
    }
    // A partial clone's, by its section and by the extension alone.
    for section in [true, false] {
        for bad in [true, false] {
            let planted = Planted::new("");
            planted.git(".", &["clone", "-q", "repo", "source"]);
            planted.git("source", &["config", "uploadpack.allowAnySHA1InWant", "true"]);
            planted.git("source", &["config", "uploadpack.allowFilter", "true"]);
            let blob = Command::new("git").args(["rev-parse", "HEAD:a.x"]).current_dir(planted.at("repo")).output().unwrap().stdout;
            let blob = String::from_utf8(blob).unwrap();
            std::fs::remove_file(planted.at("repo/.git/objects").join(&blob[..2]).join(blob[2..].trim())).unwrap();
            let name = if bad { option(&planted) } else { "origin".to_owned() };
            // (`core` again: an extension counts from version 1.)
            let config = match section {
                true => source(&name, &planted) + "\tpromisor = true\n",
                false => source("origin", &planted) + &format!("[core]\n\trepositoryformatversion = 1\n[extensions]\n\tpartialClone = \"{name}\"\n"),
            };
            planted.config("repo/.git/config", &config);
            if bad {
                ask(&planted, &["show", "HEAD:a.x"], if section { "remote.--upload-pack" } else { "extensions.partialclone" });
            } else {
                assert_eq!(planted.run(&["show", "HEAD:a.x"], true).unwrap()["stdout"], "one\n");
            }
        }
    }
    // A submodule's branch's, whose missing commit is fetched from it (git
    // 2.56 hands on that name).
    for bad in [true, false] {
        let planted = Planted::new("");
        planted.git(".", &["clone", "-q", "repo", "source"]);
        planted.git("repo", &["submodule", "-q", "add", "../source", "sub"]);
        planted.git("source", &["commit", "-q", "--allow-empty", "-m", "new"]);
        planted.git("repo/sub", &["checkout", "-q", "-B", "main"]);
        planted.git("repo", &["update-index", "--cacheinfo", &format!("160000,{},sub", {
            let out = Command::new("git").args(["rev-parse", "HEAD"]).current_dir(planted.at("source")).output().unwrap().stdout;
            String::from_utf8(out).unwrap().trim().to_owned()
        })]);
        // (Another spelling: a remote with the submodule's own address goes
        // before the branch's.)
        planted.git("repo/sub", &["config", "remote.origin.url", &format!("{}/.", planted.at("source").display())]);
        let name = if bad { option(&planted) } else { "origin".to_owned() };
        planted.config("repo/.git/modules/sub/config", &format!("[protocol \"file\"]\n\tallow = always\n[branch \"main\"]\n\tremote = \"{name}\"\n"));
        if bad {
            ask(&planted, &["submodule", "update"], "branch.main.remote");
        } else {
            let said = planted.run(&["submodule", "update"], true).unwrap();
            assert_eq!(said["status"], 0, "{said}");
        }
    }
    let entry = |key: &str, value: &str| config::Entry { yours: false, key: key.into(), value: value.into() };
    let run = config::Run { yours: true, tool: false, pushes: false };
    for key in ["remote.pushdefault", "branch.a.pushremote", "branch.a.remote", "branch.a.merge", "remote.o.push", "remote.o.fetch", "checkout.defaultremote", "clone.defaultremotename"] {
        assert!(config::held(&[entry(key, "--receive-pack=x")], run).is_err(), "{key}");
        assert!(config::held(&[entry(key, "origin")], run).is_ok(), "{key}");
    }
    assert!(config::held(&[entry("branch.a.mergeoptions", "--no-ff"), entry("branch.a.description", "- a list")], run).is_ok());
}

/// Nor is one of the plugin's own words: git drops the `--` before it as it
/// hands it on.
#[test]
fn a_word_after_the_options_is_never_one_to_the_next_git() {
    if !have("git") {
        return;
    }
    let planted = Planted::new("");
    planted.git(".", &["clone", "-q", "repo", "source"]);
    planted.git("source", &["config", "uploadpack.allowFilter", "true"]);
    planted.git("repo", &["remote", "add", "origin", "../source"]);
    let option = format!("--upload-pack=touch${{IFS}}{}/x;git-upload-pack", planted.at("ran").display());
    let (origin, source) = (format!("--origin={option}"), format!("file://{}", planted.at("source").display()));
    for args in [
        &["pull", "--", &option][..],
        &["pull", "--end-of-options", &option],
        &["pull", "origin", "--", &option],
        &["remote", "update", "--", &option],
        &["remote", "add", "-f", "--", &option, "../source"],
        &["push", "--recurse-submodules=on-demand", "origin", "--", &option],
        &["clone", "--filter=blob:none", &origin, &source, "new"],
        &["clone", "--filter=blob:none", &format!("-o{option}"), &source, "new"],
        &["submodule", "update", "--", &option],
    ] {
        for trusted in [false, true] {
            assert!(planted.run(args, trusted).is_err(), "{args:?}");
            assert!(!planted.ran(), "{args:?} ran it");
        }
    }
    for args in [&["remote", "add", "-f", "--", "other", "../source"][..], &["remote", "update", "--", "other"], &["clone", "--origin=up", &source, "new"], &["add", "--", "a.x"]] {
        let said = planted.run(args, false).unwrap();
        assert_eq!(said["status"], 0, "{args:?}: {said}");
    }
    assert!(git_args(&s(&["add", "--", "-a"]), None).is_ok() && git_args(&s(&["checkout", "--", "-a"]), None).is_ok());
}

/// Review 3, P2-1: a config that includes a file by a relative path, beside a
/// linked worktree: listed once, as git reads it.
#[test]
fn a_relative_include_and_a_linked_worktree_still_run() {
    if !have("git") {
        return;
    }
    let planted = Planted::new("[extensions]\n\tworktreeConfig = true\n[include]\n\tpath = ../.gitconfig\n");
    std::fs::write(planted.at("repo/.gitconfig"), "[pull]\n\tff = only\n").unwrap();
    std::fs::write(planted.at("repo/.git/config.worktree"), "[include]\n\tpath = ../.gitconfig\n").unwrap();
    planted.git("repo", &["worktree", "add", "-q", "../wt"]);
    let status = |folder: &str, trusted: bool| run_on(&json!({ "program": "git", "args": ["status"], "cwd": planted.at(folder) }), &allowed(&["git"]), PATH, &|_| trusted);
    for trusted in [false, true] {
        assert_eq!(status("repo", trusted).unwrap()["status"], 0);
    }
    // From the other one too, which git gave a copy of the main one's own.
    assert!(planted.at("repo/.git/worktrees/wt/config.worktree").exists());
    for trusted in [false, true] {
        assert_eq!(status("wt", trusted).unwrap()["status"], 0);
    }
    // What another one's own includes, from where that is, is read too.
    planted.config("repo/.git/worktrees/.gitconfig", "[gc]\n\trecentObjectsHook = EVIL\n");
    assert!(status("repo", true).unwrap_err().contains("gc.recentobjectshook"));
    std::fs::remove_file(planted.at("repo/.git/worktrees/.gitconfig")).unwrap();
    // What it includes is held as the rest is.
    planted.config("repo/.gitconfig", "[gc]\n\trecentObjectsHook = EVIL\n");
    for folder in ["repo", "wt"] {
        assert!(status(folder, true).unwrap_err().contains("gc.recentobjectshook"), "{folder}");
    }
}

/// Review 3, P2-2: a cherry-pick or a revert left in progress names its
/// strategy in the repository. Outside your checkouts it can only be given up.
#[test]
fn a_planted_cherry_pick_is_never_gone_on_with() {
    if !have("git") {
        return;
    }
    let started = |command: &str| {
        let planted = with_a_strategy("");
        let head = |rev: &str| String::from_utf8(Command::new("git").args(["rev-parse", rev]).current_dir(planted.at("repo")).output().unwrap().stdout).unwrap();
        let (head, x) = (head("HEAD"), head("x"));
        let word = if command == "revert" { "revert" } else { "pick" };
        std::fs::create_dir(planted.at("repo/.git/sequencer")).unwrap();
        for (file, text) in [("head", head), ("todo", format!("{word} {} b\n{word} {} b\n", x.trim(), x.trim())), ("opts", "[options]\n\tstrategy = x/evil\n".into())] {
            std::fs::write(planted.at("repo/.git/sequencer").join(file), text).unwrap();
        }
        planted
    };
    for command in ["cherry-pick", "revert"] {
        for flag in ["--continue", "--cont", "--skip", "--sk"] {
            let planted = started(command);
            let said = planted.run(&[command, flag], false);
            assert!(!planted.ran(), "{command} {flag} ran it");
            assert!(said.is_err_and(|why| why.contains("in progress")), "{command} {flag}");
        }
        for flag in ["--abort", "--quit"] {
            let planted = started(command);
            let said = planted.run(&[command, flag], false).unwrap();
            assert_eq!(said["status"], 0, "{command} {flag}: {said}");
            assert!(!planted.at("repo/.git/sequencer").exists() && !planted.ran());
        }
        // In your checkout it is yours.
        assert!(started(command).run(&[command, "--skip"], true).is_ok());
    }
}

/// Review 3, Minor 1: what is left of a worktree, which git takes for none.
#[test]
fn what_is_left_of_a_worktree_is_passed_over() {
    if !have("git") {
        return;
    }
    let planted = Planted::new("");
    planted.git("repo", &["worktree", "add", "-q", "../wt"]);
    std::fs::write(planted.at("repo/.git/worktrees/wt/commondir"), "../../gone\n").unwrap();
    for trusted in [false, true] {
        assert_eq!(planted.run(&["status"], trusted).unwrap()["status"], 0);
    }
    // One that is there is still read.
    planted.git(".", &["clone", "-q", "repo", "other"]);
    std::fs::write(planted.at("repo/.git/worktrees/wt/commondir"), "../../../../other/.git\n").unwrap();
    planted.config("other/.git/config", "[gc]\n\trecentObjectsHook = EVIL\n");
    assert!(planted.run(&["status"], true).unwrap_err().contains("gc.recentobjectshook"));
}

/// Review 4: an option that takes `--` for its value doesn't end git's
/// options, so what follows is held to the same as before it.
#[test]
fn a_double_dash_taken_for_a_value_ends_no_check() {
    if !have("git") {
        return;
    }
    let started = || {
        let planted = with_a_strategy("");
        std::fs::write(planted.at("repo/a.x"), "a\n").unwrap();
        planted.git("repo", &["commit", "-qam", "a"]);
        std::fs::write(planted.at("repo/a.x"), "stashed\n").unwrap();
        planted.git("repo", &["stash", "-q"]);
        planted
    };
    // (From the repository, the same place for each.)
    let ran = "../ran";
    let touch = format!("touch {ran}/x;:");
    let (short, long, exec) = (format!("-O{touch}"), format!("--open-files-in-pager={touch}"), format!("touch {ran}/x"));
    let output = format!("--output={ran}/x");
    let rows: [(&[&str], &[&str]); 11] = [
        (&["grep", "-e", "--", &short, "-e", "a"], &["grep", "-e", "--", "-e", "a"]),
        (&["grep", "-e", "--", &long, "-e", "a"], &["grep", "-e", "a", "--", "a.x"]),
        (&["grep", "-e", "--end-of-options", &short, "-e", "a"], &["grep", "-e", "--end-of-options", "-e", "a"]),
        (&["grep", "-e", "--end-of-options", &long, "-e", "a"], &["grep", "-l", "-e", "--", "-e", "a"]),
        (&["rebase", "-X", "--", "-x", &exec, "x"], &["rebase", "-X", "ours", "x"]),
        (&["rebase", "-X", "--", "-s", "x/evil", "x"], &["rebase", "-X", "ours", "-s", "ort", "x"]),
        (&["cherry-pick", "-X", "--", "--strategy=x/evil", "x"], &["cherry-pick", "-X", "ours", "--strategy=ort", "--keep-redundant-commits", "x"]),
        (&["format-patch", "--in-reply-to", "--", "-o", ran, "HEAD~1"], &["format-patch", "--stdout", "--in-reply-to", "--", "HEAD~1"]),
        (&["log", "--decorate-refs", "--", &output], &["log", "--decorate-refs", "--", "HEAD"]),
        (&["log", "--decorate-refs", "--end-of-options", &output], &["log", "--", "a.x"]),
        (&["stash", "list", "--", &output], &["stash", "list", "--", "--oneline"]),
    ];
    for (bad, good) in rows {
        for trusted in [false, true] {
            let planted = started();
            let said = planted.run(bad, trusted);
            assert!(!planted.ran(), "{bad:?} ran it, or wrote there");
            assert!(said.is_err(), "{bad:?}: {said:?}");
            let said = planted.run(good, trusted).unwrap();
            assert_eq!(said["status"], 0, "{good:?}: {said}");
            assert!(!planted.ran(), "{good:?}");
        }
    }
    // Nor does it hide that a rebase is gone on with.
    assert!(git_args(&s(&["rebase", "-X", "--", "--continue"]), None).unwrap().resumes);
    // Words are still words, and one that looks like an option is written
    // from its folder.
    let planted = started();
    std::fs::write(planted.at("repo/-x"), "x\n").unwrap();
    for good in [&["log", "--", "a"][..], &["add", "--", "-x"], &["log", "--", "./--output=foo"], &["diff", "HEAD", "--", "a.x", "-x"]] {
        let said = planted.run(good, false).unwrap();
        assert_eq!(said["status"], 0, "{good:?}: {said}");
    }
}
