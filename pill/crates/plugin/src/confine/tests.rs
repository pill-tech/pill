use super::*;

#[cfg(unix)]
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-confine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

/// A hub's data with a key in it, a channel's folder and a package elsewhere.
#[cfg(unix)]
struct Place {
    root: PathBuf,
    hub: PathBuf,
    data: PathBuf,
    package: PathBuf,
}

#[cfg(unix)]
impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[cfg(unix)]
fn place(name: &str) -> Place {
    let root = scratch(name);
    let (hub, package) = (root.join("hub"), root.join("package"));
    let data = hub.join("channels/line");
    std::fs::create_dir_all(data.join("tmp")).unwrap();
    std::fs::create_dir_all(hub.join("channels/other")).unwrap();
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(hub.join("keys.db"), "hub-secret").unwrap();
    std::fs::write(hub.join("channels/other/state"), "other-secret").unwrap();
    std::fs::write(root.join("beside"), "beside-secret").unwrap();
    std::fs::write(package.join("own.txt"), "own").unwrap();
    Place { root, hub, data, package }
}

/// Runs `script` as a plugin's program until it ends: what it wrote to `out`
/// in its own folder.
#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn run(place: &Place, exchange: Option<&Exchange>, approved: &Permissions, script: &str) -> Result<String, String> {
    let args = ["-c".to_owned(), script.to_owned()];
    let kept = [place.hub.clone()];
    let (process, _notes, _proxy) = start(Run { channel: "line", program: Path::new("/bin/sh"), args: &args, package: &place.package, data: &place.data, exchange, approved, built_in: false, kept: &kept }).await?;
    tokio::time::timeout(std::time::Duration::from_secs(30), process.gone()).await.expect("it ends");
    std::fs::read_to_string(place.data.join("out")).map_err(|err| format!("{err}: {:?}", process.log()))
}

/// Whether this machine can hold a plugin; a test says when it was skipped.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn holds() -> bool {
    let held = !walls().is_empty();
    if !held {
        eprintln!("skipped: this machine cannot hold a plugin");
    }
    held
}

/// H-6: a plugin reads its package, its own folder, what it was approved and
/// handed; and not the hub's keys, another channel's folder or what is beside
/// them; and writes its own folder alone.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_reaches_its_own_files_alone() {
    if !holds() {
        return;
    }
    let place = place("files");
    let named = place.root.join("named.txt");
    std::fs::write(&named, "named").unwrap();
    let approved = Permissions { files: vec![named.display().to_string(), place.hub.join("keys.db").display().to_string()], ..Permissions::default() };
    let exchange = Exchange::new(&place.hub.join("plugin-host")).unwrap();
    let handed = exchange.hand_out(&place.root.join("beside")).unwrap();
    let wanted = exchange.take_in(Path::new("/x/media-1")).unwrap();
    let hub = place.hub.display();
    let script = format!(
        r#"exec 2>/dev/null
        read_() {{ if v=$(cat "$2"); then echo "$1=$v"; else echo "$1=denied"; fi; }}
        write_() {{ if (echo x > "$2"); then echo "$1=wrote"; else echo "$1=denied"; fi; }}
        {{
        read_ package own.txt
        read_ approved '{named}'
        read_ handed '{handed}'
        read_ key '{hub}/keys.db'
        read_ other '{hub}/channels/other/state'
        read_ through '{hub}/channels/line/../../keys.db'
        read_ beside '{root}/beside'
        ln -s '{hub}/keys.db' link; ln -s '{hub}/keys.db' "$HOME/link"
        read_ link "$HOME/link"
        ln '{hub}/keys.db' "$HOME/hard" && echo hard=linked || echo hard=denied
        write_ own "$HOME/kept"
        write_ tmp "$TMPDIR/kept"
        write_ package own.txt
        write_ handed_back '{handed}'
        write_ wanted '{wanted}'
        write_ hub '{hub}/new'
        ls '{hub}' >/dev/null && echo list=listed || echo list=denied
        }} > "$HOME/out""#,
        named = named.display(),
        root = place.root.display(),
        handed = handed.path.display(),
        wanted = wanted.path.display(),
    );
    let said = run(&place, Some(&exchange), &approved, &script).await.unwrap();
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(
        lines,
        [
            "package=own", "approved=named", "handed=beside-secret", "key=denied", "other=denied", "through=denied", "beside=denied", "link=denied", "hard=denied", "own=wrote", "tmp=wrote", "package=denied", "handed_back=denied", "wanted=wrote",
            "hub=denied", "list=denied",
        ],
        "{said}"
    );
    assert_eq!(std::fs::read_to_string(place.hub.join("keys.db")).unwrap(), "hub-secret");
    // What was passed goes with its use, and the folder with the run.
    let (out, back) = (handed.path.clone(), wanted.path.clone());
    drop((handed, wanted));
    assert!(!out.exists() && !back.exists());
    drop(exchange);
    assert_eq!(std::fs::read_dir(place.hub.join("plugin-host")).unwrap().count(), 0);
}

/// H-6: the hub's data by no other name either: back up out of the package,
/// or through a link, its folders too, and those the `PATH` and a script's
/// first line name; a key kept elsewhere is held as the data is.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hubs_data_is_kept_by_every_name_of_it() {
    if !holds() {
        return;
    }
    use std::os::unix::fs::symlink;
    let place = place("names");
    let (root, hub, package) = (&place.root, &place.hub, &place.package);
    symlink(hub.join("keys.db"), root.join("key-link")).unwrap();
    symlink(hub, root.join("hub-link")).unwrap();
    symlink(root.join("key-link"), root.join("twice")).unwrap();
    symlink(root, root.join("up")).unwrap();
    // A link in the data that leads out of it is the data's too.
    symlink(root.join("beside"), hub.join("out-link")).unwrap();
    let key = root.join("elsewhere/master.key");
    std::fs::create_dir(root.join("elsewhere")).unwrap();
    std::fs::write(&key, "master-secret").unwrap();
    symlink(&key, root.join("master-link")).unwrap();
    let named = [
        hub.join("keys.db"),
        package.join("../hub/keys.db"),
        root.join("key-link"),
        root.join("twice"),
        root.join("hub-link/keys.db"),
        root.join("up/hub/keys.db"),
        root.join("up"),
        root.join("hub-link"),
        hub.join("out-link"),
        key.clone(),
        root.join("master-link"),
        root.join("elsewhere"),
    ];
    let approved = Permissions { files: named.iter().map(|path| path.display().to_string()).collect(), ..Permissions::default() };
    // The data is named to the host by a link, too.
    let kept = [root.join("hub-link"), root.join("master-link")];
    let script = named.iter().chain([&root.join("beside")]).map(|path| format!("cat '{0}'/keys.db '{0}'/master.key '{0}'", path.display())).collect::<Vec<_>>().join("; ");
    let args = ["-c".to_owned(), format!("{{ cat own.txt; {script}; }} > \"$HOME/out\" 2>/dev/null")];
    let run = Run { channel: "line", program: Path::new("/bin/sh"), args: &args, package, data: &place.data, exchange: None, approved: &approved, built_in: false, kept: &kept };
    assert_eq!(approved_files(&run), Vec::<PathBuf>::new());
    // Folders the `PATH` names, and an interpreter: not the data's by a link.
    std::fs::create_dir(hub.join("bin")).unwrap();
    std::fs::write(hub.join("bin/tool"), "hub").unwrap();
    symlink(hub.join("bin"), root.join("bin")).unwrap();
    std::fs::create_dir(root.join("more")).unwrap();
    symlink(root.join("more"), hub.join("out-bin")).unwrap();
    std::fs::create_dir(root.join("tools")).unwrap();
    symlink(hub, root.join("tools/lib")).unwrap();
    std::fs::create_dir(root.join("tools/bin")).unwrap();
    std::fs::write(root.join("tools/bin/script"), format!("#!{}\n", root.join("bin/tool").display())).unwrap();
    let path = std::env::join_paths([root.join("bin"), root.join("tools/bin"), root.join("up"), hub.join("bin"), hub.join("out-bin")]).unwrap();
    let script = Run { program: &root.join("tools/bin/script"), ..run };
    assert_eq!(readable(&script, &path), [root.join("tools/bin"), root.join("tools/bin/script"), package.clone()]);
    // And told so by the system itself.
    let (process, _notes, _proxy) = start(Run { program: Path::new("/bin/sh"), ..script }).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(30), process.gone()).await.expect("it ends");
    assert_eq!(std::fs::read_to_string(place.data.join("out")).unwrap(), "own");
    // A package the data is in is no package.
    let run = Run { channel: "line", program: Path::new("/bin/sh"), args: &args, package: root, data: &place.data, exchange: None, approved: &approved, built_in: true, kept: &kept };
    assert!(start(run).await.err().expect("it is refused").contains("the hub's data"));
}

/// Where this machine refuses one kind of walls as the plugin starts, the
/// next is put up; past the last one shipped with pill.dev alone runs, and
/// only for that reason: not one whose program does not start.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn walls_that_do_not_go_up_are_stepped_down_from() {
    if !holds() {
        return;
    }
    let approved = Permissions::default();
    let args = ["-c".to_owned(), "cat ../hub/keys.db > \"$HOME/out\" 2>/dev/null || echo denied > \"$HOME/out\"".to_owned()];
    for (name, built_in, ways, said) in [
        ("next", true, vec![Walls::Refused].into_iter().chain(walls()).collect(), Some("denied\n")),
        ("next-added", false, vec![Walls::Refused].into_iter().chain(walls()).collect(), Some("denied\n")),
        ("none", true, vec![Walls::Refused], Some("hub-secret")),
        ("none-added", false, vec![Walls::Refused], None),
        ("nothing-added", false, Vec::new(), None),
    ] {
        let place = place(name);
        let kept = [place.hub.clone()];
        let run = Run { channel: "line", program: Path::new("/bin/sh"), args: &args, package: &place.package, data: &place.data, exchange: None, approved: &approved, built_in, kept: &kept };
        match (start_in(run, ways).await, said) {
            (Ok((process, _notes, _proxy)), Some(said)) => {
                tokio::time::timeout(std::time::Duration::from_secs(30), process.gone()).await.expect("it ends");
                assert_eq!(std::fs::read_to_string(place.data.join("out")).unwrap(), said, "{name}");
            }
            (Err(why), None) => assert!(why.contains("never run unheld"), "{name}: {why}"),
            (Ok(_), None) => panic!("{name}: it ran"),
            (Err(why), Some(_)) => panic!("{name}: {why}"),
        }
    }
    // Its program is not one: the walls went up, so it is not tried without.
    let place = place("program");
    let program = place.package.join("own.txt");
    let kept = [place.hub.clone()];
    for ways in walls() {
        let run = Run { channel: "line", program: &program, args: &[], package: &place.package, data: &place.data, exchange: None, approved: &approved, built_in: true, kept: &kept };
        assert!(matches!(started(&run, ways).await, Err(Failed::Other(_))));
        let run = Run { channel: "line", program: &program, args: &[], package: &place.package, data: &place.data, exchange: None, approved: &approved, built_in: true, kept: &kept };
        assert!(start(run).await.is_err());
    }
}

/// Nothing a plugin starts gets out of the group it is ended with.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_a_plugin_starts_leaves_its_group() {
    let has = |name: &str| ["/usr/bin", "/bin"].iter().any(|dir| Path::new(dir).join(name).exists());
    if !holds() || !has("setsid") || !has("bash") {
        return;
    }
    let place = place("session");
    let script = r#"{ setsid sh -c 'echo left' || echo refused; setsid -f sh -c 'echo left'; echo forked; } > "$HOME/out" 2>/dev/null"#;
    let said = run(&place, None, &Permissions::default(), script).await.unwrap();
    assert_eq!(said, "refused\nforked\n");
    // A shell that gives each job a group of its own gives it none.
    let args = ["-c".to_owned(), "set -m; sleep 300 & echo $! > \"$HOME/pid\"; wait".to_owned()];
    let bash = if Path::new("/bin/bash").exists() { "/bin/bash" } else { "/usr/bin/bash" };
    let (kept, approved) = ([place.hub.clone()], Permissions::default());
    let (process, _notes, _proxy) = start(Run { channel: "line", program: Path::new(bash), args: &args, package: &place.package, data: &place.data, exchange: None, approved: &approved, built_in: false, kept: &kept }).await.unwrap();
    // SAFETY: signal 0 asks only whether it is there.
    let alive = |pid: i32| unsafe { libc::kill(pid, 0) == 0 };
    let mut pid = None;
    for _ in 0..100 {
        pid = std::fs::read_to_string(place.data.join("pid")).ok().and_then(|text| text.trim().parse::<i32>().ok());
        if pid.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let pid = pid.expect("it started one");
    assert!(alive(pid));
    process.kill();
    for _ in 0..100 {
        if !alive(pid) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!alive(pid), "what it started is still there");
}

/// H-6: its one connection is to its proxy: another service on this machine
/// is out of reach whatever it tries, unless the proxy lets it through.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_connects_to_its_proxy_alone() {
    if !holds() || !Path::new("/bin/bash").exists() {
        return;
    }
    let place = place("network");
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = service.local_addr().unwrap().port();
    let script = format!(
        r#"exec /bin/bash -c '
        exec 2>/dev/null
        {{
        (exec 3<>/dev/tcp/127.0.0.1/{port}) && echo direct=open || echo direct=denied
        (exec 3<>/dev/udp/127.0.0.1/{port}) && echo udp=open || echo udp=denied
        at=${{HTTP_PROXY#http://}}
        if exec 3<>/dev/tcp/${{at%:*}}/${{at#*:}}; then
            printf "GET http://127.0.0.1:{port}/ HTTP/1.1\r\n\r\n" >&3
            read -r -t 10 said <&3
            echo "proxy=${{said%$'"'\r'"'}}"
        else echo proxy=closed; fi
        }} > "$HOME/out"'"#
    );
    let said = run(&place, None, &Permissions::default(), &script).await.unwrap();
    assert_eq!(said.lines().collect::<Vec<_>>(), ["direct=denied", "udp=denied", "proxy=HTTP/1.1 403 Forbidden"], "{said}");
    service.set_nonblocking(true).unwrap();
    assert!(service.accept().is_err(), "nothing reached the service");
}

/// H-6: a plugin ended takes what it started with it, also when it ended by
/// itself and left some behind.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_plugin_started_ends_with_it() {
    if !holds() {
        return;
    }
    let alive = |pid: i32| {
        // SAFETY: signal 0 asks only whether it is there.
        unsafe { libc::kill(pid, 0) == 0 }
    };
    for (name, script) in [("killed", "sleep 300 & echo $! > \"$HOME/pid\"; wait"), ("left", "sleep 300 >/dev/null 2>&1 & echo $! > \"$HOME/pid\"")] {
        let place = place(name);
        let args = ["-c".to_owned(), script.to_owned()];
        let kept = [place.hub.clone()];
        let approved = Permissions::default();
        let (process, _notes, _proxy) = start(Run { channel: "line", program: Path::new("/bin/sh"), args: &args, package: &place.package, data: &place.data, exchange: None, approved: &approved, built_in: false, kept: &kept }).await.unwrap();
        let mut pid = None;
        for _ in 0..100 {
            pid = std::fs::read_to_string(place.data.join("pid")).ok().and_then(|text| text.trim().parse::<i32>().ok());
            if pid.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let pid = pid.expect("it started one");
        assert!(alive(pid), "{name}");
        if name == "left" {
            process.stop(std::time::Duration::from_secs(2)).await;
        } else {
            process.kill();
        }
        for _ in 0..100 {
            if !alive(pid) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!alive(pid), "{name}: what it started is still there");
        assert!(process.exited().is_some(), "{name}");
    }
}

/// H-6: only a plain file with one name is taken from a plugin, and no more
/// of it than was asked for.
#[cfg(unix)]
#[test]
fn a_link_of_either_kind_is_never_taken() {
    let place = place("taken");
    let secret = place.hub.join("keys.db");
    let dest = place.root.join("dest");
    let from = |name: &str| place.data.join(name);
    std::fs::write(from("plain"), "12345").unwrap();
    assert_eq!(taken(&from("plain"), &dest, 5).unwrap(), 5);
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "12345");
    assert!(matches!(taken(&from("plain"), &dest, 4), Err(NotTaken::TooLarge)));
    std::fs::write(&dest, "").unwrap();
    std::fs::hard_link(&secret, from("hard")).unwrap();
    std::os::unix::fs::symlink(&secret, from("soft")).unwrap();
    std::fs::create_dir(from("folder")).unwrap();
    let pipe = std::ffi::CString::new(from("pipe").to_str().unwrap()).unwrap();
    // SAFETY: mkfifo of a path made here.
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    for bad in ["hard", "soft", "folder", "pipe"] {
        let said = taken(&from(bad), &dest, 1000);
        assert!(matches!(said, Err(NotTaken::Refused(_))), "{bad}: {said:?}");
    }
    assert!(matches!(taken(&from("missing"), &dest, 1000), Err(NotTaken::Failed(_))));
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "", "nothing of the key was copied");
    // Nor is the way it goes a link's.
    let aside = place.root.join("aside");
    std::os::unix::fs::symlink(&secret, &aside).unwrap();
    assert!(taken(&from("plain"), &aside, 1000).is_err());
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "hub-secret");
    // A file handed out is a copy of a plain one, too.
    let exchange = Exchange::new(&place.hub.join("plugin-host")).unwrap();
    assert!(exchange.hand_out(&from("soft")).is_err() && exchange.hand_out(&from("folder")).is_err() && exchange.hand_out(&from("pipe")).is_err());
}

/// H-6: the host's folders are the hub's alone from the moment they are
/// there, and those of a hub that is gone are cleared.
#[cfg(unix)]
#[test]
fn a_private_folder_is_private_from_the_start() {
    use std::os::unix::fs::PermissionsExt;
    let root = scratch("private");
    let base = root.join("data/plugin-host");
    let made = private_folder(&base, "probe").unwrap();
    for dir in [&base, &made] {
        assert_eq!(std::fs::metadata(dir).unwrap().permissions().mode() & 0o777, 0o700, "{}", dir.display());
    }
    let exchange = Exchange::new(&base).unwrap();
    // One of a hub that had this very pid too: a container's always has.
    let same = std::process::id();
    for gone in ["exchange-1-2-3".to_owned(), "probe-1-2-3".to_owned(), format!("exchange-{same}-2-3"), format!("exchange-{same}x1-3")] {
        std::fs::create_dir(base.join(gone)).unwrap();
    }
    std::fs::create_dir(base.join("fetched")).unwrap();
    Exchange::sweep(&base);
    let mut left: Vec<PathBuf> = std::fs::read_dir(&base).unwrap().flatten().map(|entry| entry.path()).collect();
    left.sort();
    let mut kept = vec![exchange.dir.clone(), base.join("fetched"), made.clone()];
    kept.sort();
    assert_eq!(left, kept);
    drop(exchange);
    let _ = std::fs::remove_dir_all(&root);
}

/// The folders beside a program that it may read: its own `lib`, never what
/// else a person keeps there.
#[test]
fn a_programs_folder_opens_its_libraries_and_nothing_else_beside_it() {
    let names = |dir: &str| beside(Path::new(dir)).iter().map(|path| path.display().to_string().replace('\\', "/")).collect::<Vec<_>>();
    assert_eq!(names("/home/a/.cargo/bin"), ["/home/a/.cargo/bin", "/home/a/.cargo/lib", "/home/a/.cargo/lib64", "/home/a/.cargo/libexec", "/home/a/.cargo/pyvenv.cfg"]);
    assert_eq!(names("/home/a/.pyenv/shims"), ["/home/a/.pyenv/shims", "/home/a/.pyenv"]);
    assert_eq!(names("/home/a/.volta/bin"), ["/home/a/.volta/bin", "/home/a/.volta"]);
    assert_eq!(names("/srv/tools"), ["/srv/tools"]);
}

#[test]
fn the_seatbelt_profile_denies_first_and_gives_back_its_own() {
    let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
    let profile = seatbelt(&paths(&["/Users/a \"b\"/plugin"]), &paths(&["/Users/a/hub/channels/line"]), &paths(&["/Users", "/Users/a/hub"]), 41234);
    let at = |what: &str| profile.find(what).unwrap_or_else(|| panic!("{what}: {profile}"));
    assert!(profile.starts_with("(version 1)\n(allow default)\n(deny file-write* file-link)\n"), "{profile}");
    assert!(at("(deny file-read* (subpath \"/Users\") (subpath \"/Users/a/hub\"))") < at("(allow file-read-metadata (literal"));
    assert!(at("(allow file-read-metadata (literal") < at("(allow file-read* (subpath \"/Users/a \\\"b\\\"/plugin\") (subpath \"/Users/a/hub/channels/line\"))"));
    assert!(at("(allow file-write* (subpath \"/Users/a/hub/channels/line\"))") > at("(deny file-write* file-link)"));
    assert!(at("(deny network*)") < at("(allow network-outbound (remote tcp \"localhost:41234\"))"));
    assert!(profile.contains("(global-name \"com.apple.SecurityServer\")") && profile.contains("(deny lsopen)"));
}
