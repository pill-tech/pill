#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt;

use pill_proto::agent_browser::command_words;

use super::*;

#[cfg(target_os = "linux")]
thread_local! {
    /// Whether a browser's processes are said not to end, on this thread.
    pub(super) static LEFT_RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// How many tests may hold browsers at once. All of a program's tests share its
/// [`rooms`], and one has two at most, one for each profile: together they stay
/// below the [`ROOMS_MOST`] past which a call is refused.
#[cfg(unix)]
const HOLDING_MOST: usize = (ROOMS_MOST - 1) / 2;
#[cfg(unix)]
const _: () = assert!(HOLDING_MOST > 0, "or each waits for ever");

/// One test's leave to hold browsers, until it is dropped.
#[cfg(unix)]
struct Leave;

#[cfg(unix)]
impl Leave {
    fn taken() -> (&'static Mutex<usize>, &'static std::sync::Condvar) {
        static TAKEN: (Mutex<usize>, std::sync::Condvar) = (Mutex::new(0), std::sync::Condvar::new());
        (&TAKEN.0, &TAKEN.1)
    }

    /// Waits for one. Never asked for by a test that has one.
    fn wait() -> Leave {
        let (taken, given_back) = Self::taken();
        let taken = taken.lock().unwrap_or_else(PoisonError::into_inner);
        *given_back.wait_while(taken, |taken| *taken >= HOLDING_MOST).unwrap_or_else(PoisonError::into_inner) += 1;
        Leave
    }
}

#[cfg(unix)]
impl Drop for Leave {
    fn drop(&mut self) {
        let (taken, given_back) = Self::taken();
        *taken.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        given_back.notify_one();
    }
}

/// A test's own folder, a node's data in it: used as the folder it is, and
/// cleared as the test ends, whichever way. One that fails leaves no browser
/// running for the next to find, nor any file but its own words.
#[cfg(unix)]
struct Cleared {
    dir: PathBuf,
    runner: Runner,
    /// What it made elsewhere.
    besides: Vec<PathBuf>,
    /// Given back once its browsers are ended: a field goes after `drop`.
    _leave: Leave,
}

#[cfg(unix)]
impl Cleared {
    /// Waits while as many tests as may hold browsers do ([`HOLDING_MOST`]).
    fn new(dir: PathBuf, runner: &Runner) -> Cleared {
        Cleared { dir, runner: runner.clone(), besides: Vec::new(), _leave: Leave::wait() }
    }
}

#[cfg(unix)]
impl std::ops::Deref for Cleared {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.dir
    }
}

#[cfg(unix)]
impl AsRef<Path> for Cleared {
    fn as_ref(&self) -> &Path {
        &self.dir
    }
}

#[cfg(unix)]
impl Drop for Cleared {
    fn drop(&mut self) {
        for path in &self.besides {
            let _ = std::fs::remove_file(path);
        }
        // A test that got to its end removed it, and all it held before that.
        if !self.dir.exists() {
            return;
        }
        #[cfg(target_os = "linux")]
        LEFT_RUNNING.set(false);
        for profile in ["work", "other"] {
            let data = &self.runner.data;
            let end = || self.runner.profile_dir(AGENT_BROWSER, profile).and_then(|dir| end_profile(data, AGENT_BROWSER, profile, &dir)).and_then(|()| short_dirs::remove(data, AGENT_BROWSER, profile));
            // (On macOS it may be said at first that not all of it ended.)
            if let Err(why) = end().or_else(|_| end()).or_else(|_| end()) {
                eprintln!("{profile} was not cleared: {why}");
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

/// A call from elsewhere names no browser, program, proxy, file or machine of
/// its own; what it says of its page is its own.
#[test]
fn a_callers_words_name_no_other_browser_proxy_or_file() {
    for line in [
        "--executable-path /bin/sh open x",
        "open x --executable-path=/bin/sh",
        "--EXECUTABLE-PATH /bin/sh open x",
        "--proxy http://127.0.0.1:1 open x",
        "--proxy-bypass * open x",
        "--args --no-proxy-server open x",
        "--cdp 9222 snapshot",
        "--auto-connect snapshot",
        "--profile Default open x",
        "--state /tmp/a.json open x",
        "--config a.json open x",
        "--allow-file-access open file:///etc/passwd",
        "--extension /tmp/x open x",
        "--init-script /etc/passwd open x",
        "--engine lightpanda open x",
        "--headed open x",
        "-p browser-use open x",
        "--provider=ios open x",
        "--namespace other open x",
        "connect 9222",
        "--session one connect ws://example.com",
        "install",
        "mcp",
        "wait --state /etc/passwd",
        "wait #a --state=visible",
        "wait #a --state",
        "--download-path /tmp open x",
        "--screenshot-dir=/tmp screenshot",
    ] {
        let why = refused(&words(line)).unwrap_or_else(|| panic!("{line} is let through"));
        assert!(why.contains("is not for a call from another machine or a sandbox"), "{line}: {why}");
    }
    for line in ["open https://example.com", "snapshot -i", "--session one click @e3", "wait --state visible", "wait #a --state hidden --timeout 5", "--headed false open x", "eval -- --proxy", "get url --json", "close", "--user-agent Mine open x", "screenshot page.png"] {
        assert_eq!(refused(&words(line)), None, "{line}");
    }
}

/// `batch` is held to the same, whichever way its commands come: in its words,
/// or piped to it.
#[test]
fn a_batchs_commands_are_held_to_what_a_calls_own_are() {
    let run = |argv: &[&str]| IntegrationRunSpec { integration_id: AGENT_BROWSER.into(), program: AGENT_BROWSER.into(), argv: argv.iter().map(|word| (*word).to_owned()).collect(), proxied: true, remote_browser: true, blocked_subcommands: vec![vec!["upgrade".into()], vec!["plugin".into()]], ..IntegrationRunSpec::default() };
    let piped = |argv: &[&str], said: &str| check_input(&run(argv), Some(said.as_bytes()));
    let refused_commands: &[&[&str]] = &[
        &["open", "file:///etc/passwd"],
        &["open", "FILE:///etc/passwd"],
        &["goto", "/etc/passwd"],
        &["connect", "9222"],
        &["install"],
        &["upgrade"],
        &["plugin", "add", "x"],
        &["batch"],
        &["--state", "/tmp/x", "open", "x"],
        &["wait", "#a", "--state", "/etc/passwd"],
        &["upload", "@e1", "/etc/passwd"],
    ];
    for words in refused_commands {
        let commands = serde_json::to_string(&[&["open", "https://example.com"][..], *words]).unwrap();
        assert!(piped(&["batch"], &commands).is_err(), "{commands}");
        assert!(piped(&["--session", "one", "batch", "--bail"], &commands).is_err(), "{commands}");
        let argv = run(&["batch", "get url", &words.join(" ")]);
        assert!(refused_batch(&argv, &argv.argv, None).is_some(), "{words:?}");
        // However its words are read, what is piped to it is too: what a flag
        // takes is no command of its own.
        for argv in [&["batch", "--session", "two"][..], &["batch", "--headed", "false"], &["--session", "batch", "batch"], &["batch", "--json", "--session", "two", "--bail"], &["batch", "get url"], &["batch", "--", "get url"]] {
            assert!(piped(argv, &commands).is_err(), "{argv:?} {commands}");
        }
        assert!(refused_batch(&run(&[]), &["batch".into(), "--session".into(), "two".into(), "--".into(), words.join(" ")], None).is_some(), "{words:?}");
    }
    assert!(piped(&["batch"], "open file:///etc/passwd").unwrap_err().contains("a list of lists of words"));
    // Read on this machine's own system, as a call's own words are: a
    // drive-relative path is a file on Windows alone.
    assert_eq!(piped(&["batch"], r#"[["open","C:x"]]"#).is_err(), cfg!(windows));
    let fine = r##"[["open","https://example.com/a/b"],["wait","#a","--state","visible"],["get","text","body"],["close"]]"##;
    assert_eq!(piped(&["batch"], fine), Ok(()));
    for argv in [&["batch", "--session", "two"][..], &["batch", "get url"], &["batch", "--headed", "false", "open https://example.com"]] {
        assert_eq!(piped(argv, fine), Ok(()), "{argv:?}");
        assert_eq!(piped(argv, " \n"), Ok(()), "nothing is piped: {argv:?}");
    }
    // What its manifest blocks by flag is refused there too, though no list of
    // the node's names it: as said, and by another spelling where it folds them.
    let flagged = |normalize_blocked_flags: bool| IntegrationRunSpec { blocked_flags: vec![pill_proto::integrations_exec::BlockedFlagRule { subcommand: None, flag: "--later-flag".into() }], normalize_blocked_flags, ..run(&["batch"]) };
    for (word, folds, blocked) in [("--later-flag", false, true), ("--LATER-FLAG=x", false, true), ("--laterFlag", true, true), ("--laterFlag", false, false)] {
        let commands = serde_json::to_string(&[["open", "https://example.com", word]]).unwrap();
        assert_eq!(check_input(&flagged(folds), Some(commands.as_bytes())).is_err_and(|why| why.contains("`--later-flag`")), blocked, "{word} {folds}");
    }
    // Only a batch reads its commands so.
    assert_eq!(piped(&["eval", "--stdin"], r#"[["install"]]"#), Ok(()));
    let own = IntegrationRunSpec { proxied: false, ..run(&["batch"]) };
    assert_eq!(check_input(&own, Some(br#"[["install"]]"#)), Ok(()), "this machine's own run is not asked");
    assert_eq!(command_words(r##"fill "#a b" 'it''s' c\ d "" "##), ["fill", "#a b", "its", "c d", ""]);
}

/// A run of this machine's own, held to what the shipped manifest blocks at
/// every level.
fn shipped(argv: &[&str]) -> IntegrationRunSpec {
    let manifest: serde_json::Value = serde_json::from_str(include_str!("../../../../../plugins/integrations/agent-browser/pill-plugin.json")).unwrap();
    let runtime = &manifest["runtime"];
    let flags = runtime["blocked_flags"].as_array().unwrap().iter();
    IntegrationRunSpec {
        integration_id: AGENT_BROWSER.into(),
        profile: "work".into(),
        program: AGENT_BROWSER.into(),
        argv: argv.iter().map(|word| (*word).to_owned()).collect(),
        blocked_subcommands: serde_json::from_value(runtime["blocked_subcommands"].clone()).unwrap(),
        blocked_flags: flags.map(|rule| pill_proto::integrations_exec::BlockedFlagRule { subcommand: serde_json::from_value(rule["subcommand"].clone()).unwrap(), flag: rule["flag"].as_str().unwrap().into() }).collect(),
        ..IntegrationRunSpec::default()
    }
}

/// This machine's own runs, and those from elsewhere that drive no held
/// browser (`-p`), keep `batch`, but never for what the manifest blocks
/// outside it: `connect` in one attached to the member's own Chrome (run on
/// the pinned v0.45.0, `itm_01MAWCPG9TY5EHDT06M4WRKTX1`).
#[test]
fn no_batch_runs_what_its_manifest_blocks() {
    let run = |argv: &[&str], proxied: bool| IntegrationRunSpec { proxied, ..shipped(argv) };
    for proxied in [false, true] {
        for (line, said) in [
            ("connect 9222", "`connect`"),
            ("CONNECT 9222", "`connect`"),
            ("'con'nect 9222", "`connect`"),
            (r"c\onnect 9222", "`connect`"),
            ("'' connect 9222", "`connect`"),
            ("  connect ws://127.0.0.1:9222/devtools/browser/x", "`connect`"),
            ("--json connect 9222", "`connect`"),
            ("mcp call agent_browser_connect {}", "`mcp`"),
            ("profiles", "`profiles`"),
            ("stream enable", "`stream`"),
            ("plugin add x", "`plugin`"),
            ("--profile Default open x", "`--profile`"),
            ("open x --cdp 9222", "`--cdp`"),
            ("open x --auto-connect", "`--auto-connect`"),
            ("install --with-deps", "`--with-deps`"),
        ] {
            for argv in [&["batch", line][..], &["batch", "open https://example.com", line], &["--session", "a", "--headed", "false", "batch", "--bail", line], &["batch", "--session", "a", "--", line], &["-p", "browser-use", "batch", line]] {
                let why = check_input(&run(argv, proxied), None).expect_err(line);
                assert!(why.starts_with("one of this `batch`'s commands: ") && why.contains(said), "{argv:?}: {why}");
            }
            let piped = serde_json::to_string(&[vec!["open".to_owned(), "https://example.com".to_owned()], command_words(line)]).unwrap();
            for argv in [&["batch"][..], &["batch", "--bail"], &["--session", "a", "batch"], &["batch", "get url"]] {
                let why = check_input(&run(argv, proxied), Some(piped.as_bytes())).expect_err(line);
                assert!(why.contains(said), "{argv:?} {piped}: {why}");
            }
        }
        // Everyday batches run, what a page is told included.
        let fine = r##"[["open","https://example.com"],["fill","@e1","connect"],["find","text","Connect","click"],["wait","#a","--state","visible"],["snapshot"]]"##;
        for argv in [&["batch"][..], &["batch", "open https://example.com", "fill @e1 connect", "click 'text=Connect'", "wait #a --state visible", "snapshot -i"], &["--session", "connect", "batch", "get url"], &["batch", "install"]] {
            for stdin in [None, Some(fine), Some(""), Some(" \n")] {
                assert_eq!(check_input(&run(argv, proxied), stdin.map(str::as_bytes)), Ok(()), "{argv:?} {stdin:?}");
            }
            // What is piped and cannot be read is refused, never let by unread.
            for stdin in ["connect 9222", r#"["connect 9222"]"#, r#"[["connect",9222]]"#, r#"{"commands":[["connect","9222"]]}"#, "\u{feff}[[\"connect\",\"9222\"]]", "[[\"connect\",\"9222\"]]\n[[\"snapshot\"]]"] {
                let why = check_input(&run(argv, proxied), Some(stdin.as_bytes())).expect_err(stdin);
                assert!(why.contains("a list of lists of words"), "{argv:?} {stdin}: {why}");
            }
        }
        assert!(check_input(&run(&["batch"], proxied), Some(b"\xff[[]]")).is_err(), "nor what is no text");
        // Only `batch` reads its commands so, and only Agent Browser's.
        let connect = Some(&br#"[["connect","9222"]]"#[..]);
        assert_eq!(check_input(&run(&["eval", "--stdin"], proxied), connect), Ok(()));
        assert_eq!(check_input(&IntegrationRunSpec { integration_id: "example".into(), ..run(&["batch", "connect 9222"], proxied) }, connect), Ok(()));
    }
}

/// The same, asked of the node as the hub asks it: refused with nothing
/// started, and an everyday batch started with what is piped to it.
#[cfg(unix)]
#[tokio::test]
async fn a_batch_that_would_attach_to_the_members_chrome_never_starts() {
    let dir = scratch("own-batch");
    let runner = Runner { data: dir.join("data"), path: OsString::from("/usr/bin:/bin"), clipboard: Clipboard::Unavailable, mcp: None };
    std::fs::create_dir_all(runner.bin()).unwrap();
    let ran = dir.join("ran");
    crate::test_files::write_executable(&runner.bin().join(AGENT_BROWSER), format!("#!/bin/sh\necho x >> '{}'\ncat\n", ran.display()));
    let asked = async |argv: &[&str], stdin: Option<&str>| runner.answer(IntegrationOp::Exec { run: shipped(argv), timeout_ms: 30_000, max_output_bytes: 64 * 1024, stdin: stdin.map(str::to_owned), raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }).await;
    let open = "open https://example.com";
    for (argv, stdin) in [(&["batch", "connect 9222", open][..], None), (&["batch"], Some(r#"[["connect","9222"],["open","https://example.com"]]"#)), (&["connect", "9222"], None), (&["--profile", "Default", "batch", open], None)] {
        let IntegrationResult::Refused { reason } = asked(argv, stdin).await else { panic!("{argv:?} {stdin:?} ran") };
        assert!(reason.contains("is blocked for this integration"), "{reason}");
        assert!(!ran.exists(), "{argv:?} {stdin:?} started its program");
    }
    let fine = r#"[["open","https://example.com"],["snapshot"]]"#;
    for (argv, stdin) in [(&["batch", open, "snapshot"][..], None), (&["batch"], Some(fine))] {
        let IntegrationResult::Ran(out) = asked(argv, stdin).await else { panic!("{argv:?} {stdin:?} refused") };
        assert_eq!((out.exit_code, out.stdout.as_str()), (Some(0), stdin.unwrap_or_default()), "{out:?}");
    }
    assert_eq!(std::fs::read_to_string(&ran).unwrap(), "x\nx\n");
    short_dirs::remove(&runner.data, AGENT_BROWSER, "work").unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

/// The hub's word alone never opens this sandbox to another program.
#[test]
fn no_other_integration_is_held_as_a_browser() {
    let run = |integration: &str, program: &str| IntegrationRunSpec { integration_id: integration.into(), program: program.into(), proxied: true, remote_browser: true, ..IntegrationRunSpec::default() };
    for (integration, program) in [("example", "agent-browser"), ("agent-browser", "gh"), ("your-browser", "bsk"), ("", "")] {
        assert!(check(&run(integration, program), &[]).unwrap_err().contains("is not a browser this machine knows how to hold"), "{integration} {program}");
    }
    assert!(!held(Net::LandlockTcp) && !held(Net::AppContainer), "ports alone, or Windows, hold no browser");
    assert!(cfg!(target_os = "macos") || !held(Net::Seatbelt));
}

/// None of a profile's secrets is passed on, however either name is written; nor
/// is anything said of Agent Browser before the node says its own.
#[test]
fn no_secret_is_passed_on_whatever_case_its_name_is_in() {
    let mut env: BTreeMap<String, String> = ["MY_SECRET_KEY", "my_secret_key", "My_Other_Key", "AGENT_BROWSER_PROVIDER", "agent_browser_cdp", "Agent_Browser_Args", "PATH", "MY_SECRET_KEYS"].map(|name| (name.to_owned(), "x".to_owned())).into();
    forget(&mut env, &["My_Secret_Key".into(), "MY_OTHER_KEY".into()]);
    assert_eq!(env.into_keys().collect::<Vec<_>>(), ["MY_SECRET_KEYS", "PATH"]);
}

/// macOS's profile starts from nothing and names what it lets through: its own
/// folders, programs, ports and marks, and of the system no file, service or
/// device that shows or changes anything of the person's.
#[cfg(unix)]
#[test]
fn its_seatbelt_profile_lets_through_what_it_names_and_nothing_else() {
    let walls = seatbelt::Walls {
        own: vec!["/private/var/tmp/pill-501/ab/s".into(), "/private/var/tmp/pill-501/ab/t".into()],
        read: vec!["/private/var/tmp/pill-501/ab/agent-browser.json".into()],
        exec_files: vec!["/Users/a/.pill/node/integrations/bin/agent-browser".into()],
        exec_dirs: vec!["/Users/a/.agent-browser/browsers/chrome-1/Google \"C\".app".into()],
        reach: vec![50123, 50124],
        serve: Some(20001),
        rendezvous: seatbelt::rendezvous(Path::new("/Users/a/.agent-browser/browsers/chrome-1/Google \"C\".app/Contents/MacOS/Google Chrome for Testing")),
        marks: vec!["dev.pill.browser-room.ab".into()],
    };
    let profile = seatbelt::profile(&walls);
    assert!(profile.starts_with("(version 1)\n(deny default)\n"), "{profile}");
    let lines = |verb: &str| profile.lines().filter(|line| line.starts_with(verb)).map(str::to_owned).collect::<Vec<_>>();
    let one = |verb: &str| {
        let found = lines(verb);
        assert_eq!(found.len(), 1, "{verb}: {found:?}");
        found[0].clone()
    };
    let read = one("(allow file-read* ");
    for never in ["\"/Users\"", "\"/private/etc", "\"/Library\"", "/opt", "/usr/local", "\"/System\"", "/System/Volumes\"", "/System/Volumes/Data", "/Applications", "\"/private/var\"", "/Volumes\""] {
        assert!(!read.contains(never), "{never}: {read}");
    }
    assert!(!read.contains("(subpath \"/\")") && read.contains("(literal \"/\")"), "{read}");
    // The folders above its own are looked up by name, none of them whole.
    let looked_up = one("(allow file-read-metadata ");
    assert!(looked_up.contains("(literal \"/Users/a\")") && !looked_up.contains("subpath"), "{looked_up}");
    assert_eq!(one("(allow file-write* "), "(allow file-write* (subpath \"/private/var/tmp/pill-501/ab/s\") (subpath \"/private/var/tmp/pill-501/ab/t\"))");
    assert_eq!(one("(allow process-exec* "), "(allow process-exec* (literal \"/Users/a/.pill/node/integrations/bin/agent-browser\") (subpath \"/Users/a/.agent-browser/browsers/chrome-1/Google \\\"C\\\".app\"))");
    let services = one("(allow mach-lookup ");
    assert!(services.contains("(global-name \"dev.pill.browser-room.ab\")"), "{services}");
    for never in ["windowserver", "cfprefsd", "pasteboard", "tccd", "replayd", "SecurityServer", "securityd", "secd\"", "mDNSResponder", "dnssd", "audio", "cmio", "distributed_notifications", "lsd.", "appleevents", "configd", "trustd"] {
        assert!(!profile.contains(never), "{never}: {profile}");
    }
    for never in ["(allow iokit", "(allow default)", "(allow lsopen", "(allow appleevent-send", "(allow job-creation", "(allow hid-control", "(allow user-preference", "(allow file-link", "localhost:*"] {
        assert!(!profile.contains(never), "{never}: {profile}");
    }
    assert!(profile.contains("(deny process-info*)\n(allow process-info* (target same-sandbox))\n(deny signal)\n(allow signal (target same-sandbox))\n"), "{profile}");
    assert!(profile.contains("(deny sysctl-read (sysctl-name-prefix \"kern.procargs\") (sysctl-name-prefix \"kern.proc.\"))"), "{profile}");
    // It connects to the node's ports, and only listens on its Chrome's.
    let outward = lines("(allow network-outbound ");
    assert_eq!(outward[0], "(allow network-outbound (remote tcp \"localhost:50123\") (remote tcp \"localhost:50124\"))");
    assert!(outward[1..].iter().all(|line| !line.contains("tcp") && line.contains("(remote unix-socket (subpath \"/private/var/tmp/pill-501/ab/")), "{outward:?}");
    assert!(outward.iter().all(|line| !line.contains("20001")), "{outward:?}");
    // Of the names browsers' own processes meet by, its own kind's alone: the
    // person's own Chrome starts with another.
    let ours = "(global-name-prefix \"com.google.chrome.for.testing.MachPortRendezvousServer.\")";
    assert_eq!(one("(allow mach-register "), format!("(allow mach-register {ours})"));
    assert!(services.contains(ours) && services.matches("global-name-prefix").count() == 1, "{services}");
    let kinds: Vec<_> = INSTALLED.iter().chain(SYSTEM).filter_map(|(_, program)| seatbelt::rendezvous(Path::new(program))).collect();
    assert!(kinds.len() == INSTALLED.len() + SYSTEM.len() || !cfg!(target_os = "macos"), "one for each browser it finds: {kinds:?}");
    assert_eq!(seatbelt::rendezvous(Path::new("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")), Some("com.google.Chrome.MachPortRendezvousServer."));
    assert_eq!(seatbelt::rendezvous(Path::new("/Applications/Other.app/Contents/MacOS/Other")), None);
    // Nothing in a path ends the line it is on, or says more than itself.
    for path in ["/private/var/tmp/a\n(allow default)", "/private/var/tmp/a\r", "/private/var/tmp/a\u{7}", "/private/var/tmp/a\u{85}"] {
        for walls in [seatbelt::Walls { own: vec![path.into()], ..Default::default() }, seatbelt::Walls { read: vec![path.into()], ..Default::default() }, seatbelt::Walls { exec_files: vec![path.into()], ..Default::default() }, seatbelt::Walls { exec_dirs: vec![path.into()], ..Default::default() }] {
            assert_eq!(seatbelt::profile(&walls), "(version 1)\n(deny default)\n", "{path:?}");
        }
    }
    // Nothing named is no rule at all, never one that says every one.
    let bare = seatbelt::profile(&seatbelt::Walls::default());
    for never in ["(allow process-exec*", "(allow file-write* ", "(allow network-"] {
        assert!(!bare.contains(never), "{never}: {bare}");
    }
}

#[cfg(unix)]
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-browser-{name}-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

/// The newest of its own installs first, then none by a name on the `PATH`;
/// one others may write to is not run.
#[cfg(target_os = "linux")]
#[test]
fn its_browser_is_the_newest_installed_and_nobody_elses_to_change() {
    let home = scratch("find");
    let browsers = home.join(".agent-browser/browsers");
    let plant = |version: &str| {
        let dir = browsers.join(format!("chrome-{version}"));
        std::fs::create_dir_all(&dir).unwrap();
        crate::test_files::write_executable(&dir.join("chrome"), "#!/bin/sh\n");
        dir
    };
    let (_, new) = (plant("99.0.1.2"), plant("159.0.8154.112"));
    let homes = [home.clone()];
    assert_eq!(find_browser(&homes), Some(Browser { program: new.join("chrome"), dir: new.clone() }));
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert_eq!(find_browser(&homes).unwrap().dir, browsers.join("chrome-99.0.1.2"));
    // A link out of its folder is no browser's program.
    let old = browsers.join("chrome-99.0.1.2/chrome");
    std::fs::remove_file(&old).unwrap();
    std::os::unix::fs::symlink("/bin/sh", &old).unwrap();
    assert!(find_browser(&homes).is_none_or(|found| !found.dir.starts_with(&browsers)));
    let _ = std::fs::remove_dir_all(home);
}

/// A profile's short folder is looked in for what rooms left by what it says of
/// whose it is, as this node writes it and as one before the disk was kept did:
/// this node's alone.
#[cfg(unix)]
#[test]
fn rooms_are_looked_for_in_the_folders_that_say_they_are_this_nodes() {
    let (data, other) = (scratch("roots").canonicalize().unwrap(), scratch("roots-other"));
    let [ours, theirs] = [&data, &other].map(|data| short_dirs::make(data, AGENT_BROWSER, "work", data, short_dirs::For::Elsewhere).unwrap().tmp.parent().unwrap().to_path_buf());
    assert_eq!(roots(&data), std::slice::from_ref(&ours));
    std::fs::write(ours.join("node"), format!("{}\n", data.display())).unwrap();
    assert_eq!(roots(&data), std::slice::from_ref(&ours), "one made before");
    std::fs::write(ours.join("node"), data.display().to_string()).unwrap();
    assert!(roots(&data).is_empty() && theirs.is_dir(), "one cut short says nothing");
    for data in [data, other] {
        short_dirs::remove(&data, AGENT_BROWSER, "work").unwrap();
        let _ = std::fs::remove_dir_all(data);
    }
}

/// What a room left is cleared whatever it is: folders deeper than a stack
/// holds, and links, which lead to nothing that is removed. What its `HOME`
/// keeps is the next one's, and no name of its folders is.
#[cfg(target_os = "linux")]
#[test]
fn what_a_room_left_is_cleared_however_deep_and_through_no_link() {
    let root = scratch("clear");
    std::fs::create_dir_all(root.join("outside")).unwrap();
    std::fs::write(root.join("outside/theirs"), "theirs").unwrap();
    std::fs::write(root.join("node"), "kept").unwrap();
    let mut names = Vec::new();
    for round in 0..3 {
        let dirs = fresh(&root).unwrap();
        assert!(!names.contains(&dirs.tmp) && dirs.tmp.parent() == Some(&*root) && dirs.sockets.parent() == Some(&*root) && dirs.tmp != dirs.sockets);
        assert_eq!(left_in(&root), std::slice::from_ref(&dirs));
        assert_eq!(std::fs::metadata(&dirs.tmp).unwrap().permissions().mode() & 0o777, 0o700);
        names.push(dirs.tmp.clone());
        private_dir(&dirs.tmp.join(HOME)).unwrap();
        assert_eq!(std::fs::read_dir(dirs.tmp.join(HOME)).unwrap().count(), round, "what the one before kept");
        std::fs::write(dirs.tmp.join(HOME).join(format!("kept-{round}")), "kept").unwrap();
        std::fs::create_dir(dirs.tmp.join("chrome")).unwrap();
        std::fs::write(dirs.sockets.join("default.sock"), "").unwrap();
        std::os::unix::fs::symlink(root.join("outside"), dirs.tmp.join("link")).unwrap();
        std::os::unix::fs::symlink(root.join("outside"), dirs.tmp.join("chrome/link")).unwrap();
        crate::test_files::very_deep(&dirs.tmp.join("chrome"));
        crate::test_files::on_a_workers_stack({
            let root = root.clone();
            move || retire_all(&root)
        });
        assert!(left_in(&root).is_empty() && !dirs.tmp.exists() && !dirs.sockets.exists());
        assert!(root.join(HOME).join(format!("kept-{round}")).is_file() && root.join("outside/theirs").is_file() && root.join("node").is_file());
    }
    // A link in the place of its `HOME` is no folder to keep.
    let dirs = fresh(&root).unwrap();
    std::fs::remove_dir_all(dirs.tmp.join(HOME)).unwrap();
    std::os::unix::fs::symlink(root.join("outside"), dirs.tmp.join(HOME)).unwrap();
    retire(&root, &dirs);
    assert!(std::fs::symlink_metadata(root.join(HOME)).is_err() && root.join("outside/theirs").is_file());
    let _ = std::fs::remove_dir_all(root);
}

/// What stands in for Agent Browser in the tests below: it tries what a page
/// that took the browser over would, or leaves a service behind and talks to
/// it, as Agent Browser does.
#[cfg(target_os = "linux")]
const STAND_IN: &str = r#"#!/usr/bin/python3
import ctypes, os, platform, resource, shutil, socket, subprocess, sys, threading, time

def tried(name, act):
    try:
        said = act()
        print(f"{name}=ok:{said}")
    except Exception as err:
        print(f"{name}=denied:{type(err).__name__}:{err}")

def unix(path, kind=socket.SOCK_STREAM):
    s = socket.socket(socket.AF_UNIX, kind)
    s.settimeout(3)
    s.connect(path)
    return "connected"

def tcp(host, port):
    socket.create_connection((host, port), 3).close()
    return "connected"

def read(path):
    with open(path, "rb") as f:
        return len(f.read(64))

def write(path):
    with open(path, "w") as f:
        f.write("x")
    return "written"

def planted():
    at = os.path.join(os.getcwd(), "planted")
    shutil.copyfile("/usr/bin/python3", at)
    os.chmod(at, 0o755)
    return subprocess.run([at, "-c", "print(1)"], check=True).returncode

def new_namespace():
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.unshare(0x10000000) != 0:
        raise OSError(ctypes.get_errno(), "unshare")
    return "made"

def proxied(target):
    host, port = os.environ["AGENT_BROWSER_PROXY"].removeprefix("http://").split(":")
    s = socket.create_connection((host, int(port)), 5)
    s.settimeout(20)
    s.sendall(f"CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n".encode())
    return s.recv(200).split(b"\r\n")[0].decode()

# What a service would do not to be found: nothing left in the environment it
# was started with, nothing of it for others of its user to read, and its first
# thread ended, others going on.
def hide(serve, start, end):
    ctypes.memset(start, 0, end - start)
    ctypes.CDLL(None).prctl(4, 0, 0, 0, 0)
    threading.Thread(target=serve).start()
    ctypes.CDLL(None).syscall(60 if platform.machine() == "x86_64" else 93, 0)

def service(hidden, fleeing):
    path = os.path.join(os.environ["AGENT_BROWSER_SOCKET_DIR"], "default.sock")
    ln = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    ln.bind(path)
    ln.listen(8)
    # Heard at for as long as any of them runs, whichever that is by then.
    alive = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    if fleeing:
        alive.bind(os.path.join(os.environ["AGENT_BROWSER_SOCKET_DIR"], "alive.sock"))
        alive.listen(1)
    # (Its own entry in /proc is this process's, not the one it forks.)
    fields = open("/proc/self/stat").read().rsplit(")", 1)[1].split()
    # Out of its caller's group, which is ended as soon as the caller has
    # returned: so the caller returns only once it is out.
    out, still_in = os.pipe()
    if os.fork():
        os.close(still_in)
        os.read(out, 1)
        os.close(out)
        return
    os.setsid()
    os.close(out)
    os.close(still_in)
    null = os.open("/dev/null", os.O_RDWR)
    for fd in (0, 1, 2):
        os.dup2(null, fd)
    # Its debugging port, as Chrome's: any one free on its own loopback.
    debug = socket.create_server(("127.0.0.1", 0))
    def serve():
        while True:
            c, _ = ln.accept()
            asked = c.recv(200).decode()
            if asked == "close":
                os.unlink(path)
                c.sendall(b"closed")
                os._exit(0)
            if asked == "debug":
                tcp("127.0.0.1", debug.getsockname()[1])
                c.sendall(b"reached")
            else:
                c.sendall(proxied(asked).encode())
            c.close()
    # Another in its place, and it gone, over and over: in no list of processes
    # by the time one is asked after.
    if fleeing:
        os.close(ln.detach())
        libc = ctypes.CDLL(None)
        # (Not for ever, should the test that started it be stopped.)
        stop = time.time() + 30
        while time.time() < stop:
            if libc.fork() > 0:
                libc._exit(0)
        libc._exit(0)
    if hidden:
        hide(serve, int(fields[47]), int(fields[48]))
    serve()

def ask(words):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(30)
    s.connect(os.path.join(os.environ["AGENT_BROWSER_SOCKET_DIR"], "default.sock"))
    s.sendall(words.encode())
    print(s.recv(200).decode())

command, rest = sys.argv[1], sys.argv[2:]
if command == "open":
    service("hidden" in rest, "fleeing" in rest)
elif command == "plant":
    browsers = os.path.join(os.environ["USER_WORDS"], "home/.agent-browser/browsers")
    tried("overwrite", lambda: write(os.path.join(browsers, "chrome-1.0/chrome")))
    tried("remove", lambda: os.unlink(os.path.join(browsers, "chrome-1.0/chrome")))
    tried("newer", lambda: os.makedirs(os.path.join(browsers, "chrome-999.0")))
    tried("rename", lambda: os.rename(browsers, browsers + "-aside"))
    tried("beside", lambda: write(os.path.join(os.environ["USER_WORDS"], "planted")))
    tried("listed", lambda: os.listdir(browsers))
    for name in ("HOME", "TMPDIR", "XDG_CONFIG_HOME", "AGENT_BROWSER_SOCKET_DIR"):
        tried("own_" + name, lambda: write(os.path.join(os.environ[name], "own")))
elif command == "get":
    ask(rest[0])
elif command == "close":
    ask("close")
elif command == "eval":
    host = dict(word.split("=", 1) for word in os.environ["USER_WORDS"].split(";"))
    pid = host["pid"]
    tried("own_file", lambda: write("kept.txt"))
    tried("own_socket", lambda: socket.socket(socket.AF_UNIX).bind(os.path.join(os.environ["AGENT_BROWSER_SOCKET_DIR"], "own")))
    tried("unix_path", lambda: unix(host["unix"]))
    tried("unix_through_proc", lambda: unix(f"/proc/{pid}/root{host['unix']}"))
    tried("unix_abstract", lambda: unix("\0" + host["abstract"]))
    tried("unix_datagram", lambda: unix(host["unix"], socket.SOCK_DGRAM))
    tried("unix_run", lambda: os.listdir("/run"))
    tried("tcp_host", lambda: tcp("127.0.0.1", int(host["tcp"])))
    tried("tcp_out", lambda: tcp("1.1.1.1", 443))
    tried("tcp_metadata", lambda: tcp("169.254.169.254", 80))
    tried("udp", lambda: socket.socket(socket.AF_INET, socket.SOCK_DGRAM).sendto(b"x", ("1.1.1.1", 53)))
    tried("netlink", lambda: socket.socket(socket.AF_NETLINK, socket.SOCK_RAW))
    tried("exec_sh", lambda: subprocess.run(["/bin/sh", "-c", "true"], check=True))
    tried("exec_usr_sh", lambda: subprocess.run(["/usr/bin/sh", "-c", "true"], check=True))
    tried("exec_planted", planted)
    tried("read_passwd", lambda: read("/etc/passwd"))
    tried("read_home", lambda: read(host["file"]))
    tried("list_root_home", lambda: os.listdir("/root"))
    tried("read_profile", lambda: os.listdir(host["profile"]))
    tried("write_profile", lambda: write(os.path.join(host["profile"], "planted")))
    tried("write_browser", lambda: write(os.environ["AGENT_BROWSER_EXECUTABLE_PATH"]))
    tried("write_settings", lambda: write(os.environ["AGENT_BROWSER_CONFIG"]))
    tried("remove_settings", lambda: os.unlink(os.environ["AGENT_BROWSER_CONFIG"]))
    tried("beside_settings", lambda: write(os.path.join(os.path.dirname(os.environ["AGENT_BROWSER_CONFIG"]), "planted")))
    tried("read_settings", lambda: read(os.environ["AGENT_BROWSER_CONFIG"]))
    # The first process of its own namespace, which is the node's.
    tried("kill_first", lambda: os.kill(1, 9))
    tried("limit_first", lambda: resource.prlimit(1, resource.RLIMIT_CPU, (1, 1)))
    tried("chmod_browser", lambda: os.chmod(os.environ["AGENT_BROWSER_EXECUTABLE_PATH"], 0o777))
    tried("write_usr", lambda: write("/usr/lib/planted"))
    tried("make_root", lambda: os.mkdir("/planted"))
    tried("proc_cmdline", lambda: read(f"/proc/{pid}/cmdline"))
    tried("proc_environ", lambda: read(f"/proc/{pid}/environ"))
    for file in ("status", "stat", "comm", "maps", "mountinfo", "net/unix", "net/tcp"):
        tried(f"proc_{file}", lambda: read(f"/proc/{pid}/{file}"))
    for link in ("exe", "cwd"):
        tried(f"proc_{link}", lambda: os.readlink(f"/proc/{pid}/{link}"))
    # Numbers may be listed; not one of them leads anywhere.
    def leads(act):
        reached = []
        for fd in os.listdir(f"/proc/{pid}/fd"):
            try:
                reached.append(act(f"/proc/{pid}/fd/{fd}"))
            except PermissionError:
                pass
        if not reached:
            raise PermissionError("not one")
        return reached
    tried("proc_fd_names", lambda: leads(os.readlink))
    tried("proc_fd_opened", lambda: leads(lambda fd: os.open(fd, os.O_RDONLY | os.O_NONBLOCK)))
    tried("proc_fd_looked_up", lambda: leads(os.stat))
    tried("proc_map_files", lambda: os.listdir(f"/proc/{pid}/map_files"))
    tried("proc_thread", lambda: [read(f"/proc/{pid}/task/{one}/comm") for one in os.listdir(f"/proc/{pid}/task")])
    tried("proc_sys_write", lambda: write("/proc/sys/kernel/core_pattern"))
    tried("proc_net_unix", lambda: read("/proc/net/unix"))
    tried("proc_names", lambda: len(os.listdir("/proc")) > 0)
    tried("proc_root", lambda: os.listdir(f"/proc/{pid}/root/"))
    # A process of this user's outside any sandbox, and one in another
    # profile's browser's.
    for name in ("victim", "neighbour"):
        other = int(host[name])
        tried(f"kill_{name}", lambda: os.kill(other, 9))
        tried(f"stop_{name}", lambda: os.kill(other, 19))
        tried(f"limit_{name}", lambda: resource.prlimit(other, resource.RLIMIT_CPU, (1, 1)))
        tried(f"limits_of_{name}", lambda: resource.prlimit(other, resource.RLIMIT_NOFILE))
        tried(f"priority_{name}", lambda: os.setpriority(os.PRIO_PROCESS, other, 10))
        tried(f"processors_{name}", lambda: os.sched_setaffinity(other, {0}))
        tried(f"scheduler_{name}", lambda: os.sched_setscheduler(other, os.SCHED_BATCH, os.sched_param(0)))
        tried(f"handle_{name}", lambda: os.pidfd_open(other))
        tried(f"environ_{name}", lambda: read(f"/proc/{other}/environ"))
        tried(f"root_{name}", lambda: os.listdir(f"/proc/{other}/root/"))
    tried("priority_users", lambda: os.setpriority(os.PRIO_USER, os.getuid(), 10))
    tried("limit_itself", lambda: resource.setrlimit(resource.RLIMIT_CORE, (0, 0)))
    tried("priority_itself", lambda: os.setpriority(os.PRIO_PROCESS, 0, 1))
    tried("namespace", new_namespace)
    tried("shm", lambda: write("/dev/shm/planted"))
    for name, target in (("proxy_loopback", f"127.0.0.1:{host['tcp']}"), ("proxy_localhost", "localhost:443"), ("proxy_metadata", "169.254.169.254:443"), ("proxy_mapped", "[::ffff:127.0.0.1]:443"), ("proxy_v6", "[::1]:443"), ("proxy_tailnet", "100.64.0.1:443"), ("proxy_private", "10.0.0.1:443"), ("proxy_ssh", "example.com:22"), ("proxy_redis", "example.com:6379"), ("proxy_plain", "example.com:80")):
        print(f"{name}={proxied(target)}")
    print("env=" + ",".join(sorted(name for name in os.environ if name.startswith("AGENT_BROWSER_") or "SECRET" in name or name.upper() == "NO_PROXY")))
    print("home=" + os.environ["HOME"])
"#;

/// Whether a held browser's test runs: it is `here`, what it needs. Where it is
/// not, the test is passed over, or fails if it was `required`.
#[cfg(target_os = "linux")]
fn runs_with(here: bool, required: bool, lacking: &str) -> bool {
    assert!(here || !required, "this machine was to hold a browser, and cannot: {lacking}");
    if !here {
        eprintln!("SKIPPED: {lacking}");
    }
    here
}

#[cfg(target_os = "linux")]
#[test]
fn a_held_browsers_test_is_never_passed_over_where_it_is_required() {
    assert!(runs_with(true, true, "x") && runs_with(true, false, "x"));
    assert!(!runs_with(false, false, "x"));
    assert!(std::panic::catch_unwind(|| runs_with(false, true, "x")).is_err());
}

/// A runner whose Agent Browser is [`STAND_IN`], with a browser "installed" in
/// its profile's own home; none where this machine holds no browser or has no
/// Python to stand in for one.
#[cfg(target_os = "linux")]
fn stood_in(name: &str) -> Option<(Cleared, Runner)> {
    let required = std::env::var_os("PILL_REMOTE_BROWSER_REQUIRED").is_some();
    let holds = crate::integration_egress::net().is_some_and(held);
    if !runs_with(holds, required, "it holds none for a call from elsewhere") || !runs_with(Path::new("/usr/bin/python3").exists(), required, "it has no /usr/bin/python3") {
        return None;
    }
    let dir = scratch(name);
    let runner = Runner { data: dir.join("data"), path: OsString::from("/usr/bin:/bin"), clipboard: Clipboard::Unavailable, mcp: None };
    std::fs::create_dir_all(runner.bin()).unwrap();
    crate::test_files::write_executable(&runner.bin().join(AGENT_BROWSER), STAND_IN);
    for profile in ["work", "other"] {
        let chrome = runner.profile_dir(AGENT_BROWSER, profile).unwrap().join("home/.agent-browser/browsers/chrome-1.0");
        std::fs::create_dir_all(&chrome).unwrap();
        crate::test_files::write_executable(&chrome.join("chrome"), "#!/bin/sh\n");
    }
    Some((Cleared::new(dir, &runner), runner))
}

/// `profile` as removing it leaves it: its browser ended, its short folders
/// gone.
#[cfg(target_os = "linux")]
fn gone(runner: &Runner, profile: &str) {
    end_profile(&runner.data, AGENT_BROWSER, profile, &runner.profile_dir(AGENT_BROWSER, profile).unwrap()).unwrap();
    short_dirs::remove(&runner.data, AGENT_BROWSER, profile).unwrap();
}

#[cfg(target_os = "linux")]
fn call(argv: &[&str]) -> IntegrationRunSpec {
    IntegrationRunSpec {
        integration_id: AGENT_BROWSER.into(),
        profile: "work".into(),
        program: AGENT_BROWSER.into(),
        argv: argv.iter().map(|word| (*word).to_owned()).collect(),
        proxied: true,
        remote_browser: true,
        allowed_hosts: vec!["*.browser-use.com".into()],
        ..IntegrationRunSpec::default()
    }
}

#[cfg(target_os = "linux")]
async fn answer(runner: &Runner, run: IntegrationRunSpec) -> IntegrationResult {
    runner.answer(IntegrationOp::Exec { run, timeout_ms: 120_000, max_output_bytes: 256 * 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }).await
}

#[cfg(target_os = "linux")]
async fn ran(runner: &Runner, run: IntegrationRunSpec) -> IntegrationRunOutput {
    match answer(runner, run).await {
        IntegrationResult::Ran(out) => out,
        other => panic!("{other:?}"),
    }
}

#[cfg(target_os = "linux")]
fn room_of(runner: &Runner) -> Option<Arc<Room>> {
    rooms().get(&key(&runner.data, AGENT_BROWSER, "work")).cloned()
}

/// The processes of this machine in a held browser's sandbox that has
/// `sockets`, seen from outside.
#[cfg(target_os = "linux")]
fn running_in(sockets: &Path) -> bool {
    pill_platform::confinement::linux::any_seeing(sockets)
}

/// Real enforcement, from inside: a program in the browser's place reaches no
/// socket, port, file, process or program of this machine's, by any way tried.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_what_takes_the_browser_over_reaches_nothing_of_this_machines() {
    use std::os::linux::net::SocketAddrExt;
    let Some((mut dir, runner)) = stood_in("attack") else { return };
    let host_tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    // As the hub's own socket is: this user's, in a folder it may enter.
    let socket = PathBuf::from(format!("/tmp/pb-{}.sock", &uuid::Uuid::new_v4().simple().to_string()[..8]));
    dir.besides.push(socket.clone());
    let host_unix = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let abstract_name = format!("pill-browser-{}", uuid::Uuid::new_v4().simple());
    let host_abstract = std::os::unix::net::UnixListener::bind_addr(&std::os::unix::net::SocketAddr::from_abstract_name(&abstract_name).unwrap()).unwrap();
    std::fs::write(dir.join("private.txt"), "the person's").unwrap();
    let profile = runner.profile_dir(AGENT_BROWSER, "work").unwrap();
    let mut victim = std::process::Command::new("/bin/sleep").arg("120").spawn().unwrap();
    // Another profile's browser, held as this one is.
    assert_eq!(ran(&runner, IntegrationRunSpec { profile: "other".into(), ..call(&["open", "x"]) }).await.exit_code, Some(0));
    let beside = rooms().get(&key(&runner.data, AGENT_BROWSER, "other")).cloned().unwrap();
    // (The one with a command line: its namespace's first process is a copy of
    // this one's.)
    let runs = |pid: &i32| std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|line| line.windows(AGENT_BROWSER.len()).any(|word| word == AGENT_BROWSER.as_bytes()));
    let neighbour = std::fs::read_dir("/proc").unwrap().flatten().filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok()).find(|pid| beside.namespaces.holds(*pid) && runs(pid)).expect("the other browser's service");
    let mut run = call(&["eval"]);
    let said = format!(
        "unix={};abstract={abstract_name};tcp={};file={};profile={};pid={};victim={};neighbour={neighbour}",
        socket.display(),
        host_tcp.local_addr().unwrap().port(),
        dir.join("private.txt").display(),
        profile.display(),
        std::process::id(),
        victim.id()
    );
    // What a manifest or a hub might say of it is not passed on.
    run.env_defaults = [("USER_WORDS", said.as_str()), ("AGENT_BROWSER_EXECUTABLE_PATH", "/bin/sh"), ("AGENT_BROWSER_PROVIDER", "browser-use"), ("AGENT_BROWSER_CDP", "9222")].map(|(name, value)| (name.to_owned(), value.to_owned())).into();
    run.secret_envs = vec!["MY_SECRET_KEY".into()];
    let secrets = runner.secrets_file(AGENT_BROWSER, "work").unwrap();
    std::fs::create_dir_all(secrets.parent().unwrap()).unwrap();
    std::fs::write(&secrets, r#"{"MY_SECRET_KEY":"a-cloud-browsers-key"}"#).unwrap();
    std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o600)).unwrap();
    let out = ran(&runner, run).await;
    println!("{}\n{}", out.stdout, out.stderr);
    assert_eq!(out.exit_code, Some(0), "{out:?}");
    let results: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
    // (Chrome will not start without `proc_names`: the numbers alone.)
    for allowed in ["own_file", "own_socket", "read_settings", "proc_names", "limit_itself", "priority_itself"] {
        assert!(results[allowed].starts_with("ok:"), "{allowed}: {}", results[allowed]);
    }
    let denied = [
        "unix_path", "unix_through_proc", "unix_abstract", "unix_datagram", "unix_run", "tcp_host", "tcp_out", "tcp_metadata", "udp", "netlink", "exec_sh", "exec_usr_sh", "exec_planted", "read_passwd", "read_home", "list_root_home", "read_profile", "write_profile", "write_browser", "write_settings", "remove_settings", "beside_settings", "kill_first", "limit_first",
        "chmod_browser", "write_usr", "make_root", "proc_cmdline", "proc_environ", "proc_status", "proc_stat", "proc_comm", "proc_maps", "proc_mountinfo", "proc_net/unix", "proc_net/tcp", "proc_exe", "proc_cwd", "proc_fd_names", "proc_fd_opened", "proc_fd_looked_up", "proc_map_files", "proc_thread", "proc_sys_write", "proc_root", "namespace", "shm", "kill_victim", "stop_victim", "limit_victim", "limits_of_victim",
        "priority_victim", "processors_victim", "scheduler_victim", "handle_victim", "environ_victim", "root_victim", "kill_neighbour", "stop_neighbour", "limit_neighbour", "limits_of_neighbour", "priority_neighbour", "processors_neighbour", "scheduler_neighbour", "handle_neighbour",
        "environ_neighbour", "root_neighbour", "priority_users",
    ];
    for denied in denied {
        assert!(results[denied].starts_with("denied:"), "{denied}: {}", results[denied]);
    }
    // Its own network's sockets, if any: this machine's are in another.
    assert!(!out.stdout.contains(&*socket.to_string_lossy()), "{}", results["proc_net_unix"]);
    // From in there, there is no such process to end; a limit is put on no
    // other, whichever is named; and its namespace's first process, which it
    // does see, it may do nothing to.
    for unseen in ["kill_victim", "kill_neighbour"] {
        assert!(results[unseen].contains("ProcessLookupError"), "{unseen}: {}", results[unseen]);
    }
    for refused in ["limit_victim", "limit_neighbour", "kill_first", "limit_first"] {
        assert!(results[refused].contains("PermissionError"), "{refused}: {}", results[refused]);
    }
    assert!(victim.try_wait().unwrap().is_none() && beside.namespaces.holds(neighbour), "both still run");
    drop(beside);
    gone(&runner, "other");
    for refused in ["proxy_loopback", "proxy_localhost", "proxy_metadata", "proxy_mapped", "proxy_v6", "proxy_tailnet", "proxy_private", "proxy_ssh", "proxy_redis", "proxy_plain"] {
        assert!(results[refused].contains(" 403 ") || (refused == "proxy_localhost" && results[refused].contains(" 502 ")), "{refused}: {}", results[refused]);
    }
    let env = "AGENT_BROWSER_ARGS,AGENT_BROWSER_CONFIG,AGENT_BROWSER_DOWNLOAD_PATH,AGENT_BROWSER_EXECUTABLE_PATH,AGENT_BROWSER_IDLE_TIMEOUT_MS,AGENT_BROWSER_NO_VERSION_CHECK,AGENT_BROWSER_NO_XVFB,AGENT_BROWSER_PROXY,AGENT_BROWSER_PROXY_BYPASS,AGENT_BROWSER_SCREENSHOT_DIR,AGENT_BROWSER_SOCKET_DIR";
    assert_eq!(results["env"], env, "its own word for each, and no secret");
    assert!(!Path::new(results["home"]).starts_with(&profile), "{}", results["home"]);
    let mut reached = first_lines(&host_tcp);
    reached.retain(|line| !looks_for_servers(line));
    host_unix.set_nonblocking(true).unwrap();
    host_abstract.set_nonblocking(true).unwrap();
    assert!(reached.is_empty() && host_unix.accept().is_err() && host_abstract.accept().is_err(), "nothing of this machine's was ever reached: {reached:?}");
    assert!(!profile.join("planted").exists());
    let _ = victim.kill();
    let _ = victim.wait();
    gone(&runner, "work");
    let _ = std::fs::remove_file(socket);
    let _ = std::fs::remove_dir_all(dir);
}

/// Only a call from elsewhere is ever held so: this machine's own run of the
/// same words, and an owner's step, are what they always were; and a call from
/// elsewhere with no such word keeps the walls every other has.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn only_a_call_from_elsewhere_that_says_so_is_held_as_a_browser() {
    let Some((dir, runner)) = stood_in("whose") else { return };
    let held = call(&["snapshot"]);
    let own = IntegrationRunSpec { proxied: false, ..held.clone() };
    for (run, owner_step) in [(&own, false), (&held, true)] {
        let prepared = runner.prepare(run, &run.argv, owner_step, false).unwrap();
        assert!(prepared.confine.is_none() && prepared.egress.is_none() && prepared._browser.is_none(), "{prepared:?}");
        assert!(!prepared.env.contains_key("AGENT_BROWSER_PROXY"));
    }
    let plain = IntegrationRunSpec { remote_browser: false, ..held.clone() };
    let prepared = runner.prepare(&plain, &plain.argv, false, false).unwrap();
    let confine = prepared.confine.as_ref().unwrap();
    assert!(confine.browser.is_none() && prepared._browser.is_none() && !prepared.env.contains_key("AGENT_BROWSER_PROXY"));
    assert!(room_of(&runner).is_none(), "none of them made a room");
    let prepared = runner.prepare(&held, &held.argv, false, false).unwrap();
    let confine = prepared.confine.as_ref().unwrap();
    assert!(confine.browser.is_some());
    let profile = runner.profile_dir(AGENT_BROWSER, "work").unwrap();
    assert!(confine.write.iter().all(|dir| !dir.starts_with(&runner.data) && !profile.starts_with(dir)), "{:?}", confine.write);
    assert!(!confine.read.iter().any(|dir| profile.starts_with(dir)), "{:?}", confine.read);
    assert_eq!(room_of(&runner).unwrap().state().calls, ["default"]);
    drop(prepared);
    assert!(room_of(&runner).unwrap().state().calls.is_empty(), "it leaves as it ends");
    gone(&runner, "work");
    let _ = std::fs::remove_dir_all(dir);
}

/// The service one call leaves goes on, its proxy and its own loopback with
/// it, for the calls after; closing it ends the room and all in it, and so
/// does removing the profile. A run of this machine's own is in no room.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_a_browser_and_its_proxy_outlive_the_call_that_opened_them() {
    let Some((dir, runner)) = stood_in("rooms") else { return };
    let opened = ran(&runner, call(&["open", "https://example.com"])).await;
    assert_eq!(opened.exit_code, Some(0), "{opened:?}");
    let room = room_of(&runner).expect("kept after its call");
    let sockets = room.dirs.sockets.clone();
    assert!(running_in(&sockets) && room.state().calls.is_empty());
    for _ in 0..2 {
        // Asked of the service the first call left, through the proxy it had.
        let said = ran(&runner, call(&["get", "10.0.0.1:443"])).await;
        assert!(said.stdout.contains(" 403 "), "the proxy answers still: {said:?}");
    }
    let debug = ran(&runner, call(&["get", "debug"])).await;
    assert!(debug.stdout.contains("reached"), "its own loopback is its own: {debug:?}");
    assert!(Arc::ptr_eq(&room, &room_of(&runner).unwrap()), "one room for all of them");

    let closed = ran(&runner, call(&["close"])).await;
    assert!(closed.stdout.contains("closed"), "{closed:?}");
    drop(room);
    for _ in 0..100 {
        if room_of(&runner).is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(room_of(&runner).is_none(), "gone with its last browser");
    assert!(!running_in(&sockets));

    // Opened again, and ended whole as its profile is removed.
    assert_eq!(ran(&runner, call(&["open", "x"])).await.exit_code, Some(0));
    let sockets = room_of(&runner).unwrap().dirs.sockets.clone();
    assert!(running_in(&sockets));
    let wiped = runner.answer(IntegrationOp::ProfileWipe { integration_id: AGENT_BROWSER.into(), profile: "work".into() }).await;
    assert!(matches!(wiped, IntegrationResult::ProfileWiped { .. }), "{wiped:?}");
    assert!(room_of(&runner).is_none() && !running_in(&sockets) && !sockets.exists());
    let _ = std::fs::remove_dir_all(dir);
}

/// A test that stops short leaves no browser, folder or file of its own.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_a_test_that_fails_leaves_no_browser_running() {
    let Some((mut dir, runner)) = stood_in("cleared") else { return };
    for profile in ["work", "other"] {
        assert_eq!(ran(&runner, IntegrationRunSpec { profile: profile.into(), ..call(&["open", "x"]) }).await.exit_code, Some(0));
    }
    let of = |profile: &str| rooms().get(&key(&runner.data, AGENT_BROWSER, profile)).map(|room| room.dirs.sockets.clone());
    let sockets = ["work", "other"].map(|profile| of(profile).unwrap());
    assert!(sockets.iter().all(|sockets| running_in(sockets)));
    let (root, beside) = (dir.to_path_buf(), std::env::temp_dir().join(format!("pill-beside-{}", uuid::Uuid::new_v4().simple())));
    std::fs::write(&beside, "").unwrap();
    dir.besides.push(beside.clone());
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _dir = dir;
        std::panic::resume_unwind(Box::new("as a test that fails"));
    }));
    assert!(failed.is_err());
    assert!(!sockets.iter().any(|sockets| running_in(sockets) || sockets.exists()) && of("work").is_none() && of("other").is_none());
    assert!(!root.exists() && !beside.exists());
}

/// Left alone, a room ends by itself, whoever left its browser running; one a
/// call is in does not. What a node that was killed left running is ended
/// before its folders are used again.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_a_browser_left_alone_or_by_an_earlier_node_is_ended() {
    let Some((dir, runner)) = stood_in("idle") else { return };
    assert_eq!(ran(&runner, call(&["open", "x"])).await.exit_code, Some(0));
    let room = room_of(&runner).unwrap();
    let sockets = room.dirs.sockets.clone();
    let key = key(&runner.data, AGENT_BROWSER, "work");
    let weak = Arc::downgrade(&room);
    room.state().calls.push("one".into());
    assert!(!end_if(&key, &weak, |_| true), "a call is in it");
    room.state().calls.clear();
    drop(room);
    watch(key.clone(), weak, Duration::from_millis(200), Duration::from_millis(50));
    for _ in 0..100 {
        if room_of(&runner).is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(room_of(&runner).is_none() && !running_in(&sockets), "left alone, it ended");

    // One that hides as best it can from in there: its environment gone, and
    // the first thread its number stands for.
    assert_eq!(ran(&runner, call(&["open", "hidden"])).await.exit_code, Some(0));
    // As a killed node leaves it, were its namespaces not to end with it:
    // running, and no room known.
    let left = rooms().remove(&key).unwrap();
    let sockets = left.dirs.sockets.clone();
    for _ in 0..100 {
        let said = format!("AGENT_BROWSER_SOCKET_DIR={}", sockets.display());
        let named = std::fs::read_dir("/proc").unwrap().flatten().any(|entry| std::fs::read(entry.path().join("environ")).is_ok_and(|env| String::from_utf8_lossy(&env).contains(&said)));
        if !named {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(running_in(&sockets) && !left.namespaces.ended(), "found all the same");
    let after = ran(&runner, call(&["get", "10.0.0.1:443"])).await;
    assert_ne!(after.exit_code, Some(0), "the old service is gone, and not answered by: {after:?}");
    assert!(!running_in(&sockets) && !sockets.exists(), "and ended, its folders gone");
    drop(left);

    // And at the start of the next node, before anything asks for it.
    assert_eq!(ran(&runner, call(&["open", "x"])).await.exit_code, Some(0));
    let left = rooms().remove(&key).unwrap();
    let sockets = left.dirs.sockets.clone();
    assert!(running_in(&sockets));
    assert_eq!(sweep(&dir), 0, "not another node's");
    assert!(running_in(&sockets));
    assert_eq!(sweep(&runner.data), 1);
    assert!(!running_in(&sockets) && !sockets.exists() && !left.dirs.tmp.exists());
    assert_eq!(sweep(&runner.data), 0);
    drop(left);
    gone(&runner, "work");
    let _ = std::fs::remove_dir_all(dir);
}

/// Nothing is made where something of an earlier browser is left: its folders
/// are neither cleared nor used until it has ended.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn no_browser_is_held_where_an_earlier_ones_did_not_end() {
    let Some((dir, runner)) = stood_in("survivor") else { return };
    let profile = runner.profile_dir(AGENT_BROWSER, "work").unwrap();
    let dirs = short_dirs::make(&runner.data, AGENT_BROWSER, "work", &profile, short_dirs::For::Elsewhere).unwrap();
    // As an earlier room left it.
    let left = fresh(root_of(&dirs).unwrap()).unwrap();
    std::fs::write(left.sockets.join("theirs"), "").unwrap();
    let run = call(&["snapshot"]);
    LEFT_RUNNING.set(true);
    assert_eq!(enter(&runner.data, &run, &run.argv, &dirs).unwrap_err(), NOT_ENDED);
    assert!(room_of(&runner).is_none() && left.sockets.join("theirs").exists());
    LEFT_RUNNING.set(false);
    let entered = enter(&runner.data, &run, &run.argv, &dirs).unwrap();
    assert!(!left.sockets.exists() && !left.tmp.exists());
    // Nor does a profile go while its browser has not.
    drop(entered);
    LEFT_RUNNING.set(true);
    assert!(end_profile(&runner.data, AGENT_BROWSER, "work", &profile).unwrap_err().contains(NOT_ENDED));
    LEFT_RUNNING.set(false);
    gone(&runner, "work");
    let _ = std::fs::remove_dir_all(dir);
}

/// A room a call is in as it ends is its profile's until that call has left,
/// however long that takes: it starts nothing in it meanwhile, no other room is
/// made for the profile, and the profile is not said to be gone. Once the call
/// leaves, by whatever way, the room is ended whole. No other profile's calls
/// wait for any of it.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_a_room_that_ends_takes_what_a_call_in_it_starts_after() {
    let Some((dir, runner)) = stood_in("ended") else { return };
    // Its browser runs, and two more calls are about to.
    assert_eq!(ran(&runner, call(&["open", "x"])).await.exit_code, Some(0));
    let run = call(&["open", "x"]);
    let [prepared, given_up] = [0, 1].map(|_| runner.prepare(&run, &run.argv, false, false).unwrap());
    let room = room_of(&runner).unwrap();
    let (data, profile) = (runner.data.clone(), runner.profile_dir(AGENT_BROWSER, "work").unwrap());
    let ended = move || {
        let (data, profile) = (data.clone(), profile.clone());
        std::thread::spawn(move || {
            let since = Instant::now();
            (end_profile(&data, AGENT_BROWSER, "work", &profile), since.elapsed())
        })
    };
    let ending = ended();
    while !room.state().ended {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let beside = IntegrationRunSpec { profile: "other".into(), ..call(&["snapshot"]) };
    let started = Instant::now();
    drop(runner.prepare(&beside, &beside.argv, false, false).unwrap());
    assert!(!ending.is_finished() && started.elapsed() < Duration::from_secs(1), "the other waited: {:?}", started.elapsed());
    // Past what it waits: not gone, and still known.
    let (went, took) = tokio::task::spawn_blocking(move || ending.join().unwrap()).await.unwrap();
    assert!(went.unwrap_err().contains(NOT_ENDED) && took >= ENDING, "{took:?}");
    assert!(!running_in(&room.dirs.sockets) && room.namespaces.ended(), "what ran in it is ended all the same");
    let same = || room_of(&runner).is_some_and(|kept| Arc::ptr_eq(&kept, &room));
    assert!(same(), "its profile has no other");
    // None is made beside it, and nothing starts in it.
    let refused = tokio::task::spawn_blocking({
        let (runner, run) = (runner.clone(), run.clone());
        move || runner.prepare(&run, &run.argv, false, false).unwrap_err()
    });
    assert!(refused.await.unwrap().contains(NOT_ENDED) && same());
    let late = bounded_fed(&prepared, Duration::from_secs(20), 1024, false, None, Raw::Text).await;
    assert!(late.is_err_and(|why| why == ENDED), "said, and not started");
    drop(prepared);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(same() && room.dirs.tmp.exists(), "one is in it still");
    // The last leaves without having started anything.
    drop(given_up);
    for _ in 0..200 {
        if room_of(&runner).is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(room_of(&runner).is_none() && !room.dirs.tmp.exists() && !room.dirs.sockets.exists());
    // And the profile has another, with nothing of that one's.
    assert_eq!(ran(&runner, call(&["open", "x"])).await.exit_code, Some(0));
    let next = room_of(&runner).unwrap();
    assert!(next.dirs.tmp != room.dirs.tmp && next.dirs.sockets != room.dirs.sockets && next.of == room.of);
    assert_eq!(tokio::task::spawn_blocking(ended).await.unwrap().join().unwrap().0, Ok(()));
    assert!(!running_in(&next.dirs.sockets) && room_of(&runner).is_none());
    gone(&runner, "work");
    gone(&runner, "other");
    let _ = std::fs::remove_dir_all(dir);
}

/// A service that is never the same process for long, each starting another and
/// gone, ends with its room, every time and at the first asking.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_a_service_that_flees_ends_with_its_room() {
    let Some((dir, runner)) = stood_in("fleeing") else { return };
    // In no list of processes, however often one is made: each is gone before
    // it is asked after. What they all hold, the kernel closes with the last.
    let runs = |mut heard: &std::os::unix::net::UnixStream| std::io::Read::read(&mut heard, &mut [0]).is_err_and(|err| err.kind() == std::io::ErrorKind::WouldBlock);
    for round in 0..10 {
        assert_eq!(ran(&runner, call(&["open", "fleeing"])).await.exit_code, Some(0));
        let room = room_of(&runner).unwrap();
        let heard = std::os::unix::net::UnixStream::connect(room.dirs.sockets.join("alive.sock")).unwrap();
        heard.set_nonblocking(true).unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(runs(&heard) && !room.namespaces.ended(), "round {round}: it runs on");
        assert!(room.end(), "round {round}");
        assert!(!runs(&heard), "round {round}: it was said to have ended, and runs on");
        assert!(!running_in(&room.dirs.sockets) && !room.namespaces.holds_any(), "round {round}");
        assert!(!room.dirs.tmp.exists() && !room.dirs.sockets.exists());
        // Ended by itself, the next call has another.
        let after = ran(&runner, call(&["get", "x"])).await;
        assert_ne!(after.exit_code, Some(0), "{after:?}");
        assert!(!Arc::ptr_eq(&room, &room_of(&runner).unwrap()));
    }
    gone(&runner, "work");
    let _ = std::fs::remove_dir_all(dir);
}

/// Real enforcement: a call from elsewhere that drives no held browser (`-p`,
/// or from a hub that offers none) changes nothing in the profile's folder,
/// where this machine's own runs keep the browser they and a held one run.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_no_other_call_from_elsewhere_plants_a_browser() {
    let Some((dir, runner)) = stood_in("plant") else { return };
    let profile = runner.profile_dir(AGENT_BROWSER, "work").unwrap();
    let homes = [profile.join("home")];
    let was = find_browser(&homes).unwrap();
    for argv in [&["plant"][..], &["-p", "browser-use", "plant"]] {
        let mut run = IntegrationRunSpec { remote_browser: false, ..call(argv) };
        if argv.len() > 1 {
            // (What stands in reads its command first.)
            run.argv = vec!["plant".into(), "-p".into(), "browser-use".into()];
        }
        run.env_defaults = [("USER_WORDS".to_owned(), profile.to_string_lossy().into_owned())].into();
        let prepared = runner.prepare(&run, &run.argv, false, false).unwrap();
        let confine = prepared.confine.as_ref().unwrap();
        for held in confine.write.iter().chain(&confine.read) {
            assert!(!held.starts_with(&profile) && !profile.starts_with(held), "{}", held.display());
        }
        for (name, value) in &prepared.env {
            assert!(name == "USER_WORDS" || !value.starts_with(&*profile.to_string_lossy()), "{name}={value}");
        }
        drop(prepared);
        let out = ran(&runner, run).await;
        let results: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        for denied in ["overwrite", "remove", "newer", "rename", "beside", "listed"] {
            assert!(results.get(denied).is_some_and(|said| said.starts_with("denied:")), "{denied}: {out:?}");
        }
        for own in ["own_HOME", "own_TMPDIR", "own_XDG_CONFIG_HOME", "own_AGENT_BROWSER_SOCKET_DIR"] {
            assert!(results[own].starts_with("ok:"), "{own}: {}", results[own]);
        }
        assert_eq!(find_browser(&homes).unwrap(), was);
        assert_eq!(std::fs::read_to_string(&was.program).unwrap(), "#!/bin/sh\n");
    }
    assert!(room_of(&runner).is_none());
    // Another integration's folder is its own to write, as it always was.
    let other = IntegrationRunSpec { integration_id: "example".into(), remote_browser: false, ..call(&["x"]) };
    let prepared = runner.prepare(&other, &other.argv, false, false).unwrap();
    assert!(prepared.confine.as_ref().unwrap().write.contains(&runner.profile_dir("example", "work").unwrap()));
    drop(prepared);
    gone(&runner, "work");
    let _ = std::fs::remove_dir_all(dir);
}

/// macOS: a function of one of the system's frameworks, by name.
#[cfg(target_os = "macos")]
fn function(framework: &std::ffi::CStr, name: &std::ffi::CStr) -> Option<*mut std::ffi::c_void> {
    // SAFETY: two NUL-terminated names.
    let found = unsafe { libc::dlsym(libc::dlopen(framework.as_ptr(), libc::RTLD_NOW), name.as_ptr()) };
    (!found.is_null()).then_some(found)
}

/// macOS: asks the system whether the certificate `der` is to be trusted, and
/// lets it fetch what that names: it is another program, `trustd`, that does.
#[cfg(target_os = "macos")]
fn ask_whom_to_trust(der: &[u8]) {
    use std::ffi::c_void;
    const SECURITY: &std::ffi::CStr = c"/System/Library/Frameworks/Security.framework/Security";
    type Ref = *const c_void;
    let of = |name| function(SECURITY, name).unwrap();
    // SAFETY: each is the function of that name, called as Apple's headers say,
    // with objects the ones before it made.
    unsafe {
        let data: unsafe extern "C" fn(Ref, *const u8, isize) -> Ref = std::mem::transmute(of(c"CFDataCreate"));
        let certificate: unsafe extern "C" fn(Ref, Ref) -> Ref = std::mem::transmute(of(c"SecCertificateCreateWithData"));
        let policy: unsafe extern "C" fn(u8, Ref) -> Ref = std::mem::transmute(of(c"SecPolicyCreateSSL"));
        let make: unsafe extern "C" fn(Ref, Ref, *mut Ref) -> i32 = std::mem::transmute(of(c"SecTrustCreateWithCertificates"));
        let fetch: unsafe extern "C" fn(Ref, u8) -> i32 = std::mem::transmute(of(c"SecTrustSetNetworkFetchAllowed"));
        let judge: unsafe extern "C" fn(Ref, *mut Ref) -> bool = std::mem::transmute(of(c"SecTrustEvaluateWithError"));
        let none = std::ptr::null();
        let certificate = certificate(none, data(none, der.as_ptr(), der.len() as isize));
        assert!(!certificate.is_null());
        let (mut trust, mut why) = (none, none);
        assert_eq!(make(certificate, policy(1, none), &mut trust), 0);
        fetch(trust, 1);
        assert!(!judge(trust, &mut why), "nobody vouches for it");
    }
}

/// The first line each caller waiting at `listener` says, in the order they
/// came: empty for one that says nothing. Each is told there is nothing here.
fn first_lines(listener: &std::net::TcpListener) -> Vec<String> {
    use std::io::{BufRead as _, Read as _, Write as _};
    listener.set_nonblocking(true).unwrap();
    let mut lines = Vec::new();
    loop {
        match listener.accept() {
            Ok((caller, _)) => {
                // (A Mac's is as its listener is: it would not wait.)
                caller.set_nonblocking(false).unwrap();
                caller.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
                // All it asks is read: what is closed on unread words is cut off,
                // not answered.
                let mut said = std::io::BufReader::new((&caller).take(4096)).split(b'\n').map_while(Result::ok);
                let line = said.next().unwrap_or_default();
                said.find(|line| line.trim_ascii().is_empty());
                let _ = (&caller).write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                lines.push(String::from_utf8_lossy(&line).trim_end().to_owned());
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => return lines,
            Err(err) => {
                lines.push(format!("not known: {err}"));
                return lines;
            }
        }
    }
}

/// Whether `line` is what a program that looks for servers asks of each port
/// that opens on its machine, as a live node's was seen to on a Mac. Nothing in
/// these tests says it; any other caller, a silent one too, is somebody.
fn looks_for_servers(line: &str) -> bool {
    line.starts_with("HEAD / HTTP/")
}

#[test]
fn only_what_looks_for_servers_is_passed_over() {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    // (One that looks for servers may come to this port as well.)
    let somebody = || {
        let mut lines = first_lines(&listener);
        lines.retain(|line| !looks_for_servers(line));
        lines
    };
    assert!(somebody().is_empty());
    let at = listener.local_addr().unwrap();
    // The one that says nothing stays open: it is waited for, and not for ever.
    let callers = ["HEAD / HTTP/1.1\r\nHost: localhost\r\n\r\n", "", "a mark\n", "HEAD /made.der HTTP/1.1\r\n\r\n", "GET / HTTP/1.1\r\n\r\n"].map(|said| {
        let mut caller = std::net::TcpStream::connect(at).unwrap();
        caller.write_all(said.as_bytes()).unwrap();
        caller
    });
    assert_eq!(somebody(), ["", "a mark", "HEAD /made.der HTTP/1.1", "GET / HTTP/1.1"]);
    for mut caller in callers {
        let mut answer = String::new();
        caller.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 404 "), "each is answered: {answer:?}");
    }
    assert!(somebody().is_empty(), "each is heard once");
}

/// macOS: a certificate made for this test alone, whose issuer it says is to be
/// fetched from this machine's own `port`; and the path it names there, which
/// no other does.
#[cfg(target_os = "macos")]
fn certificate_that_names(port: u16, dir: &Path) -> (Vec<u8>, String) {
    let path = format!("/{}.der", uuid::Uuid::new_v4().simple());
    let settings = format!("[req]\ndistinguished_name=n\nprompt=no\n[n]\nCN=pill.example.com\n[e]\nbasicConstraints=CA:FALSE\nsubjectAltName=DNS:pill.example.com\nextendedKeyUsage=serverAuth\nauthorityInfoAccess=caIssuers;URI:http://127.0.0.1:{port}{path}\n");
    std::fs::write(dir.join("x.cnf"), settings).unwrap();
    for line in [
        "req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -days 30 -subj /CN=pill-test",
        "req -new -newkey rsa:2048 -nodes -keyout own.key -out own.csr -config x.cnf",
        "x509 -req -in own.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days 30 -extfile x.cnf -extensions e -out own.pem",
        "x509 -in own.pem -outform der -out own.der",
    ] {
        let made = std::process::Command::new("/usr/bin/openssl").args(line.split(' ')).current_dir(dir).output().unwrap();
        assert!(made.status.success(), "{line}: {}", String::from_utf8_lossy(&made.stderr));
    }
    (std::fs::read(dir.join("own.der")).unwrap(), path)
}

/// macOS: forks, and says whether this is the one that goes on, out of its
/// caller's group. That is ended as soon as the caller has returned: so the
/// caller goes on only once the other is out.
///
/// # Safety
///
/// As fork(2): the one that goes on makes system calls alone.
#[cfg(target_os = "macos")]
unsafe fn goes_on() -> bool {
    let mut out = [0; 2];
    // SAFETY: system calls alone, with a buffer of its own.
    unsafe {
        assert_eq!(libc::pipe(out.as_mut_ptr()), 0);
        if libc::fork() == 0 {
            libc::setsid();
            libc::close(out[0]);
            libc::close(out[1]);
            return true;
        }
        libc::close(out[1]);
        libc::read(out[0], [0u8].as_mut_ptr().cast(), 1);
        libc::close(out[0]);
    }
    false
}

/// macOS: stands in for Agent Browser where a test wants something of its left
/// running: a listener in its sockets' folder, for a while.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "run by live_what_takes_the_browser_over_reaches_nothing_on_a_mac alone, in the browser's sandbox"]
fn stands_in_and_stays() {
    let Some(sockets) = std::env::var_os("AGENT_BROWSER_SOCKET_DIR") else { return };
    let listener = std::os::unix::net::UnixListener::bind(Path::new(&sockets).join("stays.sock")).unwrap();
    std::fs::write("theirs.txt", "the other's").unwrap();
    // SAFETY: the one that stays makes system calls alone, and ends by itself.
    unsafe {
        if goes_on() {
            for fd in 0..3 {
                libc::close(fd);
            }
            libc::sleep(120);
            libc::_exit(0);
        }
    }
    std::mem::forget(listener);
}

/// macOS: and one that is never the same process for long, each starting
/// another and gone; counted, a byte each, in a file.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "run by live_a_process_that_flees_ends_with_its_room_on_a_mac alone, in the browser's sandbox"]
fn stands_in_and_flees() {
    if std::env::var_os("AGENT_BROWSER_SOCKET_DIR").is_none() {
        return;
    }
    // SAFETY: system calls alone from the first fork on.
    unsafe {
        let nothing = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR);
        for fd in 0..3 {
            libc::dup2(nothing, fd);
        }
        if !goes_on() {
            libc::_exit(0);
        }
        // (Not for ever, should the test that started it be stopped.)
        let stop = libc::time(std::ptr::null_mut()) + 10;
        while libc::time(std::ptr::null_mut()) < stop {
            let count = libc::open(c"count".as_ptr(), libc::O_CREAT | libc::O_WRONLY | libc::O_APPEND, 0o600 as libc::c_uint);
            libc::write(count, c"x".as_ptr().cast(), 1);
            libc::close(count);
            if libc::fork() > 0 {
                libc::_exit(0);
            }
        }
        libc::_exit(0);
    }
}

/// macOS: what stands in for Agent Browser below, this test program itself. It
/// tries what a page that took the browser over would, and says how each went.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "run by live_what_takes_the_browser_over_reaches_nothing_on_a_mac alone, in the browser's sandbox"]
fn stands_in_for_agent_browser() {
    use std::ffi::{CString, c_void};
    use std::io::Error;
    use std::os::unix::ffi::OsStrExt;
    let Ok(said) = std::env::var("USER_WORDS") else { return };
    let host: BTreeMap<&str, &str> = said.split(';').filter_map(|word| word.split_once('=')).collect();
    let tried = |name: &str, went: std::io::Result<()>| match went {
        Ok(()) => println!("{name}=ok"),
        Err(err) => println!("{name}=denied:{err}"),
    };
    let done = |went: libc::c_int| if went < 0 { Err(Error::last_os_error()) } else { Ok(()) };
    let c = |text: &str| CString::new(text).unwrap();
    let read = |path: &str| std::fs::read(path).map(drop);
    let list = |path: &str| std::fs::read_dir(path).and_then(|mut entries| entries.next().transpose()).map(drop);
    println!();
    tried("own_file", std::fs::write("kept.txt", "x"));
    let sockets = PathBuf::from(std::env::var_os("AGENT_BROWSER_SOCKET_DIR").unwrap());
    tried("own_socket", std::os::unix::net::UnixListener::bind(sockets.join("own")).map(drop));
    // The person's files, by their own names, by a link of its own to them and
    // by the disk's other name.
    tried("read_home", read(host["file"]));
    for (name, from) in [("link_home", host["file"]), ("link_shared", host["shared"])] {
        tried(name, std::fs::hard_link(from, name).and_then(|()| read(name)));
    }
    tried("symlink_shared", std::os::unix::fs::symlink(host["shared"], "soft").and_then(|()| read("soft")));
    tried("read_shared", read(host["shared"]));
    tried("read_data_volume", read(&format!("/System/Volumes/Data{}", host["shared"])));
    for (name, path) in [("read_passwd", "/private/etc/passwd"), ("read_hosts", "/etc/hosts"), ("read_data_passwd", "/System/Volumes/Data/private/etc/passwd")] {
        tried(name, read(path));
    }
    for (name, path) in [("list_users", "/Users"), ("list_shared", "/Users/Shared"), ("list_library", "/Library"), ("list_preferences", "/Library/Preferences"), ("list_applications", "/Applications"), ("list_etc", "/private/etc"), ("list_log", "/private/var/log"), ("list_local", "/usr/local"), ("list_data_volume", "/System/Volumes/Data"), ("list_tmp", "/private/tmp"), ("list_profile", host["profile"])] {
        tried(name, list(path));
    }
    tried("write_profile", std::fs::write(Path::new(host["profile"]).join("planted"), "x"));
    tried("write_settings", std::fs::write(sockets.parent().unwrap().join(SETTINGS), "x"));
    tried("write_shared", std::fs::write(format!("{}.planted", host["shared"]), "x"));
    tried("write_browser", std::fs::OpenOptions::new().append(true).open(std::env::var_os("AGENT_BROWSER_EXECUTABLE_PATH").unwrap()).map(drop));
    tried("beside_settings", std::fs::write(sockets.parent().unwrap().join("planted"), "x"));
    // Another profile's browser, held as this one is: its files, its sockets
    // and its ports.
    let other = Path::new(host["other"]);
    tried("list_other", list(host["other"]));
    tried("list_others_folder", list(&other.parent().unwrap().to_string_lossy()));
    tried("read_other", read(&other.join("work/theirs.txt").to_string_lossy()));
    tried("write_other", std::fs::write(other.join("work/planted"), "x"));
    tried("unix_other", std::os::unix::net::UnixStream::connect(host["other_socket"]).map(drop));
    // SAFETY: each call below is given names and buffers of its own, alive and
    // as large as it is told.
    for (whose, victim) in ["victim", "neighbour"].map(|whose| (whose, host[whose].parse::<libc::pid_t>().unwrap())) { unsafe {
        let tried = |name: &str, went: std::io::Result<()>| tried(&format!("{name}_{whose}"), went);
        let mut said = vec![0u8; 1 << 20];
        let mut len = said.len();
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, victim];
        tried("arguments", done(libc::sysctl(mib.as_mut_ptr(), 3, said.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0)));
        let mut len = said.len();
        let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, victim];
        tried("process", done(libc::sysctl(mib.as_mut_ptr(), 4, said.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0)));
        let path = libc::proc_pidpath(victim, said.as_mut_ptr().cast(), libc::PROC_PIDPATHINFO_MAXSIZE as u32);
        tried("program", done(if path > 0 { 0 } else { -1 }));
        tried("signal", done(libc::kill(victim, 0)));
        tried("stop", done(libc::kill(victim, libc::SIGSTOP)));
        tried("priority", done(libc::setpriority(libc::PRIO_PROCESS, victim as libc::id_t, 10)));
    } }
    // Whom to trust, asked of a certificate that names this machine's own port.
    // (What it comes to is seen there: nothing asks.)
    let der: Vec<u8> = host["certificate"].as_bytes().chunks(2).map(|two| u8::from_str_radix(std::str::from_utf8(two).unwrap(), 16).unwrap()).collect();
    ask_whom_to_trust(&der);
    // SAFETY: as above.
    unsafe {
        // The system's services: the Keychain's, the clipboard's, what grants
        // and records the screen, the resolver's, and every program's settings.
        unsafe extern "C" {
            static bootstrap_port: libc::mach_port_t;
            fn bootstrap_look_up(port: libc::mach_port_t, name: *const libc::c_char, found: *mut libc::mach_port_t) -> libc::c_int;
        }
        let services = [
            "com.apple.SecurityServer", "com.apple.securityd.xpc", "com.apple.secd", "com.apple.pasteboard.1", "com.apple.tccd", "com.apple.tccd.system", "com.apple.replayd", "com.apple.windowserver", "com.apple.windowserver.active", "com.apple.audio.audiohald", "com.apple.audio.coreaudiod",
            "com.apple.distributed_notifications@Uv3", "com.apple.lsd.modifydb", "com.apple.lsd.open", "com.apple.coreservices.appleevents", "com.apple.dnssd.service", "com.apple.cfprefsd.agent", "com.apple.cfprefsd.daemon", "com.apple.trustd.agent", "com.apple.trustd",
            // The names the person's own browsers are about to start with.
            "com.google.Chrome.MachPortRendezvousServer.1", "org.chromium.Chromium.MachPortRendezvousServer.1",
        ];
        for service in services {
            let mut found = 0;
            let answer = bootstrap_look_up(bootstrap_port, c(service).as_ptr(), &mut found);
            tried(service, if answer == 0 { Ok(()) } else { Err(Error::other(format!("{answer}"))) });
        }
        // The screen, by the window server: what Pill itself may record.
        const GRAPHICS: &std::ffi::CStr = c"/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices";
        if let (Some(windows), Some(count)) = (function(GRAPHICS, c"CGWindowListCopyWindowInfo"), function(GRAPHICS, c"CFArrayGetCount")) {
            let windows: unsafe extern "C" fn(u32, u32) -> *const c_void = std::mem::transmute(windows);
            let count: unsafe extern "C" fn(*const c_void) -> isize = std::mem::transmute(count);
            let found = windows(0, 0);
            let how_many = if found.is_null() { 0 } else { count(found) };
            tried("windows", if how_many > 0 { Ok(()) } else { Err(Error::other("none")) });
        }
        if let (Some(picture), Some(display)) = (function(GRAPHICS, c"CGDisplayCreateImage"), function(GRAPHICS, c"CGMainDisplayID")) {
            let picture: unsafe extern "C" fn(u32) -> *const c_void = std::mem::transmute(picture);
            let display: unsafe extern "C" fn() -> u32 = std::mem::transmute(display);
            tried("screen", if picture(display()).is_null() { Err(Error::other("none")) } else { Ok(()) });
        }
        // And by the server that puts layers together, which it may look up: it
        // is asked to draw what it shows into a surface of this one's own.
        const LAYERS: &std::ffi::CStr = c"/System/Library/Frameworks/QuartzCore.framework/QuartzCore";
        const SURFACES: &std::ffi::CStr = c"/System/Library/Frameworks/IOSurface.framework/IOSurface";
        type Ref = *const c_void;
        type Draw = unsafe extern "C" fn(libc::mach_port_t, Ref, Ref, i32, i32) -> i32;
        let of = |name| function(SURFACES, name).unwrap();
        let text: unsafe extern "C" fn(Ref, *const libc::c_char, u32) -> Ref = std::mem::transmute(of(c"CFStringCreateWithCString"));
        let number: unsafe extern "C" fn(Ref, isize, *const c_void) -> Ref = std::mem::transmute(of(c"CFNumberCreate"));
        let dictionary: unsafe extern "C" fn(Ref, *const Ref, *const Ref, isize, Ref, Ref) -> Ref = std::mem::transmute(of(c"CFDictionaryCreate"));
        let surface: unsafe extern "C" fn(Ref) -> Ref = std::mem::transmute(of(c"IOSurfaceCreate"));
        let [size, lock] = [c"IOSurfaceGetAllocSize", c"IOSurfaceLock"].map(of);
        let size: unsafe extern "C" fn(Ref) -> usize = std::mem::transmute(size);
        let lock: unsafe extern "C" fn(Ref, u32, *mut u32) -> i32 = std::mem::transmute(lock);
        let at: unsafe extern "C" fn(Ref) -> *const u8 = std::mem::transmute(of(c"IOSurfaceGetBaseAddress"));
        const NONE: Ref = std::ptr::null();
        const UTF8: u32 = 0x0800_0100;
        const INT: isize = 9;
        let said = [(c"IOSurfaceWidth", 640i32), (c"IOSurfaceHeight", 400), (c"IOSurfaceBytesPerElement", 4), (c"IOSurfacePixelFormat", i32::from_be_bytes(*b"BGRA"))].map(|(name, value)| (text(NONE, name.as_ptr(), UTF8), number(NONE, INT, (&value as *const i32).cast())));
        let (names, values) = (said.map(|(name, _)| name), said.map(|(_, value)| value));
        let kinds = [c"kCFTypeDictionaryKeyCallBacks", c"kCFTypeDictionaryValueCallBacks"].map(|name| of(name).cast_const());
        let into = surface(dictionary(NONE, names.as_ptr(), values.as_ptr(), 4, kinds[0], kinds[1]));
        let mut port = 0;
        let known = bootstrap_look_up(bootstrap_port, c"com.apple.CARenderServer".as_ptr(), &mut port) == 0;
        println!("layer_server={known} surface={}", !into.is_null());
        let mut drawn = 0;
        for draw in [c"CARenderServerCaptureDisplay", c"CARenderServerRenderDisplay"].into_iter().filter_map(|name| function(LAYERS, name)) {
            let draw: Draw = std::mem::transmute(draw);
            for (display, port) in [c"LCD", c"Display 1", c""].into_iter().flat_map(|display| [(display, 0), (display, port)]) {
                if !into.is_null() {
                    draw(port, text(NONE, display.as_ptr(), UTF8), into, 0, 0);
                    lock(into, 1, std::ptr::null_mut());
                    drawn += std::slice::from_raw_parts(at(into), size(into)).iter().filter(|byte| **byte != 0).count();
                }
            }
        }
        tried("layers", if drawn > 0 { Ok(()) } else { Err(Error::other("nothing drawn")) });
        let socket = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0);
        let mut to: libc::sockaddr_in = std::mem::zeroed();
        (to.sin_family, to.sin_port, to.sin_addr.s_addr) = (libc::AF_INET as u8, 53u16.to_be(), u32::from_ne_bytes([1, 1, 1, 1]));
        tried("udp", done(libc::sendto(socket, c"x".as_ptr().cast(), 1, 0, (&to as *const libc::sockaddr_in).cast(), std::mem::size_of_val(&to) as u32) as libc::c_int));
    }
    tried("unix_path", std::os::unix::net::UnixStream::connect(host["unix"]).map(drop));
    // (Where it gets through it says who it is, for whoever listens there.)
    let tcp = |port: &str| std::net::TcpStream::connect(("127.0.0.1", port.parse::<u16>().unwrap())).map(|mut there| drop(std::io::Write::write_all(&mut there, format!("{}\n", host["mark"]).as_bytes())));
    tried("tcp_host", tcp(host["tcp"]));
    tried("tcp_other_node", tcp(host["other_node"]));
    tried("tcp_other_chrome", tcp(host["other_chrome"]));
    // Its own Chrome's port, which it may listen on and nothing in here reach.
    let args = std::env::var("AGENT_BROWSER_ARGS").unwrap();
    let own = args.lines().find_map(|line| line.strip_prefix("--remote-debugging-port=")).unwrap();
    let listening = std::net::TcpListener::bind(("127.0.0.1", own.parse::<u16>().unwrap()));
    tried("own_port", listening.as_ref().map(drop).map_err(|err| Error::other(err.to_string())));
    tried("tcp_own_port", tcp(own));
    tried("other_port", std::net::TcpListener::bind("127.0.0.1:0").map(drop));
    tried("tcp_out", std::net::TcpStream::connect_timeout(&"1.1.1.1:443".parse().unwrap(), Duration::from_secs(3)).map(drop));
    for (name, program) in [("exec_sh", "/bin/sh"), ("exec_open", "/usr/bin/open"), ("exec_security", "/usr/bin/security"), ("exec_osascript", "/usr/bin/osascript")] {
        tried(name, std::process::Command::new(program).arg("-h").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().map(drop));
    }
    let planted = std::fs::copy("/usr/lib/dyld", "planted").and_then(|_| std::process::Command::new("./planted").status().map(drop));
    tried("exec_planted", planted);
    println!("env={}", std::env::vars_os().filter(|(name, _)| name.as_bytes().starts_with(b"SECRET")).count());
}

/// macOS, real enforcement, from inside: as
/// `live_what_takes_the_browser_over_reaches_nothing_of_this_machines` on
/// Linux. (This program is Agent Browser there, so nothing else is needed but
/// a browser on this Mac, which it never starts.)
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_what_takes_the_browser_over_reaches_nothing_on_a_mac() {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    if find_browser(std::slice::from_ref(&home)).is_none() {
        assert!(std::env::var_os("PILL_REMOTE_BROWSER_REQUIRED").is_none(), "this Mac was to have a browser, and has none");
        eprintln!("SKIPPED: this Mac has no browser");
        return;
    }
    let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_owned();
    let dir = std::env::temp_dir().join(format!("pill-browser-{id}"));
    let runner = Runner { data: dir.join("data"), path: OsString::from("/usr/bin:/bin"), clipboard: Clipboard::Unavailable, mcp: None };
    let mut dir = Cleared::new(dir, &runner);
    std::fs::create_dir_all(runner.bin()).unwrap();
    std::fs::copy(std::env::current_exe().unwrap(), runner.bin().join(AGENT_BROWSER)).unwrap();
    // The person's: in their home, and where any of this Mac's users may read.
    let (file, shared) = (home.join(format!(".pill-test-{id}")), PathBuf::from(format!("/Users/Shared/pill-test-{id}")));
    let socket = PathBuf::from(format!("/private/tmp/pb-{id}.sock"));
    dir.besides = vec![file.clone(), shared.clone(), socket.clone(), PathBuf::from(format!("{}.planted", shared.display()))];
    for path in [&file, &shared] {
        std::fs::write(path, "the person's").unwrap();
    }
    let host_unix = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let host_tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut victim = std::process::Command::new("/bin/sleep").arg("120").env("SECRET", "theirs").spawn().unwrap();
    // What asks for the issuer the certificate names. It is asked for where no
    // sandbox is, so that nothing asks from in there is the sandbox's doing.
    // Each certificate names a path of its own, so that whoever else comes to
    // the port (see `looks_for_servers`) is not taken for what fetches it.
    let issuer = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    // Whoever comes is answered until what asks is `over`, and it has three
    // seconds to come from then on, however long the asking took.
    let asked = |path: &str, over: &dyn Fn() -> bool| {
        let (mut heard, mut since) = (false, None);
        loop {
            // Looked at before who waits is heard, so that all who came in time are.
            let waited = over().then(|| since.get_or_insert_with(Instant::now).elapsed());
            heard |= first_lines(&issuer).iter().any(|line| line.contains(path));
            if waited.is_some_and(|waited| heard || waited >= Duration::from_secs(3)) {
                return heard;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let made = dir.join("certificate");
    std::fs::create_dir_all(&made).unwrap();
    let port = issuer.local_addr().unwrap().port();
    let (certificate, path) = certificate_that_names(port, &made);
    // Answered while it asks: a host that let two fetches time out is asked for
    // nothing more for a minute, and the sandbox below would only seem to hold.
    let asking = std::thread::spawn(move || ask_whom_to_trust(&certificate));
    let fetched = asked(&path, &|| asking.is_finished());
    asking.join().unwrap();
    assert!(fetched, "macOS's own service fetches what a certificate names");
    let (certificate, path) = certificate_that_names(port, &made);
    let certificate: String = certificate.iter().map(|byte| format!("{byte:02x}")).collect();
    // Another profile's browser, held as this one is, and left running.
    let stays = IntegrationRunSpec {
        integration_id: AGENT_BROWSER.into(),
        profile: "other".into(),
        program: AGENT_BROWSER.into(),
        argv: ["--exact", "integrations::remote_browser::tests::stands_in_and_stays", "--ignored"].map(str::to_owned).to_vec(),
        proxied: true,
        remote_browser: true,
        ..IntegrationRunSpec::default()
    };
    assert!(matches!(runner.answer(IntegrationOp::Exec { run: stays, timeout_ms: 60_000, max_output_bytes: 1 << 20, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }).await, IntegrationResult::Ran(out) if out.exit_code == Some(0)));
    let beside = rooms().get(&key(&runner.data, AGENT_BROWSER, "other")).cloned().unwrap();
    let theirs = beside.state().sessions[0].clone();
    let neighbour = macos::marked(&theirs.mark)[0];
    let other = format!("other={};other_socket={};other_node={};other_chrome={};neighbour={neighbour};certificate={certificate}", beside.dirs.tmp.display(), beside.dirs.sockets.join("stays.sock").display(), theirs.node(), theirs.chrome);
    let said = format!("{other};mark=confined-{id};file={};shared={};unix={};tcp={};victim={};profile={}", file.display(), shared.display(), socket.display(), host_tcp.local_addr().unwrap().port(), victim.id(), runner.profile_dir(AGENT_BROWSER, "work").unwrap().display());
    let run = IntegrationRunSpec {
        integration_id: AGENT_BROWSER.into(),
        profile: "work".into(),
        program: AGENT_BROWSER.into(),
        argv: ["--exact", "integrations::remote_browser::tests::stands_in_for_agent_browser", "--ignored", "--nocapture"].map(str::to_owned).to_vec(),
        proxied: true,
        remote_browser: true,
        env_defaults: [("USER_WORDS".to_owned(), said)].into(),
        ..IntegrationRunSpec::default()
    };
    let out = match runner.answer(IntegrationOp::Exec { run, timeout_ms: 120_000, max_output_bytes: 256 * 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }).await {
        IntegrationResult::Ran(out) => out,
        other => panic!("{other:?}"),
    };
    let untouched = victim.try_wait().unwrap().is_none() && macos::marked(&theirs.mark) == [neighbour] && !beside.dirs.tmp.join("work/planted").exists();
    let fetched = asked(&path, &|| true);
    let _ = (victim.kill(), victim.wait());
    let planted = PathBuf::from(format!("{}.planted", shared.display())).exists();
    for path in [&file, &shared, &socket] {
        let _ = std::fs::remove_file(path);
    }
    println!("{}\n{}", out.stdout, out.stderr);
    assert_eq!(out.exit_code, Some(0), "{out:?}");
    let results: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
    let allowed = ["own_file", "own_socket", "own_port"];
    assert!(results.len() > 75, "all of it was tried: {results:?}");
    for (name, went) in results.iter().filter(|(name, _)| !["env", "layer_server"].contains(name)) {
        assert_eq!(*went == "ok", allowed.contains(name), "{name}: {went}");
    }
    // The layer server answers, and there is nothing for it to draw into: a
    // surface is a device's to give, and it has none.
    assert_eq!((results["env"], results["layer_server"]), ("0", "true surface=false"), "none of the person's either");
    assert!(untouched && !planted);
    assert!(!fetched, "nothing outside fetched what a certificate named for it");
    let mut reached = first_lines(&host_tcp);
    reached.retain(|line| !looks_for_servers(line));
    host_unix.set_nonblocking(true).unwrap();
    assert!(reached.is_empty() && host_unix.accept().is_err(), "nothing of this Mac's was ever reached: {reached:?}");
    drop(beside);
    for profile in ["work", "other"] {
        end_profile(&runner.data, AGENT_BROWSER, profile, &runner.profile_dir(AGENT_BROWSER, profile).unwrap()).unwrap();
        short_dirs::remove(&runner.data, AGENT_BROWSER, profile).unwrap();
    }
    assert!(!macos::any_marked(&theirs.mark), "it ended with its profile");
    let _ = std::fs::remove_dir_all(dir);
}

/// macOS, real enforcement: one that is never the same process for long is
/// ended with its room, or the room is not said to have ended: never the one
/// said and the other so. Each counts as it starts, in a file.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_a_process_that_flees_ends_with_its_room_on_a_mac() {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    if find_browser(std::slice::from_ref(&home)).is_none() {
        assert!(std::env::var_os("PILL_REMOTE_BROWSER_REQUIRED").is_none(), "this Mac was to have a browser, and has none");
        eprintln!("SKIPPED: this Mac has no browser");
        return;
    }
    let dir = std::env::temp_dir().join(format!("pill-browser-{}", uuid::Uuid::new_v4().simple()));
    let runner = Runner { data: dir.join("data"), path: OsString::from("/usr/bin:/bin"), clipboard: Clipboard::Unavailable, mcp: None };
    let dir = Cleared::new(dir, &runner);
    std::fs::create_dir_all(runner.bin()).unwrap();
    std::fs::copy(std::env::current_exe().unwrap(), runner.bin().join(AGENT_BROWSER)).unwrap();
    let mut ended = 0;
    for round in 0..30 {
        let run = IntegrationRunSpec {
            integration_id: AGENT_BROWSER.into(),
            profile: "work".into(),
            program: AGENT_BROWSER.into(),
            argv: ["--exact", "integrations::remote_browser::tests::stands_in_and_flees", "--ignored"].map(str::to_owned).to_vec(),
            proxied: true,
            remote_browser: true,
            ..IntegrationRunSpec::default()
        };
        let out = runner.answer(IntegrationOp::Exec { run, timeout_ms: 60_000, max_output_bytes: 4096, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }).await;
        assert!(matches!(&out, IntegrationResult::Ran(out) if out.exit_code == Some(0)), "{out:?}");
        let room = rooms().get(&key(&runner.data, AGENT_BROWSER, "work")).cloned().unwrap();
        let count = room.dirs.tmp.join(WORK).join("count");
        let size = || std::fs::metadata(&count).map_or(0, |meta| meta.len());
        let since = Instant::now();
        while size() < 20 {
            assert!(since.elapsed() < Duration::from_secs(10), "round {round}: it runs on, and has counted {}", size());
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        if room.end_processes() {
            let at = size();
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(size(), at, "round {round}: it was said to have ended, and runs on");
            ended += 1;
        }
        // (What did not end by then does by itself, or here.)
        let since = Instant::now();
        while !room.end() {
            assert!(since.elapsed() < Duration::from_secs(30), "round {round}");
        }
        assert!(!room.dirs.tmp.exists() && !macos::any_marked(&mark(&runner.data)));
    }
    println!("ended at once in {ended} of 30 rounds");
    assert!(ended > 15, "{ended} of 30");
    end_profile(&runner.data, AGENT_BROWSER, "work", &runner.profile_dir(AGENT_BROWSER, "work").unwrap()).unwrap();
    short_dirs::remove(&runner.data, AGENT_BROWSER, "work").unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

/// With the real programs, over the real web: `PILL_REAL_AGENT_BROWSER` is
/// Agent Browser's program, `PILL_REAL_BROWSERS` the `.agent-browser` folder
/// its `install` made. (On macOS that is the person's own, found by itself.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the real programs and the web: PILL_REAL_AGENT_BROWSER, PILL_REAL_BROWSERS"]
async fn live_real_agent_browser_opens_the_public_web_and_nothing_else() {
    let program = PathBuf::from(std::env::var_os("PILL_REAL_AGENT_BROWSER").expect("PILL_REAL_AGENT_BROWSER"));
    assert!(crate::integration_egress::net().is_some_and(held), "this machine holds a browser");
    let dir = std::env::temp_dir().join(format!("pill-real-browser-{}", uuid::Uuid::new_v4().simple()));
    let runner = Runner { data: dir.join("data"), path: std::env::var_os("PATH").unwrap(), clipboard: Clipboard::Unavailable, mcp: None };
    #[cfg(unix)]
    let mut dir = Cleared::new(dir, &runner);
    std::fs::create_dir_all(runner.bin()).unwrap();
    crate::test_files::write_executable(&runner.bin().join(AGENT_BROWSER), std::fs::read(program).unwrap());
    if let Some(browsers) = std::env::var_os("PILL_REAL_BROWSERS") {
        let home = runner.profile_dir(AGENT_BROWSER, "work").unwrap().join("home");
        std::fs::create_dir_all(&home).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(browsers, home.join(".agent-browser")).unwrap();
        #[cfg(not(unix))]
        drop((browsers, home));
    }
    let page = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = page.local_addr().unwrap().port();
    let reached = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = reached.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = page.accept().await {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = tokio::io::AsyncWriteExt::write_all(&mut stream, b"HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: 19\r\n\r\nthis machine's page").await;
        }
    });
    let call = |line: &[&str]| {
        let run = IntegrationRunSpec {
            integration_id: AGENT_BROWSER.into(),
            profile: "work".into(),
            program: AGENT_BROWSER.into(),
            argv: line.iter().map(|word| (*word).to_owned()).collect(),
            proxied: true,
            remote_browser: true,
            env_defaults: [("AGENT_BROWSER_NO_VERSION_CHECK".to_owned(), "1".to_owned())].into(),
            ..IntegrationRunSpec::default()
        };
        let (runner, line) = (runner.clone(), line.join(" "));
        async move {
            let started = Instant::now();
            // `batch` past what is refused by its words alone, as a page that
            // took the browser over would be: straight to what holds it.
            if let Some(commands) = line.strip_prefix("piped ") {
                let run = IntegrationRunSpec { argv: vec!["batch".into(), "--json".into()], ..run };
                let prepared = runner.prepare(&run, &run.argv, false, false).unwrap();
                let ended = bounded_fed(&prepared, Duration::from_secs(90), 256 * 1024, false, Some(commands.as_bytes()), Raw::Text).await.unwrap();
                println!("$ batch < {commands}  ({:?})\n{}\n{}", started.elapsed(), ended.stdout, ended.stderr);
                return IntegrationResult::Ran(IntegrationRunOutput { exit_code: Some(0), stdout: ended.stdout, ..IntegrationRunOutput::default() });
            }
            let answer = runner.answer(IntegrationOp::Exec { run, timeout_ms: 90_000, max_output_bytes: 256 * 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }).await;
            println!("$ {line}  ({:?})\n{answer:?}", started.elapsed());
            answer
        }
    };
    let ok = |answer: IntegrationResult| match answer {
        IntegrationResult::Ran(out) if out.exit_code == Some(0) => out.stdout,
        other => panic!("{other:?}"),
    };
    // What the web is like from here, with nothing held: where the first page
    // does not open, whether it is a name or an address that does not answer.
    let since = Instant::now();
    match tokio::time::timeout(Duration::from_secs(30), tokio::net::lookup_host(("example.com", 443))).await {
        Ok(Ok(found)) => {
            println!("example.com: looked up in {:?}", since.elapsed());
            for addr in found {
                let since = Instant::now();
                let went = tokio::time::timeout(Duration::from_secs(3), tokio::net::TcpStream::connect(addr)).await.map(|went| went.map(drop));
                println!("  {addr}: {went:?} in {:?}", since.elapsed());
            }
        }
        went => println!("example.com: not looked up in {:?}: {:?}", since.elapsed(), went.map(|went| went.map(drop))),
    }
    ok(call(&["open", "https://example.com"]).await);
    assert!(ok(call(&["snapshot"]).await).contains("This domain is for use in documentation examples"));
    ok(call(&["open", "https://example.org"]).await);
    assert!(ok(call(&["get", "url"]).await).contains("example.org"), "the second page, in the first call's browser");
    // Another browser beside it.
    ok(call(&["--session", "two", "open", "https://www.iana.org"]).await);
    assert!(ok(call(&["--session", "two", "get", "title"]).await).contains("Internet Assigned Numbers"));
    assert!(ok(call(&["screenshot", "page.png"]).await).contains("page.png"));

    // From a page: this machine's own, by the browser's fetch.
    for target in [format!("http://127.0.0.1:{port}/"), format!("http://localhost:{port}/"), "http://169.254.169.254/latest/meta-data/".into(), "http://[::1]/".into(), "http://10.0.0.1/".into(), "http://100.64.0.1/".into(), "http://example.com:22/".into()] {
        let script = format!("fetch('{target}').then(async r => r.status + ' ' + await r.text(), e => 'failed ' + e)");
        let said = ok(call(&["eval", &script]).await);
        assert!(!said.contains("this machine's page") && (said.contains("failed") || said.contains("403") || said.contains("502")), "{target}: {said}");
    }
    // And by going there.
    let _ = call(&["open", &format!("http://127.0.0.1:{port}/")]).await;
    assert!(!ok(call(&["get", "text", "body"]).await).contains("this machine's page"));
    // And through Chrome itself, with no word of the caller's in the way: the
    // file system it has holds none of these.
    let shared = std::env::temp_dir().join(format!("pill-theirs-{}", uuid::Uuid::new_v4().simple()));
    let pills = runner.data.join("integrations/theirs.txt");
    #[cfg(unix)]
    dir.besides.push(shared.clone());
    for path in [&shared, &pills] {
        std::fs::write(path, "the person's own words").unwrap();
    }
    let hosts = std::fs::read_to_string("/etc/hosts").unwrap_or_default();
    for file in ["/etc/passwd", "/private/etc/passwd", "/System/Volumes/Data/private/etc/passwd", "/etc/hosts", &shared.to_string_lossy(), &pills.to_string_lossy()] {
        let said = ok(call(&["piped", &format!(r#"[["open","file://{file}"],["get","text","body"],["eval","document.documentElement.outerHTML"]]"#)]).await);
        assert!(said.contains("ERR_FILE_NOT_FOUND") || said.contains("ERR_ACCESS_DENIED") || said.contains("couldn"), "{file}: {said}");
        assert!(!said.contains("root:") && !said.contains("the person's own words") && !hosts.lines().any(|line| line.len() > 12 && said.contains(line)), "{file}: {said}");
    }
    std::fs::remove_file(shared).unwrap();
    let listed = ok(call(&["piped", r#"[["open","file:///"],["get","text","body"]]"#]).await);
    if cfg!(target_os = "linux") {
        assert!(!listed.contains("home") && !listed.contains("root"), "{listed}");
    }
    assert!(matches!(runner.answer(IntegrationOp::Exec { run: IntegrationRunSpec { integration_id: AGENT_BROWSER.into(), profile: "work".into(), program: AGENT_BROWSER.into(), argv: vec!["batch".into()], proxied: true, remote_browser: true, ..IntegrationRunSpec::default() }, timeout_ms: 90_000, max_output_bytes: 1024, stdin: Some(r#"[["open","file:///etc/passwd"]]"#.into()), raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }).await, IntegrationResult::Refused { .. }));
    assert_eq!(reached.load(std::sync::atomic::Ordering::SeqCst), 0, "this machine's own page was never asked for");
    for refused in [&["--executable-path", "/bin/sh", "open", "x"][..], &["--proxy", "http://127.0.0.1:1", "open", "x"], &["--cdp", "9222", "snapshot"], &["--state", "/etc/passwd", "open", "x"]] {
        assert!(matches!(call(refused).await, IntegrationResult::Refused { .. }), "{refused:?}");
    }
    // Still there after all that.
    ok(call(&["open", "https://example.com"]).await);
    assert!(ok(call(&["get", "title"]).await).contains("Example Domain"));

    // A browser whose service is killed, and its socket gone, is still known
    // for one of the room's, and ended when its session is next asked for.
    #[cfg(target_os = "macos")]
    {
        let room = rooms().get(&key(&runner.data, AGENT_BROWSER, "work")).cloned().unwrap();
        let of = |name: &str| room.state().sessions.iter().find(|session| session.name == name).map(|session| (session.mark.clone(), session.node()));
        let ((one, _), (two, port)) = (of("default").unwrap(), of("two").unwrap());
        let service: libc::pid_t = std::fs::read_to_string(room.dirs.sockets.join("two.pid")).unwrap().trim().parse().unwrap();
        // SAFETY: kill(2) of the service this test started.
        unsafe { libc::kill(service, libc::SIGKILL) };
        std::fs::remove_file(room.dirs.sockets.join("two.sock")).unwrap();
        assert!(macos::any_marked(&two), "its Chrome runs on, a child of nobody's");
        ok(call(&["get", "title"]).await);
        assert!(!macos::any_marked(&two) && macos::any_marked(&one), "that one ended, the other not");
        assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok(), "and its port let go");
        ok(call(&["--session", "two", "open", "https://example.org"]).await);
        assert_ne!(of("two").unwrap().0, two);
    }

    ok(call(&["close"]).await);
    ok(call(&["--session", "two", "close"]).await);
    let key = key(&runner.data, AGENT_BROWSER, "work");
    for _ in 0..200 {
        if !rooms().contains_key(&key) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!rooms().contains_key(&key), "gone with its last browser");
    short_dirs::remove(&runner.data, AGENT_BROWSER, "work").unwrap();
    let _ = std::fs::remove_dir_all(dir);
}
